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
use crate::kit::{card_frame, card_head, cells, change, field, hairline, header as page_header, section, strings, tint_rect, SwitchCell as Switch, Rows, CARD_PAD, CARD_ROW, CARD_TINT_OUT, GUTTER, MAX_W, SUMMARY_H, TINT_RADIUS, TITLE_H, status_note, DETAIL_LINE};
use crate::app::App;
use crate::settings::Settings;
use crate::toggles::Toggle;
use crate::tweaks::{self, SuperModifiers, SuperSource, SuperTap, FOCUS_DELAYS, VOLUME_MIN, VOLUME_STEP};
use crate::ui::canvas::Surface;
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Path};
use crate::ui::motion;
use crate::ui::theme::{icon, palette, role, size, text, Color, Typo, Width};
use crate::ui::widgets::{allow_link, checkbox, raised, segments_at_right, sunken, write, write_width};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page::new(PageId::Tweaks, "Tweaks", "slider.horizontal.3", Group::Tools, render);

/// The keys' columns, `GUTTER` apart across and down.
const KEY_COLS: usize = 3;
/// A quick action's key: its height, the room inside it at either end, and its corners.
const KEY_H: f64 = 36.0;
const KEY_INSET: f64 = 12.0;
const KEY_RADIUS: f64 = 8.0;
/// Above and below the keys, inside their card.
const KEY_PAD: f64 = 12.0;
/// The round key in the header that edits Velm's menu.
const KEY: f64 = 32.0;
/// How long a finished action shows a check on its key.
const DONE_FOR: Duration = Duration::from_millis(1500);
/// The maximum volume's bar: its height, its corners, and the room round it in its row.
const FADER_H: f64 = 40.0;
const FADER_RADIUS: f64 = 10.0;
const FADER_ROW: f64 = FADER_H + 12.0;

thread_local! {
    /// Whether the last pass showed that the permission is missing.
    static MISSING: Cell<bool> = const { Cell::new(false) };
    /// Whether the quick actions show as the list that sets Velm's menu.
    static EDITING: Cell<bool> = const { Cell::new(false) };
    /// While a row of that list is dragged: its place, and how far down it the pointer took it.
    static DRAG: Cell<Option<(usize, f64)>> = const { Cell::new(None) };
    /// When each action last ran, for its key to show a check a moment.
    static RAN: RefCell<HashMap<Toggle, Instant>> = RefCell::new(HashMap::new());
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let missing = app.store.settings.tweaks.needs_accessibility() && !tweaks::trusted();
    // The permission was just given in System Settings: the tweaks that waited for it start.
    if MISSING.with(|m| m.replace(missing)) && !missing {
        tweaks::apply(&app.store.settings.tweaks);
    }
    let app = &*app;
    let w = w.min(MAX_W);
    let order = app.store.settings.toggles.grouped();
    let mut cy = y + header(ui, &order, x, y, w);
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
    let gap = icon::SMALL + 6.0 + ui.p.text_width(words, Typo::LABEL_13) + size::GAP_HALF;
    let top = y + (DETAIL_LINE - line_height(Typo::LABEL_14)) / 2.0;
    allow_link(ui, "tweaks.permission.open", "Open Accessibility settings", x + gap, top, None, action(|_| tweaks::open_accessibility_settings()));
    DETAIL_LINE
}

// MARK: Header

