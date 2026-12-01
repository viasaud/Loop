//! Low-level process queries shared by the sampler and the developer tools,
//! and the sampler that turns them into per-process and per-app figures.

use crate::gputime;
use crate::models::{AppGroup, Pid, ProcessSample, ProcessSnapshot, Uid};
use crate::sys::{self, sysctl, Date, DISTANT_PAST};
use std::collections::{HashMap, HashSet};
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
const P_TRANSLATED: i32 = 0x20000;

fn rd<const N: usize>(buf: &[u8], at: usize) -> [u8; N] {
    buf[at..at + N].try_into().unwrap()
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_ne_bytes(rd(b, at))
}
fn i64_at(b: &[u8], at: usize) -> i64 {
    i64::from_ne_bytes(rd(b, at))
}
fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_ne_bytes(rd(b, at))
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(rd(b, at))
}
fn cstr_at(b: &[u8], at: usize, max: usize) -> String {
    let end = (at + max).min(b.len());
    let s = &b[at..end];
    let len = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..len]).into_owned()
}

/// One row of the kernel's process table.
#[derive(Clone)]
pub struct KinfoProc {
    pub pid: Pid,
    pub ppid: Pid,
    pub uid: Uid,
    pub start: Date,
    pub stat: u8,
    pub flag: i32,
    pub comm: String,
}

/// Every process, or None if the kernel would not say. Processes that appear between the two
/// calls can overflow the buffer (a build forking by the hundred), so it is tried again with
/// more room rather than reported as a Mac with nothing running.
pub fn list_all() -> Option<Vec<KinfoProc>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let mut headroom = 64usize;
    for _ in 0..4 {
        let mut size = 0usize;
        unsafe {
            if libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
                return None;
            }
            let capacity = size / KINFO_PROC_SIZE + headroom;
            let mut buf = vec![0u8; capacity * KINFO_PROC_SIZE];
            size = buf.len();
            if libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr() as *mut c_void, &mut size, std::ptr::null_mut(), 0) == 0 {
                let n = size / KINFO_PROC_SIZE;
                return Some(
                    (0..n)
                        .map(|i| {
                            let b = &buf[i * KINFO_PROC_SIZE..(i + 1) * KINFO_PROC_SIZE];
                            KinfoProc {
                                start: i64_at(b, 0) as f64 + i32_at(b, 8) as f64 / 1_000_000.0,
                                flag: i32_at(b, 32),
                                stat: b[36],
                                pid: i32_at(b, 40),
                                comm: cstr_at(b, 243, 17),
                                uid: u32_at(b, 420),
                                ppid: i32_at(b, 560),
                            }
                        })
                        .collect(),
                );
            }
            if sys::errno() != libc::ENOMEM {
                return None;
            }
        }
        headroom *= 4;
    }
    None
}

pub fn timebase() -> f64 {
    static T: OnceLock<f64> = OnceLock::new();
    *T.get_or_init(|| {
        let mut info = [0u32; 2];
        unsafe { sys::mach_timebase_info(&mut info) };
        if info[1] == 0 { 1.0 } else { info[0] as f64 / info[1] as f64 }
    })
}

pub fn path(pid: Pid) -> String {
    let mut buf = vec![0u8; 1024 * 4];
    let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
    if n > 0 { String::from_utf8_lossy(&buf[..n as usize]).into_owned() } else { String::new() }
}

/// A process's short name, from the kernel. Empty when it has gone.
pub fn name(pid: Pid) -> String {
    let mut buf = vec![0u8; 16 * 2 + 1];
    let n = unsafe { proc_name(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
    if n > 0 { String::from_utf8_lossy(&buf[..n as usize]).into_owned() } else { String::new() }
}

/// The parts of `rusage_info_v6` Velm reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rusage {
    pub user_time: u64,
    pub system_time: u64,
    pub pkg_idle_wkups: u64,
    pub interrupt_wkups: u64,
    pub phys_footprint: u64,
    pub diskio_bytesread: u64,
    pub diskio_byteswritten: u64,
    pub lifetime_max_phys_footprint: u64,
    pub energy_nj: u64,
}

pub fn rusage(pid: Pid) -> Option<Rusage> {
    let mut b = [0u8; RUSAGE_V6_SIZE];
    if unsafe { proc_pid_rusage(pid, 6, b.as_mut_ptr() as *mut c_void) } != 0 {
        return None;
    }
    Some(Rusage {
        user_time: u64_at(&b, 16),
        system_time: u64_at(&b, 24),
        pkg_idle_wkups: u64_at(&b, 32),
        interrupt_wkups: u64_at(&b, 40),
        phys_footprint: u64_at(&b, 72),
        diskio_bytesread: u64_at(&b, 144),
        diskio_byteswritten: u64_at(&b, 152),
        lifetime_max_phys_footprint: u64_at(&b, 240),
        energy_nj: u64_at(&b, 336),
    })
}

pub fn responsible(pid: Pid) -> Pid {
    let r = unsafe { responsibility_get_pid_responsible_for_pid(pid) };
    if r > 0 { r } else { pid }
}

pub fn working_directory(pid: Pid) -> Option<String> {
    let mut b = vec![0u8; 2352];
    let n = unsafe { proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, b.as_mut_ptr() as *mut c_void, b.len() as c_int) };
    if n != b.len() as c_int {
        return None;
    }
    let p = cstr_at(&b, 152, 1024);
    if p.is_empty() { None } else { Some(p) }
}

