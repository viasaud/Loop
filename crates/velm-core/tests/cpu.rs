//! The CPU page's readings, checked against what they are made of and against other sources.
//!
//! - The kernel's ticks: the arithmetic on made-up counters (nice, a wrapped counter, a core
//!   with no ticks, a change of CPU count), and the live per-core counters against the kernel's
//!   own whole-Mac totals for the same moment.
//! - The chip's counts: the per-core arithmetic on counts captured from `IOReport` on an M5 Pro,
//!   counts carried while they lag, and the live counts against the ticks.
//! - The cores: kinds and clusters against `sysctl` and against `ioreg`'s own listing of the
//!   device tree, the cluster letters on every Apple chip so far, and the fallback without it.
//! - Load averages against `vm.loadavg`, and what the history records from a reading.
//!
//! Nothing here loads the Mac: the live checks wait a second between readings, as the app does.

use velm_core::cpu::{kinds_from_levels, read_ticks, tick_shares, CpuSampler, CpuTopology, Ticks};
use velm_core::ioreport::{core_residency, counts_per_second, CarriedCounts, ChipPart, ChipSampler, CARRY_READINGS, COVERAGE_SLACK};
use velm_core::models::{CoreKind, CoreLoad, CpuSnapshot, Snapshot};
use velm_core::history::MetricKey;
use velm_core::sys::{self, sysctl};

/// One channel's states as `IOReport` lists them: powered down, idle, then each speed, slowest
/// first.
fn states(down: f64, idle: f64, speeds: &[f64]) -> Vec<(String, f64)> {
    let mut s = vec![("DOWN".to_string(), down), ("IDLE".to_string(), idle)];
    s.extend(speeds.iter().enumerate().map(|(i, r)| (format!("V{i}P{}", speeds.len() - 1 - i), *r)));
    s
}

/// The M5 Pro's Performance and Super cluster speed tables (`voltage-states22-sram` and
/// `voltage-states5-sram`), megahertz.
const PERFORMANCE: [f64; 15] = [1344.0, 1644.0, 1992.0, 2304.0, 2652.0, 2964.0, 3240.0, 3504.0, 3696.0, 3876.0, 4044.0, 4176.0, 4284.0, 4308.0, 4380.0];
const SUPER: [f64; 20] = [
    1308.0, 1620.0, 1980.0, 2292.0, 2580.0, 2880.0, 3180.0, 3432.0, 3648.0, 3828.0, 3984.0, 4104.0, 4188.0, 4236.0, 4284.0, 4308.0, 4332.0, 4428.0, 4512.0, 4608.0,
];

#[test]
fn a_cores_counts_give_its_shares_and_clock() {
    // MCPU10 over 1.0074 s, as IOReport counted it. The expected figures were worked out apart
    // from Velm, from the same counts.
    let m10 = states(0.0, 5_997_647.0, &[6_323_930.0, 1_036_307.0, 2_270_281.0, 3_054_174.0, 5_246_507.0, 0.0, 110_084.0, 16_395.0, 50_477.0, 19_104.0, 0.0, 0.0, 0.0, 0.0, 50_813.0]);
    let r = core_residency(&m10, Some(&PERFORMANCE), Some(24e6 * 1.0074)).expect("counts cover the reading");
    assert!((r.active - 0.751_914_431_169_555).abs() < 1e-12, "{}", r.active);
    assert_eq!(r.down, 0.0);
    assert!((r.mhz.unwrap() - 2_011.945_772_687_004).abs() < 1e-9, "{:?}", r.mhz);

    // PCPU0, its cluster asleep part of the time.
    let p0 = states(
        7_164_411.0,
        13_759_288.0,
        &[244_243.0, 0.0, 639_412.0, 870_168.0, 399_443.0, 159_505.0, 267_683.0, 305_686.0, 166_172.0, 82_034.0, 4_275.0, 5_431.0, 0.0, 0.0, 0.0, 0.0, 0.0, 111_217.0, 0.0, 0.0],
    );
    let r = core_residency(&p0, Some(&SUPER), Some(24e6 * 1.0074)).unwrap();
    assert!((r.active - 0.134_632_255_603_3).abs() < 1e-12);
    assert!((r.down - 0.296_307_559_528_595).abs() < 1e-12);
    assert!((r.mhz.unwrap() - 2_587.259_363_204_7).abs() < 1e-9);
    // One count is 42 ns: a hundredth of a percent of a second is 2,400 of them, so the two
    // decimals the page shows are far inside what was counted. One count more moves the share
    // by 4e-8.
    let one_more = core_residency(&states(0.0, 5_997_646.0, &[6_323_931.0]), None, None).unwrap();
    let base = core_residency(&states(0.0, 5_997_647.0, &[6_323_930.0]), None, None).unwrap();
    assert!((one_more.active - base.active) > 0.0 && (one_more.active - base.active) < 1e-7);
}

