//! Development aid, debug builds only: the Clean Up page in states that can't be shown on demand
//! (and never by running a clean), so its layout can be checked. Nothing here runs Mole.
//! `--snapshot <folder> --only mole --mole-case <case>`, where case is one of:
//!
//! - `looking`: Velm hasn't found Mole yet; `missing`: Mole isn't installed; `installing`, and
//!   `install-failed`;
//! - `scanning`: the dry runs half answered; `results`: every one answered, Clean and an app
//!   opened; `nothing`: nothing to clean, no apps, no history;
//! - `update`: a newer Mole is out; `updating`; `update-failed`;
//! - `running`: Clean running; `done`: Clean and an uninstall went well; `failed`: Clean failed;
//! - `long`: long names and paths; `filter` and `nomatch`: a filter with and without matches;
//!   `listing`: the apps still being listed; `all`: every app shown.

use super::{DryRuns, MoleModel, Probe, Result, Run, Work};
use crate::app::App;
use std::sync::Mutex;
use velm_core::mole::{App as MoleApp, Finding, Install, Plan, PlanItem, Report, Session, StopFlag, Task};

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *CASE.lock().unwrap() = Some(name.to_string());
}

fn case() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    CASE.lock().unwrap().clone()
}

/// Whether the page shows a made-up state, so nothing real is read over it.
pub fn on() -> bool {
    case().is_some()
}

/// Puts the case's made-up state in place of what was read.
pub fn apply(app: &mut App) {
    let Some(name) = case() else { return };
    app.store.mole = model(&name);
    if let Some(f) = app.fields.get("mole.filter") {
        f.setStringValue(&objc2_foundation::NSString::from_str(&app.store.mole.filter));
    }
}

const MB: u64 = 1_000_000;

fn found(group: &str, name: &str, detail: &str, bytes: u64) -> Finding {
    Finding { group: group.into(), name: name.into(), detail: detail.into(), bytes }
}

fn report(t: Task, long: bool) -> Report {
    let f = found;
    match t {
        Task::Clean => {
            let mut findings = vec![
                f("App caches", "Xcode DerivedData", "1,204 items", 1_210 * MB),
                f("App caches", "Spotify cache", "88 items", 412 * MB),
                f("Browsers", "Safari cache", "", 312 * MB),
                f("Browsers", "Chrome cache", "", 520 * MB),
                f("Developer tools", "npm cache", "", 410 * MB),
                f("Developer tools", "Homebrew downloads", "", 260 * MB),
                f("Logs", "System and app logs", "", 48 * MB),
                f("Trash", "Trash", "37 items", 90 * MB),
            ];
            if long {
                findings[0].name = "com.apple.dt.Xcode DerivedData for every project built since the last clean of this Mac".into();
            }
            Report { summary: "3.26GB · 1,329 items".into(), bytes: findings.iter().map(|f| f.bytes).sum(), findings, list_file: Some("/Users/me/Library/Logs/mole/clean-list.txt".into()), ..Default::default() }
        }
        Task::Optimize => Report { summary: "Would apply 4 optimizations".into(), changes: 4, findings: vec![f("", "Rebuild Launch Services", "", 0), f("", "Refresh DNS cache", "", 0), f("", "Repair preferences", "", 0), f("", "Reindex Spotlight", "", 0)], ..Default::default() },
        Task::Purge => Report { summary: "1.6GB · 3 folders".into(), bytes: 1_600 * MB, findings: vec![f("", "~/Code/site/node_modules", "", 940 * MB), f("", "~/Code/app/target", "", 520 * MB), f("", "~/Code/old/build", "", 140 * MB)], ..Default::default() },
        Task::Installer => Report { summary: "2 installers · 1.1GB".into(), bytes: 1_100 * MB, findings: vec![f("", "Xcode_27.xip", "", 900 * MB), f("", "Figma.dmg", "", 200 * MB)], ..Default::default() },
        Task::Slim => Report { summary: "3 apps · 420MB".into(), bytes: 420 * MB, findings: vec![f("", "Zoom", "", 210 * MB), f("", "Slack", "", 130 * MB), f("", "Docker", "", 80 * MB)], ..Default::default() },
    }
}

fn app(name: &str, id: &str, size: &str) -> MoleApp {
    MoleApp { name: name.into(), bundle_id: Some(id.into()), uninstall_name: name.into(), path: format!("/Applications/{name}.app"), size: Some(size.into()) }
}

fn apps(long: bool) -> Vec<MoleApp> {
    let mut a = vec![
        app("Xcode", "com.apple.dt.Xcode", "4.2GB"),
        app("Claude", "com.anthropic.claudefordesktop", "703MB"),
        app("Aside", "at.studio.AsideBrowser", "661MB"),
        app("Docker", "com.docker.docker", "1.9GB"),
        app("Scape", "com.todesktop.scape", "493MB"),
        app("Prime Video", "com.amazon.aiv.AIVApp", "448MB"),
        app("Ardia", "com.ardia.browser", "424MB"),
        app("Helium", "net.imput.helium", "256MB"),
        app("Zoom", "us.zoom.xos", "210MB"),
        app("Slack", "com.tinyspeck.slackmacgap", "180MB"),
        app("Figma", "com.figma.Desktop", "160MB"),
    ];
    if long {
        a[1].name = "Microsoft Remote Desktop Connection Client for Mac".into();
        a[1].path = "/Applications/Microsoft Remote Desktop Connection Client for Mac.app".into();
    }
    a
}

