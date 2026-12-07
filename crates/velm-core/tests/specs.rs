//! The Specs page's facts: the battery's capacities, and its link. The SSD's health log is
//! checked in disk.rs.

use velm_core::cf::{Dict, Value};
use velm_core::link::PageId;
use velm_core::specs::battery_specs;

#[test]
fn battery_capacities_come_from_battery_data_or_the_top_level() {
    let mut data = Dict::new();
    data.insert("DesignCapacity".into(), Value::Int(6249));
    data.insert("AppleRawMaxCapacity".into(), Value::Int(6118));
    data.insert("NominalChargeCapacity".into(), Value::Int(6270));
    let mut props = Dict::new();
    props.insert("BatteryData".into(), Value::Dict(data));
    let s = battery_specs(&props).unwrap();
    assert_eq!((s.design_mah, s.full_mah), (6249, Some(6118)));

    let mut old = Dict::new();
    old.insert("DesignCapacity".into(), Value::Int(5000));
    assert_eq!(battery_specs(&old).unwrap().full_mah, None);
    assert!(battery_specs(&Dict::new()).is_none());
}

#[test]
fn specs_has_a_link() {
    assert_eq!(PageId::parse("specs"), Some(PageId::Specs));
    assert_eq!(PageId::Specs.raw(), "specs");
}

#[test]
fn a_panel_knows_its_diagonal() {
    let p = velm_core::display::Panel { size_mm: (301.78, 195.99), ..Default::default() };
    assert_eq!(format!("{:.1}", p.inches().unwrap()), "14.2");
    assert!(velm_core::display::Panel::default().inches().is_none());
}

#[test]
fn mac_title_splits_apples_name() {
    use velm_core::specs::title_from;
    let t = title_from("MacBook Pro (14-inch, M5 Pro)", Some("24 GB".into()), Some("macOS 27.2.1".into()));
    assert_eq!((t.name.as_str(), t.details.as_str()), ("MacBook Pro", "14-inch · M5 Pro · 24 GB · macOS 27.2.1"));
    let t = title_from("Mac17,9", None, Some("macOS 27.2.1".into()));
    assert_eq!((t.name.as_str(), t.details.as_str()), ("Mac17,9", "macOS 27.2.1"));
}

/// The GPU's memory limit is what `sysctl` says, and stands still between two reads.
#[test]
fn the_gpus_memory_limit_agrees_with_sysctl() {
    let seen = velm_core::sys::run_text("/usr/sbin/sysctl", &["-n", "iogpu.wired_limit_mb"]).and_then(|t| t.trim().parse::<u64>().ok());
    assert_eq!(velm_core::specs::gpu_wire_limit_mb(), seen);
}
