//! The Clean Up page (Mole's), laid out as the Developer and Background pages are: one sentence on how much
//! Mole can free, then a row per job and a row per app. Velm runs Mole's dry runs itself, so
//! every figure is there without asking, and runs the jobs themselves inside its own window:
//! Mole's questions are answered here, and a password, when one is needed, is asked for here.

mod dry_runs;

use crate::kit::{flip, reveal_entry, table_head, table_row, Column, Lead, TableRow, HEAD_ROW, words, plural, detail_line, dotted_line, dotted_line_in, page_header, quiet_line, quiet_row, rule, status_note, verdict, Bit, DETAIL_LINE};
use dry_runs::DryRuns;
use crate::app::App;
use crate::fetch::Fetch;
use crate::ui::ctx::{action, id, Ui};
use crate::ui::geom::Rect;
use crate::ui::paint::{Align, Truncate};
use crate::ui::theme::{palette, metrics, role, size, Color, Typo};
use crate::ui::theme::metrics::LIST_ROW;
use crate::ui::widgets::{chevron, icon_button, icon_slot, icon_slots_width, link_at, button, button_width, show_more_in};
use std::collections::{HashMap, HashSet};
use velm_core::format as fmt;
use velm_core::mole::{self, Install, Job, Outcome, Plan, Report, Session, StopFlag, Task};
use crate::pages::page::{Group, Page};
use velm_core::link::PageId;

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    opened: refresh,
    figure: |st| freeable_text(&st.mole),
    fields: &[("mole.filter", "Filter apps", crate::app::SearchField::MoleFilter)],
    ..Page::new(PageId::Mole, "Clean Up", "velm.clean", Group::Tools, render)
};

/// The apps shown before "Show all".
const FIRST_APPS: usize = 8;
/// A finding's line, in an opened job.
const LINE: f64 = DETAIL_LINE;

/// Something Velm runs with Mole for real. One at a time.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Work {
    Task(Task),
    Update,
    Install,
    /// Removing an app, by its path.
    Uninstall(String),
}

impl Work {
    /// Why an administrator password is wanted, said in the password dialog.
    fn why_admin(&self) -> &'static str {
        match self {
            Work::Update => "Mole is installed in a system folder, so updating it needs an administrator password.",
            Work::Install => "Mole's installer puts it in a system folder, so it needs an administrator password.",
            Work::Task(Task::Optimize) => "Some of Mole's optimizations change system settings.",
            Work::Uninstall(_) => "Some of this app's files are owned by the system.",
            Work::Task(_) => "Part of this job needs an administrator password.",
        }
    }
}

/// How a run went: whether it worked, a few words on it, and Mole's own last lines for the tooltip.
#[derive(Clone, Debug)]
pub struct Result {
    pub ok: bool,
    pub text: String,
    pub tip: String,
}

/// A line of Mole's without the glyph it leads with ("✓ Already on latest version").
fn bare(line: &str) -> String {
    line.trim_start_matches(|c: char| !c.is_alphanumeric()).trim().to_string()
}

/// The version an update says it moved to: the last word starting with a digit on Mole's last
/// "Updated to" line.
fn updated_to(text: &str) -> Option<String> {
    let line = text.lines().rfind(|l| l.contains("Updated to"))?;
    line.split([' ', ',']).rev().find(|w| w.starts_with(|c: char| c.is_ascii_digit())).map(str::to_owned)
}

/// Mole's closing line, said as Velm says it. Mole counts free space as `df` does, without what
/// macOS can purge, so its "Free space: 782.55GB (+621.8MB)" disagrees with the Finder figure
/// the sidebar shows: only the change is kept ("Freed 622 MB"), a "Free:" figure inside a line
/// is dropped, and every other size is written the way Velm writes sizes.
fn closing(summary: &str) -> String {
    let lines: Vec<String> = summary.lines().map(bare).filter(|l| !l.is_empty()).collect();
    for line in lines.iter().rev() {
        let Some(rest) = line.strip_prefix("Free space:") else {
            let kept: Vec<&str> = line.split(" | ").filter(|part| !part.starts_with("Free:")).collect();
            return sizes(&kept.join(" · "));
        };
        // Nothing gained (or the disk filled meanwhile): the line before says what Mole did.
        if let Some(gain) = rest.split_once("(+").and_then(|(_, d)| mole::bytes(d.trim_end_matches(')'))) {
            return format!("Freed {}", fmt::storage(gain));
        }
    }
    "Nothing freed".to_string()
}

