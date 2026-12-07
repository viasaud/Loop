//! What the Apps page lets a person choose and point at, kept by the store so a link, a menu or
//! another page can open the page on a row: the metric and sections, what is selected, the
//! search, and one-off requests to the page.

use crate::store::AppMetric;
use std::collections::HashSet;
use velm_core::models::Pid;

pub struct AppsModel {
    pub requests: AppsRequests,
    pub selection: Option<Selection>,
    pub search: String,
    pub metric: AppMetric,
    pub by_name: bool,
    pub expanded: HashSet<String>,
    pub collapsed: HashSet<AppSection>,
    pub show_filter_help: bool,
}

impl Default for AppsModel {
    fn default() -> AppsModel {
        AppsModel {
            requests: AppsRequests::default(),
            selection: None,
            search: String::new(),
            metric: AppMetric::Cpu,
            by_name: false,
            expanded: HashSet::new(),
            collapsed: HashSet::from([AppSection::Background, AppSection::System]),
            show_filter_help: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppSection {
    Apps,
    Background,
    System,
}

/// One-off requests to the Apps page, made from anywhere (a link, a menu, another page's row).
/// Each is carried out once, on the page's next pass, then cleared.
#[derive(Default, Debug)]
pub struct AppsRequests {
    /// Show the selected row: clear the search and open its section. Leads on to `scroll`.
    pub reveal: bool,
    /// Put the keyboard in the search field once it is placed.
    pub focus_search: bool,
    /// Scroll the open row into view once the page is laid out.
    pub scroll: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Selection {
    App(String),
    Process(Pid),
}
