//! The Specs page's facts: the battery's capacities, the Mac's title, the panel's diagonal and its link.

use velm_core::cf::{Dict, Value};
use velm_core::display::Panel;
use velm_core::link::PageId;
use velm_core::specs::{battery_specs, title_from};

#[test]
fn battery_capacities_come_from_battery_data_or_the_top_level() {
    let ints = |pairs: &[(&str, i64)]| pairs.iter().map(|(k, v)| (k.to_string(), Value::Int(*v))).collect::<Dict>();
    let mut props = Dict::new();
    props.insert("BatteryData".into(), Value::Dict(ints(&[("DesignCapacity", 6249), ("AppleRawMaxCapacity", 6118), ("NominalChargeCapacity", 6270)])));
    let s = battery_specs(&props).unwrap();
    assert_eq!((s.design_mah, s.full_mah), (6249, Some(6118)));
    assert_eq!(battery_specs(&ints(&[("DesignCapacity", 5000)])).unwrap().full_mah, None);
    assert!(battery_specs(&Dict::new()).is_none());
}

#[test]
fn the_title_splits_apples_name_a_panel_knows_its_diagonal_and_specs_has_a_link() {
    let t = title_from("MacBook Pro (14-inch, M5 Pro)", Some("24 GB".into()), Some("macOS 27.2.1".into()));
    assert_eq!((t.name.as_str(), t.details.as_str()), ("MacBook Pro", "14-inch · M5 Pro · 24 GB · macOS 27.2.1"));
    let t = title_from("Mac17,9", None, Some("macOS 27.2.1".into()));
    assert_eq!((t.name.as_str(), t.details.as_str()), ("Mac17,9", "macOS 27.2.1"));
    let p = Panel { size_mm: (301.78, 195.99), ..Default::default() };
    assert_eq!((format!("{:.1}", p.inches().unwrap()), Panel::default().inches()), ("14.2".to_string(), None));
    assert_eq!((PageId::parse("specs"), PageId::Specs.raw()), (Some(PageId::Specs), "specs"));
}