fn plan(long: bool) -> Plan {
    let item = |p: &str, s: &str, selected: bool| PlanItem { path: p.into(), size: Some(s.into()), selected };
    let mut files = vec![
        item("/Applications/Xcode.app", "4.2GB", true),
        item("/Users/me/Library/Developer/Xcode/DerivedData", "1.2GB", true),
        item("/Users/me/Library/Caches/com.apple.dt.Xcode", "310MB", true),
        item("/Users/me/Library/Preferences/com.apple.dt.Xcode.plist", "24KB", true),
    ];
    if long {
        files[2].path = "/Users/me/Library/Containers/com.apple.dt.Xcode.SourceEditor.Extension/Data/Library/Caches/com.apple.dt.Xcode/Previews/Simulator Devices".into();
    }
    Plan { files, personal_data: vec![item("/Users/me/Library/Developer/CoreSimulator/Devices", "8.4GB", false)] }
}

fn history() -> Vec<Session> {
    let s = |at: &str, size: &str| Session { command: "clean".into(), started_at: at.into(), items: 120, size: size.into(), failed_tasks: None };
    vec![s("2026-12-01T20:52:11", "1.2GB"), s("2026-11-20T09:14:02", "2.4GB"), s("2026-11-02T18:30:45", "640MB")]
}

fn result(ok: bool, text: &str, tip: &str) -> Result {
    Result { ok, text: text.into(), tip: tip.into() }
}

fn model(case: &str) -> MoleModel {
    let mut m = MoleModel::default();
    let long = case == "long";
    if case == "looking" {
        return m;
    }
    let install = Install { path: "/opt/homebrew/bin/mo".into(), version: Some("1.75.0".into()) };
    let update = matches!(case, "update" | "updating" | "update-failed").then(|| "1.76.0".to_string());
    let missing = matches!(case, "missing" | "installing" | "install-failed");
    m.probe.replace(Probe { install: (!missing).then_some(install), update });
    match case {
        "installing" => m.run = Some(Run { work: Work::Install, line: "Downloading Mole".into(), stop: StopFlag::default() }),
        "install-failed" => {
            m.results.insert(Work::Install, result(false, "Homebrew couldn't download Mole", "curl: (6) Could not resolve host"));
        }
        _ => {}
    }
    if missing {
        return m;
    }
    let mut dry = DryRuns::default();
    dry.begin(&Task::ALL);
    let nothing = case == "nothing";
    for t in [Task::Purge, Task::Installer, Task::Optimize, Task::Slim, Task::Clean] {
        if case == "scanning" && matches!(t, Task::Slim | Task::Clean) {
            continue;
        }
        dry.answer(t, Some(if nothing { Report { summary: "Nothing to clean".into(), ..Default::default() } } else { report(t, long) }));
    }
    m.dry_runs = dry;
    m.history.replace(if nothing { Vec::new() } else { history() });
    if case == "listing" {
        let _ = m.apps.begin();
    } else {
        m.apps.replace(if nothing { Vec::new() } else { apps(long) });
    }
    let xcode = "/Applications/Xcode.app".to_string();
    match case {
        "results" | "long" => {
            m.open.insert(Task::Clean);
            m.chosen_app = Some(xcode.clone());
            m.plans.entry(xcode).or_default().replace(plan(long));
        }
        "updating" => m.run = Some(Run { work: Work::Update, line: "Downloading Mole 1.76.0".into(), stop: StopFlag::default() }),
        "update-failed" => {
            m.results.insert(Work::Update, result(false, "Couldn't update", "Error: Permission denied"));
        }
        "running" => m.run = Some(Run { work: Work::Task(Task::Clean), line: "Cleaning browser caches".into(), stop: StopFlag::default() }),
        "done" => {
            m.results.insert(Work::Task(Task::Clean), result(true, "Freed 3.3 GB", "Removed: 3.26GB · 1,329 items\nFree space: 782.55GB (+3.3GB)"));
            m.removed = Some(("Figma".into(), result(true, "Figma was moved to the Trash", "")));
        }
        "failed" => {
            m.results.insert(Work::Task(Task::Clean), result(false, "Cancelled because no password was entered", "Mole asked for an administrator password"));
            m.results.insert(Work::Task(Task::Optimize), result(false, "Mole took too long and was stopped", ""));
        }
        "filter" => m.filter = "com.".into(),
        "nomatch" => m.filter = "zzz".into(),
        "all" => m.show_all = true,
        _ => {}
    }
    m
}
