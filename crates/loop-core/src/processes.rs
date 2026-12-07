//! Low-level process queries shared by the sampler and the developer tools,
//! and the sampler that turns them into per-process and per-app figures.
//!
//! Each reading also carries the kernel's billed energy as whole nanojoules since the reading
//! before (`ProcessSample::energy_nj`), which `appenergy` adds up. A process that started since
//! the last reading is measured from zero counters; one that exits between two readings loses
//! its last partial stretch, which no counter can be asked for afterwards.

use crate::gputime;
use crate::models::{AppGroup, Pid, ProcessSample, ProcessSnapshot, Uid};
use crate::sys::{self, sysctl, Date, DISTANT_PAST};
use crate::fasthash::{self, FastMap};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::{Mutex, OnceLock};

// MARK: - FFI

#[link(name = "proc")]
unsafe extern "C" {
    fn proc_pidpath(pid: c_int, buf: *mut c_void, size: u32) -> c_int;
    fn proc_name(pid: c_int, buf: *mut c_void, size: u32) -> c_int;
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buf: *mut c_void) -> c_int;
    pub(crate) fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buf: *mut c_void, size: c_int) -> c_int;
    fn proc_pidfdinfo(pid: c_int, fd: c_int, flavor: c_int, buf: *mut c_void, size: c_int) -> c_int;
}
unsafe extern "C" {
    fn responsibility_get_pid_responsible_for_pid(pid: c_int) -> c_int;
}

const KINFO_PROC_SIZE: usize = 648;
const RUSAGE_V6_SIZE: usize = 464;
const PROC_PIDVNODEPATHINFO: c_int = 9;
const PROC_PIDLISTFDS: c_int = 1;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const PROX_FDTYPE_SOCKET: u32 = 2;
const SOCKINFO_TCP: i32 = 2;
const TSI_S_LISTEN: i32 = 1;
const INI_IPV4: u8 = 1;
const INI_IPV6: u8 = 2;
const SSTOP: u8 = 4;

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_ne_bytes(sys::rd(b, at))
}
fn i64_at(b: &[u8], at: usize) -> i64 {
    i64::from_ne_bytes(sys::rd(b, at))
}
fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_ne_bytes(sys::rd(b, at))
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(sys::rd(b, at))
}
fn cstr_at(b: &[u8], at: usize, max: usize) -> String {
    let field = b.get(at..(at + max).min(b.len())).unwrap_or_default();
    String::from_utf8_lossy(field.split(|&c| c == 0).next().unwrap_or_default()).into_owned()
}

/// One row of the kernel's process table.
#[derive(Clone)]
pub struct KinfoProc {
    pub pid: Pid,
    pub ppid: Pid,
    pub uid: Uid,
    pub start: Date,
    pub stat: u8,
    pub comm: String,
}

/// Every process, or None if the kernel would not say. Processes that appear between the two
/// calls can overflow the buffer (a build forking by the hundred), so it is tried again with
/// more room rather than reported as a Mac with nothing running.
pub fn list_all() -> Option<Vec<KinfoProc>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let buf = sysctl::mib_bytes(&mut mib, 64 * KINFO_PROC_SIZE)?;
    Some(
        buf.as_chunks::<KINFO_PROC_SIZE>().0.iter()
            .map(|b| KinfoProc {
                start: i64_at(b, 0) as f64 + f64::from(i32_at(b, 8)) / 1_000_000.0,
                stat: b[36],
                pid: i32_at(b, 40),
                comm: cstr_at(b, 243, 17),
                uid: u32_at(b, 420),
                ppid: i32_at(b, 560),
            })
            .collect(),
    )
}

pub fn timebase() -> f64 {
    static T: OnceLock<f64> = OnceLock::new();
    *T.get_or_init(|| {
        let mut info = [0u32; 2];
        unsafe { sys::mach_timebase_info(&raw mut info) };
        if info[1] == 0 { 1.0 } else { f64::from(info[0]) / f64::from(info[1]) }
    })
}

