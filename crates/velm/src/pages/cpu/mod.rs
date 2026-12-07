//! The CPU page: the load now and over the range, each cluster's cores, and the apps behind it,
//! in the shared page kit's cards. Top to bottom:
//!
//! - the load: the total, user and system shares, the load average and the CPU's power as a sheet
//!   of figures, then a chart of ticks over the range with user and system in each column, and
//!   the range's peak and average in the foot. Pointed at, the chart's moment fills the figures
//!   and the apps;
//! - a card for each cluster, its clock in the head and a cell for each core with a ladder;
//! - the apps that used the most, now, over the range, or in the minute pointed at.
//!
//! How busy the Mac and each core is comes from the kernel's tick counts, which is what Activity
//! Monitor shows and what the apps add up to, given to the precision the ticks have. While this
//! page is open, the chip's own counts (IOReport, on the 24 MHz timebase) add each core's clock
//! and whether an idle core was awake or asleep with its cluster.

use crate::kit::{cpu_capacity, empty_text, figure, percent_text, pick_top, range_tabs, CARD_ROW, GUTTER, MAX_W, aside, buckets, card, even_columns, foot_ends, note, row_columns, sheet, split_unit, tick_chart, tick_count, Card, SheetCell, TickColumn, Mark, Row, share_text, Stat, past, page_title};
use crate::app::App;
use crate::store::{AppMetric, ChartRange};
use crate::ui::chart::{load_color, time_label};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, text, HEALTHY_HUE};
use std::cell::Cell as Slot;
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::models::{ClusterClock, CoreKind, CoreLoad, CoreResidency};
use crate::pages::page::{Group, Page, Reads};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    figure: |st| velm_core::format::percent(st.snapshot.cpu.total()),
    reads: Reads { chip: Some(velm_core::ioreport::ChipPart::Cpu), ..Reads::NONE },
    explains: |alert| alert.starts_with("cpu."),
    ..Page::new(PageId::Cpu, "CPU", "cpu", Group::Hardware, render)
};

/// User time's colour, in the figures and the chart alike.
const USER: crate::ui::theme::Color = palette::SKY;
/// System time's colour.
const SYSTEM: crate::ui::theme::Color = palette::VIOLET;

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let cpu = &app.store.snapshot.cpu;
    let w = w.min(MAX_W);
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    let (load_h, moment) = load_card(app, ui, x, cy, w);
    cy += load_h + GUTTER;
    let clusters = clusters_in_order(&cpu.cores);
    for (gi, (cluster, kind)) in clusters.iter().enumerate() {
        let members: Vec<(usize, &CoreLoad)> = cpu.cores.iter().enumerate().filter(|(_, c)| c.cluster == *cluster).collect();
        let of_kind = clusters.iter().filter(|k| k.1 == *kind).count();
        let ordinal = clusters.iter().take(gi).filter(|k| k.1 == *kind).count();
        let top = cpu.clocks.iter().find(|c| c.kind == *kind);
        let name = cluster_name(*kind, ordinal, of_kind);
        cy += cluster_card(ui, *cluster, &name, &members, top, of_kind, x, cy, w) + GUTTER;
    }
    cy += apps_card(app, ui, moment, x, cy, w);
    cy - y
}

// MARK: Load

/// The chart's height, the row for its top's figure included.
const CHART_H: f64 = 96.0;
/// The narrowest a figure's cell gets before the sheet takes another row.
const FIGURE_CELL_MIN: f64 = 112.0;

/// The highest the chart's top goes to fit `peak` (0 to 1): a quarter, a half, or all of the CPU,
/// and a tenth when it is nearly idle.
fn chart_top(peak: f64) -> f64 {
    [0.1, 0.25, 0.5].into_iter().find(|t| peak <= *t).unwrap_or(1.0)
}

