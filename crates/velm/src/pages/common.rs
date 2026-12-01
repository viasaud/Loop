//! Pieces several pages share: how heavy a load is, app icons, the busiest-apps list, the lead
//! card of a hardware page.

use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::chart::load_color;
use crate::ui::theme::{metrics, series, shade, Color, Typo, Weight};
use crate::ui::widgets::{list_row, meter, quiet_row, rule, row_button};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::collections::HashMap;
use velm_core::link::PageId as Page;
use velm_core::models::{AppGroup, Snapshot};

// MARK: Load

pub fn cpu_capacity(s: &Snapshot) -> f64 {
    s.cpu.core_count() as f64 * 100.0
}

/// A process's CPU as a percent of the whole processor, rather than of one core.
pub fn cpu_share(percent_of_core: f64, s: &Snapshot) -> f64 {
    percent_of_core / cpu_capacity(s) * 100.0
}

/// A share of the Mac, always with two decimals.
pub fn percent_text(share: f64) -> String {
    format!("{:.2}%", if share.is_finite() { share.max(0.0) } else { 0.0 })
}

/// Too small to show, or not known.
pub fn is_idle(share: f64) -> bool {
    share.is_nan() || share < 0.005
}

/// What a full meter of an app's figure stands for.
/// For a rate, that is the busiest app's: only some of the traffic can be put down to an app,
/// so the meters compare the apps with one another.
pub fn full(column: AppMetric, s: &Snapshot) -> f64 {
    let busiest = || s.processes.apps.iter().map(|a| column.value(a)).fold(0.0, f64::max);
    match column {
        AppMetric::Cpu => cpu_capacity(s),
        AppMetric::Gpu => 100.0,
        AppMetric::Disk => busiest().max(64.0 * 1024.0),
        AppMetric::Network => busiest().max(16.0 * 1024.0),
        AppMetric::Power => busiest().max(0.5),
        _ => s.memory.total.max(1) as f64,
    }
}

/// Whether a list shows this figure as a rate (its meter against the busiest app) rather than
/// as a share of the Mac.
fn is_rate(column: AppMetric) -> bool {
    matches!(column, AppMetric::Disk | AppMetric::Network | AppMetric::Power)
}


/// One of an app's figures as a list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub text: String,
    pub fraction: f64,
    pub active: bool,
    pub color: Color,
}

pub fn figure(app: &AppGroup, column: AppMetric, s: &Snapshot) -> Figure {
    let fraction = (column.value(app) / full(column, s)).min(1.0);
    let share = fraction * 100.0;
    if is_rate(column) {
        // One app doing all of the traffic is no cause for alarm: a rate stays green.
        let active = column.value(app) >= column.floor();
        return Figure { text: column.text(app), fraction: if active { fraction } else { 0.0 }, active, color: crate::ui::theme::status::GOOD };
    }
    Figure { text: percent_text(share), fraction: if is_idle(share) { 0.0 } else { fraction }, active: !is_idle(share), color: load_color(fraction) }
}

/// The figure a list sorts by, rounded to what it shows: rows that read the same are a tie.
pub fn rank(app: &AppGroup, column: AppMetric, s: &Snapshot) -> f64 {
    (column.value(app) / full(column, s) * 10_000.0).round()
}

/// A tooltip that repeats a name only when the name is cut short where it is drawn: one that
/// says what the row already says in full is noise. Call right after the row's `hit`.
pub fn tip_if_cut(ui: &mut Ui, text: &str, typo: Typo, room: f64) {
    if ui.p.text_width(text, typo) > room {
        ui.tip(text);
    }
}

pub const COLUMNS: [AppMetric; 3] = [AppMetric::Cpu, AppMetric::Gpu, AppMetric::Memory];
pub const TICKS: usize = 16;
pub const METER_W: f64 = TICKS as f64 * 2.0 + (TICKS - 1) as f64 * 2.0;
pub const VALUE_W: f64 = 56.0;
pub const METER_GAP: f64 = 8.0;
pub const COLUMN_W: f64 = METER_W + METER_GAP + VALUE_W;
pub const COLUMN_GAP: f64 = 22.0;

pub fn column_title(c: AppMetric) -> &'static str {
    if c == AppMetric::Memory { "Memory" } else { c.label() }
}