/// A process's arguments. macOS hands back the arguments and the environment in one block;
/// only the arguments are decoded, and the rest is discarded with the buffer.
pub fn arguments(pid: Pid) -> Vec<String> {
    let mut mib = [libc::CTL_KERN, 49 /* KERN_PROCARGS2 */, pid];
    let Some(buffer) = sysctl::mib_bytes(&mut mib) else { return Vec::new() };
    parse_procargs(&buffer)
}

pub fn parse_procargs(buffer: &[u8]) -> Vec<String> {
    let size = buffer.len();
    if size <= 4 {
        return Vec::new();
    }
    let argc = i32_at(buffer, 0).max(0) as usize;
    let mut i = 4;
    // Skip the executable path and the NUL padding that follows it.
    while i < size && buffer[i] != 0 {
        i += 1;
    }
    while i < size && buffer[i] == 0 {
        i += 1;
    }
    let mut args = Vec::new();
    while i < size && args.len() < argc {
        let start = i;
        while i < size && buffer[i] != 0 {
            i += 1;
        }
        args.push(String::from_utf8_lossy(&buffer[start..i]).into_owned());
        i += 1;
    }
    args
}

/// (descriptor, type) for each open file descriptor.
pub fn file_descriptors(pid: Pid) -> Vec<(i32, u32)> {
    let size = unsafe { proc_pidinfo(pid, PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if size <= 0 {
        return Vec::new();
    }
    let mut b = vec![0u8; size as usize + 8 * 8];
    let used = unsafe { proc_pidinfo(pid, PROC_PIDLISTFDS, 0, b.as_mut_ptr() as *mut c_void, b.len() as c_int) };
    if used <= 0 {
        return Vec::new();
    }
    (0..used as usize / 8).map(|i| (i32_at(&b, i * 8), u32_at(&b, i * 8 + 4))).collect()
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
    let mut result = Vec::new();
    for (fd, kind) in file_descriptors(pid) {
        if kind != PROX_FDTYPE_SOCKET {
            continue;
        }
        let mut b = vec![0u8; 792];
        let n = unsafe { proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, b.as_mut_ptr() as *mut c_void, 792) };
        if n != 792 || i32_at(&b, 256) != SOCKINFO_TCP || i32_at(&b, 344) != TSI_S_LISTEN {
            continue;
        }
        let port = u16::from_be((i32_at(&b, 268) as u32 & 0xffff) as u16);
        if port == 0 {
            continue;
        }
        let vflag = b[288];
        let is_v6 = vflag & INI_IPV6 != 0 && vflag & INI_IPV4 == 0;
        let local_only = if is_v6 { is_loopback_v6(&b[312..328]) } else { is_loopback_v4(u32_at(&b, 324)) };
        let address = if is_v6 { address_v6(&b[312..328]) } else { address_v4(&b[324..328]) };
        result.push(ListeningSocket { port, local_only, ipv6: is_v6, address });
    }
    result
}

/// An IPv4 address in network byte order, or `*` for INADDR_ANY.
pub fn address_v4(bytes: &[u8]) -> String {
    if bytes.len() != 4 || bytes.iter().all(|&b| b == 0) {
        return "*".into();
    }
    std::net::Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]).to_string()
}

/// An IPv6 address in brackets, or `*` for in6addr_any. A mapped IPv4 address is written as IPv4.
pub fn address_v6(bytes: &[u8]) -> String {
    let Ok(octets) = <[u8; 16]>::try_from(bytes) else { return "*".into() };
    if octets.iter().all(|&b| b == 0) {
        return "*".into();
    }
    let ip = std::net::Ipv6Addr::from(octets);
    match ip.to_ipv4_mapped() {
        Some(v4) => v4.to_string(),
        None => format!("[{ip}]"),
    }
}