/// The load card: its figures, the chart and the foot. Returns its height and the moment pointed
/// at on the chart.
fn load_card(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let cpu = &st.snapshot.cpu;
    let range = st.chart_range(PageId::Cpu);
    let ranges = st.page_ranges(PageId::Cpu);
    let (window, end) = (range.seconds(), st.snapshot.date);
    let [peak, average] = Stat::peak_average(st, MetricKey::Cpu, range, share_text);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        range_tabs(ui, PageId::Cpu, &ranges, right, mid - 16.0, range);
    };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("cpu.average", "Average", &average.value, average.tip.as_deref()), ("cpu.peak", "Peak", &peak.value, peak.tip.as_deref())], x, y, w);
    };
    let mut head = Card::new("cpu", "Load").badge().foot(&foot);
    if ranges.len() > 1 {
        head = head.control(&control);
    }
    let moment = Slot::new(None);
    let h = card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let n = tick_count(w);
        let start = end - window;
        let user_points = st.series_steps(MetricKey::CpuUser, range, n * 4);
        let user = buckets(&user_points, start, end, n);
        let system = buckets(&st.series_steps(MetricKey::CpuSystem, range, n * 4), start, end, n);
        let totals: Vec<Option<f64>> = user.iter().zip(&system).map(|(u, s)| u.zip(*s).map(|(u, s)| u + s)).collect();
        let top = chart_top(totals.iter().flatten().copied().fold(0.0, f64::max));
        let columns: Vec<TickColumn> = user.iter().zip(&system).map(|(u, s)| u.zip(*s).map(|(u, s)| vec![(u / top, USER), (s / top, SYSTEM)])).collect();

        // The figures' height is the same at any moment, so the chart under them is drawn first
        // and they can show the moment it is pointed at.
        let now = load_cells(app, (cpu.user, cpu.system, None));
        let cols = even_columns(now.len(), w, FIGURE_CELL_MIN);
        let chart_y = y + ui.measure(|ui| sheet(ui, &now, cols, x, y, w)) + 16.0;
        let pointed = tick_chart(ui, "cpu.chart", &columns, &format!("{:.0}%", top * 100.0), x, chart_y, w, CHART_H);
        // The moment a column stands for is its last reading, so the apps of that minute are found.
        let at = pointed.and_then(|i| {
            let column_end = start + (i + 1) as f64 * window / n as f64;
            user_points.iter().rev().find(|p| p.date < column_end).map(|p| p.date)
        });
        if !ui.dry() {
            moment.set(at);
        }
        past::axis(ui, window, end, x, chart_y + CHART_H, w);
        let shown = match pointed {
            Some(i) => (user[i].unwrap_or(0.0), system[i].unwrap_or(0.0), at.map(|d| time_label(d, window))),
            None => (cpu.user, cpu.system, None),
        };
        sheet(ui, &load_cells(app, shown), cols, x, y, w);
        chart_y + CHART_H + 26.0 - y
    });
    (h, moment.get())
}

/// The load's figures: the total, user and system shares (at the moment pointed at, the total's
/// label saying when), the load average and the CPU's power.
fn load_cells(app: &App, (user, system, when): (f64, f64, Option<String>)) -> Vec<SheetCell> {
    let cpu = &app.store.snapshot.cpu;
    let total = (user + system).clamp(0.0, 1.0);
    let share = |label: &str, v: f64, ink| {
        let mut c = SheetCell::new(label, vec![split_unit(&share_text(v))]);
        c.meter = Some(vec![(v * 100.0, ink)]);
        c
    };
    let busy = load_color(HEALTHY_HUE.main, total);
    let mut total_cell = share(when.as_deref().unwrap_or("Total"), total, busy);
    total_cell.ink = busy;
    total_cell.tip = Some(format!("{} idle", share_text(1.0 - total)));
    let mut cells = vec![total_cell, share("User", user, USER), share("System", system, SYSTEM)];
    let cores = cpu.core_count().max(1) as f64;
    let mut load = SheetCell::new("Load average", vec![(format!("{:.2}", cpu.load1), String::new())]);
    load.meter = Some(vec![((cpu.load1 / cores).min(1.0) * 100.0, load_color(HEALTHY_HUE.main, cpu.load1 / cores))]);
    load.tip = Some(format!(
        "The number of threads running or waiting to run, averaged over the last minute. This Mac has {} cores. Over 5 minutes: {:.2}; over 15 minutes: {:.2}",
        cpu.core_count(),
        cpu.load5,
        cpu.load15
    ));
    cells.push(load);
    if let Some(p) = cpu.power {
        let mut power = SheetCell::new("Power", vec![split_unit(&fmt::power(p))]);
        power.tip = Some("The CPU's average power draw since the previous reading".into());
        cells.push(power);
    }
    cells
}

