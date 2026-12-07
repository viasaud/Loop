//! What opens at login or runs in the background, as last read, kept by the store so the
//! sidebar can count it, and how the page shows it: which row is open and which cards are folded.

use super::Change;
use crate::fetch::Fetch;
use std::collections::{HashMap, HashSet};
use velm_core::background::{self as bg, BackgroundItem};

/// A card of the page: the apps that open at login, or what runs in the background.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Login,
    Background,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Login => "Login items",
            Section::Background => "Background items",
        }
    }
}

pub struct BackgroundModel {
    pub items: Fetch<Vec<BackgroundItem>>,
    /// Items being switched or removed, and whether each should end up on: shown that way until
    /// macOS's list says so.
    pub busy: HashMap<String, Change>,
    /// Whether macOS let Velm read its own list (it takes Full Disk Access): when not, the list
    /// is what was last read in full, plus the LaunchAgents and LaunchDaemons folders.
    pub complete: bool,
    /// The item whose row is open.
    pub open: Option<String>,
    /// The cards folded to their heads.
    pub collapsed: HashSet<Section>,
    /// The rows on show, top to bottom: what the arrow keys walk.
    pub order: Vec<String>,
}

impl Default for BackgroundModel {
    fn default() -> BackgroundModel {
        BackgroundModel { items: Fetch::default(), busy: HashMap::new(), complete: true, open: None, collapsed: HashSet::new(), order: Vec::new() }
    }
}

impl BackgroundModel {
    /// Checks what is set to open at login or run in the background. While nothing in macOS's
    /// list has changed it costs a few `stat` calls.
    pub fn refresh(&mut self, force: bool) {
        let Some(ticket) = self.items.begin_forced_or_due(force, 3.0) else { return };
        let show_cached = self.items.get().is_none();
        crate::app::job(move || {
            let merged = super::with_turned_off;
            if show_cached && let Some(cached) = bg::cached().map(merged) {
                crate::app::post_send(move |app| {
                    app.store.background.items.preview(cached);
                    app.refresh();
                });
            }
            let items = merged(bg::read());
            let complete = bg::can_read_store();
            crate::app::post_send(move |app| {
                // A switch Velm made since this read began has already put in a newer list.
                if app.store.background.items.finish(ticket, items) {
                    app.store.background.complete = complete;
                }
                app.refresh();
            });
        });
    }
}
