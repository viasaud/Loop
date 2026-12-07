//! Removing apps with Mole: the apps it can remove (`mo uninstall --list`), and what removing
//! one would take with it, read before anything is removed.

use super::{bytes, run};
use crate::sys;
use serde::Deserialize;
use std::time::Duration;

/// An app Mole can remove, as `mo uninstall --list` gives it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct App {
    pub name: String,
    #[serde(rename = "bundle_id", default)]
    pub bundle_id: Option<String>,
    #[serde(rename = "uninstall_name")]
    pub uninstall_name: String,
    pub path: String,
    #[serde(default)]
    pub size: Option<String>,
}

impl App {
    pub fn bytes(&self) -> u64 {
        self.size.as_deref().and_then(bytes).unwrap_or(0)
    }
}

#[must_use]
pub fn apps(path: &str) -> Option<Vec<App>> {
    let (_, out) = run(path, &["uninstall", "--list"], Duration::from_secs(120))?;
    parse_apps(&out)
}

#[must_use]
pub fn parse_apps(text: &str) -> Option<Vec<App>> {
    let start = text.find('[')?;
    serde_json::from_str(&text[start..]).ok()
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanItem {
    pub path: String,
    pub size: Option<String>,
    /// Personal data Mole holds back (browser profiles, VM disks) is listed but not ticked.
    pub selected: bool,
}

impl PlanItem {
    pub fn bytes(&self) -> u64 {
        self.size.as_deref().and_then(bytes).unwrap_or(0)
    }
}

/// What uninstalling an app would remove, from Mole's dry run.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Plan {
    pub files: Vec<PlanItem>,
    pub personal_data: Vec<PlanItem>,
}

impl Plan {
    #[must_use]
    pub fn removed(&self) -> Vec<PlanItem> {
        self.files.iter().chain(&self.personal_data).filter(|i| i.selected).cloned().collect()
    }
    pub fn bytes(&self) -> u64 {
        self.removed().iter().map(PlanItem::bytes).sum()
    }
}

#[must_use]
pub fn plan(app: &App, path: &str) -> Option<Plan> {
    let (_, out) = run(path, &["uninstall", "--dry-run", &app.uninstall_name], Duration::from_secs(180))?;
    parse_plan(&out)
}

/// Reads the lists under "Files to be removed:" and "Personal data to remove":
/// `  ✓ ~/Library/Caches/com.example · 8.4MB`, ticked or not.
#[must_use]
pub fn parse_plan(text: &str) -> Option<Plan> {
    #[derive(PartialEq)]
    enum Section {
        None,
        Files,
        Data,
    }
    let mut plan = Plan::default();
    let mut section = Section::None;
    let mut saw_heading = false;
    let home = sys::home_dir();
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.starts_with("Files to be removed") {
            section = Section::Files;
            saw_heading = true;
            continue;
        }
        if line.starts_with("Personal data") {
            section = Section::Data;
            saw_heading = true;
            continue;
        }
        if section == Section::None {
            continue;
        }
        let marks = [("✓", true), ("☑", true), ("○", false), ("☐", false), ("✗", false)];
        let Some((mark, selected)) = marks.iter().find(|(m, _)| line.starts_with(&format!("{m} "))) else {
            // A blank line or the next heading ends the list; the app's own summary line
            // ("◎ Name · 17.6MB") sits inside it and is skipped.
            if !line.is_empty() && !line.starts_with('◎') {
                section = Section::None;
            }
            continue;
        };
        let mut body = line[mark.len() + 1..].to_string();
        let mut size = None;
        if let Some(dot) = body.rfind(" · ") {
            size = Some(body[dot + " · ".len()..].trim().to_string());
            body.truncate(dot);
        }
        let path = body.strip_prefix("~/").map_or_else(|| body.clone(), |rest| format!("{home}/{rest}"));
        let item = PlanItem { path, size, selected: *selected };
        if section == Section::Files {
            plan.files.push(item);
        } else {
            plan.personal_data.push(item);
        }
    }
    if saw_heading { Some(plan) } else { None }
}
