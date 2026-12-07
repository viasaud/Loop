//! Development aid, debug builds only: the Overview drawn with made-up alerts or with nothing
//! read, so states that can't be brought about on demand can be checked. `--snapshot <folder>
//! --only overview --overview-case <alerts|long|bare>`.

use crate::store::{InsightEvent, Status};
use std::sync::Mutex;
use loop_core::insights::{Insight, Severity};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

/// What the page is drawn from in place of the store's.
pub struct Case {
    pub insights: Vec<Insight>,
    pub events: Vec<InsightEvent>,
    /// Nothing read yet: no Mac name, no readings, no history and no apps.
    pub bare: bool,
}

/// The made-up state asked for, in a debug build, at `now`.
pub fn case(now: f64) -> Option<Case> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let name = loop_core::sys::lock(&CASE).clone()?;
    match name.as_str() {
        "alerts" => Some(alerts(now, false)),
        "long" => Some(alerts(now, true)),
        "bare" => Some(Case { insights: Vec::new(), events: Vec::new(), bare: true }),
        _ => None,
    }
}

fn insight(id: &str, severity: Severity, symbol: &str, title: &str, detail: &str, since: f64) -> Insight {
    Insight { id: id.into(), severity, title: title.into(), detail: detail.into(), symbol: symbol.into(), since, app_id: None }
}

fn event(i: &Insight, status: Status) -> InsightEvent {
    InsightEvent { id: format!("{}@{}", i.id, i.since), date: i.since, insight: i.clone(), status }
}

/// A day with alerts through it, two of them still going on; `long`, with names that run long.
fn alerts(now: f64, long: bool) -> Case {
    let h = 3600.0;
    let app = if long { "Adobe Photoshop 2027 (Prerelease Build)" } else { "Xcode" };
    let saturated = insight("cpu.saturated", Severity::Warning, "gauge.with.dots.needle.100percent", "Total CPU at 90% or more for 2m", &format!("{app} is using the most"), now - 0.2 * h);
    let thermal = insight("thermal", Severity::Serious, "thermometer.high", "Thermal state: serious", "macOS is slowing the Mac down to cool it", now - 0.6 * h);
    let past = [
        (insight("disk.low", Severity::Warning, "internaldrive", "Startup disk below 10% free", "", now - 21.0 * h), Status::Cleared(now - 20.8 * h)),
        (insight("memory.pressure", Severity::Warning, "memorychip", "Memory pressure is high", "", now - 15.0 * h), Status::Cleared(now - 12.5 * h)),
        (insight("cpu.xcode", Severity::Warning, "cpu", &format!("{app}: CPU above 80% for 2m"), "", now - 14.0 * h), Status::Cleared(now - 13.2 * h)),
        (insight("thermal", Severity::Serious, "thermometer.high", "Thermal state: serious", "", now - 6.0 * h), Status::Quit(now - 5.6 * h)),
        (insight("growth.safari", Severity::Warning, "chart.line.uptrend.xyaxis", "Safari: memory up 1 GB or more in 15m", "", now - 3.0 * h), Status::Cleared(now - 2.9 * h)),
    ];
    let mut events: Vec<InsightEvent> = past.iter().map(|(i, s)| event(i, *s)).collect();
    events.push(event(&thermal, Status::Open));
    events.push(event(&saturated, Status::Open));
    Case { insights: vec![saturated, thermal], events, bare: false }
}