#[test]
fn a_core_that_never_ran_has_no_clock_and_a_sleeping_one_says_so() {
    let asleep = core_residency(&states(24e6, 0.0, &[0.0; 15]), Some(&PERFORMANCE), Some(24e6)).unwrap();
    assert_eq!((asleep.active, asleep.down, asleep.mhz), (0.0, 1.0, None));
    let idle = core_residency(&states(0.0, 24e6, &[0.0; 15]), Some(&PERFORMANCE), Some(24e6)).unwrap();
    assert_eq!((idle.active, idle.down, idle.mhz), (0.0, 0.0, None));
    // Without a speed table the shares still stand; only the clock is unknown.
    let busy = core_residency(&states(0.0, 12e6, &[12e6]), None, Some(24e6)).unwrap();
    assert_eq!((busy.active, busy.mhz), (0.5, None));
    // Flat out at the top speed.
    let mut top = [0.0; 20];
    top[19] = 24e6;
    assert_eq!(core_residency(&states(0.0, 0.0, &top), Some(&SUPER), Some(24e6)).unwrap().mhz, Some(4608.0));
}

#[test]
fn counts_that_miss_the_reading_are_not_believed() {
    let second = 24e6;
    let of = |share: f64| states(0.0, second * share / 2.0, &[second * share / 2.0]);
    // A channel brought up to date a moment early or late is still this reading's.
    assert!(core_residency(&of(1.0 - COVERAGE_SLACK * 0.9), None, Some(second)).is_some());
    assert!(core_residency(&of(1.0 + COVERAGE_SLACK * 0.9), None, Some(second)).is_some());
    // Counts for much less, or much more, time than passed are of another stretch.
    assert!(core_residency(&of(0.5), None, Some(second)).is_none());
    assert!(core_residency(&of(1.5), None, Some(second)).is_none());
    // Nothing counted at all is not "idle".
    assert!(core_residency(&states(0.0, 0.0, &[0.0]), None, Some(second)).is_none());
    assert!(core_residency(&states(0.0, 0.0, &[0.0]), None, None).is_none());
}

#[test]
fn counts_that_lag_are_carried_until_they_cover_the_time() {
    let second = 24e6;
    let reading = |running: f64, idle: f64| states(0.0, idle, &[running]);
    let mut carried = CarriedCounts::default();
    // Seen on an M5 Pro's Super cores: 87% of a second counted, then the other 13% with the next.
    assert!(carried.add(&reading(0.10 * second, 0.77 * second), second, 1.0).is_none());
    let (window, expected, span) = carried.add(&reading(0.20 * second, 0.93 * second), second, 1.0).expect("two seconds, covered");
    assert_eq!((expected, span), (2.0 * second, 2.0));
    let r = core_residency(&window, None, Some(expected)).unwrap();
    assert!((r.active - 0.15).abs() < 1e-12, "{}", r.active);
    // A reading that covers its time is taken at once, and nothing is carried after a window.
    assert_eq!(carried.add(&reading(0.5 * second, 0.5 * second), second, 1.0).map(|w| w.2), Some(1.0));
    // A core that keeps falling short is carried a few readings at most, then turned down.
    let mut stuck = CarriedCounts::default();
    for _ in 1..CARRY_READINGS {
        assert!(stuck.add(&reading(0.0, 0.1 * second), second, 1.0).is_none());
    }
    let (window, expected, _) = stuck.add(&reading(0.0, 0.1 * second), second, 1.0).unwrap();
    assert!(core_residency(&window, None, Some(expected)).is_none());
    // A backlog (eighteen seconds of counts in one, right after subscribing) is turned down.
    let (window, expected, _) = CarriedCounts::default().add(&reading(0.0, 18.0 * second), second, 1.0).unwrap();
    assert!(core_residency(&window, None, Some(expected)).is_none());
    // Counts from a channel with other states start afresh.
    let mut changed = CarriedCounts::default();
    assert!(changed.add(&reading(0.0, 0.5 * second), second, 1.0).is_none());
    assert_eq!(changed.add(&states(0.0, second, &[0.0, 0.0]), second, 1.0).map(|w| w.2), Some(1.0));
}