/// The page's name, a line saying how many switches are on, and at the right the key that edits
/// Velm's menu. Returns the height.
fn header(ui: &mut Ui, order: &[Toggle], x: f64, y: f64, w: f64) -> f64 {
    let switches: Vec<Toggle> = order.iter().copied().filter(|t| t.is_switch()).collect();
    let on = switches.iter().filter(|t| t.state() == Some(true)).count();
    let summary = format!("{on} of {} switch{} on", switches.len(), if switches.len() == 1 { "" } else { "es" });
    page_header(ui, PAGE.title, &summary, x, y, w, KEY + size::GAP_HALF);

    let editing = EDITING.with(Cell::get);
    let r = Rect::new(x + w - KEY, y + (TITLE_H - KEY) / 2.0, KEY, KEY);
    let flip = action(|_| EDITING.with(|e| e.set(!e.get())));
    let (hover, pressed) = ui.hit(id("tweaks.edit"), r, Some(flip));
    ui.tip(if editing { "Done" } else { "Edit Velm's menu" });
    let lit = ui.lit(hover);
    if pressed {
        sunken(ui, r, KEY / 2.0, palette::GRAY_3);
    } else {
        raised(ui, r, KEY / 2.0, palette::GRAY_3.mix(palette::GRAY_4, lit));
    }
    ui.p.stroke_round(r.inset(0.5, 0.5), KEY / 2.0 - 0.5, palette::GRAY_4.mix(palette::GRAY_5, lit), 1.0);
    let (symbol, ink) = if editing { ("checkmark", role::ACCENT) } else { ("slider.horizontal.3", palette::GRAY_10) };
    ui.p.symbol(symbol, icon::SIZE, ink, Point::new(r.mid_x(), r.mid_y()));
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
    if EDITING.with(Cell::get) {
        return menu_list(ui, order, |t| settings.shows_in_menu(t), x, y, w);
    }
    let (actions, switches): (Vec<Toggle>, Vec<Toggle>) = order.iter().partition(|t| !t.is_switch());
    let (ix, iw) = (x + CARD_PAD, w - CARD_PAD * 2.0);
    // The actions as keys in even columns; the switches as rows in two columns, each a name and
    // its switch, as the settings below are.
    let key_w = (iw - GUTTER * (KEY_COLS - 1) as f64) / KEY_COLS as f64;
    let key_rows = actions.len().div_ceil(KEY_COLS);
    let keys_h = if key_rows == 0 { 0.0 } else { KEY_PAD + key_rows as f64 * (KEY_H + GUTTER) - GUTTER + KEY_PAD };
    let switch_rows = switches.len().div_ceil(2);
    let h = CARD_ROW + keys_h + switch_rows as f64 * CARD_ROW;
    card_frame(ui, Rect::new(x, y, w, h), true);
    card_head(ui, "bolt", "Quick actions", None, x, y, w);
    hairline(ui, ix, y + CARD_ROW, iw);
    let top = y + CARD_ROW + KEY_PAD;
    for (i, t) in actions.iter().enumerate() {
        let (c, r) = (i % KEY_COLS, i / KEY_COLS);
        action_key(ui, *t, Rect::new(ix + c as f64 * (key_w + GUTTER), top + r as f64 * (KEY_H + GUTTER), key_w, KEY_H));
    }
    let items: Vec<Switch> = switches.iter().map(|t| switch_cell(*t)).collect();
    cells(ui, &items, ix, y + CARD_ROW + keys_h, iw);
    h
}

/// Whether the action ran in the last moment.
fn just_ran(t: Toggle) -> bool {
    RAN.with(|r| r.borrow().get(&t).is_some_and(|at| at.elapsed() < DONE_FOR))
}

/// What a quick action does on a click: a switch flips; an action runs, and its key shows a check
/// a moment.
fn run_action(t: Toggle) -> Action {
    action(move |app: &mut App| {
        t.run();
        if !t.is_switch() {
            RAN.with(|r| r.borrow_mut().insert(t, Instant::now()));
            // The check is taken down by a redraw once its moment has passed.
            crate::app::dispatch_after(DONE_FOR.as_secs_f64() + 0.1, || crate::app::post(|app| app.redraw(Surface::Page)));
        }
        app.refresh();
    })
}

/// An action as a key: its icon and its name on a raised surface, lighter under the pointer, sunk
/// while held. Once it has run, a mint check stands in for its icon a moment.
fn action_key(ui: &mut Ui, t: Toggle, r: Rect) {
    let (hover, pressed) = ui.hit(id(&format!("tweaks.quick.{}", t.raw())), r, Some(run_action(t)));
    if let Some(d) = t.description() {
        ui.tip(d);
    }
    let lit = ui.lit(hover);
    if pressed {
        sunken(ui, r, KEY_RADIUS, palette::GRAY_3);
    } else {
        raised(ui, r, KEY_RADIUS, palette::GRAY_4.mix(palette::GRAY_5, lit));
    }
    let center = Point::new(r.x + KEY_INSET + icon::SIZE / 2.0, r.mid_y());
    if just_ran(t) {
        ui.p.symbol("checkmark", icon::SIZE, role::ACCENT, center);
    } else {
        ui.p.symbol(t.symbol(), icon::SIZE, palette::GRAY_10, center);
    }
    let nx = r.x + KEY_INSET + icon::SIZE + size::UNIT * 2.0;
    let room = r.max_x() - KEY_INSET - nx;
    write(ui, key_style(ui, room), t.title(), Rect::new(nx, r.y, room, r.h), Align::Left);
}

