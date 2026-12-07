//! Tweaks: a page that feels like a panel of hardware. A header with a live summary and a key that
//! edits Velm's menu; a card of quick actions, the actions as keys that sink when pressed and the
//! switches as rows in two columns, a name and its switch; then small changes to how the Mac behaves, one setting a row in a card,
//! a card for each group. Every row is a name on the left and its control on the right; what a row
//! does is said on hover, not under it. A row that is on or off switches with a click anywhere on
//! it. Settings that only matter while another is on sit indented under it, in muted text. The
//! key in the header turns the quick actions into one list where the person picks what Velm's menu shows
//! and in what order.
//!
//! The ones that watch input need the Accessibility permission, which a line at the top asks for
//! while one is on and it is missing.
use crate::kit::{action_keys, action_keys_height, card_frame, card_head, cells, change, fader, field, hairline, header as page_header, icon_key, reorder_list, section, strings, typo_width, ActionKey, Fader, Reorder, ReorderRow, SwitchCell as Switch, Rows, CARD_PAD, CARD_ROW, GUTTER, MAX_W, SUMMARY_H, TITLE_H, status_note, DETAIL_LINE};
use crate::app::App;
use crate::settings::Settings;
use crate::toggles::Toggle;
use crate::tweaks::{self, SuperModifiers, SuperSource, SuperTap, FOCUS_DELAYS, VOLUME_MIN, VOLUME_STEP};
use crate::ui::canvas::Surface;
use crate::ui::ctx::{action, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::line_height;
use crate::ui::theme::{icon, palette, role, size, Typo};
use crate::ui::widgets::{allow_link, segments_at_right};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page::new(PageId::Tweaks, "Tweaks", "slider.horizontal.3", Group::Tools, render);

/// The round key in the header that edits Velm's menu.
const KEY: f64 = 32.0;
/// How long a finished action shows a check on its key.
const DONE_FOR: Duration = Duration::from_millis(1500);
/// What the page keeps between passes.
#[derive(Default)]
pub struct TweaksState {
    /// Whether the last pass showed that the permission is missing.
    missing: bool,
    /// Whether the quick actions show as the list that sets Velm's menu.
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
    let w = w.min(MAX_W);
    let order = app.store.settings.toggles.grouped();
    let mut cy = y + header(ui, app, &order, x, y, w);
    if missing {
        cy += size::GAP_HALF;
        cy += permission_note(ui, x, cy, w);
    }
    // Between the header and the quick actions.
    cy += size::GAP_HALF + 4.0;
    cy += quick_actions(app, ui, &order, x, cy, w);
    let sections: [fn(&Settings, &mut Ui, f64, f64, f64) -> f64; 7] = [dock, mouse, keyboard, clipboard, disk_images, sound, finder];
    for section in sections {
        cy += GUTTER;
        cy += section(&app.store.settings, ui, x, cy, w);
    }
    cy - y
}

/// The line that says the tweaks that are on can't work yet, and the way to allow them.
fn permission_note(ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let words = "Velm needs Accessibility access for these tweaks";
    let tip = "macOS lets an app control the keyboard and mouse only after you allow it in Privacy & Security";
    status_note(ui, "tweaks.permission", role::WARNING, words, tip, x, y, w);
    let gap = icon::SMALL + 6.0 + typo_width(ui, words, Typo::LABEL_13) + size::GAP_HALF;
    let top = y + (DETAIL_LINE - line_height(Typo::LABEL_14)) / 2.0;
    allow_link(ui, "tweaks.permission.open", "Open Accessibility settings", x + gap, top, None, action(|_| tweaks::open_accessibility_settings()));
    DETAIL_LINE
}

// MARK: Header

/// The page's name, a line saying how many switches are on, and at the right the key that edits
/// Velm's menu. Returns the height.
fn header(ui: &mut Ui, app: &App, order: &[Toggle], x: f64, y: f64, w: f64) -> f64 {
    let switches: Vec<Toggle> = order.iter().copied().filter(|t| t.is_switch()).collect();
    let on = switches.iter().filter(|t| t.state(&app.store.toggles_seen) == Some(true)).count();
    let summary = format!("{on} of {} switch{} on", switches.len(), if switches.len() == 1 { "" } else { "es" });
    page_header(ui, PAGE.title, &summary, x, y, w, KEY + size::GAP_HALF);

    let editing = app.page_state.tweaks.editing;
    let r = Rect::new(x + w - KEY, y + (TITLE_H - KEY) / 2.0, KEY, KEY);
    let flip = action(|app: &mut App| app.page_state.tweaks.editing = !app.page_state.tweaks.editing);
    let (symbol, ink) = if editing { ("checkmark", role::ACCENT) } else { ("slider.horizontal.3", palette::GRAY_10) };
    icon_key(ui, "tweaks.edit", r, symbol, ink, if editing { "Done" } else { "Edit Velm's menu" }, flip);
    TITLE_H + SUMMARY_H
}

// MARK: Rows

/// How long the pointer rests before focus follows it.
fn delay(r: &mut Rows, current: i64) {
    let labels = strings(&["None", "0.1 s", "0.25 s", "0.5 s", "1 s"]);
    let at = FOCUS_DELAYS.iter().position(|d| *d == current).unwrap_or(2);
    r.row("tweaks.delay", "Delay", Some("How long the pointer rests on a window before it comes forward"), true, None, |ui, right, mid| {
        segments_at_right(ui, "tweaks.delay", right, mid, &labels, at, |i| change(move |s: &mut Settings| s.tweaks.focus_delay_ms = FOCUS_DELAYS[i]));
    });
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
    let keys: Vec<ActionKey> = actions.iter().map(|t| action_key(app, *t)).collect();
    let keys_h = action_keys_height(keys.len());
    let switch_rows = switches.len().div_ceil(2);
    let h = CARD_ROW + keys_h + switch_rows as f64 * CARD_ROW;
    card_frame(ui, Rect::new(x, y, w, h), true);
    card_head(ui, "bolt", "Quick actions", None, x, y, w);
    hairline(ui, ix, y + CARD_ROW, iw);
    action_keys(ui, &keys, ix, y + CARD_ROW, iw);
    let items: Vec<Switch> = switches.iter().map(|t| switch_cell(app, *t)).collect();
    cells(ui, &items, ix, y + CARD_ROW + keys_h, iw);
    h
}

/// Whether the action ran in the last moment.
fn just_ran(app: &App, t: Toggle) -> bool {
    app.page_state.tweaks.ran.get(&t).is_some_and(|at| at.elapsed() < DONE_FOR)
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

/// An action as a key: its icon, and a check in its place once it has run.
fn action_key(app: &App, t: Toggle) -> ActionKey<'static> {
    ActionKey { key: format!("tweaks.quick.{}", t.raw()), symbol: t.symbol(), done: just_ran(app, t), name: t.title(), tip: t.description(), click: run_action(t) }
}

/// A quick switch as a cell of its card's two columns; a click anywhere on it flips it.
fn switch_cell(app: &App, t: Toggle) -> Switch<'static> {
    Switch { key: format!("tweaks.quick.{}", t.raw()), symbol: t.symbol(), name: t.title(), tip: t.description(), on: t.state(&app.store.toggles_seen).unwrap_or(false), enabled: true, click: run_action(t) }
}

