//! Velm's core: every reading of the Mac, and its history.

/// Velm's version, from the workspace's Cargo.toml.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod appenergy;
pub mod apphistory;
pub mod battery;
pub mod cf;
pub mod background;
pub mod cpu;
pub mod developer;
pub mod discharge;
pub mod disk;
pub mod display;
pub mod fasthash;
pub mod format;
pub mod gpu;
pub mod gputime;
pub mod history;
pub mod hugeicons;
pub mod insights;
pub mod inspector;
pub mod ioreport;
pub mod latch;
pub mod link;
pub mod memory;
pub mod models;
pub mod mole;
pub mod network;
pub mod nvme;
pub mod powerlog;
pub mod processes;
pub mod query;
pub mod sampler;
pub mod sensors;
pub mod sleep;
pub mod specs;
pub mod sys;
pub mod time;
pub mod urlclean;