/// What a `proc_*` call writes for a process into a buffer of `size` bytes, as text; empty when it
/// has gone.
fn proc_text(pid: Pid, size: u32, query: unsafe extern "C" fn(c_int, *mut c_void, u32) -> c_int) -> String {
    let mut buf = vec![0u8; usize::try_from(size).unwrap_or(0)];
    let n = unsafe { query(pid, buf.as_mut_ptr().cast(), size) };
    String::from_utf8_lossy(buf.get(..usize::try_from(n).unwrap_or(0)).unwrap_or_default()).into_owned()
}

pub fn path(pid: Pid) -> String {
    proc_text(pid, 4096, proc_pidpath)
}

/// A process's short name, from the kernel. Empty when it has gone.
pub fn name(pid: Pid) -> String {
    proc_text(pid, 33, proc_name)
}

/// The parts of `rusage_info_v6` Loop reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rusage {
    pub user_time: u64,
    pub system_time: u64,
    pub phys_footprint: u64,
    pub diskio_bytesread: u64,
    pub diskio_byteswritten: u64,
    pub energy_nj: u64,
}

pub fn rusage(pid: Pid) -> Option<Rusage> {
    let mut b = [0u8; RUSAGE_V6_SIZE];
    if unsafe { proc_pid_rusage(pid, 6, b.as_mut_ptr().cast()) } != 0 {
        return None;
    }
    Some(Rusage {
        user_time: u64_at(&b, 16),
        system_time: u64_at(&b, 24),
        phys_footprint: u64_at(&b, 72),
        diskio_bytesread: u64_at(&b, 144),
        diskio_byteswritten: u64_at(&b, 152),
        energy_nj: u64_at(&b, 336),
    })
}

pub fn responsible(pid: Pid) -> Pid {
    let r = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
    if r > 0 { r } else { pid }
}

pub fn working_directory(pid: Pid) -> Option<String> {
    let mut b = vec![0u8; 2352];
    let n = unsafe { proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, b.as_mut_ptr().cast(), c_int::try_from(b.len()).ok()?) };
    (usize::try_from(n) == Ok(b.len())).then(|| cstr_at(&b, 152, 1024)).filter(|p| !p.is_empty())
}

/// A process's arguments. macOS hands back the arguments and the environment in one block;
/// only the arguments are decoded, and the rest is discarded with the buffer.
pub fn arguments(pid: Pid) -> Vec<String> {
    let mut mib = [libc::CTL_KERN, 49 /* KERN_PROCARGS2 */, pid];
    sysctl::mib_bytes(&mut mib, 0).map_or_else(Vec::new, |buffer| parse_procargs(&buffer))
}

/// The arguments in a `KERN_PROCARGS2` block: the argument count, the executable's path and its
/// padding, then each argument up to the count.
fn parse_procargs(buffer: &[u8]) -> Vec<String> {
    let [a, b, c, d, rest @ ..] = buffer else { return Vec::new() };
    let argc = usize::try_from(i32::from_ne_bytes([*a, *b, *c, *d])).unwrap_or(0);
    let fields = rest.strip_suffix(&[0]).unwrap_or(rest).split(|&b| b == 0).skip(1).skip_while(|f| f.is_empty());
    fields.take(argc).map(|f| String::from_utf8_lossy(f).into_owned()).collect()
}

/// A TCP socket a process is listening on.
#[derive(Clone, Debug, PartialEq)]
pub struct ListeningSocket {
    pub port: u16,
    pub local_only: bool,
    pub ipv6: bool,
    /// The address it is bound to, as `lsof` writes it: `127.0.0.1`, `[::1]`, or `*` for every
    /// address.
    pub address: String,
}

