//! Running commands: plainly, through `AppleScript`, and as root behind macOS's own password
//! prompt, which Loop never sees.

use loop_core::background::shell_quote;

/// Runs a command; true when it exited cleanly.
// Its own child process: only the exit status matters (`sys::run_tool` keeps what was printed).
#[allow(clippy::disallowed_methods, reason = "its own child process; only the exit status matters")]
pub fn run(command: &[String]) -> bool {
    let Some((program, args)) = command.split_first() else { return false };
    std::process::Command::new(program).args(args).output().is_ok_and(|o| o.status.success())
}

/// What osascript answered, or why it didn't: None when the person pressed Cancel.
// Its own child process, with no timeout: a script may be waiting on macOS's password prompt,
// which the person answers in their own time.
#[allow(clippy::disallowed_methods, reason = "no deadline: a script may be waiting on macOS's password prompt")]
pub fn osascript(script: &str) -> Result<String, Option<String>> {
    match std::process::Command::new("/usr/bin/osascript").args(["-e", script]).output() {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            // -128 is the person pressing Cancel.
            Err((!err.contains("-128")).then_some(err))
        }
        Err(e) => Err(Some(e.to_string())),
    }
}

/// Text inside an `AppleScript` string literal.
pub fn applescript_text(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// A command as one line of shell, each word quoted.
pub fn line(command: &[String]) -> String {
    command.iter().map(|w| shell_quote(w)).collect::<Vec<_>>().join(" ")
}

/// A line of shell run as root, behind macOS's password prompt. Err(None) when the person
/// pressed Cancel.
pub fn as_root(shell: &str) -> Result<(), Option<String>> {
    osascript(&format!("do shell script \"{}\" with administrator privileges", applescript_text(shell))).map(|_| ()) // admin: only behind a control labelled as asking for the password
}

/// Says that something didn't work, once the app is free to show it.
pub fn report_failure(message: String) {
    crate::app::post_send(move |_| crate::app::run_free(move || crate::app::notice("Couldn't do that", &message)));
}
