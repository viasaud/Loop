//! The Apps card of the Power page: the energy each app used, in two columns of rows. Over the last
//! seven days, summed from the kernel's own counters (`velm_core::appenergy`), or, while a stretch on
//! battery is shown, over that stretch. The ten that used the most are listed, and the rest are one
//! row that opens the whole list. Read only while the page is drawn.

use super::parts::{row, Mark, Row};
use crate::pages::kit::{card, stack, Card};
use super::ChargeApp;
use crate::app::App;
use crate::pages::common::flip;
use crate::pages::form::{hairline, CARD_ROW};
use crate::pages::text::plural;
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, text, Color};
use crate::ui::widgets::{row_button, segments_at_right, write, write_width};
use velm_core::appenergy::{WeekEnergy, NJ_PER_J, WINDOW};
use velm_core::format as fmt;

/// An app that used less than this has no row of its own: the smallest are one row, which would
/// otherwise be a hundred lines of "<1 mWh".
const ROW_MINIMUM_NJ: u64 = 3_600_000_000;
/// How many apps the card lists before the rest are folded into one row.
const TOP_ROWS: usize = 10;
/// The page flag that lists every app.
const ALL_FLAG: &str = "energy.all";
/// The page flag that shows the stretch on battery rather than the week.
const SINCE_FLAG: &str = "power.apps.since";

/// One app's row: its name, its figure, its share of the total, and what the figure is on hover.
struct Line {
    key: String,
    id: Option<String>,
    name: String,
    value: String,
    share: f64,
    tip: String,
}

/// The stretch on battery as the card shows it: the energy the apps used, and each one's points.
pub struct Since {
    pub rows: Vec<ChargeApp>,
}

/// A share bar of the apps in their colours: the top six each their own, the rest of those listed
/// in gray 5, and what isn't listed the bar's own gray 4. At x, y across w.
fn share_bar(ui: &Ui, lines: &[Line], x: f64, y: f64, w: f64) {
    let parts: Vec<(f64, Color)> = lines.iter().enumerate().map(|(i, l)| (l.share * 100.0, swatch(i))).collect();
    stack(ui, x, y, w, 6.0, &parts);
}

/// The colour of the app at `rank` in the list.
fn swatch(rank: usize) -> Color {
    palette::PARTS.get(rank).copied().unwrap_or(palette::GRAY_5)
}

/// Room over the rows for the share bar.
const BAR_ROOM: f64 = 28.0;

/// The Apps card. Returns its height.
pub fn apps_card(app: &App, ui: &mut Ui, since: Option<&Since>, x: f64, y: f64, w: f64) -> f64 {
    let week = app.store.energy_week();
    let flags = &app.page_state.flags;
    let showing_since = since.is_some() && flags.contains(SINCE_FLAG);
    let all = flags.contains(ALL_FLAG);
    let (lines, rest) = match (showing_since, since) {
        (true, Some(s)) => (since_lines(s), None),
        _ => week_lines(&week, all),
    };
    let measuring = !showing_since && week.apps.is_empty();
    let toggle = || action(|app: &mut App| flip(&mut app.page_state.flags, ALL_FLAG.into()));
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        if since.is_none() {
            return;
        }
        let labels = vec!["Since unplugged".to_string(), "7 days".to_string()];
        let pick = |i: usize| -> Action {
            action(move |app: &mut App| {
                if i == 0 {
                    app.page_state.flags.insert(SINCE_FLAG.into());
                } else {
                    app.page_state.flags.remove(SINCE_FLAG);
                }
            })
        };
        segments_at_right(ui, "power.apps.view", right, mid, &labels, if showing_since { 0 } else { 1 }, pick);
    };
    let tip = (!showing_since).then(|| head_tip(&week));
    let footer = match (&rest, all) {
        (Some((count, tip)), _) => Some((plural(*count, "more app"), tip.clone())),
        (None, true) if !showing_since && matches!(table_rows(&week, false).last(), Some(EnergyRow::Rest { .. })) => {
            Some(("Show fewer".to_string(), String::new()))
        }
        _ => None,
    };
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        let Some((left, tip)) = &footer else { return };
        let area = crate::pages::form::tint_rect(x, y, w);
        row_button(ui, "energy.more", area, crate::pages::form::TINT_RADIUS, Some(toggle()));
        if !tip.is_empty() {
            ui.tip(tip);
        }
        write(ui, text::MUTED, left, Rect::new(x, y, w, CARD_ROW), Align::Left);
    };
    let mut head = Card::new("square.grid.2x2", "Apps").control(&control);
    if footer.is_some() {
        head = head.foot(&foot);
    }
    let h = card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        if measuring {
            return super::parts::note(ui, "Measuring. Each app's energy appears here after the first readings", x, y, w);
        }
        share_bar(ui, &lines, x, y + 16.0, w);
        let rows_y = y + BAR_ROOM + 6.0;
        let per_column = lines.len().div_ceil(2);
        let cw = w / 2.0 - 14.0;
        for r in 1..per_column {
            hairline(ui, x, rows_y + r as f64 * CARD_ROW, w);
        }
        for (i, l) in lines.iter().enumerate() {
            let (col, r) = (i / per_column, i % per_column);
            let mut line = Row::new(l.key.clone(), &l.name, l.value.clone()).tip(l.tip.clone());
            line.mark = Mark::Share(l.id.as_deref().filter(|i| i.ends_with(".app")), swatch(i));
            line.click = l.id.as_ref().filter(|i| app.store.app(i).is_some()).cloned().map(|i| action(move |app: &mut App| app.store.reveal_app(&i)));
            line.rule = false;
            row(ui, line, x + col as f64 * (w / 2.0 + 14.0), rows_y + r as f64 * CARD_ROW, cw);
        }
        if per_column > 0 {
            ui.p.vline(x + w / 2.0, rows_y, per_column as f64 * CARD_ROW, palette::GRAY_4);
        }
        rows_y + per_column as f64 * CARD_ROW - y
    });
    // What the week covers, on hover over the card's name.
    if let Some(tip) = tip {
        let nx = x + crate::pages::form::CARD_PAD + crate::ui::theme::icon::SIZE + crate::ui::theme::size::GAP_HALF - 2.0;
        ui.hit(id("energy.head"), Rect::new(nx, y, write_width(ui, text::TITLE, "Apps"), CARD_ROW), None);
        ui.tip(&tip);
    }
    h
}

