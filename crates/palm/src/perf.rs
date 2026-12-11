//! Timings, for working on Palm's speed: run any build with `PALM_PERF=1` and it prints how long
//! startup took to reach each stage, then every ten seconds, per surface and page, how many
//! passes it made and what they cost (the measuring pass and the painting pass apart), and how
//! tall the surface was. Off, it costs one check of a flag per pass.

use crate::ui::canvas::Surface;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use palm_core::link::PageId as Page;

/// Whether timings are being taken: `PALM_PERF` is set in the environment.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PALM_PERF").is_some())
}

/// When the process started, as near as Palm can tell: the first thing `main` does is ask.
pub fn started() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Prints how long after starting Palm reached a stage, the first time it does.
pub fn mark(stage: &'static str) {
    static SEEN: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    if !enabled() {
        return;
    }
    let mut seen = crate::sys::locked(&SEEN);
    if !seen.contains(&stage) {
        seen.push(stage);
        eprintln!("palm perf: {:>7.1} ms  {stage}", started().elapsed().as_secs_f64() * 1000.0);
    }
}

fn name(surface: Surface) -> &'static str {
    match surface {
        Surface::Sidebar => "sidebar",
        Surface::Page => "page",
        Surface::Overlay => "overlay",
        Surface::Notch => "notch",
    }
}

#[derive(Default)]
struct Totals {
    passes: u32,
    time: Duration,
    worst: Duration,
    height: f64,
}

struct Report {
    since: Instant,
    /// By surface, page and whether the pass only measured.
    totals: BTreeMap<(&'static str, &'static str, bool), Totals>,
}

thread_local! {
    static REPORT: RefCell<Option<Report>> = const { RefCell::new(None) };
}

/// Counts one pass over a surface that took `time`.
pub fn record(surface: Surface, page: Page, dry: bool, time: Duration, height: f64) {
    REPORT.with(|cell| {
        let mut cell = cell.borrow_mut();
        let report = cell.get_or_insert_with(|| Report { since: Instant::now(), totals: BTreeMap::new() });
        let t = report.totals.entry((name(surface), page.raw(), dry)).or_default();
        t.passes += 1;
        t.time += time;
        t.worst = t.worst.max(time);
        t.height = height;
        let elapsed = report.since.elapsed();
        if elapsed >= Duration::from_secs(10) {
            for ((surface, page, dry), t) in &report.totals {
                let average = t.time.as_secs_f64() * 1000.0 / f64::from(t.passes.max(1));
                let share = t.time.as_secs_f64() / elapsed.as_secs_f64() * 100.0;
                eprintln!(
                    "palm perf: {surface:<7} {page:<10} {:<7} {:>4} passes  {average:6.2} ms each  {:6.2} ms worst  {share:5.2}% of a core  {:.0} pt tall",
                    if *dry { "measure" } else { "paint" },
                    t.passes,
                    t.worst.as_secs_f64() * 1000.0,
                    t.height,
                );
            }
            *cell = None;
        }
    });
}

/// Notes how many pixel buffers a surface holds after a paint, when the count changes.
pub fn buffers(surface: Surface, count: usize, bytes: usize) {
    thread_local! {
        static LAST: RefCell<BTreeMap<&'static str, usize>> = const { RefCell::new(BTreeMap::new()) };
    }
    let name = name(surface);
    LAST.with(|last| {
        if last.borrow_mut().insert(name, count) != Some(count) {
            eprintln!("palm perf: {name} holds {count} buffers, {:.1} MB", bytes as f64 / 1_048_576.0);
        }
    });
}

/// Notes a frame that waited because the window server still held every buffer.
pub fn frame_waited(surface: Surface) {
    if enabled() {
        eprintln!("palm perf: {} frame waited: every buffer still held", name(surface));
    }
}

/// Notes something on the main thread that took long enough to hold up a frame.
pub fn slow(what: &str, time: Duration) {
    if enabled() && time >= Duration::from_millis(8) {
        eprintln!("palm perf: slow {what}: {:.1} ms", time.as_secs_f64() * 1000.0);
    }
}

/// Watches the main thread: every 20 ms it asks to be run again, and says when it ran late by
/// more than 50 ms, as a frame held up that long shows as a stall.
pub fn watch_main() {
    if !enabled() {
        return;
    }
    fn tick(asked: Instant) {
        let late = asked.elapsed().saturating_sub(Duration::from_millis(20));
        if late >= Duration::from_millis(50) {
            eprintln!("palm perf: main thread stalled {:.0} ms", late.as_secs_f64() * 1000.0);
        }
        let now = Instant::now();
        crate::app::dispatch_after(0.02, move || tick(now));
    }
    tick(Instant::now());
}
