//! What the hardware pages show over a long range, from the saved minutes: the moments along
//! the line named under it, and the apps that used the most over the range or in the minute
//! under the pointer.

use super::common::{app_row, cpu_capacity, percent_text, table, Figure};
use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{time_label, AXIS};
use crate::ui::ctx::Ui;
use crate::ui::theme::palette;
use velm_core::apphistory::AppUsage;
use velm_core::format as fmt;
use velm_core::time;

// MARK: Time axis

/// Quiet names under a long line for the moments a calendar or a clock would name, and "now"
/// at its end. Returns the height.
pub fn axis(ui: &mut Ui, window: f64, end: f64, x: f64, y: f64, w: f64) -> f64 {
    let h = 26.0;
    if ui.dry() {
        return h;
    }
    let start = end - window;
    let ty = y + 10.0;
    let now_w = ui.p.text_width("now", AXIS);
    let mut last_edge = x - 8.0;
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

// MARK: Apps over a range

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
    let f = Figure { text, fraction, active: fraction > 0.0, color: super::common::hue(metric).main };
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
