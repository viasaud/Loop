//! Development aid, debug builds only: the Specs page drawn from a made-up Mac, so its layout
//! can be checked on hardware we don't have. `--snapshot <folder> --only specs --specs-case
//! <m1|max|ultra|bare>`.

use crate::kit::SheetCell;
use super::{count_figure, Screen};
use std::sync::Mutex;
use loop_core::models::{DiskSnapshot, DriveInfo, MemorySnapshot, VolumeInfo};
use loop_core::specs::{BatterySpecs, CoreKindSpec, MacSpecs};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

/// Everything the page reads, made up.
pub struct Mac {
    pub specs: MacSpecs,
    pub disk: DiskSnapshot,
    pub memory: MemorySnapshot,
    pub screens: Vec<Screen>,
}

/// The made-up Mac asked for, in a debug build.
pub fn mac() -> Option<Mac> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let name = loop_core::sys::lock(&CASE).clone()?;
    match name.as_str() {
        "m1" => Some(m1()),
        "max" => Some(max()),
        "ultra" => Some(ultra()),
        "bare" => Some(bare()),
        _ => None,
    }
}

const MB: u64 = 1 << 20;

fn kind(name: &str, count: i64, mhz: f64, l2_mb: u64, per: i64) -> CoreKindSpec {
    CoreKindSpec { name: name.into(), count, l2_cache: Some(l2_mb * MB), cores_per_l2: Some(per), max_mhz: Some(mhz) }
}

fn screen(name: &str, tag: &str, size: Option<&str>, hz: Option<&str>, pixels: Option<(usize, usize)>, looks: (usize, usize)) -> Screen {
    let pair = |(a, b): (usize, usize)| count_figure(format!("{a}\u{d7}{b}"));
    let unit = |v: &str, u: &str| vec![(v.to_string(), u.to_string())];
    let facts = [
        size.map(|s| ("Size", unit(s, "in"))),
        hz.map(|h| ("Refresh", unit(h, "Hz"))),
        pixels.map(|p| ("Pixels", pair(p))),
        Some(("Looks like", pair(looks))),
    ];
    Screen { name: name.into(), tag: tag.into(), facts: facts.into_iter().flatten().map(|(l, f)| SheetCell::new(l, f)).collect() }
}

fn disk(total: u64, model: &str, internal: bool, interconnect: &str) -> DiskSnapshot {
    DiskSnapshot {
        drive: Some(DriveInfo { model: model.into(), interconnect: interconnect.into(), internal, solid_state: true, size: total, trim: Some(true), bsd: "disk0".into() }),
        volumes: vec![VolumeInfo { total: total * 97 / 100, is_boot: true, file_system: "APFS".into(), internal, encrypted: Some(true), mount_point: "/".into(), ..Default::default() }],
        ..Default::default()
    }
}

/// A Mac of the given model, identifier and chip, with the rest as `specs` gives it.
fn mac_of(model: &str, id: &str, chip: &str, specs: MacSpecs, disk: DiskSnapshot, screens: Vec<Screen>) -> Mac {
    let (model_name, identifier, chip, os_version, os_build) = (Some(model.into()), Some(id.into()), Some(chip.into()), Some("27.2.1".into()), Some("26B131".into()));
    Mac { specs: MacSpecs { model_name, identifier, chip, os_version, os_build, ..specs }, disk, memory: MemorySnapshot::default(), screens }
}

fn m1() -> Mac {
    let specs = MacSpecs {
        cores: vec![kind("Performance", 4, 3204.0, 12, 4), kind("Efficiency", 4, 2064.0, 4, 4)],
        gpu_cores: Some(7),
        memory: 8 << 30,
        memory_type: Some("LPDDR4X".into()),
        gpu_wire_limit_mb: Some(0),
        battery: Some(BatterySpecs { design_mah: 4380, full_mah: Some(4100) }),
        ..Default::default()
    };
    let screens = vec![screen("Built-in Retina Display", "P3", Some("13.3"), Some("60"), Some((2560, 1600)), (1440, 900))];
    mac_of("MacBook Air (13-inch, M1)", "MacBookAir10,1", "Apple M1", specs, disk(256_000_000_000, "APPLE SSD AP0256Q", true, "Apple Fabric"), screens)
}

fn max() -> Mac {
    let specs = MacSpecs {
        cores: vec![kind("Performance", 12, 4056.0, 16, 6), kind("Efficiency", 4, 2748.0, 4, 4)],
        gpu_cores: Some(40),
        gpu_max_mhz: Some(1398.0),
        memory: 128 << 30,
        memory_type: Some("LPDDR5".into()),
        gpu_wire_limit_mb: Some(98304),
        battery: Some(BatterySpecs { design_mah: 8694, full_mah: Some(8500) }),
        ..Default::default()
    };
    let screens = vec![screen("Pro Display XDR", "P3 \u{b7} HDR", Some("32.0"), Some("60"), Some((6016, 3384)), (3008, 1692))];
    mac_of("MacBook Pro (16-inch, M3 Max)", "Mac15,9", "Apple M3 Max", specs, disk(8_000_000_000_000, "APPLE SSD AP8192Z", true, "Apple Fabric"), screens)
}

fn ultra() -> Mac {
    let specs = MacSpecs {
        cores: vec![kind("Performance", 16, 3504.0, 16, 4), kind("Efficiency", 8, 2424.0, 4, 4)],
        gpu_cores: Some(76),
        gpu_max_mhz: Some(1398.0),
        memory: 192 << 30,
        memory_type: Some("LPDDR5".into()),
        gpu_wire_limit_mb: Some(0),
        ..Default::default()
    };
    let screens = vec![
        screen("Studio Display", "P3", Some("27.0"), Some("60"), Some((5120, 2880)), (2560, 1440)),
        screen("DELL U2723QE", "sRGB", Some("27.0"), Some("60"), Some((3840, 2160)), (3840, 2160)),
        screen("Projector", "sRGB", None, None, None, (1920, 1080)),
    ];
    mac_of("Mac Studio (2023)", "Mac14,14", "Apple M2 Ultra", specs, disk(2_000_000_000_000, "Samsung X5", false, "Thunderbolt"), screens)
}

fn bare() -> Mac {
    let specs = MacSpecs { model_name: Some("Mac99,1".into()), ..Default::default() };
    Mac { specs, disk: DiskSnapshot::default(), memory: MemorySnapshot::default(), screens: vec![screen("Display", "sRGB", None, None, None, (1280, 800))] }
}
