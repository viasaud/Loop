//! The apps Mole can remove, largest first, with a filter once the list is long. A row opens to
//! what uninstalling the app takes with it, and the button that does it.

use super::{run, MoleModel, Work};
use crate::app::App;
use crate::fetch::Fetch;
use crate::kit::{button_row, card, hairline, item_list, line, note, plural, quiet_line, reveal_entry, unfold, Card, Column, Item, Lead, Line, CARD_PAD, CARD_ROW};
use crate::ui::ctx::{action, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::Truncate;
use crate::ui::theme::{palette, role, size, text};
use crate::ui::widgets::show_more_in;
use velm_core::format as fmt;
use velm_core::mole::{self, Job};

/// The apps shown before "Show all".
const FIRST_APPS: usize = 8;

/// An app's size column.
const SIZE_W: f64 = 90.0;

/// The filter field's width, at the head's right.
const FILTER_W: f64 = 180.0;

pub fn apps_card(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let count = m.apps.get().map(|a| a.len().to_string());
    let filters = m.apps.get().is_some_and(|a| a.len() > FIRST_APPS);
    let control = |ui: &mut Ui, right: f64, mid: f64| {
        if filters {
            crate::pages::request_field(ui, "mole.filter", Rect::new(right - FILTER_W, mid - size::SMALL / 2.0, FILTER_W, size::SMALL));
        }
    };
    let mut head = Card::plain("Apps").control(&control);
    if let Some(c) = &count {
        head = head.count(c);
    }
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let mut cy = y;
        if let Some((_, r)) = &m.removed {
            let mut l = Line::new("mole.removed", Lead::Bare, &r.text);
            l.name_style = text::MUTED.ink(if r.ok { role::HEALTHY } else { role::ERROR });
            l.tip = (!r.tip.is_empty() && r.tip != r.text).then(|| r.tip.clone());
            cy += line(ui, l, x, cy, w);
        }
        let Some(apps) = m.apps.get() else {
            return cy - y + note(ui, if m.apps.is_reading() { "Listing your apps" } else { "Mole couldn't list your apps" }, x, cy, w);
        };
        let shown = matching(apps, &m.filter);
        if shown.is_empty() {
            let words = if m.filter.trim().is_empty() { "No apps Mole can remove".to_string() } else { format!("No apps match “{}”", m.filter.trim()) };
            return cy - y + note(ui, &words, x, cy, w);
        }
        let all = !m.filter.trim().is_empty() || m.show_all;
        for a in shown.iter().take(if all { shown.len() } else { FIRST_APPS }) {
            cy += app_row(app, ui, a, x, cy, w);
        }
        if m.filter.trim().is_empty() && shown.len() > FIRST_APPS {
            hairline(ui, x, cy, w);
            show_more_in(ui, "mole.all", shown.len(), m.show_all, Rect::new(x, cy, w, CARD_ROW), action(|app: &mut App| app.store.mole.show_all = !app.store.mole.show_all));
            cy += CARD_ROW;
        }
        cy - y
    })
}

/// The apps a filter matches by name or bundle identifier, largest first.
fn matching<'a>(apps: &'a [mole::App], filter: &str) -> Vec<&'a mole::App> {
    let f = filter.trim().to_lowercase();
    let mut shown: Vec<&mole::App> = apps.iter().filter(|a| f.is_empty() || a.name.to_lowercase().contains(&f) || a.bundle_id.as_deref().unwrap_or("").to_lowercase().contains(&f)).collect();
    shown.sort_by_key(|a| std::cmp::Reverse(a.bytes()));
    shown
}

