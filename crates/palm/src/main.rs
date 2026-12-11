//! Palm: a system monitor for Mac.

// Views are functions of where they draw (x, y, width, and the like) and of what they draw, so
// many take more arguments than Clippy likes, and some keep closures in their state.
#![allow(clippy::too_many_arguments, clippy::type_complexity, reason = "views take where and what they draw, and keep closures in their state")]

mod app;
mod control;
mod fetch;
mod hotkey;
mod kit;
mod migrate;
mod mark;
mod notify;
mod pages;
mod perf;
mod settings;
mod shell;
mod status;
mod store;
mod sys;
mod toggles;
mod tweaks;
mod ui;
mod windows;

fn main() {
    perf::started();
    migrate::run();
    app::run();
}
