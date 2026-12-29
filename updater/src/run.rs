//! One update, from the reader's click to an installer that waits for this process to end
//! (TDD 32.12–32.18).
//!
//! It is driven by [`Update::poll`], several times a second, and says each time where it is
//! ([`Now`]). It holds no window, no widget and no session, and hands its slow parts to
//! whoever drives it as plain [`Work`], so a process without windows can run it as it is.
//!
//! The order is the safety of it. The version on disk is read before anything is
//! downloaded and again before the installer is started. The installer is started only
//! from a [`Verified`], which only the check of the locked file gives. It is told to go on
//! only by [`Update::proceed`], and only while it is ready. Dropping an `Update` at any
//! point before that cancels it and removes what it downloaded.

use super::manifest::Version;
use super::staging::Staging;
use super::{describe, Failure, Offer, Source};
use crate::platform::update::{self as platform, Pending, Platform, Refusal, State, Verified};
use crate::Host;
use fetch::download::{DownloadError, Progress};
use fetch::FetchError;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

/// A slow part, to be run once, off the main thread.
pub type Work = Box<dyn FnOnce() + Send>;

/// Where an update is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Now {
    /// This many bytes have arrived.
    Downloading(u64),
    /// Everything has arrived and is being checked.
    Checking,
    /// The installer is getting ready, which includes asking for approval.
    Preparing,
    /// The installer waits for this process to end.
    Ready,
    /// It came to this, and will not move again.
    Over(Outcome),
}

/// How an update ended with this process still running. Nothing was changed by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The version, or this later one, was installed already.
    AlreadyInstalled(Version),
    /// Why there is none, to follow "Scribobulate was not updated:".
    Failed(String),
}

impl Outcome {
    fn failed(failure: Failure) -> Self {
        log::warn!("updates: not updated: {}", failure.logged);
        Self::Failed(failure.told)
    }
}

/// What the download comes to.
enum Prepared {
    AlreadyInstalled(Version),
    Checked(Verified, Staging),
}

enum Stage {
    Downloading(Receiver<Result<Prepared, Failure>>),
    /// The installer first, so that it is gone before the folder it is in.
    Started(Pending, Staging),
    /// The installer ended; what is installed is being looked up.
    Ended(Receiver<Outcome>),
    Over(Outcome),
    /// Handed over, or never to be.
    Gone,
}

/// See the module's own comment.
pub struct Update {
    offer: Offer,
    platform: Platform,
    host: Host,
    progress: Arc<Progress>,
    off_main: Rc<dyn Fn(Work)>,
    stage: Stage,
}

/// How the reader is told that the download is not to be trusted.
const NOT_WHAT_WAS_SIGNED: &str = "the download is not the file the project signed";

impl Update {
    /// Start updating to `offer`, from `source`. `off_main` runs each slow part.
    pub fn begin(
        offer: Offer,
        source: Source,
        platform: Platform,
        host: Host,
        off_main: impl Fn(Work) + 'static,
    ) -> Self {
        let progress: Arc<Progress> = Arc::default();
        let (done, prepared) = std::sync::mpsc::channel();
        let work = {
            let (platform, progress) = (platform.clone(), Arc::clone(&progress));
            // An update cancelled meanwhile hears nothing, and what is sent to it is
            // dropped here, its folder with it.
            move || drop(done.send(prepare(&offer, &source, &platform, host, &progress)))
        };
        off_main(Box::new(work));
        Self {
            offer,
            platform,
            host,
            progress,
            off_main: Rc::new(off_main),
            stage: Stage::Downloading(prepared),
        }
    }

    pub fn offer(&self) -> Offer {
        self.offer
    }

    /// Move on as far as possible without waiting, and say where that is.
    pub fn poll(&mut self) -> Now {
        match &self.stage {
            Stage::Downloading(prepared) => match prepared.try_recv() {
                Err(TryRecvError::Empty) => return self.downloading(),
                Ok(Ok(Prepared::Checked(installer, staging))) => {
                    log::info!("updates: {} is checked; starting it", self.offer.version);
                    let pending = installer.start(self.host.current().as_ref());
                    self.stage = Stage::Started(pending, staging);
                }
                Ok(Ok(Prepared::AlreadyInstalled(version))) => {
                    self.stage = Stage::Over(Outcome::AlreadyInstalled(version));
                }
                Ok(Err(failure)) => self.stage = Stage::Over(Outcome::failed(failure)),
                Err(TryRecvError::Disconnected) => self.stage = Stage::Over(stopped()),
            },
            Stage::Ended(outcome) => match outcome.try_recv() {
                Err(TryRecvError::Empty) => return Now::Preparing,
                Ok(outcome) => self.stage = Stage::Over(outcome),
                Err(TryRecvError::Disconnected) => self.stage = Stage::Over(stopped()),
            },
            Stage::Started(..) | Stage::Over(_) | Stage::Gone => {}
        }
        match &self.stage {
            Stage::Started(pending, _) => match pending.state() {
                State::Waiting => Now::Preparing,
                State::Ready => Now::Ready,
                State::Ended(code) => {
                    self.look_up_what_happened(code);
                    Now::Preparing
                }
            },
            Stage::Over(outcome) => Now::Over(outcome.clone()),
            Stage::Downloading(_) | Stage::Ended(_) => Now::Preparing,
            Stage::Gone => Now::Over(stopped()),
        }
    }

