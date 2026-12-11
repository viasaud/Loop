//! The quit list's drawing: its ears, rows and button.

use super::{Align, App, Color, Content, Geo, Instant, Layout, Pid, Point, Rect, Stage, Trail, Typo, Ui, action, ear_figure, ears, figure_unit, icon, id, lit, motion, palette, panel_width, press, text, write, ICON_GAP, PANE_FIGURE, PANE_INSET, PANE_PAD, PANE_UNIT, QUIT_SYMBOL, RESIZE, TILE_RADIUS, UNIT_ALPHA};
use crate::ui::paint::Truncate;

/// The most apps shown, a row's height, the gap between rows, and how far a tint reaches past content.
const QUIT_MAX: usize = 10;
const QUIT_ROW_H: f64 = 30.0;
const QUIT_ROW_GAP: f64 = 2.0;
const QUIT_TINT: f64 = 8.0;
const QUIT_SIDE: f64 = PANE_PAD + QUIT_TINT;
/// The room for a row's CPU figure or Quit button, and the widest a name gets.
const QUIT_CPU_W: f64 = 64.0;
const QUIT_NAME_W: f64 = 240.0;
/// A row's Quit button: its height, the room beside the word, and its inset in the tint (so the
/// corner curves share a centre).
const QUIT_PILL_H: f64 = 22.0;
const QUIT_PILL_INSET: f64 = (QUIT_ROW_H - QUIT_PILL_H) / 2.0;
const QUIT_PILL_RADIUS: f64 = TILE_RADIUS - QUIT_PILL_INSET;
/// A row's icon and its gap to the name and figure; the Quit button's gap above and its height.
const QUIT_ICON: f64 = 20.0;
const QUIT_GAP: f64 = 8.0;
const QUIT_BUTTON_GAP: f64 = 10.0;
const QUIT_BUTTON_H: f64 = 34.0;
/// The empty list's words: their capitals' height and the air above them in their row.
/// Washes of white on the glass: a row's hover, buttons' fill, a held row's.
const WASH: Color = palette::GRAY_10.alpha(0.07);
const WASH_MID: Color = palette::GRAY_10.alpha(0.13);
const WASH_HIGH: Color = palette::GRAY_10.alpha(0.22);
/// After a quit from a row the rows slide up: no quit answers a click for this long.
const QUIT_GUARD: f64 = 0.4;

/// The quit list: its rows, the words saying none are open, and the Quit button with the ears'
/// figures (there while an app is), each with what just left it.
pub(super) struct QuitList {
    pub(super) rows: Trail<(usize, QuitRow)>,
    pub(super) empty: Trail<()>,
    pub(super) button: Trail<QuitButton>,
}

/// What the Quit button and the ears show: the apps it quits (the unspared), how many are listed,
/// and the memory the quit ones hold.
#[derive(Clone)]
pub(super) struct QuitButton {
    pub(super) label: Trail<String>,
    chosen: Vec<Pid>,
    listed: usize,
    memory: u64,
}

#[derive(Clone)]
pub(super) struct QuitRow {
    pub(super) pid: Pid,
    pub(super) name: String,
    pub(super) bundle: Option<String>,
    /// Its CPU in percent of the Mac, and its memory in bytes.
    pub(super) cpu: f64,
    pub(super) memory: u64,
}

fn open_apps(app: &App) -> Vec<QuitRow> {
    let snapshot = &app.store.snapshot;
    let capacity = crate::kit::cpu_capacity(snapshot).max(1.0);
    crate::toggles::quittable_apps()
        .iter()
        .filter(|a| !app.notch.asked.contains(&a.processIdentifier()))
        .map(|a| {
            let pid = a.processIdentifier();
            let group = snapshot.processes.apps.iter().find(|g| g.pids.contains(&pid));
            QuitRow {
                pid,
                name: a.localizedName().map(|n| n.to_string()).unwrap_or_default(),
                bundle: a.bundleURL().and_then(|u| u.path()).map(|p| p.to_string()),
                cpu: group.map_or(0.0, |g| g.cpu) / capacity * 100.0,
                memory: group.map_or(0, |g| g.memory),
            }
        })
        .collect()
}