/// The one style every key's name is set in: body text, in the narrower widths of the face if
/// the longest name needs them to fit `room`, so no name is cut and none is set apart.
fn key_style(ui: &Ui, room: f64) -> text::Style {
    let fits = |style| Toggle::ALL.iter().filter(|t| !t.is_switch()).all(|t| write_width(ui, style, t.title()) <= room);
    let mut style = text::BODY;
    for width in [Width::SemiCondensed, Width::Condensed] {
        if fits(style) {
            break;
        }
        style.typo.width = width;
    }
    style
}

/// A quick switch as a cell of its card's two columns; a click anywhere on it flips it.
fn switch_cell(t: Toggle) -> Switch<'static> {
    Switch { key: format!("tweaks.quick.{}", t.raw()), symbol: t.symbol(), name: t.title(), tip: t.description(), on: t.state().unwrap_or(false), enabled: true, click: run_action(t) }
}

/// The quick actions as Velm's menu, in a card: a tick for each the menu shows, in the menu's
/// order, which a row dragged to another place changes. A click on a row, without dragging, ticks
/// it. Returns the card's height.
///
/// Every row's region shares one id, so a press on one row and a release on another runs the
/// second's click (`app::pointer`); each click was made while the drag was drawn, so it knows
/// which row was taken. While dragging, the row taken follows the pointer, lifted, and the rest
/// slide to open its place.
fn menu_list(ui: &mut Ui, order: &[Toggle], in_menu: impl Fn(Toggle) -> bool, cx: f64, cy: f64, cw: f64) -> f64 {
    let n = order.len();
    let (x, w, top) = (cx + CARD_PAD, cw - CARD_PAD * 2.0, cy + CARD_ROW);
    let h = CARD_ROW + n as f64 * CARD_ROW;
    card_frame(ui, Rect::new(cx, cy, cw, h), true);
    card_head(ui, "slider.horizontal.3", "Velm's menu", None, cx, cy, cw);
    let note = "Tick, then drag into order";
    let nw = write_width(ui, text::META, note);
    write(ui, text::META, note, Rect::new(x + w - nw, cy, nw, CARD_ROW), Align::Right);
    if n == 0 {
        return CARD_ROW;
    }
    for k in 0..n {
        hairline(ui, x, top + k as f64 * CARD_ROW, w);
    }
    let taken = taken_row(ui, top, n);
    let from = taken.map(|(f, _)| f);
    // A row stays among its own kind: an action among the actions, a switch among the switches.
    let kind = from.map(|f| {
        let same: Vec<usize> = (0..n).filter(|&i| order[i].is_switch() == order[f].is_switch()).collect();
        (same[0], same[same.len() - 1])
    });
    let to = kind.zip(ui.mouse).map(|((lo, hi), m)| slot_at(m.y, top, n).clamp(lo, hi));

    // One region a slot, its click a drop there, or a tick when it is where the press began.
    let drag = id("tweaks.menu.drag");
    for k in 0..n {
        let moved = from.map(|f| order[f]);
        let target = order[kind.map_or(k, |(lo, hi)| k.clamp(lo, hi))];
        let (here, shown) = (order[k], in_menu(order[k]));
        let click = change(move |s| match (from, moved) {
            (Some(f), Some(t)) if f != k => s.toggles.place(t, target, k > f),
            _ => s.toggles.set_in_menu(here, !shown),
        });
        ui.hit(drag, Rect::new(x - CARD_TINT_OUT, top + k as f64 * CARD_ROW, w + CARD_TINT_OUT * 2.0, CARD_ROW), Some(click));
    }

    // Where each row is drawn: in order, or with the one taken moved to where it would drop.
    let mut shown_order: Vec<usize> = (0..n).collect();
    if let (Some(f), Some(to)) = (from, to) {
        let item = shown_order.remove(f);
        shown_order.insert(to, item);
    }
    for (slot, &i) in shown_order.iter().enumerate() {
        if from == Some(i) {
            continue;
        }
        let t = order[i];
        let slot_y = top + slot as f64 * CARD_ROW;
        let ry = ui.glide(id(&format!("tweaks.menu.y.{}", t.raw())), slot_y, motion::CONTROL);
        let hovered = taken.is_none() && ui.mouse.is_some_and(|m| m.y >= slot_y && m.y < slot_y + CARD_ROW && m.x >= x - CARD_TINT_OUT && m.x <= x + w + CARD_TINT_OUT);
        let lit = ui.lit(hovered);
        if lit > 0.0 {
            ui.p.fill_round(tint_rect(x, ry, w), TINT_RADIUS, palette::GRAY_4.alpha(lit));
        }
        menu_row(ui, t, in_menu(t), taken.is_none(), x, ry, w);
    }
    // The row taken, over the rest, kept within the list.
    if let (Some((f, grab)), Some(m)) = (taken, ui.mouse) {
        let t = order[f];
        let ry = (m.y - grab).clamp(top, top + (n - 1) as f64 * CARD_ROW);
        // Placed at once when it is let go, rather than gliding back from where it was.
        let _ = ui.glide(id(&format!("tweaks.menu.y.{}", t.raw())), ry, 0.0);
        raised(ui, tint_rect(x, ry, w), TINT_RADIUS, palette::GRAY_4);
        menu_row(ui, t, in_menu(t), false, x, ry, w);
    }
    h
}