/// TCP sockets this process is listening on.
pub fn listening_sockets(pid: Pid) -> Vec<ListeningSocket> {
    const SIZE: usize = 792;
    let size = unsafe { proc_pidinfo(pid, PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    let mut fds = vec![0u8; usize::try_from(size).unwrap_or(0) + 64];
    let used = unsafe { proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), c_int::try_from(fds.len()).unwrap_or(0)) };
    let mut result = Vec::new();
    for fd in fds.as_chunks::<8>().0.iter().take(usize::try_from(used).unwrap_or(0) / 8).filter(|f| u32_at(*f, 4) == PROX_FDTYPE_SOCKET) {
        let mut b = [0u8; SIZE];
        let n = unsafe { proc_pidfdinfo(pid, i32_at(fd, 0), PROC_PIDFDSOCKETINFO, b.as_mut_ptr().cast(), 792) };
        let port = u16::from_be_bytes([b[268], b[269]]);
        if n != 792 || i32_at(&b, 256) != SOCKINFO_TCP || i32_at(&b, 344) != TSI_S_LISTEN || port == 0 {
            continue;
        }
        let ipv6 = b[288] & INI_IPV6 != 0 && b[288] & INI_IPV4 == 0;
        let (local_only, address) = if ipv6 {
            (is_loopback_v6(&b[312..328]), address_v6(&b[312..328]))
        } else {
            (is_loopback_v4(u32_at(&b, 324)), address_v4(&b[324..328]))
        };
        result.push(ListeningSocket { port, local_only, ipv6, address });
    }
    result
}

/// An IPv4 address in network byte order, or `*` for `INADDR_ANY`.
pub fn address_v4(bytes: &[u8]) -> String {
    <[u8; 4]>::try_from(bytes).map(std::net::Ipv4Addr::from).ok().filter(|ip| !ip.is_unspecified()).map_or_else(|| "*".into(), |ip| ip.to_string())
}

/// An IPv6 address in brackets, or `*` for `in6addr_any`. A mapped IPv4 address is written as IPv4.
pub fn address_v6(bytes: &[u8]) -> String {
    let Some(ip) = <[u8; 16]>::try_from(bytes).map(std::net::Ipv6Addr::from).ok().filter(|ip| !ip.is_unspecified()) else { return "*".into() };
    ip.to_ipv4_mapped().map_or_else(|| format!("[{ip}]"), |v4| v4.to_string())
}

/// True for an address only this Mac can reach: anything in 127.0.0.0/8. The address is in
/// network byte order, as the kernel stores it, so its first byte is the low one here.
pub fn is_loopback_v4(address: u32) -> bool {
    address & 0xff == 127
}

/// True for `::1`, and for an IPv4 loopback address written as IPv6 (`::ffff:127.x.x.x`).
pub fn is_loopback_v6(bytes: &[u8]) -> bool {
    <[u8; 16]>::try_from(bytes).map(std::net::Ipv6Addr::from).is_ok_and(|ip| ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()))
}

pub fn user_name(uid: Uid) -> String {
    static NAMES: OnceLock<Mutex<HashMap<Uid, String>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    names.entry(uid).or_insert_with(|| sys::user_name(uid)).clone()
}

/// The outermost `.app` bundle that contains an executable, if any.
pub fn bundle_path(executable: &str) -> Option<String> {
    executable.split_once(".app/").map(|(head, _)| format!("{head}.app"))
}

pub fn last_component(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.starts_with('/') { "/" } else { "" };
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

fn deleting_last_component(path: &str) -> &str {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some(("", _)) => "/",
        Some((head, _)) => head,
        None => "",
    }
}

pub fn deleting_extension(name: &str) -> &str {
    name.rsplit_once('.').filter(|(head, _)| !head.is_empty()).map_or(name, |(head, _)| head)
}

