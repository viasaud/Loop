//! The Specs page: what the Mac is made of, every fixed fact in one place, so the other pages
//! can keep to what changes.

use super::common::fact_rows;
use super::text::{big, capitalized, count128};
use crate::app::App;
use crate::ui::ctx::Ui;
use super::common::table_stack;
use crate::ui::widgets::{page_title, Block};
use velm_core::format as fmt;
use velm_core::models::{BatterySnapshot, DiskSnapshot, MemorySnapshot};
use velm_core::specs::MacSpecs;

type Facts = Vec<(String, String)>;

/// Reads what can change since the page was last open: the battery's capacity, the SSD's
/// health and the screens attached. The rest is read the first time only.
pub fn refresh(app: &mut App) {
    match &mut app.store.specs {
        Some(specs) => velm_core::specs::refresh(specs),
        None => app.store.specs = Some(velm_core::specs::read()),
    }
    app.page_state.displays = displays(app);
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    if app.store.specs.is_none() {
        refresh(app);
    }
    let app = &*app;
    let st = &app.store;
    let Some(specs) = &st.specs else { return 0.0 };
    let s = &st.snapshot;

    let cy = y + page_title(ui, "Specs", x, y, w);

    let mut sections: Vec<(&str, Facts)> = vec![
        ("Mac", mac(specs)),
        ("Processor", processor(specs)),
        ("Graphics", graphics(specs, s.gpu.states.as_ref().and_then(|g| g.max_mhz))),
        ("Memory", memory(specs, &s.memory)),
        ("Storage", storage(&s.disk)),
        ("SSD health", drive_health(specs)),
        ("Battery", battery(specs, &s.battery)),
    ];
    sections.extend(app.page_state.displays.iter().map(|(name, facts)| (name.as_str(), facts.clone())));
    sections.retain(|(_, f)| !f.is_empty());

    let tables: Vec<_> = sections.iter().map(|(title, facts)| move |ui: &mut Ui, x, y, w| fact_rows(ui, title, facts, x, y, w)).collect();
    let blocks: Vec<Block> = tables.iter().map(|t| t as Block).collect();
    cy - y + table_stack(ui, x, cy, w, &blocks)
}

fn fact(name: &str, value: impl Into<String>) -> (String, String) {
    (name.to_string(), value.into())
}

fn mac(s: &MacSpecs) -> Facts {
    let mut f = Vec::new();
    if let Some(m) = &s.model_name {
        f.push(fact("Model", m));
    }
    if let Some(i) = &s.identifier {
        f.push(fact("Identifier", i));
    }
    if let Some(c) = &s.chip {
        f.push(fact("Chip", c));
    }
    if let Some(v) = &s.os_version {
        f.push(fact("macOS", s.os_build.as_ref().map_or(v.clone(), |b| format!("{v} ({b})"))));
    }
    f
}

fn processor(s: &MacSpecs) -> Facts {
    let mut f = Vec::new();
    let total: i64 = s.cores.iter().map(|k| k.count).sum();
    if total > 0 {
        f.push(fact("Cores", total.to_string()));
    }
    if s.logical_cpus > total && total > 0 {
        f.push(fact("Threads", s.logical_cpus.to_string()));
    }
    // Each kind of core: how many, how fast at most, and the L2 cache its clusters share.
    for k in &s.cores {
        let mut parts = Vec::new();
        if s.cores.len() > 1 {
            parts.push(k.count.to_string());
        }
        if let Some(mhz) = k.max_mhz {
            parts.push(format!("up to {}", fmt::clock(mhz)));
        }
        if let Some(l2) = k.l2_cache {
            parts.push(format!("{} L2", fmt::capacity(l2)));
        }
        if parts.is_empty() {
            continue;
        }
        let name = if k.name.is_empty() || s.cores.len() == 1 { "Each core".to_string() } else { format!("{} cores", k.name) };
        f.push((name, parts.join(" · ")));
    }
    f
}