/// A meter of discrete ticks: as many lit as the share they stand for.
pub fn tick_meter(ui: &Ui, fraction: f64, color: Color, x: f64, cy: f64, alpha: f64) {
    let lit = if fraction <= 0.0 { 0 } else { (fraction.min(1.0) * TICKS as f64).ceil() as usize }.min(TICKS);
    let tick = |i: usize| Rect::new(x + i as f64 * 4.0, cy - 7.0, 2.0, 14.0);
    ui.p.fill_rounds((0..lit).map(tick), 1.0, color.alpha(alpha));
    ui.p.fill_rounds((lit..TICKS).map(tick), 1.0, shade::TRACK.alpha(alpha));
}

/// A figure's column: its tick meter, then its share.
pub fn figure_cell(ui: &Ui, f: &Figure, x: f64, cy: f64, typo: Typo) {
    tick_meter(ui, f.fraction, f.color, x, cy, if f.active { 1.0 } else { 0.35 });
    let h = line_height(typo);
    ui.p.text_in(&f.text, typo, if f.active { shade::TEXT } else { shade::TEXT3 }, Rect::new(x + METER_W + METER_GAP, cy - h / 2.0, VALUE_W, h), Align::Right, Truncate::Tail);
}

/// Two trails added reading by reading, for a line of a total such as both directions of traffic.
pub fn sum(a: Vec<f64>, b: Vec<f64>) -> Vec<f64> {
    a.iter().zip(b.iter()).map(|(x, y)| x + y).collect()
}

// MARK: Icons

thread_local! {
    /// Each app's icon at each size it is drawn, as one small bitmap.
    static ICONS: RefCell<HashMap<(String, u64), Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

/// The bundle's own icon, or None when it has none and Finder would show a blank placeholder.
pub fn bundle_icon(path: &str, points: f64) -> Option<Retained<NSImage>> {
    let key = (path.to_string(), points.to_bits());
    if let Some(i) = ICONS.with(|c| c.borrow().get(&key).cloned()) {
        return i;
    }
    let info = velm_core::cf::read_plist_dict(&format!("{path}/Contents/Info.plist"));
    let has = info.is_some_and(|i| i.contains_key("CFBundleIconFile") || i.contains_key("CFBundleIconName") || i.contains_key("CFBundleIcons"));
    // The workspace's icon, which is what Finder shows (an asset catalog's, a custom one), kept
    // as one bitmap at the size it is drawn rather than every size it holds, up to 1024 pixels.
    let image = has.then(|| {
        let full = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        small_icon(&full, points).unwrap_or(full)
    });
    ICONS.with(|c| c.borrow_mut().insert(key, image.clone()));
    image
}

/// An icon as one bitmap of `points` at Retina resolution: the rendition the icon itself would
/// pick at that size, which for a small size is often simpler artwork than the large one.
fn small_icon(full: &NSImage, points: f64) -> Option<Retained<NSImage>> {
    use objc2_app_kit::{NSAffineTransformNSAppKitAdditions, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext};
    let pixels = (points * 2.0).round().max(1.0) as isize;
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            pixels,
            pixels,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }?;
    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    ctx.setImageInterpolation(objc2_app_kit::NSImageInterpolation::High);
    // Drawn as a Retina screen would: points scaled to pixels, so the icon picks its 2x rendition.
    let transform = objc2_foundation::NSAffineTransform::transform();
    transform.scaleBy(2.0);
    transform.concat();
    let r = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(points, points));
    full.drawInRect_fromRect_operation_fraction(r, NSRect::ZERO, objc2_app_kit::NSCompositingOperation::Copy, 1.0);
    NSGraphicsContext::restoreGraphicsState_class();
    rep.setSize(NSSize::new(points, points));
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(points, points));
    image.addRepresentation(&rep);
    Some(image)
}

/// An app's icon; background services and icon-less helpers get a quiet glyph instead.
pub fn app_icon(ui: &Ui, bundle: Option<&str>, x: f64, cy: f64, size: f64) {
    if let Some(img) = bundle.and_then(|b| bundle_icon(b, size)) {
        ui.p.image(&img, Rect::new(x, cy - size / 2.0, size, size), 1.0);
        return;
    }
    let s = size * 0.9;
    let r = Rect::new(x + (size - s) / 2.0, cy - s / 2.0, s, s);
    ui.p.fill_round(r, size * 0.26, shade::RAISED);
    ui.p.stroke_round(r, size * 0.26, shade::LINE, 1.0);
    ui.p.symbol("gearshape.fill", size * 0.44, Weight::Regular, shade::TEXT3, Point::new(r.mid_x(), r.mid_y()));
}