impl Layout {
    pub(super) fn for_quit(app: &App, geo: Geo, before: Option<&Content>) -> Layout {
        let mut rows = app.notch.fake_apps.clone().unwrap_or_else(|| open_apps(app));
        let was = if let Some(Content::Quit(q)) = before { Some(q) } else { None };
        // Heaviest first, then kept in that order so rows never shuffle under the pointer.
        rows.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        if let Some(q) = was {
            let place = |pid: Pid| q.rows.live.iter().find(|(_, (_, r))| r.pid == pid).map_or(usize::MAX, |(_, (i, _))| *i);
            rows.sort_by_key(|r| place(r.pid));
        }
        rows.truncate(QUIT_MAX);
        let listed = rows.len().max(1);
        let list_h = if rows.is_empty() { 8.5 } else { listed as f64 * QUIT_ROW_H + (listed - 1) as f64 * QUIT_ROW_GAP };
        let button = if rows.is_empty() { 0.0 } else { QUIT_ROW_GAP + QUIT_BUTTON_GAP + QUIT_BUTTON_H };
        let h = geo.notch_h + PANE_PAD + list_h + button + PANE_PAD + PANE_INSET;
        // Names get their widest room whatever is open, so an app opening never widens the list.
        let content = QUIT_ICON + QUIT_GAP + QUIT_NAME_W + QUIT_GAP + QUIT_CPU_W;
        let w = panel_width(geo, content, QUIT_SIDE);
        let chosen: Vec<&QuitRow> = rows.iter().filter(|r| !app.notch.spared.contains(&r.pid)).collect();
        let label = quit_label(chosen.len(), rows.len());
        let was_label = was.and_then(|q| q.button.live.first()).map(|(_, b)| &b.label);
        let button = QuitButton { label: Trail::new(vec![(motion::key(id("notch.quit.label"), &label), label)], was_label), chosen: chosen.iter().map(|r| r.pid).collect(), listed: rows.len(), memory: chosen.iter().map(|r| r.memory).sum() };
        let button = if rows.is_empty() { Vec::new() } else { vec![(id("notch.quit.button"), button)] };
        let empty = if rows.is_empty() { vec![(id("notch.quit.empty"), ())] } else { Vec::new() };
        let entries = rows.into_iter().enumerate().map(|(i, r)| (motion::key(quit_row_id(r.pid), "here"), (i, r))).collect();
        let content = QuitList { rows: Trail::new(entries, was.map(|q| &q.rows)), empty: Trail::new(empty, was.map(|q| &q.empty)), button: Trail::new(button, was.map(|q| &q.button)) };
        Layout { geo, content: Content::Quit(content), w, h: h.ceil() }
    }
}

/// A CPU share with one decimal, and whether it is idle (under 0.05).
fn cpu_figure(percent: f64) -> (String, bool) {
    (format!("{:.1}", if percent < 0.05 { 0.0 } else { percent }), percent < 0.05)
}

/// The Quit button's words for `chosen` of `total` apps.
pub(super) fn quit_label(chosen: usize, total: usize) -> String {
    match chosen {
        0 => "Quit".to_owned(),
        n if n == total => "Quit All".to_owned(),
        1 => "Quit 1 App".to_owned(),
        n => format!("Quit {n} Apps"),
    }
}

pub(super) fn quit_row_id(pid: Pid) -> u64 {
    id(&format!("notch.quit.row.{pid}"))
}

/// The ears: the power symbol and the count of apps to quit at the left, their memory at the right.
/// `edges` are the list's left and right.
fn quit_ears(ui: &mut Ui, b: &QuitButton, (left, right): (f64, f64), st: Stage) {
    let Stage { geo, mid_x, w, alpha, .. } = st;
    let (count, (number, unit)) = (b.chosen.len(), palm_core::format::bytes_reading(b.memory));
    let figure = PANE_FIGURE.ink(palette::GRAY_10.alpha(alpha));
    ears(
        ui,
        geo,
        mid_x,
        w,
        0.0,
        |ui, ear| {
            ui.p.symbol(QUIT_SYMBOL, icon::SIZE, palette::GRAY_9.alpha(alpha), Point::new(left + QUIT_ICON / 2.0, ear.mid_y()));
            ear_figure(ui, (&count.to_string(), figure), ("", figure), ear, (left + QUIT_ICON / 2.0 + icon::SIZE / 2.0 + ICON_GAP, Align::Left));
        },
        |ui, ear| {
            ear_figure(ui, (&number, figure), (&unit, PANE_UNIT.ink(palette::GRAY_10.alpha(UNIT_ALPHA).alpha(alpha))), ear, (right, Align::Right));
        },
    );
}

