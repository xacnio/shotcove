//! Everything without UI, re-exported at the crate root.

pub mod capture;
#[cfg(target_os = "macos")]
pub mod capture_macos;
pub mod config;
pub mod direct_link;
pub mod drive;
pub mod engine;
pub mod icon_cache;
pub mod library;
pub mod meta;
pub mod pipeline;
pub mod tag;
pub mod timestamp;
pub mod transfers;
