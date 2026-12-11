//! A small, owned view of Core Foundation property lists, and the FFI needed to read them.
//!
//! `IOKit`, the power-source API and a few system calls hand back CF objects. Everything Palm
//! reads from them is turned into [`Value`] straight away, so no CF object outlives the call.

#![allow(non_upper_case_globals, non_snake_case, reason = "names follow the C headers")]

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};

pub type CFTypeRef = *const c_void;
pub(crate) type CFStringRef = *const c_void;
pub(crate) type CFDictionaryRef = *const c_void;
pub(crate) type CFMutableDictionaryRef = *mut c_void;
pub(crate) type CFArrayRef = *const c_void;
pub(crate) type CFAllocatorRef = *const c_void;
pub(crate) type CFIndex = isize;
pub(crate) type CFTypeID = usize;

pub(crate) const kCFStringEncodingUTF8: u32 = 0x0800_0100;
const kCFNumberSInt64Type: CFIndex = 4;
const kCFNumberFloat64Type: CFIndex = 6;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub(crate) static kCFAllocatorDefault: CFAllocatorRef;
    pub static kCFTypeDictionaryKeyCallBacks: c_void;
    pub static kCFTypeDictionaryValueCallBacks: c_void;
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    pub fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
    fn CFStringGetTypeID() -> CFTypeID;
    fn CFNumberGetTypeID() -> CFTypeID;
    fn CFBooleanGetTypeID() -> CFTypeID;
    fn CFDictionaryGetTypeID() -> CFTypeID;
    fn CFArrayGetTypeID() -> CFTypeID;
    fn CFDataGetTypeID() -> CFTypeID;
    fn CFDateGetTypeID() -> CFTypeID;
    pub fn CFStringCreateWithBytes(
        alloc: CFAllocatorRef,
        bytes: *const u8,
        len: CFIndex,
        encoding: u32,
        external: u8,
    ) -> CFStringRef;
    fn CFStringGetLength(s: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(len: CFIndex, encoding: u32) -> CFIndex;
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: CFIndex, encoding: u32) -> u8;
    fn CFNumberGetValue(n: CFTypeRef, kind: CFIndex, out: *mut c_void) -> u8;
    fn CFNumberIsFloatType(n: CFTypeRef) -> u8;
    pub(crate) fn CFNumberCreate(alloc: CFAllocatorRef, kind: CFIndex, value: *const c_void) -> CFTypeRef;
    fn CFBooleanGetValue(b: CFTypeRef) -> u8;
    fn CFDictionaryGetCount(d: CFDictionaryRef) -> CFIndex;
    fn CFDictionaryGetKeysAndValues(d: CFDictionaryRef, keys: *mut CFTypeRef, values: *mut CFTypeRef);
    pub(crate) fn CFDictionaryGetValue(d: CFDictionaryRef, key: CFTypeRef) -> CFTypeRef;
    pub(crate) fn CFDictionaryCreateMutable(
        alloc: CFAllocatorRef,
        capacity: CFIndex,
        keys: *const c_void,
        values: *const c_void,
    ) -> CFMutableDictionaryRef;
    pub(crate) fn CFDictionarySetValue(d: CFMutableDictionaryRef, key: CFTypeRef, value: CFTypeRef);
    pub fn CFArrayGetCount(a: CFArrayRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(a: CFArrayRef, i: CFIndex) -> CFTypeRef;
    fn CFURLCreateFromFileSystemRepresentation(alloc: CFAllocatorRef, buf: *const u8, len: CFIndex, is_dir: u8) -> CFTypeRef;
    fn CFDataGetLength(d: CFTypeRef) -> CFIndex;
    fn CFDataGetBytePtr(d: CFTypeRef) -> *const u8;
    fn CFDateGetAbsoluteTime(d: CFTypeRef) -> f64;
    // Exported by CoreFoundation since keyed archives became binary property lists: what an
    // NSKeyedArchiver writes for one object pointing at another.
    fn _CFKeyedArchiverUIDGetTypeID() -> CFTypeID;
    fn _CFKeyedArchiverUIDGetValue(uid: CFTypeRef) -> u32;
    fn CFDataCreate(alloc: CFAllocatorRef, bytes: *const u8, len: CFIndex) -> CFTypeRef;
    fn CFPropertyListCreateWithData(alloc: CFAllocatorRef, data: CFTypeRef, options: usize, format: *mut CFIndex, error: *mut CFTypeRef) -> CFTypeRef;
}

/// Seconds between 1 January 1970 and Core Foundation's reference date, 1 January 2001.
pub(crate) const CF_EPOCH_OFFSET: f64 = 978_307_200.0;

/// A CF object Palm owns and releases when dropped.
pub struct Owned(pub CFTypeRef);