/// The quit list: a row per app and the button under them. A tap on a row spares the app (it
/// dims); hovered, its figure gives way to a button quitting just it.
pub(super) fn draw_quit(ui: &mut Ui, app: &App, q: &QuitList, st: Stage) {
    let Stage { mid_x, w, dy, alpha, .. } = st;
    let side = QUIT_SIDE + PANE_INSET;
    let (left, right) = (mid_x - w / 2.0 + side, mid_x + w / 2.0 - side);
    let top = st.geo.notch_h + PANE_PAD + dy;
    q.empty.each(ui, |ui, (), strength, _| {
        write(ui, text::META.ink(palette::GRAY_10.alpha(0.8 * alpha * strength)), "No apps open", Rect::new(left, top - 10.5, right - left, QUIT_ROW_H), Align::Center);
    });
    let spared = &app.notch.spared;
    // Just after a quit from a row, the rows slide under the pointer: no quit answers yet.
    let guarded = app.notch.quit_guard.is_some_and(|until| Instant::now() < until);
    q.rows.each(ui, |ui, (i, row), strength, listed| {
        let pid = row.pid;
        let key = quit_row_id(pid);
        let alpha = alpha * strength;
        let place = top + *i as f64 * (QUIT_ROW_H + QUIT_ROW_GAP);
        let y = ui.slide(motion::key(key, "y"), place, RESIZE);
        // A row still sliding (an app opened or quit) is not where the pointer aimed: it quits nothing.
        let guarded = guarded || (y - place).abs() > 0.5;
        let cy = y + QUIT_ROW_H / 2.0;
        let tint = Rect::new(left - QUIT_TINT, y, right - left + QUIT_TINT * 2.0, QUIT_ROW_H);
        // A row on its way out takes no pointer.
        let (hover, held) = if listed {
            let flip = action(move |app: &mut App| {
                if !app.notch.spared.remove(&pid) {
                    app.notch.spared.insert(pid);
                }
                app.notch_relayout();
            });
            ui.hit(key, tint, Some(flip))
        } else {
            (false, false)
        };
        let hv = ui.fade(motion::key(key, "hover"), lit(hover), if hover { motion::APPEAR } else { motion::VANISH });
        let sp = ui.fade(motion::key(key, "spared"), lit(spared.contains(&pid)), motion::CONTROL);
        if hover {
            ui.p.fill_round(tint, TILE_RADIUS, if held { WASH_MID } else { WASH }.alpha(alpha));
        }
        let icon_rect = Rect::new(left, cy - QUIT_ICON / 2.0, QUIT_ICON, QUIT_ICON);
        if let Some(img) = row.bundle.as_deref().and_then(|b| crate::ui::icons::bundle(b, QUIT_ICON)).or_else(|| crate::ui::icons::placeholder(QUIT_ICON)) {
            ui.p.image(&img, icon_rect, (1.0 - (1.0 - 0.3) * sp) * alpha);
        }
        let name_x = left + QUIT_ICON + QUIT_GAP;
        let name_ink = palette::GRAY_10.mix(palette::GRAY_10.alpha(0.5), sp).alpha(alpha);
        write(ui, text::BODY.ink(name_ink), &row.name, Rect::new(name_x, y, (right - QUIT_CPU_W - name_x).max(0.0), QUIT_ROW_H), Align::Left);
        let (number, idle) = cpu_figure(row.cpu);
        let figure = (1.0 - hv) * alpha;
        let n_ink = if idle { palette::GRAY_10.alpha(0.6) } else { palette::GRAY_10 }.mix(palette::GRAY_10.alpha(0.5), sp);
        figure_unit(ui, (&number, text::BODY.ink(n_ink.alpha(figure))), ("%", text::META.ink(n_ink.alpha(UNIT_ALPHA).alpha(figure))), (right, Align::Right), (y, QUIT_ROW_H, 1.0));
        if listed && hv > 0.01 {
            let w = (ui.p.text_width("Quit", Typo::BUTTON_14) + 10.0 * 2.0).min(QUIT_CPU_W);
            quit_one(ui, pid, Rect::new(right + QUIT_TINT - QUIT_PILL_INSET - w, cy - QUIT_PILL_H / 2.0, w, QUIT_PILL_H), guarded, hv * alpha);
        }
    });
    q.button.each(ui, |ui, b, strength, listed| {
        quit_ears(ui, b, (left, right), Stage { alpha: alpha * strength, ..st });
        quit_button(ui, b, (left, right, top), listed.then_some(guarded), alpha * strength);
    });
}

