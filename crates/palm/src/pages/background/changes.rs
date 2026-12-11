//! What the page's switches and Remove buttons do: a login item taken out of the list or put
//! back through System Events, a launchd job switched with `launchctl`, a property list moved to
//! the Trash. Anything that needs an administrator's password says so on its control first.

use crate::app::{ask, App, Pending};
use crate::shell;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use palm_core::background::{self as bg, BackgroundItem, ItemKind, ItemState};

/// Opens Login Items & Extensions in System Settings.
pub fn open_settings() {
    crate::app::open_url("x-apple.systempreferences:com.apple.LoginItems-Settings.extension");
}

/// Opens Full Disk Access in System Settings, where Palm is allowed to read macOS's list.
pub fn open_full_disk_access() {
    crate::app::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
}

// MARK: Login items Palm turned off

/// A login item Palm took out of the list, kept so it can be put back. macOS has no "off" for a
/// login item, only in or out; this is Palm's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct TurnedOff {
    name: String,
    path: String,
}

const TURNED_OFF_KEY: &str = "loginItemsTurnedOff";

fn turned_off() -> Vec<TurnedOff> {
    crate::settings::get_string(TURNED_OFF_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn set_turned_off(list: &[TurnedOff]) {
    crate::settings::set_string(TURNED_OFF_KEY, &serde_json::to_string(list).unwrap_or_else(|_| "[]".into()));
}

/// Keeps the list of login items Palm turned off: `Some(name)` notes the item at `path` as
/// turned off under that name, `None` forgets it.
fn note_off(path: &str, off_as: Option<&str>) {
    let mut list = turned_off();
    list.retain(|t| t.path != path && std::path::Path::new(&t.path).exists());
    list.extend(off_as.map(|name| TurnedOff { name: name.into(), path: path.into() }));
    set_turned_off(&list);
}

/// A change under way to an item, and which way it goes. The store keeps one per item until
/// macOS's list has been read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    TurningOn,
    TurningOff,
    /// Being removed: it ends off.
    Removing,
}

impl Change {
    fn turning(on: bool) -> Change {
        if on { Change::TurningOn } else { Change::TurningOff }
    }
    /// The state it is headed for.
    pub fn on(self) -> bool {
        self == Change::TurningOn
    }
}

/// macOS's list, with the login items Palm turned off put back in as turned off. One that is a
/// login item again (put back in System Settings, say) is just itself. Checks each one's
/// signature, so it runs where the list is read, off the main thread.
pub fn with_turned_off(mut items: Vec<BackgroundItem>) -> Vec<BackgroundItem> {
    let present: HashSet<String> = items.iter().filter(|i| i.kind == ItemKind::LoginItem).filter_map(|i| i.url.clone()).collect();
    for t in turned_off() {
        if present.contains(&t.path) || !std::path::Path::new(&t.path).exists() {
            continue;
        }
        let mut item = BackgroundItem::new(&format!("palm.off.{}", t.path), &t.name, ItemKind::LoginItem, ItemState::Disabled);
        item.url = Some(t.path);
        items.push(bg::resolve(item));
    }
    items
}

/// What an item's switch does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    /// A login item, in or out of the list through System Events.
    LoginItem,
    /// A launchd job, through `launchctl`.
    Launchd,
    /// Only System Settings can change it: the switch opens it.
    Settings,
}

/// What removing an item does, if anything can.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Removal {
    /// Out of the login items for good.
    LoginItem,
    /// Stopped, and its property list moved to the Trash.
    PropertyList,
}

// MARK: Changes

/// Commands run as root, behind macOS's password prompt. The first command must succeed; the
/// rest are tried after it.
fn as_admin(commands: &[Vec<String>]) -> Result<(), Option<String>> {
    let Some((first, others)) = commands.split_first() else { return Ok(()) };
    let rest: String = others.iter().map(|c| format!(" && ({} || true)", shell::line(c))).collect();
    shell::as_root(&(shell::line(first) + &rest))
}

