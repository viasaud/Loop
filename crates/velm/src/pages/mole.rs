//! The Mole page, laid out as the Developer and Background pages are: one sentence on how much
//! Mole can free, then a row per job and a row per app. Velm runs Mole's dry runs itself, so
//! every figure is there without asking, and runs the jobs themselves inside its own window:
//! Mole's questions are answered here, and a password, when one is needed, is asked for here.

use super::background::verdict;
use super::common::{app_icon, table_head};
use super::tools::{icon_button, name_and_aside, ICON, ROW};
use crate::app::App;
use crate::ui::ctx::{action, id, Action, Ui};
use crate::ui::geom::{Point, Rect};
use crate::ui::paint::{line_height, Align, Truncate};
use crate::ui::theme::{metrics, shade, status, Typo, Weight};
use crate::ui::widgets::{pill, pill_width, row_button, rule};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use velm_core::format as fmt;
use velm_core::mole::{self, Install, Job, Outcome, Plan, Report, Session, StopFlag, Task};

/// The jobs on the page, in its order. Uninstalling has the list of apps.
const JOBS: [Task; 5] = [Task::Clean, Task::Optimize, Task::Purge, Task::Installer, Task::Slim];
/// How long a dry run's answer stands before the page asks again.
const FRESH: Duration = Duration::from_secs(600);
/// The apps shown before "Show all".
const FIRST_APPS: usize = 8;
/// A finding's line, in an opened job.
const LINE: f64 = 24.0;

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
            Work::Update => "Mole is installed in a folder that belongs to the system, so updating it needs an administrator.",
            Work::Install => "Mole's installer puts it in a folder that belongs to the system.",
            Work::Task(Task::Optimize) => "Some of Mole's optimizations change system settings.",
            Work::Uninstall(_) => "Some of this app's files belong to the system.",
            Work::Task(_) => "Mole needs an administrator for part of this job.",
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

/// How a run went, in a few words. An update says what it did; anything else, Mole's last line.
fn result_of(work: &Work, outcome: &Outcome) -> Result {
    let tip = outcome.last_lines(6).lines().map(bare).collect::<Vec<_>>().join("\n");
    let text = match work {
        Work::Update if outcome.ok() => {
            if outcome.text.contains("Already on latest") {
                "Up to date".to_string()
            } else {
                let version = outcome.text.lines().rfind(|l| l.contains("Updated to")).and_then(|l| l.split([' ', ',']).rev().find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit())).map(str::to_owned));
                version.map_or("Updated".to_string(), |v| format!("Updated to {v}"))
            }
        }
        Work::Update => "Couldn't update".to_string(),
        _ => bare(outcome.summary().lines().next_back().unwrap_or("")),
    };
    Result { ok: outcome.ok(), text, tip }
}

#[derive(Default)]
pub struct MoleModel {
    pub checked: bool,
    pub install: Option<Install>,
    /// The newer release Mole's own check found, if any.
    pub update: Option<String>,
    pub history: Vec<Session>,
    refreshing: bool,
    /// What each job's dry run found, and the jobs still being asked.
    pub reports: HashMap<Task, Report>,
    pub pending: HashSet<Task>,
    reported_at: Option<Instant>,
    /// A job ran since the last dry runs, so their answers are out of date.
    stale: bool,
    /// Jobs opened to show what was found.
    pub open: HashSet<Task>,
    /// What runs now, the line Mole is on, and how to stop it.
    pub running: Option<Work>,
    pub progress: String,
    stop: StopFlag,
    pub results: HashMap<Work, Result>,
    /// The last app removed, by name, and how that went.
    pub removed: Option<(String, Result)>,
    pub apps: Option<Vec<mole::App>>,
    pub loading_apps: bool,
    pub show_all: bool,
    pub chosen_app: Option<String>,
    pub plans: HashMap<String, Plan>,
    pub planning: HashSet<String>,
    pub filter: String,
}

fn path(app: &App) -> Option<String> {
    app.store.mole.install.as_ref().map(|i| i.path.clone())
}

pub fn refresh(app: &mut App) {
    let m = &mut app.store.mole;
    if m.refreshing {
        return;
    }
    m.refreshing = true;
    crate::app::job(|| {
        let install = mole::detect();
        let update = install.as_ref().and_then(mole::update_available);
        let history = install.as_ref().and_then(|i| mole::history(&i.path, 50)).unwrap_or_default();
        crate::app::post_send(move |app| {
            let m = &mut app.store.mole;
            m.install = install;
            m.update = update;
            m.history = history;
            m.checked = true;
            m.refreshing = false;
            load_apps(app);
            check(app, false);
            app.refresh();
        });
    });
}

