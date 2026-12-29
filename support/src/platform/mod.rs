//! What the crate needs of one operating system alone.

#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(windows)]
pub mod win32;
