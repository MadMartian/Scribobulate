//! What a crash report, a private folder, the updater and the starting of the Manager ask of Windows.

pub mod crash;
pub(crate) mod detach;
pub mod device_name;
pub(crate) mod environment;
pub mod owner;
pub mod planted;
pub mod privacy;
pub mod process;
pub mod spawn;

pub(crate) use privacy::create_private_directory;
#[cfg(test)]
pub(crate) use privacy::{directory_dacl_sddl, inherits_only_from};

use std::ffi::c_void;

// The two calls with no cause of their own: every child that touches a handle or reads a
// failure code needs them, so declaring them per-child would be four copies of the same
// two lines. Anything DLL-specific to one cause stays with that cause.
#[link(name = "kernel32")]
extern "system" {
    pub fn CloseHandle(handle: *mut c_void) -> i32;
    pub fn GetLastError() -> u32;
}

/// A UTF-16, NUL-terminated copy of `s`, as the `W` APIs require.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::wide;

    #[test]
    fn wide_nul_terminates() {
        // The `W` APIs read until NUL. A buffer without one is an out-of-bounds read in
        // someone else's code, so this is worth pinning even though the function is
        // three lines.
        assert_eq!(wide("Ab"), vec![b'A' as u16, b'b' as u16, 0]);
        assert_eq!(wide(""), vec![0]);
    }
}
