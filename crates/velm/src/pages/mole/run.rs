//! What the page sets going: looking for Mole and reading what depends on it, the dry runs, an
//! app's uninstall plan, and running something with Mole for real, one thing at a time.

use super::{result_of, Probe, Result, Run, Work, HISTORY_FRESH, PROBE_FRESH};
use crate::app::App;
use std::cell::Cell;
use std::time::{Duration, Instant};
use velm_core::mole::{self, Job, Outcome, StopFlag, Task};

pub(super) fn path(app: &App) -> Option<String> {
    app.store.mole.install().map(|i| i.path.clone())
}

pub fn refresh(app: &mut App) {
    refresh_then(app, false);
}

/// Looks for Mole again, then reads what depends on it: the apps, the dry runs when due, and the
/// log of past runs when it is due or `ran` says a job just finished.
fn refresh_then(app: &mut App, ran: bool) {
    // A made-up state stays as it was made.
    if super::fake::on() {
        return;
    }
    let Some(ticket) = app.store.mole.probe.begin_forced_or_due(ran, PROBE_FRESH) else { return };
    let work = || {
        let install = mole::detect();
        let update = install.as_ref().and_then(mole::update_available);
        Probe { install, update }
    };
    crate::app::job_then(work, move |app, probe| {
        let install = probe.install.clone();
        app.store.mole.probe.finish(ticket, probe);
        load_history(app, ran);
        load_apps(app, ran);
        check(app, false);
        if let Some(install) = install {
            check_for_update(install);
        }
    });
}

const UPDATE_CHECK_EVERY: Duration = Duration::from_secs(3600);

/// Has Mole check for a newer release of itself (at most once an hour here, once a day as it counts), then reads
/// the notice it leaves, so the update button appears without Mole being run in Terminal.
fn check_for_update(install: mole::Install) {
    thread_local!(static LAST: Cell<Option<Instant>> = const { Cell::new(None) });
    if LAST.get().is_some_and(|t| t.elapsed() < UPDATE_CHECK_EVERY) {
        return;
    }
    LAST.set(Some(Instant::now()));
    let work = move || {
        mole::check_for_update(&install);
        mole::update_available(&install)
    };
    crate::app::job_then(work, |app, update| {
        if app.store.mole.probe.get().is_some_and(|p| p.update != update) {
            app.store.mole.probe.edit(|p| p.update = update);
        }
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
pub(super) fn check(app: &mut App, force: bool) {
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

fn load_apps(app: &mut App, force: bool) {
    let Some(p) = path(app).or_else(mole::locate) else { return };
    let m = &mut app.store.mole;
    if matches!(m.running(), Some(Work::Uninstall(_))) {
        return;
    }
    let Some(ticket) = m.apps.begin_forced_or_due(force, PROBE_FRESH) else { return };
    crate::app::job_then(move || mole::apps(&p), move |app, apps| {
        let me = crate::app::bundle_identifier();
        let m = &mut app.store.mole;
        match apps {
            // Velm doesn't offer to remove itself.
            Some(a) => {
                let mut apps: Vec<_> = a.into_iter().filter(|x| x.bundle_id != me || me.is_none()).collect();
                // Largest first, parsed once here and not at every draw.
                apps.sort_by_cached_key(|a| std::cmp::Reverse(a.bytes()));
                m.apps.finish(ticket, apps);
            }
            None => m.apps.fail(ticket),
        }
        if let Some(c) = &m.chosen_app && m.apps.get().is_some_and(|a| !a.iter().any(|x| &x.path == c)) {
            m.chosen_app = None;
        }
    });
}

pub(super) fn choose(app: &mut App, a: &mole::App) {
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
pub(super) fn start(app: &mut App, work: Work, job: Job) {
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
pub(super) fn run_job(app: &mut App, t: Task) {
    let Some(p) = path(app).or_else(mole::locate) else { return };
    let m = &app.store.mole;
    if m.busy() {
        return;
    }
    let report = m.dry_runs.report(t);
    let found = report.map_or(0, |r| r.findings.len());
    let Some((title, message, button)) = super::words::ask(t, report) else { return };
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
    let m = &app.store.mole;
    let title = match (t, m.is_running(&Work::Task(t))) {
        (Task::Clean, true) => "Cleaning Mac",
        (Task::Optimize, true) => "Optimizing Mac",
        (Task::Clean, false) => "Clean Mac",
        _ => "Optimize Mac",
    };
    (title.into(), !m.busy())
}
