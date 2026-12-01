//! The Specs page's facts: the battery's capacities, and its link.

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
fn ssd_health_log_is_read_from_its_fields() {
    use velm_core::nvme::DriveHealth;
    let mut log = vec![0u8; 512];
    log[0] = 0b0000_0101; // spare low, reliability degraded
    log[3] = 100;
    log[4] = 99;
    log[5] = 3;
    log[48..56].copy_from_slice(&20_947_232u64.to_le_bytes()); // data units written
    log[128..136].copy_from_slice(&110u64.to_le_bytes());
    log[144..152].copy_from_slice(&11u64.to_le_bytes());
    let h = DriveHealth::parse(&log).unwrap();
    assert_eq!((h.percent_used, h.available_spare, h.spare_threshold), (3, 100, 99));
    assert_eq!(h.bytes_written, 20_947_232u128 * 512_000);
    assert_eq!((h.power_on_hours, h.unsafe_shutdowns, h.media_errors), (110, 11, 0));
    assert_eq!(h.warnings(), vec!["spare space low", "reliability degraded"]);
    assert!(DriveHealth::parse(&log[..100]).is_none());
}

#[test]
fn a_panel_knows_its_diagonal() {
    let p = velm_core::display::Panel { size_mm: (301.78, 195.99), ..Default::default() };
    assert_eq!(format!("{:.1}", p.inches().unwrap()), "14.2");
    assert!(velm_core::display::Panel::default().inches().is_none());
}
