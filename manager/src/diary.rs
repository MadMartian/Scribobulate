//! The Manager's own log, `session-manager.log` in the everyday session's state folder.
//! It is the sink of the `log` facade in this program, so that what the shared crates
//! warn of is in it, and why a Manager ends that was started detached and has nowhere
//! else to say it. A line holds a session's key and nothing of anybody's environment or
//! arguments.
//!
//! The file is opened at the first record. Every editor starts one of these programs and
//! all but one end at once, so one with nothing to report leaves the log alone.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use support::forensics::sink::BoundedLog;

const LOG_FILE: &str = "session-manager.log";

struct Diary {
    path: PathBuf,
    /// Set once this process is the Manager, which alone may rotate the log.
    elected: AtomicBool,
    book: Mutex<Option<BoundedLog>>,
}

static DIARY: OnceLock<Diary> = OnceLock::new();

thread_local! {
    /// Set while this thread opens the log, which can itself log.
    static OPENING: Cell<bool> = const { Cell::new(false) };
}

/// Send what is logged from here on to the log under `app_state`.
pub(crate) fn install(app_state: &Path) {
    let diary = DIARY.get_or_init(|| Diary::new(app_state));
    if log::set_logger(diary).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// This process is the Manager: head what follows with the line that says so.
pub(crate) fn elected() {
    let Some(diary) = DIARY.get() else {
        return;
    };
    diary.elect();
}

/// Run `open` with what it logs on this thread dropped.
fn while_opening<T>(open: impl FnOnce() -> T) -> T {
    OPENING.set(true);
    let opened = open();
    OPENING.set(false);
    opened
}

impl Diary {
    fn new(app_state: &Path) -> Self {
        Self {
            path: app_state.join(LOG_FILE),
            elected: AtomicBool::new(false),
            book: Mutex::new(None),
        }
    }

    fn book(&self) -> std::sync::MutexGuard<'_, Option<BoundedLog>> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the log anew, as its keeper.
    fn elect(&self) {
        self.elected.store(true, Ordering::SeqCst);
        let mut book = self.book();
        *book = self.open();
    }

    /// `None` when it cannot be opened, which ends nobody: there is nowhere to say so.
    fn open(&self) -> Option<BoundedLog> {
        let (version, pid) = (support::VERSION, std::process::id());
        while_opening(|| {
            if self.elected.load(Ordering::SeqCst) {
                let header = format!("scribobulate session manager {version}, pid {pid}\n");
                BoundedLog::open(&self.path, &header)
            } else {
                let header = format!("scrib-manager {version}, pid {pid}, not the Manager\n");
                BoundedLog::append_to(&self.path, &header)
            }
        })
        .ok()
    }
}

impl log::Log for Diary {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        // One logged by the opening of the log is dropped: the lock it would wait for
        // may be this thread's own.
        if !self.enabled(record.metadata()) || OPENING.get() {
            return;
        }
        let mut book = self.book();
        if book.is_none() {
            *book = self.open();
        }
        if let Some(book) = book.as_ref() {
            book.record(record.level(), record.target(), &record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Log as _;

    fn say(diary: &Diary) {
        diary.log(
            &log::Record::builder()
                .args(format_args!("something"))
                .level(log::Level::Warn)
                .build(),
        );
    }

    /// Mutation: the flag not looked at, so that the thread waits for itself.
    #[test]
    fn a_record_logged_by_the_opening_of_the_log_is_dropped() {
        let (done, returned) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let folder = tempfile::tempdir().unwrap();
            let diary = Diary::new(folder.path());
            let _held = diary.book();
            while_opening(|| say(&diary));
            done.send(()).unwrap();
        });
        assert!(returned
            .recv_timeout(std::time::Duration::from_secs(10))
            .is_ok());
    }

    /// Mutations: a program that is not the Manager opens the log as its keeper does;
    /// the Manager keeps what it opened before it was elected.
    #[test]
    fn only_the_manager_rotates_the_log() {
        let folder = tempfile::tempdir().unwrap();
        let diary = Diary::new(folder.path());
        std::fs::write(&diary.path, vec![b'x'; 2 << 20]).unwrap();
        let rotated = folder.path().join(format!("{LOG_FILE}.1"));
        say(&diary);
        say(&diary);
        assert!(!rotated.exists(), "a program that is not the Manager");
        diary.elect();
        assert!(rotated.exists(), "the Manager");
    }
}
