//! The CPU page's arithmetic from fixed counts: the kernel's ticks (nice, a wrapped counter, a core
//! with no ticks, a change of CPU count), the chip's per-core counts captured from `IOReport` on
//! an M5 Pro (carried while they lag), the cluster letters, and what the history records. The
//! real Mac is read in `smoke.rs`.

use loop_core::cpu::{kinds_from_levels, tick_shares, Ticks};
use loop_core::history::MetricKey;
use loop_core::ioreport::{core_residency, counts_per_second, CarriedCounts, CARRY_READINGS, COVERAGE_SLACK};
use loop_core::models::{CoreKind, CoreLoad, CoreResidency, CpuSnapshot, GpuStates, Snapshot};
use loop_core::sys;

/// One channel's states as `IOReport` lists them: powered down, idle, then each speed, slowest first.
fn states(down: f64, idle: f64, speeds: &[f64]) -> Vec<(String, f64)> {
    let mut s = vec![("DOWN".to_string(), down), ("IDLE".to_string(), idle)];
    s.extend(speeds.iter().enumerate().map(|(i, r)| (format!("V{i}P{}", speeds.len() - 1 - i), *r)));
    s
}

/// The M5 Pro's Performance and Super cluster speed tables, megahertz.
const PERFORMANCE: [f64; 15] = [1344.0, 1644.0, 1992.0, 2304.0, 2652.0, 2964.0, 3240.0, 3504.0, 3696.0, 3876.0, 4044.0, 4176.0, 4284.0, 4308.0, 4380.0];
const SUPER: [f64; 20] = [1308.0, 1620.0, 1980.0, 2292.0, 2580.0, 2880.0, 3180.0, 3432.0, 3648.0, 3828.0, 3984.0, 4104.0, 4188.0, 4236.0, 4284.0, 4308.0, 4332.0, 4428.0, 4512.0, 4608.0];

#[test]
fn a_cores_counts_give_its_shares_and_clock_and_counts_that_miss_the_reading() {
    // MCPU10 over 1.0074 s as IOReport counted it; the expected figures were worked out apart from Loop.
    let m10 = states(0.0, 5_997_647.0, &[6_323_930.0, 1_036_307.0, 2_270_281.0, 3_054_174.0, 5_246_507.0, 0.0, 110_084.0, 16_395.0, 50_477.0, 19_104.0, 0.0, 0.0, 0.0, 0.0, 50_813.0]);
    let r = core_residency(&m10, Some(&PERFORMANCE), Some(24e6 * 1.0074)).expect("counts cover the reading");
    assert!((r.active - 0.751_914_431_169_555).abs() < 1e-12 && r.down == 0.0 && (r.mhz.unwrap() - 2_011.945_772_687_004).abs() < 1e-9);
    // PCPU0, its cluster asleep part of the time.
    let p0 = states(7_164_411.0, 13_759_288.0, &[244_243.0, 0.0, 639_412.0, 870_168.0, 399_443.0, 159_505.0, 267_683.0, 305_686.0, 166_172.0, 82_034.0, 4_275.0, 5_431.0, 0.0, 0.0, 0.0, 0.0, 0.0, 111_217.0, 0.0, 0.0]);
    let r = core_residency(&p0, Some(&SUPER), Some(24e6 * 1.0074)).unwrap();
    assert!((r.active - 0.134_632_255_603_3).abs() < 1e-12 && (r.down - 0.296_307_559_528_595).abs() < 1e-12 && (r.mhz.unwrap() - 2_587.259_363_204_7).abs() < 1e-9);
    let one_more = core_residency(&states(0.0, 5_997_646.0, &[6_323_931.0]), None, None).unwrap();
    let base = core_residency(&states(0.0, 5_997_647.0, &[6_323_930.0]), None, None).unwrap();
    assert!((0.0..1e-7).contains(&(one_more.active - base.active)) && one_more.active != base.active);
    let asleep = core_residency(&states(24e6, 0.0, &[0.0; 15]), Some(&PERFORMANCE), Some(24e6)).unwrap();
    assert_eq!((asleep.active, asleep.down, asleep.mhz), (0.0, 1.0, None));
    let idle = core_residency(&states(0.0, 24e6, &[0.0; 15]), Some(&PERFORMANCE), Some(24e6)).unwrap();
    assert_eq!((idle.active, idle.down, idle.mhz), (0.0, 0.0, None));
    let busy = core_residency(&states(0.0, 12e6, &[12e6]), None, Some(24e6)).unwrap();
    assert_eq!((busy.active, busy.mhz), (0.5, None));
    let mut top = [0.0; 20];
    top[19] = 24e6;
    assert_eq!(core_residency(&states(0.0, 0.0, &top), Some(&SUPER), Some(24e6)).unwrap().mhz, Some(4608.0));

    let second = 24e6;
    let of = |share: f64| states(0.0, second * share / 2.0, &[second * share / 2.0]);
    assert!(core_residency(&of(1.0 - COVERAGE_SLACK * 0.9), None, Some(second)).is_some() && core_residency(&of(1.0 + COVERAGE_SLACK * 0.9), None, Some(second)).is_some());
    assert!(core_residency(&of(0.5), None, Some(second)).is_none() && core_residency(&of(1.5), None, Some(second)).is_none());
    assert!(core_residency(&states(0.0, 0.0, &[0.0]), None, Some(second)).is_none() && core_residency(&states(0.0, 0.0, &[0.0]), None, None).is_none());
}