/// Mole's sizes ("621.8MB") in a line rewritten as Velm writes them ("622 MB").
fn sizes(line: &str) -> String {
    let word = |w: &str| {
        let size = w.trim_end_matches([',', '.', '+', ')']);
        match mole::bytes(size) {
            Some(b) if size.starts_with(|c: char| c.is_ascii_digit()) => w.replacen(size, &fmt::storage(b), 1),
            _ => w.to_string(),
        }
    };
    line.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// How a run went, in a few words. An update says what it did; anything else, Mole's last line.
fn result_of(work: &Work, outcome: &Outcome) -> Result {
    let tip = outcome.last_lines(6).lines().map(bare).collect::<Vec<_>>().join("\n");
    let text = match work {
        Work::Update if outcome.ok() => {
            if outcome.text.contains("Already on latest") {
                "Up to date".to_string()
            } else {
                updated_to(&outcome.text).map_or("Updated".to_string(), |v| format!("Updated to {v}"))
            }
        }
        Work::Update => "Couldn't update".to_string(),
        _ => closing(&outcome.summary()),
    };
    Result { ok: outcome.ok(), text, tip }
}

/// What looking for Mole found: where it is (None when it isn't installed) and the newer release
/// its own check found. Its log of past runs is read apart (`MoleModel::history`): `mole history`
/// re-reads Mole's whole operations log, seconds of processor time, and the page waits for none of it.
#[derive(Default)]
pub struct Probe {
    pub install: Option<Install>,
    pub update: Option<String>,
}

/// How long Mole's log of past runs stands before the page reads it again. A job run here reads it
/// at once; this only catches runs made outside Velm.
const HISTORY_FRESH: f64 = 600.0;

/// Something running with Mole now: what it is, the line Mole is on, and how to stop it.
pub struct Run {
    pub work: Work,
    pub line: String,
    stop: StopFlag,
}

#[derive(Default)]
pub struct MoleModel {
    /// None until Velm has looked for Mole once.
    pub probe: Fetch<Probe>,
    /// Mole's log of past runs, newest first.
    pub history: Fetch<Vec<Session>>,
    /// What each job's dry run found, and where asking them stands.
    pub dry_runs: DryRuns,
    /// Jobs opened to show what was found.
    pub open: HashSet<Task>,
    /// One run at a time.
    pub run: Option<Run>,
    pub results: HashMap<Work, Result>,
    /// The last app removed, by name, and how that went.
    pub removed: Option<(String, Result)>,
    pub apps: Fetch<Vec<mole::App>>,
    pub show_all: bool,
    pub chosen_app: Option<String>,
    /// What uninstalling each app would remove, by the app's path.
    pub plans: HashMap<String, Fetch<Plan>>,
    pub filter: String,
}

impl MoleModel {
    pub fn install(&self) -> Option<&Install> {
        self.probe.get().and_then(|p| p.install.as_ref())
    }
    /// None until the log has been read once.
    fn history(&self) -> Option<&[Session]> {
        self.history.get().map(Vec::as_slice)
    }
    pub fn running(&self) -> Option<&Work> {
        self.run.as_ref().map(|r| &r.work)
    }
    pub fn is_running(&self, work: &Work) -> bool {
        self.running() == Some(work)
    }
    pub fn busy(&self) -> bool {
        self.run.is_some()
    }
    /// The line Mole is on, "Starting" before its first.
    fn progress(&self) -> &str {
        self.run.as_ref().map(|r| r.line.as_str()).filter(|l| !l.is_empty()).unwrap_or("Starting")
    }
}

fn path(app: &App) -> Option<String> {
    app.store.mole.install().map(|i| i.path.clone())
}

pub fn refresh(app: &mut App) {
    refresh_then(app, false);
}

/// Looks for Mole again, then reads what depends on it: the apps, the dry runs when due, and the
/// log of past runs when it is due or `ran` says a job just finished.
fn refresh_then(app: &mut App, ran: bool) {
    let Some(ticket) = app.store.mole.probe.begin() else { return };
    let work = || {
        let install = mole::detect();
        let update = install.as_ref().and_then(mole::update_available);
        Probe { install, update }
    };
    crate::app::job_then(work, move |app, probe| {
        app.store.mole.probe.finish(ticket, probe);
        load_history(app, ran);
        load_apps(app);
        check(app, false);
    });
}

fn load_history(app: &mut App, force: bool) {
    let Some(p) = path(app) else { return };
    let h = &mut app.store.mole.history;
    let Some(ticket) = h.begin_forced_or_due(force, HISTORY_FRESH) else { return };
    crate::app::job_then(
        move || mole::history(&p, 50),
        move |app, sessions| match sessions {
            Some(s) => {
                app.store.mole.history.finish(ticket, s);
            }
            None => app.store.mole.history.fail(ticket),
        },
    );
}

/// Asks each job's dry run what it would do, one after the other, unless the answers are
/// fresh. Nothing is changed.
fn check(app: &mut App, force: bool) {
    let Some(p) = path(app) else { return };
    let m = &mut app.store.mole;
    if m.busy() || !m.dry_runs.due(force) {
        return;
    }
    // The quick ones first: Clean walks every cache and takes longest.
    let jobs = [Task::Purge, Task::Installer, Task::Optimize, Task::Slim, Task::Clean];
    m.dry_runs.begin(&jobs);
    crate::app::job(move || {
        for t in jobs {
            let report = mole::preview(t, &p).map(|text| mole::parse_report(&text));
            crate::app::post_send(move |app| {
                let m = &mut app.store.mole;
                if report.as_ref().is_none_or(|r| r.findings.is_empty()) {
                    m.open.remove(&t);
                }
                // A job finished while these were being asked: ask again, now it's done.
                if m.dry_runs.answer(t, report) {
                    check(app, false);
                }
                app.refresh();
            });
        }
    });
}

fn load_apps(app: &mut App) {
    let Some(p) = path(app).or_else(mole::locate) else { return };
    let m = &mut app.store.mole;
    if matches!(m.running(), Some(Work::Uninstall(_))) {
        return;
    }
    let Some(ticket) = m.apps.begin() else { return };
    crate::app::job_then(move || mole::apps(&p), move |app, apps| {
        let me = crate::app::bundle_identifier();
        let m = &mut app.store.mole;
        match apps {
            // Velm doesn't offer to remove itself.
            Some(a) => {
                m.apps.finish(ticket, a.into_iter().filter(|x| x.bundle_id != me || me.is_none()).collect());
            }
            None => m.apps.fail(ticket),
        }
        if let Some(c) = &m.chosen_app && m.apps.get().is_some_and(|a| !a.iter().any(|x| &x.path == c)) {
            m.chosen_app = None;
        }
    });
}

fn choose(app: &mut App, a: &mole::App) {
    let m = &mut app.store.mole;
    if m.chosen_app.as_deref() == Some(a.path.as_str()) {
        m.chosen_app = None;
        return;
    }
    m.chosen_app = Some(a.path.clone());
    let Some(p) = m.install().map(|i| i.path.clone()) else { return };
    let plan = m.plans.entry(a.path.clone()).or_default();
    if plan.get().is_some() {
        return;
    }
    let Some(ticket) = plan.begin() else { return };
    let a = a.clone();
    crate::app::job_then(move || (mole::plan(&a, &p).unwrap_or_default(), a.path), move |app, (plan, path)| {
        // Gone when the app was removed meanwhile.
        if let Some(f) = app.store.mole.plans.get_mut(&path) {
            f.finish(ticket, plan);
        }
    });
}

/// Runs something with Mole, here: what it is doing shows under its row, a password is asked
/// for in Velm's own dialog, and how it went stays on the page.
fn start(app: &mut App, work: Work, job: Job) {
    let m = &mut app.store.mole;
    if m.busy() {
        return;
    }
    m.results.remove(&work);
    let stop = StopFlag::default();
    m.run = Some(Run { work: work.clone(), line: String::new(), stop: stop.clone() });
    app.refresh();
    crate::app::job(move || {
        let why = work.why_admin();
        let outcome = mole::drive(
            &job,
            &stop,
            &mut |line| {
                let line = line.to_string();
                crate::app::post_send(move |app| {
                    if let Some(r) = &mut app.store.mole.run {
                        r.line = line;
                    }
                    app.refresh();
                });
            },
            &mut |wrong| crate::app::ask_password("Mole needs your password", why, wrong),
        );
        crate::app::post_send(move |app| finished(app, work, outcome));
    });
}

fn finished(app: &mut App, work: Work, outcome: Outcome) {
    let m = &mut app.store.mole;
    m.run = None;
    let result = result_of(&work, &outcome);
    match &work {
        Work::Uninstall(p) => {
            let name = m.apps.get().and_then(|l| l.iter().find(|a| &a.path == p)).map_or_else(String::new, |a| a.name.clone());
            if result.ok {
                m.plans.remove(p);
                m.chosen_app = None;
                m.apps.edit(|list| list.retain(|x| &x.path != p));
                let text = if result.text.is_empty() { format!("{name} was moved to the Trash") } else { result.text.clone() };
                m.removed = Some((name, Result { text, ..result }));
            } else {
                m.results.insert(work.clone(), result);
            }
        }
        _ => {
            m.results.insert(work.clone(), result);
        }
    }
    // What changed shows: Mole's version and log, and fresh dry runs.
    m.dry_runs.outdate();
    refresh_then(app, true);
    app.refresh();
}

/// A job, for real, after saying what it does. Pickers get as many rows ticked as the dry run
/// listed, and Mole's own confirmation is checked against that count.
fn run_job(app: &mut App, t: Task) {
    let Some(p) = path(app).or_else(mole::locate) else { return };
    if app.store.mole.busy() {
        return;
    }
    let report = app.store.mole.dry_runs.report(t);
    let found = report.map_or(0, |r| r.findings.len());
    let size = report.map(|r| r.bytes).filter(|b| *b > 0).map(fmt::storage);
    let (title, message, button) = match t {
        Task::Clean => (
            size.as_ref().map_or_else(|| "Clean your Mac?".into(), |s| format!("Clean up {s}?")),
            "Mole removes caches, logs and other files that apps recreate when they need them, and empties the Trash. System caches, which need an administrator password, are left alone.".to_string(),
            "Clean",
        ),
        Task::Optimize => (
            "Optimize your Mac?".into(),
            "Mole rebuilds caches, repairs preferences and refreshes DNS and databases. You'll need to enter your password for the parts that change system settings.".into(),
            "Optimize",
        ),
        Task::Purge => (
            size.as_ref().map_or_else(|| "Remove project artifacts?".into(), |s| format!("Remove {s} of project artifacts?")),
            "Mole removes old node_modules, build folders and other output your projects can rebuild.".into(),
            "Remove",
        ),
        Task::Installer => (
            format!("Delete {}?", plural(found, "installer")),
            format!("Mole deletes the disk images and installers it found{}. They're deleted immediately, not moved to the Trash.", size.as_ref().map(|s| format!(" ({s})")).unwrap_or_default()),
            "Delete",
        ),
        Task::Slim => (
            format!("Slim {}?", plural(found, "app")),
            "Mole removes the Intel code from these apps. Each slimmed copy is checked before it replaces the original, which goes to the Trash. Updating an app brings its Intel code back.".into(),
            "Slim",
        ),
    };
    if matches!(t, Task::Installer | Task::Slim) && found == 0 {
        return;
    }
    crate::app::confirm_then(&title, &message, button, move |app| start(app, Work::Task(t), Job::task(t, &p, found)));
}

/// Clean or Optimize from the menu bar: the Clean Up page opens, so the run shows there, and the job
/// asks first as it does from its row. Without Mole the page says how to get it.
pub fn run_from_menu(app: &mut App, t: Task) {
    app.show_page(velm_core::link::PageId::Mole);
    run_job(app, t);
}

/// The menu's words for a job: what it does, or what it is doing.
pub fn menu_title(app: &App, t: Task) -> (String, bool) {
    let busy = app.store.mole.busy();
    let doing = app.store.mole.is_running(&Work::Task(t));
    match (t, doing) {
        (Task::Clean, true) => ("Cleaning Mac".into(), false),
        (Task::Optimize, true) => ("Optimizing Mac".into(), false),
        (Task::Clean, false) => ("Clean Mac".into(), !busy),
        _ => ("Optimize Mac".into(), !busy),
    }
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let m = &app.store.mole;
    let mut cy = y + page_header(ui, PAGE.title, x, y, w, |ui, right, ty| update_button(app, ui, right, ty));

    if m.probe.get().is_none() {
        cy += verdict(ui, "Looking for Mole", "", role::QUIET, palette::GRAY_9, None, x, cy, w);
        return cy - y;
    }
    let Some(install) = m.install().cloned() else {
        return cy - y + not_installed(app, ui, x, cy, w);
    };
    cy += summary(app, ui, x, cy, w);
    cy += metrics::SECTION_GAP;
    cy += jobs(app, ui, x, cy, w);
    cy += metrics::SECTION_GAP;
    cy += apps(app, ui, x, cy, w);
    cy += metrics::SECTION_GAP;
    cy += footer(ui, &install, x, cy, w);
    cy - y
}

/// The space the jobs would free together. Clean also looks for project artifacts; when Purge
/// finds some too, they are counted once.
fn freeable(m: &MoleModel) -> u64 {
    let of = |t: Task| m.dry_runs.report(t).map_or(0, |r| r.bytes);
    let purge = of(Task::Purge);
    let overlap = if purge > 0 { m.dry_runs.report(Task::Clean).map_or(0, |r| r.findings.iter().filter(|f| f.group == "Project artifacts").map(|f| f.bytes).sum()) } else { 0 };
    (of(Task::Clean).saturating_sub(overlap)) + purge + of(Task::Installer) + of(Task::Slim)
}

/// The space the jobs would free, for the sidebar: blank until every dry run has answered, and
/// when there is nothing to free.
pub fn freeable_text(m: &MoleModel) -> String {
    let total = freeable(m);
    if total == 0 || m.dry_runs.asking() { String::new() } else { fmt::storage(total) }
}

/// How things stand, in one sentence: what Mole can free now, and what it has freed before.
fn summary(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let total = freeable(m);
    let checking = m.dry_runs.asking();
    let (headline, dot) = if total > 0 {
        // While some dry runs are still out, what is known so far is only the least of it.
        let lead = if checking { "At least " } else { "" };
        (format!("{lead}{} can be freed", fmt::storage(total)), role::INFO)
    } else if checking {
        ("Checking what Mole can free".to_string(), role::QUIET)
    } else {
        ("Nothing to clean".to_string(), role::HEALTHY)
    };
    let mut bits = Vec::new();
    if checking && total > 0 {
        bits.push("Still checking".to_string());
    }
    // Until the log is read, nothing is said about past runs rather than "none yet".
    if let Some(history) = m.history() {
        let freed: Vec<&Session> = history.iter().filter(|s| s.bytes() > 0).collect();
        if freed.is_empty() {
            bits.push("Mole hasn't freed any space yet".into());
        } else {
            let sum: u64 = freed.iter().map(|s| s.bytes()).sum();
            bits.push(format!("{} freed in {}", fmt::storage(sum), plural(freed.len(), "run")));
        }
        if let Some(d) = history.first().and_then(Session::date) {
            // "at 14:02" today, "on 2026-12-01 at 20:52" before.
            let when = fmt::when_minute(d, app.store.snapshot.date);
            bits.push(match when.split_once(' ') {
                Some((day, time)) => format!("last run on {day} at {time}"),
                None => format!("last run at {when}"),
            });
        }
    }
    verdict(ui, &headline, &bits.join(" · "), dot, palette::GRAY_9, None, x, y, w)
}

/// How a run went, under its row: one line, Mole's own words in the tooltip.
fn result_note(ui: &mut Ui, key: &str, r: &Result, x: f64, y: f64, w: f64) -> f64 {
    status_note(ui, &format!("mole.result.{key}"), if r.ok { role::HEALTHY } else { role::ERROR }, &r.text, &r.tip, x, y, w) + 6.0
}

/// The figure column at a row's trailing edge, before its icon button.
const FIGURE_W: f64 = 150.0;

/// What a row keeps clear at its trailing edge: its chevron, then one icon button.
const TRAILING: f64 = icon_slots_width(1) + 22.0;

/// The space between two rows, as every table leaves it: rows run on the list's pitch.
const ROW_GAP: f64 = metrics::LIST_PITCH - LIST_ROW;

/// How far a row's notes and opened details sit in from its edge, under its name.
const INDENT: f64 = 30.0;

/// Rows of different heights (each may open), `ROW_GAP` apart; `row` draws one at its y and
/// gives its height. Returns their height. (`common::rows` is for rows of one height.)
fn stacked<T>(ui: &mut Ui, items: impl IntoIterator<Item = T>, y: f64, mut row: impl FnMut(&mut Ui, T, f64) -> f64) -> f64 {
    let mut cy = y;
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            cy += ROW_GAP;
        }
        cy += row(ui, item, cy);
    }
    cy - y
}

