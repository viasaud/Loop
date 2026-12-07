//! What the page says: Mole's lines in Loop's words and sizes, how a run went, and what the
//! dry runs found, together and job by job.

use super::{MoleModel, Result, Work};
use crate::kit::{plural, words};
use crate::ui::theme::{palette, Color};
use loop_core::format as fmt;
use loop_core::mole::{self, Outcome, Report, Task};

/// A line of Mole's without the glyph it leads with ("✓ Already on latest version").
pub(super) fn bare(line: &str) -> String {
    line.trim_start_matches(|c: char| !c.is_alphanumeric()).trim().to_string()
}

/// The version an update says it moved to: the last word starting with a digit on Mole's last
/// "Updated to" line.
fn updated_to(text: &str) -> Option<String> {
    let line = text.lines().rfind(|l| l.contains("Updated to"))?;
    line.split([' ', ',']).rev().find(|w| w.starts_with(|c: char| c.is_ascii_digit())).map(str::to_owned)
}

/// Mole's closing line, said as Loop says it. Mole counts free space as `df` does, without what
/// macOS can purge, so its "Free space: 782.55GB (+621.8MB)" disagrees with the Finder figure
/// the sidebar shows: only the change is kept ("Freed 622 MB"), a "Free:" figure inside a line
/// is dropped, and every other size is written the way Loop writes sizes.
fn closing(summary: &str) -> String {
    let lines: Vec<String> = summary.lines().map(bare).filter(|l| !l.is_empty()).collect();
    for line in lines.iter().rev() {
        let Some(rest) = line.strip_prefix("Free space:") else {
            let kept: Vec<&str> = line.split(" | ").filter(|part| !part.starts_with("Free:")).collect();
            return sizes(&kept.join(" · "));
        };
        // Nothing gained (or the disk filled meanwhile): the line before says what Mole did.
        if let Some(gain) = rest.split_once("(+").and_then(|(_, d)| mole::bytes(d.trim_end_matches(')'))) {
            return format!("Freed {}", fmt::storage(gain));
        }
    }
    "Nothing freed".to_string()
}