#[test]
fn the_unit_names_the_timebase() {
    assert_eq!(counts_per_second("24Mticks"), Some(24e6));
    assert_eq!(counts_per_second(" 1000ticks "), Some(1000.0));
    assert_eq!(counts_per_second("32kticks"), Some(32e3));
    assert_eq!(counts_per_second("ticks"), None);
    assert_eq!(counts_per_second("mJ"), None);
}

/// Each core's kind as `sysctl` counts them: `hw.perflevel0` is the fastest tier.
fn kinds_by_sysctl() -> Vec<(String, i64, i64)> {
    let levels = sysctl::int("hw.nperflevels").unwrap_or(1);
    (0..levels)
        .map(|l| {
            let name = sysctl::string(&format!("hw.perflevel{l}.name")).unwrap_or_default();
            let count = sysctl::int(&format!("hw.perflevel{l}.logicalcpu")).unwrap_or(0);
            let per_cluster = sysctl::int(&format!("hw.perflevel{l}.cpusperl2")).unwrap_or(count);
            (name, count, per_cluster)
        })
        .collect()
}

fn label(name: &str) -> &'static str {
    CoreKind::from_level_name(name).label()
}

#[test]
fn the_cores_and_clusters_are_the_ones_sysctl_counts() {
    let topology = CpuTopology::detect();
    let logical = sysctl::int("hw.logicalcpu").unwrap() as usize;
    assert_eq!(topology.kinds.len(), logical);
    assert_eq!(topology.clusters.len(), logical);
    for (name, count, per_cluster) in kinds_by_sysctl() {
        let kind = label(&name);
        let cores: Vec<usize> = (0..logical).filter(|&i| topology.kinds[i].label() == kind).collect();
        assert_eq!(cores.len() as i64, count, "{name} cores");
        // Every cluster of the kind holds as many cores as share an L2 cache, and only that kind.
        let mut clusters: Vec<u32> = cores.iter().map(|&i| topology.clusters[i]).collect();
        clusters.dedup();
        for c in clusters {
            let members: Vec<usize> = (0..logical).filter(|&i| topology.clusters[i] == c).collect();
            assert_eq!(members.len() as i64, per_cluster, "{name} cluster {c}");
            assert!(members.iter().all(|&i| topology.kinds[i].label() == kind), "cluster {c} mixes kinds");
            // A cluster's cores are numbered together, so the page's groups read in order.
            assert_eq!(members.last().unwrap() - members.first().unwrap() + 1, members.len());
        }
    }
}

#[test]
fn the_whole_macs_shares_add_up() {
    let mut cpu = CpuSampler::new();
    cpu.sample();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let s = cpu.sample();
    assert_eq!(s.cores.len(), sysctl::int("hw.logicalcpu").unwrap() as usize);
    assert!((s.user + s.system + s.idle - 1.0).abs() < 1e-9);
    for c in &s.cores {
        assert!((0.0..=1.0).contains(&c.user) && (0.0..=1.0).contains(&c.system) && c.total() <= 1.0 + 1e-9);
        assert!(c.residency.is_none(), "the ticks alone carry no chip counts");
    }
}

