//! Thin wrappers over the system calls Velm reads the Mac through: sysctl, the I/O Registry,
//! Mach host statistics, and running a system tool with a deadline.

#![allow(non_upper_case_globals, non_camel_case_types)]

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
    use super::*;

    pub fn int(name: &str) -> Option<i64> {
        let c = cf::cstr(name);
        let mut value: i64 = 0;
        let mut size = std::mem::size_of::<i64>();
        let r = unsafe {
            libc::sysctlbyname(c.as_ptr(), &mut value as *mut i64 as *mut c_void, &mut size, std::ptr::null_mut(), 0)
        };
        if r != 0 {
            return None;
        }
        if size == 4 { Some(value as i32 as i64) } else { Some(value) }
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
            if libc::sysctlbyname(c.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size];
            if libc::sysctlbyname(c.as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut size, std::ptr::null_mut(), 0) != 0 {
                return None;
            }
            buf.truncate(size);
            Some(buf)
        }
    }

    /// Reads a fixed-size value.
    pub fn value<T: Copy>(name: &str, initial: T) -> Option<T> {
        let c = cf::cstr(name);
        let mut value = initial;
        let mut size = std::mem::size_of::<T>();
        let r = unsafe {
            libc::sysctlbyname(c.as_ptr(), &mut value as *mut T as *mut c_void, &mut size, std::ptr::null_mut(), 0)
        };
        if r == 0 { Some(value) } else { None }
    }

    /// A MIB-addressed read into a byte buffer, for the process tables.
    pub fn mib_bytes(mib: &mut [c_int]) -> Option<Vec<u8>> {
        unsafe {
            let mut size = 0usize;
            if libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 {
                return None;
            }
            let mut buf = vec![0u8; size];
            if libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, buf.as_mut_ptr() as *mut c_void, &mut size, std::ptr::null_mut(), 0) != 0 {
                return None;
            }
            buf.truncate(size);
            Some(buf)
        }
    }
}

// MARK: - I/O Registry

pub type io_object_t = u32;
pub type kern_return_t = c_int;
pub const KERN_SUCCESS: kern_return_t = 0;
pub const kIOMainPortDefault: u32 = 0;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    pub fn IOServiceGetMatchingServices(port: u32, matching: CFMutableDictionaryRef, iter: *mut io_object_t) -> kern_return_t;
    pub fn IOServiceGetMatchingService(port: u32, matching: CFMutableDictionaryRef) -> io_object_t;
    pub fn IOIteratorNext(iter: io_object_t) -> io_object_t;
    pub fn IOObjectRelease(obj: io_object_t) -> kern_return_t;
    pub fn IORegistryEntryCreateCFProperties(
        entry: io_object_t,
        props: *mut CFMutableDictionaryRef,
        alloc: CFAllocatorRef,
        options: u32,
    ) -> kern_return_t;
    pub fn IORegistryEntryCreateCFProperty(entry: io_object_t, key: CFStringRef, alloc: CFAllocatorRef, options: u32) -> CFTypeRef;
    pub fn IORegistryEntryFromPath(port: u32, path: *const c_char) -> io_object_t;
    pub fn IORegistryEntryGetChildIterator(entry: io_object_t, plane: *const c_char, iter: *mut io_object_t) -> kern_return_t;
    pub fn IOServiceOpen(service: io_object_t, task: u32, kind: u32, connect: *mut io_object_t) -> kern_return_t;
    pub fn IOServiceClose(connect: io_object_t) -> kern_return_t;
    pub fn IOConnectCallStructMethod(
        connect: io_object_t,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> kern_return_t;
    pub fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
    pub fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFTypeRef;
    pub fn IOPSGetPowerSourceDescription(blob: CFTypeRef, source: CFTypeRef) -> CFTypeRef;
    pub fn IOPMCopyAssertionsByProcess(out: *mut CFTypeRef) -> kern_return_t;
}

pub mod ioreg {
    use super::*;

    /// All properties of a registry entry.
    pub fn properties(entry: io_object_t) -> Dict {
        let mut props: CFMutableDictionaryRef = std::ptr::null_mut();
        unsafe {
            if IORegistryEntryCreateCFProperties(entry, &mut props, cf::kCFAllocatorDefault, 0) != KERN_SUCCESS {
                return Dict::new();
            }
            match cf::Owned::new(props as CFTypeRef).map(|o| o.value()) {
                Some(Value::Dict(d)) => d,
                _ => Dict::new(),
            }
        }
    }

    pub fn property(entry: io_object_t, key: &str) -> Option<Value> {
        let k = cf::string(key);
        unsafe {
            cf::Owned::new(IORegistryEntryCreateCFProperty(entry, k.0, cf::kCFAllocatorDefault, 0)).map(|o| o.value())
        }
    }

