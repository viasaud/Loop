//! The Clean Up page: Mole's jobs and its app remover, in the shared kit's cards. Top to bottom:
//!
//! - the title, Mole's version at its right, or the button that updates Mole when its own check
//!   found a newer release;
//! - what the jobs can free: the space each job's dry run found, as one strip in proportion, then
//!   a row a job keyed to it (its figure, and a button that runs it) that opens to what was
//!   found; in the foot, what Mole has freed before and when it last ran;
//! - the apps Mole can remove, largest first, with a filter once the list is long; each opens to
//!   what uninstalling it takes with it, and the button that does it.
//!
//! Without Mole, one card offers to install it. Velm runs Mole's dry runs itself, so every figure
//! is there without asking, and runs the jobs inside its own window: Mole's questions are
//! answered here, and a password, when one is needed, is asked for here.

mod apps;
mod dry_runs;
pub mod fake;
mod jobs;
mod run;
mod words;

pub use run::{menu_title, refresh, run_from_menu};
pub use words::freeable_text;
use words::result_of;

use crate::app::App;
use crate::fetch::Fetch;
use crate::kit::{nothing, page_header, GUTTER, MAX_W};
use crate::pages::page::{Group, Page};
use crate::ui::ctx::{action, id, Ui, lit};
use crate::ui::geom::Rect;
use crate::ui::paint::Align;
use crate::ui::theme::{palette, role, size, text};
use crate::ui::widgets::{button, button_width, write, write_width};
use dry_runs::DryRuns;
use std::collections::{HashMap, HashSet};
use velm_core::link::PageId;
use velm_core::mole::{self, Install, Job, Plan, Session, StopFlag, Task};

/// The page, as the sidebar, the View menu, the store and the sampler see it.
pub const PAGE: Page = Page {
    fake: fake::enable,
    opened: refresh,
    figure: |st| freeable_text(&st.mole),
    fields: &[("mole.filter", "Filter apps", crate::app::SearchField::MoleFilter)],
    ..Page::new(PageId::Mole, "Clean Up", "velm.clean", Group::Tools, render)
};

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

/// How long what looking for Mole found, and the apps it lists, stand before the page looks again.
const PROBE_FRESH: f64 = 600.0;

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

pub fn render(app: &mut App, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    fake::apply(app);
    let app = &*app;
    let m = &app.store.mole;
    let w = w.min(MAX_W);
    let mut cy = y + page_header(ui, PAGE.title, x, y, w, |ui, right, ty| mole_control(app, ui, right, ty)) + GUTTER;
    if m.probe.get().is_none() {
        return cy - y + nothing(ui, "mole.looking", "Looking for Mole", None, x, cy, w);
    }
    if m.install().is_none() {
        return cy - y + install_card(m, ui, x, cy, w);
    }
    cy += jobs::jobs_card(app, ui, x, cy, w) + GUTTER;
    cy += apps::apps_card(app, ui, x, cy, w);
    cy - y
}

/// The title's right: the button that updates Mole when there is a newer release, and beside it
/// Mole's version, what the update is doing, or why it failed.
fn mole_control(app: &App, ui: &mut Ui, right: f64, y: f64) {
    let m = &app.store.mole;
    let Some(install) = m.install() else { return };
    let updating = m.is_running(&Work::Update);
    let mut edge = right;
    if let Some(next) = m.probe.get().and_then(|p| p.update.as_deref()) {
        let label = if updating { "Updating".to_string() } else { format!("Update to {next}") };
        let bw = button_width(ui, &label);
        let click = (!m.busy()).then(|| action(|app: &mut App| {
            if let Some(p) = run::path(app) {
                run::start(app, Work::Update, Job::update(&p));
            }
        }));
        button(ui, "mole.update", Rect::new(edge - bw, y, bw, size::SMALL), &label, click.is_some(), click);
        ui.tip(&format!("Mole {next} is available. Velm installs it here."));
        edge -= bw + size::GAP_HALF;
    }
    let failed = m.results.get(&Work::Update).filter(|r| !r.ok && !updating);
    let version = install.version.as_ref().map_or_else(|| "Mole".into(), |v| format!("Mole {v}"));
    let (words, style, tip) = match (updating, failed) {
        (true, _) => (words::bare(m.progress()), text::MUTED, None),
        (false, Some(r)) => (r.text.clone(), text::MUTED.ink(role::ERROR), Some(r.tip.clone())),
        _ => (version, text::MUTED, Some(format!("Installed at {}. Click to open Mole's page on GitHub.", fmt_path(&install.path)))),
    };
    let room = (edge - (right - 360.0)).max(0.0);
    let ww = write_width(ui, style, &words).min(room);
    let r = Rect::new(edge - ww, y, ww, size::SMALL);
    // Mole's version opens its page; what an update says only explains itself.
    let click = (!updating && failed.is_none()).then(|| action(|_| crate::app::open_url(mole::HOMEPAGE)));
    let (hover, _) = ui.hit(id("mole.version"), r, click.clone());
    if let Some(t) = &tip {
        ui.tip(t);
    }
    let style = if click.is_some() { style.ink(palette::GRAY_9.mix(palette::GRAY_10, lit(hover))) } else { style };
    write(ui, crate::kit::fitted(ui, style, &words, room), &words, r, Align::Right);
}

fn fmt_path(p: &str) -> String {
    velm_core::format::abbreviate_home(p)
}

/// Before Mole is installed: one card that says so, with the button that installs it here, then
/// what the installer is doing or why it failed.
fn install_card(m: &MoleModel, ui: &mut Ui, x: f64, y: f64, w: f64) -> f64 {
    let installing = m.is_running(&Work::Install);
    let words = match m.results.get(&Work::Install).filter(|r| !r.ok) {
        _ if installing => words::bare(m.progress()),
        Some(r) => r.text.clone(),
        None => "Mole isn't installed".into(),
    };
    let label = if m.results.contains_key(&Work::Install) { "Try Again" } else { "Install Mole" };
    let click = (!m.busy()).then(|| (label, action(|app: &mut App| run::start(app, Work::Install, Job::install()))));
    let shown = click.is_some();
    let h = nothing(ui, "mole.install", &words, click, x, y, w);
    if shown {
        let how = if mole::homebrew().is_some() { "with Homebrew" } else { "with Mole's installer from GitHub" };
        ui.tip(&format!("Mole is a free, open-source cleaner by tw93. Velm installs it {how}."));
    }
    h
}