// MARK: Top apps

/// The apps using the most of one thing, busiest first. While the pointer is over the list
/// (`area`), the order holds still so a row does not move out from under it. `by_share` ranks
/// by the share of the Mac as a `figure` shows it, and leaves out apps that show as idle.
pub fn pick_top<'a>(app: &'a App, ui: &mut Ui, key: &str, metric: AppMetric, count: usize, area: Rect, by_share: bool) -> Vec<&'a AppGroup> {
    let all = &app.store.snapshot.processes.apps;
    let hovering = ui.hovered(area);
    let k = id(key);
    let held = if hovering { ui.state.held_order.get(&k).cloned() } else { None };
    let mut shown: Vec<&AppGroup> = Vec::new();
    if let Some(order) = &held {
        shown = order.iter().filter_map(|i| all.iter().find(|a| &a.id == i)).collect();
    }
    if shown.is_empty() && by_share {
        // Rounded to what the rows show, so rows that read the same tie and fall back to name.
        let s = &app.store.snapshot;
        let mut ranked: Vec<(&AppGroup, f64)> = all.iter().map(|a| (a, rank(a, metric, s))).filter(|(_, r)| *r > 0.0).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase())).then(a.0.id.cmp(&b.0.id)));
        shown = ranked.into_iter().take(count).map(|r| r.0).collect();
    } else if shown.is_empty() {
        let mut list: Vec<(&AppGroup, f64, String)> =
            all.iter().map(|a| (a, metric.value(a), metric.text(a))).filter(|(_, v, _)| *v >= metric.floor()).collect();
        list.sort_by(|a, b| {
            if a.2 != b.2 {
                return b.1.total_cmp(&a.1);
            }
            a.0.name.to_lowercase().cmp(&b.0.name.to_lowercase()).then(a.0.id.cmp(&b.0.id))
        });
        shown = list.into_iter().take(count).map(|l| l.0).collect();
    }
    if !ui.dry() {
        if hovering {
            ui.state.held_order.insert(k, shown.iter().map(|a| a.id.clone()).collect());
        } else {
            ui.state.held_order.remove(&k);
        }
    }
    shown
}

/// What a list says when no app is using any of this.
pub fn empty_text(app: &App, metric: AppMetric) -> String {
    let store = &app.store;
    if !store.has_data {
        return "Waiting for the first sample".into();
    }
    if metric == AppMetric::Network && !store.per_app_network_ready {
        // Per-app traffic is a difference between polls, and needs four before it is trusted.
        return format!("Collecting per-app traffic: sample {} of 4", store.per_app_network_ticks.min(4));
    }
    metric.empty_text().into()
}

/// The apps using the most of one thing: a compact table with a bar in each row.
pub fn top_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, count: usize, opens_window: bool, meter_w: f64, x: f64, y: f64, w: f64) -> f64 {
    let store = &app.store;
    let shown = pick_top(app, ui, key, metric, count, Rect::new(x - 6.0, y, w + 12.0, count as f64 * 33.0), false);
    let s = &store.snapshot;
    let top = shown.iter().map(|a| metric.value(a)).fold(0.0, f64::max);
    let scale = match metric {
        AppMetric::Cpu => top.max(50.0),
        AppMetric::Gpu => 100.0,
        AppMetric::Memory => top.max(s.memory.total as f64 * 0.15),
        AppMetric::Power => top.max(0.02),
        AppMetric::Disk => top.max(s.disk.read_rate + s.disk.write_rate).max(64.0 * 1024.0),
        AppMetric::Network => top.max(s.network.down_rate + s.network.up_rate).max(16.0 * 1024.0),
    };
    let mut cy = y;
    if shown.is_empty() {
        ui.p.text_in(&empty_text(app, metric), Typo::BODY, shade::TEXT2, Rect::new(x, cy, w, metrics::ROW_HEIGHT), Align::Left, Truncate::Tail);
        return metrics::ROW_HEIGHT;
    }
    for (i, a) in shown.iter().enumerate() {
        if i > 0 {
            rule(ui, x, cy, w);
            cy += 1.0;
        }
        let r = Rect::new(x - 6.0, cy, w + 12.0, metrics::ROW_HEIGHT);
        let app_id = a.id.clone();
        row_button(
            ui,
            &format!("{key}.{}", a.id),
            r,
            metrics::CHIP_RADIUS,
            shade::SELECTED,
            Some(action(move |app: &mut App| {
                app.store.reveal_app(&app_id);
                if opens_window {
                    app.show_window();
                }
            })),
        );
        let mid = cy + metrics::ROW_HEIGHT / 2.0;
        app_icon(ui, a.bundle_path.as_deref(), x, mid, 18.0);
        let vw = 70.0;
        let name_w = w - 18.0 - 9.0 - meter_w - 9.0 - vw - 9.0;
        ui.p.text_in(&a.name, Typo::ROW, shade::TEXT, Rect::new(x + 27.0, cy, name_w, metrics::ROW_HEIGHT), Align::Left, Truncate::Middle);
        meter(ui, Rect::new(x + w - vw - 9.0 - meter_w, mid - 1.5, meter_w, 3.0), metric.value(a) / scale, series::ONE);
        ui.p.text_in(&metric.text(a), Typo::BODY, shade::TEXT, Rect::new(x + w - vw, cy, vw, metrics::ROW_HEIGHT), Align::Right, Truncate::Tail);
        cy += metrics::ROW_HEIGHT;
    }
    cy - y
}

