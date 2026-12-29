//! The Windows half.

pub mod update;

// What this half asks of Windows that the crash reports and private folders ask too.
use support::platform::win32::{privacy, wide, CloseHandle};
