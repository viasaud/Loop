//! What the jobs can free: the space each would free as one strip in proportion, then a row a job,
//! keyed to the strip, that runs it and opens to what its dry run found; what Mole freed before
//! in the foot.

use super::words::{freeable_figure, job_figure, job_tip, shares};
use super::{run, MoleModel, Work};
use crate::app::App;
use crate::kit::{aside, card, dotted_line_in, flip, foot_ends, hairline, item_list, line, plural, segments, stack, unfold, Bit, Card, Column, Item, Lead, Line, CARD_PAD, CARD_ROW, DETAIL_LINE, TICK_H};
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::Truncate;
use crate::ui::theme::palette::PARTS;
use crate::ui::theme::{role, size, text, Color, Typo};
use crate::ui::widgets::{icon_button, icon_only_button, icon_slot, icon_slots_width, write_width};
use loop_core::format as fmt;
use loop_core::mole::{Report, Session, Task};

/// A job's figure column.
const FIGURE_W: f64 = 120.0;

/// The findings an opened job lists before "and N more".
const MOST: usize = 40;

/// The colour a job that frees space has in the strip, in the parts' fixed order; Optimize frees
/// none and has no colour.
fn part(t: Task) -> Option<Color> {
    match t {
        Task::Clean => Some(PARTS[0]),
        Task::Purge => Some(PARTS[1]),
        Task::Installer => Some(PARTS[2]),
        Task::Slim => Some(PARTS[3]),
        Task::Optimize => None,
    }
}

pub fn jobs_card(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let figure = freeable_figure(m);
    let control = |ui: &mut Ui, right: f64, mid: f64| head_control(m, ui, &figure, right, mid);
    let (freed, freed_tip, last, last_tip) = history(m.history(), app.store.snapshot.date);
    let foot = |ui: &mut Ui, x: f64, y: f64, w: f64| {
        foot_ends(ui, [("mole.freed", "Freed by Mole", &freed, freed_tip.as_deref()), ("mole.last", "Last run", &last, last_tip.as_deref())], x, y, w);
    };
    let head = Card::new("sparkles", "Can be freed").badge().control(&control).foot(&foot);
    card(ui, &head, x, y, w, 0.0, |ui, x, y, w| {
        let parts = shares(m);
        let total = parts.iter().map(|(_, b)| *b).sum::<u64>();
        let mut cy = y;
        // With nothing to free, there is no strip to key the rows to.
        if total > 0 {
            let strip: Vec<(f64, Color)> = parts.iter().filter_map(|(t, b)| Some((*b as f64 / total as f64 * 100.0, part(*t)?))).collect();
            stack(ui, x, y + 16.0, w, TICK_H, &strip);
            cy += 16.0 + TICK_H + 16.0;
        }
        for t in Task::ALL {
            // Without a strip, no row keeps room for a key.
            let keyed = (total > 0).then(|| parts.iter().any(|(p, _)| *p == t));
            cy += job_row(m, ui, t, keyed, x, cy, w);
        }
        cy - y
    })
}

/// The head's right: the figure the jobs would free, and before it, while the dry runs are out,
/// how many have answered; once they all have, a button that asks them again.
fn head_control(m: &MoleModel, ui: &mut Ui, figure: &str, right: f64, mid: f64) {
    aside(ui, text::BODY, figure, right, mid);
    let edge = right - write_width(ui, text::BODY, figure) - size::GAP_HALF;
    if m.dry_runs.asking() {
        let n = Task::ALL.len();
        let done = n - m.dry_runs.waiting();
        let sw = segments(ui, n, done, role::ACCENT, edge, mid);
        ui.hit(id("mole.checking"), Rect::new(edge - sw, mid - 8.0, sw, 16.0), None);
        ui.tip(&format!("Mole has checked {done} of {n} jobs, without changing anything"));
        return;
    }
    let s = size::TINY;
    let click = (!m.busy()).then(|| action(|app: &mut App| run::check(app, true)));
    icon_only_button(ui, "mole.check", Rect::new(edge - s, mid - s / 2.0, s, s), "arrow.clockwise", click);
    ui.tip("Check again what each job would do, without changing anything");
}

/// What Mole has freed before and when it last ran, each a figure and what it says on hover.
/// Dashes until its log is read.
fn history(log: Option<&[Session]>, now: f64) -> (String, Option<String>, String, Option<String>) {
    let Some(log) = log else { return ("—".into(), None, "—".into(), None) };
    let freed: Vec<&Session> = log.iter().filter(|s| s.bytes() > 0).collect();
    let sum: u64 = freed.iter().map(|s| s.bytes()).sum();
    let (freed_text, freed_tip) = if freed.is_empty() { ("None yet".into(), None) } else { (fmt::storage(sum), Some(format!("Over {}, from Mole's log", plural(freed.len(), "run")))) };
    let (last, last_tip) = match log.first().and_then(|s| s.date().map(|d| (s, d))) {
        Some((s, d)) => (fmt::when_minute(d, now), Some(if s.bytes() > 0 { format!("Mole's {} freed {}", s.command, fmt::storage(s.bytes())) } else { format!("Mole's {}", s.command) })),
        None => ("Never".into(), None),
    };
    (freed_text, freed_tip, last, last_tip)
}