fn graphics(s: &MacSpecs, max_mhz: Option<f64>) -> Facts {
    let mut f = Vec::new();
    if let Some(n) = &s.gpu_name
        && s.chip.as_ref() != Some(n)
    {
        f.push(fact("GPU", n));
    }
    if let Some(c) = s.gpu_cores {
        f.push(fact("Cores", c.to_string()));
    }
    if let Some(m) = s.gpu_max_mhz.or(max_mhz).filter(|m| *m > 0.0) {
        f.push(fact("Clock speed", format!("Up to {}", fmt::clock(m))));
    }
    // What caps the size of a model run on the GPU.
    if let Some(mb) = s.gpu_wire_limit_mb {
        f.push(fact("GPU memory limit", if mb == 0 { "Set by macOS".to_string() } else { fmt::bytes(mb << 20) }));
    }
    f
}

/// The memory's size and type, and whether memory tagging guards it (the kernel sets aside
/// storage for its tags: none on a Mac without it, and no count on a kernel too old to give one).
fn memory(s: &MacSpecs, m: &MemorySnapshot) -> Facts {
    let mut f = Vec::new();
    if s.memory > 0 {
        f.push(fact("Size", fmt::capacity(s.memory)));
    }
    if let Some(t) = &s.memory_type {
        f.push(fact("Type", t));
    }
    if m.pages.revision >= 3 && m.pages.tag_storage > 0 {
        f.push(fact("Memory tagging", "On"));
    }
    f
}

/// The drive the startup disk is on: what it is, how it connects, how it is formatted and how big.
fn storage(d: &DiskSnapshot) -> Facts {
    let mut f = Vec::new();
    if let Some(drive) = &d.drive {
        f.push(fact("Model", &drive.model));
        let kind = if drive.solid_state { "SSD" } else { "disk" };
        let place = if drive.internal { "internal" } else { "external" };
        f.push(fact("Connection", if drive.interconnect.is_empty() { format!("{place} {kind}") } else { format!("{}, {place} {kind}", drive.interconnect) }));
    }
    let Some(boot) = d.boot() else { return f };
    if !boot.file_system.is_empty() {
        let encrypted = d.startup.as_ref().is_some_and(|l| l.encrypted) && !boot.file_system.contains("Encrypted");
        f.push(fact("Format", if encrypted { format!("{}, encrypted", boot.file_system) } else { boot.file_system.clone() }));
    }
    let size = d.drive.as_ref().map_or(0, |dr| dr.size);
    f.push(fact("Capacity", if size > boot.total { format!("{} ({} usable)", fmt::storage(size), fmt::storage(boot.total)) } else { fmt::storage(boot.total) }));
    if let Some(trim) = d.drive.as_ref().and_then(|dr| dr.trim) {
        f.push(fact("TRIM", if trim { "On" } else { "Off" }));
    }
    f
}

/// What the SSD's own health log says: how worn it is, how much it has written and read in
/// its life, and how it has been treated.
fn drive_health(s: &MacSpecs) -> Facts {
    let Some(h) = &s.drive_health else { return Vec::new() };
    let mut f = Vec::new();
    let warnings = h.warnings();
    if !warnings.is_empty() {
        f.push(fact("Warning", capitalized(&warnings.join(", "))));
    }
    f.push(fact("Wear", format!("{}% of rated life used", h.percent_used)));
    f.push(fact("Spare space", format!("{}% left, warning below {}%", h.available_spare, h.spare_threshold)));
    f.push(fact("Data written", big(h.bytes_written)));
    f.push(fact("Data read", big(h.bytes_read)));
    f.push(fact("Time powered on", format!("{} {}", count128(h.power_on_hours), if h.power_on_hours == 1 { "hour" } else { "hours" })));
    f.push(fact("Power cycles", count128(h.power_cycles)));
    f.push(fact("Unsafe shutdowns", count128(h.unsafe_shutdowns)));
    f.push(fact("Media errors", count128(h.media_errors)));
    f
}

fn battery(s: &MacSpecs, b: &BatterySnapshot) -> Facts {
    let mut f = Vec::new();
    if !b.present {
        return f;
    }
    if let Some(c) = &b.condition {
        f.push(fact("Condition", c));
    }
    if let Some(h) = b.health_percent {
        f.push(fact("Maximum capacity", format!("{h}%")));
    }
    if let Some(bs) = &s.battery {
        f.push(match bs.full_mah {
            Some(full) => fact("Full charge", format!("{} of {} mAh", fmt::count(full), fmt::count(bs.design_mah))),
            None => fact("Design capacity", format!("{} mAh", fmt::count(bs.design_mah))),
        });
    }
    if let Some(c) = b.cycle_count {
        f.push(fact("Cycle count", b.design_cycles.map_or(fmt::count(c), |d| format!("{} of {}", fmt::count(c), fmt::count(d)))));
    }
    f
}