/// A row that may open, with a chevron at the end of its figure column when `open` says so.
/// Returns the x and width of the box under its name that its notes and details fill.
fn opening_row(ui: &mut Ui, row: TableRow, open: Option<bool>, x: f64, y: f64, w: f64) -> (f64, f64) {
    let figure_x = table_row(ui, TableRow { trailing: TRAILING, ..row }, x, y, w);
    if let Some(open) = open {
        chevron(ui, open, figure_x + FIGURE_W + 11.0, y + LIST_ROW / 2.0, palette::GRAY_9);
    }
    (x + INDENT, figure_x + FIGURE_W - x - INDENT)
}

/// Under a row: what a run is saying while it works, or how it went. `key` names the result's
/// tooltip. Returns the height.
fn progress_or_result(ui: &mut Ui, m: &MoleModel, work: &Work, key: &str, x: f64, y: f64, w: f64) -> f64 {
    if m.is_running(work) {
        quiet_line(ui, m.progress(), x, y, w) + 6.0
    } else if let Some(r) = m.results.get(work) {
        result_note(ui, key, r, x, y, w)
    } else {
        0.0
    }
}

fn jobs(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let mut cy = y;
    let head = table_head(ui, "Clean up", None, x, cy, w);
    if !m.dry_runs.asking() && !m.busy() {
        let label = "Check again";
        let lw = ui.p.text_width(label, Typo::LABEL_13);
        link_at(ui, "mole.check", label, Typo::LABEL_13, Rect::new(x + w - lw, cy, lw, HEAD_ROW), Some("Ask Mole again what each job would do, without changing anything"), Some(action(|app: &mut App| check(app, true))));
    }
    cy += head;
    cy += stacked(ui, Task::ALL, cy, |ui, t, cy| job_row(m, ui, t, x, cy, w));
    cy - y
}