#[test]
fn counts_that_lag_are_carried_until_they_cover_the_time_and_the_unit_names_the_timebase() {
    let second = 24e6;
    let reading = |running: f64, idle: f64| states(0.0, idle, &[running]);
    let mut carried = CarriedCounts::default();
    assert!(carried.add(&reading(0.10 * second, 0.77 * second), second, 1.0).is_none());
    let (window, expected, span) = carried.add(&reading(0.20 * second, 0.93 * second), second, 1.0).expect("two seconds, covered");
    assert_eq!((expected, span), (2.0 * second, 2.0));
    assert!((core_residency(&window, None, Some(expected)).unwrap().active - 0.15).abs() < 1e-12);
    assert_eq!(carried.add(&reading(0.5 * second, 0.5 * second), second, 1.0).map(|w| w.2), Some(1.0));
    let mut stuck = CarriedCounts::default();
    for _ in 1..CARRY_READINGS {
        assert!(stuck.add(&reading(0.0, 0.1 * second), second, 1.0).is_none());
    }
    let (window, expected, _) = stuck.add(&reading(0.0, 0.1 * second), second, 1.0).unwrap();
    assert!(core_residency(&window, None, Some(expected)).is_none(), "a core that keeps falling short is turned down");
    let (window, expected, _) = CarriedCounts::default().add(&reading(0.0, 18.0 * second), second, 1.0).unwrap();
    assert!(core_residency(&window, None, Some(expected)).is_none(), "a backlog is turned down");
    let mut changed = CarriedCounts::default();
    assert!(changed.add(&reading(0.0, 0.5 * second), second, 1.0).is_none());
    assert_eq!(changed.add(&states(0.0, second, &[0.0, 0.0]), second, 1.0).map(|w| w.2), Some(1.0));
    for (unit, want) in [("24Mticks", Some(24e6)), (" 1000ticks ", Some(1000.0)), ("32kticks", Some(32e3)), ("ticks", None), ("mJ", None)] {
        assert_eq!(counts_per_second(unit), want, "{unit}");
    }
}

fn ticks(user: u32, system: u32, idle: u32, nice: u32) -> Ticks {
    [user, system, idle, nice]
}

#[test]
fn each_cores_ticks_give_its_shares_and_the_whole_mac_weighs_each_core_by_its_ticks() {
    let s = tick_shares(&[ticks(1000, 500, 8000, 10), ticks(0, 0, 0, 0)], &[ticks(1030, 520, 8040, 20), ticks(0, 0, 100, 0)]).unwrap();
    assert_eq!(s.cores, vec![(0.4, 0.2), (0.0, 0.0)], "nice counts as user");
    assert_eq!((s.user, s.system, s.idle), (40.0 / 200.0, 20.0 / 200.0, 140.0 / 200.0));
    assert_eq!(tick_shares(&[ticks(0, 0, 0, 0); 2], &[ticks(100, 0, 0, 0), ticks(0, 0, 300, 0)]).unwrap().user, 0.25);
    // 32-bit counters wrap after about 497 days: 9 to the top, one to wrap, then 40.
    let s = tick_shares(&[ticks(u32::MAX - 9, 0, u32::MAX - 49, 0)], &[ticks(40, 0, 0, 0)]).unwrap();
    assert_eq!((s.cores, s.idle), (vec![(0.5, 0.0)], 0.5));
    let same = [ticks(5, 5, 5, 5)];
    let s = tick_shares(&same, &same).unwrap();
    assert_eq!((s.cores[0], s.user, s.system, s.idle), ((0.0, 0.0), 0.0, 0.0, 1.0));
    assert!(tick_shares(&same, &[ticks(5, 5, 5, 5); 2]).is_none() && tick_shares(&[], &[]).is_none());
}