#[test]
fn the_chips_counts_cover_every_core_and_agree_with_the_kernels_ticks() {
    let mut chip = ChipSampler::new();
    let mut cpu = CpuSampler::new();
    assert!(chip.sample(sys::now(), 15.0, ChipPart::Cpu).is_none(), "the first reading only starts the count");
    cpu.sample();
    let n = sysctl::int("hw.logicalcpu").unwrap() as usize;
    let (mut busy, mut counted) = (vec![false; n], vec![false; n]);
    // Core-seconds running by the chip and busy by the ticks, over the readings both counted.
    let (mut chip_seconds, mut tick_seconds, mut spans) = (0.0, 0.0, 0.0);
    // Readings a second apart, as the page takes them.
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let reading = chip.sample(sys::now(), 15.0, ChipPart::Cpu).expect("a reading");
        let mut ticks = cpu.sample();
        assert_eq!(reading.cores.len(), n, "a channel for every logical CPU");
        let top = |k: CoreKind| reading.clocks.iter().find(|c| c.kind == k).map(|c| c.max_mhz);
        for (i, ((kind, r), core)) in reading.cores.iter().zip(&ticks.cores).enumerate() {
            // In the kernel's CPU order, kind for kind.
            assert_eq!(*kind, core.kind, "CPU {i}");
            busy[i] |= core.total() > 0.05;
            let Some(r) = r else { continue };
            counted[i] = true;
            assert!(r.active >= 0.0 && r.down >= 0.0 && r.active + r.down <= 1.0 + 1e-9, "CPU {i}: {r:?}");
            assert!(r.span > 0.5 && r.span < 1.2 * f64::from(velm_core::ioreport::CARRY_READINGS), "CPU {i}: over {} s", r.span);
            if let (Some(m), Some(max)) = (r.mhz, top(*kind)) {
                assert!((300.0..=max + 1e-6).contains(&m), "CPU {i}: {m} MHz of {max} at most");
            }
            if (r.span - 1.0).abs() < 0.2 {
                chip_seconds += r.active * r.span;
                tick_seconds += core.total();
                spans += r.span;
            }
        }
        // What the page draws takes them, core for core.
        ticks.take_residency(&reading.cores);
        assert_eq!(ticks.cores.iter().filter(|c| c.residency.is_some()).count(), reading.cores.iter().filter(|c| c.1.is_some()).count());
    }
    // A core that ran is counted within a few readings: lagging counts are carried, not lost.
    let missed: Vec<usize> = (0..n).filter(|&i| busy[i] && !counted[i]).collect();
    assert!(missed.is_empty(), "busy by the ticks but never counted by the chip: {missed:?}");
    // A core's counts can lag a second or more behind the ticks while it runs flat out (seen:
    // 65% against 20% for one second under a build), so second by second the two need not
    // agree. Over the whole CPU and every reading, lag only moves time between readings: the
    // chip's running time is the ticks' busy time and the moments the kernel books to the idle
    // loop, never less than the ticks, and not much more.
    assert!(spans > 0.0);
    let (chip, ticks) = (chip_seconds / spans, tick_seconds / spans);
    assert!(chip + 0.03 >= ticks, "chip {chip:.4} against ticks {ticks:.4}");
    assert!(chip <= ticks + 0.15, "chip {chip:.4} against ticks {ticks:.4}");
}

#[test]
fn load_averages_are_the_kernels() {
    let mut cpu = CpuSampler::new();
    let s = cpu.sample();
    // `{ 2.74 2.60 2.50 }`, refreshed every five seconds, so the two readings rarely straddle a
    // refresh; when they do, the figures move by little.
    let text = sys::run_text("/usr/sbin/sysctl", &["-n", "vm.loadavg"]).expect("sysctl runs");
    let figures: Vec<f64> = text.split_whitespace().filter_map(|t| t.parse().ok()).collect();
    assert_eq!(figures.len(), 3, "{text}");
    for (ours, theirs) in [s.load1, s.load5, s.load15].iter().zip(&figures) {
        assert!((ours - theirs).abs() < 0.5, "getloadavg {ours} against vm.loadavg {theirs}");
    }
}

// MARK: - The kernel's ticks

/// A CPU's counters: user, system, idle, nice (`sys::CPU_STATE_*` order).
fn ticks(user: u32, system: u32, idle: u32, nice: u32) -> Ticks {
    [user, system, idle, nice]
}

#[test]
fn each_cores_ticks_give_its_shares_and_nice_counts_as_user() {
    let before = [ticks(1000, 500, 8000, 10), ticks(0, 0, 0, 0)];
    // CPU 0: 30 user, 10 nice, 20 system, 40 idle over the stretch. CPU 1: 100 idle.
    let after = [ticks(1030, 520, 8040, 20), ticks(0, 0, 100, 0)];
    let s = tick_shares(&before, &after).unwrap();
    assert_eq!(s.cores, vec![(0.4, 0.2), (0.0, 0.0)]);
    // The whole Mac's shares are of all 200 ticks.
    assert_eq!((s.user, s.system, s.idle), (40.0 / 200.0, 20.0 / 200.0, 140.0 / 200.0));
}