/// A job: what it is, what its dry run found (opening to the list), and a way to run it.
fn job_row(m: &MoleModel, ui: &mut Ui, t: Task, x: f64, y: f64, w: f64) -> f64 {
    let mid = y + LIST_ROW / 2.0;
    let work = Work::Task(t);
    let report = m.dry_runs.report(t);
    let running = m.is_running(&work);
    let opens = report.is_some_and(|r| !r.findings.is_empty());
    let open = opens && m.open.contains(&t);
    let click = opens.then(|| action(move |app: &mut App| flip(&mut app.store.mole.open, t)));
    let (figure, ink) = job_figure(m, t, running);
    let tip = job_tip(report, &figure);
    let cells = vec![Column::Text(figure, ink, FIGURE_W)];
    let row = TableRow { key: format!("mole.job.{}", t.raw()), lead: Lead::Symbol(t.symbol()), name: t.title(), aside: t.detail().into(), cells, tip, click, ..Default::default() };
    let (ix, iw) = opening_row(ui, row, opens.then_some(open), x, y, w);
    job_button(m, ui, t, running, opens, icon_slot(x, w, mid, 0));
    let mut h = LIST_ROW;
    h += progress_or_result(ui, m, &work, t.raw(), ix, y + h, iw);
    if open && let Some(r) = report {
        h += findings(ui, r, ix, y + h, iw);
    }
    h
}

