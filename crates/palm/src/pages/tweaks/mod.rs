//! Tweaks: a header with a key that edits Palm's menu, a card of quick actions
//! (keys for actions, two columns of switch rows), then one card per group of small settings, each
//! a name on the left and its control on the right. The key turns the quick actions into the list
//! that sets what Palm's menu shows and in what order. A line at the top asks for the Accessibility
//! permission while a tweak that needs it is on and it is missing.

pub mod fake;

use crate::kit::{action_keys, action_keys_height, card_frame, card_head, cells, change, fader, field, page_header, icon_key, reorder_list, section, strings, ActionKey, Fader, KeyMark, Reorder, ReorderRow, SwitchCell as Switch, CARD_PAD, CARD_ROW, GUTTER, status_note};
use crate::app::App;
use crate::settings::Settings;
use crate::toggles::Toggle;
use crate::tweaks::{self, Tweak, SuperModifiers, SuperSource, SuperTap, WindowTrigger, FOCUS_DELAYS, VOLUME_MIN, VOLUME_STEP};
use crate::ui::canvas::Surface;
use crate::ui::ctx::{action, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, role, size, text};
use crate::ui::widgets::segments_at_right;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::pages::page::{Group, Page};
use palm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page::new(PageId::Tweaks, "Tweaks", "slider.horizontal.3", Group::Tools, render);

/// A switch's value and setter for one tweak.
macro_rules! tweak {
    ($s:expr, $t:ident) => {
        ($s.tweaks.has(Tweak::$t), |s: &mut Settings, v| s.tweaks.on.set(Tweak::$t, v))
    };
}

/// How many columns the quick actions' keys stand in.
const QUICK_COLS: usize = 3;
/// The round key in the header that edits Palm's menu.
const KEY: f64 = 32.0;
/// How long a finished action shows a check on its key.
const DONE_FOR: Duration = Duration::from_millis(1500);
/// What the page keeps between passes.
#[derive(Default)]
pub struct TweaksState {
    /// Whether the last pass showed that the permission is missing.
    missing: bool,
    /// Whether the quick actions show as the list that sets Palm's menu.
    editing: bool,
    /// When each action last ran, for its key to show a check a moment.
    ran: HashMap<Toggle, Instant>,
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let missing = app.store.settings.tweaks.needs_accessibility() && !tweaks::trusted();
    // The permission was just given in System Settings: the tweaks that waited for it start.
    if std::mem::replace(&mut app.page_state.tweaks.missing, missing) && !missing {
        tweaks::apply(&app.store.settings.tweaks);
    }
    let app = &*app;
    let order = app.store.settings.toggles.grouped();
    let mut cy = y + header(ui, app, x, y, w);
    if missing {
        cy += size::GAP_HALF;
        cy += permission_note(ui, x, cy, w);
    }
    cy += GUTTER;
    cy += quick_actions(app, ui, &order, x, cy, w);
    let sections: [fn(&Settings, &mut Ui, f64, f64, f64) -> f64; 8] = [dock, mouse, keyboard, windows, clipboard, disk_images, sound, finder];
    let made_up = fake::settings(&app.store.settings);
    for section in sections {
        cy += GUTTER;
        cy += section(made_up.as_ref().unwrap_or(&app.store.settings), ui, x, cy, w);
    }
    cy - y
}

/// The line that says the tweaks that are on can't work yet, and the way to allow them.
fn permission_note(ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let words = "Palm needs Accessibility access for these tweaks";
    let tip = "macOS lets an app control the keyboard and mouse only after you allow it in Privacy & Security";
    status_note(ui, "tweaks.permission", role::WARNING, words, tip, Some(("Open Accessibility settings", action(|_| tweaks::open_accessibility_settings()))), x, y, w)
}

// MARK: Header

