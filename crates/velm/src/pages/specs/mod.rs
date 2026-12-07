//! The Specs page: what the Mac is made of, every fixed fact in one place, so the other pages
//! can keep to what changes. Drawn in the Power page's cards: a Mac card, the chip, then
//! the storage and each screen two to a row.

mod chip;
pub mod fake;

use crate::kit::{CARD_PAD, GUTTER, MAX_W, aside, card, pair, sheet, split_unit, Card, SheetCell, Figure, Half, page_title};
use crate::app::App;
use crate::ui::ctx::Ui;
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::text;
use crate::ui::widgets::{write, write_width};
use velm_core::format as fmt;
use velm_core::models::{DiskSnapshot, MemorySnapshot};
use velm_core::specs::MacSpecs;
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page { opened: refresh, in_menu: false, fake: fake::enable, ..Page::new(PageId::Specs, "Specs", "display", Group::Hardware, render) };

/// One screen: macOS's name for it, its colour, and the facts known of it.
/// What the page reads as it opens, kept while Velm runs.
#[derive(Default)]
pub struct SpecsState {
    /// What the Mac is made of, read the first time the page opens.
    pub mac: Option<velm_core::specs::MacSpecs>,
    /// Each screen's facts, by name, read each time the page opens.
    pub displays: Vec<Screen>,
}

pub struct Screen {
    name: String,
    tag: String,
    facts: Vec<(&'static str, Figure)>,
}

/// Reads what can change since the page was last open: the screens attached. The rest is read
/// the first time only.
pub fn refresh(app: &mut App) {
    match &mut app.page_state.specs.mac {
        Some(specs) => velm_core::specs::refresh(specs),
        None => app.page_state.specs.mac = Some(velm_core::specs::read()),
    }
    app.page_state.specs.displays = displays(app);
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    if app.page_state.specs.mac.is_none() {
        refresh(app);
    }
    let app = &*app;
    let st = &app.store;
    let made_up = fake::mac();
    let (specs, disk, memory, screens) = match &made_up {
        Some(m) => (Some(&m.specs), &m.disk, &m.memory, &m.screens),
        None => (app.page_state.specs.mac.as_ref(), &st.snapshot.disk, &st.snapshot.memory, &app.page_state.specs.displays),
    };
    let Some(specs) = specs else { return 0.0 };
    let s = &st.snapshot;
    let w = w.min(MAX_W);

    let mut cy = y + page_title(ui, PAGE.title, x, y, w) + GUTTER;
    cy += mac_card(ui, specs, disk, x, cy, w) + GUTTER;
    let chip_h = chip_card(ui, specs, memory, s.gpu.states.as_ref().and_then(|g| g.max_mhz), x, cy, w);
    if chip_h > 0.0 {
        cy += chip_h + GUTTER;
    }

    // The storage and the screens, two to a row; an odd one out takes the whole row.
    let storage = storage_cells(disk);
    let model = drive_model(disk);
    let screen_cells: Vec<Vec<SheetCell>> = screens.iter().map(|sc| sc.facts.iter().map(|(l, f)| SheetCell::new(*l, f.clone())).collect()).collect();
    let mut halves: Vec<Half> = Vec::new();
    if !storage.is_empty() {
        halves.push(Box::new(|ui, x, y, w, h| readings_card(ui, "Storage", &model, &storage, x, y, w, h)));
    }
    for (sc, cells) in screens.iter().zip(&screen_cells) {
        halves.push(Box::new(move |ui, x, y, w, h| readings_card(ui, &sc.name, &sc.tag, cells, x, y, w, h)));
    }
    let mut at = 0;
    for n in row_sizes(halves.len()) {
        cy += pair(ui, &halves[at..at + n], x, cy, w) + GUTTER;
        at += n;
    }
    cy - GUTTER - y
}

/// How many cards stand in each row of a flow of `n`: two, and an odd last one alone.
fn row_sizes(n: usize) -> Vec<usize> {
    (0..n).step_by(2).map(|i| (n - i).min(2)).collect()
}

/// A card of readings under a head of `name` and `tag`: in a half, two across; alone, as many
/// across as there are (up to four).
fn readings_card(ui: &mut Ui, name: &str, tag: &str, cells: &[SheetCell], x: f64, y: f64, w: f64, min_h: f64) -> f64 {
    let cols = if w > MAX_W * 0.75 { 4 } else { 2 };
    let right = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, tag, right, mid);
    // The name gives way to the tag, with at least 12 points between them.
    let room = w - CARD_PAD * 2.0 - write_width(ui, text::MUTED, tag) - 12.0;
    let head = Card::plain(name).fitted(ui, room).control(&right);
    card(ui, &head, x, y, w, min_h, |ui, x, y, w| sheet(ui, cells, cols, x, y, w))
}

