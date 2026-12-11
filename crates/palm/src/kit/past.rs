//! What a hardware page shows over a long range, from the saved minutes: the moments along the
//! chart named under it, and the apps that used the most over the range or in the minute under the
//! pointer.

use crate::ui::geom::Slot;
use crate::ui::num::{fl, whole};
use super::{capitalized, other_unit, Card, card, note, Row, Lead, row_columns, CARD_ROW, pick_top, figure, empty_text, cpu_capacity, percent_text};
use palm_core::link::PageId;
use palm_core::models::AppGroup;
use crate::app::App;
use crate::store::{ChartRange, AppMetric};
use crate::kit::{time_label, AXIS};
use crate::ui::ctx::Ui;
use crate::ui::theme::palette;
use palm_core::{format as fmt, time};
use palm_core::apphistory::AppUsage;

/// Quiet names under a long line for the moments a calendar or a clock would name, and "now"
/// at its end. Returns the height.
pub fn axis(ui: &mut Ui, window: f64, end: f64, at: Slot) -> f64 {
    axis_named(ui, "", window, end, at)
}

/// `axis`, with `name` at its left first, in the same quiet words: the name of what hangs under
/// the middle of a `mirror_chart` above it. The clock's names keep clear of it.
pub fn axis_named(ui: &mut Ui, name: &str, window: f64, end: f64, Slot { x, y, w }: Slot) -> f64 {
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

/// Whether an app's id is the path of its bundle.
fn is_bundle(id: &str) -> bool {
    std::path::Path::new(id).extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

/// What the saved minutes can rank apps by, for a page's figure; None when they keep nothing
/// of it (graphics, traffic) and the page lists the apps live instead.
fn usage_of(metric: AppMetric) -> Option<(fn(&AppUsage) -> f64, fn(&AppUsage) -> String)> {
    match metric {
        AppMetric::Cpu => Some((|a| a.cpu_seconds, |a| if a.cpu_seconds < 60.0 { format!("{}s", whole(a.cpu_seconds.round())) } else { fmt::duration(a.cpu_seconds) })),
        AppMetric::Memory => Some((|a| a.average_memory(), |a| fmt::bytes_f(a.average_memory()))),
        AppMetric::Disk => Some((|a| a.disk_bytes, |a| fmt::storage(u64::try_from(whole(a.disk_bytes)).unwrap_or(0)))),
        AppMetric::Gpu | AppMetric::Network => None,
    }
}

/// How many apps an apps card lists, in two columns.
const CARD_APPS: usize = 6;

struct Listed {
    id: String,
    bundle: Option<String>,
    name: String,
    value: String,
    /// What the row says on hover.
    tip: Option<String>,
}

/// A card of the apps that used the most of `metric`: now, over the range, or in the minute at
/// `moment` (pointed at on the page's chart), the head saying which. Live and in a minute, each
/// figure is the app's share of the Mac; over a range, what the saved minutes add up. A row opens
/// the app on the Apps page. Returns the height.
pub fn apps_card(app: &App, ui: &mut Ui, metric: AppMetric, moment: Option<f64>, at: Slot) -> f64 {
    let st = &app.store;
    let page = match metric {
        AppMetric::Cpu => PageId::Cpu,
        AppMetric::Gpu => PageId::Gpu,
        AppMetric::Memory => PageId::Memory,
        AppMetric::Disk => PageId::Disk,
        AppMetric::Network => PageId::Network,
    };
    let (key, range) = (page.raw(), st.chart_range(page));
    let (listed, aside_words, empty) = match (moment, usage_of(metric)) {
        // The saved minutes keep no app's graphics or traffic: those cards stay on the apps now.
        (Some(m), _) if !matches!(metric, AppMetric::Gpu | AppMetric::Network) => card_minute_apps(app, metric, range, m),
        (None, Some(usage)) if !range.is_live() => card_range_apps(app, metric, range, usage),
        _ => card_live_apps(app, ui, key, metric, range, at),
    };
    let head = Card::new("square.grid.2x2", "Apps").tag(&aside_words, None);
    card(ui, &head, at, 0.0, |ui, at| {
        // The card always has the height of a full list, so a quit app, a first measurement or an
        // empty range moves nothing below it.
        let full = fl(CARD_APPS.div_ceil(2)) * CARD_ROW;
        if listed.is_empty() {
            return note(ui, &empty, at).max(full);
        }
        let rows = listed
            .iter()
            .map(|a| {
                let mut row = Row::valued(format!("{key}.app.{}", a.id), Lead::App(a.bundle.as_deref()), &a.name, a.value.clone());
                row.tip.clone_from(&a.tip);
                row.click = st.app(&a.id).is_some().then(|| a.id.clone()).map(|i| crate::ui::ctx::action(move |app: &mut App| app.store.reveal_app(&i)));
                row
            })
            .collect();
        row_columns(ui, rows, at).max(full)
    })
}

/// The apps now, by their share of the Mac, in an order held while the pointer is over them.
fn card_live_apps(app: &App, ui: &mut Ui, key: &str, metric: AppMetric, range: ChartRange, Slot { x, y, w }: Slot) -> (Vec<Listed>, String, String) {
    let s = &app.store.snapshot;
    let area = crate::ui::geom::Rect::new(x, y, w, CARD_ROW * fl(1 + CARD_APPS.div_ceil(2)));
    let shown = pick_top(app, ui, &format!("{key}.apps"), metric, CARD_APPS, area);
    let tip = |a: &AppGroup| (metric == AppMetric::Network).then(|| format!("{} in, {} out", capitalized(&other_unit(a.net_in_rate)), other_unit(a.net_out_rate)));
    let listed = shown.iter().map(|a| Listed { id: a.id.clone(), bundle: a.bundle_path.clone(), name: a.name.clone(), value: figure(a, metric, s).text, tip: tip(a) }).collect();
    // Traffic is measured only now, never saved: over a longer range the head says so.
    let when = if metric == AppMetric::Network && !range.is_live() { "Now" } else { "" };
    (listed, when.into(), empty_text(app, metric))
}

/// The apps by what the saved minutes add up over the range: CPU time, or memory on average.
fn card_range_apps(app: &App, metric: AppMetric, range: ChartRange, (value, text): (fn(&AppUsage) -> f64, fn(&AppUsage) -> String)) -> (Vec<Listed>, String, String) {
    let all = app.store.app_usage(range);
    let mut ranked: Vec<&AppUsage> = all.iter().flat_map(|u| u.iter()).filter(|a| value(a) > 0.0).collect();
    ranked.sort_by(|a, b| value(b).total_cmp(&value(a)).then(a.name.cmp(&b.name)));
    let listed = ranked.iter().take(CARD_APPS).map(|a| Listed { id: a.id.clone(), bundle: is_bundle(&a.id).then(|| a.id.clone()), name: a.name.clone(), value: text(a), tip: None }).collect();
    let empty = if all.is_some() { format!("No app usage recorded in the last {}", range.raw()) } else { format!("Adding up the last {}", range.raw()) };
    let words = match metric {
        AppMetric::Cpu => "CPU time",
        AppMetric::Disk => "Read and written",
        AppMetric::Gpu | AppMetric::Memory | AppMetric::Network => "Average",
    };
    (listed, words.into(), empty)
}

/// The apps busiest in the minute at `moment`, by their share of the Mac.
fn card_minute_apps(app: &App, metric: AppMetric, range: ChartRange, moment: f64) -> (Vec<Listed>, String, String) {
    let s = &app.store.snapshot;
    let whole = match metric {
        AppMetric::Memory => fl(s.memory.total.max(1)),
        AppMetric::Cpu | AppMetric::Gpu | AppMetric::Disk | AppMetric::Network => cpu_capacity(s),
    };
    let finite = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
    // A rate has no whole to be a share of: it is said as it is.
    let mut apps: Vec<_> = app
        .store
        .apps_at(moment)
        .into_iter()
        .map(|a| if metric == AppMetric::Disk {
            let v = finite(a.disk);
            let text = fmt::rate(v);
            (a, v, text)
        } else {
            let share = (finite(if metric == AppMetric::Memory { a.memory } else { a.cpu }) / whole).min(1.0);
            let share = if share < 0.00005 { 0.0 } else { share };
            (a, share, percent_text(share * 100.0))
        })
        .filter(|(_, v, _)| *v > 0.0)
        .collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    let when = time_label(moment, range.seconds());
    let listed = apps.into_iter().take(CARD_APPS).map(|(a, _, value)| Listed { bundle: is_bundle(&a.id).then(|| a.id.clone()), id: a.id, name: a.name, value, tip: None }).collect();
    (listed, when, format!("No app usage recorded at {}", time::format(moment, "%H:%M")))
}