/// The page's name and, at the right, the key that edits Palm's menu. Returns the height.
fn header(ui: &mut Ui, app: &App, x: f64, y: f64, w: f64) -> f64 {
    let editing = app.page_state.tweaks.editing;
    page_header(ui, PAGE.title, x, y, w, |ui, right, ty| {
        let r = Rect::new(right - KEY, ty + (size::SMALL - KEY) / 2.0, KEY, KEY);
        let flip = action(|app: &mut App| app.page_state.tweaks.editing = !app.page_state.tweaks.editing);
        let (symbol, ink) = if editing { ("checkmark", role::ACCENT) } else { ("slider.horizontal.3", palette::GRAY_10) };
        icon_key(ui, "tweaks.edit", r, symbol, ink, if editing { "Done" } else { "Edit Palm's menu" }, flip);
    })
}

// MARK: Quick actions

fn quick_actions(app: &App, ui: &mut Ui, order: &[Toggle], x: f64, y: f64, w: f64) -> f64 {
    let settings = &app.store.settings.toggles;
    if app.page_state.tweaks.editing {
        return menu_list(ui, order, |t| settings.shows_in_menu(t), x, y, w);
    }
    let (actions, switches): (Vec<Toggle>, Vec<Toggle>) = order.iter().partition(|t| !t.is_switch());
    let (ix, iw) = (x + CARD_PAD, w - CARD_PAD * 2.0);
    // The actions as keys in even columns; the switches as rows in two columns, each a name and
    // its switch, as the settings below are.
    let ran = |t: Toggle| app.page_state.tweaks.ran.get(&t).is_some_and(|at| at.elapsed() < DONE_FOR);
    let keys: Vec<ActionKey> = actions
        .iter()
        .map(|&t| ActionKey { key: format!("tweaks.quick.{}", t.raw()), symbol: t.symbol(), mark: if ran(t) { KeyMark::Done } else { KeyMark::Plain }, name: t.title(), tip: t.description(), click: run_action(t) })
        .collect();
    let keys_h = action_keys_height(keys.len(), QUICK_COLS);
    let switch_rows = switches.len().div_ceil(2);
    let h = CARD_ROW + keys_h + switch_rows as f64 * CARD_ROW;
    card_frame(ui, Rect::new(x, y, w, h), true);
    card_head(ui, "bolt", "Quick actions", x, y, w);
    action_keys(ui, &keys, QUICK_COLS, ix, y + CARD_ROW, iw);
    let items: Vec<Switch> = switches
        .iter()
        .map(|&t| Switch { key: format!("tweaks.quick.{}", t.raw()), symbol: t.symbol(), name: t.title(), tip: t.description(), on: t.state(&app.store.toggles_seen).unwrap_or(false), click: run_action(t) })
        .collect();
    cells(ui, &items, ix, y + CARD_ROW + keys_h, iw);
    h
}

/// What a quick action does on a click: a switch flips; an action runs, and its key shows a check
/// a moment.
fn run_action(t: Toggle) -> Action {
    action(move |app: &mut App| {
        t.run(&app.store.toggles_seen);
        if !t.is_switch() {
            app.page_state.tweaks.ran.insert(t, Instant::now());
            // The check is taken down by a redraw once its moment has passed.
            crate::app::dispatch_after(DONE_FOR.as_secs_f64() + 0.1, || crate::app::post(|app| app.redraw(Surface::Page)));
        }
        app.refresh();
    })
}

/// The quick actions as Palm's menu, in a card: a tick for each the menu shows, in the menu's
/// order, which a row dragged to another place changes. A click on a row, without dragging, ticks
/// it. Returns the card's height.
fn menu_list(ui: &mut Ui, order: &[Toggle], in_menu: impl Fn(Toggle) -> bool, cx: f64, cy: f64, cw: f64) -> f64 {
    let rows = order
        .iter()
        .map(|&t| {
            let shown = in_menu(t);
            ReorderRow { key: t.raw().to_string(), symbol: t.symbol(), name: t.title(), ticked: shown, quiet: t.is_switch(), group: t.is_switch() as usize, tick: change(move |s| s.toggles.set_in_menu(t, !shown)) }
        })
        .collect();
    let list = Reorder { key: "tweaks.menu", symbol: "slider.horizontal.3", title: "Palm's menu", rows };
    let place = |from: usize, onto: usize, after: bool| {
        let (moved, target) = (order[from], order[onto]);
        change(move |s| s.toggles.place(moved, target, after))
    };
    reorder_list(ui, &list, &place, cx, cy, cw)
}

