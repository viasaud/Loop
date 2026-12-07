//! Per-process traffic from `nettop`, followed connection by connection.

use crate::models::Pid;
use crate::sys::{self, Date};
use std::collections::HashMap;

/// Attributes traffic to processes using `nettop`, the only unprivileged source macOS offers.
///
/// Each poll is a short one-shot run, so there is never a helper process left behind. Traffic
/// is followed connection by connection: a process's total drops when one of its connections
/// closes (it takes its bytes with it), so a change in the total would hide what the process's
/// other connections moved. A connection that opened since the last poll counts everything it
/// has moved, all of it since then.
#[derive(Default)]
pub struct NetTopMonitor {
    /// Each connection's bytes in and out at the last poll, by process, connection and which of
    /// a process's identical connections it is.
    flows: HashMap<(Pid, String, usize), (f64, f64)>,
    polled: Option<Date>,
    /// When `nettop` was last run, whether or not it gave flows, so a failing run isn't repeated
    /// every sample.
    attempted: Option<Date>,
    rates: HashMap<Pid, (f64, f64)>,
}

impl NetTopMonitor {
    /// The latest per-process rates (down, up), refreshed at most every `minimum_interval`.
    pub fn poll(&mut self, now: Date, minimum_interval: f64) -> HashMap<Pid, (f64, f64)> {
        if !self.due(now, minimum_interval) {
            return self.rates.clone();
        }
        self.attempted = Some(now);
        let Some(text) = run_nettop() else {
            return self.rates.clone();
        };
        // Timed as `nettop` answers: its run takes a few milliseconds of its own.
        self.update(&parse_nettop(&text), sys::now());
        self.rates.clone()
    }

    fn due(&self, now: Date, minimum_interval: f64) -> bool {
        !matches!(self.attempted, Some(p) if now - p < minimum_interval && p <= now)
    }

    /// Takes in one run's connections, read at `at`.
    pub fn update(&mut self, rows: &[NettopFlow], at: Date) {
        if rows.is_empty() {
            return;
        }
        let mut next = HashMap::with_capacity(rows.len());
        let mut moved: HashMap<Pid, (f64, f64)> = HashMap::new();
        let mut seen: HashMap<(Pid, &str), usize> = HashMap::new();
        for row in rows {
            let nth = seen.entry((row.pid, &row.flow)).or_insert(0);
            let key = (row.pid, row.flow.clone(), *nth);
            *nth += 1;
            let change = match self.flows.get(&key) {
                Some(&(before_in, before_out)) if row.bytes_in >= before_in && row.bytes_out >= before_out => (row.bytes_in - before_in, row.bytes_out - before_out),
                // Counters lower than before: a new connection between the same two ends.
                Some(_) => (row.bytes_in, row.bytes_out),
                None if self.polled.is_some() => (row.bytes_in, row.bytes_out),
                None => (0.0, 0.0),
            };
            let m = moved.entry(row.pid).or_default();
            m.0 += change.0;
            m.1 += change.1;
            next.insert(key, (row.bytes_in, row.bytes_out));
        }
        self.rates.clear();
        if let Some(polled) = self.polled {
            let elapsed = at - polled;
            if elapsed > 0.0 && elapsed < 60.0 {
                self.rates = moved.into_iter().filter(|(_, (d, u))| *d > 0.0 || *u > 0.0).map(|(pid, (d, u))| (pid, (d / elapsed, u / elapsed))).collect();
            }
        }
        self.flows = next;
        self.polled = Some(at);
        self.attempted = Some(at);
    }

    pub fn reset(&mut self) {
        self.flows.clear();
        self.rates.clear();
        self.polled = None;
        self.attempted = None;
    }
}

fn run_nettop() -> Option<String> {
    // -n skips reverse DNS, which is what makes a one-shot sample return instantly.
    // -t external leaves out loopback, so an app talking to itself on localhost is not
    // counted as traffic the headline figure (which reads the real interfaces) never sees.
    // Without -P it lists each connection under its process.
    sys::run_text("/usr/bin/nettop", &["-L", "1", "-x", "-n", "-t", "external", "-J", "bytes_in,bytes_out"])
}

/// One connection's bytes in and out, as `nettop` lists it under its process.
#[derive(Clone, Debug, PartialEq)]
pub struct NettopFlow {
    pub pid: Pid,
    /// The connection as `nettop` names it ("tcp4 10.0.0.2:51234<->17.57.146.56:443"); empty for
    /// a process listed without connections.
    pub flow: String,
    pub bytes_in: f64,
    pub bytes_out: f64,
}

/// Splits a `name,bytes_in,bytes_out,` row from the right, so a name with a comma in it keeps it.
fn nettop_fields(line: &str) -> Option<(&str, f64, f64)> {
    let mut fields = line.strip_suffix(',').unwrap_or(line).rsplitn(3, ',');
    let bytes_out = fields.next()?.parse().ok()?;
    let bytes_in = fields.next()?.parse().ok()?;
    Some((fields.next()?, bytes_in, bytes_out))
}

/// Parses one process row, `name.pid,bytes_in,bytes_out,`: its process and bytes.
pub fn parse_nettop_line(line: &str) -> Option<(Pid, f64, f64)> {
    let (name, bytes_in, bytes_out) = nettop_fields(line)?;
    if name.contains("<->") {
        return None;
    }
    let dot = name.rfind('.')?;
    Some((name[dot + 1..].parse().ok()?, bytes_in, bytes_out))
}

/// Each connection in a run of `nettop` without `-P`: a row for each process, its totals, then a
/// row for each of its connections. A process listed with no connections stands as one of its
/// own.
pub fn parse_nettop(text: &str) -> Vec<NettopFlow> {
    let mut out = Vec::new();
    // The process being read, its totals, and whether a connection followed it.
    let mut current: Option<(Pid, f64, f64, bool)> = None;
    let close = |current: Option<(Pid, f64, f64, bool)>, out: &mut Vec<NettopFlow>| {
        if let Some((pid, bytes_in, bytes_out, false)) = current {
            out.push(NettopFlow { pid, flow: String::new(), bytes_in, bytes_out });
        }
    };
    for line in text.lines() {
        if let Some((pid, bytes_in, bytes_out)) = parse_nettop_line(line) {
            close(current.take(), &mut out);
            current = Some((pid, bytes_in, bytes_out, false));
        } else if let Some((flow, bytes_in, bytes_out)) = nettop_fields(line)
            && flow.contains("<->")
            && let Some(c) = &mut current
        {
            c.3 = true;
            out.push(NettopFlow { pid: c.0, flow: flow.to_string(), bytes_in, bytes_out });
        }
    }
    close(current, &mut out);
    out
}

#[cfg(test)]
mod throttle_tests {
    use super::*;

    #[test]
    fn an_attempt_without_flows_still_holds_off_the_next() {
        let mut monitor = NetTopMonitor::default();
        assert!(monitor.due(100.0, 5.0));
        monitor.attempted = Some(100.0);
        assert!(!monitor.due(102.0, 5.0));
        assert!(monitor.due(105.0, 5.0));
    }
}
