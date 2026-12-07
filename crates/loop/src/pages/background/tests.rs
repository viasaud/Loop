use super::changes::Switch;
use super::item::{maker, names, sort, Entry, Running};
use super::{readings, unverified_words, Change, Section};
use std::collections::HashMap;
use loop_core::background::{BackgroundItem, ItemKind, ItemState};

fn entry(item: BackgroundItem, busy: Option<Change>) -> Entry {
    let busy = busy.map(|c| HashMap::from([(item.id.clone(), c)])).unwrap_or_default();
    Entry::new(item, &Running::default(), &HashMap::new(), &busy)
}

fn agent(id: &str, label: &str, state: ItemState) -> BackgroundItem {
    let mut i = BackgroundItem::new(id, label, ItemKind::Agent, state);
    i.label = Some(label.into());
    i.team_id = Some("T".into());
    i
}

fn login(id: &str, name: &str, state: ItemState) -> BackgroundItem {
    let mut i = BackgroundItem::new(id, name, ItemKind::LoginItem, state);
    i.url = Some(format!("/Applications/{name}.app"));
    i.developer = Some("Someone".into());
    i
}

#[test]
fn only_an_unsigned_item_or_one_naming_nobody_is_in_doubt() {
    let mut i = BackgroundItem::new("a", "A", ItemKind::Agent, ItemState::On);
    assert_eq!(maker(&i), ("No developer or Team ID".to_string(), true));
    i.team_id = Some("ABC".into());
    assert_eq!(maker(&i), ("Team ID ABC".to_string(), false));
    i.developer = Some("Northwind".into());
    assert_eq!(maker(&i), ("Northwind".to_string(), false));
    i.is_unsigned = true;
    assert_eq!(maker(&i), ("Unsigned".to_string(), true));
    let mut apple = BackgroundItem::new("b", "B", ItemKind::Agent, ItemState::On);
    apple.executable_path = Some("/System/Library/x".into());
    assert_eq!(maker(&apple), ("Apple".to_string(), false));
}

#[test]
fn a_job_inside_an_app_is_called_by_the_app_and_its_own_part() {
    let mut i = agent("a", "com.mullvad.daemon", ItemState::On);
    i.parent_name = Some("Mullvad VPN".into());
    assert_eq!(names(&i), ("Mullvad VPN".to_string(), Some("daemon".to_string())));
    let alone = agent("b", "com.example.Example", ItemState::On);
    assert_eq!(names(&alone), ("Example".to_string(), None));
}

#[test]
fn rows_stay_put_while_they_are_switched() {
    let mut doubt = agent("z", "local.zz", ItemState::On);
    doubt.team_id = None;
    let mut list = vec![entry(agent("b", "com.x.Beta", ItemState::On), None), entry(agent("a", "com.x.Alpha", ItemState::Disabled), Some(Change::TurningOn)), entry(doubt, None)];
    sort(&mut list);
    let ids = |l: &[Entry]| l.iter().map(|e| e.item.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&list), ["z", "a", "b"]);
    // Alpha switched on, Beta off: the same order.
    let mut after = vec![entry(agent("a", "com.x.Alpha", ItemState::On), None), entry(agent("b", "com.x.Beta", ItemState::Disabled), None), list.remove(0)];
    sort(&mut after);
    assert_eq!(ids(&after), ["z", "a", "b"]);
}

#[test]
fn a_row_shows_where_a_change_is_headed() {
    let e = entry(agent("a", "com.x.A", ItemState::Disabled), Some(Change::TurningOn));
    assert!(e.on());
    assert_eq!(e.state_words(), "Turning on");
    let e = entry(agent("a", "com.x.A", ItemState::On), Some(Change::Removing));
    assert!(!e.on());
    assert_eq!(e.state_words(), "Removing");
    assert_eq!(entry(agent("a", "com.x.A", ItemState::On), None).state_words(), "Not running");
    assert_eq!(entry(agent("a", "com.x.A", ItemState::OffInSettings), None).state_words(), "Off in Settings");
}

#[test]
fn only_system_settings_switches_what_it_turned_off() {
    assert_eq!(entry(login("a", "A", ItemState::On), None).switch(), Switch::LoginItem);
    assert_eq!(entry(agent("b", "com.x.B", ItemState::On), None).switch(), Switch::Launchd);
    assert_eq!(entry(agent("c", "com.x.C", ItemState::OffInSettings), None).switch(), Switch::Settings);
    let task = BackgroundItem::new("d", "D", ItemKind::BackgroundTask, ItemState::On);
    assert_eq!(entry(task, None).switch(), Switch::Settings);
    assert_eq!(entry(login("e", "E", ItemState::On), None).section(), Section::Login);
}

#[test]
fn the_readings_count_what_is_on_and_what_is_in_doubt() {
    let mut unsigned = agent("u", "local.wake", ItemState::On);
    unsigned.is_unsigned = true;
    let list = vec![entry(login("a", "A", ItemState::On), None), entry(login("b", "B", ItemState::Disabled), None), entry(unsigned, None)];
    let cells = readings(&list, 800.0);
    let labels: Vec<&str> = cells.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Turned on", "Running", "Memory", "Unverified"]);
    assert_eq!(cells[0].figure, vec![("2".to_string(), "/ 3".to_string())]);
    assert_eq!(cells[2].figure[0].0, "—");
    assert_eq!(cells[3].figure[0].0, "1");
}

#[test]
fn the_unverified_reading_says_why_in_a_sentence() {
    let mut u = agent("u", "local.wake", ItemState::On);
    u.is_unsigned = true;
    let mut n = agent("n", "com.aside.AsideUpdater", ItemState::On);
    n.team_id = None;
    let (u, n) = (entry(u, None), entry(n, None));
    assert_eq!(unverified_words(&[]), "All items are signed by a known developer");
    assert_eq!(unverified_words(&[&u]), "local.wake isn't signed");
    assert_eq!(unverified_words(&[&u, &n]), "local.wake isn't signed. AsideUpdater's signature names no developer or Team ID");
}
