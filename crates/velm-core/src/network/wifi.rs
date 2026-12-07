//! The Wi-Fi radio, through `CoreWLAN`.

use super::WifiInfo;
use std::ffi::{c_char, c_void, CStr};

/// The Wi-Fi radio through `CoreWLAN`, called through the Objective-C runtime. The framework is
/// loaded the first time the Network page asks, so a Velm that never shows it never maps it.
pub(super) struct Wlan {
    client_class: *mut c_void,
}

// The class object is the runtime's, valid from any thread for the life of the process.
unsafe impl Send for Wlan {}

type Id = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// Sends a message with no arguments and the return type `R`. A message to nil returns zero.
unsafe fn send<R>(receiver: Id, selector: &CStr) -> R {
    unsafe {
        let f = std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, *mut c_void) -> R>(objc_msgSend);
        f(receiver, sel_registerName(selector.as_ptr()))
    }
}

/// An `NSString`'s text, or `None` for nil.
unsafe fn ns_string(s: Id) -> Option<String> {
    let text: *const c_char = unsafe { send(s, c"UTF8String") };
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
}

impl Wlan {
    pub(super) fn open() -> Option<Wlan> {
        let path = c"/System/Library/Frameworks/CoreWLAN.framework/CoreWLAN";
        if unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) }.is_null() {
            return None;
        }
        let client_class = unsafe { objc_getClass(c"CWWiFiClient".as_ptr()) };
        (!client_class.is_null()).then_some(Wlan { client_class })
    }

    /// Runs `f` with the Wi-Fi interface, inside an autorelease pool of its own: the sampling
    /// thread has none, so anything handed back autoreleased would otherwise never be freed.
    fn with_interface<T>(&self, f: impl FnOnce(Id) -> Option<T>) -> Option<T> {
        unsafe {
            let pool = objc_autoreleasePoolPush();
            let client: Id = send(self.client_class, c"sharedWiFiClient");
            let interface: Id = send(client, c"interface");
            let result = if interface.is_null() { None } else { f(interface) };
            objc_autoreleasePoolPop(pool);
            result
        }
    }

    /// Everything `CoreWLAN` says about the radio.
    pub(super) fn read(&self) -> Option<WifiInfo> {
        self.with_interface(|i| unsafe {
            let mut w = WifiInfo {
                interface: ns_string(send(i, c"interfaceName"))?,
                power_on: send::<bool>(i, c"powerOn"),
                ..WifiInfo::default()
            };
            let channel: Id = send(i, c"wlanChannel");
            if !channel.is_null() {
                let number: isize = send(channel, c"channelNumber");
                w.channel = (number > 0).then_some(number as i64);
                w.band = band(send(channel, c"channelBand"));
                w.width = width(send(channel, c"channelWidth"));
            }
            w.standard = standard(send(i, c"activePHYMode"), w.band);
            w.security = security(send(i, c"security"));
            read_signal_of(i, &mut w);
            Some(w)
        })
    }

    /// Only what moves from moment to moment: the signal, the noise and the rate.
    pub(super) fn read_signal(&self, w: &mut WifiInfo) {
        self.with_interface(|i| {
            unsafe { read_signal_of(i, w) };
            Some(())
        });
    }
}

unsafe fn read_signal_of(i: Id, w: &mut WifiInfo) {
    let (rssi, noise, rate): (isize, isize, f64) = unsafe { (send(i, c"rssiValue"), send(i, c"noiseMeasurement"), send(i, c"transmitRate")) };
    // Zero is what CoreWLAN says when the radio isn't joined to anything.
    w.rssi = (rssi != 0).then_some(rssi as i64);
    w.noise = (noise != 0).then_some(noise as i64);
    w.tx_rate = (rate > 0.0).then_some(rate);
}

/// `CWChannelBand`.
#[must_use]
pub fn band(raw: isize) -> Option<&'static str> {
    match raw {
        1 => Some("2.4 GHz"),
        2 => Some("5 GHz"),
        3 => Some("6 GHz"),
        _ => None,
    }
}

/// `CWChannelWidth`, in MHz.
#[must_use]
pub fn width(raw: isize) -> Option<u32> {
    match raw {
        1 => Some(20),
        2 => Some(40),
        3 => Some(80),
        4 => Some(160),
        5 => Some(320),
        _ => None,
    }
}

/// `CWPHYMode`, with the Wi-Fi Alliance's generation; 802.11ax on the 6 GHz band is Wi-Fi 6E.
#[must_use]
pub fn standard(raw: isize, band: Option<&str>) -> Option<&'static str> {
    Some(match raw {
        1 => "802.11a",
        2 => "802.11b",
        3 => "802.11g",
        4 => "802.11n (Wi-Fi 4)",
        5 => "802.11ac (Wi-Fi 5)",
        6 if band == Some("6 GHz") => "802.11ax (Wi-Fi 6E)",
        6 => "802.11ax (Wi-Fi 6)",
        7 => "802.11be (Wi-Fi 7)",
        _ => return None,
    })
}

/// `CWSecurity`.
#[must_use]
pub fn security(raw: isize) -> Option<&'static str> {
    Some(match raw {
        0 => "None",
        1 => "WEP",
        2 => "WPA Personal",
        3 => "WPA/WPA2 Personal",
        4 => "WPA2 Personal",
        5 => "Personal",
        6 => "Dynamic WEP",
        7 => "WPA Enterprise",
        8 => "WPA/WPA2 Enterprise",
        9 => "WPA2 Enterprise",
        10 => "Enterprise",
        11 => "WPA3 Personal",
        12 => "WPA3 Enterprise",
        13 => "WPA2/WPA3 Personal",
        14 => "Enhanced Open (OWE)",
        15 => "Enhanced Open (transition mode)",
        _ => return None,
    })
}

