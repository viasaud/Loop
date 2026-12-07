//! What a hardware page shows over a long range, from the saved minutes: the moments along the
//! chart named under it, and the apps that used the most over the range or in the minute under the
//! pointer.

use super::*;
use crate::app::App;
use crate::store::{ChartRange, AppMetric};
use crate::ui::chart::{time_label, AXIS};
use crate::ui::ctx::Ui;
use crate::ui::theme::palette;
use velm_core::{format as fmt, time};
use velm_core::apphistory::AppUsage;

/// Quiet names under a long line for the moments a calendar or a clock would name, and "now"
/// at its end. Returns the height.
pub fn axis(ui: &mut Ui, window: f64, end: f64, x: f64, y: f64, w: f64) -> f64 {
    axis_named(ui, "", window, end, x, y, w)
}

/// `axis`, with `name` at its left first, in the same quiet words: the name of what hangs under
/// the middle of a `mirror_chart` above it. The clock's names keep clear of it.
pub fn axis_named(ui: &mut Ui, name: &str, window: f64, end: f64, x: f64, y: f64, w: f64) -> f64 {
    let h = 26.0;
    if ui.dry() {
        return h;
    }
    let start = end - window;
    let ty = y + 10.0;
    let now_w = ui.p.text_width("now", AXIS);
    let mut last_edge = x - 8.0;
    if !name.is_empty() {
        ui.p.text(name, AXIS, palette::GRAY_9, x, ty);
        last_edge = x + ui.p.text_width(name, AXIS);
    }
    {
        // Where the clock's names fall follows the time, not the layout.
        let _mute = crate::ui::guides::mute();
        for (at, label) in ticks(window, start) {
            let lx = x + (at - start) / window * w;
            let half = ui.p.text_width(&label, AXIS) / 2.0;
            if lx - half <= last_edge + 12.0 || lx + half >= x + w - now_w - 12.0 {
                continue;
            }
            ui.p.text(&label, AXIS, palette::GRAY_9, lx - half, ty);
            last_edge = lx + half;
        }
    }
    ui.p.text("now", AXIS, palette::GRAY_9, x + w - now_w, ty);
    h
}

fn ticks(window: f64, start: f64) -> Vec<(f64, String)> {
    let end = start + window;
    let days = window / 86400.0;
    let mut out = Vec::new();
    if days <= 1.0 {
        let every = if window <= 6.0 * 3600.0 { 1 } else { 4 };
        let mut t = time::start_of_hour(start) + 3600.0;
        while t < end {
            if time::hour(t) % every == 0 {
                out.push((t, time::format(t, "%H:%M")));
            }
            t = time::start_of_hour(t + 3700.0);
        }
        return out;
    }
    let mut t = time::add_days(time::start_of_day(start), 1);
    while t < end {
        if days <= 7.0 {
            // Each day named under its middle.
            out.push((t + 43200.0, time::format(t, "%a")));
        } else if days <= 31.0 {
            if time::weekday(t) == 2 {
                out.push((t, time::format(t, "%-d %b")));
            }
        } else if time::format(t, "%d") == "01" {
            out.push((t, time::format(t, "%b")));
        }
        t = time::add_days(t, 1);
    }
    out
}

/// What the saved minutes can rank apps by, for a page's figure; None when they keep nothing
/// of it (graphics, traffic) and the page lists the apps live instead.
fn usage_of(metric: AppMetric) -> Option<(&'static str, fn(&AppUsage) -> f64, fn(&AppUsage) -> String)> {
    match metric {
        AppMetric::Cpu => Some(("CPU time", |a| a.cpu_seconds, |a| if a.cpu_seconds < 60.0 { format!("{}s", a.cpu_seconds.round() as i64) } else { fmt::duration(a.cpu_seconds) })),
        AppMetric::Memory => Some(("Memory", |a| a.average_memory(), |a| fmt::bytes_f(a.average_memory()))),
        AppMetric::Disk => Some(("Disk", |a| a.disk_bytes, |a| fmt::storage(a.disk_bytes.max(0.0) as u64))),
        AppMetric::Gpu | AppMetric::Network => None,
    }
}