/// The row of `n`, the first at `top`, that `py` is on; the nearest end's when it is past them.
fn slot_at(py: f64, top: f64, n: usize) -> usize {
    (((py - top) / CARD_ROW).floor().max(0.0) as usize).min(n - 1)
}

/// The row taken and where on it, while a press that began on a row is held.
fn taken_row(ui: &Ui, top: f64, n: usize) -> Option<(usize, f64)> {
    let held = ui.pressed == Some(id("tweaks.menu.drag"));
    let taken = if held {
        DRAG.with(Cell::get).or_else(|| ui.mouse.map(|m| (slot_at(m.y, top, n), m.y - top - slot_at(m.y, top, n) as f64 * CARD_ROW)))
    } else {
        None
    };
    DRAG.with(|d| d.set(taken));
    taken
}

/// One row of the menu list at y: its tick, its icon, its name, and the grip it is dragged by.
/// The tick takes its own click only where the row isn't being carried.
fn menu_row(ui: &mut Ui, t: Toggle, shown: bool, live: bool, x: f64, y: f64, w: f64) {
    let mid = y + CARD_ROW / 2.0;
    let tick = change(move |s| s.toggles.set_in_menu(t, !shown));
    let before = ui.hits.len();
    checkbox(ui, &format!("tweaks.menu.tick.{}", t.raw()), x, mid - size::TINY / 2.0, "", shown, true, tick);
    if !live {
        // Carried, its tick would sit under the pointer and take the drop: it is only drawn.
        ui.hits.truncate(before);
    }
    let ix = x + size::GAP + icon::SIZE / 2.0;
    ui.p.symbol(t.symbol(), icon::SIZE, if t.is_switch() { palette::GRAY_9 } else { palette::GRAY_10 }, Point::new(ix, mid));
    let nx = ix + icon::SIZE / 2.0 + size::GAP_HALF - 2.0;
    write(ui, text::BODY, t.title(), Rect::new(nx, y, x + w - GRIP - size::GAP_HALF - nx, CARD_ROW), Align::Left);
    grip(ui, x + w - GRIP, mid);
}

/// The width of a row's grip.
const GRIP: f64 = 8.0;

