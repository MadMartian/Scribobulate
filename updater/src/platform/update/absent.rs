//! A platform on which this copy cannot replace itself. Its types have no values, so
//! nothing here can be locked, started or told to go on.

use super::{Failure, State};
use crate::{Host, SessionName};
use std::convert::Infallible;
use std::io::{self, Read};
use std::path::Path;

pub(super) fn installed_version() -> Option<String> {
    None
}

pub(super) fn can_update_itself(_host: &Host) -> bool {
    false
}

pub(super) fn is_elevated() -> bool {
    false
}

pub(super) fn lock_installer(_path: &Path, _host: &Host) -> io::Result<LockedInstaller> {
    Err(io::ErrorKind::Unsupported.into())
}

pub(super) fn pass_front() {}

pub(super) fn explain(_code: i32) -> Failure {
    Failure::Failed
}

pub(super) enum LockedInstaller {}

impl LockedInstaller {
    pub(super) fn start(self, _instance: Option<&SessionName>, _wait_seconds: u32) -> Pending {
        match self {}
    }
}

impl Read for LockedInstaller {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        match *self {}
    }
}

/// A field rather than a variant, so that the seam's one adapter is not dead code here.
pub(super) struct Pending(Infallible);

impl Pending {
    pub(super) fn state(&self) -> State {
        match self.0 {}
    }

    pub(super) fn cancel(self) {
        match self.0 {}
    }

    pub(super) fn proceed(self) -> Result<(), State> {
        match self.0 {}
    }
}
