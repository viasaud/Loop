//! Thin wrappers over the system calls Palm reads the Mac through: sysctl, the I/O Registry,
//! Mach host statistics, and running a system tool with a deadline.

#![allow(non_upper_case_globals, non_camel_case_types, reason = "names follow the C headers")]

use crate::cf::{self, CFAllocatorRef, CFMutableDictionaryRef, CFStringRef, CFTypeRef, Dict, Value};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// MARK: - Time

/// Seconds since 1970, the one clock every reading is stamped with.
pub type Date = f64;

pub fn now() -> Date {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// A date far in the past, for "never".
pub const DISTANT_PAST: Date = -62_135_596_800.0;

// MARK: - sysctl

pub mod sysctl {
    use super::{cf, c_void, c_int, errno};

    /// A number of four or eight bytes (the kernel's `int` or `long`), widened.
    pub fn int(name: &str) -> Option<i64> {
        let (value, size) = read(name, 0i64)?;
        Some(if size == 4 { i64::from(value as i32) } else { value })
    }

    pub fn string(name: &str) -> Option<String> {
        let bytes = bytes(name)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    pub fn bytes(name: &str) -> Option<Vec<u8>> {
        let c = cf::cstr(name);
        let mut size = 0usize;
        unsafe {
            if libc::sysctlbyname(c.as_ptr(), std::ptr::null_mut(), &raw mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size];
            if libc::sysctlbyname(c.as_ptr(), buf.as_mut_ptr().cast::<c_void>(), &raw mut size, std::ptr::null_mut(), 0) != 0 {
                return None;
            }
            buf.truncate(size);
            Some(buf)
        }
    }

    /// Reads a fixed-size value.
    pub fn value<T: Copy>(name: &str, initial: T) -> Option<T> {
        read(name, initial).map(|(value, _)| value)
    }

    /// A value and how many bytes the kernel filled in.
    fn read<T: Copy>(name: &str, initial: T) -> Option<(T, usize)> {
        let c = cf::cstr(name);
        let mut value = initial;
        let mut size = std::mem::size_of::<T>();
        let r = unsafe {
            libc::sysctlbyname(c.as_ptr(), (&raw mut value).cast::<c_void>(), &raw mut size, std::ptr::null_mut(), 0)
        };
        if r == 0 { Some((value, size)) } else { None }
    }

    /// A MIB-addressed read into a byte buffer, sized by a first call plus `headroom` bytes for
    /// entries that appear between the calls. If the table outgrew that (ENOMEM) it tries again
    /// with more room. None when the kernel won't say or has nothing.
    pub(crate) fn mib_bytes(mib: &mut [c_int], mut headroom: usize) -> Option<Vec<u8>> {
        let (ptr, len) = (mib.as_mut_ptr(), mib.len() as u32);
        for _ in 0..4 {
            let mut size = 0usize;
            let mut buf = unsafe {
                if libc::sysctl(ptr, len, std::ptr::null_mut(), &raw mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
                    return None;
                }
                vec![0u8; size + headroom]
            };
            size = buf.len();
            if unsafe { libc::sysctl(ptr, len, buf.as_mut_ptr().cast::<c_void>(), &raw mut size, std::ptr::null_mut(), 0) } == 0 {
                buf.truncate(size);
                return Some(buf);
            }
            if errno() != libc::ENOMEM {
                return None;
            }
            headroom = (headroom * 4).max(4096);
        }
        None
    }
}

/// `N` bytes of `buf` from `at`, for `u32::from_le_bytes(sys::rd(b, at))` and the like.
pub(crate) fn rd<const N: usize>(buf: &[u8], at: usize) -> [u8; N] {
    buf.get(at..at + N).and_then(|b| b.try_into().ok()).unwrap_or([0; N])
}

// MARK: - I/O Registry

pub(crate) type io_object_t = u32;
pub(crate) type kern_return_t = c_int;
pub(crate) const KERN_SUCCESS: kern_return_t = 0;
pub(crate) const kIOMainPortDefault: u32 = 0;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    pub(crate) fn IOServiceGetMatchingServices(port: u32, matching: CFMutableDictionaryRef, iter: *mut io_object_t) -> kern_return_t;
    pub fn IOServiceGetMatchingService(port: u32, matching: CFMutableDictionaryRef) -> io_object_t;
    pub(crate) fn IOIteratorNext(iter: io_object_t) -> io_object_t;
    pub fn IOObjectRelease(obj: io_object_t) -> kern_return_t;
    pub(crate) fn IORegistryEntryCreateCFProperties(
        entry: io_object_t,
        props: *mut CFMutableDictionaryRef,
        alloc: CFAllocatorRef,
        options: u32,
    ) -> kern_return_t;
    pub(crate) fn IORegistryEntryCreateCFProperty(entry: io_object_t, key: CFStringRef, alloc: CFAllocatorRef, options: u32) -> CFTypeRef;
    pub(crate) fn IORegistryEntryFromPath(port: u32, path: *const c_char) -> io_object_t;
    pub(crate) fn IORegistryEntryGetChildIterator(entry: io_object_t, plane: *const c_char, iter: *mut io_object_t) -> kern_return_t;
    pub fn IOServiceOpen(service: io_object_t, task: u32, kind: u32, connect: *mut io_object_t) -> kern_return_t;
    pub fn IOServiceClose(connect: io_object_t) -> kern_return_t;
    pub(crate) fn IOConnectCallStructMethod(
        connect: io_object_t,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> kern_return_t;
    pub(crate) fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    pub(crate) fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
    pub(crate) fn IOPSGetPowerSourceDescription(blob: CFTypeRef, source: CFTypeRef) -> CFTypeRef;
    pub(crate) fn IOPMCopyAssertionsByProcess(out: *mut CFTypeRef) -> kern_return_t;
}

pub mod ioreg {
    use super::{io_object_t, Dict, CFMutableDictionaryRef, IORegistryEntryCreateCFProperties, cf, KERN_SUCCESS, Value, IORegistryEntryCreateCFProperty, IOServiceMatching, IOServiceGetMatchingServices, kIOMainPortDefault, IOIteratorNext, IOObjectRelease, IORegistryEntryGetChildIterator, IOServiceGetMatchingService, IORegistryEntryFromPath};

    /// All properties of a registry entry.
    pub fn properties(entry: io_object_t) -> Dict {
        let mut props: CFMutableDictionaryRef = std::ptr::null_mut();
        unsafe {
            if IORegistryEntryCreateCFProperties(entry, &raw mut props, cf::kCFAllocatorDefault, 0) != KERN_SUCCESS {
                return Dict::new();
            }
            cf::Owned::new(props.cast_const()).and_then(|o| o.value().into_dict()).unwrap_or_default()
        }
    }

    pub fn property(entry: io_object_t, key: &str) -> Option<Value> {
        let k = cf::string(key);
        unsafe {
            cf::Owned::new(IORegistryEntryCreateCFProperty(entry, k.0, cf::kCFAllocatorDefault, 0)).map(|o| o.value())
        }
    }

    /// Visits every service matching an `IOKit` class name.
    pub fn for_each(class_name: &str, body: impl FnMut(io_object_t)) {
        let c = cf::cstr(class_name);
        unsafe {
            // The matching dictionary is consumed by the call.
            let matching = IOServiceMatching(c.as_ptr());
            let mut iter: io_object_t = 0;
            if matching.is_null() || IOServiceGetMatchingServices(kIOMainPortDefault, matching, &raw mut iter) != KERN_SUCCESS {
                return;
            }
            drain(iter, body);
        }
    }

    /// Visits each entry an iterator yields, releasing each and then the iterator.
    unsafe fn drain(iter: io_object_t, mut body: impl FnMut(io_object_t)) {
        unsafe {
            let mut entry = IOIteratorNext(iter);
            while entry != 0 {
                body(entry);
                IOObjectRelease(entry);
                entry = IOIteratorNext(iter);
            }
            IOObjectRelease(iter);
        }
    }

    /// Visits each child of an entry in a plane ("`IOService`", "`IODeviceTree`").
    pub(crate) fn for_each_child(entry: io_object_t, plane: &str, body: impl FnMut(io_object_t)) {
        let p = cf::cstr(plane);
        unsafe {
            let mut iter: io_object_t = 0;
            if IORegistryEntryGetChildIterator(entry, p.as_ptr(), &raw mut iter) != KERN_SUCCESS {
                return;
            }
            drain(iter, body);
        }
    }

    /// The first service a matching dictionary finds, released by the caller. The call consumes
    /// the dictionary; a null one (the matching call failed) gives None.
    pub(crate) fn first_match(matching: CFMutableDictionaryRef) -> Option<io_object_t> {
        if matching.is_null() {
            return None;
        }
        let entry = unsafe { IOServiceGetMatchingService(kIOMainPortDefault, matching) };
        (entry != 0).then_some(entry)
    }

    /// The single service matching a class name, released by the caller with `IOObjectRelease`.
    pub fn service(class_name: &str) -> io_object_t {
        let c = cf::cstr(class_name);
        unsafe { IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching(c.as_ptr())) }
    }

    pub(crate) fn from_path(path: &str) -> io_object_t {
        let c = cf::cstr(path);
        unsafe { IORegistryEntryFromPath(kIOMainPortDefault, c.as_ptr()) }
    }

    pub fn release(obj: io_object_t) {
        if obj != 0 {
            unsafe {
                IOObjectRelease(obj);
            }
        }
    }
}

// MARK: - Mach

pub(crate) type mach_port_t = u32;
pub(crate) type natural_t = u32;
pub(crate) type integer_t = i32;

pub(crate) const PROCESSOR_CPU_LOAD_INFO: c_int = 2;
pub(crate) const CPU_STATE_MAX: usize = 4;
pub(crate) const CPU_STATE_USER: usize = 0;
pub(crate) const CPU_STATE_SYSTEM: usize = 1;
pub(crate) const CPU_STATE_IDLE: usize = 2;
pub(crate) const CPU_STATE_NICE: usize = 3;
pub(crate) const HOST_VM_INFO64: c_int = 4;

/// The kernel's page counts, as `<mach/vm_statistics.h>` declares them in macOS 27 (revision
/// 6). An older kernel fills only the front of it and says how much in the count it hands back:
/// see `vm_revision`.
#[repr(C, align(8))]
#[derive(Default, Clone, Copy)]
pub struct vm_statistics64 {
    pub free_count: natural_t,
    pub active_count: natural_t,
    pub inactive_count: natural_t,
    pub wire_count: natural_t,
    pub zero_fill_count: u64,
    pub reactivations: u64,
    pub pageins: u64,
    pub pageouts: u64,
    pub faults: u64,
    pub cow_faults: u64,
    pub lookups: u64,
    pub hits: u64,
    pub purges: u64,
    pub purgeable_count: natural_t,
    pub speculative_count: natural_t,
    // Revision 1.
    pub decompressions: u64,
    pub compressions: u64,
    pub swapins: u64,
    pub swapouts: u64,
    pub compressor_page_count: natural_t,
    pub throttled_count: natural_t,
    pub external_page_count: natural_t,
    pub internal_page_count: natural_t,
    pub total_uncompressed_pages_in_compressor: u64,
    // Revision 2.
    pub swapped_count: u64,
    // Revision 3: memory tagging.
    pub total_tag_storage_pages: u64,
    pub nontag_pageable_tag_storage_pages: u64,
    pub nontag_wired_tag_storage_pages: u64,
    pub free_tag_storage_pages: u64,
    pub tag_storing_tag_storage_pages: u64,
    pub total_tagged_pages: u64,
    pub resident_tagged_pages: u64,
    pub compressed_tagged_pages: u64,
    pub tagged_compressions: u64,
    pub tagged_decompressions: u64,
    pub compressed_tag_storage_bytes: u64,
    // Revision 4.
    pub speculative_pages_created: u64,
    pub speculative_pages_activated: u64,
    // Revision 5.
    pub swap_count: u64,
    // Revision 6.
    pub empty_tag_storing_tag_storage_pages: u64,
    pub executable_count: u64,
    pub shared_region_count: u64,
    pub boot_stolen_count: u64,
    pub secluded_count: u64,
    pub active_internal_count: u64,
    pub inactive_internal_count: u64,
    pub active_external_count: u64,
    pub inactive_external_count: u64,
    pub purgeable_pageable_count: u64,
    pub purgeable_wired_count: u64,
    pub background_internal_count: u64,
    pub background_external_count: u64,
    pub donated_count: u64,
    pub realtime_count: u64,
    pub max_mem_count: u64,
    pub phantom_ghosts_found: u64,
    pub phantom_ghosts_added: u64,
}

const _: () = assert!(std::mem::size_of::<vm_statistics64>() == 416);

/// Which revision of `vm_statistics64` the kernel filled, from the count of 32-bit words it
/// handed back (`HOST_VM_INFO64_REV*_COUNT`).
pub fn vm_revision(words: u32) -> u8 {
    let offset = |o: usize| (o / 4) as u32;
    match words {
        w if w >= offset(std::mem::size_of::<vm_statistics64>()) => 6,
        w if w >= offset(std::mem::offset_of!(vm_statistics64, executable_count)) => 5,
        w if w >= offset(std::mem::offset_of!(vm_statistics64, swap_count)) => 4,
        w if w >= offset(std::mem::offset_of!(vm_statistics64, speculative_pages_created)) => 3,
        w if w >= offset(std::mem::offset_of!(vm_statistics64, total_tag_storage_pages)) => 2,
        w if w >= offset(std::mem::offset_of!(vm_statistics64, swapped_count)) => 1,
        _ => 0,
    }
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(crate) struct xsw_usage {
    pub xsu_total: u64,
    pub xsu_avail: u64,
    pub xsu_used: u64,
    pub xsu_pagesize: u32,
    pub xsu_encrypted: u32,
}

unsafe extern "C" {
    pub(crate) fn mach_host_self() -> mach_port_t;
    pub static mach_task_self_: mach_port_t;
    pub(crate) fn host_processor_info(
        host: mach_port_t,
        flavor: c_int,
        count: *mut natural_t,
        info: *mut *mut integer_t,
        info_count: *mut u32,
    ) -> kern_return_t;
    pub(crate) fn vm_deallocate(task: mach_port_t, address: usize, size: usize) -> kern_return_t;
    pub fn host_statistics64(host: mach_port_t, flavor: c_int, info: *mut integer_t, count: *mut u32) -> kern_return_t;
    pub(crate) fn host_page_size(host: mach_port_t, size: *mut usize) -> kern_return_t;
    pub(crate) fn mach_timebase_info(info: *mut [u32; 2]) -> kern_return_t;
}

// MARK: - Running a tool

/// Runs a system tool and returns what it printed. A tool that has not finished within
/// `timeout` is stopped and counts as having printed nothing, so one stuck helper can never hold
/// up every reading that queues behind it. Only a tool that exited of its own accord is
/// believed, whatever its exit status.
pub fn run_tool(path: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    let (pid, output) = spawn_piped(path, args)?;
    let child = Child { pid, deadline: Instant::now() + timeout };
    let data = child.output(&output)?;
    child.exited().then_some(data)
}

/// A file descriptor, closed when dropped.
struct Fd(c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        unsafe { libc::close(self.0) };
    }
}

/// Starts a tool with its output on a pipe and nothing on its input or errors, sharing none of
/// Palm's other descriptors. Returns its process and the pipe's reading end.
#[allow(clippy::disallowed_methods, reason = "The pipe's ends stay out of other children: POSIX_SPAWN_CLOEXEC_DEFAULT below.")]
fn spawn_piped(path: &str, args: &[&str]) -> Option<(libc::pid_t, Fd)> {
    unsafe extern "C" {
        fn _NSGetEnviron() -> *mut *const *mut c_char;
    }
    unsafe {
        let mut ends = [-1 as c_int; 2];
        if libc::pipe(ends.as_mut_ptr()) != 0 {
            return None;
        }
        let (read_end, write_end) = (Fd(ends[0]), ends[1]);

        let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
        let mut attributes: libc::posix_spawnattr_t = std::ptr::null_mut();
        libc::posix_spawn_file_actions_init(&raw mut actions);
        libc::posix_spawnattr_init(&raw mut attributes);
        let devnull = cf::cstr("/dev/null");
        libc::posix_spawn_file_actions_addopen(&raw mut actions, 0, devnull.as_ptr(), libc::O_RDONLY, 0);
        libc::posix_spawn_file_actions_adddup2(&raw mut actions, write_end, 1);
        libc::posix_spawn_file_actions_addopen(&raw mut actions, 2, devnull.as_ptr(), libc::O_WRONLY, 0);
        libc::posix_spawnattr_setflags(&raw mut attributes, 0x4000 /* POSIX_SPAWN_CLOEXEC_DEFAULT */);

        let path_c = cf::cstr(path);
        let owned: Vec<std::ffi::CString> = std::iter::once(path).chain(args.iter().copied()).map(cf::cstr).collect();
        let mut argv: Vec<*mut c_char> = owned.iter().map(|s| s.as_ptr().cast_mut()).collect();
        argv.push(std::ptr::null_mut());
        let mut pid: libc::pid_t = 0;
        let spawned = libc::posix_spawn(&raw mut pid, path_c.as_ptr(), &raw const actions, &raw const attributes, argv.as_ptr(), *_NSGetEnviron());
        libc::posix_spawn_file_actions_destroy(&raw mut actions);
        libc::posix_spawnattr_destroy(&raw mut attributes);
        libc::close(write_end);
        (spawned == 0).then_some((pid, read_end))
    }
}

/// A tool `run_tool` started, and the moment it must have finished by.
struct Child {
    pid: libc::pid_t,
    deadline: Instant,
}

impl Child {
    /// Milliseconds left until the deadline, rounded up, for `poll`; 0 once it has passed.
    fn remaining(&self) -> c_int {
        let now = Instant::now();
        if now >= self.deadline { 0 } else { ((self.deadline - now).as_millis() as i64 + 1).min(i64::from(i32::MAX)) as c_int }
    }

    /// Stops the tool and collects it: it ran past its deadline.
    fn abandon(&self) {
        unsafe {
            libc::kill(self.pid, libc::SIGKILL);
            let mut status = 0;
            while libc::waitpid(self.pid, &raw mut status, 0) == -1 && errno() == libc::EINTR {}
        }
    }

    /// Everything the tool printed to `pipe` until it closed it; None, with the tool stopped,
    /// if that takes past the deadline.
    fn output(&self, pipe: &Fd) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut fd = libc::pollfd { fd: pipe.0, events: libc::POLLIN, revents: 0 };
            let wait = self.remaining();
            let ready = if wait > 0 { unsafe { libc::poll(&raw mut fd, 1, wait) } } else { 0 };
            if ready < 0 && errno() == libc::EINTR {
                continue;
            }
            if ready <= 0 {
                self.abandon();
                return None;
            }
            let count = unsafe { libc::read(pipe.0, chunk.as_mut_ptr().cast::<c_void>(), chunk.len()) };
            if count < 0 && errno() == libc::EINTR {
                continue;
            }
            if count <= 0 {
                return Some(data);
            }
            data.extend_from_slice(&chunk[..count as usize]);
        }
    }

    /// Waits for the tool to end, stopping it at the deadline. Whether it exited of its own
    /// accord rather than by a signal.
    fn exited(&self) -> bool {
        let mut status = 0;
        loop {
            let result = unsafe { libc::waitpid(self.pid, &raw mut status, libc::WNOHANG) };
            if result == self.pid {
                return status & 0x7f == 0;
            }
            if result == -1 && errno() != libc::EINTR {
                return false;
            }
            if self.remaining() <= 0 {
                self.abandon();
                return false;
            }
            unsafe { libc::usleep(500) };
        }
    }
}

