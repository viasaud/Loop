//! Apps as the pages list them: each app's icon, its figures by metric, and the busiest apps by one
//! of them.

use super::*;
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::ctx::{Ui, action, id};
use crate::ui::geom::{Rect, Point};
use crate::ui::theme::{palette, metrics, Hue, HEALTHY_HUE};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::collections::HashMap;
use velm_core::models::{AppGroup, Snapshot};

pub fn cpu_capacity(s: &Snapshot) -> f64 {
    s.cpu.core_count() as f64 * 100.0
}

/// What a full meter of an app's figure stands for.
#[derive(Clone, Copy)]
enum Scale {
    /// A share of something the Mac has (its cores, its memory), shown as a load: yellow, then
    /// red, past the load thresholds.
    Share(fn(&Snapshot) -> f64),
    /// A rate against the busiest app's, and at least this much: only some of the traffic can be
    /// put down to an app, so the meters compare the apps with one another, in their hue.
    Busiest(f64),
}

/// Everything a list needs to know of a figure, one arm a figure, with no catch-all: a new one
/// says here what its meter measures against and what hue it takes, and borrows no other's.
fn spec(metric: AppMetric) -> (Hue, Scale) {
    match metric {
        AppMetric::Cpu => (HEALTHY_HUE, Scale::Share(cpu_capacity)),
        AppMetric::Gpu => (HEALTHY_HUE, Scale::Share(|_| 100.0)),
        AppMetric::Memory => (HEALTHY_HUE, Scale::Share(|s| s.memory.total.max(1) as f64)),
        AppMetric::Disk => (HEALTHY_HUE, Scale::Busiest(64.0 * 1024.0)),
        AppMetric::Network => (HEALTHY_HUE, Scale::Busiest(16.0 * 1024.0)),
    }
}

/// What a full meter of an app's figure stands for, in this snapshot.
pub fn full(column: AppMetric, s: &Snapshot) -> f64 {
    match spec(column).1 {
        Scale::Share(whole) => whole(s),
        Scale::Busiest(least) => s.processes.apps.iter().map(|a| column.value(a)).fold(0.0, f64::max).max(least),
    }
}

/// The hue an app's figure is drawn in: the healthy colour.
pub fn hue(metric: AppMetric) -> Hue {
    spec(metric).0
}

pub fn figure(app: &AppGroup, column: AppMetric, s: &Snapshot) -> MeterFigure {
    let fraction = (column.value(app) / full(column, s)).min(1.0);
    let share = fraction * 100.0;
    if matches!(spec(column).1, Scale::Busiest(_)) {
        // One app doing all of the traffic is no cause for alarm: a rate's meter keeps its hue.
        let active = column.value(app) >= column.floor();
        return MeterFigure { text: column.text(app), fraction: if active { fraction } else { 0.0 }, active, color: hue(column).main };
    }
    MeterFigure::load(percent_text(share), fraction, hue(column).main)
}

/// Two apps in the order of their names, ignoring case, then of their ids: without making a
/// lowercase copy of each name, as a sort compares the same rows many times.
pub fn by_name(a: &AppGroup, b: &AppGroup) -> std::cmp::Ordering {
    fn lower(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().flat_map(char::to_lowercase)
    }
    lower(&a.name).cmp(lower(&b.name)).then_with(|| a.id.cmp(&b.id))
}

/// The figure a list sorts by, rounded to what it shows: rows that read the same are a tie.
/// `scale` is the column's `full`, found once for the whole list.
pub fn rank(app: &AppGroup, column: AppMetric, scale: f64) -> f64 {
    (column.value(app) / scale * 10_000.0).round()
}

pub const COLUMNS: [AppMetric; 3] = [AppMetric::Cpu, AppMetric::Gpu, AppMetric::Memory];

pub fn column_title(c: AppMetric) -> &'static str {
    if c == AppMetric::Memory { "Memory" } else { c.label() }
}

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
    use objc2_app_kit::NSAffineTransformNSAppKitAdditions;
    let pixels = (points * 2.0).round().max(1.0) as isize;
    let rep = crate::ui::paint::bitmap(pixels, pixels, None, |ctx| {
        ctx.setImageInterpolation(objc2_app_kit::NSImageInterpolation::High);
        // Drawn as a Retina screen would: points scaled to pixels, so the icon picks its 2x rendition.
        let transform = objc2_foundation::NSAffineTransform::transform();
        transform.scaleBy(2.0);
        transform.concat();
        let r = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(points, points));
        full.drawInRect_fromRect_operation_fraction(r, NSRect::ZERO, objc2_app_kit::NSCompositingOperation::Copy, 1.0);
    })?;
    rep.setSize(NSSize::new(points, points));
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(points, points));
    image.addRepresentation(&rep);
    Some(image)
}