/// Whether the saved minutes can rank apps by this figure.
pub fn has_usage(metric: AppMetric) -> bool {
    usage_of(metric).is_some()
}

/// An app as `app_row` draws it, its figure as a tick meter against the busiest app's.
fn usage_row(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, app_id: &str, name: &str, text: String, fraction: f64, x: f64, y: f64, w: f64) {
    let f = MeterFigure { text, fraction, active: fraction > 0.0, color: hue(metric).main };
    app_row(app, ui, key, app_id, app_id.ends_with(".app").then_some(app_id), name, &[f], None, x, y, w);
}

/// The apps that used the most of a figure over a long range, as a table; while the pointer is
/// on the line, the apps busiest in the minute under it. Returns the height.
pub fn range_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, moment: Option<f64>, count: usize, x: f64, y: f64, w: f64) -> f64 {
    if let Some(m) = moment {
        return minute_apps(app, ui, key, metric, range, m, count, x, y, w);
    }
    let Some((title, value, text)) = usage_of(metric) else { return 0.0 };
    let all = app.store.app_usage(range);
    let mut ranked: Vec<&AppUsage> = all.iter().flatten().filter(|a| value(a) > 0.0).collect();
    ranked.sort_by(|a, b| value(b).total_cmp(&value(a)).then(a.name.cmp(&b.name)));
    ranked.truncate(count);
    let top = ranked.first().map_or(1.0, |a| value(a).max(f64::MIN_POSITIVE));
    let empty = if all.is_some() { format!("No app usage recorded in the last {}", range.raw()) } else { format!("Adding up the last {}", range.raw()) };
    table(ui, "Top apps", Some(title), &empty, ranked, x, y, w, |ui, a, cy| usage_row(app, ui, key, metric, &a.id, &a.name, text(a), value(a) / top, x, cy, w))
}

fn minute_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, moment: f64, count: usize, x: f64, y: f64, w: f64) -> f64 {
    let capacity = cpu_capacity(&app.store.snapshot);
    let finite = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let title = match metric {
        AppMetric::Memory => "Memory",
        AppMetric::Disk => "Disk",
        _ => "CPU",
    };
    // The processor as a share of the whole Mac, as the pages show it live.
    let mut apps: Vec<_> = app
        .store
        .apps_at(moment)
        .into_iter()
        .map(|a| {
            let (v, t) = match metric {
                AppMetric::Memory => (finite(a.memory), fmt::bytes_f(a.memory)),
                AppMetric::Disk => (finite(a.disk), fmt::rate(a.disk)),
                _ => {
                    let share = (finite(a.cpu) / capacity).min(1.0);
                    (if share < 0.00005 { 0.0 } else { share }, percent_text(share * 100.0))
                }
            };
            (a, v, t)
        })
        .filter(|(_, v, _)| *v > 0.0)
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    apps.truncate(count);
    let top = apps.first().map_or(1.0, |a| a.1.max(f64::MIN_POSITIVE));
    let head = format!("Top apps at {}", time_label(moment, range.seconds()));
    let empty = format!("No app usage recorded at {}", time::format(moment, "%H:%M"));
    table(ui, &head, Some(title), &empty, apps, x, y, w, |ui, (a, v, t), cy| usage_row(app, ui, key, metric, &a.id, &a.name, t, v / top, x, cy, w))
}

/// How many apps an apps card lists, in two columns.
const CARD_APPS: usize = 6;

/// One app as an apps card lists it.
struct Listed {
    id: String,
    bundle: Option<String>,
    name: String,
    value: String,
}