/// A job's figure and its ink: what it is doing, or what its dry run found.
fn job_figure(m: &MoleModel, t: Task, running: bool) -> (String, Color) {
    if running {
        return ("Running".to_string(), palette::GRAY_9);
    }
    if m.dry_runs.is_asking(t) {
        return ("Checking".to_string(), palette::GRAY_9);
    }
    let Some(r) = m.dry_runs.report(t) else { return (String::new(), palette::GRAY_8) };
    if r.bytes > 0 {
        (fmt::storage(r.bytes), palette::GRAY_10)
    } else if r.changes > 0 {
        (plural(r.changes, "change"), palette::GRAY_10)
    } else if !r.findings.is_empty() {
        (plural(r.findings.len(), "item"), palette::GRAY_10)
    } else {
        ("Nothing found".to_string(), palette::GRAY_8)
    }
}

/// Mole's own summary, in Velm's sizes, only when it says more than the figure: with nothing
/// found, "Nothing to clean" would only repeat the row.
fn job_tip(report: Option<&Report>, figure: &str) -> Option<String> {
    report.filter(|r| r.bytes > 0 || r.changes > 0 || !r.findings.is_empty()).map(|r| sizes(&r.summary)).filter(|s| **s != *figure).map(|s| {
        // Mole writes its summary as a sentence; after the colon it reads on in lower case.
        let s = if s.chars().nth(1).is_some_and(char::is_lowercase) { words::decapitalized(&s) } else { s };
        format!("Mole's preview: {s}")
    })
}