/// After a change: macOS's list read afresh, and the row let go.
fn finish(id: String, failure: Option<String>) {
    bg::invalidate();
    let items = with_turned_off(bg::read());
    let complete = bg::can_read_store();
    crate::app::post_send(move |app| {
        // Replaces the list outright: a read that began before the change would undo it.
        app.store.background.items.replace(items);
        app.store.background.complete = complete;
        app.store.background.busy.remove(&id);
        app.refresh();
    });
    if let Some(f) = failure {
        shell::report_failure(f);
    }
}

/// Shows an item as changing until macOS's list has been read again.
fn mark_busy(app: &mut App, id: &str, change: Change) {
    app.store.background.busy.insert(id.to_string(), change);
}

/// Turns an item off or on. A launchd job is switched with `launchctl` (a daemon's behind
/// macOS's password prompt); a login item is taken out of the list or put back through System
/// Events, which macOS asks permission for the first time.
pub fn set_on(app: &mut App, item: &BackgroundItem, title: &str, on: bool) {
    // A made-up item stands for nothing on this Mac.
    if super::fake::active() || app.store.background.busy.contains_key(&item.id) {
        return;
    }
    mark_busy(app, &item.id, Change::turning(on));
    let (item, title) = (item.clone(), title.to_string());
    let uid = palm_core::sys::user_id();
    crate::app::job(move || {
        let failure = if item.kind == ItemKind::LoginItem {
            let path = item.url.clone().unwrap_or_default();
            let r = if on { add_login_item(&path) } else { remove_login_item(&path, &title) };
            match r {
                Ok(()) if on => note_off(&path, None),
                Ok(()) => note_off(&path, Some(&title)),
                Err(_) => {}
            }
            r.err().flatten()
        } else {
            match bg::switch_commands(&item, on, uid) {
                Some(cmds) if bg::needs_admin(&item, false) => as_admin(&cmds).err().flatten(),
                Some(cmds) => {
                    let ok = cmds.iter().all(|c| shell::run(c));
                    (!ok).then(|| format!("Couldn't turn {title} {}.", if on { "on" } else { "off" }))
                }
                None => Some(format!("{title} can only be changed in System Settings.")),
            }
        };
        finish(item.id, failure);
    });
}

/// Puts an app back in the login items.
fn add_login_item(path: &str) -> Result<(), Option<String>> {
    let p = shell::applescript_text(path);
    shell::osascript(&format!("tell application \"System Events\" to make login item at end with properties {{path:\"{p}\", hidden:false}}")).map(|_| ())
}

