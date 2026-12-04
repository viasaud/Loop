//! The Energy page: the energy each app used over the last seven days, summed from the kernel's
//! own counters (`velm_core::appenergy`). The total over the headline, then every app that used
//! a measurable amount, most first, each with its watt-hours and its share of the total. Read
//! only while the page is drawn.

use super::common::{table_head_with, table_row, Cell, Figure, Lead, Row, COLUMN_GAP, COLUMN_W, HEAD_ROW};
use super::lead::{headline, headline_height, Stat};
use super::text::plural;
use crate::app::App;
use crate::ui::ctx::{id as id_of, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{ds, metrics, subject, Typo};
use crate::ui::theme::metrics::LIST_PITCH;
use crate::ui::widgets::{page_title, quiet_row};
use velm_core::appenergy::{WeekEnergy, NJ_PER_J, WINDOW};
use velm_core::format as fmt;

/// An app that used less than this has no row of its own: the smallest are one row, which would
/// otherwise be a hundred lines of "<1 mWh".
const ROW_MINIMUM_NJ: u64 = 3_600_000_000;
/// The share column's width.
const SHARE_W: f64 = 64.0;

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let week = app.store.energy_week();
    let mut cy = y + page_title(ui, app.store.title(velm_core::link::PageId::Energy), x, y, w);

    let measuring = week.apps.is_empty();
    let value = if measuring { "—".to_string() } else { fmt::energy_nj(week.total_nj) };
    let stats = stats(&week);
    headline(ui, cy, &value, subject::POWER.main, &caption(&week), &stats, x, w);
    cy += headline_height() + metrics::LEAD_GAP;

    let head = table_head_with(ui, "Apps", &week.apps.len().to_string(), None, x, cy, w).0;
    column_names(ui, &week, x, cy, w);
    ui.hit(id_of("energy.head"), Rect::new(x, cy, w, HEAD_ROW), None);
    ui.tip("Counts the apps you run. macOS doesn't share the energy of apps run by other users, such as system services.");
    let mut ry = cy + head;
    let mut bottom = ry;
    if measuring {
        bottom = ry + quiet_row(ui, "Measuring. Each app's energy appears here after the first readings", x, ry, w);
    }
    for row in table_rows(&week) {
        let cells = |text: &str, share: f64, color| vec![Cell::Figure(Figure::steady(text.to_string(), share, true, color)), Cell::Text(share_text(share), ds::GRAY_900, SHARE_W)];
        match row {
            EnergyRow::App { id, name, text, share, tip } => {
                let cells = cells(&text, share, subject::POWER.main);
                let aid = id.clone();
                let click = app.store.app(&id).is_some().then(|| crate::ui::ctx::action(move |app: &mut App| app.store.reveal_app(&aid)));
                let row = Row { key: format!("energy.{id}"), lead: Lead::App(id.ends_with(".app").then_some(id.as_str())), name: &name, cells, tip: Some(tip), click, ..Default::default() };
                table_row(ui, row, x, ry, w);
            }
            EnergyRow::Rest { text, share, count, tip } => {
                let label = plural(count, "more app");
                let row = Row { key: "energy.more".into(), lead: Lead::Symbol("square.grid.2x2"), name: &label, name_ink: ds::GRAY_900, cells: cells(&text, share, subject::POWER.parts[1]), tip: Some(tip), ..Default::default() };
                table_row(ui, row, x, ry, w);
            }
        }
        bottom = ry + metrics::LIST_ROW;
        ry += LIST_PITCH;
    }
    bottom - y
}

/// The head's two column names, over the cells' columns, when the table's name and count leave
/// room for them.
fn column_names(ui: &Ui, week: &WeekEnergy, x: f64, y: f64, w: f64) {
    let typo = Typo::LABEL_13;
    let right = x + w;
    let share_x = right - SHARE_W;
    let energy_x = share_x - COLUMN_GAP - COLUMN_W;
    let taken = ui.p.text_width("Apps", typo) + 8.0 + ui.p.text_width(&week.apps.len().to_string(), typo);
    if x + taken + COLUMN_GAP > energy_x {
        return;
    }
    ui.p.text_in("Energy", typo, ds::GRAY_900, Rect::new(energy_x, y, COLUMN_W, HEAD_ROW), Align::Right, Truncate::Tail);
    ui.p.text_in("Share", typo, ds::GRAY_900, Rect::new(share_x, y, SHARE_W, HEAD_ROW), Align::Right, Truncate::Tail);
}

/// What the total covers, in words.
fn caption(week: &WeekEnergy) -> String {
    if week.apps.is_empty() {
        "Measuring how much energy each app uses".into()
    } else if week.covered >= WINDOW - 3600.0 {
        "Used by apps in the last 7 days".into()
    } else {
        format!("Used by apps, measured for {} so far", fmt::duration(week.covered))
    }
}

/// The figures beside the headline: what the total averages to, once there is a minute of it.
fn stats(week: &WeekEnergy) -> Vec<Stat> {
    match average_watts(week) {
        Some(w) => vec![Stat::new("Average draw", fmt::power(w), "What the apps counted used on average while Velm measured")],
        None => Vec::new(),
    }
}