/// The name to show for an executable. Tools installed as `…/claude/versions/2.1.332` are
/// named after the tool, not the version number that happens to be the file name.
pub fn display_name(path: &str) -> String {
    let base = last_component(path);
    let looks_like_version = |t: &str| t.starts_with(char::is_numeric) && t.chars().all(|c| c.is_numeric() || c == '.');
    // Helpers named by bundle identifier ("com.apple.quicklook.ThumbnailsAgent") read better by
    // their last part.
    let parts: Vec<&str> = base.split('.').filter(|p| !p.is_empty()).collect();
    if let [first, _, .., last] = parts.as_slice()
        && ["com", "org", "net", "io", "app", "dev"].contains(&first.to_lowercase().as_str())
        && last.starts_with(char::is_alphabetic)
        && last.chars().count() > 2
    {
        return (*last).to_string();
    }
    if looks_like_version(base) {
        let mut directory = deleting_last_component(path);
        for _ in 0..5 {
            let name = last_component(directory);
            if name.is_empty() || name == "/" {
                break;
            }
            if !looks_like_version(name) && !["versions", "bin", "releases"].contains(&name.to_lowercase().as_str()) {
                return name.to_string();
            }
            directory = deleting_last_component(directory);
        }
    }
    base.to_string()
}

pub fn is_system_path(path: &str) -> bool {
    // Apple's own apps live under /System too, but they are apps a person launches.
    let under = |dirs: &[&str]| dirs.iter().any(|d| path.starts_with(d));
    path.is_empty()
        || (!under(&["/System/Applications/", "/System/Volumes/Preboot/Cryptexes/App/", "/System/Library/CoreServices/Finder.app/"])
            && under(&["/System/", "/usr/libexec/", "/usr/sbin/", "/sbin/", "/Library/Apple/", "/usr/bin/"]))
}

// MARK: - Sampler

struct Static {
    start: Date,
    name: String,
    path: String,
    responsible: Pid,
    user: String,
    is_system: bool,
    /// The owner it had when the kernel last refused its accounting. Another user's processes
    /// are refused every time, a third of all processes, so each is asked once, and again only
    /// if its owner changes (a process that sets its user ID).
    refused_as: Option<Uid>,
}

/// A counter's change a second over `seconds`; 0 when it went back, which a process's own
/// counts never do unless they are not its own.
pub fn counter_rate(now: u64, then: u64, seconds: f64) -> f64 {
    match now.checked_sub(then) {
        Some(change) if seconds > 0.0 => change as f64 / seconds,
        _ => 0.0,
    }
}

/// What stays the same for a process's life, read the first time it is seen: a number seen with
/// another start time is a new process. Returns whether it is new, and what is known of it.
fn remember<'a>(statics: &'a mut FastMap<Pid, Static>, info: &KinfoProc, my_uid: Uid) -> (bool, &'a mut Static) {
    let pid = info.pid;
    let entry = match statics.entry(pid) {
        Entry::Occupied(known) if (known.get().start - info.start).abs() < 0.001 => return (false, known.into_mut()),
        entry => entry,
    };
    let p = path(pid);
    let name = if pid == 0 {
        "kernel_task".to_string()
    } else if p.is_empty() {
        info.comm.clone()
    } else {
        display_name(&p)
    };
    let is_system = is_system_path(&p) || (info.uid != my_uid && info.uid < 500);
    let fixed = Static { start: info.start, name, path: p, responsible: responsible(pid), user: user_name(info.uid), is_system, refused_as: None };
    (true, entry.insert_entry(fixed).into_mut())
}

impl Static {
    /// The kernel's accounting for the process. One it refused is not asked again while it has
    /// the same owner.
    fn accounting(&mut self, info: &KinfoProc, my_uid: Uid) -> Option<Rusage> {
        if self.refused_as == Some(info.uid) {
            return None;
        }
        let read = rusage(info.pid);
        if read.is_none() && info.uid != my_uid {
            self.refused_as = Some(info.uid);
        }
        read
    }

