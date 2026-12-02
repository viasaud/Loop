//! Quitting, force quitting, suspending and resuming what Apps lists: a whole app (every process
//! it is made of) or one process. Each action says in full what it will do before it is taken.
//! What isn't the person's goes behind macOS's own administrator prompt, never one of Velm's
//! (P2 in `Docs/DECISIONS.md`).

use crate::app::{ask, App, Pending};
use crate::pages::text::plural;
use crate::store::Store;
use crate::ui::ctx::{action, Action};
use std::rc::Rc;
use velm_core::inspector::ProcessAction;
use velm_core::models::{AppGroup, Pid, ProcessSample};

/// Something done to a process, and how its dialog names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Quit,
    ForceQuit,
    Suspend,
    Resume,
}

impl Act {
    fn quit(force: bool) -> Act {
        if force { Act::ForceQuit } else { Act::Quit }
    }
    /// The dialog's title starts with this; the confirming button says it in title case.
    fn verb(self) -> (&'static str, &'static str) {
        match self {
            Act::Quit => ("Quit", "Quit"),
            Act::ForceQuit => ("Force quit", "Force Quit"),
            Act::Suspend => ("Suspend", "Suspend"),
            Act::Resume => ("Resume", "Resume"),
        }
    }
    fn signal(self) -> (ProcessAction, &'static str) {
        match self {
            Act::Quit => (ProcessAction::Terminate, "SIGTERM"),
            Act::ForceQuit => (ProcessAction::Kill, "SIGKILL"),
            Act::Suspend => (ProcessAction::Suspend, "SIGSTOP"),
            Act::Resume => (ProcessAction::Resume, "SIGCONT"),
        }
    }
    /// A dialog for this act, titled "<verb> <name>?". Only force quitting is marked as
    /// destructive: nothing else loses work.
    fn ask(self, name: &str, message: String, perform: impl FnOnce() -> bool + 'static) -> Pending {
        let (verb, button) = self.verb();
        Pending { title: format!("{verb} {name}?"), message, confirm: button.into(), destructive: self == Act::ForceQuit, perform: Box::new(perform) }
    }
    /// The same, performed by sending this act's signal to each of `targets` still running.
    fn ask_to_signal(self, name: &str, message: String, targets: Vec<ProcessSample>) -> Pending {
        self.ask(name, message, move || send(self.signal().0, &targets))
    }
}

/// What a control acts on.
#[derive(Clone)]
pub enum Target {
    /// An app, with the processes it is made of at the moment it was chosen.
    App { app: AppGroup, members: Vec<ProcessSample> },
    Process(ProcessSample),
}

impl Target {
    pub fn app(store: &Store, a: &AppGroup) -> Target {
        Target::App { app: a.clone(), members: store.processes_in(a).into_iter().cloned().collect() }
    }

    /// Its name, whether it is part of macOS, whether it isn't the person's (stopping it takes
    /// an administrator), and whether it is suspended.
    fn about(&self) -> (&str, bool, bool, bool) {
        match self {
            Target::App { app, .. } => (&app.name, app.is_system, app.is_restricted(), app.is_suspended),
            Target::Process(p) => (&p.name, p.is_system, p.is_restricted, p.is_suspended),
        }
    }

    fn members(&self) -> &[ProcessSample] {
        match self {
            Target::App { members, .. } => members,
            Target::Process(p) => std::slice::from_ref(p),
        }
    }

    /// The menu's label for an act.
    fn label(&self, act: Act) -> String {
        match (self, act) {
            (Target::App { app, .. }, Act::Quit) => format!("Quit {}", app.name),
            (Target::Process(_), Act::Quit) => "Quit Process".into(),
            (Target::Process(_), Act::ForceQuit) => "Force Quit Process".into(),
            _ => act.verb().1.into(),
        }
    }

    /// Asking to do `act`, when it is the person's to do.
    fn request(&self, act: Act) -> Pending {
        match self {
            Target::App { app, members } => app_request(act, app, members),
            Target::Process(p) => process_request(act, p),
        }
    }
}

/// Quits or force quits it, after asking: behind macOS's password prompt when it isn't the
/// person's.
pub fn quit(target: &Target, force: bool) {
    let (name, is_system, restricted, _) = target.about();
    let act = Act::quit(force);
    ask(if restricted { admin_quit(act, name, is_system, target.members()) } else { target.request(act) });
}