/// Asks each job's dry run what it would do, one after the other, unless the answers are
/// fresh. Nothing is changed.
fn check(app: &mut App, force: bool) {
    let Some(p) = path(app) else { return };
    let m = &mut app.store.mole;
    let fresh = m.reported_at.is_some_and(|t| t.elapsed() < FRESH) && !m.stale;
    if !m.pending.is_empty() || m.running.is_some() || (fresh && !force) {
        return;
    }
    m.stale = false;
    m.reported_at = Some(Instant::now());
    // The quick ones first: Clean walks every cache and takes longest.
    let jobs = vec![Task::Purge, Task::Installer, Task::Optimize, Task::Slim, Task::Clean];
    m.pending.extend(jobs.iter().copied());
    crate::app::job(move || {
        for t in jobs {
            let report = mole::preview(t, &p).map(|text| mole::parse_report(&text));
            crate::app::post_send(move |app| {
                let m = &mut app.store.mole;
                m.pending.remove(&t);
                match report {
                    Some(r) => {
                        if r.findings.is_empty() {
                            m.open.remove(&t);
                        }
                        m.reports.insert(t, r);
                    }
                    None => {
                        m.reports.remove(&t);
                    }
                }
                app.refresh();
            });
        }
    });
}

fn load_apps(app: &mut App) {
    let Some(p) = path(app).or_else(mole::locate) else { return };
    let m = &mut app.store.mole;
    if m.loading_apps || matches!(m.running, Some(Work::Uninstall(_))) {
        return;
    }
    m.loading_apps = true;
    crate::app::job(move || {
        let apps = mole::apps(&p);
        crate::app::post_send(move |app| {
            let me = crate::app::bundle_identifier();
            let m = &mut app.store.mole;
            // Velm doesn't offer to remove itself.
            if let Some(a) = apps {
                m.apps = Some(a.into_iter().filter(|x| x.bundle_id != me || me.is_none()).collect());
            }
            m.loading_apps = false;
            if let Some(c) = &m.chosen_app && m.apps.as_ref().is_some_and(|a| !a.iter().any(|x| &x.path == c)) {
                m.chosen_app = None;
            }
            app.refresh();
        });
    });
}

fn choose(app: &mut App, a: &mole::App) {
    let m = &mut app.store.mole;
    if m.chosen_app.as_deref() == Some(a.path.as_str()) {
        m.chosen_app = None;
        return;
    }
    m.chosen_app = Some(a.path.clone());
    let Some(p) = m.install.as_ref().map(|i| i.path.clone()) else { return };
    if m.plans.contains_key(&a.path) || m.planning.contains(&a.path) {
        return;
    }
    m.planning.insert(a.path.clone());
    let a = a.clone();
    crate::app::job(move || {
        let plan = mole::plan(&a, &p).unwrap_or_default();
        crate::app::post_send(move |app| {
            app.store.mole.plans.insert(a.path.clone(), plan);
            app.store.mole.planning.remove(&a.path);
            app.refresh();
        });
    });
}