/// True for an address only this Mac can reach: anything in 127.0.0.0/8. The address is in
/// network byte order, as the kernel stores it, so its first byte is the low one here.
pub fn is_loopback_v4(address: u32) -> bool {
    address & 0xff == 127
}

/// True for `::1`, and for an IPv4 loopback address written as IPv6 (`::ffff:127.x.x.x`).
pub fn is_loopback_v6(bytes: &[u8]) -> bool {
    if bytes.len() != 16 {
        return false;
    }
    if bytes[..15].iter().all(|&b| b == 0) && bytes[15] == 1 {
        return true;
    }
    bytes[..10].iter().all(|&b| b == 0) && bytes[10] == 0xff && bytes[11] == 0xff && bytes[12] == 127
}

pub fn user_name(uid: Uid) -> String {
    static NAMES: OnceLock<Mutex<HashMap<Uid, String>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap();
    names.entry(uid).or_insert_with(|| sys::user_name(uid)).clone()
}

/// The outermost `.app` bundle that contains an executable, if any.
pub fn bundle_path(executable: &str) -> Option<String> {
    executable.find(".app/").map(|i| format!("{}.app", &executable[..i]))
}

pub fn last_component(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return if path.starts_with('/') { "/" } else { "" };
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

pub fn deleting_last_component(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => trimmed[..i].into(),
        None => String::new(),
    }
}

pub fn deleting_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

/// The name to show for an executable. Tools installed as `…/claude/versions/2.1.332` are
/// named after the tool, not the version number that happens to be the file name.
pub fn display_name(path: &str) -> String {
    let base = last_component(path).to_string();
    let looks_like_version =
        |t: &str| t.chars().next().is_some_and(|c| c.is_numeric()) && t.chars().all(|c| c.is_numeric() || c == '.');
    // Helpers named by bundle identifier ("com.apple.quicklook.ThumbnailsAgent") read better by
    // their last part.
    let parts: Vec<&str> = base.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 3 && ["com", "org", "net", "io", "app", "dev"].contains(&parts[0].to_lowercase().as_str()) {
        let last = parts[parts.len() - 1];
        if last.chars().next().is_some_and(|c| c.is_alphabetic()) && last.chars().count() > 2 {
            return last.to_string();
        }
    }
    if !looks_like_version(&base) {
        return base;
    }
    let mut directory = deleting_last_component(path);
    for _ in 0..5 {
        let name = last_component(&directory).to_string();
        if name.is_empty() || name == "/" {
            break;
        }
        if !looks_like_version(&name) && !["versions", "bin", "releases"].contains(&name.to_lowercase().as_str()) {
            return name;
        }
        directory = deleting_last_component(&directory);
    }
    base
}

pub fn is_system_path(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    // Apple's own apps live under /System too, but they are apps a person launches.
    for keep in ["/System/Applications/", "/System/Volumes/Preboot/Cryptexes/App/", "/System/Library/CoreServices/Finder.app/"] {
        if path.starts_with(keep) {
            return false;
        }
    }
    ["/System/", "/usr/libexec/", "/usr/sbin/", "/sbin/", "/Library/Apple/", "/usr/bin/"].iter().any(|p| path.starts_with(p))
}

// MARK: - Sampler

struct Static {
    start: Date,
    name: String,
    path: String,
    responsible: Pid,
    user: String,
    is_system: bool,
}

#[derive(Clone, Copy)]
struct Counters {
    cpu_time: f64,
    disk_read: u64,
    disk_written: u64,
    energy: u64,
    wakeups: u64,
}

#[derive(Clone, Copy)]
struct Restricted {
    cpu_time: f64,
    memory: u64,
    cpu: f64,
}

pub struct ProcessSampler {
    statics: HashMap<Pid, Static>,
    counters: HashMap<Pid, Counters>,
    restricted: HashMap<Pid, Restricted>,
    /// GPU time each process had used at the last reading, with its start time so a reused
    /// process number never inherits another process's total.
    gpu_times: HashMap<Pid, (Date, u64)>,
    restricted_refreshed: Date,
    pub restricted_interval: f64,
    my_uid: Uid,
}