/// Six dots in two columns, `GRIP` wide from x, centred on `mid`: the place a row is dragged by.
fn grip(ui: &Ui, x: f64, mid: f64) {
    for (c, r) in (0..2).flat_map(|c| (0..3).map(move |r| (c, r))) {
        let center = Point::new(x + 1.5 + c as f64 * 5.0, mid - 5.0 + r as f64 * 5.0);
        ui.p.circle(center, 1.25, palette::GRAY_8);
    }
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

/// The loudest the volume may be after waking or unlocking, in steps of `VOLUME_STEP`: a fader as
/// wide as the card, filled in mint up to the value. A click or a drag anywhere on it sets the
/// value. The words and the number are ink on the fill and white off it.
fn max_volume_row(ui: &mut Ui, current: i64, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let bar = Rect::new(x, y + (FADER_ROW - FADER_H) / 2.0, w, FADER_H);
    let stops: Vec<i64> = (VOLUME_MIN..=100).step_by(VOLUME_STEP as usize).collect();
    let n = stops.len();
    let at = |px: f64| (((px - bar.x) / bar.w * 100.0 / VOLUME_STEP as f64).round() as i64 * VOLUME_STEP).clamp(VOLUME_MIN, 100);
    // Every stop's stretch of the bar shares one region's id, so a press on one stop and a release
    // on another picks the second (`app::pointer` runs the region let go over).
    let sid = id("tweaks.volumemax");
    let x_of = |v: i64| bar.x + bar.w * v as f64 / 100.0;
    let mut hover = false;
    for (i, v) in stops.iter().enumerate() {
        let from = if i == 0 { bar.x } else { x_of(*v - VOLUME_STEP / 2) };
        let to = if i + 1 == n { bar.max_x() } else { x_of(*v + VOLUME_STEP / 2) };
        let v = *v;
        let pick = change(move |s: &mut Settings| s.tweaks.volume_max = v);
        hover |= ui.hit(sid, Rect::new(from, bar.y, to - from, bar.h), Some(pick)).0;
    }
    // While held, the fill follows the pointer.
    let dragging = ui.pressed == Some(sid);
    let value = match ui.mouse {
        Some(m) if dragging => at(m.x),
        _ => current,
    };
    let shown = ui.glide(motion::key(sid, "at"), value as f64, motion::CONTROL);
    let fill_end = bar.x + bar.w * shown / 100.0;
    if !ui.dry() {
        sunken(ui, bar, FADER_RADIUS, palette::GRAY_3);
        let lit = ui.lit(hover || dragging);
        ui.p.save();
        ui.p.clip_path(&Path::round(bar, FADER_RADIUS));
        ui.p.fill_rect(Rect::new(bar.x, bar.y, fill_end - bar.x, bar.h), role::ACCENT.mix(palette::GRAY_10, lit * 0.12));
        ui.p.restore();
        // A short upright grip just inside the fill's end.
        if fill_end - bar.x > 16.0 {
            ui.p.fill_round(Rect::new(fill_end - 10.0, bar.mid_y() - 10.0, 3.0, 20.0), 1.5, palette::GRAY_0.alpha(0.4));
        }
    }
    // Drawn twice: gray 0 where it sits on the fill, white where it doesn't.
    let content = |ui: &Ui, ink: Color| {
        ui.p.symbol("speaker.wave.3", icon::SIZE, ink, Point::new(bar.x + CARD_PAD + icon::SIZE / 2.0, bar.mid_y()));
        let nx = bar.x + CARD_PAD + icon::SIZE + size::GAP_HALF - 2.0;
        write(ui, text::BODY.ink(ink), "Maximum volume", Rect::new(nx, bar.y, bar.w / 2.0, bar.h), Align::Left);
        let number = value.to_string();
        let (pw, nw) = (write_width(ui, text::META, "%"), write_width(ui, text::FIGURE, &number));
        write(ui, text::META.ink(ink), "%", Rect::new(bar.max_x() - CARD_PAD - pw, bar.y + 10.0, pw, 16.0), Align::Right);
        write(ui, text::FIGURE.ink(ink), &number, Rect::new(bar.max_x() - CARD_PAD - pw - 2.0 - nw, bar.y, nw, bar.h), Align::Right);
    };
    if !ui.dry() {
        for (clip, ink) in [(Rect::new(bar.x, bar.y, fill_end - bar.x, bar.h), palette::GRAY_0), (Rect::new(fill_end, bar.y, bar.max_x() - fill_end, bar.h), palette::GRAY_10)] {
            ui.p.save();
            ui.p.clip(clip);
            content(ui, ink);
            ui.p.restore();
        }
    }
    FADER_ROW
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
