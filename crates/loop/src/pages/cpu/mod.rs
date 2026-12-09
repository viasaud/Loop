//! The CPU page: the load now and over the range (figures, then a chart of user and system time),
//! a card per cluster with a cell for each core, and the apps behind the load. A core's load comes
//! from the kernel's tick counts; its clock and sleep from the chip's own counts (IOReport),
//! read only while this page is open.

use crate::kit::{empty_cell, CARD_ROW, GUTTER, aside, buckets, page_title, past, share_reading, share_text, share_top, Card, Foot, Load, LoadChart, Plot, Pointed, SheetCell, TickColumn, sheet_card};
use crate::app::App;
use crate::store::AppMetric;
use crate::kit::{load_color, time_label};
use crate::ui::ctx::{id, Ui};
use crate::ui::geom::Rect;
use crate::ui::theme::{palette, text, HEALTHY_HUE};
use loop_core::format as fmt;
use loop_core::history::MetricKey;
use loop_core::models::{ClusterClock, CoreKind, CoreLoad, CoreResidency};
use crate::pages::page::{Group, Page, Reads};
use loop_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    figure: |st| loop_core::format::percent(st.snapshot.cpu.total()),
    reads: Reads { chip: Some(loop_core::ioreport::ChipPart::Cpu), ..Reads::NONE },
    explains: |alert| alert.starts_with("cpu."),
    ..Page::new(PageId::Cpu, "CPU", "cpu", Group::Hardware, render)
};

/// User time's colour, in the figures and the chart alike.
const USER: crate::ui::theme::Color = palette::SKY;
/// System time's colour.
const SYSTEM: crate::ui::theme::Color = palette::VIOLET;

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let bare = !app.store.has_data;
    let cpu = &app.store.snapshot.cpu;
    // Before the first reading the cores are those the kernel lists, each at nothing.
    let placeholder;
    let cores: &[CoreLoad] = if bare {
        placeholder = silent_cores();
        &placeholder
    } else {
        &cpu.cores
    };
    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    let (load_h, moment) = load_card(app, ui, x, cy, w);
    cy += load_h + GUTTER;
    let clusters = clusters_in_order(cores);
    for (gi, (cluster, kind)) in clusters.iter().enumerate() {
        let members: Vec<(usize, &CoreLoad)> = cores.iter().enumerate().filter(|(_, c)| c.cluster == *cluster).collect();
        let of_kind = clusters.iter().filter(|k| k.1 == *kind).count();
        let ordinal = clusters.iter().take(gi).filter(|k| k.1 == *kind).count();
        let top = cpu.clocks.iter().find(|c| c.kind == *kind);
        let name = cluster_name(*kind, ordinal, of_kind);
        cy += cluster_card(ui, *cluster, &name, &members, top, of_kind, bare, x, cy, w) + GUTTER;
    }
    cy += past::apps_card(app, ui, "cpu", AppMetric::Cpu, app.store.chart_range(PageId::Cpu), moment, x, cy, w);
    cy - y
}

// MARK: Load