impl Default for ProcessSampler {
    fn default() -> Self {
        ProcessSampler {
            statics: HashMap::new(),
            counters: HashMap::new(),
            restricted: HashMap::new(),
            gpu_times: HashMap::new(),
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
        let mut seen: HashSet<Pid> = HashSet::with_capacity(list.len());
        let mut next_counters = HashMap::with_capacity(list.len());
        let gpu_now = gputime::per_process();
        let mut next_gpu = HashMap::new();
        let tb = timebase();

        for info in &list {
            let pid = info.pid;
            if pid < 0 || !seen.insert(pid) {
                continue;
            }
            let start = info.start;
            let uid = info.uid;
            let fresh = match self.statics.get(&pid) {
                Some(known) => (known.start - start).abs() >= 0.001,
                None => true,
            };
            if fresh {
                let p = path(pid);
                let name = if pid == 0 {
                    "kernel_task".to_string()
                } else if p.is_empty() {
                    info.comm.clone()
                } else {
                    display_name(&p)
                };
                let is_system = is_system_path(&p) || (uid != self.my_uid && uid < 500);
                self.statics.insert(
                    pid,
                    Static { start, name, path: p, responsible: responsible(pid), user: user_name(uid), is_system },
                );
            }
            let fixed = &self.statics[&pid];

            let mut s = ProcessSample::blank(pid, &fixed.name, &fixed.path);
            s.ppid = info.ppid;
            s.responsible_pid = fixed.responsible;
            s.uid = uid;
            s.user = fixed.user.clone();
            s.start_time = start;
            s.is_suspended = info.stat == SSTOP;
            s.is_translated = info.flag & P_TRANSLATED != 0;
            s.is_system = fixed.is_system;

            if let Some(u) = rusage(pid) {
                let cpu_time = (u.user_time + u.system_time) as f64 * tb / 1e9;
                let current = Counters {
                    cpu_time,
                    disk_read: u.diskio_bytesread,
                    disk_written: u.diskio_byteswritten,
                    energy: u.energy_nj,
                    wakeups: u.pkg_idle_wkups + u.interrupt_wkups,
                };
                next_counters.insert(pid, current);
                s.cpu_time = cpu_time;
                s.memory = u.phys_footprint;
                s.peak_memory = u.lifetime_max_phys_footprint;
                s.disk_read = u.diskio_bytesread;
                s.disk_written = u.diskio_byteswritten;
                if let Some(prev) = self.counters.get(&pid) && interval > 0.0 && current.cpu_time >= prev.cpu_time {
                    s.cpu = (current.cpu_time - prev.cpu_time) / interval * 100.0;
                    s.disk_read_rate = current.disk_read.wrapping_sub(prev.disk_read) as f64 / interval;
                    s.disk_write_rate = current.disk_written.wrapping_sub(prev.disk_written) as f64 / interval;
                    if current.energy >= prev.energy {
                        s.power = (current.energy - prev.energy) as f64 / 1e9 / interval;
                    }
                    if current.wakeups >= prev.wakeups {
                        s.wakeups = (current.wakeups - prev.wakeups) as f64 / interval;
                    }
                }
            } else {
                s.is_restricted = true;
                if let Some(f) = self.restricted.get(&pid) {
                    s.cpu = f.cpu;
                    s.memory = f.memory;
                    s.cpu_time = f.cpu_time;
                }
            }

            if let Some(&(down, up)) = network.get(&pid) {
                s.net_in_rate = down;
                s.net_out_rate = up;
            }
            if let Some(&used) = gpu_now.get(&pid) {
                next_gpu.insert(pid, (start, used));
                if let Some(&(pstart, pns)) = self.gpu_times.get(&pid) && pstart == start && used >= pns && interval > 0.0 {
                    // Several queues can run at once, so the raw figure can pass 100; the GPU itself can't.
                    s.gpu = ((used - pns) as f64 / (interval * 1e9) * 100.0).min(100.0);
                }
            }
            samples.push(s);
        }

        self.counters = next_counters;
        self.gpu_times = next_gpu;
        if self.statics.len() > seen.len() + 256 {
            self.statics.retain(|k, _| seen.contains(k));
        }
        let apps = group(&samples);
        Some(ProcessSnapshot { processes: samples, apps })
    }

    /// The kernel only shares detailed accounting for our own processes. `ps` is setuid root, so
    /// its output fills in CPU time and memory for everything else without a privileged helper.
    fn refresh_restricted(&mut self, now: Date) {
        let elapsed = now - self.restricted_refreshed;
        if elapsed < self.restricted_interval {
            return;
        }
        let rows = run_ps();
        if rows.is_empty() {
            return;
        }
        let mut next = HashMap::with_capacity(rows.len());
        for (pid, cpu_time, memory) in rows {
            let mut cpu = 0.0;
            if let Some(prev) = self.restricted.get(&pid) && elapsed < 60.0 && cpu_time >= prev.cpu_time {
                cpu = (cpu_time - prev.cpu_time) / elapsed * 100.0;
            }
            next.insert(pid, Restricted { cpu_time, memory, cpu });
        }
        self.restricted = next;
        self.restricted_refreshed = now;
    }
}

fn run_ps() -> Vec<(Pid, f64, u64)> {
    let Some(text) = sys::run_text("/bin/ps", &["-axo", "pid=,time=,rss="]) else { return Vec::new() };
    text.lines().filter_map(parse_ps).collect()
}

pub fn parse_ps(line: &str) -> Option<(Pid, f64, u64)> {
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 3 {
        return None;
    }
    let pid: Pid = f[0].parse().ok()?;
    let rss: u64 = f[2].parse().ok()?;
    Some((pid, parse_cpu_time(f[1])?, rss * 1024))
}

/// Parses `ps` cumulative CPU time: `MM:SS.ss`, `HH:MM:SS.ss` or `D-HH:MM:SS.ss`.
pub fn parse_cpu_time(text: &str) -> Option<f64> {
    let (days, rest) = match text.find('-') {
        Some(i) => (text[..i].parse::<f64>().ok()?, &text[i + 1..]),
        None => (0.0, text),
    };
    let parts: Vec<&str> = rest.split(':').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut seconds = 0.0;
    for p in parts {
        seconds = seconds * 60.0 + p.parse::<f64>().ok()?;
    }
    Some(days * 86400.0 + seconds)
}

/// Rolls helper processes up into the app that is responsible for them.
pub fn group(processes: &[ProcessSample]) -> Vec<AppGroup> {
    let index_by_pid: HashMap<Pid, usize> = processes.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    // Where each group is: by the process that leads it, so the path is taken apart once per
    // leader rather than once per process, and by its key, for an app that has several leaders.
    let mut slot_by_leader: HashMap<Pid, usize> = HashMap::new();
    let mut slot_by_key: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<AppGroup> = Vec::new();
    for process in processes {
        let leader_index = index_by_pid.get(&process.responsible_pid).copied();
        let leader_pid = if leader_index.is_none() { process.pid } else { process.responsible_pid };
        let slot = match slot_by_leader.get(&leader_pid) {
            Some(&s) => s,
            None => {
                let leader = leader_index.map(|i| &processes[i]).unwrap_or(process);
                let bundle = bundle_path(&leader.path);
                let key = bundle.clone().unwrap_or_else(|| {
                    if leader.path.is_empty() { format!("pid:{}", leader.pid) } else { leader.path.clone() }
                });
                let s = match slot_by_key.get(&key) {
                    Some(&s) => s,
                    None => {
                        let name = match &bundle {
                            Some(b) => deleting_extension(last_component(b)).to_string(),
                            None => leader.name.clone(),
                        };
                        let s = groups.len();
                        slot_by_key.insert(key.clone(), s);
                        groups.push(AppGroup {
                            id: key,
                            name,
                            bundle_path: bundle,
                            leader_pid: leader.pid,
                            pids: Vec::new(),
                            cpu: 0.0,
                            memory: 0,
                            power: 0.0,
                            disk_rate: 0.0,
                            net_in_rate: 0.0,
                            net_out_rate: 0.0,
                            is_system: leader.is_system,
                            is_suspended: false,
                            start_time: leader.start_time,
                            measured_count: 0,
                            gpu: 0.0,
                        });
                        s
                    }
                };
                slot_by_leader.insert(leader_pid, s);
                s
            }
        };
        let g = &mut groups[slot];
        g.pids.push(process.pid);
        // Suspended as soon as any of its processes is: that is what Resume has to undo.
        if process.is_suspended {
            g.is_suspended = true;
        }
        if !process.is_restricted {
            g.measured_count += 1;
        }
        g.cpu += process.cpu;
        g.memory += process.memory;
        g.power += process.power;
        g.disk_rate += process.disk_read_rate + process.disk_write_rate;
        g.net_in_rate += process.net_in_rate;
        g.net_out_rate += process.net_out_rate;
        g.gpu = (g.gpu + process.gpu).min(100.0);
        if process.pid == leader_pid && process.start_time < g.start_time {
            g.start_time = process.start_time;
        }
    }
    groups
}