fn count_figure(n: impl std::fmt::Display) -> Figure {
    vec![(n.to_string(), String::new())]
}

fn mac_title(s: &MacSpecs) -> (String, String) {
    let chip = s.chip.clone();
    match s.model_name.as_deref().map(split_model) {
        Some((name, inch)) => (name, [inch, chip].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")),
        None => (chip.clone().unwrap_or_else(|| "Mac".into()), String::new()),
    }
}

/// "MacBook Pro (14-inch, M5 Pro)" as its name and its size: ("MacBook Pro", Some("14-inch")). A
/// name without a size in it is returned whole.
fn split_model(model: &str) -> (String, Option<String>) {
    let inch = model.split_once(" (").and_then(|(name, rest)| {
        let inside = rest.trim_end_matches(')');
        inside.split(',').map(str::trim).find(|p| p.ends_with("-inch")).map(|p| (name.trim().to_string(), p.to_string()))
    });
    match inch {
        Some((name, inch)) => (name, Some(inch)),
        None => (model.to_string(), None),
    }
}

/// The model and chip, then macOS, the model's identifier, the storage and the battery's design capacity side by side.
fn mac_card(ui: &mut Ui, s: &MacSpecs, d: &DiskSnapshot, x: f64, y: f64, w: f64) -> f64 {
    let (name, line) = mac_title(s);
    let mut cells = Vec::new();
    if let Some(v) = &s.os_version {
        cells.push(SheetCell::new("macOS", vec![(v.clone(), s.os_build.clone().unwrap_or_default())]));
    }
    if let Some(id) = &s.identifier {
        cells.push(SheetCell::new("Model", count_figure(id)));
    }
    if let Some(c) = storage_cell(d) {
        cells.push(c);
    }
    if let Some(b) = &s.battery {
        cells.push(SheetCell::new("Battery", vec![(fmt::count(b.design_mah), "mAh".into())]));
    }
    let mut big_name = text::FIGURE;
    big_name.typo.size = 32.0;
    big_name.typo.line = 38.0;
    let head_h = 92.0;
    card(ui, &Card::headless(), x, y, w, 0.0, |ui, x, y, w| {
        write(ui, big_name, &name, Rect::new(x, y + 14.0, w, 38.0), Align::Left);
        write(ui, text::MUTED, &line, Rect::new(x, y + 54.0, w, 20.0), Align::Left);
        if cells.is_empty() {
            return head_h - 16.0;
        }
        crate::kit::hairline(ui, x, y + head_h, w);
        head_h + sheet(ui, &cells, cells.len(), x, y + head_h, w)
    })
}

/// The startup drive's size, as its maker states it.
fn storage_cell(d: &DiskSnapshot) -> Option<SheetCell> {
    let size = d.drive.as_ref().map_or(0, |dr| dr.size).max(d.boot().map_or(0, |b| b.total));
    (size > 0).then(|| SheetCell::new("Storage", vec![split_unit(&fmt::storage(size))]))
}

// MARK: Chip

/// The chip's name as etched on the die: "M5 PRO" for "Apple M5 Pro".
fn etched(chip: &str) -> String {
    chip.trim_start_matches("Apple ").to_uppercase()
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1 << 20) as f64
}

/// The clusters of every kind of core, in order: each kind's cores split by how many share an L2,
/// or one cluster for a kind whose cluster size isn't known.
fn clusters(s: &MacSpecs) -> Vec<chip::Cluster> {
    let mut out = Vec::new();
    for (kind, k) in s.cores.iter().enumerate() {
        let per = k.cores_per_l2.filter(|_| k.clusters().is_some()).unwrap_or(k.count.max(1));
        let mut left = k.count;
        while left > 0 {
            out.push(chip::Cluster { kind, cores: left.min(per), l2_mb: k.l2_cache.map(mb) });
            left -= per;
        }
    }
    out
}

/// What each kind of core says: how many, and how fast and how much L2 each cluster has.
fn kind_words(s: &MacSpecs) -> Vec<chip::Words> {
    s.cores
        .iter()
        .map(|k| {
            let title = if k.name.is_empty() || s.cores.len() == 1 { format!("{} cores", k.count) } else { format!("{} {}", k.count, k.name) };
            let sub = [k.max_mhz.map(fmt::clock), k.l2_cache.map(|b| format!("{} L2", fmt::capacity(b)))].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
            chip::Words { title, sub }
        })
        .collect()
}