/// Runs something with Mole, here: what it is doing shows under its row, a password is asked
/// for in Velm's own dialog, and how it went stays on the page.
fn start(app: &mut App, work: Work, job: Job) {
    let m = &mut app.store.mole;
    if m.running.is_some() {
        return;
    }
    m.running = Some(work.clone());
    m.progress.clear();
    m.results.remove(&work);
    let stop = StopFlag::default();
    m.stop = stop.clone();
    app.refresh();
    crate::app::job(move || {
        let why = work.why_admin();
        let outcome = mole::drive(
            &job,
            &stop,
            &mut |line| {
                let line = line.to_string();
                crate::app::post_send(move |app| {
                    app.store.mole.progress = line;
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
    m.running = None;
    m.progress.clear();
    let result = result_of(&work, &outcome);
    match &work {
        Work::Uninstall(p) => {
            let name = m.apps.as_ref().and_then(|l| l.iter().find(|a| &a.path == p)).map_or_else(String::new, |a| a.name.clone());
            if result.ok {
                m.plans.remove(p);
                m.chosen_app = None;
                if let Some(list) = &mut m.apps {
                    list.retain(|x| &x.path != p);
                }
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
    m.stale = true;
    refresh(app);
    app.refresh();
}

/// A job, for real, after saying what it does. Pickers get as many rows ticked as the dry run
/// listed, and Mole's own confirmation is checked against that count.
fn run_job(app: &mut App, t: Task) {
    let Some(p) = path(app) else { return };
    if app.store.mole.running.is_some() {
        return;
    }
    let report = app.store.mole.reports.get(&t);
    let found = report.map_or(0, |r| r.findings.len());
    let size = report.map(|r| r.bytes).filter(|b| *b > 0).map(fmt::storage);
    let plural = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let (title, message, button) = match t {
        Task::Clean => (
            match &size {
                Some(s) => format!("Clean {s}?"),
                None => "Clean your Mac?".into(),
            },
            "Mole removes caches, logs and other files apps make again as they need them, and empties the Trash. System caches, which need an administrator, are left alone.".to_string(),
            "Clean",
        ),
        Task::Optimize => (
            "Optimize your Mac?".into(),
            "Mole rebuilds caches, repairs preferences and refreshes DNS and databases. macOS asks for your password for the parts that change system settings.".into(),
            "Optimize",
        ),
        Task::Purge => (
            match &size {
                Some(s) => format!("Remove {s} of project artifacts?"),
                None => "Remove project artifacts?".into(),
            },
            "Mole removes old node_modules, build folders and other output your projects can build again.".into(),
            "Remove",
        ),
        Task::Installer => (
            format!("Delete {}?", plural(found, "installer")),
            format!("Mole deletes the disk images and installers it found{}. They don't go to the Trash.", size.as_ref().map(|s| format!(", {s}")).unwrap_or_default()),
            "Delete",
        ),
        Task::Slim => (
            format!("Slim {}?", plural(found, "app")),
            "Mole removes the Intel code from these apps. Each slimmed copy is checked before it replaces the original, which goes to the Trash. App updates bring the Intel code back.".into(),
            "Slim",
        ),
        Task::Uninstall => return,
    };
    if matches!(t, Task::Installer | Task::Slim) && found == 0 {
        return;
    }
    crate::app::run_free(move || {
        if crate::app::confirm(&title, &message, button, true) {
            crate::app::post(move |app| start(app, Work::Task(t), Job::task(t, &p, found)));
        }
    });
}

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let app = &*app;
    let m = &app.store.mole;
    let mut cy = y;
    let title_h = 24.0;
    let th = line_height(Typo::TITLE);
    ui.p.text("Mole", Typo::TITLE, shade::TEXT, x, cy + (title_h - th) / 2.0);
    update_button(app, ui, x + w, cy + (title_h - metrics::CONTROL_HEIGHT) / 2.0);
    cy += title_h + 16.0;

    if !m.checked {
        cy += verdict(ui, "Looking for Mole", "", shade::TEXT3, shade::TEXT2, x, cy, w);
        return cy - y;
    }
    let Some(install) = m.install.clone() else {
        return cy - y + not_installed(app, ui, x, cy, w);
    };
    cy += summary(app, ui, x, cy, w);
    cy += 30.0;
    cy += jobs(app, ui, x, cy, w);
    cy += 30.0;
    cy += apps(app, ui, x, cy, w);
    cy += 30.0;
    cy += footer(ui, &install, x, cy, w);
    cy - y
}

/// The space the jobs would free together. Clean also looks for project artifacts; when Purge
/// finds some too, they are counted once.
fn freeable(m: &MoleModel) -> u64 {
    let of = |t: Task| m.reports.get(&t).map_or(0, |r| r.bytes);
    let purge = of(Task::Purge);
    let overlap = if purge > 0 { m.reports.get(&Task::Clean).map_or(0, |r| r.findings.iter().filter(|f| f.group == "Project artifacts").map(|f| f.bytes).sum()) } else { 0 };
    (of(Task::Clean).saturating_sub(overlap)) + purge + of(Task::Installer) + of(Task::Slim)
}

/// How things stand, in one sentence: what Mole can free now, and what it has freed before.
fn summary(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let total = freeable(m);
    let checking = !m.pending.is_empty();
    let (headline, dot) = if total > 0 {
        (format!("{} to free", fmt::storage(total)), if total >= 1_000_000_000 { status::WARNING } else { status::GOOD })
    } else if checking {
        ("Checking what Mole can free".to_string(), shade::TEXT3)
    } else {
        ("Nothing to clean".to_string(), status::GOOD)
    };
    let freed: Vec<&Session> = m.history.iter().filter(|s| s.bytes() > 0).collect();
    let mut bits = Vec::new();
    if checking && total > 0 {
        bits.push("Still checking".to_string());
    }
    if freed.is_empty() {
        bits.push("Nothing cleaned with Mole yet".into());
    } else {
        let sum: u64 = freed.iter().map(|s| s.bytes()).sum();
        bits.push(format!("{} freed over {} run{}", fmt::storage(sum), freed.len(), if freed.len() == 1 { "" } else { "s" }));
    }
    if let Some(d) = m.history.first().and_then(Session::date) {
        bits.push(format!("last run {}", fmt::when_minute(d, app.store.snapshot.date)));
    }
    verdict(ui, &headline, &bits.join(" · "), dot, shade::TEXT2, x, y, w)
}

/// A quiet link: grey, white under the pointer. Returns its width.
fn link(ui: &mut Ui, key: &str, label: &str, typo: Typo, x: f64, y: f64, tip: Option<&str>, click: Option<Action>) -> f64 {
    let lw = ui.p.text_width(label, typo);
    let h = line_height(typo);
    let enabled = click.is_some();
    let (hover, _) = ui.hit(id(key), Rect::new(x, y - 3.0, lw, h + 6.0), click);
    if let Some(t) = tip {
        ui.tip(t);
    }
    let ink = if !enabled {
        shade::TEXT3
    } else if hover {
        shade::TEXT
    } else {
        shade::TEXT2
    };
    ui.p.text(label, typo, ink, x, y);
    lw
}

/// What is running, under its row: Mole's current line.
fn progress_note(m: &MoleModel, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let line = if m.progress.is_empty() { "Starting" } else { m.progress.as_str() };
    ui.p.text_in(line, Typo::BODY, shade::TEXT3, Rect::new(x, y, w, LINE), Align::Left, Truncate::Tail);
    LINE + 6.0
}

/// How a run went, under its row: one line, Mole's own words in the tooltip.
fn result_note(ui: &mut Ui, key: &str, r: &Result, x: f64, y: f64, w: f64) -> f64 {
    let ink = if r.ok { status::GOOD } else { status::SERIOUS };
    ui.p.circle(Point::new(x + 3.0, y + LINE / 2.0), 3.0, ink);
    let tw = ui.p.text_in(&r.text, Typo::BODY, shade::TEXT2, Rect::new(x + 14.0, y, w - 14.0, LINE), Align::Left, Truncate::Tail);
    if !r.tip.is_empty() && r.tip != r.text {
        ui.hit(id(&format!("mole.result.{key}")), Rect::new(x, y, 14.0 + tw, LINE), None);
        ui.tip(&r.tip);
    }
    LINE + 6.0
}

/// The figure column at a row's trailing edge, before its icon button.
const FIGURE_W: f64 = 150.0;

fn jobs(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let mut cy = y;
    let head = table_head(ui, "Clean up", None, x, cy, w);
    if m.pending.is_empty() && m.running.is_none() {
        let label = "Check again";
        let lw = ui.p.text_width(label, Typo::CAPTION_STRONG);
        let ty = cy + (20.0 - line_height(Typo::CAPTION_STRONG)) / 2.0;
        link(ui, "mole.check", label, Typo::CAPTION_STRONG, x + w - lw, ty, Some("Run Mole's dry runs again. Nothing is changed."), Some(action(|app: &mut App| check(app, true))));
    }
    cy += head;
    for (i, t) in JOBS.into_iter().enumerate() {
        if i > 0 {
            cy += 2.0;
        }
        cy += job_row(m, ui, t, x, cy, w);
    }
    cy - y
}

/// A job: what it is, what its dry run found (opening to the list), and a way to run it.
fn job_row(m: &MoleModel, ui: &mut Ui, t: Task, x: f64, y: f64, w: f64) -> f64 {
    let mid = y + ROW / 2.0;
    let work = Work::Task(t);
    let report = m.reports.get(&t);
    let running = m.running.as_ref() == Some(&work);
    let busy = m.running.is_some();
    let opens = report.is_some_and(|r| !r.findings.is_empty());
    let open = opens && m.open.contains(&t);
    let click = opens.then(|| {
        action(move |app: &mut App| {
            let o = &mut app.store.mole.open;
            if !o.remove(&t) {
                o.insert(t);
            }
        })
    });
    row_button(ui, &format!("mole.job.{}", t.raw()), Rect::new(x - 8.0, y, w + 16.0, ROW), metrics::CONTROL_RADIUS, shade::SELECTED, click);
    ui.tip(&match report {
        Some(r) => format!("{}\nMole's dry run: {}", t.detail(), r.summary),
        None => t.detail().to_string(),
    });

    ui.p.symbol(t.symbol(), 13.0, Weight::Regular, shade::TEXT2, Point::new(x + 8.0, mid));
    let run_x = x + w - ICON + 4.0;
    let figure_x = run_x - 22.0 - FIGURE_W;
    name_and_aside(ui, t.title(), t.detail(), x + 28.0, y, figure_x - x - 28.0 - 16.0);

    let (figure, ink) = if running {
        ("Running".to_string(), shade::TEXT2)
    } else if m.pending.contains(&t) {
        ("Checking".to_string(), shade::TEXT3)
    } else if let Some(r) = report {
        if r.bytes > 0 {
            (fmt::storage(r.bytes), shade::TEXT)
        } else if r.changes > 0 {
            (format!("{} to apply", r.changes), shade::TEXT)
        } else if !r.findings.is_empty() {
            (format!("{} item{}", r.findings.len(), if r.findings.len() == 1 { "" } else { "s" }), shade::TEXT)
        } else {
            ("Nothing".to_string(), shade::TEXT3)
        }
    } else {
        (String::new(), shade::TEXT3)
    };
    ui.p.text_in(&figure, Typo::BODY, ink, Rect::new(figure_x, y, FIGURE_W, ROW), Align::Right, Truncate::Tail);
    if opens {
        ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, 9.0, Weight::Semibold, shade::TEXT3, Point::new(figure_x + FIGURE_W + 11.0, mid));
    }
    let slot = Rect::new(run_x, mid - ICON / 2.0, ICON, ICON);
    // A picker job with nothing found has nothing to run.
    let runnable = !matches!(t, Task::Installer | Task::Slim) || opens;
    if running {
        icon_button(ui, &format!("mole.stop.{}", t.raw()), slot, "stop.circle", "Stop", action(|app: &mut App| app.store.mole.stop.stop()));
    } else if !busy && runnable && !m.pending.contains(&t) {
        icon_button(ui, &format!("mole.run.{}", t.raw()), slot, "play.fill", &format!("Run {}", t.title()), action(move |app: &mut App| run_job(app, t)));
    } else {
        ui.p.symbol("play.fill", 13.0, Weight::Medium, shade::TEXT3.alpha(0.4), Point::new(slot.mid_x(), slot.mid_y()));
    }

    let (ix, iw) = (x + 28.0, figure_x + FIGURE_W - x - 28.0);
    let mut h = ROW;
    if running {
        h += progress_note(m, ui, ix, y + h, iw);
    } else if let Some(r) = m.results.get(&work) {
        h += result_note(ui, t.raw(), r, ix, y + h, iw);
    }
    if open && let Some(r) = report {
        h += findings(ui, r, ix, y + h, iw);
    }
    h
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
            ui.p.text_in(&f.group, Typo::CAPTION_STRONG, shade::TEXT3, Rect::new(x, cy, w, LINE), Align::Left, Truncate::Tail);
            cy += LINE;
            group = Some(&f.group);
        }
        let figure = if f.bytes > 0 { fmt::storage(f.bytes) } else { f.detail.clone() };
        let fw = ui.p.text_width(&figure, Typo::BODY).min(w * 0.4);
        ui.p.text_in(&f.name, Typo::BODY, shade::TEXT2, Rect::new(x, cy, w - fw - 16.0, LINE), Align::Left, Truncate::Tail);
        ui.p.text_in(&figure, Typo::BODY, shade::TEXT3, Rect::new(x + w - fw, cy, fw, LINE), Align::Right, Truncate::Tail);
        if !f.detail.is_empty() && f.bytes > 0 {
            ui.hit(id(&format!("mole.finding.{}.{}", f.group, f.name)), Rect::new(x, cy, w, LINE), None);
            ui.tip(&f.detail);
        }
        cy += LINE;
    }
    let more = r.findings.len().saturating_sub(MOST);
    if more > 0 || r.list_file.is_some() {
        cy += 4.0;
        let ty = cy + (LINE - line_height(Typo::CAPTION)) / 2.0;
        let mut lx = x;
        if more > 0 {
            lx += ui.p.text(&format!("and {more} more ·"), Typo::CAPTION, shade::TEXT3, lx, ty) + 6.0;
        }
        if let Some(file) = r.list_file.clone() {
            link(ui, &format!("mole.list.{file}"), "Full list", Typo::CAPTION, lx, ty, Some(&fmt::abbreviate_home(&file)), Some(action(move |_| crate::app::reveal_in_finder(&file))));
        }
        cy += LINE;
    }
    cy + 8.0 - y
}

fn apps(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let mut cy = y;
    let list = m.apps.as_deref().unwrap_or_default();
    let title = match &m.apps {
        Some(a) if !a.is_empty() => format!("Uninstall apps · {} · {}", a.len(), fmt::storage(a.iter().map(|x| x.bytes()).sum())),
        _ => "Uninstall apps".to_string(),
    };
    let head = table_head(ui, &title, None, x, cy, w);
    // The filter sits on the heading's line, at its trailing edge, once the list is long.
    if list.len() > FIRST_APPS {
        let fw = 180.0;
        super::request_field(ui, "mole.filter", Rect::new(x + w - fw, cy - 6.0, fw, metrics::CONTROL_HEIGHT));
    }
    cy += head;
    if let Some((_, r)) = &m.removed {
        cy += result_note(ui, "removed", r, x + 30.0, cy, w - 30.0);
    }
    let quiet = |ui: &mut Ui, text: &str, y: f64| {
        ui.p.text_in(text, Typo::BODY, shade::TEXT2, Rect::new(x, y, w, ROW), Align::Left, Truncate::Tail);
        ROW
    };
    let Some(apps) = &m.apps else {
        return cy - y + quiet(ui, if m.loading_apps { "Asking Mole for your apps" } else { "Mole didn't list your apps" }, cy);
    };
    let f = m.filter.to_lowercase();
    let mut shown: Vec<&mole::App> = apps.iter().filter(|a| f.is_empty() || a.name.to_lowercase().contains(&f) || a.bundle_id.as_deref().unwrap_or("").to_lowercase().contains(&f)).collect();
    if shown.is_empty() {
        return cy - y + quiet(ui, if f.is_empty() { "No apps Mole can remove" } else { "No app matches" }, cy);
    }
    shown.sort_by_key(|a| std::cmp::Reverse(a.bytes()));
    let hidden = if f.is_empty() && !m.show_all { shown.len().saturating_sub(FIRST_APPS) } else { 0 };
    for (i, a) in shown.iter().take(shown.len() - hidden).enumerate() {
        if i > 0 {
            cy += 2.0;
        }
        cy += app_row(app, ui, a, x, cy, w);
    }
    if hidden > 0 || (m.show_all && f.is_empty() && shown.len() > FIRST_APPS) {
        cy += 8.0;
        let label = if hidden > 0 { format!("Show all {} apps", shown.len()) } else { "Show fewer".to_string() };
        let ty = cy + (ROW - line_height(Typo::BODY)) / 2.0;
        link(ui, "mole.all", &label, Typo::BODY, x + 30.0, ty, None, Some(action(|app: &mut App| app.store.mole.show_all = !app.store.mole.show_all)));
        cy += ROW;
    }
    cy - y
}

/// An app: its name and bundle identifier, its size; opening to what uninstalling it removes.
fn app_row(app: &App, ui: &mut Ui, a: &mole::App, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let work = Work::Uninstall(a.path.clone());
    let open = m.chosen_app.as_deref() == Some(a.path.as_str());
    let busy = m.running.as_ref() == Some(&work);
    let mid = y + ROW / 2.0;
    let ac = a.clone();
    row_button(ui, &format!("mole.app.{}", a.path), Rect::new(x - 8.0, y, w + 16.0, ROW), metrics::CONTROL_RADIUS, shade::SELECTED, Some(action(move |app: &mut App| choose(app, &ac))));
    ui.tip(&fmt::abbreviate_home(&a.path));
    app_icon(ui, Some(&a.path), x, mid, 20.0);
    let size_x = x + w - ICON + 4.0 - 22.0 - FIGURE_W;
    name_and_aside(ui, &a.name, a.bundle_id.as_deref().unwrap_or(""), x + 30.0, y, size_x - x - 30.0 - 16.0);
    let size = if busy {
        "Uninstalling".to_string()
    } else if a.bytes() > 0 {
        fmt::storage(a.bytes())
    } else {
        a.size.clone().unwrap_or_default()
    };
    ui.p.text_in(&size, Typo::BODY, if busy { shade::TEXT3 } else { shade::TEXT2 }, Rect::new(size_x, y, FIGURE_W, ROW), Align::Right, Truncate::Tail);
    ui.p.symbol(if open { "chevron.down" } else { "chevron.right" }, 9.0, Weight::Semibold, shade::TEXT3, Point::new(size_x + FIGURE_W + 11.0, mid));

    let (ix, iw) = (x + 30.0, size_x + FIGURE_W - x - 30.0);
    let mut cy = y + ROW;
    if busy {
        cy += progress_note(m, ui, ix, cy, iw);
    } else if let Some(r) = m.results.get(&work) {
        cy += result_note(ui, &a.path, r, ix, cy, iw);
    }
    if open && !busy {
        cy += plan(app, ui, a, ix, cy, iw);
    }
    cy - y
}

/// What uninstalling an app takes with it, and the button that does it.
fn plan(app: &App, ui: &mut Ui, a: &mole::App, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let mut cy = y + 4.0;
    let quiet = |ui: &mut Ui, text: &str, cy: f64| {
        ui.p.text_in(text, Typo::BODY, shade::TEXT3, Rect::new(x, cy, w, LINE), Align::Left, Truncate::Tail);
        LINE
    };
    let Some(plan) = m.plans.get(&a.path) else {
        return quiet(ui, &format!("Finding what {} leaves behind", a.name), cy) + 12.0;
    };
    let removed = plan.removed();
    if removed.is_empty() {
        return quiet(ui, "Mole found nothing to remove for this app", cy) + 12.0;
    }
    for item in plan.files.iter().chain(&plan.personal_data) {
        let sw = item.size.as_ref().map_or(0.0, |s| ui.p.text_width(s, Typo::BODY));
        let r = Rect::new(x, cy, w - sw - 16.0, LINE);
        ui.hit(id(&format!("mole.item.{}", item.path)), r, None);
        ui.tip(&if item.selected { item.path.clone() } else { format!("{}\nKept: Mole leaves personal data like this in place", item.path) });
        let ip = item.path.clone();
        ui.menu(action(move |_| {
            let ip = ip.clone();
            crate::app::popup_menu(vec![("Show in Finder".into(), Some(action(move |_| crate::app::reveal_in_finder(&ip))))]);
        }));
        let ink = if item.selected { shade::TEXT2 } else { shade::TEXT3 };
        let name = if item.selected { fmt::abbreviate_home(&item.path) } else { format!("{} (kept)", fmt::abbreviate_home(&item.path)) };
        ui.p.text_in(&name, Typo::BODY, ink, r, Align::Left, Truncate::Middle);
        if let Some(s) = &item.size {
            ui.p.text_in(s, Typo::BODY, shade::TEXT3, Rect::new(x + w - sw, cy, sw, LINE), Align::Right, Truncate::Tail);
        }
        cy += LINE;
    }
    cy += 8.0;
    let count = removed.len();
    let bytes = plan.bytes();
    let items = if count == 1 { "1 item".to_string() } else { format!("{count} items") };
    let bw = pill_width(ui, "Uninstall", true);
    ui.p.text_in(&format!("{items}, {}, go to the Trash", fmt::storage(bytes)), Typo::CAPTION, shade::TEXT3, Rect::new(x, cy, w - bw - 16.0, 24.0), Align::Left, Truncate::Tail);
    let (ac, p) = (a.clone(), path(app).unwrap_or_default());
    pill(ui, &format!("mole.uninstall.{}", a.path), Rect::new(x + w - bw, cy, bw, 24.0), "Uninstall", true, m.running.is_none(), Some(action(move |_| {
        let (ac, p) = (ac.clone(), p.clone());
        let message = format!("Mole moves {} and {items}, {}, to the Trash. If the app is open, it is quit first.", ac.name, fmt::storage(bytes));
        let title = format!("Uninstall {}?", ac.name);
        crate::app::run_free(move || {
            if crate::app::confirm(&title, &message, "Move to Trash", true) {
                crate::app::post(move |app| {
                    app.store.mole.removed = None;
                    let job = Job::uninstall(std::slice::from_ref(&ac), &p);
                    start(app, Work::Uninstall(ac.path.clone()), job);
                });
            }
        });
    })));
    cy += 24.0 + 14.0;
    cy - y
}

/// The header's one button, there only when Mole's own check found a newer release: it
/// updates Mole here, its progress beside it. After an update the version is read again, and
/// with nothing newer the button goes away.
fn update_button(app: &App, ui: &mut Ui, right: f64, y: f64) {
    let m = &app.store.mole;
    let updating = m.running == Some(Work::Update);
    let Some(version) = m.update.clone().filter(|_| m.install.is_some()) else { return };
    let label = if updating { "Updating".to_string() } else { format!("Update to {version}") };
    let bw = pill_width(ui, &label, false);
    let r = Rect::new(right - bw, y, bw, metrics::CONTROL_HEIGHT);
    let click = m.running.is_none().then(|| action(|app: &mut App| {
        if let Some(p) = path(app) {
            start(app, Work::Update, Job::update(&p));
        }
    }));
    pill(ui, "mole.update", r, &label, false, click.is_some(), click);
    ui.tip(&format!("Mole {version} is out. Velm updates it here."));
    // Beside it: what Mole is doing, or why the last try failed.
    let (aside, ink) = if updating {
        (if m.progress.is_empty() { "Starting".to_string() } else { bare(&m.progress) }, shade::TEXT3)
    } else if let Some(res) = m.results.get(&Work::Update).filter(|r| !r.ok) {
        (res.text.clone(), status::SERIOUS)
    } else {
        return;
    };
    let aw = 320.0;
    let ar = Rect::new(r.x - 12.0 - aw, y, aw, metrics::CONTROL_HEIGHT);
    ui.p.text_in(&aside, Typo::BODY, ink, ar, Align::Right, Truncate::Tail);
    if let Some(res) = m.results.get(&Work::Update).filter(|r| !r.ok && !updating) {
        ui.hit(id("mole.update.why"), ar, None);
        ui.tip(&res.tip);
    }
}

/// Mole itself, on one quiet line: its version and its page.
fn footer(ui: &mut Ui, install: &Install, x: f64, y: f64, w: f64) -> f64 {
    let typo = Typo::CAPTION;
    rule(ui, x, y, w);
    let cy = y + 14.0;
    let version = match &install.version {
        Some(v) => format!("Mole {v}"),
        None => "Mole".into(),
    };
    let mut lx = x;
    let vw = ui.p.text(&version, typo, shade::TEXT3, lx, cy);
    ui.hit(id("mole.version"), Rect::new(lx, cy, vw, line_height(typo)), None);
    ui.tip(&install.path);
    lx += vw;
    let sep = |ui: &mut Ui, lx: &mut f64| {
        ui.p.text("·", typo, shade::TEXT3, *lx + 8.0, cy);
        *lx += 8.0 + ui.p.text_width("·", typo) + 8.0;
    };
    sep(ui, &mut lx);
    link(ui, "mole.about", "About Mole", typo, lx, cy, Some(mole::HOMEPAGE), Some(action(|_| crate::app::open_url(mole::HOMEPAGE))));
    14.0 + line_height(typo)
}

/// Before Mole is installed: what it is, and a button that installs it, here.
fn not_installed(app: &App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let m = &app.store.mole;
    let installing = m.running == Some(Work::Install);
    let mut cy = y;
    cy += verdict(ui, "Mole isn't installed", "Velm cleans with Mole, the free, open-source cleaner by tw93", shade::TEXT3, shade::TEXT2, x, cy, w);
    cy += 30.0;
    let ix = x + 22.0;
    let how = if mole::homebrew().is_some() { "Installs with Homebrew" } else { "Installs with Mole's own installer, from GitHub" };
    let label = if installing { "Installing" } else { "Install Mole" };
    let w1 = pill_width(ui, label, false);
    pill(ui, "mole.install", Rect::new(ix, cy, w1, metrics::CONTROL_HEIGHT), label, false, m.running.is_none(), Some(action(|app: &mut App| start(app, Work::Install, Job::install()))));
    ui.tip(how);
    let mut lx = ix + w1 + 16.0;
    let ty = cy + (metrics::CONTROL_HEIGHT - line_height(Typo::BODY)) / 2.0;
    lx += link(ui, "mole.check.install", "Check again", Typo::BODY, lx, ty, None, Some(action(refresh))) + 16.0;
    link(ui, "mole.about", "About Mole", Typo::BODY, lx, ty, Some(mole::HOMEPAGE), Some(action(|_| crate::app::open_url(mole::HOMEPAGE))));
    cy += metrics::CONTROL_HEIGHT + 10.0;
    if installing {
        cy += progress_note(m, ui, ix, cy, w - 22.0);
    } else if let Some(r) = m.results.get(&Work::Install) {
        cy += result_note(ui, "install", r, ix, cy, w - 22.0);
    }
    cy - y
}