/// The quick actions as Velm's menu, in a card: a tick for each the menu shows, in the menu's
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
    let list = Reorder { key: "tweaks.menu", symbol: "slider.horizontal.3", title: "Velm's menu", note: "Tick, then drag into order", rows };
    let place = |from: usize, onto: usize, after: bool| {
        let (moved, target) = (order[from], order[onto]);
        change(move |s| s.toggles.place(moved, target, after))
    };
    reorder_list(ui, &list, &place, cx, cy, cw)
}

// MARK: Settings

fn dock(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "dock.rectangle", "Dock", None, x, y, w, |r| {
        let tip = Some("Click the front app's Dock icon to minimize its windows, and again to bring them back");
        r.switch("Minimize on Dock click", tip, "tweaks.dock", field!(s, tweaks.dock_minimize), false);
    })
}

fn mouse(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "cursorarrow", "Mouse and trackpad", None, x, y, w, |r| {
        let tip = Some("Windows come to the front as the pointer moves over them");
        r.switch("Focus follows mouse", tip, "tweaks.focus", field!(s, tweaks.focus_follows_mouse), false);
        if s.tweaks.focus_follows_mouse {
            delay(r, s.tweaks.focus_delay_ms);
            r.switch("Wait for the pointer to stop", Some("Skips windows the pointer only passes over"), "tweaks.focuswait", field!(s, tweaks.focus_wait_for_stop), true);
        }
        r.switch("Three-finger click or tap is a middle click", None, "tweaks.middle", field!(s, tweaks.middle_click), false);
    })
}

