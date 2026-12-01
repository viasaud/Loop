//! Mole driven for real, in dry-run mode only: nothing on the Mac changes. Run with
//! `cargo test -p velm-core --test live_mole -- --ignored --nocapture` on a Mac with Mole.

use velm_core::mole::{self, Job, Rule, Reply, StopFlag, Task};

fn dry(mut job: Job) -> mole::Outcome {
    job.args.push("--dry-run".into());
    let mut lines = 0;
    mole::drive(&job, &StopFlag::default(), &mut |_| lines += 1, &mut |_| panic!("a dry run asked for a password"))
}

#[test]
#[ignore]
fn installer_picker_is_driven_to_its_confirmation() {
    let Some(path) = mole::locate() else { return };
    let found = mole::preview(Task::Installer, &path).map(|t| mole::parse_report(&t)).map_or(0, |r| r.findings.len());
    println!("installers found: {found}");
    if found == 0 {
        return;
    }
    let out = dry(Job::task(Task::Installer, &path, found));
    println!("{:?}\n{}", out.ended, out.last_lines(8));
    assert!(out.ok(), "{:?}", out.ended);
    assert!(out.text.contains(&format!("Delete {found} installer")));
}

#[test]
#[ignore]
fn clean_runs_without_asking_for_a_password() {
    let Some(path) = mole::locate() else { return };
    let out = dry(Job::task(Task::Clean, &path, 0));
    println!("{:?}\n{}", out.ended, out.last_lines(6));
    assert!(out.ok(), "{:?}", out.ended);
}

#[test]
#[ignore]
fn a_wrong_plan_is_refused() {
    let Some(path) = mole::locate() else { return };
    let found = mole::preview(Task::Installer, &path).map(|t| mole::parse_report(&t)).map_or(0, |r| r.findings.len());
    if found == 0 {
        return;
    }
    let mut job = Job::task(Task::Installer, &path, found);
    job.steps[1] = Rule::new("Enter confirm, ESC cancel", Reply::ConfirmIf("Delete 999 installer".into()));
    let out = dry(job);
    assert!(matches!(out.ended, mole::Ended::Refused(_)), "{:?}", out.ended);
}

/// A stand-in for sudo: the password prompt is answered from Velm's side, and cancelling it
/// ends the run.
#[test]
fn password_prompts_are_answered_or_cancelled() {
    let job = Job {
        program: "/bin/bash".into(),
        args: vec!["-c".into(), "read -r -s -p 'Password:' p; echo; echo \"got ${#p}\"".into()],
        steps: vec![],
        always: vec![Rule::new("Password:", Reply::Password)],
        timeout: std::time::Duration::from_secs(20),
    };
    let out = mole::drive(&job, &StopFlag::default(), &mut |_| {}, &mut |wrong| {
        assert!(!wrong);
        Some("secret".into())
    });
    assert!(out.ok(), "{:?}", out.ended);
    assert_eq!(out.last_lines(1), "got 6");
    assert!(!out.text.contains("secret"));
    let out = mole::drive(&job, &StopFlag::default(), &mut |_| {}, &mut |_| None);
    assert_eq!(out.ended, mole::Ended::Cancelled);
}