impl Owned {
    /// Takes ownership of a +1 reference, or `None` for NULL.
    pub fn new(ptr: CFTypeRef) -> Option<Owned> {
        if ptr.is_null() { None } else { Some(Owned(ptr)) }
    }
    pub fn value(&self) -> Value {
        unsafe { Value::from_cf(self.0) }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // `string` and `number` wrap a Create call's result as it comes, NULL when it fails.
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

/// A new CF string, owned.
pub fn string(text: &str) -> Owned {
    unsafe {
        Owned(CFStringCreateWithBytes(
            kCFAllocatorDefault,
            text.as_ptr(),
            text.len() as CFIndex,
            kCFStringEncodingUTF8,
            0,
        ))
    }
}

/// A file URL for a path, owned.
pub fn file_url(path: &str, is_dir: bool) -> Option<Owned> {
    Owned::new(unsafe {
        CFURLCreateFromFileSystemRepresentation(kCFAllocatorDefault, path.as_ptr(), path.len() as CFIndex, u8::from(is_dir))
    })
}

/// A new CF number holding a 64-bit integer, owned.
pub fn number(value: i64) -> Owned {
    unsafe {
        Owned(CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt64Type, (&raw const value).cast::<c_void>()))
    }
}

/// Reads a CF string into Rust.
///
/// # Safety
/// `s` must be a valid `CFString`.
pub unsafe fn read_string(s: CFStringRef) -> String {
    unsafe {
        let len = CFStringGetLength(s);
        let size = CFStringGetMaximumSizeForEncoding(len, kCFStringEncodingUTF8) + 1;
        let mut buf = vec![0 as c_char; size.max(1) as usize];
        if CFStringGetCString(s, buf.as_mut_ptr(), size, kCFStringEncodingUTF8) == 0 {
            return String::new();
        }
        let bytes: Vec<u8> = buf.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

pub type Dict = HashMap<String, Value>;

/// A property-list value, copied out of Core Foundation.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Data(Vec<u8>),
    /// Seconds since 1970.
    Date(f64),
    Array(Vec<Value>),
    Dict(Dict),
    /// A keyed archive's reference to another of its objects, by index.
    Uid(u64),
    Other,
}

impl Value {
    /// Copies any CF property-list object (borrowed, not consumed).
    ///
    /// # Safety
    /// `cf` must be NULL or a valid CF object.
    pub unsafe fn from_cf(cf: CFTypeRef) -> Value {
        unsafe {
            if cf.is_null() {
                return Value::Other;
            }
            let t = CFGetTypeID(cf);
            if t == CFStringGetTypeID() {
                Value::Str(read_string(cf))
            } else if t == CFBooleanGetTypeID() {
                Value::Bool(CFBooleanGetValue(cf) != 0)
            } else if t == CFNumberGetTypeID() {
                if CFNumberIsFloatType(cf) != 0 {
                    let mut v = 0f64;
                    CFNumberGetValue(cf, kCFNumberFloat64Type, (&raw mut v).cast::<c_void>());
                    Value::Float(v)
                } else {
                    let mut v = 0i64;
                    CFNumberGetValue(cf, kCFNumberSInt64Type, (&raw mut v).cast::<c_void>());
                    Value::Int(v)
                }
            } else if t == CFDictionaryGetTypeID() {
                Value::Dict(dict_pairs(cf).into_iter().filter_map(|(k, v)| if let Value::Str(k) = k { Some((k, v)) } else { None }).collect())
            } else if t == CFArrayGetTypeID() {
                let n = CFArrayGetCount(cf).max(0);
                Value::Array((0..n).map(|i| Value::from_cf(CFArrayGetValueAtIndex(cf, i))).collect())
            } else if t == CFDataGetTypeID() {
                let n = CFDataGetLength(cf).max(0) as usize;
                let p = CFDataGetBytePtr(cf);
                Value::Data(if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, n).to_vec() })
            } else if t == CFDateGetTypeID() {
                Value::Date(CFDateGetAbsoluteTime(cf) + CF_EPOCH_OFFSET)
            } else if t == _CFKeyedArchiverUIDGetTypeID() {
                Value::Uid(u64::from(_CFKeyedArchiverUIDGetValue(cf)))
            } else {
                Value::Other
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_dict()?.get(key)
    }
    pub(crate) fn as_dict(&self) -> Option<&Dict> {
        if let Value::Dict(d) = self { Some(d) } else { None }
    }
    pub(crate) fn into_dict(self) -> Option<Dict> {
        if let Value::Dict(d) = self { Some(d) } else { None }
    }
    pub(crate) fn as_array(&self) -> Option<&[Value]> {
        if let Value::Array(a) = self { Some(a) } else { None }
    }
    pub fn as_str(&self) -> Option<&str> {
        if let Value::Str(s) = self { Some(s) } else { None }
    }
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match *self {
            Value::Int(i) => Some(i),
            Value::Float(f) if f.is_finite() => Some(f as i64),
            Value::Bool(b) => Some(i64::from(b)),
            Value::Float(_) | Value::Str(_) | Value::Data(_) | Value::Date(_) | Value::Array(_) | Value::Dict(_) | Value::Uid(_) | Value::Other => None,
        }
    }
    /// The number as unsigned, reading the 64 bits as they are (as `NSNumber.uint64Value` does).
    pub(crate) fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::Int(i) => Some(i as u64),
            Value::Float(f) if f.is_finite() => Some(f.max(0.0) as u64),
            Value::Float(_) | Value::Str(_) | Value::Bool(_) | Value::Data(_) | Value::Date(_) | Value::Array(_) | Value::Dict(_) | Value::Uid(_) | Value::Other => None,
        }
    }
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::Int(i) => Some(i as f64),
            Value::Float(f) => Some(f),
            Value::Bool(b) => Some(i64::from(b) as f64),
            Value::Str(_) | Value::Data(_) | Value::Date(_) | Value::Array(_) | Value::Dict(_) | Value::Uid(_) | Value::Other => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Value::Bool(b) => Some(b),
            Value::Int(i @ (0 | 1)) => Some(i == 1),
            Value::Int(_) | Value::Str(_) | Value::Float(_) | Value::Data(_) | Value::Date(_) | Value::Array(_) | Value::Dict(_) | Value::Uid(_) | Value::Other => None,
        }
    }
    /// A device-tree string, which is stored as NUL-terminated data.
    pub(crate) fn data_string(&self) -> Option<String> {
        match self {
            Value::Str(s) => Some(s.clone()),
            Value::Data(d) => std::str::from_utf8(d.split(|&b| b == 0).next()?).ok().map(str::to_owned),
            Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Date(_) | Value::Array(_) | Value::Dict(_) | Value::Uid(_) | Value::Other => None,
        }
    }
}