// MARK: Cores

/// The narrowest a core's cell gets before the cluster takes another row.
const CORE_CELL_MIN: f64 = 96.0;

/// A cluster's card: its name, its clock at the right of the head, and a cell for each core with
/// its share and a ladder of it. A cluster is what shares a clock and sleeps as one, so two
/// clusters of one kind are two cards: one asleep would otherwise look like idle cores of the
/// other. Cores in the kernel's CPU order (on Apple silicon the slower tier comes first), so they
/// read up from 0 as Activity Monitor's do. `top` gives the kind's top speed.
///
/// A cluster's clock comes from the chip's own counts (`CoreResidency`), which lag behind a core
/// that changes no state, so they are never used for how busy it was.
#[allow(clippy::too_many_arguments)]
fn cluster_card(ui: &mut Ui, cluster: u32, name: &str, members: &[(usize, &CoreLoad)], top: Option<&ClusterClock>, of_kind: usize, x: f64, y: f64, w: f64) -> f64 {
    let cores: Vec<&CoreLoad> = members.iter().map(|m| m.1).collect();
    let mhz = cluster_mhz(&cores, top, of_kind);
    let clock = cluster_clock(mhz, &cores);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        aside(ui, text::MUTED, &clock, right, mid);
        if let (Some(_), Some(t)) = (mhz, top) {
            let cw = crate::ui::widgets::write_width(ui, text::MUTED, &clock);
            ui.hit(id(&format!("cpu.cluster.{cluster}")), Rect::new(right - cw, mid - CARD_ROW / 2.0, cw, CARD_ROW), None);
            // The clock is already in the head: the tip says what it is and how high it can go.
            ui.tip(&format!("Average speed while running. Top speed: {}", fmt::clock(t.max_mhz)));
        }
    };
    let head = Card::plain(name).control(&control);
    let cells: Vec<SheetCell> = members.iter().map(|(cpu, core)| core_cell(*cpu, core)).collect();
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| sheet(ui, &cells, even_columns(cells.len(), w, CORE_CELL_MIN), x, y, w))
}

/// A core's cell: its share, in its load's colour and quiet when it reads as nothing, a ladder
/// of it, and its split and clock on hover.
fn core_cell(cpu: usize, core: &CoreLoad) -> SheetCell {
    let share = core.total().clamp(0.0, 1.0);
    let ink = if share < 0.005 { palette::GRAY_8 } else { load_color(HEALTHY_HUE.main, share) };
    let mut c = SheetCell::new(format!("CPU {cpu}"), vec![split_unit(&core_share_text(share))]);
    c.ink = if share < 0.005 { palette::GRAY_9 } else { palette::GRAY_10 };
    c.ladder = Some(((share * 10.0).round() as usize, ink));
    c.tip = core_tip(core);
    c
}

/// What a core's cell says on hover: its split and the clock it ran at. An idle core's split is
/// two zeros under the cell's own 0%, and a sleeping one's is said in its cluster's head.
fn core_tip(core: &CoreLoad) -> Option<String> {
    let clock = core.residency.as_ref().filter(|r| r.active > 0.0).and_then(|r| r.mhz).map(fmt::clock);
    let split = (core.total() >= 0.005).then(|| format!("{:.0}% user, {:.0}% system", core.user * 100.0, core.system * 100.0));
    match (split, clock) {
        (Some(s), Some(c)) => Some(format!("{s}, running at {c}")),
        (Some(s), None) => Some(s),
        (None, Some(c)) => Some(format!("Under 1% busy, running at {c}")),
        (None, None) => None,
    }
}