/// The menu of an app or a process: quitting and force quitting it, suspending it, showing it
/// in Finder, copying what names it. `with_quit`: whether to offer plain Quit, which the open
/// row has a button for.
pub fn menu(target: Target, with_quit: bool) {
    let (_, _, restricted, suspended) = target.about();
    let target = Rc::new(target);
    let entry = |act: Act| -> (String, Option<Action>) {
        let t = target.clone();
        let run = action(move |_: &mut App| match act {
            Act::Quit | Act::ForceQuit => quit(&t, act == Act::ForceQuit),
            _ => ask(t.request(act)),
        });
        (target.label(act), Some(run))
    };
    let separator = || (String::new(), None);
    let mut entries = Vec::new();
    if with_quit {
        entries.push(entry(Act::Quit));
    }
    entries.push(entry(Act::ForceQuit));
    if !restricted {
        entries.extend([separator(), entry(if suspended { Act::Resume } else { Act::Suspend })]);
    }
    entries.push(separator());
    let (path, copy, value) = match &*target {
        Target::App { app, .. } => (app.bundle_path.clone(), "Copy Name", app.name.clone()),
        Target::Process(p) => (Some(p.path.clone()), "Copy PID", p.pid.to_string()),
    };
    if let Some(path) = path {
        entries.push(("Show in Finder".into(), Some(action(move |_: &mut App| crate::app::reveal_in_finder(&path)))));
    }
    entries.push((copy.into(), Some(action(move |_: &mut App| crate::app::copy_to_clipboard(&value)))));
    crate::app::popup_menu(entries);
}

/// Said before stopping anything macOS itself runs.
fn system_warning(name: &str, is_system: bool) -> String {
    if is_system { format!("{name} is part of macOS. Stopping it can log you out or restart parts of the system. ") } else { String::new() }
}

fn still_running(p: &ProcessSample) -> bool {
    ProcessAction::is_still_running(p.pid, p.start_time)
}

/// Sends a signal to each process that is still the one meant.
fn send(action: ProcessAction, processes: &[ProcessSample]) -> bool {
    let current: Vec<&ProcessSample> = processes.iter().filter(|p| still_running(p)).collect();
    if current.is_empty() {
        return true;
    }
    let mut ok = false;
    for p in current {
        ok = action.send(p.pid) || ok;
        // A suspended process cannot act on a request to quit until it runs again.
        if action == ProcessAction::Terminate && p.is_suspended {
            ProcessAction::Resume.send(p.pid);
        }
    }
    ok
}

/// The processes the person can signal themselves: theirs, and not Velm.
fn owned(members: &[ProcessSample]) -> Vec<ProcessSample> {
    let me = std::process::id() as Pid;
    members.iter().filter(|m| !m.is_restricted && m.pid != me).cloned().collect()
}

/// Things an app started that are not part of it: stopping the group stops these too.
fn also_stops(a: &AppGroup, members: &[ProcessSample]) -> String {
    let Some(bundle) = &a.bundle_path else { return String::new() };
    let inside = format!("{bundle}/");
    let mut outside: Vec<String> = owned(members).into_iter().filter(|m| !m.path.starts_with(&inside)).map(|m| m.name).collect();
    outside.sort();
    outside.dedup();
    if outside.is_empty() {
        return String::new();
    }
    let named = outside[..outside.len().min(3)].join(", ");
    let more = if outside.len() > 3 { format!(" and {} more.", outside.len() - 3) } else { ".".into() };
    format!(" This includes what it started: {named}{more}")
}

fn left_alone(members: &[ProcessSample]) -> String {
    match members.len() - owned(members).len() {
        0 => String::new(),
        1 => " 1 belongs to macOS or another user and is left alone.".into(),
        n => format!(" {n} belong to macOS or another user and are left alone."),
    }
}

/// An app's dialogs: every process of it the person owns, with what that leaves out.
fn app_request(act: Act, a: &AppGroup, members: &[ProcessSample]) -> Pending {
    let mine = owned(members);
    let n = mine.len();
    let warning = system_warning(&a.name, a.is_system);
    let and_more = || format!("{}{}", also_stops(a, members), left_alone(members));
    // "it stops" for one process, "they stop" for more.
    let (they, s) = if n == 1 { ("it", "s") } else { ("they", "") };
    match act {
        Act::Quit if a.bundle_path.is_some() => quit_bundled_app(a, members, mine, warning),
        Act::Quit if members.len() > 1 => {
            let yours = if n == 1 { "the one".to_string() } else { format!("the {n}") };
            let message = format!("{warning}Sends SIGTERM to {yours} you own.{}", left_alone(members));
            let title = format!("{n} {} process{}", a.name, if n == 1 { "" } else { "es" });
            act.ask_to_signal(&title, message, mine)
        }
        Act::Quit => act.ask_to_signal(&a.name, format!("{warning}Sends SIGTERM to PID {}.", a.leader_pid), mine),
        Act::ForceQuit => {
            let kill = if n > 1 { format!("Sends SIGKILL to {n} processes: they stop immediately.") } else { "Sends SIGKILL: it stops immediately.".into() };
            act.ask_to_signal(&a.name, format!("{warning}{kill}{} Anything unsaved is lost.", and_more()), mine)
        }
        Act::Suspend => {
            let freeze = if a.bundle_path.is_some() {
                format!("Sends SIGSTOP to its {}: {they} stop{s} running until SIGCONT. Its windows won't respond meanwhile.", plural(n, "process"))
            } else if n > 1 {
                format!("Sends SIGSTOP to its {n} processes: they stop running until SIGCONT.")
            } else {
                "Sends SIGSTOP: the process stops running until SIGCONT.".into()
            };
            act.ask_to_signal(&a.name, format!("{warning}{freeze}{}", and_more()), mine)
        }
        Act::Resume => act.ask_to_signal(&a.name, format!("Sends SIGCONT to {}: {they} continue{s} where {they} stopped.", plural(n, "process")), mine),
    }
}

