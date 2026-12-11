//! The Specs page's facts: the battery's capacities, the Mac's title, the panel's diagonal and its link.

use palm_core::cf::{Dict, Value};
use palm_core::display::Panel;
use palm_core::link::PageId;
use palm_core::specs::{battery_specs, model_name};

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
fn the_name_drops_the_size_a_panel_knows_its_diagonal_and_specs_has_a_link() {
    assert_eq!(model_name("MacBook Pro (14-inch, M5 Pro)"), "MacBook Pro");
    assert_eq!(model_name("MacBook Air (13-inch, 2025)"), "MacBook Air");
    assert_eq!(model_name("iMac (24-inch)"), "iMac");
    // Nothing to drop from these: the whole name stands.
    assert_eq!(model_name("Mac mini (2024)"), "Mac mini (2024)");
    assert_eq!(model_name("Mac17,9"), "Mac17,9");
    let p = Panel { size_mm: (301.78, 195.99), ..Default::default() };
    assert_eq!((format!("{:.1}", p.inches().unwrap()), Panel::default().inches()), ("14.2".to_string(), None));
    assert_eq!((PageId::parse("specs"), PageId::Specs.raw()), (Some(PageId::Specs), "specs"));
}