/// A job's button at its row's end: stop while it runs, otherwise run it.
fn job_button(m: &MoleModel, ui: &mut Ui, t: Task, running: bool, opens: bool, slot: Rect) {
    if running {
        icon_button(ui, &format!("mole.stop.{}", t.raw()), slot, "stop.circle", "Stop", Some(action(|app: &mut App| {
            if let Some(r) = &app.store.mole.run {
                r.stop.stop();
            }
        })));
        return;
    }
    // A picker job with nothing found has nothing to run.
    let runnable = !matches!(t, Task::Installer | Task::Slim) || opens;
    let can = !m.busy() && runnable && !m.dry_runs.is_asking(t);
    icon_button(ui, &format!("mole.run.{}", t.raw()), slot, "play.fill", match t {
        Task::Purge => "Remove project artifacts",
        Task::Installer => "Remove installer files",
        _ => t.title(),
    }, can.then(|| action(move |app: &mut App| run_job(app, t))));
}

/// What a dry run found, under its job: grouped as Mole groups it, a size where it gives one.
fn findings(ui: &mut Ui, r: &Report, x: f64, y: f64, w: f64) -> f64 {
    const MOST: usize = 40;
    let mut cy = y + 4.0;
    let mut group = None;
    for f in r.findings.iter().take(MOST) {
        if !f.group.is_empty() && group != Some(&f.group) {
            if group.is_some() {
                cy += 6.0;
            }
            ui.p.text_in(&f.group, Typo::LABEL_12.strong(), palette::GRAY_9, Rect::new(x, cy, w, LINE), Align::Left, Truncate::Tail);
            cy += LINE;
            group = Some(&f.group);
        }
        let figure = if f.bytes > 0 { fmt::storage(f.bytes) } else { f.detail.clone() };
        detail_line(ui, &f.name, palette::GRAY_10, &figure, Truncate::Tail, x, cy, w);
        if !f.detail.is_empty() && f.bytes > 0 {
            ui.hit(id(&format!("mole.finding.{}.{}", f.group, f.name)), Rect::new(x, cy, w, LINE), None);
            ui.tip(&f.detail);
        }
        cy += LINE;
    }
    let more = r.findings.len().saturating_sub(MOST);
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
            let f = file;
            bits.push(Bit::Link(&key, "Full list", Some(&tip), action(move |_| crate::app::reveal_in_finder(&f))));
        }
        dotted_line_in(ui, Typo::LABEL_13, None, bits, Rect::new(x, cy, w, LINE));
        cy += LINE;
    }
    cy + 8.0 - y
}

fn apps(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let mut cy = y;
    let list = m.apps.get().map_or(&[][..], Vec::as_slice);
    let title = match m.apps.get() {
        Some(a) if !a.is_empty() => format!("Uninstall apps · {}, {}", plural(a.len(), "app"), fmt::storage(a.iter().map(velm_core::mole::App::bytes).sum())),
        _ => "Uninstall apps".to_string(),
    };
    let head = table_head(ui, &title, None, x, cy, w);
    // The filter sits on the heading's line, at its trailing edge, once the list is long.
    if list.len() > FIRST_APPS {
        let fw = 180.0;
        super::request_field(ui, "mole.filter", Rect::new(x + w - fw, cy - 6.0, fw, size::SMALL));
    }
    cy += head;
    if let Some((_, r)) = &m.removed {
        cy += result_note(ui, "removed", r, x + INDENT, cy, w - INDENT);
    }
    let Some(apps) = m.apps.get() else {
        return cy - y + quiet_row(ui, if m.apps.is_reading() { "Listing your apps" } else { "Mole couldn't list your apps" }, x, cy, w);
    };
    let f = m.filter.to_lowercase();
    let mut shown: Vec<&mole::App> = apps.iter().filter(|a| f.is_empty() || a.name.to_lowercase().contains(&f) || a.bundle_id.as_deref().unwrap_or("").to_lowercase().contains(&f)).collect();
    if shown.is_empty() {
        return cy - y + quiet_row(ui, if f.is_empty() { "No apps Mole can remove" } else { "No matching apps" }, x, cy, w);
    }
    shown.sort_by_key(|a| std::cmp::Reverse(a.bytes()));
    let hidden = if f.is_empty() && !m.show_all { shown.len().saturating_sub(FIRST_APPS) } else { 0 };
    cy += stacked(ui, shown.iter().take(shown.len() - hidden), cy, |ui, a, cy| app_row(app, ui, a, x, cy, w));
    if hidden > 0 || (m.show_all && f.is_empty() && shown.len() > FIRST_APPS) {
        cy += ROW_GAP;
        show_more_in(ui, "mole.all", shown.len(), hidden == 0, Rect::new(x + INDENT, cy, w - INDENT, LIST_ROW), action(|app: &mut App| app.store.mole.show_all = !app.store.mole.show_all));
        cy += LIST_ROW;
    }
    cy - y
}