// MARK: Cluster logic

/// How busy a core was, to the whole percent: the kernel's ticks are 10 ms each, about a hundred
/// a core in a second, so a core's share is good to about 1% and no finer.
fn core_share_text(share: f64) -> String {
    format!("{:.0}%", share.clamp(0.0, 1.0) * 100.0)
}

/// Each cluster once, with its kind, in the order its first core comes.
fn clusters_in_order(cores: &[CoreLoad]) -> Vec<(u32, CoreKind)> {
    let mut clusters: Vec<(u32, CoreKind)> = Vec::new();
    for c in cores {
        if !clusters.iter().any(|k| k.0 == c.cluster) {
            clusters.push((c.cluster, c.kind));
        }
    }
    clusters
}

/// A cluster's name: its kind, numbered from 0 where the kind has more than one
/// ("Performance cluster 1"), or its kind's cores where it is the only one ("Super cores").
fn cluster_name(kind: CoreKind, ordinal: usize, of_kind: usize) -> String {
    if of_kind > 1 { format!("{} cluster {ordinal}", kind.label()) } else { format!("{} cores", kind.label()) }
}

/// A cluster's clock while running: its cores' clocks, each weighted by how long that core ran.
/// With none counted by the chip, its kind's clock (`top`) stands for it only when the kind has
/// no other cluster.
fn cluster_mhz(cores: &[&CoreLoad], top: Option<&ClusterClock>, of_kind: usize) -> Option<f64> {
    let counted: Vec<&CoreResidency> = cores.iter().filter_map(|c| c.residency.as_ref()).collect();
    if counted.is_empty() {
        return top.filter(|_| of_kind == 1).map(|c| c.mhz);
    }
    let running: f64 = counted.iter().filter(|r| r.mhz.is_some()).map(|r| r.active).sum();
    (running > 0.0).then(|| counted.iter().filter_map(|r| r.mhz.map(|m| m * r.active)).sum::<f64>() / running)
}

/// What a cluster's head says at its right: its clock while running, "Asleep" when every core
/// slept through most of the reading, else nothing while the chip's counts haven't come in.
fn cluster_clock(mhz: Option<f64>, cores: &[&CoreLoad]) -> String {
    let asleep = !cores.is_empty() && cores.iter().all(|c| c.residency.as_ref().is_some_and(|r| r.down >= 0.5));
    match mhz {
        Some(m) => fmt::clock(m),
        None if asleep => "Asleep".into(),
        None => String::new(),
    }
}

// MARK: Apps

/// How many apps the card lists, in two columns.
const APP_ROWS: usize = 6;

/// One app as the card lists it.
struct Listed {
    id: String,
    bundle: Option<String>,
    name: String,
    value: String,
}

/// The apps that used the most CPU: now, over the range, or in the minute under the pointer.
/// The head says which. Returns the card's height.
fn apps_card(app: &App, ui: &mut Ui, moment: Option<f64>, x: f64, y: f64, w: f64) -> f64 {
    let st = &app.store;
    let range = st.chart_range(PageId::Cpu);
    let (listed, aside_words, empty) = match moment {
        Some(m) => minute_apps(app, range, m),
        None if !range.is_live() => range_apps(app, range),
        None => live_apps(app, ui, x, y, w),
    };
    let control = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, &aside_words, right, mid);
    let head = Card::new("square.grid.2x2", "Apps").control(&control);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        if listed.is_empty() {
            return note(ui, &empty, x, y, w);
        }
        let rows = listed
            .iter()
            .map(|a| {
                let mut row = Row::new(format!("cpu.app.{}", a.id), &a.name, a.value.clone());
                row.mark = Mark::App(a.bundle.as_deref());
                row.click = st.app(&a.id).is_some().then(|| a.id.clone()).map(|i| action(move |app: &mut App| app.store.reveal_app(&i)));
                row
            })
            .collect();
        row_columns(ui, rows, x, y, w)
    })
}

