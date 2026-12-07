//! Getting work to the app: the one `App` lives in a main-thread slot, and everything else,
//! from `AppKit` callbacks to background jobs, reaches it through here.
//!
//! The slot can be busy, when `AppKit` calls back into Loop while the app is already in use
//! (drawing during a resize, a nested event loop). `with` then gives up, and `post`ed work is
//! put back and tried again shortly, so nothing borrows the app twice.

use super::App;
use objc2_foundation::MainThreadMarker;
use std::cell::RefCell;
use std::collections::VecDeque;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Box<dyn FnOnce(&mut App)>>> = RefCell::new(VecDeque::new());
    static FREE: RefCell<VecDeque<Box<dyn FnOnce()>>> = RefCell::new(VecDeque::new());
}

/// The main-thread marker, for code that only ever runs there (`AppKit` callbacks and what the
/// app posts to itself).
#[expect(clippy::panic, reason = "code on this path only runs on the main thread, so there is nothing to fall back to")]
pub fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().unwrap_or_else(|| panic!("main thread only"))
}

/// Puts the app in its slot, once, at launch.
pub(super) fn install(app: App) {
    APP.with(|cell| *cell.borrow_mut() = Some(app));
}

/// Runs `f` with the app, unless it is already in use (a re-entrant call from `AppKit`), in which
/// case `f` is dropped and None returned.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        Some(f(app))
    })
}

/// Runs `f` with the app on a later turn of the main run loop. Main thread only.
pub fn post(f: impl FnOnce(&mut App) + 'static) {
    // A queue that already holds work has a drain coming, which takes this too.
    let first = QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        q.push_back(Box::new(f));
        q.len() == 1
    });
    if first {
        dispatch2::DispatchQueue::main().exec_async(drain);
    }
}

/// Runs `f` with the app on the main thread, from any thread.
pub fn post_send(f: impl FnOnce(&mut App) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || post(f));
}

/// Runs a one-off job on a thread of its own, then gives back what it freed.
pub fn job(f: impl FnOnce() + Send + 'static) {
    loop_core::sys::spawn("loop.job", move || {
        f();
        loop_core::sys::trim_heap();
    });
}

/// Works something out on a thread of its own, then hands it to `then` with the app, on the main
/// thread, and brings what is on show up to date.
pub fn job_then<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
    job(move || {
        let result = work();
        post_send(move |app| {
            then(app, result);
            app.refresh();
        });
    });
}

/// Runs what `post` queued, in order, until the queue is empty or the app is busy.
fn drain() {
    while let Some(job) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
        let busy = APP.with(|cell| if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                job(app);
            }
            false
        } else {
            QUEUE.with(|q| q.borrow_mut().push_front(job));
            true
        });
        if busy {
            dispatch_after(0.03, drain);
            return;
        }
    }
}

/// Runs `f` on a later turn with the app not in use: for anything that runs a nested event loop
/// (a menu, an alert), during which the views must still be able to draw.
pub fn run_free(f: impl FnOnce() + 'static) {
    FREE.with(|q| q.borrow_mut().push_back(Box::new(f)));
    dispatch2::DispatchQueue::main().exec_async(|| {
        while let Some(job) = FREE.with(|q| q.borrow_mut().pop_front()) {
            job();
        }
    });
}

/// Runs `f` on the main queue after `seconds`.
pub fn dispatch_after(seconds: f64, f: impl FnOnce() + Send + 'static) {
    let when = dispatch2::DispatchTime::try_from(std::time::Duration::from_secs_f64(seconds.max(0.0))).unwrap_or(dispatch2::DispatchTime::NOW);
    dispatch2::DispatchQueue::main().after(when, f).ok();
}