/// Locks a mutex, taking its data back even if another thread panicked while holding it.
pub fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Starts a thread with a name, which `sample`, Instruments and crash reports then show. Like
/// `std::thread::spawn`, it panics only if the system can't make a thread at all.
#[expect(clippy::expect_used, reason = "like std::thread::spawn, there is nothing to run on without a thread")]
pub fn spawn<T: Send + 'static>(name: &str, f: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
    std::thread::Builder::new().name(name.into()).spawn(f).expect("the system made no thread")
}

/// Runs a tool with a three-second deadline and returns its output as text.
pub(crate) fn run_text(path: &str, args: &[&str]) -> Option<String> {
    run_tool(path, args, Duration::from_secs(3)).map(|d| String::from_utf8_lossy(&d).into_owned())
}

pub(crate) fn errno() -> c_int {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// An advisory lock on a file beside `path` (`path.lock`), held until dropped. It marks the one
/// copy of Palm allowed to write that file.
pub(crate) struct FileLock(c_int);

impl FileLock {
    /// None when another process holds it, or the lock file can't be made.
    #[allow(clippy::disallowed_methods, reason = "Opened with O_CLOEXEC.")]
    pub fn take(path: &std::path::Path) -> Option<FileLock> {
        let name = cf::cstr(&format!("{}.lock", path.display()));
        let fd = unsafe { libc::open(name.as_ptr(), libc::O_CREAT | libc::O_RDWR | libc::O_CLOEXEC, 0o644) };
        if fd < 0 {
            return None;
        }
        if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            unsafe { libc::close(fd) };
            return None;
        }
        Some(FileLock(fd))
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        unsafe { libc::close(self.0) };
    }
}