    /// A sample of the process with what is known of it for life, and nothing measured yet.
    fn sample(&self, info: &KinfoProc) -> ProcessSample {
        let mut s = ProcessSample::blank(info.pid, &self.name, &self.path);
        s.ppid = info.ppid;
        s.responsible_pid = self.responsible;
        s.uid = info.uid;
        s.user = self.user.clone();
        s.start_time = info.start;
        s.is_suspended = info.stat == SSTOP;
        s.is_system = self.is_system;
        s
    }
}

#[derive(Clone, Copy)]
struct Counters {
    cpu_time: f64,
    disk_read: u64,
    disk_written: u64,
    energy: u64,
}

impl Counters {
    /// The counts in the kernel's accounting; `timebase` is nanoseconds a tick.
    fn of(u: &Rusage, timebase: f64) -> Self {
        Counters { cpu_time: (u.user_time + u.system_time) as f64 * timebase / 1e9, disk_read: u.diskio_bytesread, disk_written: u.diskio_byteswritten, energy: u.energy_nj }
    }

    /// Sets the sample's rates over the `interval` seconds since `prev`, unless the counts went
    /// back.
    fn rates_since(&self, prev: &Counters, interval: f64, s: &mut ProcessSample) {
        if self.cpu_time < prev.cpu_time {
            return;
        }
        s.cpu = (self.cpu_time - prev.cpu_time) / interval * 100.0;
        s.disk_read_rate = counter_rate(self.disk_read, prev.disk_read, interval);
        s.disk_write_rate = counter_rate(self.disk_written, prev.disk_written, interval);
        if self.energy >= prev.energy {
            s.energy_nj = self.energy - prev.energy;
            s.power = s.energy_nj as f64 / 1e9 / interval;
        }
    }
}

/// Counters of a process born during the stretch since the list was last read, all zero when it
/// started. Its first reading is then a whole stretch's work, not an unknown: None when it
/// started before that read (or there was no stretch), so it has no known past.
fn born_in_interval(start: Date, last_read: Date, interval: f64) -> Option<Counters> {
    (interval > 0.0 && start >= last_read).then_some(Counters { cpu_time: 0.0, disk_read: 0, disk_written: 0, energy: 0 })
}

#[derive(Clone, Copy)]
struct Restricted {
    cpu_time: f64,
    memory: u64,
    cpu: f64,
}

pub struct ProcessSampler {
    statics: FastMap<Pid, Static>,
    counters: FastMap<Pid, Counters>,
    restricted: FastMap<Pid, Restricted>,
    /// GPU time each process had used at the last reading, with its start time so a reused
    /// process number never inherits another process's total.
    gpu_times: FastMap<Pid, (Date, u64)>,
    /// When those GPU times were read. A rate is worked out over the time between two reads of
    /// its counter, not between two passes of the sampler, which can do other work first.
    gpu_read: Option<Date>,
    restricted_refreshed: Date,
    pub restricted_interval: f64,
    my_uid: Uid,
}

impl Default for ProcessSampler {
    fn default() -> Self {
        ProcessSampler {
            statics: FastMap::default(),
            counters: FastMap::default(),
            restricted: FastMap::default(),
            gpu_times: FastMap::default(),
            gpu_read: None,
            restricted_refreshed: DISTANT_PAST,
            restricted_interval: 3.5,
            my_uid: unsafe { libc::getuid() },
        }
    }
}