/// An app: its name and bundle identifier, its size; opening to what uninstalling it removes.
fn app_row(app: &App, ui: &mut Ui, a: &mole::App, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let work = Work::Uninstall(a.path.clone());
    let open = m.chosen_app.as_deref() == Some(a.path.as_str());
    let busy = m.is_running(&work);
    let ac = a.clone();
    let size = if busy {
        "Uninstalling".to_string()
    } else if a.bytes() > 0 {
        fmt::storage(a.bytes())
    } else {
        a.size.clone().unwrap_or_default()
    };
    let cells = vec![Column::Text(size, if busy { palette::GRAY_8 } else { palette::GRAY_9 }, FIGURE_W)];
    let click = Some(action(move |app: &mut App| choose(app, &ac)));
    let row = TableRow { key: format!("mole.app.{}", a.path), lead: Lead::App(Some(&a.path)), name: &a.name, aside: a.bundle_id.clone().unwrap_or_default(), cells, tip: Some(fmt::abbreviate_home(&a.path)), click, ..Default::default() };
    let (ix, iw) = opening_row(ui, row, Some(open), x, y, w);
    let mut cy = y + LIST_ROW;
    cy += progress_or_result(ui, m, &work, &a.path, ix, cy, iw);
    if open && !busy {
        cy += plan(app, ui, a, ix, cy, iw);
    }
    cy - y
}

/// What uninstalling an app takes with it, and the button that does it.
fn plan(app: &App, ui: &mut Ui, a: &mole::App, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let mut cy = y + 4.0;
    let quiet = |ui: &mut Ui, text: &str, cy: f64| quiet_line(ui, text, x, cy, w);
    let Some(plan) = m.plans.get(&a.path).and_then(Fetch::get) else {
        return quiet(ui, &format!("Finding what {} leaves behind", a.name), cy) + 12.0;
    };
    let removed = plan.removed();
    if removed.is_empty() {
        return quiet(ui, "Mole found nothing to remove for this app", cy) + 12.0;
    }
    for item in plan.files.iter().chain(&plan.personal_data) {
        ui.hit(id(&format!("mole.item.{}", item.path)), Rect::new(x, cy, w, LINE), None);
        ui.tip(&if item.selected { item.path.clone() } else { format!("{}\nMole keeps personal data like this", item.path) });
        let ip = item.path.clone();
        ui.menu(action(move |_| crate::app::popup_menu(vec![reveal_entry("Show in Finder", &ip)])));
        let ink = if item.selected { palette::GRAY_10 } else { palette::GRAY_8 };
        let name = if item.selected { fmt::abbreviate_home(&item.path) } else { format!("{} (kept)", fmt::abbreviate_home(&item.path)) };
        cy += detail_line(ui, &name, ink, item.size.as_deref().unwrap_or(""), Truncate::Middle, x, cy, w);
    }
    cy += 8.0;
    let count = removed.len();
    let bytes = plan.bytes();
    let items = plural(count, "item");
    let bw = button_width(ui, "Uninstall");
    let sh = size::TINY;
    ui.p.text_in(&format!("{items} ({}) will be moved to the Trash", fmt::storage(bytes)), Typo::LABEL_13, palette::GRAY_9, Rect::new(x, cy, w - bw - 16.0, sh), Align::Left, Truncate::Tail);
    let (ac, p) = (a.clone(), path(app).unwrap_or_default());
    button(ui, &format!("mole.uninstall.{}", a.path), Rect::new(x + w - bw, cy, bw, sh), "Uninstall", !m.busy(), Some(action(move |_| {
        let (ac, p) = (ac.clone(), p.clone());
        let message = format!("Mole moves {} and {items} ({}) to the Trash. If the app is open, Mole quits it first.", ac.name, fmt::storage(bytes));
        crate::app::confirm_then(&format!("Uninstall {}?", ac.name), &message, "Move to Trash", move |app| {
            app.store.mole.removed = None;
            start(app, Work::Uninstall(ac.path.clone()), Job::uninstall(std::slice::from_ref(&ac), &p));
        });
    })));
    cy += sh + 14.0;
    cy - y
}

