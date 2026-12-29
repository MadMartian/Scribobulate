//! Whether this process is answered by the stand-ins (`testing`) rather than by the real
//! release address and platform.
//!
//! Compiling them in is not choosing them: `cargo test` turns the feature that carries
//! them on for the application's **binary** too, and that copy must go on checking for
//! updates. Only a test harness chooses.

use std::sync::atomic::{AtomicBool, Ordering};

/// This crate's own tests are a harness from the start.
static SELECTED: AtomicBool = AtomicBool::new(cfg!(test));

/// Answer this process with the stand-ins from here on. There is no way back.
pub(crate) fn select() {
    SELECTED.store(true, Ordering::Relaxed);
}

pub(crate) fn is_selected() -> bool {
    SELECTED.load(Ordering::Relaxed)
}
