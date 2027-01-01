//! What the crate needs of one operating system alone.

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(unix)]
pub(crate) mod unix;
#[cfg(windows)]
pub mod win32;