/// Convenience lookups on an optional dictionary.
pub(crate) trait DictExt {
    fn i64(&self, key: &str) -> Option<i64>;
    fn u64(&self, key: &str) -> Option<u64>;
    fn f64(&self, key: &str) -> Option<f64>;
    fn bool(&self, key: &str) -> Option<bool>;
    fn str(&self, key: &str) -> Option<&str>;
    fn dict(&self, key: &str) -> Option<&Dict>;
    fn array(&self, key: &str) -> Option<&[Value]>;
}

impl DictExt for Dict {
    fn i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Value::as_i64)
    }
    fn u64(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(Value::as_u64)
    }
    fn f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }
    fn bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }
    fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }
    fn dict(&self, key: &str) -> Option<&Dict> {
        self.get(key).and_then(Value::as_dict)
    }
    fn array(&self, key: &str) -> Option<&[Value]> {
        self.get(key).and_then(Value::as_array)
    }
}

/// A C string for an FFI call. Interior NULs end the string.
pub(crate) fn cstr(text: &str) -> CString {
    CString::new(text.split('\0').next().unwrap_or("")).unwrap_or_default()
}

/// The key–value pairs of a CF dictionary whatever its keys are (some, like the power
/// assertions, are keyed by number).
///
/// # Safety
/// `cf` must be a valid `CFDictionary`.
pub unsafe fn dict_pairs(cf: CFTypeRef) -> Vec<(Value, Value)> {
    unsafe {
        if cf.is_null() || CFGetTypeID(cf) != CFDictionaryGetTypeID() {
            return Vec::new();
        }
        let n = CFDictionaryGetCount(cf).max(0) as usize;
        let mut keys = vec![std::ptr::null(); n];
        let mut values = vec![std::ptr::null(); n];
        CFDictionaryGetKeysAndValues(cf, keys.as_mut_ptr(), values.as_mut_ptr());
        (0..n).map(|i| (Value::from_cf(keys[i]), Value::from_cf(values[i]))).collect()
    }
}

/// A property list (XML or binary) from bytes.
pub fn plist_from_bytes(bytes: &[u8]) -> Option<Value> {
    unsafe {
        let data = Owned::new(CFDataCreate(kCFAllocatorDefault, bytes.as_ptr(), bytes.len() as CFIndex))?;
        let plist = Owned::new(CFPropertyListCreateWithData(
            kCFAllocatorDefault,
            data.0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ))?;
        Some(plist.value())
    }
}

/// A property list file, read as a dictionary (what `NSDictionary(contentsOfFile:)` reads).
pub fn read_plist_dict(path: &str) -> Option<Dict> {
    plist_from_bytes(&std::fs::read(path).ok()?)?.into_dict()
}