/// The rows of the stretch on battery: each app's points, its energy on hover.
fn since_lines(s: &Since) -> Vec<Line> {
    let total: f64 = s.rows.iter().map(|r| r.points).sum::<f64>().max(f64::EPSILON);
    s.rows
        .iter()
        .map(|r| Line { key: format!("power.drain.{}", r.id.as_deref().unwrap_or("rest")), id: r.id.clone(), name: r.name.clone(), value: super::points_text(r.points), share: r.points / total, tip: r.tip.clone() })
        .collect()
}

/// The rows of the week, and the row for the rest (how many, what it says on hover).
type Rest = (usize, String);

fn week_lines(week: &WeekEnergy, all: bool) -> (Vec<Line>, Option<Rest>) {
    let mut lines = Vec::new();
    let mut rest = None;
    for row in table_rows(week, all) {
        match row {
            EnergyRow::App { id, name, text, share, .. } => {
                lines.push(Line { key: format!("energy.{id}"), id: Some(id), name, value: text, share, tip: format!("{} of the total", share_text(share)) });
            }
            EnergyRow::Rest { count, tip, .. } => rest = Some((count, tip)),
        }
    }
    (lines, rest)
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

/// What the head says on hover: what the total covers, what it averages to, and whom it leaves out.
fn head_tip(week: &WeekEnergy) -> String {
    let mut tip = caption(week);
    if let Some(w) = average_watts(week) {
        tip += &format!(", averaging {}", fmt::power(w));
    }
    tip + ". Counts the apps you run: macOS doesn't share the energy of apps run by other users, such as system services."
}

/// The total over the time it was measured, in watts; None before a minute has been measured.
fn average_watts(week: &WeekEnergy) -> Option<f64> {
    (week.covered >= 60.0).then(|| week.total_nj as f64 / NJ_PER_J / week.covered)
}

/// A share of the total to a tenth of a point, as the Battery page writes charge.
fn share_text(share: f64) -> String {
    let points = share * 100.0;
    if points < 0.05 {
        "under 0.1%".into()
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

/// A row for each of the top `TOP_ROWS` apps that used at least `ROW_MINIMUM_NJ`, and the rest as
/// one (an app is never hidden to make a row for a single other); every app when `all`.
fn table_rows(week: &WeekEnergy, all: bool) -> Vec<EnergyRow> {
    let share = |nj: u64| if week.total_nj == 0 { 0.0 } else { nj as f64 / week.total_nj as f64 };
    let big = week.apps.iter().take_while(|a| a.nanojoules >= ROW_MINIMUM_NJ).count().min(TOP_ROWS);
    let shown = if !all && week.apps.len() - big > 1 { big } else { week.apps.len() };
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
        let small = rest.iter().all(|a| a.nanojoules < ROW_MINIMUM_NJ);
        let tip = if small { "Each used less than 1 mWh".into() } else { String::new() };
        rows.push(EnergyRow::Rest { text: fmt::energy_nj(nj), share: share(nj), count: rest.len(), tip });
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
        let rows = table_rows(&week, false);
        assert_eq!(rows.len(), 3);
        assert!(matches!(&rows[0], EnergyRow::App { text, .. } if text == "12.00 Wh"));
        assert!(matches!(&rows[2], EnergyRow::Rest { count: 3, .. }));
        // A single small app is shown as itself, not as "1 more app".
        let rows = table_rows(&week_of(&[("A", 12 * WH), ("B", 5)], WINDOW), false);
        assert!(rows.iter().all(|r| matches!(r, EnergyRow::App { .. })) && rows.len() == 2);
        assert!(table_rows(&week_of(&[], 0.0), false).is_empty());
    }

    #[test]
    fn shares_add_to_the_whole_and_read_to_a_tenth() {
        let week = week_of(&[("A", 3 * WH), ("B", WH)], WINDOW);
        let shares: Vec<f64> = table_rows(&week, false).iter().map(|r| match r { EnergyRow::App { share, .. } => *share, EnergyRow::Rest { share, .. } => *share }).collect();
        assert_eq!(shares, vec![0.75, 0.25]);
        assert_eq!(share_text(0.75), "75.0%");
        assert_eq!(share_text(0.0), "under 0.1%");
        assert_eq!(share_text(0.0001), "under 0.1%");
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
