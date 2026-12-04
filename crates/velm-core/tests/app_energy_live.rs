//! The sampler's energy for this process against the kernel's own counter. Its own test file, so
//! it runs in its own process: starting `ps` while other tests hold lock files made them flaky.

use std::collections::HashMap;
use velm_core::{processes, sys};

/// The kernel's own counter, read around two samples of the process list: what the sampler says
/// this process used between them lies between what the counter changed by in the gap between
/// the reads in the middle, and over the whole stretch.
#[test]
fn the_samplers_energy_for_this_process_lies_between_the_kernels_own_readings() {
    let me = std::process::id() as i32;
    let mut sampler = processes::ProcessSampler::default();
    let none = HashMap::new();
    let r0 = processes::rusage(me).unwrap().energy_nj;
    let first = sampler.sample(0.0, sys::now(), &none).expect("the process list");
    assert_eq!(first.interval, 0.0);
    let r1 = processes::rusage(me).unwrap().energy_nj;
    // Some light work: a few milliseconds of arithmetic, then waiting out the rest.
    let started = std::time::Instant::now();
    let mut x = 1u64;
    while started.elapsed().as_millis() < 200 {
        for _ in 0..2000 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::hint::black_box(x);
    let r2 = processes::rusage(me).unwrap().energy_nj;
    let t = sys::now();
    let second = sampler.sample(t - first.read_at, t, &none).expect("the process list");
    let r3 = processes::rusage(me).unwrap().energy_nj;
    assert!(second.read_at > first.read_at && second.interval > 0.0);
    let own = second.process(me).expect("this process in the list");
    assert!(r2 - r1 <= own.energy_nj && own.energy_nj <= r3 - r0, "{} not in {}..={}", own.energy_nj, r2 - r1, r3 - r0);
    let app = second.apps.iter().find(|a| a.pids.contains(&me)).unwrap();
    assert!(app.energy_nj >= own.energy_nj);
}
