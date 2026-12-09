//! Quitting, force quitting, suspending and resuming what the pages list: a whole app (every process
//! it is made of) or one process. Quitting acts at once; the rest say in full what they will do
//! and wait for a yes. A quit that hasn't worked after a few seconds offers Force Quit instead.
//! What isn't the person's goes behind macOS's own administrator prompt, never one of Loop's.

use crate::kit::{and_list};
use crate::app::{act as act_now, ask, dispatch_after, post, App, Pending};
use crate::store::Store;
use crate::ui::ctx::{action, Action};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use loop_core::inspector::ProcessAction;
use loop_core::models::{AppGroup, Pid, ProcessSample};
use loop_core::sys::Date;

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
    fn signal(self) -> ProcessAction {
        match self {
            Act::Quit => ProcessAction::Terminate,
            Act::ForceQuit => ProcessAction::Kill,
            Act::Suspend => ProcessAction::Suspend,
            Act::Resume => ProcessAction::Resume,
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
        self.ask(name, message, move || send(self.signal(), &targets))
    }
}

/// How long a quit gets before the button offers Force Quit.
const GRACE: Duration = Duration::from_secs(3);

thread_local! {
    /// What Quit was pressed on, by app id or process number.
    static ASKED: RefCell<HashMap<String, Asked>> = RefCell::new(HashMap::new());
}

/// Whether Quit was pressed on `key` (an app id or a process number) and has had its time, so
/// its button offers Force Quit.
pub fn quit_overdue(key: &str) -> bool {
    ASKED.with(|a| a.borrow().get(key).is_some_and(Asked::overdue))
}

/// What was asked to quit, and when.
struct Asked {
    at: Instant,
    who: Vec<ProcessSample>,
}

impl Asked {
    /// Quit has had its time and something it asked is still running: the same processes, by
    /// start time, as a reused number is not one of them.
    fn overdue(&self) -> bool {
        self.at.elapsed() >= GRACE && self.who.iter().any(still_running)
    }
}