    fn downloading(&self) -> Now {
        let received = self.progress.received();
        let expected = self.offer.download.map_or(0, |download| download.size);
        if received < expected {
            Now::Downloading(received)
        } else {
            Now::Checking
        }
    }

    /// The installer ended by itself with `code`. Another copy may have installed the
    /// version at the same moment, which is no failure, so the disk is asked first.
    fn look_up_what_happened(&mut self, code: i32) {
        log::warn!("updates: the installer ended with {code}");
        let (done, outcome) = std::sync::mpsc::channel();
        let (platform, wanted) = (self.platform.clone(), self.offer.version);
        // The installer and its folder go now.
        self.stage = Stage::Ended(outcome);
        (self.off_main)(Box::new(move || {
            let outcome = match installed_at_least(&platform, wanted) {
                Some(version) => Outcome::AlreadyInstalled(version),
                None => Outcome::failed(Failure::new(
                    failure_told(platform.explain(code)),
                    format!("the installer ended with {code}"),
                )),
            };
            drop(done.send(outcome));
        }));
    }

    /// Tell the installer to go on once this process has ended: the last thing this process
    /// does. Refused, and cancelled, unless the installer is ready at this moment.
    pub fn proceed(mut self) -> Result<(), State> {
        match std::mem::replace(&mut self.stage, Stage::Gone) {
            Stage::Started(pending, staging) => {
                match pending.state() {
                    State::Ready => pending.proceed()?,
                    other => return Err(other),
                }
                staging.leave();
                Ok(())
            }
            _ => Err(State::Waiting),
        }
    }
}

impl Drop for Update {
    fn drop(&mut self) {
        self.progress.cancel();
        if let Stage::Started(pending, _staging) = std::mem::replace(&mut self.stage, Stage::Gone) {
            pending.cancel();
        }
    }
}

/// The part that ended without a word: it panicked, and the log has why.
fn stopped() -> Outcome {
    Outcome::Failed("something went wrong; the log has the details".to_owned())
}

/// What a failure is called to the reader, to follow "Scribobulate was not updated:".
pub fn failure_told(failure: platform::Failure) -> &'static str {
    match failure {
        platform::Failure::AnotherUpdate => "another update is in progress",
        platform::Failure::InUse => "some of its files were in use",
        platform::Failure::Approval => "approval was not given",
        platform::Failure::Runtime => "a component the new version needs could not be installed",
        platform::Failure::Failed => "the installer failed",
    }
}

/// The version on disk, if it is `wanted` or later.
pub fn installed_at_least(platform: &Platform, wanted: Version) -> Option<Version> {
    let installed = platform.installed_version()?;
    match installed.parse::<Version>() {
        Ok(version) => (version >= wanted).then_some(version),
        Err(why) => {
            log::warn!("updates: cannot read the installed version: {why}");
            None
        }
    }
}

/// Everything before the installer is started. Runs off the main thread.
fn prepare(
    offer: &Offer,
    source: &Source,
    platform: &Platform,
    host: Host,
    progress: &Arc<Progress>,
) -> Result<Prepared, Failure> {
    if let Some(version) = installed_at_least(platform, offer.version) {
        return Ok(Prepared::AlreadyInstalled(version));
    }
    let wanted = offer.download.ok_or_else(|| {
        Failure::new(
            "its release has no installer for this system",
            "no installer",
        )
    })?;
    let _ = super::sweep(host);
    let unsaved = |e: std::io::Error| {
        Failure::new("the download could not be saved", format!("staging: {e}"))
    };
    let staging = Staging::new(host).map_err(unsaved)?;
    let (path, mut file) = staging.create(&wanted.file_name()).map_err(unsaved)?;
    log::info!("updates: downloading {}", offer.version);
    source
        .download(&wanted, &mut file, progress)
        .map_err(|error| not_downloaded(&error, progress.received() > 0))?;
    // Closed first: the platform may refuse to lock a file somebody can write to.
    drop(file);
    let unreadable = |e: std::io::Error| {
        Failure::new(
            "the download could not be read",
            format!("the installer: {e}"),
        )
    };
    let installer = platform
        .lock_installer(&path)
        .map_err(unreadable)?
        .verify(wanted.size, &wanted.sha256)
        .map_err(|refusal| match refusal {
            Refusal::Different => Failure::new(NOT_WHAT_WAS_SIGNED, "size or digest differs"),
            Refusal::Unreadable(e) => unreadable(e),
        })?;
    // The download took a while, and another copy may have updated meanwhile.
    if let Some(version) = installed_at_least(platform, offer.version) {
        return Ok(Prepared::AlreadyInstalled(version));
    }
    Ok(Prepared::Checked(installer, staging))
}

fn not_downloaded(error: &DownloadError, has_begun: bool) -> Failure {
    let told = match error {
        DownloadError::Fetch(FetchError::TooLarge) => NOT_WHAT_WAS_SIGNED.to_owned(),
        DownloadError::Fetch(_) if has_begun => {
            "the download failed: the connection to GitHub was lost".to_owned()
        }
        DownloadError::Fetch(error) => format!("the download failed: {}", describe(error).told),
        DownloadError::Incomplete => "the download failed: it was cut short".to_owned(),
        DownloadError::Store(_) => "the download could not be saved".to_owned(),
        DownloadError::Cancelled => "it was cancelled".to_owned(),
    };
    Failure::new(told, format!("download: {error}"))
}

#[cfg(test)]
mod tests;