/// The memory's size and type, and whether memory tagging guards it (the kernel sets aside
/// storage for its tags: none on a Mac without it, and no count on a kernel too old to give one).
fn memory_words(s: &MacSpecs, m: &MemorySnapshot) -> Option<chip::Words> {
    if s.memory == 0 {
        return None;
    }
    let tagged = m.pages.revision >= 3 && m.pages.tag_storage > 0;
    let sub = [s.memory_type.clone(), tagged.then(|| "tagged".to_string())].into_iter().flatten().collect::<Vec<_>>().join(", ");
    Some(chip::Words { title: format!("{} RAM", fmt::capacity(s.memory)), sub })
}

/// What the GPU's callouts say: its cores and clock, and what caps a model run on it.
fn gpu_words(s: &MacSpecs, max_mhz: Option<f64>) -> (Option<chip::Words>, Option<chip::Words>) {
    let cores = s.gpu_cores.filter(|n| *n > 0).map(|n| chip::Words {
        title: format!("{n} GPU cores"),
        sub: s.gpu_max_mhz.or(max_mhz).filter(|m| *m > 0.0).map_or(String::new(), |m| format!("Up to {}", fmt::clock(m))),
    });
    let limit = s.gpu_wire_limit_mb.map(|mb| chip::Words { title: "GPU memory".into(), sub: if mb == 0 { "Set by macOS".into() } else { fmt::capacity(mb << 20) } });
    (cores, limit)
}

/// "15-core CPU \u{b7} 16-core GPU".
fn chip_tag(s: &MacSpecs) -> String {
    let cpus: i64 = s.cores.iter().map(|k| k.count).sum();
    [(cpus > 0).then(|| format!("{cpus}-core CPU")), s.gpu_cores.filter(|n| *n > 0).map(|n| format!("{n}-core GPU"))].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
}

/// The chip: its name and cores in the head, then the chip drawn with the memory beside it.
/// Nothing, for a Mac that tells of neither its cores nor its GPU.
fn chip_card(ui: &mut Ui, s: &MacSpecs, m: &MemorySnapshot, gpu_max_mhz: Option<f64>, x: f64, y: f64, w: f64) -> f64 {
    let facts = chip_facts(s, m, gpu_max_mhz);
    if facts.clusters.is_empty() && facts.gpu_cores.is_none_or(|n| n <= 0) {
        return 0.0;
    }
    let tag = chip_tag(s);
    let right = |ui: &mut Ui, right: f64, mid: f64| aside(ui, text::MUTED, &tag, right, mid);
    // Titled by the chip's name, or not at all.
    let head = match s.chip.as_deref() {
        Some(name) => Card::plain(name).control(&right),
        None => Card::headless(),
    };
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| chip::draw(ui, &facts, x, y, w))
}

fn chip_facts(s: &MacSpecs, m: &MemorySnapshot, gpu_max_mhz: Option<f64>) -> chip::Chip {
    let (gpu, gpu_memory) = gpu_words(s, gpu_max_mhz);
    chip::Chip { etched: s.chip.as_deref().map(etched).unwrap_or_default(), clusters: clusters(s), kinds: kind_words(s), gpu_cores: s.gpu_cores, gpu, memory: memory_words(s, m), gpu_memory }
}

// MARK: Storage

/// The startup drive's facts: what is usable of it, how it is formatted, how it connects and
/// whether it trims. Its size is in the Mac card and its health on the Disk page.
fn storage_cells(d: &DiskSnapshot) -> Vec<SheetCell> {
    let mut cells = Vec::new();
    let boot = d.boot();
    if let Some(b) = boot.filter(|b| b.total > 0) {
        cells.push(SheetCell::new("Usable", vec![split_unit(&fmt::storage(b.total))]));
    }
    if let Some(b) = boot.filter(|b| !b.file_system.is_empty()) {
        let encrypted = d.startup.as_ref().is_some_and(|l| l.encrypted) && !b.file_system.contains("Encrypted");
        cells.push(SheetCell::new("Format", vec![(b.file_system.clone(), if encrypted { "encrypted".into() } else { String::new() })]));
    }
    if let Some(drive) = &d.drive {
        // An internal drive's bus ("Apple Fabric") means nothing to a person; an external one's
        // (USB, Thunderbolt) says how fast it can be.
        let kind = if drive.solid_state { "SSD" } else { "disk" };
        let figure = if drive.internal || drive.interconnect.is_empty() {
            (if drive.internal { "Internal" } else { "External" }.to_string(), kind.to_string())
        } else {
            (drive.interconnect.clone(), "external".to_string())
        };
        cells.push(SheetCell::new("Connection", vec![figure]));
        if let Some(trim) = drive.trim {
            cells.push(SheetCell::new("TRIM", count_figure(if trim { "On" } else { "Off" })));
        }
    }
    cells
}