/// What a control needs to know of its target.
struct About<'a> {
    name: &'a str,
    /// Part of macOS.
    is_system: bool,
    /// Not the person's: stopping it takes an administrator.
    restricted: bool,
    suspended: bool,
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

    fn about(&self) -> About<'_> {
        match self {
            Target::App { app, .. } => About { name: &app.name, is_system: app.is_system, restricted: app.is_restricted(), suspended: app.is_suspended },
            Target::Process(p) => About { name: &p.name, is_system: p.is_system, restricted: p.is_restricted, suspended: p.is_suspended },
        }
    }

    fn members(&self) -> &[ProcessSample] {
        match self {
            Target::App { members, .. } => members,
            Target::Process(p) => std::slice::from_ref(p),
        }
    }

    /// What remembers a quit: the app's id, or the process's number.
    pub fn key(&self) -> String {
        match self {
            Target::App { app, .. } => app.id.clone(),
            Target::Process(p) => p.pid.to_string(),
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

/// Quits it at once, or force quits it after asking: behind macOS's password prompt when it isn't
/// the person's. A quit is remembered, and a few seconds on the page offers Force Quit if it
/// hasn't worked.
pub fn quit(target: &Target, force: bool) {
    let About { name, is_system, restricted, .. } = target.about();
    let act = Act::quit(force);
    let request = if restricted { admin_quit(act, name, is_system, target.members()) } else { target.request(act) };
    if force {
        ask(request);
        return;
    }
    act_now(request);
    ASKED.with(|asked| {
        let mut asked = asked.borrow_mut();
        asked.retain(|_, a| a.who.iter().any(still_running));
        asked.insert(target.key(), Asked { at: Instant::now(), who: target.members().to_vec() });
    });
    dispatch_after(GRACE.as_secs_f64(), || post(App::refresh));
}

/// The menu of an app or a process: quitting and force quitting it, suspending it, showing it
/// in Finder, copying what names it. `with_quit`: whether to offer plain Quit, which the open
/// row has a button for.
pub fn menu(target: Target, with_quit: bool) {
    let About { restricted, suspended, .. } = target.about();
    let target = Rc::new(target);
    let entry = |act: Act| -> (String, Option<Action>) {
        let t = target.clone();
        let run = action(move |_: &mut App| match act {
            Act::Quit | Act::ForceQuit => quit(&t, act == Act::ForceQuit),
            Act::Suspend | Act::Resume => ask(t.request(act)),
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
        entries.push(crate::kit::reveal_entry("Show in Finder", &path));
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

/// Loop's own process number, which no control acts on.
fn own_pid() -> Pid {
    std::process::id() as Pid
}

/// Asks to end one process with a quit signal, the way a row's stop button does. `start` is when
/// the process began, when known: if that process has gone by the time the person confirms,
/// nothing is sent, as its number may be someone else's by then.
pub fn ask_to_end(title: String, message: String, confirm: &str, pid: Pid, start: Option<Date>) {
    ask(Pending {
        title,
        message,
        confirm: confirm.into(),
        destructive: true,
        perform: Box::new(move || start.is_some_and(|s| !ProcessAction::is_still_running(pid, s)) || ProcessAction::Terminate.send(pid)),
    });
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

/// The processes the person can signal themselves: theirs, and not Loop.
fn owned(members: &[ProcessSample]) -> Vec<ProcessSample> {
    members.iter().filter(|m| !m.is_restricted && m.pid != own_pid()).cloned().collect()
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
    let named = if outside.len() > 3 { format!("{named} and {} more", outside.len() - 3) } else { and_list(&outside) };
    format!(" That includes processes it started: {named}.")
}

fn left_alone(members: &[ProcessSample]) -> String {
    match members.len() - owned(members).len() {
        0 => String::new(),
        1 => " One more process belongs to macOS or another user, so Loop leaves it alone.".into(),
        n => format!(" {n} more processes belong to macOS or other users, so Loop leaves them alone."),
    }
}

/// An app's dialogs: every process of it the person owns, with what that leaves out.
fn app_request(act: Act, a: &AppGroup, members: &[ProcessSample]) -> Pending {
    let mine = owned(members);
    let n = mine.len();
    let warning = system_warning(&a.name, a.is_system);
    let and_more = || format!("{}{}", also_stops(a, members), left_alone(members));
    match act {
        Act::Quit if a.bundle_path.is_some() => quit_bundled_app(a, members, mine, warning),
        Act::Quit if members.len() > 1 => {
            let them = if n == 1 { "it" } else { "them" };
            let message = format!("{warning}Loop will ask {them} to quit.{}", left_alone(members));
            let title = format!("{n} {} {}", a.name, if n == 1 { "process" } else { "processes" });
            act.ask_to_signal(&title, message, mine)
        }
        Act::Quit => act.ask_to_signal(&a.name, format!("{warning}Loop will ask process {} to quit.", a.leader_pid), mine),
        Act::ForceQuit => {
            let kill = if n > 1 { format!("Loop will stop its {n} processes immediately.") } else { "Loop will stop it immediately.".into() };
            act.ask_to_signal(&a.name, format!("{warning}{kill}{} Any unsaved changes will be lost.", and_more()), mine)
        }
        Act::Suspend => {
            let mut freeze = if n > 1 { format!("Loop will pause its {n} processes until you resume them.") } else { "Loop will pause it until you resume it.".into() };
            if a.bundle_path.is_some() {
                freeze += " Its windows won't respond in the meantime.";
            }
            act.ask_to_signal(&a.name, format!("{warning}{freeze}{}", and_more()), mine)
        }
        Act::Resume => {
            let message = if n > 1 { format!("Its {n} processes will carry on from where they stopped.") } else { "It will carry on from where it stopped.".into() };
            act.ask_to_signal(&a.name, message, mine)
        }
    }
}

/// A real app is asked to quit the way the Dock asks, and resumed first if it is suspended.
fn quit_bundled_app(a: &AppGroup, members: &[ProcessSample], mine: Vec<ProcessSample>, mut message: String) -> Pending {
    if a.is_suspended {
        message += &format!("{} is suspended, so Loop will resume it first to let it quit. ", a.name);
    }
    message += "Loop will ask it to quit as the Dock does, and send a quit signal if that fails. ";
    match a.process_count() {
        0 | 1 => {}
        2 => message += "Both of its processes will quit. ",
        n => message += &format!("All {n} of its processes will quit. "),
    }
    message += "If the app doesn't offer to save your changes, they may be lost.";
    let leader = members.iter().find(|m| m.pid == a.leader_pid).or(members.first()).cloned();
    Act::Quit.ask(&a.name, message, move || {
        let Some(leader) = leader.filter(|l| l.pid != std::process::id().cast_signed() && still_running(l)) else { return true };
        // Resumed first: a suspended app can't answer the request to quit.
        for m in mine.iter().filter(|m| m.is_suspended && still_running(m)) {
            ProcessAction::Resume.send(m.pid);
        }
        objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(leader.pid).is_some_and(|r| r.terminate())
            || ProcessAction::Terminate.send(leader.pid)
    })
}

/// One process's dialogs.
fn process_request(act: Act, p: &ProcessSample) -> Pending {
    let warning = system_warning(&p.name, p.is_system);
    let pid = p.pid;
    let message = match act {
        Act::Quit => format!("{warning}Loop will ask process {pid} to quit."),
        Act::ForceQuit => format!("{warning}Loop will stop process {pid} immediately. Any unsaved changes will be lost."),
        Act::Suspend => format!("{warning}Loop will pause process {pid} until you resume it."),
        Act::Resume => format!("Process {pid} will carry on from where it stopped."),
    };
    act.ask_to_signal(&p.name, message, vec![p.clone()])
}

/// Quits or force quits processes that belong to macOS or another user. macOS asks for an
/// administrator's password first; Loop never sees it.
fn admin_quit(act: Act, name: &str, is_system: bool, members: &[ProcessSample]) -> Pending {
    let targets: Vec<ProcessSample> = members.iter().filter(|m| m.pid > 1 && m.pid != own_pid()).cloned().collect();
    let logs_out = if targets.iter().any(|m| m.name == "WindowServer") {
        "WindowServer draws everything on screen. Stopping it logs you out immediately, and unsaved work in every app will be lost. "
    } else {
        ""
    };
    let signal = act.signal();
    let who = name.to_string();
    let n = targets.len();
    let sends = match (signal == ProcessAction::Kill, n > 1) {
        (true, true) => format!("Loop will stop its {n} processes immediately. "),
        (true, false) => "Loop will stop it immediately. ".to_string(),
        (false, true) => format!("Loop will ask its {n} processes to quit. "),
        (false, false) => "Loop will ask it to quit. ".to_string(),
    };
    let message = format!("{logs_out}{}{sends}macOS will ask for an administrator's password.", system_warning(name, is_system && logs_out.is_empty()));
    let ask = act.ask(name, message, move || {
        let pids: Vec<String> = targets.iter().filter(|p| still_running(p)).map(|p| p.pid.to_string()).collect();
        if pids.is_empty() {
            return true;
        }
        // Numbers only, so nothing in the command comes from outside Loop.
        let name = if signal == ProcessAction::Kill { "KILL" } else { "TERM" };
        let command = format!("/bin/kill -s {name} {} 2>/dev/null; exit 0", pids.join(" "));
        // The prompt belongs to another process, so Loop keeps drawing while it is open.
        crate::app::job(move || {
            if let Err(Some(e)) = crate::shell::as_root(&command) {
                crate::shell::report_failure(format!("macOS didn't let Loop quit {who}. {e}"));
            }
        });
        true
    });
    // Anything that needs an administrator to stop is marked as destructive.
    Pending { destructive: true, ..ask }
}