/// Takes an app out of the login items, found by where it is or, failing that, by name. Some
/// apps keep their login item to themselves; for those, System Settings opens instead.
fn remove_login_item(path: &str, name: &str) -> Result<(), Option<String>> {
    let (p, n) = (shell::applescript_text(path), shell::applescript_text(name));
    let script = format!(
        "tell application \"System Events\"
            if (count of (every login item whose path is \"{p}\" or path is \"{p}/\")) > 0 then
                delete (every login item whose path is \"{p}\" or path is \"{p}/\")
                return \"ok\"
            end if
            if (count of (every login item whose name is \"{n}\")) > 0 then
                delete (every login item whose name is \"{n}\")
                return \"ok\"
            end if
            return \"missing\"
        end tell"
    );
    match shell::osascript(&script) {
        Ok(answer) if answer == "ok" => Ok(()),
        Ok(_) => {
            crate::app::post_send(|_| open_settings());
            Err(Some(format!("{name} manages its own login item, so only System Settings can change it. Login Items & Extensions is now open: turn it off there.")))
        }
        Err(Some(e)) if e.contains("-1743") => Err(Some("Palm needs permission to control System Events. Allow it in System Settings › Privacy & Security › Automation, then try again.".into())),
        Err(e) => Err(e),
    }
}

/// Asks before removing: a login item leaves the list for good; a launch item stops and its
/// property list goes to the Trash, from where it can be put back.
pub fn confirm_remove(item: &BackgroundItem, title: &str, removal: Removal) {
    if super::fake::active() {
        return;
    }
    let admin = removal == Removal::PropertyList && bg::needs_admin(item, true);
    let message = match removal {
        Removal::LoginItem => format!("{title} will no longer open when you log in. To have it open at login again, turn that on in the app's own settings or add it in System Settings."),
        Removal::PropertyList => format!(
            "Palm will stop {title} and move its .plist file to the Trash, so it won't start again. Reinstalling or updating the app may bring it back.{}",
            if admin { " macOS will ask for an administrator's password." } else { "" }
        ),
    };
    let (item, title) = (item.clone(), title.to_string());
    ask(Pending {
        title: format!("Remove {title}?"),
        message,
        confirm: "Remove".into(),
        destructive: true,
        perform: Box::new(move || {
            crate::app::post_send({
                let id = item.id.clone();
                move |app| {
                    mark_busy(app, &id, Change::Removing);
                }
            });
            crate::app::job(move || {
                let failure = match removal {
                    Removal::LoginItem => {
                        let path = item.url.clone().unwrap_or_default();
                        // One Palm turned off is already out of the list: forgetting it is enough.
                        let r = if item.state == ItemState::Disabled { Ok(()) } else { remove_login_item(&path, &title) };
                        if r.is_ok() {
                            note_off(&path, None);
                        }
                        r.err().flatten()
                    }
                    Removal::PropertyList => remove_plist(&item, admin),
                };
                finish(item.id, failure);
            });
            true
        }),
    });
}

/// A place in the Trash for a file of this name that nothing is in yet.
fn trash_path(name: &str) -> String {
    let trash = format!("{}/.Trash", palm_core::sys::home_dir());
    let first = format!("{trash}/{name}");
    if !std::path::Path::new(&first).exists() {
        return first;
    }
    let stem = name.strip_suffix(".plist").unwrap_or(name);
    format!("{trash}/{stem} {}.plist", palm_core::sys::now() as u64)
}

/// Stops a launch item and moves its property list to the Trash.
fn remove_plist(item: &BackgroundItem, admin: bool) -> Option<String> {
    let uid = palm_core::sys::user_id();
    let plist = bg::standalone_plist(item)?;
    let name = std::path::Path::new(&plist).file_name()?.to_string_lossy().into_owned();
    let dest = trash_path(&name);
    let stop = bg::stop_command(item, uid);
    if admin {
        // Stopping is tried first and fails harmlessly when it isn't running; the move is what
        // has to succeed, so its result is the script's.
        let mv = shell::line(&["/bin/mv".to_string(), plist, dest]);
        return shell::as_root(&stop.map_or(mv.clone(), |s| format!("{} ; {mv}", shell::line(&s)))).err().flatten();
    }
    if let Some(s) = stop {
        shell::run(&s);
    }
    std::fs::rename(&plist, &dest).err().map(|e| format!("Couldn't move {name} to the Trash: {e}"))
}

/// Asks before moving a login item's app to the Trash: the one way off the list when only System
/// Settings holds its switch. The app is quit first if it is open.
pub fn confirm_trash_app(item: &BackgroundItem, title: &str, path: &str, pids: Vec<i32>) {
    if super::fake::active() {
        return;
    }
    let message = format!("Moving {title} to the Trash also takes it off your login items. If it's open, Palm quits it first.");
    let (id, path) = (item.id.clone(), path.to_string());
    crate::app::confirm_then(&format!("Move {title} to the Trash?"), &message, "Move to Trash", move |app| {
        mark_busy(app, &id, Change::Removing);
        crate::app::job(move || {
            for pid in &pids {
                shell::run(&["/bin/kill".to_string(), pid.to_string()]);
            }
            let failure = trash_app(&path);
            finish(id, failure);
        });
    });
}

/// Moves an app to the Trash.
fn trash_app(path: &str) -> Option<String> {
    if !std::path::Path::new(path).exists() {
        // Already gone: its leftover record drops off the list on the next read.
        return None;
    }
    let name = std::path::Path::new(path).file_name()?.to_string_lossy().into_owned();
    let trash = format!("{}/.Trash", palm_core::sys::home_dir());
    let mut dest = format!("{trash}/{name}");
    if std::path::Path::new(&dest).exists() {
        dest = format!("{trash}/{} {}.app", name.trim_end_matches(".app"), palm_core::sys::now() as u64);
    }
    std::fs::rename(path, &dest).err().map(|e| format!("Couldn't move {name} to the Trash: {e}"))
}