/// The apps now, by their share of the whole CPU, in an order held while the pointer is over them.
fn live_apps(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> (Vec<Listed>, String, String) {
    let s = &app.store.snapshot;
    let area = Rect::new(x, y, w, CARD_ROW * (1 + APP_ROWS.div_ceil(2)) as f64);
    let shown = pick_top(app, ui, "cpu.apps", AppMetric::Cpu, APP_ROWS, area, true);
    let listed = shown.iter().map(|a| Listed { id: a.id.clone(), bundle: a.bundle_path.clone(), name: a.name.clone(), value: figure(a, AppMetric::Cpu, s).text }).collect();
    (listed, String::new(), empty_text(app, AppMetric::Cpu))
}

/// The apps by the CPU time they used over the range.
fn range_apps(app: &App, range: ChartRange) -> (Vec<Listed>, String, String) {
    let all = app.store.app_usage(range);
    let mut ranked: Vec<_> = all.iter().flatten().filter(|a| a.cpu_seconds > 0.0).collect();
    ranked.sort_by(|a, b| b.cpu_seconds.total_cmp(&a.cpu_seconds).then(a.name.cmp(&b.name)));
    let listed = ranked.iter().take(APP_ROWS).map(|a| Listed { id: a.id.clone(), bundle: a.id.ends_with(".app").then(|| a.id.clone()), name: a.name.clone(), value: cpu_time_text(a.cpu_seconds) }).collect();
    let empty = if all.is_some() { format!("No app usage recorded in the last {}", range.raw()) } else { format!("Adding up the last {}", range.raw()) };
    (listed, "CPU time".into(), empty)
}

/// The apps busiest in the minute at `moment`, by their share of the whole CPU.
fn minute_apps(app: &App, range: ChartRange, moment: f64) -> (Vec<Listed>, String, String) {
    let capacity = cpu_capacity(&app.store.snapshot);
    let mut apps: Vec<_> = app.store.apps_at(moment).into_iter().map(|a| {
        let share = if a.cpu.is_finite() { (a.cpu.max(0.0) / capacity).min(1.0) } else { 0.0 };
        (a, share)
    }).filter(|(_, s)| *s >= 0.00005).collect();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1));
    let when = time_label(moment, range.seconds());
    let listed = apps.into_iter().take(APP_ROWS).map(|(a, s)| Listed { bundle: a.id.ends_with(".app").then(|| a.id.clone()), id: a.id, name: a.name, value: percent_text(s * 100.0) }).collect();
    (listed, when, format!("No app usage recorded at {}", velm_core::time::format(moment, "%H:%M")))
}