/// The header's one button, there only when Mole's own check found a newer release: it
/// updates Mole here, its progress beside it. After an update the version is read again, and
/// with nothing newer the button goes away.
fn update_button(app: &App, ui: &mut Ui, right: f64, y: f64) {
    let m = &app.store.mole;
    let updating = m.is_running(&Work::Update);
    let Some(version) = m.probe.get().and_then(|p| p.update.clone()).filter(|_| m.install().is_some()) else { return };
    let label = if updating { "Updating".to_string() } else { format!("Update to {version}") };
    let bw = button_width(ui, &label);
    let r = Rect::new(right - bw, y, bw, size::SMALL);
    let click = (!m.busy()).then(|| action(|app: &mut App| {
        if let Some(p) = path(app) {
            start(app, Work::Update, Job::update(&p));
        }
    }));
    button(ui, "mole.update", r, &label, click.is_some(), click);
    ui.tip(&format!("Mole {version} is available. Velm can install it for you."));
    // Beside it: what Mole is doing, or why the last try failed.
    let (aside, ink) = if updating {
        (bare(m.progress()), palette::GRAY_9)
    } else if let Some(res) = m.results.get(&Work::Update).filter(|r| !r.ok) {
        (res.text.clone(), role::ERROR)
    } else {
        return;
    };
    let aw = 320.0;
    let ar = Rect::new(r.x - 12.0 - aw, y, aw, size::SMALL);
    ui.p.text_in(&aside, Typo::LABEL_13, ink, ar, Align::Right, Truncate::Tail);
    if let Some(res) = m.results.get(&Work::Update).filter(|r| !r.ok && !updating) {
        ui.hit(id("mole.update.why"), ar, None);
        ui.tip(&res.tip);
    }
}

/// Mole itself, on one quiet line: its version and its page.
fn footer(ui: &mut Ui, install: &Install, x: f64, y: f64, w: f64) -> f64 {
    rule(ui, x, y, w);
    let version = install.version.as_ref().map_or_else(|| "Mole".into(), |v| format!("Mole {v}"));
    let bits = vec![Bit::Tip("mole.version", &version, &install.path), Bit::Link("mole.about", "About Mole", Some(mole::HOMEPAGE), action(|_| crate::app::open_url(mole::HOMEPAGE)))];
    14.0 + dotted_line(ui, Typo::LABEL_13, None, bits, x, y + 14.0, w)
}

/// Before Mole is installed: what it is, and a button that installs it, here.
fn not_installed(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let installing = m.is_running(&Work::Install);
    let mut cy = y;
    cy += verdict(ui, "Mole isn't installed", "Velm uses Mole, a free, open-source cleaner by tw93, to clean your Mac", role::QUIET, palette::GRAY_9, None, x, cy, w);
    cy += metrics::SECTION_GAP;
    let ix = x + 22.0;
    let how = if mole::homebrew().is_some() { "Installs with Homebrew" } else { "Installs with Mole's installer from GitHub" };
    let label = if installing { "Installing" } else { "Install Mole" };
    let w1 = button_width(ui, label);
    button(ui, "mole.install", Rect::new(ix, cy, w1, size::SMALL), label, !m.busy(), Some(action(|app: &mut App| start(app, Work::Install, Job::install()))));
    ui.tip(how);
    let mut lx = ix + w1 + 16.0;
    lx += link_at(ui, "mole.check.install", "Check again", Typo::LABEL_14, Rect::new(lx, cy, 0.0, size::SMALL), None, Some(action(refresh))) + 16.0;
    link_at(ui, "mole.about", "About Mole", Typo::LABEL_14, Rect::new(lx, cy, 0.0, size::SMALL), Some(mole::HOMEPAGE), Some(action(|_| crate::app::open_url(mole::HOMEPAGE))));
    cy += size::SMALL + 10.0;
    cy += progress_or_result(ui, m, &Work::Install, "install", ix, cy, w - 22.0);
    cy - y
}

#[cfg(test)]
mod tests {
    use super::{closing, updated_to};

    #[test]
    fn a_clean_says_what_it_freed_not_mole_s_free_space() {
        assert_eq!(closing("Removed: 621.8MB · 12 items\nFree space: 782.55GB (+621.8MB)"), "Freed 622 MB");
        // No gain measured: what Mole removed, in Velm's sizes.
        assert_eq!(closing("Removed: 621.8MB · 12 items\nFree space: 782.55GB"), "Removed: 622 MB · 12 items");
        assert_eq!(closing("Removed: 1.5GB\nFree space: 782.55GB (-2.1GB)"), "Removed: 2 GB");
        assert_eq!(closing("System was already clean; no additional space freed.\nFree space: Unknown"), "System was already clean; no additional space freed.");
        assert_eq!(closing("Free space: 782.55GB"), "Nothing freed");
    }

    #[test]
    fn other_jobs_drop_free_figures_and_use_velm_s_sizes() {
        assert_eq!(closing("Estimated space freed: 1.2GB | Items: 3 | Free: 700.1GB"), "Estimated space freed: 1 GB · Items: 3");
        assert_eq!(closing("Removed 2 installers, freed 450MB"), "Removed 2 installers, freed 450 MB");
        assert_eq!(closing("Applied 9 optimizations"), "Applied 9 optimizations");
    }

    #[test]
    fn an_update_names_the_version_it_reached() {
        assert_eq!(updated_to("Checking…\n✓ Updated to 1.76.0\nDone").as_deref(), Some("1.76.0"));
        assert_eq!(updated_to("✓ Updated to 1.76.0, restart Mole").as_deref(), Some("1.76.0"));
        assert_eq!(updated_to("✓ Already on latest version"), None);
    }
}
