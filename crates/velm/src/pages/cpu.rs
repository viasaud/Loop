//! The CPU page: the load now and over the range, then the cores beside the apps behind it.
//!
//! How busy the Mac and each core is comes from the kernel's tick counts, which is what Activity
//! Monitor shows and what the apps add up to, given to the precision the ticks have. While this
//! page is open, the chip's own counts (IOReport, on the 24 MHz timebase) add each core's clock
//! and whether an idle core was awake or asleep with its cluster (DECISIONS R12).

use super::common::{figure_cell, table_head_with, Figure, COLUMN_GAP, COLUMN_W, HEAD_ROW};
use super::hardware::nearest;
use super::lead::{beside_top_apps, lead, share_read, share_text, Stat};
use crate::app::App;
use crate::store::AppMetric;
use crate::ui::chart::{load_color, load_zones, time_label, Series, TimeChart};
use crate::ui::ctx::{id as id_of, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{ds, subject, Typo};
use velm_core::format as fmt;
use velm_core::history::MetricKey;
use velm_core::link::PageId as Page;

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let st = &app.store;
    let range = st.chart_range(Page::Cpu);
    let cpu = &st.snapshot.cpu;
    let now = cpu.total();
    let points = st.series_steps(MetricKey::Cpu, range, 360);
    let mut chart = TimeChart::new("cpu.chart", vec![Series::new("CPU", load_color(subject::CPU.main, now), points)], range.seconds(), st.snapshot.date);
    chart.zones = load_zones(subject::CPU.main, 1.0);
    let mut stats = Vec::from(Stat::peak_average(st, MetricKey::Cpu, range, share_text));
    stats.push(Stat::new(
        "Load average",
        format!("{:.2}", cpu.load1),
        format!("Average number of threads running or waiting to run over the last minute. This Mac has {} cores. Over 5 minutes: {:.2}; over 15 minutes: {:.2}", cpu.core_count(), cpu.load5, cpu.load15),
    ));
    if let Some(p) = cpu.power {
        stats.push(Stat::new("Power", fmt::power(p), "The CPU's average power draw since the previous reading"));
    }
    // Pointed at, the line's moment is split as the caption splits the latest reading.
    let split = |date: f64| {
        let at = |key| nearest(&st.series_steps(key, range, usize::MAX), date).unwrap_or(0.0);
        format!("{} · {} user · {} system", time_label(date, range.seconds()), share_text(at(MetricKey::CpuUser)), share_text(at(MetricKey::CpuSystem)))
    };
    let read = share_read(|f| load_color(subject::CPU.main, f), |date, _| split(date), now, || format!("{} user · {} system · {} idle", share_text(cpu.user), share_text(cpu.system), share_text(cpu.idle)));
    let (lead_h, moment) = lead(ui, st, Page::Cpu, chart, &stats, read, x, y, w);
    lead_h + beside_top_apps(app, ui, AppMetric::Cpu, "CPU", range, moment, x, y + lead_h, w, |ui, x, y, w| {
        if cpu.cores.is_empty() { 0.0 } else { cores_tables(ui, &cpu.cores, &cpu.clocks, x, y, w) }
    })
}

/// How busy a core was, to the whole percent: the kernel's ticks are 10 ms each, about a hundred
/// a core in a second, so a core's share is good to about 1% and no finer.
fn core_share_text(share: f64) -> String {
    format!("{:.0}%", share.clamp(0.0, 1.0) * 100.0)
}

/// Each cluster once, with its kind, in the order its first core comes.
fn clusters_in_order(cores: &[velm_core::models::CoreLoad]) -> Vec<(u32, velm_core::models::CoreKind)> {
    let mut clusters: Vec<(u32, velm_core::models::CoreKind)> = Vec::new();
    for c in cores {
        if !clusters.iter().any(|k| k.0 == c.cluster) {
            clusters.push((c.cluster, c.kind));
        }
    }
    clusters
}

/// A cluster's name: its kind, numbered from 0 where the kind has more than one
/// ("Performance cluster 1"), or its kind's cores where it is the only one ("Super cores").
fn cluster_name(kind: velm_core::models::CoreKind, ordinal: usize, of_kind: usize) -> String {
    if of_kind > 1 { format!("{} cluster {ordinal}", kind.label()) } else { format!("{} cores", kind.label()) }
}

/// A cluster's clock while running: its cores' clocks, each weighted by how long that core ran.
/// With none counted by the chip, its kind's clock (`top`) stands for it only when the kind has
/// no other cluster.
fn cluster_mhz(cores: &[&velm_core::models::CoreLoad], top: Option<&velm_core::models::ClusterClock>, of_kind: usize) -> Option<f64> {
    let counted: Vec<&velm_core::models::CoreResidency> = cores.iter().filter_map(|c| c.residency.as_ref()).collect();
    if counted.is_empty() {
        return top.filter(|_| of_kind == 1).map(|c| c.mhz);
    }
    let running: f64 = counted.iter().filter(|r| r.mhz.is_some()).map(|r| r.active).sum();
    (running > 0.0).then(|| counted.iter().filter_map(|r| r.mhz.map(|m| m * r.active)).sum::<f64>() / running)
}

/// A core's clock column: room for "4.61 GHz" and "Asleep" at `label-14`.
const CLOCK_W: f64 = 76.0;
/// A core's row: its name, its clock, then the figure column with its share.
const CORE_CELL_MIN: f64 = 64.0 + CLOCK_W + COLUMN_GAP + COLUMN_W;
const CORE_COL_GAP: f64 = 32.0;
const CORE_ROW: f64 = 26.0;
const CLUSTER_GAP: f64 = 22.0;