/// The total over the time it was measured, in watts; None before a minute has been measured.
fn average_watts(week: &WeekEnergy) -> Option<f64> {
    (week.covered >= 60.0).then(|| week.total_nj as f64 / NJ_PER_J / week.covered)
}

/// A share of the total to a tenth of a point, as the Battery page writes charge.
fn share_text(share: f64) -> String {
    let points = share * 100.0;
    if points <= 0.0 {
        "0.0%".into()
    } else if points < 0.05 {
        "<0.1%".into()
    } else {
        format!("{points:.1}%")
    }
}

/// What a row says, apart from drawing it.
#[derive(Debug, PartialEq)]
enum EnergyRow {
    App { id: String, name: String, text: String, share: f64, tip: String },
    Rest { text: String, share: f64, count: usize, tip: String },
}

/// A row for every app that used at least `ROW_MINIMUM_NJ`, and the rest as one (an app is never
/// hidden to make a row for a single other).
fn table_rows(week: &WeekEnergy) -> Vec<EnergyRow> {
    let share = |nj: u64| if week.total_nj == 0 { 0.0 } else { nj as f64 / week.total_nj as f64 };
    let big = week.apps.iter().take_while(|a| a.nanojoules >= ROW_MINIMUM_NJ).count();
    let shown = if week.apps.len() - big > 1 { big } else { week.apps.len() };
    let mut rows: Vec<EnergyRow> = week
        .apps
        .iter()
        .take(shown)
        .map(|a| EnergyRow::App {
            id: a.id.clone(),
            name: a.name.clone(),
            text: fmt::energy_nj(a.nanojoules),
            share: share(a.nanojoules),
            tip: format!("{} joules", fmt::count((a.nanojoules as f64 / NJ_PER_J).round() as i64)),
        })
        .collect();
    let rest = &week.apps[shown..];
    if !rest.is_empty() {
        let nj = rest.iter().fold(0u64, |t, a| t.saturating_add(a.nanojoules));
        rows.push(EnergyRow::Rest { text: fmt::energy_nj(nj), share: share(nj), count: rest.len(), tip: "Each used less than 1 mWh".into() });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use velm_core::appenergy::AppEnergy;

    const WH: u64 = 3_600_000_000_000;

    fn week_of(amounts: &[(&str, u64)], covered: f64) -> WeekEnergy {
        let apps: Vec<_> = amounts.iter().map(|(n, nj)| AppEnergy { id: n.to_string(), name: n.to_string(), nanojoules: *nj }).collect();
        WeekEnergy { total_nj: apps.iter().map(|a| a.nanojoules).sum(), apps, since: 0.0, covered }
    }

    #[test]
    fn every_app_of_a_milliwatt_hour_gets_a_row_and_the_smallest_share_one() {
        let week = week_of(&[("A", 12 * WH), ("B", WH / 100), ("C", WH / 2000), ("D", WH / 5000), ("E", 7)], WINDOW);
        let rows = table_rows(&week);
        assert_eq!(rows.len(), 3);
        assert!(matches!(&rows[0], EnergyRow::App { text, .. } if text == "12.00 Wh"));
        assert!(matches!(&rows[2], EnergyRow::Rest { count: 3, .. }));
        // A single small app is shown as itself, not as "1 more app".
        let rows = table_rows(&week_of(&[("A", 12 * WH), ("B", 5)], WINDOW));
        assert!(rows.iter().all(|r| matches!(r, EnergyRow::App { .. })) && rows.len() == 2);
        assert!(table_rows(&week_of(&[], 0.0)).is_empty());
    }

    #[test]
    fn shares_add_to_the_whole_and_read_to_a_tenth() {
        let week = week_of(&[("A", 3 * WH), ("B", WH)], WINDOW);
        let shares: Vec<f64> = table_rows(&week).iter().map(|r| match r { EnergyRow::App { share, .. } => *share, EnergyRow::Rest { share, .. } => *share }).collect();
        assert_eq!(shares, vec![0.75, 0.25]);
        assert_eq!(share_text(0.75), "75.0%");
        assert_eq!(share_text(0.0), "0.0%");
        assert_eq!(share_text(0.0001), "<0.1%");
    }

    #[test]
    fn the_caption_says_what_the_total_covers() {
        let some = [("A", WH)];
        assert_eq!(caption(&week_of(&some, WINDOW)), "Used by apps in the last 7 days");
        assert_eq!(caption(&week_of(&some, 2.0 * 86400.0 + 4.0 * 3600.0)), "Used by apps, measured for 2d 4h so far");
        assert_eq!(caption(&week_of(&[], 0.0)), "Measuring how much energy each app uses");
    }

    #[test]
    fn the_average_is_the_total_over_the_time_measured() {
        // 1 Wh in an hour is 1 W.
        let week = week_of(&[("A", WH)], 3600.0);
        assert!((average_watts(&week).unwrap() - 1.0).abs() < 1e-9);
        assert_eq!(average_watts(&week_of(&[("A", WH)], 30.0)), None);
    }
}