/// An app's row: its icon, name and size, opening to what uninstalling it removes.
fn app_row(app: &App, ui: &mut Ui, a: &mole::App, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let key = format!("mole.app.{}", a.path);
    let work = Work::Uninstall(a.path.clone());
    let busy = m.is_running(&work);
    let open = m.chosen_app.as_deref() == Some(a.path.as_str()) && !busy;
    let (h, _) = unfold(ui, &key, open, x - CARD_PAD, y, w + CARD_PAD * 2.0, |ui, full| {
        let mut l = Line::new(key.clone(), Lead::App(Some(&a.path)), &a.name);
        let size = if a.bytes() > 0 { fmt::storage(a.bytes()) } else { a.size.clone().unwrap_or_default() };
        l.cells = vec![Column::Text(size, palette::GRAY_9, SIZE_W)];
        let ac = a.clone();
        l.click = Some(action(move |app: &mut App| run::choose(app, &ac)));
        l.chosen = open;
        super::jobs::note(m, &work, &mut l);
        let mut hy = y + line(ui, l, x, y, w);
        if full {
            hy += plan(app, m, ui, a, x, hy, w);
        }
        hy - y
    });
    h
}

/// What uninstalling an app takes with it, the personal data Mole keeps dimmed, then the button
/// that does it.
fn plan(app: &App, m: &MoleModel, ui: &mut Ui, a: &mole::App, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let cy = y + 8.0;
    let Some(plan) = m.plans.get(&a.path).and_then(Fetch::get) else {
        return quiet_line(ui, &format!("Finding what {} leaves behind", a.name), x, cy, w) + 16.0;
    };
    let removed = plan.removed();
    if removed.is_empty() {
        return quiet_line(ui, "Mole found nothing to remove for this app", x, cy, w) + 16.0;
    }
    let items: Vec<Item> = plan
        .files
        .iter()
        .chain(&plan.personal_data)
        .map(|item| {
            let mut it = Item::new(format!("mole.item.{}", item.path), fmt::abbreviate_home(&item.path), if item.bytes() > 0 { fmt::storage(item.bytes()) } else { item.size.clone().unwrap_or_default() });
            it.dim = !item.selected;
            it.tip = (!item.selected).then(|| "Mole keeps personal data like this".to_string());
            it.menu = Some(menu(&item.path));
            it
        })
        .collect();
    let mut cy = cy + item_list(ui, None, &items, Truncate::Middle, x, cy, w) + 8.0;
    let (count, bytes) = (removed.len(), plan.bytes());
    let words = format!("{}, {}", plural(count, "item"), fmt::storage(bytes));
    let (ac, p) = (a.clone(), run::path(app).unwrap_or_default());
    let click = (!m.busy()).then(|| {
        action(move |_| {
            let (ac, p) = (ac.clone(), p.clone());
            let message = format!("Mole moves {} and {} ({}) to the Trash. If the app is open, Mole quits it first.", ac.name, plural(count, "item"), fmt::storage(bytes));
            crate::app::confirm_then(&format!("Uninstall {}?", ac.name), &message, "Move to Trash", move |app| {
                app.store.mole.removed = None;
                run::start(app, Work::Uninstall(ac.path.clone()), Job::uninstall(std::slice::from_ref(&ac), &p));
            });
        })
    });
    cy += button_row(ui, &format!("mole.uninstall.{}", a.path), &words, "Uninstall", click, x, cy, w);
    cy - y
}

/// A file's menu: show it in Finder.
fn menu(path: &str) -> crate::ui::ctx::Action {
    let p = path.to_string();
    action(move |_| crate::app::popup_menu(vec![reveal_entry("Show in Finder", &p)]))
}

#[cfg(test)]
mod tests {
    use super::matching;
    use velm_core::mole::App;

    fn app(name: &str, id: &str, size: &str) -> App {
        App { name: name.into(), bundle_id: Some(id.into()), uninstall_name: name.into(), path: format!("/Applications/{name}.app"), size: Some(size.into()) }
    }

    #[test]
    fn the_filter_matches_names_and_identifiers_largest_first() {
        let apps = [app("Xcode", "com.apple.dt.Xcode", "4GB"), app("Helium", "net.imput.helium", "256MB"), app("Claude", "com.anthropic.claude", "703MB")];
        let names = |f: &str| matching(&apps, f).iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(""), ["Xcode", "Claude", "Helium"]);
        assert_eq!(names(" COM. "), ["Xcode", "Claude"]);
        assert_eq!(names("imput"), ["Helium"]);
        assert!(names("zzz").is_empty());
    }
}
