//! What updating needs of one operating system alone, behind [`update`].

#[cfg(target_os = "macos")]
pub mod mac;
pub mod update;
#[cfg(windows)]
mod win32;