/// Every screen attached, each with its own table: the panel's resolution and size, how fast
/// it can refresh and is refreshing, what it looks like now, and its colour.
fn displays(app: &App) -> Vec<(String, Facts)> {
    use objc2_app_kit::NSDisplayGamut;
    use objc2_foundation::NSNumber;
    objc2_app_kit::NSScreen::screens(app.mtm)
        .iter()
        .map(|screen| {
            let name = screen.localizedName().to_string();
            let id = screen
                .deviceDescription()
                .objectForKey(&objc2_foundation::NSString::from_str("NSScreenNumber"))
                .and_then(|n| n.downcast::<NSNumber>().ok())
                .map(|n| n.unsignedIntValue());
            let mut f = Vec::new();
            match id.and_then(velm_core::display::panel) {
                Some(p) => {
                    f.push(fact("Resolution", format!("{} × {}", p.native.0, p.native.1)));
                    if let Some(inches) = p.inches() {
                        f.push(fact("Size", format!("{inches:.1} inches")));
                    }
                    let fastest = p.max_hz.max(screen.maximumFramesPerSecond() as f64);
                    if fastest > 0.0 {
                        // A ProMotion panel left to adapt slows to its slowest interval when
                        // nothing moves.
                        let slowest = screen.maximumRefreshInterval();
                        let adaptive = slowest > screen.minimumRefreshInterval() + 1e-4 && slowest > 0.0;
                        let value = if p.hz > 0.0 && p.hz.round() < fastest.round() {
                            format!("Up to {fastest:.0} Hz, set to {:.0} Hz", p.hz)
                        } else if adaptive {
                            format!("{:.0}–{fastest:.0} Hz, adaptive", 1.0 / slowest)
                        } else {
                            format!("Up to {fastest:.0} Hz")
                        };
                        f.push(fact("Refresh rate", value));
                    }
                    f.push(fact("Looks like", format!("{} × {}", p.looks_like.0, p.looks_like.1)));
                }
                None => {
                    let size = screen.frame().size;
                    f.push(fact("Looks like", format!("{:.0} × {:.0}", size.width, size.height)));
                }
            }
            let mut colour = vec![if screen.canRepresentDisplayGamut(NSDisplayGamut::P3) { "P3 wide colour" } else { "sRGB" }];
            if screen.maximumPotentialExtendedDynamicRangeColorComponentValue() > 1.0 {
                colour.push("HDR");
            }
            f.push(fact("Colour", colour.join(" · ")));
            (name, f)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(facts: &'a Facts, name: &str) -> Option<&'a str> {
        facts.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    #[test]
    fn graphics_says_the_gpus_memory_limit() {
        let mut s = MacSpecs::default();
        assert_eq!(value(&graphics(&s, None), "GPU memory limit"), None, "nothing read for it");
        s.gpu_wire_limit_mb = Some(0);
        assert_eq!(value(&graphics(&s, None), "GPU memory limit"), Some("Set by macOS"));
        s.gpu_wire_limit_mb = Some(8192);
        assert_eq!(value(&graphics(&s, None), "GPU memory limit"), Some("8.00 GB"));
    }

    #[test]
    fn memory_says_whether_it_is_tagged() {
        let mut m = MemorySnapshot::default();
        assert_eq!(value(&memory(&MacSpecs::default(), &m), "Memory tagging"), None, "no tag storage");
        m.pages.tag_storage = 49_152;
        m.pages.revision = 3;
        assert_eq!(value(&memory(&MacSpecs::default(), &m), "Memory tagging"), Some("On"));
        // A kernel too old to count tag storage says nothing of it.
        m.pages.revision = 2;
        assert_eq!(value(&memory(&MacSpecs::default(), &m), "Memory tagging"), None);
    }
}