/// CPU time as the apps card writes it: seconds under a minute, else as a duration.
fn cpu_time_text(seconds: f64) -> String {
    if seconds < 60.0 { format!("{}s", seconds.round() as i64) } else { fmt::duration(seconds) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core(kind: CoreKind, cluster: u32, busy: f64, residency: Option<CoreResidency>) -> CoreLoad {
        CoreLoad { kind, cluster, user: busy * 0.75, system: busy * 0.25, residency }
    }

    fn counted(active: f64, down: f64, mhz: Option<f64>) -> Option<CoreResidency> {
        Some(CoreResidency { active, down, mhz, span: 1.0 })
    }

    #[test]
    fn a_cores_figure_keeps_the_precision_its_ticks_have() {
        // A core's hundred ticks a second: whole percents.
        assert_eq!(core_share_text(0.123_456), "12%");
        assert_eq!(core_share_text(0.004), "0%");
        assert_eq!(core_share_text(1.2), "100%");
        assert_eq!(core_share_text(-0.1), "0%");
    }

    #[test]
    fn a_cores_tip_gives_its_split_and_the_clock_it_ran_at() {
        let ran = core(CoreKind::Performance, 0, 0.2, counted(0.3, 0.0, Some(2170.0)));
        let woke = core(CoreKind::Performance, 0, 0.0, counted(0.1, 0.0, Some(1000.0)));
        let slept = core(CoreKind::Performance, 0, 0.0, counted(0.0, 0.9, None));
        let uncounted = core(CoreKind::Performance, 0, 0.2, None);
        assert_eq!(core_tip(&ran).as_deref(), Some(format!("15% user, 5% system, running at {}", fmt::clock(2170.0)).as_str()));
        assert_eq!(core_tip(&woke).as_deref(), Some(format!("Under 1% busy, running at {}", fmt::clock(1000.0)).as_str()));
        // A sleeping core's state is in its cluster's head; an uncounted one gives its split only.
        assert_eq!(core_tip(&slept), None);
        assert_eq!(core_tip(&uncounted).as_deref(), Some("15% user, 5% system"));
    }

    #[test]
    fn a_cluster_says_it_slept_only_when_every_core_did() {
        let slept = core(CoreKind::Performance, 0, 0.0, counted(0.0, 0.9, None));
        let awake = core(CoreKind::Performance, 0, 0.0, counted(0.0, 0.1, None));
        assert_eq!(cluster_clock(None, &[&slept, &slept]), "Asleep");
        assert_eq!(cluster_clock(None, &[&slept, &awake]), "");
        assert_eq!(cluster_clock(None, &[]), "");
        assert_eq!(cluster_clock(Some(2880.0), &[&slept]), fmt::clock(2880.0));
    }

    #[test]
    fn the_charts_top_is_the_first_step_over_its_highest_column() {
        assert_eq!(chart_top(0.0), 0.1);
        assert_eq!(chart_top(0.1), 0.1);
        assert_eq!(chart_top(0.19), 0.25);
        assert_eq!(chart_top(0.3), 0.5);
        assert_eq!(chart_top(0.51), 1.0);
    }

    #[test]
    fn cpu_time_reads_in_seconds_under_a_minute() {
        assert_eq!(cpu_time_text(4.4), "4s");
        assert_eq!(cpu_time_text(59.4), "59s");
        assert_eq!(cpu_time_text(3600.0), fmt::duration(3600.0));
    }

    #[test]
    fn clusters_come_in_cpu_order_and_two_of_a_kind_are_numbered() {
        use CoreKind::*;
        let cores = [core(Performance, 0, 0.0, None), core(Performance, 0, 0.0, None), core(Performance, 1, 0.0, None), core(SuperCore, 2, 0.0, None)];
        assert_eq!(clusters_in_order(&cores), vec![(0, Performance), (1, Performance), (2, SuperCore)]);
        assert_eq!(cluster_name(Performance, 1, 2), "Performance cluster 1");
        assert_eq!(cluster_name(SuperCore, 0, 1), "Super cores");
        assert_eq!(cluster_name(Efficiency, 0, 1), "Efficiency cores");
    }

    #[test]
    fn a_clusters_clock_weighs_each_core_by_how_long_it_ran() {
        let a = core(CoreKind::Performance, 0, 0.5, counted(0.6, 0.0, Some(3000.0)));
        let b = core(CoreKind::Performance, 0, 0.1, counted(0.2, 0.0, Some(1000.0)));
        // (0.6 × 3000 + 0.2 × 1000) / 0.8, not the plain mean of 2000.
        assert_eq!(cluster_mhz(&[&a, &b], None, 2), Some(2500.0));
        // Nobody ran: no clock to give.
        let asleep = core(CoreKind::Performance, 0, 0.0, counted(0.0, 0.9, None));
        assert_eq!(cluster_mhz(&[&asleep, &asleep], None, 2), None);
    }

    #[test]
    fn before_the_chips_counts_a_kinds_clock_stands_only_for_its_one_cluster() {
        let ticks = core(CoreKind::SuperCore, 2, 0.4, None);
        let clock = ClusterClock { kind: CoreKind::SuperCore, mhz: 4200.0, max_mhz: 4608.0 };
        assert_eq!(cluster_mhz(&[&ticks], Some(&clock), 1), Some(4200.0));
        // Two clusters of the kind share that one average: it is neither's.
        assert_eq!(cluster_mhz(&[&ticks], Some(&clock), 2), None);
    }
}