#[test]
fn the_whole_mac_weighs_each_core_by_its_ticks() {
    // A core counted 100 ticks at 100% and one counted 300 at 0%: the Mac was busy 25% of the
    // time counted, not the 50% an average of the two shares would say.
    let s = tick_shares(&[ticks(0, 0, 0, 0); 2], &[ticks(100, 0, 0, 0), ticks(0, 0, 300, 0)]).unwrap();
    assert_eq!(s.user, 0.25);
}

#[test]
fn a_wrapped_counter_counts_on() {
    // 32-bit counters wrap after about 497 days of one state at 100 a second.
    // User: 9 to the top, one to wrap, then 40, so 50; idle: 49, one, then 0, so 50.
    let s = tick_shares(&[ticks(u32::MAX - 9, 0, u32::MAX - 49, 0)], &[ticks(40, 0, 0, 0)]).unwrap();
    assert_eq!(s.cores, vec![(0.5, 0.0)]);
    assert_eq!(s.idle, 0.5);
}

#[test]
fn no_ticks_is_idle_and_other_cpus_are_no_reading() {
    let same = [ticks(5, 5, 5, 5)];
    let s = tick_shares(&same, &same).unwrap();
    assert_eq!((s.cores[0], s.user, s.system, s.idle), ((0.0, 0.0), 0.0, 0.0, 1.0));
    // A CPU taken offline or brought back: the stretches don't match core for core.
    assert!(tick_shares(&same, &[ticks(5, 5, 5, 5); 2]).is_none());
    assert!(tick_shares(&[], &[]).is_none());
}

/// The kernel's whole-Mac tick counters (`HOST_CPU_LOAD_INFO`): user, system, idle, nice.
fn host_ticks() -> [u64; 4] {
    let mut info = [0i32; 4];
    let mut count = 4u32;
    let ok = unsafe { sys::host_statistics(sys::mach_host_self(), sys::HOST_CPU_LOAD_INFO, info.as_mut_ptr(), &raw mut count) };
    assert_eq!(ok, sys::KERN_SUCCESS);
    info.map(|t| u64::from(t as u32))
}

#[test]
fn the_cores_ticks_add_up_to_the_kernels_whole_mac_count() {
    let sum = |t: &[Ticks]| (0..4).map(|s| t.iter().map(|c| u64::from(c[s])).sum::<u64>()).collect::<Vec<u64>>();
    let mut last = String::new();
    // The per-core counters read before and after the kernel's own totals must hold them
    // between, state by state. The kernel rations `host_statistics` for apps, answering a
    // few calls a second with a copy of the last answer, so each try waits that out.
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let before = sum(&read_ticks().expect("host_processor_info"));
        let host = host_ticks();
        let after = sum(&read_ticks().expect("host_processor_info"));
        let wrong: Vec<String> = (0..4).filter(|&s| !(before[s]..=after[s]).contains(&host[s])).map(|s| format!("state {s}: kernel {} against cores {}..{}", host[s], before[s], after[s])).collect();
        if wrong.is_empty() {
            return;
        }
        last = wrong.join("\n");
    }
    panic!("the cores' ticks don't add up to the kernel's:\n{last}");
}

// MARK: - The cores

#[test]
fn cluster_letters_name_each_kind_on_every_chip() {
    // M1 to M4: E and P clusters, P the performance cores.
    assert_eq!(CoreKind::from_cluster('E', false), Some(CoreKind::Efficiency));
    assert_eq!(CoreKind::from_cluster('P', false), Some(CoreKind::Performance));
    // M5 Pro and Max: M is the middle tier, P the super cores.
    assert_eq!(CoreKind::from_cluster('M', true), Some(CoreKind::Performance));
    assert_eq!(CoreKind::from_cluster('P', true), Some(CoreKind::SuperCore));
    assert_eq!(CoreKind::from_cluster('E', true), Some(CoreKind::Efficiency));
    assert_eq!(CoreKind::from_cluster('X', false), None);
    assert_eq!(CoreKind::from_level_name("Super"), CoreKind::SuperCore);
    assert_eq!(CoreKind::from_level_name("Efficiency"), CoreKind::Efficiency);
    assert_eq!(CoreKind::from_level_name("Performance"), CoreKind::Performance);
}

