//! The platform a test supplies: it runs nothing, remembers what it was asked to run, and
//! ends or gets ready when the test says so. Compiled only into test builds.

use super::{Awaits, Failure, Platform, Startable, State, Supplies};
use crate::SessionName;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The end code the stand-in explains as a refused approval; every other is a failure.
pub const REFUSED_APPROVAL: i32 = 2;
/// An end code of the stand-in's that means another copy is updating.
pub const ANOTHER_UPDATE: i32 = 3;

/// What became of the installer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installer {
    NotStarted,
    Running(State),
    Cancelled,
    Proceeded,
}

/// What it was started with.
#[derive(Clone, Debug)]
pub struct Started {
    /// What the locked handle held when it was started.
    pub content: Vec<u8>,
    pub instance: Option<String>,
    pub wait: u32,
}

struct Shared {
    installed: Option<String>,
    can_update: bool,
    is_elevated: bool,
    outranks_the_user: bool,
    installer: Installer,
    started: Option<Started>,
    /// How often the right to come to the front was passed on.
    fronted: usize,
    /// Its installer is ready, and does not answer when it is told to go on.
    is_deaf: bool,
}

/// A handle on the stand-in, for the test.
#[derive(Clone)]
pub struct StandIn(Arc<Mutex<Shared>>);

thread_local! {
    static IN_FORCE: RefCell<Option<StandIn>> = const { RefCell::new(None) };
}

/// This thread's stand-in, or one that can do nothing. Never the real platform.
pub(super) fn in_force() -> Platform {
    IN_FORCE.with_borrow(|stand_in| match stand_in {
        Some(stand_in) => stand_in.platform(),
        None => {
            let nothing = StandIn::new();
            nothing.0.lock().unwrap().can_update = false;
            nothing.platform()
        }
    })
}

/// Keeps a stand-in in force on this thread.
#[cfg(feature = "test-support")]
#[must_use]
pub struct InForce;

#[cfg(feature = "test-support")]
impl Drop for InForce {
    fn drop(&mut self) {
        IN_FORCE.set(None);
    }
}

impl Default for StandIn {
    fn default() -> Self {
        Self::new()
    }
}

impl StandIn {
    /// One that can update, and reads no installed version.
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Shared {
            installed: None,
            can_update: true,
            is_elevated: false,
            outranks_the_user: false,
            installer: Installer::NotStarted,
            started: None,
            fronted: 0,
            is_deaf: false,
        })))
    }

    /// One that says its copy cannot be replaced.
    #[cfg(feature = "test-support")]
    pub fn unable() -> Self {
        let stand_in = Self::new();
        stand_in.0.lock().unwrap().can_update = false;
        stand_in
    }

    pub fn platform(&self) -> Platform {
        Platform(Arc::new(self.clone()))
    }

    /// Answer [`Platform::current`] on this thread with this one until dropped.
    #[cfg(feature = "test-support")]
    pub fn in_force(&self) -> InForce {
        crate::selection::select();
        IN_FORCE.set(Some(self.clone()));
        InForce
    }

    pub fn install(&self, version: &str) {
        self.0.lock().unwrap().installed = Some(version.to_owned());
    }

    /// Have this process run as administrator.
    pub fn be_elevated(&self) {
        self.be_elevated_as_every_program();
        self.0.lock().unwrap().outranks_the_user = true;
    }

    /// Have it do so where the user's other programs do as well: User Account Control is off.
    pub fn be_elevated_as_every_program(&self) {
        self.0.lock().unwrap().is_elevated = true;
    }

    pub fn set(&self, state: State) {
        self.0.lock().unwrap().installer = Installer::Running(state);
    }

    pub fn installer(&self) -> Installer {
        self.0.lock().unwrap().installer
    }

    /// Have the installer be ready and yet fail to go on.
    pub fn be_deaf(&self) {
        self.0.lock().unwrap().is_deaf = true;
        self.set(State::Ready);
    }

    #[cfg(feature = "test-support")]
    pub fn fronted(&self) -> usize {
        self.0.lock().unwrap().fronted
    }

    pub fn started(&self) -> Option<Started> {
        self.0.lock().unwrap().started.clone()
    }
}

impl Supplies for StandIn {
    fn installed_version(&self) -> Option<String> {
        self.0.lock().unwrap().installed.clone()
    }

    fn can_update_itself(&self) -> bool {
        self.0.lock().unwrap().can_update
    }

    fn is_elevated(&self) -> bool {
        self.0.lock().unwrap().is_elevated
    }

    fn outranks_the_user(&self) -> bool {
        self.0.lock().unwrap().outranks_the_user
    }

    fn lock_installer(&self, path: &Path) -> io::Result<Box<dyn Startable>> {
        Ok(Box::new(LockedFile {
            file: File::open(path)?,
            stand_in: self.clone(),
        }))
    }

    fn explain(&self, code: i32) -> Failure {
        match code {
            REFUSED_APPROVAL => Failure::Approval,
            ANOTHER_UPDATE => Failure::AnotherUpdate,
            _ => Failure::Failed,
        }
    }

    fn pass_front(&self) {
        self.0.lock().unwrap().fronted += 1;
    }
}

struct LockedFile {
    file: File,
    stand_in: StandIn,
}

impl Read for LockedFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

impl Startable for LockedFile {
    fn start(mut self: Box<Self>, instance: Option<&SessionName>, wait: u32) -> Box<dyn Awaits> {
        let mut content = Vec::new();
        self.file.rewind().unwrap();
        self.file.read_to_end(&mut content).unwrap();
        let mut shared = self.stand_in.0.lock().unwrap();
        shared.started = Some(Started {
            content,
            instance: instance.map(|name| name.shown().to_owned()),
            wait,
        });
        shared.installer = Installer::Running(State::Waiting);
        drop(shared);
        Box::new(Running(self.stand_in))
    }
}

/// The running installer.
struct Running(StandIn);

impl Awaits for Running {
    fn state(&self) -> State {
        match self.0.installer() {
            Installer::Running(state) => state,
            other => panic!("asked for the state of an installer that is {other:?}"),
        }
    }

    fn cancel(self: Box<Self>) {}

    /// Agrees to go on whether or not it is ready: that it is not asked too early is for
    /// the code under test to see to.
    fn proceed(self: Box<Self>) -> Result<(), State> {
        let mut shared = self.0 .0.lock().unwrap();
        if shared.is_deaf {
            return Err(State::Ended(1));
        }
        shared.installer = Installer::Proceeded;
        Ok(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut shared = self.0 .0.lock().unwrap();
        if matches!(shared.installer, Installer::Running(_)) {
            shared.installer = Installer::Cancelled;
        }
    }
}