/// The load card: the figures, a chart of user and system time in each column, its top the first
/// step over the highest, and the foot. Returns its height and the moment pointed at on the chart.
fn load_card(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> (f64, Option<f64>) {
    let st = &app.store;
    let cpu = &st.snapshot.cpu;
    let range = st.chart_range(PageId::Cpu);
    let load = Load { key: "cpu", symbol: "cpu", name: "Load", page: PageId::Cpu, range, events: &[], foot: Foot::Share(MetricKey::Cpu) };
    let chart = |n: usize, start: f64, end: f64| {
        let readings = st.series_steps(MetricKey::CpuUser, range, n * 4);
        let user = buckets(&readings, start, end, n);
        let system = buckets(&st.series_steps(MetricKey::CpuSystem, range, n * 4), start, end, n);
        let totals: Vec<Option<f64>> = user.iter().zip(&system).map(|(u, s)| u.zip(*s).map(|(u, s)| u + s)).collect();
        let top = share_top(totals.iter().flatten().copied().fold(0.0, f64::max));
        let columns: Vec<TickColumn> = user.iter().zip(&system).map(|(u, s)| u.zip(*s).map(|(u, s)| vec![(u / top, USER), (s / top, SYSTEM)])).collect();
        LoadChart { plot: Plot::Ticks { columns, top: format!("{:.0}%", top * 100.0) }, readings, values: vec![user, system] }
    };
    let cells = |c: &LoadChart, at: Option<Pointed>| match at {
        Some(p) => load_cells(app, (c.values[0][p.column].unwrap_or(0.0), c.values[1][p.column].unwrap_or(0.0), p.date.map(|d| time_label(d, range.seconds())))),
        None if !st.has_data => bare_load_cells(),
        None => load_cells(app, (cpu.user, cpu.system, None)),
    };
    crate::kit::load_card(app, ui, &load, chart, cells, x, y, w)
}

/// The load's cells before the first reading: each in its place, none with a figure.
fn bare_load_cells() -> Vec<SheetCell> {
    ["Total", "User", "System", "Load average", "Power"].map(empty_cell).into()
}

/// The load's figures: the total, user and system shares (at the moment pointed at, the total's
/// label saying when), the load average and the CPU's power.
fn load_cells(app: &App, (user, system, when): (f64, f64, Option<String>)) -> Vec<SheetCell> {
    let cpu = &app.store.snapshot.cpu;
    let total = (user + system).clamp(0.0, 1.0);
    let share = |label: &str, v: f64, ink| SheetCell::new(label, vec![share_reading(v)]).meter(v * 100.0, ink);
    let busy = load_color(HEALTHY_HUE.main, total);
    let total_cell = share(when.as_deref().unwrap_or("Total"), total, busy).ink(busy).tip(format!("{} idle", share_text(1.0 - total)));
    let mut cells = vec![total_cell, share("User", user, USER), share("System", system, SYSTEM)];
    let cores = cpu.core_count().max(1) as f64;
    let tip = format!(
        "The number of threads running or waiting to run, averaged over the last minute. This Mac has {} cores. Over 5 minutes: {:.2}; over 15 minutes: {:.2}",
        cpu.core_count(),
        cpu.load5,
        cpu.load15
    );
    cells.push(SheetCell::new("Load average", vec![(format!("{:.2}", cpu.load1), String::new())]).meter((cpu.load1 / cores).min(1.0) * 100.0, load_color(HEALTHY_HUE.main, cpu.load1 / cores)).tip(tip));
    // Always there (every Mac Loop runs on reports it), so the first reading fills it in place.
    let power = cpu.power.map_or_else(Vec::new, |p| vec![fmt::power_reading(p)]);
    cells.push(SheetCell::new("Power", power).tip("The CPU's average power draw since the previous reading"));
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
#[allow(clippy::too_many_arguments, reason = "a card is placed by its left, top and width")]
fn cluster_card(ui: &mut Ui, cluster: u32, name: &str, members: &[(usize, &CoreLoad)], top: Option<&ClusterClock>, of_kind: usize, bare: bool, x: f64, y: f64, w: f64) -> f64 {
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
    let cells: Vec<SheetCell> = members.iter().map(|(cpu, core)| if bare { empty_cell(format!("CPU {cpu}")) } else { core_cell(*cpu, core) }).collect();
    sheet_card(ui, &head, &cells, CORE_CELL_MIN, 0.0, x, y, w)
}

/// The Mac's cores as the kernel lists them, none busy: the cards the page has before the first
/// reading, so it takes no new shape when that arrives. Its topology is read once.
fn silent_cores() -> Vec<CoreLoad> {
    static TOPOLOGY: std::sync::OnceLock<loop_core::cpu::CpuTopology> = std::sync::OnceLock::new();
    let t = TOPOLOGY.get_or_init(loop_core::cpu::CpuTopology::detect);
    t.kinds.iter().zip(&t.clusters).map(|(&kind, &cluster)| CoreLoad { kind, cluster, user: 0.0, system: 0.0, residency: None }).collect()
}

/// A core under this share reads as nothing.
const IDLE_SHARE: f64 = 0.005;

/// A core's cell: its share, in its load's colour and quiet when it reads as nothing, a meter
/// of it, and its split and clock on hover.
fn core_cell(cpu: usize, core: &CoreLoad) -> SheetCell {
    let share = core.total().clamp(0.0, 1.0);
    let ink = if share < IDLE_SHARE { palette::GRAY_8 } else { load_color(HEALTHY_HUE.main, share) };
    SheetCell::new(format!("CPU {cpu}"), vec![fmt::percent_reading(share * 100.0, 0)])
        .ink(if share < IDLE_SHARE { palette::GRAY_9 } else { palette::GRAY_10 })
        .meter(share * 100.0, ink)
        .maybe_tip(core_tip(core))
}

/// What a core's cell says on hover: its split and the clock it ran at. An idle core's split is
/// two zeros under the cell's own 0%, and a sleeping one's is said in its cluster's head.
fn core_tip(core: &CoreLoad) -> Option<String> {
    let clock = core.residency.as_ref().filter(|r| r.active > 0.0).and_then(|r| r.mhz).map(fmt::clock);
    let split = (core.total() >= IDLE_SHARE).then(|| format!("{:.0}% user, {:.0}% system", core.user * 100.0, core.system * 100.0));
    match (split, clock) {
        (Some(s), Some(c)) => Some(format!("{s}, running at {c}")),
        (Some(s), None) => Some(s),
        (None, Some(c)) => Some(format!("Under 1% busy, running at {c}")),
        (None, None) => None,
    }
}

// MARK: Cluster logic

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

/// A cluster's name: its kind's cores, numbered from 1 as a person counts where the kind has
/// more than one ("Performance cores 2"), so every cluster reads alike ("Super cores").
fn cluster_name(kind: CoreKind, ordinal: usize, of_kind: usize) -> String {
    if of_kind > 1 { format!("{} cores {}", kind.label(), ordinal + 1) } else { format!("{} cores", kind.label()) }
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
    fn clusters_come_in_cpu_order_and_two_of_a_kind_are_numbered() {
        use CoreKind::*;
        let cores = [core(Performance, 0, 0.0, None), core(Performance, 0, 0.0, None), core(Performance, 1, 0.0, None), core(SuperCore, 2, 0.0, None)];
        assert_eq!(clusters_in_order(&cores), vec![(0, Performance), (1, Performance), (2, SuperCore)]);
        assert_eq!(cluster_name(Performance, 1, 2), "Performance cores 2");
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
