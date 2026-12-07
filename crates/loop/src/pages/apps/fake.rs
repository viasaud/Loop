//! Development aid, debug builds only: the Apps page in states a Mac doesn't show on demand, so
//! its layout can be checked. `--snapshot <folder> --only apps --apps-case <case>`, where case is
//! `open` (the busiest app opened, its processes listed), `filter` (a search that singles out
//! processes), `none` (a search that matches nothing), `empty` (nothing read yet), `long` (long
//! names and suspended apps) or `all` (every section unfolded).

use crate::app::App;
use super::{AppSection, Selection};
use std::sync::{Arc, Mutex};
use loop_core::models::ProcessSnapshot;

static CASE: Mutex<Option<String>> = Mutex::new(None);

pub fn enable(name: &str) {
    *loop_core::sys::lock(&CASE) = Some(name.to_string());
}

fn case() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    loop_core::sys::lock(&CASE).clone()
}

/// Sets the page up for the case, once the first apps are in.
pub fn apply(app: &mut App) {
    let Some(name) = case() else { return };
    let apps = &app.store.snapshot.processes.apps;
    if apps.is_empty() {
        return;
    }
    match name.as_str() {
        "open" | "long" if app.store.apps.selection.is_none() => {
            let busiest = apps.iter().filter(|a| super::section_of(a) == AppSection::Apps).max_by(|l, r| l.process_count().cmp(&r.process_count()));
            if let Some(a) = busiest.map(|a| a.id.clone()) {
                app.store.apps.collapsed.remove(&AppSection::Apps);
                app.store.apps.expanded.insert(a.clone());
                app.store.apps.selection = Some(Selection::App(a));
            }
        }
        "filter" if app.store.apps.search.is_empty() => super::set_search(app, "helper".into()),
        "none" if app.store.apps.search.is_empty() => super::set_search(app, "zzzz".into()),
        "all" => app.store.apps.collapsed.clear(),
        _ => {}
    }
}

/// Changes what the page lists for the case.
pub fn dress(procs: &mut Arc<ProcessSnapshot>) {
    match case().as_deref() {
        Some("empty") => Arc::make_mut(procs).apps.clear(),
        Some("long") => {
            let names = ["Microsoft Remote Desktop Connection Client for Mac", "com.apple.WebKit.WebContent.Development.Helper"];
            for (a, n) in Arc::make_mut(procs).apps.iter_mut().zip(names) {
                a.name = n.to_string();
                a.is_suspended = true;
            }
        }
        _ => {}
    }
}