/// The Quit button under the rows (`edges`: their left, right, top): a white wash turning red under
/// the pointer, fainter when nothing is chosen. `taken` is whether quits are guarded, or none when it
/// is on its way out and takes no pointer.
fn quit_button(ui: &mut Ui, b: &QuitButton, (left, right, top): (f64, f64, f64), taken: Option<bool>, alpha: f64) {
    let key = id("notch.quit.all");
    let place = top + b.listed as f64 * (QUIT_ROW_H + QUIT_ROW_GAP) + QUIT_BUTTON_GAP;
    let by = ui.slide(motion::key(key, "y"), place, RESIZE);
    let enabled = !b.chosen.is_empty();
    let chosen = b.chosen.clone();
    // Still sliding (a row came or went above it), it quits nothing.
    let click = (taken == Some(false) && enabled && (by - place).abs() <= 0.5).then(|| {
        action(move |app: &mut App| {
            app.notch.asked.extend(chosen.iter().copied());
            crate::toggles::quit_apps(chosen.clone());
            app.notch_close();
        })
    });
    let r = Rect::new(left - QUIT_TINT, by, right - left + QUIT_TINT * 2.0, QUIT_BUTTON_H);
    let (hover, pressed) = if taken.is_some() { ui.hit(key, r, click) } else { (false, false) };
    let hv = lit(hover && enabled);
    press(ui, key, pressed && enabled, r);
    let fill = if enabled { WASH_HIGH.mix(palette::VIVID_RED, hv) } else { WASH_MID };
    ui.p.fill_round(r, TILE_RADIUS, fill.alpha(alpha));
    let ink = if enabled { palette::GRAY_10 } else { palette::GRAY_10.alpha(0.5) };
    b.label.each(ui, |ui, label, strength, _| {
        ui.p.text_in(label, Typo::BUTTON_14, ink.alpha(alpha * strength), r, Align::Center, Truncate::Tail);
    });
    ui.p.restore();
}

/// A row's button quitting just its app, in `pill`. Registered after the row's region, so the
/// pointer on it hits this, even while `guarded` (when it does nothing). Quitting arms the slide.
fn quit_one(ui: &mut Ui, pid: Pid, pill: Rect, guarded: bool, alpha: f64) {
    let one = (!guarded).then(|| {
        action(move |app: &mut App| {
            app.notch.asked.insert(pid);
            app.notch.quit_guard = Some(Instant::now() + std::time::Duration::from_secs_f64(QUIT_GUARD));
            app.notch.tweens.arm_slide();
            crate::toggles::quit_apps(vec![pid]);
            app.notch_relayout();
        })
    });
    let key = id(&format!("notch.quit.one.{pid}"));
    let (hover, held) = ui.hit(key, pill, one);
    press(ui, key, held, pill);
    ui.p.fill_round(pill, QUIT_PILL_RADIUS, WASH_MID.mix(palette::VIVID_RED, lit(hover)).alpha(alpha));
    ui.p.text_in("Quit", Typo::BUTTON_14, palette::GRAY_10.alpha(alpha), pill, Align::Center, Truncate::Tail);
    ui.p.restore();
}
