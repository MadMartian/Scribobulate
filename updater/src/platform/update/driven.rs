//! Linux only, in an unoptimised source build asked for it: a platform for driving an update
//! with real programs, where there is otherwise none. Its installer is the downloaded file,
//! run by `/bin/sh` with the pid to wait for and the session to start again, so it is what
//! the throwaway key signed. Beside `SCRIB_UPDATE_TEST_ADDRESS` and `_KEY`; no published
//! build holds this.

use super::{Awaits, Failure, Startable, State, Supplies};
use crate::SessionName;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Set, to any value, to have this platform in force.
const SWITCH: &str = "SCRIB_UPDATE_TEST_INSTALLER";

pub(crate) fn is_asked_for() -> bool {
    std::env::var_os(SWITCH).is_some()
}

pub(super) struct Driven;

impl Supplies for Driven {
    fn installed_version(&self) -> Option<String> {
        None
    }

    fn can_update_itself(&self) -> bool {
        true
    }

    fn is_elevated(&self) -> bool {
        false
    }

    fn outranks_the_user(&self) -> bool {
        false
    }

    fn lock_installer(&self, path: &Path) -> io::Result<Box<dyn Startable>> {
        Ok(Box::new(Script {
            file: File::open(path)?,
            path: path.to_owned(),
        }))
    }

    fn explain(&self, _code: i32) -> Failure {
        Failure::Failed
    }

    fn pass_front(&self) {}
}

struct Script {
    file: File,
    path: PathBuf,
}

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

impl Startable for Script {
    fn start(self: Box<Self>, instance: Option<&SessionName>, _wait: u32) -> Box<dyn Awaits> {
        use std::os::unix::process::CommandExt;
        let child = Command::new("/bin/sh")
            .arg(&self.path)
            .arg(std::process::id().to_string())
            .arg(instance.map_or("", SessionName::shown))
            .stdin(Stdio::null())
            .process_group(0)
            .spawn()
            .inspect_err(|e| log::warn!("the stand-in installer did not start: {e}"));
        Box::new(Running(RefCell::new(child.ok())))
    }
}

struct Running(RefCell<Option<Child>>);

impl Awaits for Running {
    fn state(&self) -> State {
        match self.0.borrow_mut().as_mut().map(Child::try_wait) {
            Some(Ok(None)) => State::Ready,
            Some(Ok(Some(status))) => State::Ended(status.code().unwrap_or(1)),
            _ => State::Ended(1),
        }
    }

    fn cancel(self: Box<Self>) {
        if let Some(child) = self.0.borrow_mut().as_mut() {
            drop(child.kill());
            drop(child.wait());
        }
    }

    fn proceed(self: Box<Self>) -> Result<(), State> {
        match self.state() {
            State::Ready => Ok(()),
            other => Err(other),
        }
    }
}