/// A real app is asked to quit the way the Dock asks, and resumed first if it is suspended.
fn quit_bundled_app(a: &AppGroup, members: &[ProcessSample], mine: Vec<ProcessSample>, mut message: String) -> Pending {
    if a.is_suspended {
        message += &format!("{} is suspended. Velm resumes it so it can quit. ", a.name);
    }
    if a.process_count() > 1 {
        message += &format!("Its {} processes will close. ", a.process_count());
    }
    message += "Velm sends it a quit request, as the Dock's Quit does (SIGTERM if that fails). Unsaved changes may be lost if the app doesn't ask to save them.";
    let leader = members.iter().find(|m| m.pid == a.leader_pid).or(members.first()).cloned();
    Act::Quit.ask(&a.name, message, move || {
        let Some(leader) = leader.filter(still_running) else { return true };
        let asked = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(leader.pid).is_some_and(|r| r.terminate())
            || ProcessAction::Terminate.send(leader.pid);
        for m in mine.iter().filter(|m| m.is_suspended && still_running(m)) {
            ProcessAction::Resume.send(m.pid);
        }
        asked
    })
}

/// One process's dialogs.
fn process_request(act: Act, p: &ProcessSample) -> Pending {
    let warning = system_warning(&p.name, p.is_system);
    let (signal, pid) = (act.signal().1, p.pid);
    let message = match act {
        Act::Quit => format!("{warning}Sends {signal} to PID {pid}."),
        Act::ForceQuit => format!("{warning}Sends {signal} to PID {pid}: it stops immediately. Anything unsaved is lost."),
        Act::Suspend => format!("{warning}Sends {signal} to PID {pid}: it stops running until SIGCONT."),
        Act::Resume => format!("Sends {signal} to PID {pid}."),
    };
    act.ask_to_signal(&p.name, message, vec![p.clone()])
}

/// Quits or force quits processes that belong to macOS or another user. macOS asks for an
/// administrator's password first; Velm never sees it.
fn admin_quit(act: Act, name: &str, is_system: bool, members: &[ProcessSample]) -> Pending {
    let me = std::process::id() as Pid;
    let targets: Vec<ProcessSample> = members.iter().filter(|m| m.pid > 1 && m.pid != me).cloned().collect();
    let logs_out = if targets.iter().any(|m| m.name == "WindowServer") {
        "WindowServer draws everything on screen: stopping it logs you out at once, and every app's unsaved work is lost. "
    } else {
        ""
    };
    let (signal, flag) = act.signal();
    let sends = if targets.len() > 1 { format!("Sends {flag} to its {} processes. ", targets.len()) } else { format!("Sends {flag}. ") };
    let message = format!("{logs_out}{}{sends}macOS will ask for an administrator's password.", system_warning(name, is_system && logs_out.is_empty()));
    let ask = act.ask(name, message, move || {
        let pids: Vec<String> = targets.iter().filter(|p| still_running(p)).map(|p| p.pid.to_string()).collect();
        if pids.is_empty() {
            return true;
        }
        // Numbers only, so nothing in the command comes from outside Velm.
        let name = if signal == ProcessAction::Kill { "KILL" } else { "TERM" };
        let command = format!("/bin/kill -s {name} {} 2>/dev/null; exit 0", pids.join(" "));
        // The prompt belongs to another process, so Velm keeps drawing while it is open.
        crate::app::job(move || {
            if let Err(Some(e)) = crate::shell::as_root(&command) {
                crate::shell::report_failure(format!("macOS didn't allow it. {e}"));
            }
        });
        true
    });
    // Anything that needs an administrator to stop is marked as destructive.
    Pending { destructive: true, ..ask }
}