/// An app's icon; background services and icon-less helpers get a quiet glyph instead, drawn as
/// an icon of the same size so its box is a bundle icon's box (`placeholder_icon`).
pub fn app_icon(ui: &Ui, bundle: Option<&str>, x: f64, cy: f64, size: f64) {
    if let Some(img) = bundle.and_then(|b| bundle_icon(b, size)).or_else(|| placeholder_icon(size)) {
        ui.p.image(&img, Rect::new(x, cy - size / 2.0, size, size), 1.0);
    }
}

thread_local! {
    /// The glyph for an app without an icon, at each size and in each theme it is drawn in.
    static PLACEHOLDERS: RefCell<HashMap<u64, Option<Retained<NSImage>>>> = RefCell::new(HashMap::new());
}

/// The quiet glyph standing in for an app's icon, as one bitmap `points` across at Retina
/// resolution: a tile as big as the one inside a bundle's icon (824 of its 1,024 points, rounded
/// as the tile is) with the glyph as tall as the meters beside it, and the same clear margin
/// around it, so it lines up with real icons as one of them would.
fn placeholder_icon(points: f64) -> Option<Retained<NSImage>> {
    let key = points.to_bits();
    if let Some(i) = PLACEHOLDERS.with(|c| c.borrow().get(&key).cloned()) {
        return i;
    }
    let size = NSSize::new(points, points);
    let pixels = (points * 2.0).round().max(1.0) as isize;
    let image = crate::ui::paint::bitmap(pixels, pixels, Some(size), |_| {
        let p = crate::ui::paint::Painter::new(false);
        let s = (points * 0.8).round();
        let r = Rect::new((points - s) / 2.0, (points - s) / 2.0, s, s);
        let radius = (s * 0.225).round();
        p.fill_round(r, radius, palette::GRAY_2);
        p.stroke_round(r, radius, palette::GRAY_5, 1.0);
        p.symbol("gearshape.fill", points / 2.0, palette::GRAY_9, Point::new(r.mid_x(), r.mid_y()));
    })
    .map(|rep| {
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        image.addRepresentation(&rep);
        image
    });
    PLACEHOLDERS.with(|c| c.borrow_mut().insert(key, image.clone()));
    image
}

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
        // The scale is found once: for some figures it is the busiest app, a pass over them all.
        let scale = full(metric, &app.store.snapshot);
        let mut ranked: Vec<(&AppGroup, f64)> = all.iter().map(|a| (a, rank(a, metric, scale))).filter(|(_, r)| *r > 0.0).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| by_name(a.0, b.0)));
        shown = ranked.into_iter().take(count).map(|r| r.0).collect();
    } else if shown.is_empty() {
        let mut list: Vec<(&AppGroup, f64, String)> =
            all.iter().map(|a| (a, metric.value(a), metric.text(a))).filter(|(_, v, _)| *v >= metric.floor()).collect();
        list.sort_by(|a, b| {
            if a.2 != b.2 {
                return b.1.total_cmp(&a.1);
            }
            by_name(a.0, b.0)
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
        return "Waiting for the first reading".into();
    }
    if metric == AppMetric::Network && !store.app_traffic.ready() {
        // Per-app traffic is a difference between polls, and needs a few before it is trusted.
        let (so_far, needed) = store.app_traffic.progress();
        return format!("Measuring each app's traffic ({so_far} of {needed} readings)");
    }
    metric.empty_text().into()
}

/// The apps using the most of one thing, as the Apps page lists them: icon, name, and the
/// figure as a tick meter with its share of the Mac. A row opens the app on the Apps page.
pub fn app_list(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, count: usize, x: f64, y: f64, w: f64) -> f64 {
    let shown = pick_top(app, ui, key, metric, count, Rect::new(x - 8.0, y, w + 16.0, count as f64 * metrics::LIST_PITCH), true);
    if shown.is_empty() {
        return quiet_row(ui, &empty_text(app, metric), x, y, w);
    }
    let s = &app.store.snapshot;
    rows(ui, shown, y, |ui, a, cy| app_row(app, ui, key, &a.id, a.bundle_path.as_deref(), &a.name, &[figure(a, metric, s)], None, x, cy, w))
}

/// An app's row on the app lists' grid: its icon, its name, and its figures as tick meters in
/// the figure columns. While the app runs, clicking the row opens it on the Apps page. `tip`
/// says more on hover; without one, the name does when it is cut short.
pub fn app_row(app: &App, ui: &mut Ui, key: &str, app_id: &str, bundle: Option<&str>, name: &str, figures: &[MeterFigure], tip: Option<&str>, x: f64, y: f64, w: f64) {
    let aid = app_id.to_string();
    let click = app.store.app(app_id).is_some().then(|| action(move |app: &mut App| app.store.reveal_app(&aid)));
    let cells = figures.iter().cloned().map(Column::Figure).collect();
    table_row(ui, TableRow { key: format!("{key}.{app_id}"), lead: Lead::App(bundle), name, cells, tip: tip.map(str::to_owned), click, ..Default::default() }, x, y, w);
}