impl ProcessSampler {
    /// None when the process list could not be read: the caller keeps what it had.
    pub fn sample(&mut self, interval: f64, now: Date, network: &HashMap<Pid, (f64, f64)>) -> Option<ProcessSnapshot> {
        let list = list_all()?;
        self.refresh_restricted(now);

        let mut samples = Vec::with_capacity(list.len());
        let mut seen = fasthash::set_with_capacity(list.len());
        let mut next_counters = fasthash::map_with_capacity(list.len());
        let gpu_now = gputime::per_process();
        let mut next_gpu = fasthash::map_with_capacity(gpu_now.len());
        let gpu_read = sys::now();
        // Only a list read straight after the last one is a measured stretch: `interval` is 0 for
        // a first reading, or one after the counts were dropped.
        let gpu_seconds = if interval > 0.0 { self.gpu_read.map_or(0.0, |then| gpu_read - then) } else { 0.0 };
        let gpu_before = std::mem::take(&mut self.gpu_times);
        let mut gpu = gputime::Interval::new(&gpu_before, !gpu_now.is_empty(), gpu_seconds);
        let tb = timebase();

        for info in &list {
            let pid = info.pid;
            if pid < 0 || !seen.insert(pid) {
                continue;
            }
            let (fresh, fixed) = remember(&mut self.statics, info, self.my_uid);
            let mut s = fixed.sample(info);
            if let Some(u) = fixed.accounting(info, self.my_uid) {
                let current = Counters::of(&u, tb);
                s.memory = u.phys_footprint;
                // A number handed to a new process keeps nothing of the old one's counts.
                // One started since the last read had nothing at that read, so its first stretch
                // is measured from zero; any other new one has no known past.
                let before = if fresh { born_in_interval(info.start, now - interval, interval) } else { self.counters.get(&pid).copied() };
                if interval > 0.0 && let Some(prev) = before {
                    current.rates_since(&prev, interval, &mut s);
                }
                next_counters.insert(pid, current);
            } else {
                s.is_restricted = true;
                if let Some(f) = self.restricted.get(&pid) {
                    s.cpu = f.cpu;
                    s.memory = f.memory;
                }
            }

            if let Some(&(down, up)) = network.get(&pid) {
                s.net_in_rate = down;
                s.net_out_rate = up;
            }
            if let Some(&used) = gpu_now.get(&pid) {
                next_gpu.insert(pid, (info.start, used));
                if let Some(ns) = gpu.used(pid, info.start, used) {
                    s.gpu = gpu.percent(ns);
                }
            }
            samples.push(s);
        }

        self.counters = next_counters;
        let gpu_busy = gpu.busy();
        self.gpu_times = next_gpu;
        self.gpu_read = Some(gpu_read);
        if self.statics.len() > seen.len() + 256 {
            self.statics.retain(|k, _| seen.contains(k));
        }
        let apps = group(&samples);
        Some(ProcessSnapshot { processes: samples, apps, gpu_busy, read_at: now, interval })
    }

    /// The kernel only shares detailed accounting for our own processes. `ps` is setuid root, so
    /// its output fills in CPU time and memory for everything else without a privileged helper.
    fn refresh_restricted(&mut self, now: Date) {
        let elapsed = now - self.restricted_refreshed;
        if elapsed < self.restricted_interval {
            return;
        }
        self.restricted_refreshed = now;
        let rows = run_ps();
        if rows.is_empty() {
            return;
        }
        let mut next = fasthash::map_with_capacity(rows.len());
        for (pid, cpu_time, memory) in rows {
            let mut cpu = 0.0;
            if let Some(prev) = self.restricted.get(&pid) && elapsed < 60.0 && cpu_time >= prev.cpu_time {
                cpu = (cpu_time - prev.cpu_time) / elapsed * 100.0;
            }
            next.insert(pid, Restricted { cpu_time, memory, cpu });
        }
        self.restricted = next;
    }
}

fn run_ps() -> Vec<(Pid, f64, u64)> {
    let Some(text) = sys::run_text("/bin/ps", &["-axo", "pid=,time=,rss="]) else { return Vec::new() };
    text.lines().filter_map(parse_ps).collect()
}

pub fn parse_ps(line: &str) -> Option<(Pid, f64, u64)> {
    let mut f = line.split_whitespace();
    let (pid, time, rss) = (f.next()?, f.next()?, f.next()?);
    Some((pid.parse().ok()?, parse_cpu_time(time)?, rss.parse::<u64>().ok()?.saturating_mul(1024)))
}