/// The apps using the most of one thing, as the Apps page lists them: icon, name, and the
/// figure as a tick meter with its share of the Mac. A row opens the app on the Apps page.
pub fn app_list(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, count: usize, x: f64, y: f64, w: f64) -> f64 {
    let shown = pick_top(app, ui, key, metric, count, Rect::new(x - 8.0, y, w + 16.0, count as f64 * metrics::LIST_PITCH), true);
    if shown.is_empty() {
        return quiet_row(ui, &empty_text(app, metric), x, y, w);
    }
    let s = &app.store.snapshot;
    rows(ui, shown, y, |ui, a, cy| app_row(app, ui, key, &a.id, a.bundle_path.as_deref(), &a.name, &figure(a, metric, s), None, x, cy, w))
}

/// An app's row on the app lists' grid: its icon, its name, and its figure as a tick meter in
/// the figure column. While the app runs, clicking the row opens it on the Apps page. `tip`
/// says more on hover; without one, the name does when it is cut short.
pub fn app_row(app: &App, ui: &mut Ui, key: &str, app_id: &str, bundle: Option<&str>, name: &str, f: &Figure, tip: Option<&str>, x: f64, y: f64, w: f64) {
    let (rh, col_x) = (metrics::LIST_ROW, x + w - COLUMN_W);
    let name_w = col_x - x - 30.0 - COLUMN_GAP;
    let aid = app_id.to_string();
    let click = app.store.app(app_id).is_some().then(|| action(move |app: &mut App| app.store.reveal_app(&aid)));
    list_row(ui, &format!("{key}.{app_id}"), x, y, w, click);
    match tip {
        Some(t) => ui.tip(t),
        None => tip_if_cut(ui, name, Typo::ROW, name_w),
    }
    let mid = y + rh / 2.0;
    app_icon(ui, bundle, x, mid, 20.0);
    ui.p.text_in(name, Typo::ROW, shade::TEXT, Rect::new(x + 30.0, y, name_w, rh), Align::Left, Truncate::Middle);
    figure_cell(ui, f, col_x, mid, Typo::BODY);
}

const CORE_CELL_MIN: f64 = 64.0 + COLUMN_W;
const CORE_COL_GAP: f64 = 32.0;

/// The least width that holds the cores in `cols` columns.
pub fn core_list_width(cols: usize) -> f64 {
    cols as f64 * CORE_CELL_MIN + (cols.saturating_sub(1)) as f64 * CORE_COL_GAP
}

