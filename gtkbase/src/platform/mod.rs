//! The halves of Windows and macOS. What Linux needs of a window, GTK does.

#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(windows)]
pub mod win32;
