//! Limits the output volume when the limit is set and after the Mac wakes or the screen unlocks: if the default output
//! device is louder than the chosen maximum, it is turned down to it. Nothing else changes the
//! volume, and nothing watches while the tweak is off.
//!
//! The volume is the device's virtual main volume (what the volume keys move), or, for a device
//! without one, its main or per-channel scalar. A device whose volume can't be set is left alone.

use super::settings::{Tweak, Tweaks};
use crate::sys::{read, settable, write, Address, GLOBAL, OUTPUT, SYSTEM_OBJECT};
use crate::app::dispatch_after;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSWorkspace, NSWorkspaceDidWakeNotification};
use objc2_foundation::{NSNotification, NSOperationQueue, NSString};
use std::cell::RefCell;
use std::ptr::{null_mut, NonNull};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};

const DEFAULT_OUTPUT: u32 = 0x644F_7574; // 'dOut'
const VIRTUAL_MAIN_VOLUME: u32 = 0x766D_7663; // 'vmvc'
const VOLUME_SCALAR: u32 = 0x766F_6C6D; // 'volm'
const MAIN: u32 = 0;
/// A device that appears after the Mac wakes (Bluetooth, HDMI) is looked at once more this much later.
const LATE_CHECK: f64 = 3.0;
/// How far above the maximum the volume must be to be turned down, so a reading that rounds
/// to the maximum is left alone.
const TOLERANCE: f32 = 0.004;

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The maximum, in percent.
static MAX: AtomicI64 = AtomicI64::new(50);

thread_local! {
    /// The observers while the tweak is on: the workspace's (wake) and the distributed center's (unlock).
    static OBSERVERS: RefCell<Option<(Retained<AnyObject>, Retained<AnyObject>)>> = const { RefCell::new(None) };
}

/// Main thread only.
pub fn set(t: &Tweaks) {
    let lowered = MAX.swap(t.volume_max, Relaxed) > t.volume_max;
    let turned_on = ACTIVE.swap(t.has(Tweak::VolumeLimit), Relaxed) != t.has(Tweak::VolumeLimit);
    if turned_on {
        if t.has(Tweak::VolumeLimit) { observe() } else { unobserve() }
    }
    // Turning the limit on, or lowering it, takes effect at once, not at the next wake.
    if t.has(Tweak::VolumeLimit) && (turned_on || lowered) && let Some(device) = default_output() {
        limit(device);
    }
}

fn observe() {
    let block = RcBlock::new(|_: NonNull<NSNotification>| enforce());
    let name = NSString::from_str("com.apple.screenIsUnlocked");
    // SAFETY: both centers are shared AppKit and Foundation objects; the blocks are copied by
    // them and run on the main queue; the tokens are kept until `unobserve` removes them.
    let tokens = unsafe {
        let wake = NSWorkspace::sharedWorkspace().notificationCenter();
        let wake: Retained<AnyObject> = msg_send![&*wake, addObserverForName: NSWorkspaceDidWakeNotification, object: null_mut::<AnyObject>(), queue: &*NSOperationQueue::mainQueue(), usingBlock: &*block];
        let center: Retained<AnyObject> = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
        let unlock: Retained<AnyObject> = msg_send![&*center, addObserverForName: &*name, object: null_mut::<AnyObject>(), queue: &*NSOperationQueue::mainQueue(), usingBlock: &*block];
        (wake, unlock)
    };
    OBSERVERS.with(|o| *o.borrow_mut() = Some(tokens));
}

fn unobserve() {
    let Some((wake, unlock)) = OBSERVERS.with(|o| o.borrow_mut().take()) else { return };
    // SAFETY: each token came from `addObserverForName` on the center it is removed from.
    unsafe {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let _: () = msg_send![&*center, removeObserver: &*wake];
        let center: Retained<AnyObject> = msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
        let _: () = msg_send![&*center, removeObserver: &*unlock];
    }
}

/// Turns the default output device down to the maximum, and looks again a little later if the
/// default device is another by then.
fn enforce() {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let first = default_output();
    if let Some(device) = first {
        limit(device);
    }
    dispatch_after(LATE_CHECK, move || {
        if ACTIVE.load(Relaxed) && let Some(device) = default_output().filter(|d| Some(*d) != first) {
            limit(device);
        }
    });
}

fn default_output() -> Option<u32> {
    read::<u32>(SYSTEM_OBJECT, &Address { selector: DEFAULT_OUTPUT, scope: GLOBAL, element: MAIN }).filter(|d| *d != 0)
}

fn address(selector: u32, element: u32) -> Address {
    Address { selector, scope: OUTPUT, element }
}

/// The controls that set a device's volume: its virtual main volume, else its main scalar, else
/// the scalar of each of its first two channels. Empty when none can be set.
fn controls(device: u32) -> Vec<Address> {
    let sets = [vec![address(VIRTUAL_MAIN_VOLUME, MAIN)], vec![address(VOLUME_SCALAR, MAIN)], vec![address(VOLUME_SCALAR, 1), address(VOLUME_SCALAR, 2)]];
    sets.into_iter().find(|set| set.iter().all(|a| settable(device, a))).unwrap_or_default()
}

/// What a control louder than `max` (by more than the tolerance) is turned down to; none for one that is not.
fn limited(current: f32, max: f32) -> Option<f32> {
    (current > max + TOLERANCE).then_some(max)
}

fn limit(device: u32) {
    let max = MAX.load(Relaxed) as f32 / 100.0;
    for a in controls(device) {
        if let Some(to) = read::<f32>(device, &a).and_then(|now| limited(now, max)) {
            write(device, &a, &to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_louder_volume_is_turned_down() {
        assert_eq!(limited(0.8, 0.5), Some(0.5));
        assert_eq!(limited(0.3, 0.5), None);
        assert_eq!(limited(0.5, 0.5), None);
        assert_eq!(limited(0.501, 0.5), None);
    }
}