#[test]
fn cluster_letters_name_each_kind_and_without_the_device_tree_sysctl_names_are_used_slowest_first() {
    use CoreKind::*;
    for (letter, top_is_super, want) in [('E', false, Some(Efficiency)), ('P', false, Some(Performance)), ('M', true, Some(Performance)), ('P', true, Some(SuperCore)), ('E', true, Some(Efficiency)), ('X', false, None)] {
        assert_eq!(CoreKind::from_cluster(letter, top_is_super), want, "{letter} {top_is_super}");
    }
    assert_eq!([CoreKind::from_level_name("Super"), CoreKind::from_level_name("Efficiency"), CoreKind::from_level_name("Performance")], [SuperCore, Efficiency, Performance]);
    let level = |name: &str, n: usize| (name.to_string(), n);
    assert_eq!(kinds_from_levels(&[level("Performance", 2), level("Efficiency", 3)], 5), vec![Efficiency, Efficiency, Efficiency, Performance, Performance]);
    assert_eq!(kinds_from_levels(&[level("Super", 1), level("Performance", 2), level("Efficiency", 1)], 4), vec![Efficiency, Performance, Performance, SuperCore]);
    assert_eq!(kinds_from_levels(&[level("Super", 5), level("Performance", 10)], 15)[9..11], [Performance, SuperCore]);
    assert_eq!(kinds_from_levels(&[level("Performance", 2), level("Efficiency", 3)], 6), vec![Performance; 6], "tiers that don't add up say nothing sure");
}

#[test]
fn a_process_share_is_of_every_core_and_the_history_records_the_cpu_as_the_page_shows_it() {
    let snapshot_with = |cores: usize, user: f64, system: f64| {
        let core = CoreLoad { kind: CoreKind::Performance, cluster: 0, user: 0.0, system: 0.0, residency: None };
        Snapshot { cpu: CpuSnapshot { user, system, idle: 1.0 - user - system, cores: vec![core; cores], ..Default::default() }, ..Default::default() }
    };
    let s = snapshot_with(10, 0.0, 0.0);
    assert_eq!(((s.cpu.core_count(), s.cpu.share(250.0)), CpuSnapshot::default().core_count()), ((10, 25.0), sys::processor_count().max(1)));
    let v = snapshot_with(4, 0.125, 0.0625).metric_values();
    assert_eq!((v[&MetricKey::Cpu], v[&MetricKey::CpuUser], v[&MetricKey::CpuSystem]), (0.1875, 0.125, 0.0625));
}

#[test]
fn counted_residency_is_taken_only_core_for_core_and_the_gpus_clock_is_the_average_while_on() {
    let core = |kind| CoreLoad { kind, cluster: 0, user: 0.5, system: 0.0, residency: None };
    let res = CoreResidency { active: 0.3, down: 0.1, mhz: Some(2000.0), span: 1.0 };
    let mut cpu = CpuSnapshot { cores: vec![core(CoreKind::Efficiency), core(CoreKind::Performance)], ..Default::default() };
    cpu.take_residency(&[(CoreKind::Efficiency, Some(res.clone())), (CoreKind::Performance, None)]);
    assert_eq!((cpu.cores[0].residency.clone(), cpu.cores[1].residency.clone()), (Some(res.clone()), None));
    cpu.take_residency(&[(CoreKind::Performance, Some(res.clone())), (CoreKind::Performance, Some(res.clone()))]);
    cpu.take_residency(&[(CoreKind::Efficiency, Some(res))]);
    assert!(cpu.cores[1].residency.is_none(), "a list that does not match kind for kind or in length is left alone");
    let gpu = GpuStates { speeds: vec![(338.0, 0.25), (1000.0, 0.25)], ..Default::default() };
    assert_eq!((gpu.mhz(), GpuStates::default().mhz()), (Some(669.0), None));
}