fn keyboard(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "keyboard", "Keyboard", None, x, y, w, |r| {
        let tip = Some("One key acts as several modifiers at once, for shortcuts no app uses");
        r.switch("Super key", tip, "tweaks.super", field!(s, tweaks.super_key), false);
        if s.tweaks.super_key {
            r.choice("Key", None, "tweaks.source", &SuperSource::ALL.map(SuperSource::label), &SuperSource::ALL, field!(s, tweaks.super_source), 0, true);
            r.choice("Holds", None, "tweaks.holds", &SuperModifiers::ALL.map(SuperModifiers::label), &SuperModifiers::ALL, field!(s, tweaks.super_modifiers), 0, true);
            let tip = Some("What the key does when you press and release it without another key");
            r.choice("Tapped alone", tip, "tweaks.tap", &SuperTap::ALL.map(SuperTap::label), &SuperTap::ALL, field!(s, tweaks.super_tap), 0, true);
        }
    })
}

fn clipboard(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "clipboard", "Clipboard", None, x, y, w, |r| {
        let tip = Some("Pastes without fonts, colors or links");
        r.switch("Paste as plain text with ⇧⌥⌘V", tip, "tweaks.plain", field!(s, tweaks.paste_plain), false);
        let tip = Some("Strips tags like utm_source from links you copy");
        r.switch("Remove tracking from copied links", tip, "tweaks.urls", field!(s, tweaks.url_cleaner), false);
    })
}

fn disk_images(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "opticaldiscdrive", "Disk images", None, x, y, w, |r| {
        let tip = Some("When you open a downloaded disk image, Velm asks whether to copy its app to Applications");
        r.switch("Offer to install the app in a disk image", tip, "tweaks.dmg", field!(s, tweaks.dmg_installer), false);
        if s.tweaks.dmg_installer {
            r.switch("Move the download to the Trash", None, "tweaks.dmgtrash", field!(s, tweaks.dmg_trash_download), true);
        }
    })
}

fn sound(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "speaker.wave.3", "Sound", None, x, y, w, |r| {
        let tip = Some("If the volume is above the maximum when the Mac wakes or unlocks, Velm turns it down");
        r.switch("Limit volume after waking and unlocking", tip, "tweaks.volume", field!(s, tweaks.volume_limit), false);
        if s.tweaks.volume_limit {
            r.add(|ui, x, y, w| max_volume_row(ui, s.tweaks.volume_max, x, y, w));
        }
    })
}

/// The loudest the volume may be after waking or unlocking, in steps of `VOLUME_STEP`.
fn max_volume_row(ui: &mut Ui, current: i64, x: f64, y: f64, w: f64) -> f64 {
    let f = Fader { key: "tweaks.volumemax", symbol: "speaker.wave.3", name: "Maximum volume", value: current, min: VOLUME_MIN, step: VOLUME_STEP };
    fader(ui, &f, |v| change(move |s: &mut Settings| s.tweaks.volume_max = v), x, y, w)
}

fn finder(s: &Settings, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    section(ui, "folder", "Finder", None, x, y, w, |r| {
        let tip = Some("Delete moves files to the Trash; in a text field, like a rename, it still deletes text");
        r.switch("Move to Trash with ⌫ instead of ⌘⌫", tip, "tweaks.finderdelete", field!(s, tweaks.finder_delete_trashes), false);
        let tip = Some("Rename with ⇧Return or F2 instead");
        r.switch("Open files with Return", tip, "tweaks.finderreturn", field!(s, tweaks.finder_return_opens), false);
        let tip = Some("In Columns view, each column fits its longest filename. Finder restarts to apply this");
        r.switch("Fit columns to filenames", tip, "tweaks.fincolumns", field!(s, tweaks.finder_column_widths), false);
    })
}
