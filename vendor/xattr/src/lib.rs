// GPUI's zed-async-tar needs xattr 0.2, which no longer builds on Linux; forward to a newer one.
pub use xattr_current::*;