/// Mole's sizes ("621.8MB") in a line rewritten as Loop writes them ("622 MB").
pub(super) fn sizes(line: &str) -> String {
    let word = |w: &str| {
        let size = w.trim_end_matches([',', '.', '+', ')']);
        match mole::bytes(size) {
            Some(b) if size.starts_with(|c: char| c.is_ascii_digit()) => w.replacen(size, &fmt::storage(b), 1),
            _ => w.to_string(),
        }
    };
    line.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// How a run went, in a few words. An update says what it did; anything else, Mole's last line.
pub(super) fn result_of(work: &Work, outcome: &Outcome) -> Result {
    let tip = outcome.last_lines(6).lines().map(bare).collect::<Vec<_>>().join("\n");
    let text = match work {
        Work::Update if outcome.ok() => {
            if outcome.text.contains("Already on latest") {
                "Up to date".to_string()
            } else {
                updated_to(&outcome.text).map_or("Updated".to_string(), |v| format!("Updated to {v}"))
            }
        }
        Work::Update => "Couldn't update".to_string(),
        _ => closing(&outcome.summary()),
    };
    Result { ok: outcome.ok(), text, tip }
}

/// The space each job would free, the jobs that free none left out. Clean also looks for project
/// artifacts; when Purge finds some too, they are counted under Purge alone.
pub(super) fn shares(m: &MoleModel) -> Vec<(Task, u64)> {
    let of = |t: Task| m.dry_runs.report(t).map_or(0, |r| r.bytes);
    let purge = of(Task::Purge);
    let overlap = if purge > 0 { m.dry_runs.report(Task::Clean).map_or(0, |r| r.findings.iter().filter(|f| f.group == "Project artifacts").map(|f| f.bytes).sum()) } else { 0 };
    [(Task::Clean, of(Task::Clean).saturating_sub(overlap)), (Task::Purge, purge), (Task::Installer, of(Task::Installer)), (Task::Slim, of(Task::Slim))].into_iter().filter(|(_, b)| *b > 0).collect()
}

/// The space the jobs would free together.
pub(super) fn freeable(m: &MoleModel) -> u64 {
    shares(m).iter().map(|(_, b)| b).sum()
}

/// The space the jobs would free, for the sidebar: blank until every dry run has answered, and
/// when there is nothing to free.
pub fn freeable_text(m: &MoleModel) -> String {
    let total = freeable(m);
    if total == 0 || m.dry_runs.asking() { String::new() } else { fmt::storage(total) }
}

/// The figure at the head of the jobs: what they would free, the least of it while some are
/// still checking.
pub(super) fn freeable_figure(m: &MoleModel) -> String {
    let (total, asking) = (freeable(m), m.dry_runs.asking());
    match (total, asking) {
        (0, true) => "Checking".into(),
        (0, false) => "Nothing".into(),
        (t, true) => format!("At least {}", fmt::storage(t)),
        (t, false) => fmt::storage(t),
    }
}

/// A job's figure and its ink: what it is doing, or what its dry run found.
pub(super) fn job_figure(m: &MoleModel, t: Task) -> (String, Color) {
    if m.is_running(&Work::Task(t)) {
        return ("Running".into(), palette::GRAY_9);
    }
    if m.dry_runs.is_asking(t) {
        return ("Checking".into(), palette::GRAY_8);
    }
    let Some(r) = m.dry_runs.report(t) else { return (String::new(), palette::GRAY_8) };
    if r.bytes > 0 {
        (fmt::storage(r.bytes), palette::GRAY_10)
    } else if r.changes > 0 {
        (plural(r.changes, "change"), palette::GRAY_10)
    } else if !r.findings.is_empty() {
        (plural(r.findings.len(), "item"), palette::GRAY_10)
    } else {
        ("None".into(), palette::GRAY_8)
    }
}

/// What a job does, and Mole's own summary of its dry run in Loop's sizes when that says more
/// than the figure.
pub(super) fn job_tip(t: Task, report: Option<&Report>, figure: &str) -> String {
    // Without the parts of it the figure already says ("3 GB · 1,329 items" beside "3 GB").
    let rest = |s: String| s.split(" · ").filter(|p| *p != figure).collect::<Vec<_>>().join(" · ");
    let preview = report.filter(|r| r.bytes > 0 || r.changes > 0 || !r.findings.is_empty()).map(|r| rest(sizes(&r.summary))).filter(|s| !s.is_empty()).map(|s| {
        // Mole writes its summary as a sentence; after the colon it reads on in lower case.
        let s = if s.chars().nth(1).is_some_and(char::is_lowercase) { words::decapitalized(&s) } else { s };
        format!("\nMole's preview: {s}")
    });
    format!("{}{}", t.detail(), preview.unwrap_or_default())
}

/// The title of the dialog that asks before a job runs, its words and its button. None for a
/// picker job whose dry run found nothing to pick.
pub(super) fn ask(t: Task, report: Option<&Report>) -> Option<(String, String, &'static str)> {
    let found = report.map_or(0, |r| r.findings.len());
    let size = report.map(|r| r.bytes).filter(|b| *b > 0).map(fmt::storage);
    if matches!(t, Task::Installer | Task::Slim) && found == 0 {
        return None;
    }
    Some(match t {
        Task::Clean => (
            size.as_ref().map_or_else(|| "Clean your Mac?".into(), |s| format!("Clean up {s}?")),
            "Mole removes caches, logs and other files that apps recreate when they need them, and empties the Trash. System caches, which need an administrator password, are left alone.".to_string(),
            "Clean",
        ),
        Task::Optimize => (
            "Optimize your Mac?".into(),
            "Mole rebuilds caches, repairs preferences and refreshes DNS and databases. You'll need to enter your password for the parts that change system settings.".into(),
            "Optimize",
        ),
        Task::Purge => (
            size.as_ref().map_or_else(|| "Remove project artifacts?".into(), |s| format!("Remove {s} of project artifacts?")),
            "Mole removes old node_modules, build folders and other output your projects can rebuild.".into(),
            "Remove",
        ),
        Task::Installer => (
            format!("Delete {}?", plural(found, "installer")),
            format!("Mole deletes the disk images and installers it found{}. They're deleted immediately, not moved to the Trash.", size.as_ref().map(|s| format!(" ({s})")).unwrap_or_default()),
            "Delete",
        ),
        Task::Slim => (
            format!("Slim {}?", plural(found, "app")),
            "Mole removes the Intel code from these apps. Each slimmed copy is checked before it replaces the original, which goes to the Trash. Updating an app brings its Intel code back.".into(),
            "Slim",
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_says_what_it_freed_not_mole_s_free_space() {
        assert_eq!(closing("Removed: 621.8MB · 12 items\nFree space: 782.55GB (+621.8MB)"), "Freed 622 MB");
        // No gain measured: what Mole removed, in Loop's sizes.
        assert_eq!(closing("Removed: 621.8MB · 12 items\nFree space: 782.55GB"), "Removed: 622 MB · 12 items");
        assert_eq!(closing("Removed: 1.5GB\nFree space: 782.55GB (-2.1GB)"), "Removed: 2 GB");
        assert_eq!(closing("System was already clean; no additional space freed.\nFree space: Unknown"), "System was already clean; no additional space freed.");
        assert_eq!(closing("Free space: 782.55GB"), "Nothing freed");
    }

    #[test]
    fn other_jobs_drop_free_figures_and_use_loop_s_sizes() {
        assert_eq!(closing("Estimated space freed: 1.2GB | Items: 3 | Free: 700.1GB"), "Estimated space freed: 1 GB · Items: 3");
        assert_eq!(closing("Removed 2 installers, freed 450MB"), "Removed 2 installers, freed 450 MB");
        assert_eq!(closing("Applied 9 optimizations"), "Applied 9 optimizations");
    }

    #[test]
    fn an_update_names_the_version_it_reached() {
        assert_eq!(updated_to("Checking…\n✓ Updated to 1.76.0\nDone").as_deref(), Some("1.76.0"));
        assert_eq!(updated_to("✓ Updated to 1.76.0, restart Mole").as_deref(), Some("1.76.0"));
        assert_eq!(updated_to("✓ Already on latest version"), None);
    }

    #[test]
    fn a_picker_job_with_nothing_found_asks_nothing() {
        assert!(ask(Task::Slim, None).is_none());
        let r = Report { bytes: 2_000_000_000, findings: vec![Default::default(); 2], ..Default::default() };
        let (title, words, button) = ask(Task::Installer, Some(&r)).unwrap();
        assert_eq!((title.as_str(), button), ("Delete 2 installers?", "Delete"));
        assert!(words.contains("(2 GB)"));
        assert_eq!(ask(Task::Clean, Some(&r)).unwrap().0, "Clean up 2 GB?");
    }
}