/// Parses `ps` cumulative CPU time: `MM:SS.ss`, `HH:MM:SS.ss` or `D-HH:MM:SS.ss`.
pub fn parse_cpu_time(text: &str) -> Option<f64> {
    let (days, rest) = match text.split_once('-') {
        Some((days, rest)) => (days.parse::<f64>().ok()?, rest),
        None => (0.0, text),
    };
    let (seconds, parts) = rest.split(':').filter(|p| !p.is_empty()).try_fold((0.0, 0), |(s, n), p| Some((s * 60.0 + p.parse::<f64>().ok()?, n + 1)))?;
    (1..=3).contains(&parts).then_some(days * 86400.0 + seconds)
}

/// Rolls helper processes up into the app that is responsible for them.
pub fn group(processes: &[ProcessSample]) -> Vec<AppGroup> {
    let by_pid: FastMap<Pid, &ProcessSample> = processes.iter().map(|p| (p.pid, p)).collect();
    let mut slot_by_key: FastMap<String, usize> = fasthash::map_with_capacity(processes.len() / 2);
    // Each leader's slot, so its bundle and key are worked out once, not once per helper.
    let mut slot_by_leader: FastMap<Pid, usize> = fasthash::map_with_capacity(processes.len() / 2);
    let mut groups: Vec<AppGroup> = Vec::new();
    for process in processes {
        let leader = by_pid.get(&process.responsible_pid).copied().unwrap_or(process);
        let slot = *slot_by_leader.entry(leader.pid).or_insert_with(|| {
            let bundle = bundle_path(&leader.path);
            let key = bundle.clone().unwrap_or_else(|| if leader.path.is_empty() { format!("pid:{}", leader.pid) } else { leader.path.clone() });
            *slot_by_key.entry(key.clone()).or_insert_with(|| {
                let name = bundle.as_deref().map_or_else(|| leader.name.clone(), |b| deleting_extension(last_component(b)).to_string());
                groups.push(AppGroup { id: key, name, bundle_path: bundle, leader_pid: leader.pid, is_system: leader.is_system, start_time: leader.start_time, ..Default::default() });
                groups.len() - 1
            })
        });
        let Some(g) = groups.get_mut(slot) else { continue };
        g.pids.push(process.pid);
        // Suspended as soon as any of its processes is: that is what Resume has to undo.
        g.is_suspended |= process.is_suspended;
        if !process.is_restricted {
            g.measured_count += 1;
            g.energy_nj += process.energy_nj;
        }
        g.cpu += process.cpu;
        g.memory += process.memory;
        g.power += process.power;
        g.disk_rate += process.disk_read_rate + process.disk_write_rate;
        g.net_in_rate += process.net_in_rate;
        g.net_out_rate += process.net_out_rate;
        g.gpu = (g.gpu + process.gpu).min(100.0);
        if process.pid == leader.pid && process.start_time < g.start_time {
            g.start_time = process.start_time;
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_born_since_the_last_read_is_measured_from_zero() {
        let last = 1000.0;
        assert!(born_in_interval(1000.0, last, 2.0).is_some());
        assert!(born_in_interval(1001.5, last, 2.0).is_some());
        // Started before the last reading, or no stretch to measure over: no known past.
        assert!(born_in_interval(999.9, last, 2.0).is_none());
        assert!(born_in_interval(1001.0, last, 0.0).is_none());
        let now = Counters { cpu_time: 0.5, disk_read: 4096, disk_written: 0, energy: 3_000_000_000 };
        let mut s = ProcessSample::blank(1, "a", "/a");
        now.rates_since(&born_in_interval(1000.5, last, 2.0).unwrap(), 2.0, &mut s);
        assert_eq!(s.energy_nj, 3_000_000_000);
        assert!((s.power - 1.5).abs() < 1e-9 && (s.cpu - 25.0).abs() < 1e-9 && s.disk_read_rate == 2048.0);
    }
}