/// Hands memory the allocator holds free back to macOS. A one-off job (reading the power log,
/// summing a week of history) can leave tens of megabytes freed but still counted against Palm.
pub fn trim_heap() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    }
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

/// Writes a file whole, through a temporary file beside it, so a reader never sees half of it.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> bool {
    let tmp = path.with_file_name(format!(".{}.tmp", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, data)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    let ok = write().is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
    }
    ok
}

/// What a JSON file holds, or None when it is missing or isn't that.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Writes `value` as a JSON file, whole (see `write_atomic`).
pub fn write_json<T: serde::Serialize>(path: &std::path::Path, value: &T) {
    if let Ok(data) = serde_json::to_vec(value) {
        write_atomic(path, &data);
    }
}

/// A random (version 4) UUID, in capitals as Foundation writes it.
pub fn new_uuid() -> String {
    let mut b = [0u8; 16];
    unsafe { libc::arc4random_buf(b.as_mut_ptr().cast::<c_void>(), 16) };
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    uuid_text(&b)
}

/// Sixteen bytes as Foundation writes a UUID: hex in capitals, grouped 8-4-4-4-12.
pub(crate) fn uuid_text(b: &[u8; 16]) -> String {
    let h: Vec<String> = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat())
}

/// The home directory of the person running Palm.
pub fn home_dir() -> String {
    if let Ok(h) = std::env::var("HOME") && !h.is_empty() {
        return h;
    }
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if !pw.is_null() && !(*pw).pw_dir.is_null() {
            return CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned();
        }
    }
    "/".into()
}

/// The user name for a uid, cached by the caller where it matters.
pub(crate) fn user_name(uid: u32) -> String {
    unsafe {
        let pw = libc::getpwuid(uid);
        if !pw.is_null() && !(*pw).pw_name.is_null() {
            return CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned();
        }
    }
    uid.to_string()
}

/// Number of logical processors.
pub fn processor_count() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get)
}

pub fn physical_memory() -> u64 {
    sysctl::int("hw.memsize").unwrap_or(0) as u64
}

/// The person Palm runs as.
pub fn user_id() -> u32 {
    unsafe { libc::getuid() }
}