    /// Visits every service matching an IOKit class name.
    pub fn for_each(class_name: &str, mut body: impl FnMut(io_object_t)) {
        let c = cf::cstr(class_name);
        unsafe {
            // The matching dictionary is consumed by the call.
            let matching = IOServiceMatching(c.as_ptr());
            let mut iter: io_object_t = 0;
            if matching.is_null() || IOServiceGetMatchingServices(kIOMainPortDefault, matching, &mut iter) != KERN_SUCCESS {
                return;
            }
            let mut entry = IOIteratorNext(iter);
            while entry != 0 {
                body(entry);
                IOObjectRelease(entry);
                entry = IOIteratorNext(iter);
            }
            IOObjectRelease(iter);
        }
    }

    /// Visits each child of an entry in a plane ("IOService", "IODeviceTree").
    pub fn for_each_child(entry: io_object_t, plane: &str, mut body: impl FnMut(io_object_t)) {
        let p = cf::cstr(plane);
        unsafe {
            let mut iter: io_object_t = 0;
            if IORegistryEntryGetChildIterator(entry, p.as_ptr(), &mut iter) != KERN_SUCCESS {
                return;
            }
            let mut child = IOIteratorNext(iter);
            while child != 0 {
                body(child);
                IOObjectRelease(child);
                child = IOIteratorNext(iter);
            }
            IOObjectRelease(iter);
        }
    }

    /// The single service matching a class name, released by the caller with `IOObjectRelease`.
    pub fn service(class_name: &str) -> io_object_t {
        let c = cf::cstr(class_name);
        unsafe { IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching(c.as_ptr())) }
    }

    pub fn from_path(path: &str) -> io_object_t {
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

pub type mach_port_t = u32;
pub type natural_t = u32;
pub type integer_t = i32;

pub const PROCESSOR_CPU_LOAD_INFO: c_int = 2;
pub const CPU_STATE_MAX: usize = 4;
pub const CPU_STATE_USER: usize = 0;
pub const CPU_STATE_SYSTEM: usize = 1;
pub const CPU_STATE_IDLE: usize = 2;
pub const CPU_STATE_NICE: usize = 3;
pub const HOST_VM_INFO64: c_int = 4;

#[repr(C)]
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
    pub decompressions: u64,
    pub compressions: u64,
    pub swapins: u64,
    pub swapouts: u64,
    pub compressor_page_count: natural_t,
    pub throttled_count: natural_t,
    pub external_page_count: natural_t,
    pub internal_page_count: natural_t,
    pub total_uncompressed_pages_in_compressor: u64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct xsw_usage {
    pub xsu_total: u64,
    pub xsu_avail: u64,
    pub xsu_used: u64,
    pub xsu_pagesize: u32,
    pub xsu_encrypted: u32,
}

unsafe extern "C" {
    pub fn mach_host_self() -> mach_port_t;
    pub static mach_task_self_: mach_port_t;
    pub fn host_processor_info(
        host: mach_port_t,
        flavor: c_int,
        count: *mut natural_t,
        info: *mut *mut integer_t,
        info_count: *mut u32,
    ) -> kern_return_t;
    pub fn vm_deallocate(task: mach_port_t, address: usize, size: usize) -> kern_return_t;
    pub fn host_statistics64(host: mach_port_t, flavor: c_int, info: *mut integer_t, count: *mut u32) -> kern_return_t;
    pub fn host_page_size(host: mach_port_t, size: *mut usize) -> kern_return_t;
    pub fn mach_timebase_info(info: *mut [u32; 2]) -> kern_return_t;
}

// MARK: - Running a tool

/// Runs a system tool and returns what it printed. A tool that has not finished within
/// `timeout` is stopped and counts as having printed nothing, so one stuck helper can never hold
/// up every reading that queues behind it. Only a tool that exited of its own accord is
/// believed, whatever its exit status.
pub fn run_tool(path: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    unsafe {
        let mut ends = [-1 as c_int; 2];
        if libc::pipe(ends.as_mut_ptr()) != 0 {
            return None;
        }
        let (read_end, write_end) = (ends[0], ends[1]);
        struct CloseOnDrop(c_int);
        impl Drop for CloseOnDrop {
            fn drop(&mut self) {
                unsafe { libc::close(self.0) };
            }
        }
        let _guard = CloseOnDrop(read_end);

        let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
        let mut attributes: libc::posix_spawnattr_t = std::ptr::null_mut();
        libc::posix_spawn_file_actions_init(&mut actions);
        libc::posix_spawnattr_init(&mut attributes);
        let devnull = cf::cstr("/dev/null");
        libc::posix_spawn_file_actions_addopen(&mut actions, 0, devnull.as_ptr(), libc::O_RDONLY, 0);
        libc::posix_spawn_file_actions_adddup2(&mut actions, write_end, 1);
        libc::posix_spawn_file_actions_addopen(&mut actions, 2, devnull.as_ptr(), libc::O_WRONLY, 0);
        libc::posix_spawnattr_setflags(&mut attributes, 0x4000 /* POSIX_SPAWN_CLOEXEC_DEFAULT */);

        let path_c = cf::cstr(path);
        let owned: Vec<std::ffi::CString> = std::iter::once(path).chain(args.iter().copied()).map(cf::cstr).collect();
        let mut argv: Vec<*mut c_char> = owned.iter().map(|s| s.as_ptr() as *mut c_char).collect();
        argv.push(std::ptr::null_mut());
        unsafe extern "C" {
            fn _NSGetEnviron() -> *mut *const *mut c_char;
        }
        let mut pid: libc::pid_t = 0;
        let spawned = libc::posix_spawn(
            &mut pid,
            path_c.as_ptr(),
            &actions,
            &attributes,
            argv.as_ptr(),
            *_NSGetEnviron(),
        );
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::posix_spawnattr_destroy(&mut attributes);
        libc::close(write_end);
        if spawned != 0 {
            return None;
        }

        let deadline = Instant::now() + timeout;
        let remaining = || -> c_int {
            let now = Instant::now();
            if now >= deadline { 0 } else { ((deadline - now).as_millis() as i64 + 1).min(i32::MAX as i64) as c_int }
        };
        let abandon = || -> Option<Vec<u8>> {
            libc::kill(pid, libc::SIGKILL);
            let mut status = 0;
            while libc::waitpid(pid, &mut status, 0) == -1 && errno() == libc::EINTR {}
            None
        };

        let mut data = Vec::new();
        let mut chunk = [0u8; 16384];
        loop {
            let mut fd = libc::pollfd { fd: read_end, events: libc::POLLIN, revents: 0 };
            let wait = remaining();
            if wait <= 0 {
                return abandon();
            }
            let ready = libc::poll(&mut fd, 1, wait);
            if ready < 0 && errno() == libc::EINTR {
                continue;
            }
            if ready <= 0 {
                return abandon();
            }
            let count = libc::read(read_end, chunk.as_mut_ptr() as *mut c_void, chunk.len());
            if count < 0 && errno() == libc::EINTR {
                continue;
            }
            if count <= 0 {
                break;
            }
            data.extend_from_slice(&chunk[..count as usize]);
        }
        let mut status = 0;
        loop {
            let result = libc::waitpid(pid, &mut status, libc::WNOHANG);
            if result == pid {
                break;
            }
            if result == -1 && errno() != libc::EINTR {
                return None;
            }
            if remaining() <= 0 {
                return abandon();
            }
            libc::usleep(500);
        }
        if status & 0x7f == 0 { Some(data) } else { None }
    }
}

/// Runs a tool with the default three-second deadline and returns its output as text.
/// Starts a thread with a name, which `sample`, Instruments and crash reports then show. Like
/// `std::thread::spawn`, it panics only if the system can't make a thread at all.
pub fn spawn<T: Send + 'static>(name: &str, f: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
    std::thread::Builder::new().name(name.into()).spawn(f).expect("the system made no thread")
}

