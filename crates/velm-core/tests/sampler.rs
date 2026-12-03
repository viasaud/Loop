//! The whole sampler: what a pass reads depends on what is on show.

use velm_core::sampler::{Sampler, SamplerOptions};

fn live() -> bool {
    std::env::var("VELM_SKIP_LIVE_TESTS").is_err()
}

#[test]
fn the_developer_reading_is_none_until_read_and_dropped_when_not_asked_for() {
    if !live() {
        return;
    }
    // The Developer page once said "0 agents, 0 servers" while three ran: it took the empty
    // reading of a pass that wasn't asked for one as "nothing running".
    let mut s = Sampler::new();
    let hidden = SamplerOptions::default();
    let open = SamplerOptions { developer: true, ..SamplerOptions::default() };
    assert_eq!(s.sample(&hidden).developer, None, "not asked for, not read");
    assert!(s.sample(&open).developer.is_some(), "asked for, read in the same pass");
    // Closed again: nothing is carried over, so a pass that reopens it without reading the
    // process list (not due yet) says "not read" rather than show what ran before.
    assert_eq!(s.sample(&hidden).developer, None);
    let not_due = SamplerOptions { process_interval: 3600.0, ..open.clone() };
    assert_eq!(s.sample(&not_due).developer, None, "an old reading came back");
    assert!(s.sample(&open).developer.is_some());
}