// MARK: Settings

fn dock(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "dock.rectangle", "Dock", x, y, w, |r| {
        let tip = Some("Click the front app's Dock icon to minimize its windows, and again to bring them back");
        r.switch("Minimize on Dock click", tip, "tweaks.dock", tweak!(s, DockMinimize), false);
    })
}

fn mouse(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "cursorarrow", "Mouse and trackpad", x, y, w, |r| {
        let tip = Some("Windows come to the front as the pointer moves over them");
        r.switch("Focus follows mouse", tip, "tweaks.focus", tweak!(s, FocusFollowsMouse), false);
        if s.tweaks.has(Tweak::FocusFollowsMouse) {
            let labels = strings(&["None", "0.1 s", "0.25 s", "0.5 s", "1 s"]);
            let at = FOCUS_DELAYS.iter().position(|d| *d == s.tweaks.focus_delay_ms).unwrap_or(2);
            r.row("tweaks.delay", "Delay", Some("How long the pointer rests on a window before it comes forward"), true, None, |ui, right, mid| {
                segments_at_right(ui, "tweaks.delay", right, mid, &labels, at, |i| change(move |s: &mut Settings| s.tweaks.focus_delay_ms = FOCUS_DELAYS[i]));
            });
            r.switch("Wait for the pointer to stop", Some("Skips windows the pointer only passes over"), "tweaks.focuswait", tweak!(s, FocusWaitForStop), true);
        }
        r.switch("Three-finger click or tap is a middle click", None, "tweaks.middle", tweak!(s, MiddleClick), false);
    })
}

fn keyboard(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "keyboard", "Keyboard", x, y, w, |r| {
        let tip = Some("One key acts as several modifiers at once, for shortcuts no app uses");
        r.switch("Super key", tip, "tweaks.super", tweak!(s, SuperKey), false);
        if s.tweaks.has(Tweak::SuperKey) {
            r.choice("Key", None, "tweaks.source", &SuperSource::ALL.map(SuperSource::label), &SuperSource::ALL, field!(s, tweaks.super_source), 0, true);
            r.choice("Holds", None, "tweaks.holds", &SuperModifiers::ALL.map(SuperModifiers::label), &SuperModifiers::ALL, field!(s, tweaks.super_modifiers), 0, true);
            let tip = Some("What the key does when you press and release it without another key");
            r.choice("Tapped alone", tip, "tweaks.tap", &SuperTap::ALL.map(SuperTap::label), &SuperTap::ALL, field!(s, tweaks.super_tap), 0, true);
        }
    })
}

fn windows(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "macwindow", "Windows", x, y, w, |r| {
        let (menu, keys) = (s.tweaks.has(Tweak::WindowMenu), s.tweaks.has(Tweak::WindowKeys));
        if menu || keys {
            r.choice("Hold", None, "tweaks.trigger", &WindowTrigger::ALL.map(WindowTrigger::label), &WindowTrigger::ALL, field!(s, tweaks.window_trigger), 0, true);
        }
        r.switch("Window menu", None, "tweaks.windowmenu", tweak!(s, WindowMenu), false);
        r.switch("Window keys", None, "tweaks.windows", tweak!(s, WindowKeys), false);
        if keys {
            let hold = s.tweaks.window_trigger;
            for (i, b) in crate::windows::BINDINGS.iter().enumerate() {
                r.row(&format!("tweaks.windows.{i}"), b.name, None, true, None, |ui, right, mid| hold_and_key(ui, hold, b.key, right, mid));
            }
        }
    })
}

