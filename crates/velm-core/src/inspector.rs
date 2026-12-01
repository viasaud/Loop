//! Who signed a program, and the signals Velm can send to a process.

use crate::cf::{self, CFTypeRef, DictExt, Value};
use crate::models::Pid;
use crate::processes as proc_kit;
use crate::sys::Date;
use std::ffi::{c_int, c_void};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SigningInfo {
    pub identifier: Option<String>,
    pub team_id: Option<String>,
    pub authority: Option<String>,
    pub is_apple: bool,
    pub is_signed: bool,
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecStaticCodeCreateWithPath(url: CFTypeRef, flags: u32, out: *mut CFTypeRef) -> i32;
    fn SecCodeCopySigningInformation(code: CFTypeRef, flags: u32, out: *mut CFTypeRef) -> i32;
    fn SecCertificateCopySubjectSummary(cert: CFTypeRef) -> CFTypeRef;
}

/// Who signed the program or app at `path`, read from the file. None when it can't be read.
pub fn signing_for_path(path: &str) -> Option<SigningInfo> {
    if !std::path::Path::new(path).exists() {
        return None;
    }
    unsafe {
        let url = cf::file_url(path, std::path::Path::new(path).is_dir())?;
        let mut st: CFTypeRef = std::ptr::null();
        if SecStaticCodeCreateWithPath(url.0, 0, &mut st) != 0 {
            return None;
        }
        let st = cf::Owned::new(st)?;
        Some(signing_static(st.0).unwrap_or_default())
    }
}

unsafe fn signing_static(code: CFTypeRef) -> Option<SigningInfo> {
    unsafe {
        let mut raw: CFTypeRef = std::ptr::null();
        // kSecCSSigningInformation: the identifier, team and certificates.
        if SecCodeCopySigningInformation(code, 2, &mut raw) != 0 {
            return None;
        }
        let raw = cf::Owned::new(raw)?;
        let Value::Dict(info) = raw.value() else { return None };
        let mut r = SigningInfo {
            identifier: info.str("identifier").map(str::to_owned),
            team_id: info.str("teamid").map(str::to_owned),
            ..Default::default()
        };
        r.is_signed = r.identifier.is_some();
        let key = cf::string("certificates");
        let certs = cf::CFDictionaryGetValue(raw.0, key.0);
        if !certs.is_null() && cf::CFArrayGetCount(certs) > 0 {
            let leaf = cf::CFArrayGetValueAtIndex(certs, 0);
            if let Some(s) = cf::Owned::new(SecCertificateCopySubjectSummary(leaf)) {
                let summary = cf::read_string(s.0);
                r.is_apple = summary == "Software Signing" || summary == "Apple Mac OS Application Signing";
                r.authority = Some(summary);
            }
        }
        Some(r)
    }
}

/// Signals Velm can send. Every caller asks the person first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessAction {
    Terminate,
    Kill,
    Suspend,
    Resume,
}

impl ProcessAction {
    fn signal(self) -> c_int {
        match self {
            ProcessAction::Terminate => libc::SIGTERM,
            ProcessAction::Kill => libc::SIGKILL,
            ProcessAction::Suspend => libc::SIGSTOP,
            ProcessAction::Resume => libc::SIGCONT,
        }
    }

    /// True while `pid` is still the process that started at `start_time`. A number can be
    /// handed to a new process once the old one exits.
    pub fn is_still_running(pid: Pid, start_time: Date) -> bool {
        let mut b = [0u8; 136];
        let n = unsafe { proc_kit::proc_pidinfo(pid, 3, 0, b.as_mut_ptr() as *mut c_void, 136) };
        if n != 136 {
            // Not ours to look at: it exists if a null signal reaches it or is refused.
            return unsafe { libc::kill(pid, 0) } == 0 || crate::sys::errno() == libc::EPERM;
        }
        let sec = u64::from_ne_bytes(b[120..128].try_into().unwrap());
        let usec = u64::from_ne_bytes(b[128..136].try_into().unwrap());
        let start = sec as f64 + usec as f64 / 1_000_000.0;
        (start - start_time).abs() < 0.01
    }

    /// Sends the signal. Returns false when macOS refuses, typically for processes owned by another user.
    pub fn send(self, pid: Pid) -> bool {
        if pid <= 1 || pid == std::process::id() as Pid {
            return false;
        }
        unsafe { libc::kill(pid, self.signal()) == 0 }
    }
}