/// A card of the apps that used the most of `metric`: now, over the range, or in the minute at
/// `moment` (pointed at on the page's chart), the head saying which. Live and in a minute, each
/// figure is the app's share of the Mac; over a range, what the saved minutes add up. A row opens
/// the app on the Apps page. `key` names the card's rows. Returns the height.
#[allow(clippy::too_many_arguments)]
pub fn apps_card(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, moment: Option<f64>, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let (listed, aside_words, empty) = match (moment, usage_of(metric)) {
        (Some(m), _) => card_minute_apps(app, metric, range, m),
        (None, Some(usage)) if !range.is_live() => card_range_apps(app, metric, range, usage),
        _ => card_live_apps(app, ui, key, metric, x, y, w),
    };
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, crate::ui::theme::text::MUTED, &aside_words, right, mid);
    let head = Card::new("square.grid.2x2", "Apps").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        if listed.is_empty() {
            return note(ui, &empty, x, y, w);
        }
        let rows = listed
            .iter()
            .map(|a| {
                let mut row = Row::new(format!("{key}.app.{}", a.id), &a.name, a.value.clone());
                row.mark = Mark::App(a.bundle.as_deref());
                row.click = st.app(&a.id).is_some().then(|| a.id.clone()).map(|i| crate::ui::ctx::action(move |app: &mut App| app.store.reveal_app(&i)));
                row
            })
            .collect();
        row_columns(ui, rows, x, y, w)
    })
}

/// The apps now, by their share of the Mac, in an order held while the pointer is over them.
fn card_live_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, x: f64, y: f64, w: f64) -> (Vec<Listed>, String, String) {
    let s = &app.store.snapshot;
    let area = crate::ui::geom::Rect::new(x, y, w, CARD_ROW * (1 + CARD_APPS.div_ceil(2)) as f64);
    let shown = pick_top(app, ui, &format!("{key}.apps"), metric, CARD_APPS, area, true);
    let listed = shown.iter().map(|a| Listed { id: a.id.clone(), bundle: a.bundle_path.clone(), name: a.name.clone(), value: figure(a, metric, s).text }).collect();
    (listed, String::new(), empty_text(app, metric))
}

/// The apps by what the saved minutes add up over the range: CPU time, or memory on average.
fn card_range_apps(app: &App, metric: AppMetric, range: ChartRange, (_, value, text): (&str, fn(&AppUsage) -> f64, fn(&AppUsage) -> String)) -> (Vec<Listed>, String, String) {
    let all = app.store.app_usage(range);
    let mut ranked: Vec<&AppUsage> = all.iter().flatten().filter(|a| value(a) > 0.0).collect();
    ranked.sort_by(|a, b| value(b).total_cmp(&value(a)).then(a.name.cmp(&b.name)));
    let listed = ranked.iter().take(CARD_APPS).map(|a| Listed { id: a.id.clone(), bundle: a.id.ends_with(".app").then(|| a.id.clone()), name: a.name.clone(), value: text(a) }).collect();
    let empty = if all.is_some() { format!("No app usage recorded in the last {}", range.raw()) } else { format!("Adding up the last {}", range.raw()) };
    let words = match metric {
        AppMetric::Cpu => "CPU time",
        AppMetric::Disk => "Read and written",
        _ => "Average",
    };
    (listed, words.into(), empty)
}

/// The apps busiest in the minute at `moment`, by their share of the Mac.
fn card_minute_apps(app: &App, metric: AppMetric, range: ChartRange, moment: f64) -> (Vec<Listed>, String, String) {
    let s = &app.store.snapshot;
    let whole = match metric {
        AppMetric::Memory => s.memory.total.max(1) as f64,
        _ => cpu_capacity(s),
    };
    let finite = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    // A rate has no whole to be a share of: it is said as it is.
    let mut apps: Vec<_> = app
        .store
        .apps_at(moment)
        .into_iter()
        .map(|a| match metric {
            AppMetric::Disk => {
                let v = finite(a.disk);
                let text = fmt::rate(v);
                (a, v, text)
            }
            _ => {
                let share = (finite(if metric == AppMetric::Memory { a.memory } else { a.cpu }) / whole).min(1.0);
                let share = if share < 0.00005 { 0.0 } else { share };
                (a, share, percent_text(share * 100.0))
            }
        })
        .filter(|(_, v, _)| *v > 0.0)
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    let when = time_label(moment, range.seconds());
    let listed = apps.into_iter().take(CARD_APPS).map(|(a, _, value)| Listed { bundle: a.id.ends_with(".app").then(|| a.id.clone()), id: a.id, name: a.name, value }).collect();
    (listed, when, format!("No app usage recorded at {}", time::format(moment, "%H:%M")))
}