/// The cores as the Apps page lists apps: each a name, a tick meter and its share, in the
/// colour of its load. Grouped by core type, fastest first, each group under a table head
/// naming it with its average; the rows flow into as many columns as fit.
/// With `clocks`, each group's head also gives the speed its cores ran at.
pub fn core_list(ui: &mut Ui, cores: &[velm_core::models::CoreLoad], clocks: &[velm_core::models::ClusterClock], x: f64, y: f64, w: f64) -> f64 {
    use velm_core::models::CoreKind;
    let (rh, group_gap) = (26.0, 22.0);
    let cols = (1..=3).rev().find(|n| core_list_width(*n) <= w).unwrap_or(1);
    let col_gap = CORE_COL_GAP;
    let cw = (w - col_gap * (cols - 1) as f64) / cols as f64;
    let mut kinds: Vec<CoreKind> = cores.iter().map(|c| c.kind).collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.rank()));
    kinds.dedup();
    let mut cy = y;
    for (gi, kind) in kinds.iter().enumerate() {
        // Each core keeps the kernel's logical CPU number (0 up), not a count within its group.
        let group: Vec<(usize, &velm_core::models::CoreLoad)> = cores.iter().enumerate().filter(|(_, c)| c.kind == *kind).collect();
        if gi > 0 {
            cy += group_gap;
        }
        let avg = group.iter().map(|(_, c)| c.total()).sum::<f64>() / group.len().max(1) as f64;
        // The group's name is the table's head, its average quietly after it, then its clock.
        let name = format!("{} cores ({})", kind.label(), group.len());
        let mut after = percent_text(avg * 100.0);
        let clock = clocks.iter().find(|c| c.kind == *kind);
        if let Some(c) = clock {
            after = format!("{after} · {}", velm_core::format::clock(c.mhz));
        }
        let (head, head_w) = table_head_with(ui, &name, &after, None, x, cy, w);
        if let Some(c) = clock {
            let tip = format!("{} cores averaged {} while running, of {} at most · IOReport CPU Core Performance States", kind.label(), velm_core::format::clock(c.mhz), velm_core::format::clock(c.max_mhz));
            ui.hit(id(&format!("cores.clock.{}", kind.label())), Rect::new(x, cy, head_w, 20.0), None);
            ui.tip(&tip);
        }
        cy += head;
        let rows = group.len().div_ceil(cols);
        for (i, (cpu, core)) in group.iter().enumerate() {
            // Down each column, then across, so the numbers read in order.
            let (col, row) = (i / rows, i % rows);
            let cx = x + col as f64 * (cw + col_gap);
            let ry = cy + row as f64 * rh;
            let load = core.total().clamp(0.0, 1.0);
            let share = load * 100.0;
            let f = Figure { text: percent_text(share), fraction: if is_idle(share) { 0.0 } else { load }, active: !is_idle(share), color: load_color(load) };
            ui.p.text_in(&format!("CPU {cpu}"), Typo::BODY, shade::TEXT2, Rect::new(cx, ry, cw - COLUMN_W - 8.0, rh), Align::Left, Truncate::Tail);
            figure_cell(ui, &f, cx + cw - COLUMN_W, ry + rh / 2.0, Typo::BODY);
        }
        cy += rows as f64 * rh;
    }
    cy - y
}

// MARK: Tables

/// The height of a `table_head`.
pub const TABLE_HEAD_H: f64 = 20.0 + 6.0 + 1.0 + 4.0;

/// How many rows run about as long as `h`, so a list beside a column ends level with it.
pub fn rows_level_with(h: f64) -> usize {
    ((h + metrics::LIST_PITCH - metrics::LIST_ROW) / metrics::LIST_PITCH).round().max(0.0) as usize
}

/// A table's head, as the Apps page and the Overview draw it: quiet column names over a
/// hairline. `right` names the figure column of an `app_list`. Returns `TABLE_HEAD_H`.
pub fn table_head(ui: &Ui, left: &str, right: Option<&str>, x: f64, y: f64, w: f64) -> f64 {
    let h = 20.0;
    let typo = Typo::CAPTION_STRONG;
    let ch = line_height(typo);
    ui.p.text(left, typo, shade::TEXT3, x, y + (h - ch) / 2.0);
    if let Some(r) = right {
        // Over the figure column's meter, where the Apps page puts it.
        ui.p.text(r, typo, shade::TEXT3, x + w - COLUMN_W, y + (h - ch) / 2.0);
    }
    rule(ui, x, y + h + 6.0, w);
    TABLE_HEAD_H
}

/// `table_head` with a figure quietly after the table's name, as the CPU page heads each kind
/// of core with its average. Returns the height, and the width of the name and figure.
pub fn table_head_with(ui: &Ui, name: &str, after: &str, right: Option<&str>, x: f64, y: f64, w: f64) -> (f64, f64) {
    let typo = Typo::CAPTION_STRONG;
    let nw = ui.p.text_width(name, typo);
    let aw = ui.p.text(after, typo, shade::TEXT2, x + nw + 8.0, y + (20.0 - line_height(typo)) / 2.0);
    (table_head(ui, name, right, x, y, w), nw + 8.0 + aw)
}

