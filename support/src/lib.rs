//! What both of the application's programs need under them: the logging sink, crash
//! reports, writing a file safely, and bounded text.
//!
//! It knows of no window, session or instance. What only a program knows is handed in, in
//! a [`logging::Host`].

pub mod atomic_io;
pub mod detached;
pub mod devicename;
pub mod forensics;
pub mod logging;
pub mod logrepeat;
pub mod platform;
pub mod privatedir;
pub mod quoted;
pub mod strbound;
#[cfg(any(test, feature = "test-support"))]
pub mod testlog;
#[cfg(any(test, feature = "test-support"))]
pub mod testsymlink;

/// The application's version, the one in its manifest.
pub const VERSION: &str = env!("SCRIB_VERSION");