pub fn run_text(path: &str, args: &[&str]) -> Option<String> {
    run_tool(path, args, Duration::from_secs(3)).map(|d| String::from_utf8_lossy(&d).into_owned())
}

pub fn errno() -> c_int {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// An advisory lock on a file beside `path` (`path.lock`), held until dropped. It marks the one
/// copy of Velm allowed to write that file.
pub struct FileLock(c_int);

impl FileLock {
    /// None when another process holds it, or the lock file can't be made.
    pub fn take(path: &std::path::Path) -> Option<FileLock> {
        let name = cf::cstr(&format!("{}.lock", path.display()));
        let fd = unsafe { libc::open(name.as_ptr(), libc::O_CREAT | libc::O_RDWR, 0o644) };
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
/// summing a week of history) can leave tens of megabytes freed but still counted against Velm.
pub fn trim_heap() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;
    }
    unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
}

/// Writes a file whole, through a temporary file beside it, so a reader never sees half of it.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> bool {
    let tmp = path.with_file_name(format!(".{}.tmp", path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

/// A random (version 4) UUID, in capitals as Foundation writes it.
pub fn new_uuid() -> String {
    let mut b = [0u8; 16];
    unsafe { libc::arc4random_buf(b.as_mut_ptr() as *mut c_void, 16) };
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    uuid_text(&b)
}

/// Sixteen bytes as Foundation writes a UUID: hex in capitals, grouped 8-4-4-4-12.
pub fn uuid_text(b: &[u8; 16]) -> String {
    let h: Vec<String> = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat())
}

/// The home directory of the person running Velm.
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
pub fn user_name(uid: u32) -> String {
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

/// The person Velm runs as.
pub fn user_id() -> u32 {
    unsafe { libc::getuid() }
}