/// A table's rows, one per item, `LIST_ROW` tall and `LIST_PITCH` apart; `row` draws one at
/// its y. Returns their height: none for no items.
pub fn rows<T>(ui: &mut Ui, items: impl IntoIterator<Item = T>, y: f64, mut row: impl FnMut(&mut Ui, T, f64)) -> f64 {
    let mut cy = y;
    for item in items {
        row(ui, item, cy);
        cy += metrics::LIST_PITCH;
    }
    if cy > y { cy - y - (metrics::LIST_PITCH - metrics::LIST_ROW) } else { 0.0 }
}

/// A whole table: its head, then a row per item (see `rows`), or `empty` quietly in their
/// place when there are none. Returns the height.
pub fn table<T>(ui: &mut Ui, title: &str, right: Option<&str>, empty: &str, items: impl IntoIterator<Item = T>, x: f64, y: f64, w: f64, row: impl FnMut(&mut Ui, T, f64)) -> f64 {
    let head = table_head(ui, title, right, x, y, w);
    let body = rows(ui, items, y + head, row);
    head + if body > 0.0 || empty.is_empty() { body } else { quiet_row(ui, empty, x, y + head, w) }
}

/// Facts as a table on the app list's grid: each name quiet on the left, its value on the right.
pub fn fact_rows(ui: &mut Ui, title: &str, facts: &[(String, String)], x: f64, y: f64, w: f64) -> f64 {
    table(ui, title, None, "", facts, x, y, w, |ui, (name, value), cy| {
        let rh = metrics::LIST_ROW;
        let nw = ui.p.text_width(name, Typo::ROW).min(w * 0.4);
        ui.p.text_in(name, Typo::ROW, shade::TEXT2, Rect::new(x, cy, nw, rh), Align::Left, Truncate::Tail);
        let vx = x + nw + 16.0;
        ui.p.text_in(value, Typo::ROW, shade::TEXT, Rect::new(vx, cy, x + w - vx, rh), Align::Right, Truncate::Middle);
    })
}

/// A supporting figure for the headline row: its name small and quiet, the figure under it,
/// right-aligned to `x_right`. Returns its width.
pub fn side_stat(ui: &mut Ui, label: &str, value: &str, tip: Option<&str>, x_right: f64, y: f64) -> f64 {
    let lh = line_height(Typo::CAPTION);
    let vh = line_height(Typo::VALUE);
    let w = ui.p.text_width(label, Typo::CAPTION).max(ui.p.text_width(value, Typo::VALUE));
    ui.p.text_in(label, Typo::CAPTION, shade::TEXT3, Rect::new(x_right - w, y, w, lh), Align::Right, Truncate::Tail);
    ui.p.text_in(value, Typo::VALUE, shade::TEXT, Rect::new(x_right - w, y + lh + 4.0, w, vh), Align::Right, Truncate::Tail);
    if let Some(t) = tip {
        ui.hit(id(&format!("stat.{label}")), Rect::new(x_right - w, y, w, lh + 4.0 + vh), None);
        ui.tip(t);
    }
    w
}

/// The height of a `side_stat`.
pub fn side_stat_height() -> f64 {
    line_height(Typo::CAPTION) + 4.0 + line_height(Typo::VALUE)
}

/// The range choices as plain words; the chosen one sits on a soft pill.
pub fn range_tabs(ui: &mut Ui, page: Page, ranges: &[ChartRange], x_right: f64, y: f64, current: ChartRange) -> f64 {
    let typo = Typo::CAPTION_STRONG;
    let h = 24.0;
    let widths: Vec<f64> = ranges.iter().map(|r| ui.p.text_width(r.raw(), typo) + 18.0).collect();
    let total: f64 = widths.iter().sum::<f64>() + 2.0 * widths.len().saturating_sub(1) as f64;
    let mut cx = x_right - total;
    for (i, r) in ranges.iter().enumerate() {
        let rect = Rect::new(cx, y, widths[i], h);
        let range = *r;
        let (hover, _) = ui.hit(
            id(&format!("tabs.{}.{}", page.raw(), r.raw())),
            rect,
            Some(action(move |app: &mut App| {
                app.store.ranges.insert(page, range);
            })),
        );
        let chosen = *r == current;
        if chosen {
            ui.p.fill_round(rect, h / 2.0, shade::RAISED);
        }
        let color = if chosen { shade::TEXT } else if hover { shade::TEXT2 } else { shade::TEXT3 };
        ui.p.text_in(r.raw(), typo, color, rect, Align::Center, Truncate::Tail);
        cx += widths[i] + 2.0;
    }
    total
}