/// A job's row, opening to what its dry run found; `keyed` when there is a strip, true when it
/// has a part in it.
fn job_row(m: &MoleModel, ui: &mut Ui, t: Task, keyed: Option<bool>, x: f64, y: f64, w: f64) -> f64 {
    let key = format!("mole.job.{}", t.raw());
    let report = m.dry_runs.report(t).filter(|r| !r.findings.is_empty());
    let open = report.is_some() && m.open.contains(&t);
    let (h, _) = unfold(ui, &key, open, x - CARD_PAD, y, w + CARD_PAD * 2.0, |ui, full| {
        let mut hy = y + line(ui, job_line(m, t, &key, keyed, report.is_some(), open), x, y, w);
        job_button(m, ui, t, icon_slot(x, w, y + CARD_ROW / 2.0, 0));
        if full && let Some(r) = report {
            hy += findings(ui, r, x, hy, w);
        }
        hy - y
    });
    h
}

/// A job's line: its key and symbol, its name, its figure, and under the name what it is doing or
/// how it went.
fn job_line(m: &MoleModel, t: Task, key: &str, keyed: Option<bool>, opens: bool, open: bool) -> Line<'static> {
    let work = Work::Task(t);
    let (figure, ink) = job_figure(m, t);
    let lead = match keyed {
        Some(keyed) => Lead::Keyed(t.symbol(), part(t).filter(|_| keyed)),
        None => Lead::Symbol(t.symbol()),
    };
    let mut l = Line::new(key.to_string(), lead, t.title());
    l.tip = Some(job_tip(t, m.dry_runs.report(t), &figure));
    l.cells = vec![Column::Text(figure, ink, FIGURE_W), Column::Text(String::new(), ink, icon_slots_width(1))];
    l.click = opens.then(|| action(move |app: &mut App| flip(&mut app.store.mole.open, t)));
    l.chosen = open;
    note(m, &work, &mut l);
    l
}

/// Under a row's name: the line Mole is on while it works, or how it went, Mole's own last lines
/// on hover.
pub(super) fn note(m: &MoleModel, work: &Work, l: &mut Line) {
    if m.is_running(work) {
        l.note = Some(super::words::bare(m.progress()));
    } else if let Some(r) = m.results.get(work) {
        l.note = Some(r.text.clone());
        l.note_ink = if r.ok { role::HEALTHY } else { role::ERROR };
        if !r.tip.is_empty() && r.tip != r.text {
            l.tip = Some(match l.tip.take() {
                Some(t) => format!("{t}\n\n{}", r.tip),
                None => r.tip.clone(),
            });
        }
    }
}

/// A job's button at its row's end: stop while it runs, otherwise run it.
fn job_button(m: &MoleModel, ui: &mut Ui, t: Task, slot: Rect) {
    if m.is_running(&Work::Task(t)) {
        icon_button(ui, &format!("mole.stop.{}", t.raw()), slot, "stop.circle", "Stop", Some(action(|app: &mut App| {
            if let Some(r) = &app.store.mole.run {
                r.stop.stop();
            }
        })));
        return;
    }
    // A picker job with nothing found has nothing to run.
    let found = m.dry_runs.report(t).is_some_and(|r| !r.findings.is_empty());
    let runnable = !matches!(t, Task::Installer | Task::Slim) || found;
    let can = !m.busy() && runnable && !m.dry_runs.is_asking(t);
    let tip = match t {
        Task::Purge => "Remove project artifacts",
        Task::Installer => "Remove installer files",
        _ => t.title(),
    };
    icon_button(ui, &format!("mole.run.{}", t.raw()), slot, "play.fill", tip, can.then(|| action(move |app: &mut App| run::run_job(app, t))));
}

/// What a dry run found, under its job: grouped as Mole groups it, a size where it gives one, then
/// how many more there are and the full list Mole wrote.
fn findings(ui: &mut Ui, r: &Report, x: f64, y: f64, w: f64) -> f64 {
    hairline(ui, x, y, w);
    let mut cy = y + 8.0;
    let shown = &r.findings[..r.findings.len().min(MOST)];
    let mut start = 0;
    while start < shown.len() {
        let group = &shown[start].group;
        let end = shown[start..].iter().position(|f| &f.group != group).map_or(shown.len(), |n| start + n);
        let items: Vec<Item> = shown[start..end]
            .iter()
            .map(|f| {
                let figure = if f.bytes > 0 { fmt::storage(f.bytes) } else { f.detail.clone() };
                let mut it = Item::new(format!("mole.finding.{}.{}", f.group, f.name), f.name.clone(), figure);
                it.tip = (f.bytes > 0 && !f.detail.is_empty()).then(|| f.detail.clone());
                it
            })
            .collect();
        if start > 0 {
            cy += 6.0;
        }
        cy += item_list(ui, (!group.is_empty()).then_some(group.as_str()), &items, Truncate::Tail, x, cy, w);
        start = end;
    }
    let more = r.findings.len() - shown.len();
    if more > 0 || r.list_file.is_some() {
        cy += 4.0;
        let more_text = format!("and {more} more");
        let mut bits = Vec::new();
        if more > 0 {
            bits.push(Bit::Text(&more_text));
        }
        let file = r.list_file.clone().unwrap_or_default();
        let (key, tip) = (format!("mole.list.{file}"), fmt::abbreviate_home(&file));
        if r.list_file.is_some() {
            bits.push(Bit::Link(&key, "Full list", Some(&tip), action(move |_| crate::app::reveal_in_finder(&file))));
        }
        dotted_line_in(ui, Typo::LABEL_13, None, bits, Rect::new(x, cy, w, DETAIL_LINE));
        cy += DETAIL_LINE;
    }
    cy + 10.0 - y
}