/// A window key as the keys pressed, ending at `right`: the hold key's glyph, a right-hand one
/// with a small R at its top right corner, then the key.
fn hold_and_key(ui: &Ui, hold: WindowTrigger, key: &str, right: f64, mid: f64) {
    let style = text::MUTED;
    let (glyph, right_hand) = match hold {
        WindowTrigger::Fn => ("fn", false),
        WindowTrigger::RightOption => ("⌥", true),
        WindowTrigger::RightCommand => ("⌘", true),
        WindowTrigger::RightControl => ("⌃", true),
    };
    // Every key gets the widest key's slot, centred in it, so the hold glyphs line up down the list.
    let key_w = crate::windows::BINDINGS.iter().map(|b| ui.p.text_width(b.key, style.typo)).fold(0.0, f64::max);
    let glyph_w = ui.p.text_width(glyph, style.typo);
    let gap = if right_hand { 10.0 } else { 6.0 };
    let row = Rect::new(right - key_w, mid - CARD_ROW / 2.0, key_w, CARD_ROW);
    ui.p.text_in(key, style.typo, style.ink, row, crate::ui::paint::Align::Center, crate::ui::paint::Truncate::Tail);
    let at = Rect::new(right - key_w - gap - glyph_w, row.y, glyph_w, CARD_ROW);
    ui.p.text_in(glyph, style.typo, style.ink, at, crate::ui::paint::Align::Center, crate::ui::paint::Truncate::Tail);
    if right_hand {
        let small = crate::ui::theme::Typo { size: 11.0, line: 11.0, weight: 600, ..style.typo };
        // Centred on the glyph's top right corner, over it.
        let r_w = ui.p.text_width("R", small);
        let corner = (at.x + (glyph_w + ui.p.text_width(glyph, style.typo)) / 2.0, mid - style.typo.size * 0.35);
        let (x, y) = (corner.0 - r_w * 0.3, corner.1 - small.line * 0.65);
        // A cut-out in the card's colour, so the R reads clear of the glyph's loop.
        let (cx, cy, radius) = (x + r_w / 2.0, y + small.line / 2.0, small.line * 0.55);
        ui.p.circle(crate::ui::geom::Point::new(cx, cy), radius, palette::GRAY_2);
        ui.p.text("R", small, style.ink, x, y);
    }
}

fn clipboard(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "clipboard", "Clipboard", x, y, w, |r| {
        let tip = Some("Pastes without fonts, colors or links");
        r.switch("Paste as plain text with ⇧⌥⌘V", tip, "tweaks.plain", tweak!(s, PastePlain), false);
        let tip = Some("Strips tags like utm_source from links you copy");
        r.switch("Remove tracking from copied links", tip, "tweaks.urls", tweak!(s, UrlCleaner), false);
    })
}

fn disk_images(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "opticaldiscdrive", "Disk images", x, y, w, |r| {
        let tip = Some("When you open a downloaded disk image, Palm asks whether to copy its app to Applications");
        r.switch("Offer to install the app in a disk image", tip, "tweaks.dmg", tweak!(s, DmgInstaller), false);
        if s.tweaks.has(Tweak::DmgInstaller) {
            r.switch("Move the download to the Trash", None, "tweaks.dmgtrash", tweak!(s, DmgTrashDownload), true);
        }
    })
}

fn sound(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "speaker.wave.3", "Sound", x, y, w, |r| {
        let tip = Some("If the volume is above the maximum when the Mac wakes or unlocks, Palm turns it down");
        r.switch("Limit volume after waking and unlocking", tip, "tweaks.volume", tweak!(s, VolumeLimit), false);
        if s.tweaks.has(Tweak::VolumeLimit) {
            let f = Fader { key: "tweaks.volumemax", symbol: "speaker.wave.3", name: "Maximum volume", value: s.tweaks.volume_max, min: VOLUME_MIN, step: VOLUME_STEP };
            r.add(|ui, x, y, w| fader(ui, &f, |v| change(move |s: &mut Settings| s.tweaks.volume_max = v), x, y, w));
        }
    })
}

fn finder(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "folder", "Finder", x, y, w, |r| {
        let tip = Some("Delete moves files to the Trash; in a text field, like a rename, it still deletes text");
        r.switch("Move to Trash with ⌫ instead of ⌘⌫", tip, "tweaks.finderdelete", tweak!(s, FinderDeleteTrashes), false);
        let tip = Some("Rename with ⇧Return or F2 instead");
        r.switch("Open files with Return", tip, "tweaks.finderreturn", tweak!(s, FinderReturnOpens), false);
        let tip = Some("In Columns view, each column fits its longest filename. Finder restarts to apply this");
        r.switch("Fit columns to filenames", tip, "tweaks.fincolumns", tweak!(s, FinderColumnWidths), false);
    })
}
