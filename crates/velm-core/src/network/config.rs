//! The configuration daemon (`SCDynamicStore`): the primary interface, its router and DNS, each
//! link's state, the proxies and the Wi-Fi state, and what System Settings calls each interface.

use super::Info;
use crate::cf::{self, CFTypeRef, Dict, DictExt, Value};
use std::collections::HashMap;
use std::ffi::c_void;

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCreate(alloc: CFTypeRef, name: CFTypeRef, callout: *const u8, context: *const u8) -> CFTypeRef;
    fn SCDynamicStoreCopyValue(store: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn SCDynamicStoreCopyMultiple(store: CFTypeRef, keys: CFTypeRef, patterns: CFTypeRef) -> CFTypeRef;
    fn SCNetworkInterfaceCopyAll() -> CFTypeRef;
    fn SCNetworkInterfaceGetBSDName(i: CFTypeRef) -> CFTypeRef;
    fn SCNetworkInterfaceGetLocalizedDisplayName(i: CFTypeRef) -> CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFArrayCreate(alloc: CFTypeRef, values: *const CFTypeRef, count: isize, callbacks: *const c_void) -> CFTypeRef;
}

/// One session with the configuration daemon, for a refresh's questions.
pub(super) struct Store(cf::Owned);

impl Store {
    pub(super) fn new() -> Option<Store> {
        let name = cf::string("Velm");
        unsafe { cf::Owned::new(SCDynamicStoreCreate(std::ptr::null(), name.0, std::ptr::null(), std::ptr::null())).map(Store) }
    }

    fn dict(&self, key: &str) -> Option<Dict> {
        let k = cf::string(key);
        match unsafe { cf::Owned::new(SCDynamicStoreCopyValue(self.0 .0, k.0)) }?.value() {
            Value::Dict(d) => Some(d),
            _ => None,
        }
    }

    /// Every key matching a regular expression, with its value.
    fn matching(&self, pattern: &str) -> Vec<(String, Value)> {
        let p = cf::string(pattern);
        unsafe {
            let Some(patterns) = cf::Owned::new(CFArrayCreate(std::ptr::null(), &raw const p.0, 1, &raw const kCFTypeArrayCallBacks)) else { return Vec::new() };
            let Some(found) = cf::Owned::new(SCDynamicStoreCopyMultiple(self.0 .0, std::ptr::null(), patterns.0)) else { return Vec::new() };
            cf::dict_pairs(found.0).into_iter().filter_map(|(k, v)| Some((k.as_str()?.to_string(), v))).collect()
        }
    }
}

impl Info {
    pub(super) fn read(&mut self, store: &Store, detail: bool) {
        if let Some(global) = store.dict("State:/Network/Global/IPv4") {
            self.primary = global.str("PrimaryInterface").map(str::to_owned);
            self.router = global.str("Router").map(str::to_owned);
        }
        if let Some(dns) = store.dict("State:/Network/Global/DNS") {
            let list = |key: &str| -> Vec<String> { dns.array(key).unwrap_or(&[]).iter().filter_map(|v| v.as_str()).map(|s| unscoped(s).to_string()).collect() };
            let mut servers: Vec<String> = Vec::new();
            for s in list("ServerAddresses") {
                if !servers.contains(&s) {
                    servers.push(s);
                }
            }
            // Addresses a person would recognise first.
            servers.sort_by_key(|d| d.contains(':'));
            self.dns = servers;
        }
        if !detail {
            return;
        }
        // Each interface's dictionary under `State:/Network/Interface/<name>/<suffix>`.
        let per_interface = |suffix: &str| -> Vec<(String, Dict)> {
            let found = store.matching(&format!("State:/Network/Interface/[^/]+/{suffix}"));
            let named = found.into_iter().filter_map(|(key, value)| match value {
                Value::Dict(d) => Some((key.trim_start_matches("State:/Network/Interface/").trim_end_matches(&format!("/{suffix}")).to_string(), d)),
                _ => None,
            });
            named.collect()
        };
        for (name, d) in per_interface("Link") {
            self.link_active.insert(name, d.bool("Active").unwrap_or(false));
        }
        self.proxies = store.dict("State:/Network/Global/Proxies").map(|p| proxies(&p)).unwrap_or_default();
        self.airport.extend(per_interface("AirPort"));
    }
}

/// An address without its interface suffix (`fe80::1%en0)`: it means nothing to a reader.
fn unscoped(address: &str) -> &str {
    address.split('%').next().unwrap_or(address)
}

/// The proxies switched on, from `State:/Network/Global/Proxies`.
#[must_use]
pub fn proxies(p: &Dict) -> Vec<String> {
    let on = |key: &str| p.i64(key).unwrap_or(0) != 0;
    let mut out = Vec::new();
    for (name, prefix) in [("HTTP", "HTTP"), ("HTTPS", "HTTPS"), ("SOCKS", "SOCKS"), ("FTP", "FTP"), ("RTSP", "RTSP"), ("Gopher", "Gopher")] {
        if on(&format!("{prefix}Enable")) {
            let host = p.str(&format!("{prefix}Proxy")).unwrap_or("?");
            let port = p.i64(&format!("{prefix}Port")).map(|n| format!(":{n}")).unwrap_or_default();
            out.push(format!("{name} {host}{port}"));
        }
    }
    if on("ProxyAutoConfigEnable") {
        out.push(match p.str("ProxyAutoConfigURLString") {
            Some(url) => format!("Automatic ({url})"),
            None => "Automatic".to_string(),
        });
    }
    if on("ProxyAutoDiscoveryEnable") {
        out.push("Auto proxy discovery".to_string());
    }
    out
}

/// What System Settings calls each interface ("Wi-Fi", "Thunderbolt Bridge"), by BSD name.
pub(super) fn display_names() -> HashMap<String, String> {
    let mut names = HashMap::new();
    unsafe {
        let Some(all) = cf::Owned::new(SCNetworkInterfaceCopyAll()) else { return names };
        for i in 0..cf::CFArrayGetCount(all.0) {
            let interface = cf::CFArrayGetValueAtIndex(all.0, i);
            let bsd = SCNetworkInterfaceGetBSDName(interface);
            let display = SCNetworkInterfaceGetLocalizedDisplayName(interface);
            if !bsd.is_null() && !display.is_null() {
                names.insert(cf::read_string(bsd), cf::read_string(display));
            }
        }
    }
    names
}

pub(super) fn display_name(bsd_name: &str) -> Option<String> {
    display_names().remove(bsd_name)
}