/// The cores, a table to each cluster: its name heading it with its clock quietly after, then
/// each core as the other pages list their parts, a name, its clock, then a tick meter and its
/// share, the rows flowing
/// into as many columns as fit, down each column and then across. A cluster is what shares a
/// clock and sleeps as one, so two clusters of one kind are two tables: one asleep would
/// otherwise look like idle cores of the other. All in the kernel's CPU order (on Apple silicon
/// the slower tier comes first), so the cores read up from 0 as Activity Monitor's do. `clocks`
/// gives each kind's top speed.
///
/// How busy is the kernel's ticks, to the precision they have. A cluster's clock comes from the
/// chip's own counts (`CoreResidency`), which lag behind a core that changes no state, so they
/// are never used for how busy it was (DECISIONS R12).
fn cores_tables(ui: &mut Ui, cores: &[velm_core::models::CoreLoad], clocks: &[velm_core::models::ClusterClock], x: f64, y: f64, w: f64) -> f64 {
    use velm_core::format::clock as clock_text;
    let cols = (1..=3usize).rev().find(|n| *n as f64 * CORE_CELL_MIN + (*n - 1) as f64 * CORE_COL_GAP <= w).unwrap_or(1);
    let cw = (w - CORE_COL_GAP * (cols - 1) as f64) / cols as f64;
    let clusters = clusters_in_order(cores);
    let mut cy = y;
    for (gi, (id, kind)) in clusters.iter().enumerate() {
        if gi > 0 {
            cy += CLUSTER_GAP;
        }
        let members: Vec<(usize, &velm_core::models::CoreLoad)> = cores.iter().enumerate().filter(|(_, c)| c.cluster == *id).collect();
        let of_kind = clusters.iter().filter(|k| k.1 == *kind).count();
        let ordinal = clusters.iter().take(gi).filter(|k| k.1 == *kind).count();
        let top = clocks.iter().find(|c| c.kind == *kind);
        let mhz = cluster_mhz(&members.iter().map(|m| m.1).collect::<Vec<_>>(), top, of_kind);
        let name = cluster_name(*kind, ordinal, of_kind);
        let (head, head_w) = table_head_with(ui, &name, &mhz.map(clock_text).unwrap_or_default(), None, x, cy, w);
        if let (Some(_), Some(t)) = (mhz, top) {
            ui.hit(id_of(&format!("cpu.cluster.{id}")), Rect::new(x, cy, head_w, HEAD_ROW), None);
            // The clock is already in the heading: the tip says what it is and how high it can go.
            ui.tip(&format!("Average speed while running. Top speed: {}", clock_text(t.max_mhz)));
        }
        cy += head;
        let rows = members.len().div_ceil(cols);
        for (i, (cpu, core)) in members.iter().enumerate() {
            let (col, row) = (i / rows, i % rows);
            let r = Rect::new(x + col as f64 * (cw + CORE_COL_GAP), cy + row as f64 * CORE_ROW, cw, CORE_ROW);
            let share = core.total().clamp(0.0, 1.0);
            ui.hit(id_of(&format!("cpu.core.{cpu}")), r, None);
            // An idle core's split is two zeros under the row's own 0%: nothing to add.
            if share >= 0.005 {
                ui.tip(&format!("{:.0}% user, {:.0}% system", core.user * 100.0, core.system * 100.0));
            }
            let figure_x = r.x + cw - COLUMN_W;
            let clock_x = figure_x - COLUMN_GAP - CLOCK_W;
            ui.p.text_in(&format!("CPU {cpu}"), Typo::LABEL_14, ds::GRAY_900, Rect::new(r.x, r.y, clock_x - r.x - 8.0, CORE_ROW), Align::Left, Truncate::Tail);
            ui.p.text_in(&core_clock_text(core), Typo::LABEL_14, ds::GRAY_900, Rect::new(clock_x, r.y, CLOCK_W, CORE_ROW), Align::Right, Truncate::Tail);
            figure_cell(ui, &share_figure(share, core_share_text(share)), figure_x, r.y + CORE_ROW / 2.0, Typo::LABEL_14);
        }
        cy += rows as f64 * CORE_ROW;
    }
    cy - y
}

/// A core's clock while it ran, by the chip's counts; "Asleep" when its cluster was powered
/// down for most of the reading; a dash while its counts haven't come in or it never ran.
fn core_clock_text(core: &velm_core::models::CoreLoad) -> String {
    match &core.residency {
        Some(r) if r.mhz.is_some() && r.active > 0.0 => velm_core::format::clock(r.mhz.unwrap_or(0.0)),
        Some(r) if r.down >= 0.5 => "Asleep".to_string(),
        _ => "—".to_string(),
    }
}

/// A share as a figure column shows it, in the CPU's hue and its load's colour past a
/// threshold, and quiet when it reads as nothing.
fn share_figure(share: f64, text: String) -> Figure {
    Figure::load(text, share.clamp(0.0, 1.0), subject::CPU.main)
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::models::{ClusterClock, CoreKind, CoreLoad, CoreResidency};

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
    fn a_core_gives_its_own_clock_or_says_it_slept() {
        let ran = core(CoreKind::Performance, 0, 0.2, counted(0.3, 0.0, Some(2170.0)));
        let slept = core(CoreKind::Performance, 0, 0.0, counted(0.0, 0.9, None));
        let idle = core(CoreKind::Performance, 0, 0.0, counted(0.0, 0.1, None));
        let uncounted = core(CoreKind::Performance, 0, 0.2, None);
        assert_eq!(core_clock_text(&ran), velm_core::format::clock(2170.0));
        assert_eq!(core_clock_text(&slept), "Asleep");
        assert_eq!(core_clock_text(&idle), "—");
        assert_eq!(core_clock_text(&uncounted), "—");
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
