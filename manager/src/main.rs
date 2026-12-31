//! `scrib-manager`: the one resident Manager of a user's sessions. An editor that has a
//! session open starts one, and all but one of them end at once; that one ends when no
//! session is open. Started by hand, with any
//! argument or none, it does the same, but for two modes: a packaging check has it print a
//! line and end, and on macOS an update has it replace the application
//! (`updater::platform::mac::update`).
//!
//! **Threads.** The main thread is the window's (`window.rs`) and does nothing until one is
//! asked for. One thread decides, one listens, one more answers each
//! connection while it lasts (at most 16), one reads each editor's kept connection (at most
//! 64), and one waits on each lock of an open session.
//! A check for updates fetches on one further thread, one at a time, and so does a change to
//! a session on the disk, the window's reading of them, and a look at the start for what a
//! crash left.
//! All of them block, but the listening one wakes once a second to see that editors can still
//! find it: its socket on Linux and macOS, its record on Windows. Windows: one more waits for
//! an installer's request to end.
//!
//! Windows: a GUI-subsystem program in release builds, or it would open a console window.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod diary;
mod editors;
mod inbox;
mod managing;
mod record;
mod resident;
mod restart;
mod updates;
mod updating;
mod window;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // Both before anything is read, written or logged.
    if args
        .get(1)
        .is_some_and(|first| first == updater::STARTUP_PROBE_SWITCH)
    {
        println!("{}", updater::STARTUP_PROBE_MARKER);
        return ExitCode::SUCCESS;
    }
    #[cfg(windows)]
    if let Some(again) = support::platform::win32::planted::start_again_without_them() {
        return ExitCode::from(u8::from(again.is_err()));
    }
    #[cfg(target_os = "macos")]
    {
        let argv: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let host = updating::host();
        let any_open = || {
            sessions::statehome::app_state_directory()
                .is_some_and(|app_state| sessions::store::is_any_owned(&app_state))
        };
        if let Some(code) = updater::platform::mac::update::run_if_asked(&argv, host, any_open) {
            return code.into();
        }
    }
    let detach = args
        .get(1)
        .is_some_and(|first| first == sessions::manager::DETACH_SWITCH);
    // First, while there is one thread and nothing is open.
    #[cfg(unix)]
    let left = if detach {
        support::detached::leave_the_starter()
    } else {
        Ok(())
    };
    // Given where it could not be inherited; before any thread.
    if let Some([_, home]) = args
        .windows(2)
        .find(|pair| pair[0] == sessions::manager::STATE_HOME_SWITCH)
    {
        std::env::set_var("XDG_STATE_HOME", home);
    }
    // The bundle's icons, schemas and image loaders, for a window that may be asked for
    // later, when there are other threads; before any thread.
    #[cfg(target_os = "macos")]
    if let Some(app) = support::platform::mac::bundle::application() {
        gtkbase::platform::mac::bundle::prepare_for_a_window(&app.join("Contents"));
    }
    // It holds no folder of whoever started it.
    let _ = std::env::set_current_dir(if cfg!(windows) { "\\" } else { "/" });
    if let Some(app_state) = sessions::statehome::app_state_directory() {
        diary::install(&app_state);
    }
    #[cfg(unix)]
    if let Err(e) = left {
        resident::gave_up(&e);
        return ExitCode::FAILURE;
    }
    #[cfg(windows)]
    if detach {
        return resident::start_another();
    }
    resident::run()
}