#[test]
fn without_the_device_tree_the_tiers_sysctl_names_are_used_slowest_first() {
    use CoreKind::*;
    let level = |name: &str, n: usize| (name.to_string(), n);
    assert_eq!(kinds_from_levels(&[level("Performance", 2), level("Efficiency", 3)], 5), vec![Efficiency, Efficiency, Efficiency, Performance, Performance]);
    // Three tiers, as an M5 Pro with efficiency cores would have.
    assert_eq!(kinds_from_levels(&[level("Super", 1), level("Performance", 2), level("Efficiency", 1)], 4), vec![Efficiency, Performance, Performance, SuperCore]);
    assert_eq!(kinds_from_levels(&[level("Super", 5), level("Performance", 10)], 15)[9..11], [Performance, SuperCore]);
    // Tiers that don't add up to the CPUs say nothing sure.
    assert_eq!(kinds_from_levels(&[level("Performance", 2), level("Efficiency", 3)], 6), vec![Performance; 6]);
}

/// `ioreg`'s own listing of the device tree's CPUs: (logical id, cluster letter, cluster id).
fn cpus_by_ioreg() -> Vec<(usize, char, u32)> {
    let text = sys::run_text("/usr/sbin/ioreg", &["-p", "IODeviceTree", "-n", "cpus", "-r", "-d", "2", "-l"]).expect("ioreg runs");
    let mut cpus = Vec::new();
    let (mut id, mut letter, mut cluster) = (None, None, None);
    let value = |line: &str| line.split_once(" = ").map(|(_, v)| v.trim().to_string());
    for line in text.lines() {
        if line.contains("+-o cpu") {
            id = None;
            letter = None;
            cluster = None;
        } else if line.contains("\"logical-cpu-id\"") {
            id = value(line).and_then(|v| v.parse::<usize>().ok());
        } else if line.contains("\"cluster-type\"") {
            letter = value(line).and_then(|v| v.trim_start_matches("<\"").chars().next());
        } else if line.contains("\"cluster-id\"") {
            // <01000000>: four bytes, little-endian.
            cluster = value(line).and_then(|v| u32::from_str_radix(v.trim_matches(|c| c == '<' || c == '>'), 16).ok()).map(u32::swap_bytes);
        }
        if let (Some(i), Some(l), Some(c)) = (id, letter, cluster) {
            cpus.push((i, l, c));
            (id, letter, cluster) = (None, None, None);
        }
    }
    cpus.sort_unstable();
    cpus
}

#[test]
fn the_cores_kinds_and_clusters_are_ioregs() {
    let topology = CpuTopology::detect();
    let listed = cpus_by_ioreg();
    assert_eq!(listed.len(), topology.kinds.len(), "{listed:?}");
    let top_is_super = sysctl::string("hw.perflevel0.name").is_some_and(|n| n.eq_ignore_ascii_case("super"));
    for (i, (id, letter, cluster)) in listed.into_iter().enumerate() {
        assert_eq!(id, i, "logical CPUs numbered from 0 without a gap");
        assert_eq!(Some(topology.kinds[i]), CoreKind::from_cluster(letter, top_is_super), "CPU {i}");
        assert_eq!(topology.clusters[i], cluster, "CPU {i}");
    }
}

// MARK: - Shares and the history

fn snapshot_with(cores: usize, user: f64, system: f64) -> Snapshot {
    let core = CoreLoad { kind: CoreKind::Performance, cluster: 0, user: 0.0, system: 0.0, residency: None };
    Snapshot { cpu: CpuSnapshot { user, system, idle: 1.0 - user - system, cores: vec![core; cores], ..Default::default() }, ..Default::default() }
}

#[test]
fn a_process_share_is_of_every_core() {
    let s = snapshot_with(10, 0.0, 0.0);
    // 250% of one core on a ten-core Mac is a quarter of it.
    assert_eq!(s.cpu.core_count(), 10);
    assert_eq!(s.cpu.share(250.0), 25.0);
    // Before the first reading, the system's own count stands in.
    assert_eq!(CpuSnapshot::default().core_count(), sys::processor_count().max(1));
}

#[test]
fn the_history_records_the_cpu_as_the_page_shows_it() {
    let v = snapshot_with(4, 0.125, 0.0625).metric_values();
    assert_eq!(v[&MetricKey::Cpu], 0.1875);
    assert_eq!(v[&MetricKey::CpuUser], 0.125);
    assert_eq!(v[&MetricKey::CpuSystem], 0.0625);
}
