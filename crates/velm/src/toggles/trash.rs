//! Empties the Trash by asking Finder to, which is what Finder's own menu item does.

/// Has Finder empty the Trash at once, on a thread of its own, since Finder may take a
/// while. Says so if Finder or macOS refuses (the first time, macOS asks to allow it). Main thread.
pub fn empty() {
    crate::app::run_free(|| {
        crate::app::job_then(run_script, |_, result| {
            if let Err(message) = result {
                crate::app::run_free(move || crate::app::notice("Couldn't empty the Trash", &message));
            }
        });
    });
}

/// Runs the request with `osascript`, which, unlike `NSAppleScript`, is safe off the main thread;
/// macOS still asks on Velm's behalf. Returns macOS's own words for what went wrong.
#[allow(clippy::disallowed_methods, reason = "the first run waits on a person answering macOS's permission prompt, with no deadline to cut it short, and Finder's refusal comes back on stderr")]
fn run_script() -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "tell application \"Finder\" to empty trash"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if message.is_empty() { "Finder didn't empty it.".into() } else { message })
}