/// The drive's model, without its maker's prefix.
fn drive_model(d: &DiskSnapshot) -> String {
    d.drive.as_ref().map_or(String::new(), |dr| dr.model.trim_start_matches("APPLE SSD ").to_string())
}

/// Every screen attached: the panel's size and resolution, how fast it can refresh and is
/// refreshing, what it looks like now, and its colour. Only what is known of each.
fn displays(app: &App) -> Vec<Screen> {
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
            let pair = |a: usize, b: usize| count_figure(format!("{a}\u{d7}{b}"));
            let mut facts = Vec::new();
            match id.and_then(velm_core::display::panel) {
                Some(p) => {
                    if let Some(inches) = p.inches() {
                        facts.push(("Size", vec![(format!("{inches:.1}"), "in".to_string())]));
                    }
                    let fastest = p.max_hz.max(screen.maximumFramesPerSecond() as f64);
                    if fastest > 0.0 {
                        // A ProMotion panel left to adapt slows to its slowest interval when
                        // nothing moves.
                        let slowest = screen.maximumRefreshInterval();
                        let adaptive = slowest > screen.minimumRefreshInterval() + 1e-4 && slowest > 0.0;
                        let figure = if p.hz > 0.0 && p.hz.round() < fastest.round() {
                            vec![(format!("{fastest:.0}"), format!("Hz, set to {:.0}", p.hz))]
                        } else if adaptive {
                            vec![(format!("{:.0}\u{2013}{fastest:.0}", 1.0 / slowest), "Hz".to_string())]
                        } else {
                            vec![(format!("{fastest:.0}"), "Hz".to_string())]
                        };
                        facts.push(("Refresh", figure));
                    }
                    facts.push(("Pixels", pair(p.native.0, p.native.1)));
                    facts.push(("Looks like", pair(p.looks_like.0, p.looks_like.1)));
                }
                None => {
                    let size = screen.frame().size;
                    facts.push(("Looks like", pair(size.width as usize, size.height as usize)));
                }
            }
            let mut tag = vec![if screen.canRepresentDisplayGamut(NSDisplayGamut::P3) { "P3" } else { "sRGB" }];
            if screen.maximumPotentialExtendedDynamicRangeColorComponentValue() > 1.0 {
                tag.push("HDR");
            }
            Screen { name, tag: tag.join(" \u{b7} "), facts }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_name_splits_into_its_name_and_size() {
        assert_eq!(split_model("MacBook Pro (14-inch, M5 Pro)"), ("MacBook Pro".into(), Some("14-inch".into())));
        assert_eq!(split_model("MacBook Air (13-inch, 2025)"), ("MacBook Air".into(), Some("13-inch".into())));
        assert_eq!(split_model("iMac (24-inch)"), ("iMac".into(), Some("24-inch".into())));
        // Nothing to split out of these: the whole name stands.
        assert_eq!(split_model("Mac mini (2024)"), ("Mac mini (2024)".into(), None));
        assert_eq!(split_model("Mac Studio"), ("Mac Studio".into(), None));
    }

    #[test]
    fn the_title_says_the_size_and_the_chip() {
        let s = MacSpecs { model_name: Some("MacBook Pro (14-inch, M5 Pro)".into()), chip: Some("Apple M5 Pro".into()), ..Default::default() };
        assert_eq!(mac_title(&s), ("MacBook Pro".into(), "14-inch \u{b7} Apple M5 Pro".into()));
        let s = MacSpecs { model_name: Some("Mac mini (2024)".into()), chip: Some("Apple M4".into()), ..Default::default() };
        assert_eq!(mac_title(&s), ("Mac mini (2024)".into(), "Apple M4".into()));
    }

    #[test]
    fn an_odd_last_card_takes_its_whole_row() {
        assert_eq!(row_sizes(0), Vec::<usize>::new());
        assert_eq!(row_sizes(1), vec![1]);
        assert_eq!(row_sizes(2), vec![2]);
        assert_eq!(row_sizes(3), vec![2, 1]);
        assert_eq!(row_sizes(5), vec![2, 2, 1]);
    }

    fn kind(name: &str, count: i64, per: Option<i64>) -> velm_core::specs::CoreKindSpec {
        velm_core::specs::CoreKindSpec { name: name.into(), count, cores_per_l2: per, l2_cache: Some(8 << 20), ..Default::default() }
    }

    #[test]
    fn clusters_follow_the_cores_that_share_an_l2() {
        let s = MacSpecs { cores: vec![kind("Super", 5, Some(5)), kind("Performance", 10, Some(5))], ..Default::default() };
        let c = clusters(&s);
        assert_eq!(c.iter().map(|c| (c.kind, c.cores)).collect::<Vec<_>>(), vec![(0, 5), (1, 5), (1, 5)]);
        assert_eq!(c[0].l2_mb, Some(8.0));
        // A part-filled last cluster, and a kind whose cluster size isn't known.
        let s = MacSpecs { cores: vec![kind("Performance", 6, Some(4)), kind("Efficiency", 4, None)], ..Default::default() };
        assert_eq!(clusters(&s).iter().map(|c| (c.kind, c.cores)).collect::<Vec<_>>(), vec![(0, 4), (0, 2), (1, 4)]);
    }

    #[test]
    fn callouts_say_only_what_is_known() {
        let s = MacSpecs { cores: vec![kind("Performance", 8, None)], ..Default::default() };
        assert_eq!(kind_words(&s)[0].title, "8 cores", "one kind says its cores");
        let (cores, limit) = gpu_words(&s, None);
        assert!(cores.is_none() && limit.is_none(), "nothing read for the GPU");
        let s = MacSpecs { gpu_cores: Some(16), gpu_wire_limit_mb: Some(0), ..Default::default() };
        let (cores, limit) = gpu_words(&s, Some(1620.0));
        let cores = cores.unwrap();
        assert_eq!((cores.title.as_str(), cores.sub.as_str()), ("16 GPU cores", "Up to 1.62 GHz"));
        assert_eq!(limit.unwrap().sub, "Set by macOS");
        let s = MacSpecs { gpu_wire_limit_mb: Some(8192), ..Default::default() };
        assert_eq!(gpu_words(&s, None).1.unwrap().sub, "8 GB", "whole gigabytes drop their decimals");
    }

    #[test]
    fn the_die_is_etched_with_the_chips_name() {
        assert_eq!(etched("Apple M5 Pro"), "M5 PRO");
    }

    #[test]
    fn memory_says_whether_it_is_tagged() {
        let s = MacSpecs { memory: 24 << 30, memory_type: Some("LPDDR5".into()), ..Default::default() };
        let mut m = MemorySnapshot::default();
        let words = |m: &MemorySnapshot| memory_words(&s, m).map(|w| (w.title, w.sub));
        assert_eq!(words(&m), Some(("24 GB RAM".into(), "LPDDR5".into())), "no tag storage");
        m.pages.tag_storage = 49_152;
        m.pages.revision = 3;
        assert_eq!(words(&m).unwrap().1, "LPDDR5, tagged");
        // A kernel too old to count tag storage says nothing of it.
        m.pages.revision = 2;
        assert_eq!(words(&m).unwrap().1, "LPDDR5");
    }

    #[test]
    fn storage_says_what_the_drive_is_and_how_it_is_set_up() {
        use velm_core::models::{DriveInfo, VolumeInfo};
        let d = DiskSnapshot {
            drive: Some(DriveInfo { model: "APPLE SSD AP1024Z".into(), interconnect: "Apple Fabric".into(), internal: true, solid_state: true, size: 1_000_555_581_440, ..Default::default() }),
            volumes: vec![VolumeInfo { total: 994_662_584_320, is_boot: true, file_system: "APFS".into(), ..Default::default() }],
            ..Default::default()
        };
        let cells = storage_cells(&d);
        assert_eq!(cells.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Usable", "Format", "Connection"]);
        assert_eq!(cells[2].figure, vec![("Internal".to_string(), "SSD".to_string())]);
        let usb = DiskSnapshot { drive: Some(DriveInfo { interconnect: "USB".into(), solid_state: true, ..Default::default() }), ..Default::default() };
        assert_eq!(storage_cells(&usb)[0].figure, vec![("USB".to_string(), "external".to_string())]);
        assert_eq!(drive_model(&d), "AP1024Z");
        assert!(storage_cells(&DiskSnapshot::default()).is_empty(), "nothing read, nothing shown");
    }
}
