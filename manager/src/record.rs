//! The one record of what is remembered about updates: `updates.toml` in the everyday
//! session's state folder (SCHEMA § The update record), read and written by the Manager
//! alone.
//!
//! The first Manager that finds none takes over what the everyday session file holds in
//! `[updates]`, where every copy kept its own answers before. A record that reads as
//! nothing we know starts again, which withdraws consent.
//!
//! **The record is read again before each change**: on Windows a user signed in twice has
//! two Managers and one record. Where it cannot be, nothing is changed or checked on the
//! strength of what was read earlier; only an answer of the reader's is.
//!
//! **A file that is there and cannot be read** may hold the reader's answers. The record
//! then writes nothing by itself, and only an answer the reader gives does.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sessions::statehome::UPDATE_RECORD as RECORD;
use updater::UpdateSession;

const LOG_TARGET: &str = "scribobulate::manager";

/// The everyday session's file (SCHEMA § Session file).
const SESSION_FILE: &str = "session.toml";

/// More than either file ever holds.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) struct Record {
    path: PathBuf,
    saved: UpdateSession,
    /// What the file held when it was last read or written.
    known: UpdateSession,
    /// A file could not be read, and the reader has answered nothing since: not written.
    held: bool,
    /// The last write failed: the file is older than what is here.
    unsaved: bool,
}

impl Record {
    pub(crate) fn open(app_state: &Path) -> Self {
        let path = app_state.join(RECORD);
        match read(&path) {
            Ok(Some(text)) => match toml::from_str(&text) {
                Ok(saved) => Self::new(path, saved, false),
                Err(e) => Self::again(path, &e),
            },
            Ok(None) => match taken_over(&app_state.join(SESSION_FILE)) {
                Ok(saved) => Self::started(path, saved),
                Err(e) => {
                    log::warn!(target: LOG_TARGET, "cannot read the session file: {e}");
                    Self::new(path, UpdateSession::default(), true)
                }
            },
            // Not text: read, and nothing in it to keep.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Self::again(path, &e),
            Err(e) => {
                log::warn!(target: LOG_TARGET, "cannot read the update record: {e}");
                Self::new(path, UpdateSession::default(), true)
            }
        }
    }

    fn new(path: PathBuf, saved: UpdateSession, held: bool) -> Self {
        Self {
            path,
            known: saved.clone(),
            saved,
            held,
            unsaved: false,
        }
    }

    /// Take what the file now holds, or write what could not be written before. `false`
    /// where neither can be done: what is here may then not be what stands.
    pub(crate) fn refresh(&mut self) -> bool {
        if self.unsaved {
            // Another may have written since: only what changed here goes over it.
            let theirs = read(&self.path).ok().flatten();
            if let Some(theirs) = theirs.and_then(|text| toml::from_str(&text).ok()) {
                self.saved = merged(&self.known, &self.saved, theirs);
            }
            self.write();
            return !self.unsaved;
        }
        let why = match read(&self.path) {
            Ok(None) => return true,
            Ok(Some(text)) => match toml::from_str(&text) {
                Ok(saved) => {
                    self.known = UpdateSession::clone(&saved);
                    self.saved = saved;
                    self.held = false;
                    return true;
                }
                Err(e) => support::quoted::logged(&e.to_string()).to_string(),
            },
            Err(e) => e.to_string(),
        };
        log::warn!(target: LOG_TARGET, "cannot read the update record: {why}");
        false
    }

    fn again(path: PathBuf, why: &dyn std::fmt::Display) -> Self {
        // The parser quotes the file's line, at whatever length.
        let why = support::quoted::logged(&why.to_string());
        log::warn!(target: LOG_TARGET, "the update record starts again: {why}");
        Self::started(path, UpdateSession::default())
    }

    fn started(path: PathBuf, saved: UpdateSession) -> Self {
        let mut record = Self::new(path, saved, false);
        record.write();
        record
    }

    pub(crate) fn saved(&self) -> &UpdateSession {
        &self.saved
    }

    /// Change what is remembered, and save it at once so that a crash keeps it.
    pub(crate) fn amend(&mut self, change: impl FnOnce(&mut UpdateSession)) {
        if !self.refresh() {
            return;
        }
        let before = self.saved.clone();
        change(&mut self.saved);
        if self.saved != before && !self.held {
            self.write();
        }
    }

    /// [`amend`](Self::amend) for an answer the reader gave, which is saved whatever could
    /// not be read: from then on the record is this Manager's own.
    pub(crate) fn answer(&mut self, change: impl FnOnce(&mut UpdateSession)) {
        self.refresh();
        let was_held = std::mem::take(&mut self.held);
        let before = self.saved.clone();
        change(&mut self.saved);
        if was_held || self.saved != before || self.unsaved {
            self.write();
        }
    }

    fn write(&mut self) {
        let written = toml::to_string(&self.saved)
            .map_err(io::Error::other)
            .and_then(|text| support::atomic_io::write_atomic(&self.path, &text));
        self.unsaved = written.is_err();
        if !self.unsaved {
            self.known = self.saved.clone();
        }
        if let Err(e) = written {
            log::warn!(target: LOG_TARGET, "cannot save the update record: {e}");
        }
    }
}

/// `theirs`, with what `ours` has changed since `known`.
fn merged(known: &UpdateSession, ours: &UpdateSession, theirs: UpdateSession) -> UpdateSession {
    macro_rules! each {
        ($($field:ident),+) => {
            UpdateSession {
                $($field: if ours.$field == known.$field {
                    theirs.$field
                } else {
                    ours.$field.clone()
                }),+
            }
        };
    }
    each!(automatic, asked, launched, last_check, skipped, newest)
}

/// The text of the file at `path`, or `None` when there is none.
pub(crate) fn read(path: &Path) -> io::Result<Option<String>> {
    // Not a pipe or a device, which reading would wait on.
    match std::fs::metadata(path) {
        Ok(file) if file.is_file() => {}
        Ok(_) => return Err(io::Error::other("it is not a file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES)
        .read_to_string(&mut text)?;
    Ok(Some(text))
}

/// The `[updates]` of the session file at `path`; nothing where there is no file, or no
/// table that reads.
fn taken_over(path: &Path) -> io::Result<UpdateSession> {
    let text = match read(path) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(UpdateSession::default()),
        // Not text: the editor sets it aside, and there is nothing to take.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ok(UpdateSession::default()),
        Err(e) => return Err(e),
    };
    let updates = toml::from_str::<toml::Table>(&text)
        .ok()
        .and_then(|mut session| session.remove("updates"));
    Ok(updates
        .and_then(|table| table.try_into().ok())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agreed() -> UpdateSession {
        UpdateSession {
            automatic: true,
            asked: true,
            launched: true,
            last_check: Some(5),
            skipped: Some("2.0.0".to_owned()),
            newest: Some("2.0.0".to_owned()),
        }
    }

    fn session_file(folder: &Path, updates: &UpdateSession) {
        let table = toml::to_string(updates).unwrap();
        let text = format!("preview_theme = \"sepia\"\n\n[updates]\n{table}");
        std::fs::write(folder.join(SESSION_FILE), text).unwrap();
    }

    /// Mutations: take nothing over; take it over again from a record that exists; keep the
    /// takeover in memory alone.
    #[test]
    fn the_first_record_takes_over_the_everyday_session_and_only_the_first() {
        let dir = tempfile::tempdir().unwrap();
        session_file(dir.path(), &agreed());
        // Another session's answers are not looked at.
        let other = dir.path().join("instances").join("work");
        std::fs::create_dir_all(&other).unwrap();
        session_file(&other, &UpdateSession::default());
        assert_eq!(*Record::open(dir.path()).saved(), agreed());
        assert!(dir.path().join(RECORD).is_file());

        session_file(dir.path(), &UpdateSession::default());
        assert_eq!(*Record::open(dir.path()).saved(), agreed());
    }

    #[test]
    fn with_no_session_file_the_record_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(*Record::open(dir.path()).saved(), UpdateSession::default());
        session_file(dir.path(), &agreed());
        assert_eq!(*Record::open(dir.path()).saved(), UpdateSession::default());
    }

    /// Mutation: take the session file's answers over a damaged record, which could give
    /// back a consent the reader withdrew.
    #[test]
    fn a_record_that_cannot_be_read_starts_again_without_consent() {
        for damaged in [&b"automatic = 7"[..], b"not toml [", b"\xff\xfe"] {
            let dir = tempfile::tempdir().unwrap();
            session_file(dir.path(), &agreed());
            std::fs::write(dir.path().join(RECORD), damaged).unwrap();
            assert_eq!(*Record::open(dir.path()).saved(), UpdateSession::default());
            let written = std::fs::read_to_string(dir.path().join(RECORD)).unwrap();
            assert!(written.contains("automatic = false"), "{written}");
        }
    }

    /// Mutations: write by itself over a file that cannot be read; keep the reader's answer
    /// in memory alone; write an answer only when it changes something.
    #[test]
    fn a_session_file_that_cannot_be_read_is_not_written_over_until_the_reader_answers() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in its place is there and cannot be read, on every system.
        std::fs::create_dir(dir.path().join(SESSION_FILE)).unwrap();
        let mut record = Record::open(dir.path());
        record.amend(|saved| saved.launched = true);
        record.amend(|saved| saved.asked = true);
        assert!(!dir.path().join(RECORD).exists());
        // As it already stands in memory.
        record.answer(|saved| saved.asked = true);
        assert!(Record::open(dir.path()).saved().asked);
        record.amend(|saved| saved.last_check = Some(7));
        assert_eq!(Record::open(dir.path()).saved().last_check, Some(7));
    }

    #[cfg(unix)]
    #[test]
    fn a_record_that_cannot_be_opened_is_not_written_over_until_the_reader_answers() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(RECORD);
        let text = toml::to_string(&agreed()).unwrap();
        std::fs::write(&path, &text).unwrap();
        let mode = |mode| {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o000);
        if std::fs::File::open(&path).is_ok() {
            support::testsymlink::skipped("TDD 33.20", "this account reads any file");
            return;
        }
        let mut record = Record::open(dir.path());
        record.amend(|saved| saved.launched = true);
        mode(0o600);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        record.answer(|saved| saved.automatic = false);
        assert!(!Record::open(dir.path()).saved().automatic);
    }

    /// Two Managers of one record. Mutation: a change made to the copy read earlier.
    #[test]
    fn a_change_keeps_what_another_manager_has_written_since() {
        let dir = tempfile::tempdir().unwrap();
        let (mut one, mut other) = (Record::open(dir.path()), Record::open(dir.path()));
        one.answer(|saved| saved.automatic = true);
        other.amend(|saved| saved.last_check = Some(7));
        one.answer(|saved| saved.skipped = Some("2.0.0".to_owned()));
        let saved = Record::open(dir.path()).saved().clone();
        assert!(saved.automatic);
        assert_eq!(saved.last_check, Some(7));
        assert_eq!(saved.skipped.as_deref(), Some("2.0.0"));
    }

    /// Mutation: the old file read over an answer that could not be written.
    #[test]
    fn an_answer_that_could_not_be_written_is_not_read_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = Record::open(dir.path());
        record.path = dir.path().join("gone").join(RECORD);
        record.answer(|saved| saved.automatic = true);
        std::fs::create_dir(dir.path().join("gone")).unwrap();
        std::fs::write(&record.path, "automatic = false").unwrap();
        record.refresh();
        assert!(record.saved().automatic);
    }

    /// Mutations: the whole record written over what another has written since; what
    /// changed here lost to it.
    #[test]
    fn a_write_made_good_keeps_what_another_wrote_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = Record::open(dir.path());
        record.answer(|saved| saved.automatic = true);
        record.path = dir.path().join("gone").join(RECORD);
        record.amend(|saved| saved.last_check = Some(7));
        std::fs::create_dir(dir.path().join("gone")).unwrap();
        std::fs::write(&record.path, "automatic = false").unwrap();
        record.refresh();
        assert!(!record.saved().automatic);
        assert_eq!(record.saved().last_check, Some(7));
    }

    /// Mutation: one of the fields left out, so that what changed here is lost.
    #[test]
    fn a_write_made_good_keeps_each_thing_that_changed_here() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = Record::open(dir.path());
        record.path = dir.path().join("gone").join(RECORD);
        let all = UpdateSession {
            automatic: true,
            asked: true,
            launched: true,
            last_check: Some(7),
            skipped: Some("2.0.0".to_owned()),
            newest: Some("3.0.0".to_owned()),
        };
        record.amend(|saved| *saved = all.clone());
        std::fs::create_dir(dir.path().join("gone")).unwrap();
        std::fs::write(&record.path, "automatic = false").unwrap();
        record.refresh();
        assert_eq!(*record.saved(), all);
        assert_eq!(read(&record.path).unwrap(), toml::to_string(&all).ok());
    }

    /// Mutation: what was read from another's writing taken for a change made here, which
    /// brings back a consent the reader has withdrawn there.
    #[test]
    fn what_was_only_read_is_not_written_over_what_another_wrote_later() {
        let dir = tempfile::tempdir().unwrap();
        let mut record = Record::open(dir.path());
        let path = record.path.clone();
        std::fs::write(&path, "automatic = true").unwrap();
        assert!(record.refresh() && record.saved().automatic, "the control");
        record.path = dir.path().join("gone").join(RECORD);
        // Not by way of a look at the file, which is not there.
        record.saved.last_check = Some(7);
        record.write();
        record.path = path;
        std::fs::write(&record.path, "automatic = false").unwrap();
        assert!(record.refresh());
        assert!(!record.saved().automatic);
        assert_eq!(record.saved().last_check, Some(7));
    }

    /// Mutation: what the parser says logged as it says it.
    #[test]
    fn what_a_damaged_record_holds_is_not_poured_into_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let line = format!("automatic = {}\n", "x".repeat(100_000));
        std::fs::write(dir.path().join(RECORD), line).unwrap();
        let capture = support::testlog::capture();
        let _record = Record::open(dir.path());
        let records = capture.records();
        assert!(!records.is_empty(), "the control");
        assert!(records.iter().all(|r| r.message.len() < 2000));
    }

    #[test]
    fn a_change_is_saved_at_once() {
        let dir = tempfile::tempdir().unwrap();
        Record::open(dir.path()).amend(|saved| saved.automatic = true);
        assert!(Record::open(dir.path()).saved().automatic);
    }

    /// Mutations: what could not be written left for good; tried again by a change of
    /// something alone.
    #[test]
    fn a_failed_write_is_made_good_by_whatever_comes_next() {
        type Next = fn(&mut Record);
        let nexts: [Next; 3] = [
            |record| record.amend(|_| {}),
            |record| record.answer(|_| {}),
            |record| assert!(record.refresh()),
        ];
        for next in nexts {
            let dir = tempfile::tempdir().unwrap();
            let mut record = Record::open(dir.path());
            record.path = dir.path().join("gone").join(RECORD);
            record.answer(|saved| saved.asked = true);
            assert!(!record.refresh(), "nowhere to write it yet");
            std::fs::create_dir(dir.path().join("gone")).unwrap();
            next(&mut record);
            let text = std::fs::read_to_string(&record.path).unwrap();
            assert!(text.contains("asked = true"), "{text}");
        }
    }

    /// Mutations: held for good once it could not be read; a change made to what was read
    /// earlier; nothing said of it.
    #[test]
    fn a_record_that_cannot_be_read_is_changed_again_only_once_it_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(RECORD);
        std::fs::create_dir(&path).unwrap();
        let mut record = Record::open(dir.path());
        let capture = support::testlog::capture();
        assert!(!record.refresh());
        record.amend(|saved| saved.last_check = Some(1));
        assert_eq!(record.saved().last_check, None, "not what stands");
        assert!(capture
            .records()
            .iter()
            .any(|r| r.message.contains("cannot read the update record")));

        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, toml::to_string(&agreed()).unwrap()).unwrap();
        record.amend(|saved| saved.last_check = Some(7));
        let expected = UpdateSession {
            last_check: Some(7),
            ..agreed()
        };
        assert_eq!(*Record::open(dir.path()).saved(), expected);

        // Damaged under its feet, as another program might.
        std::fs::write(&path, "automatic = 7").unwrap();
        record.amend(|saved| saved.last_check = Some(8));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "automatic = 7");
    }

    /// Mutation: a session file that is not text taken for one that cannot be read.
    #[test]
    fn a_session_file_that_is_not_text_starts_an_empty_record() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SESSION_FILE), b"\xff\xfe").unwrap();
        Record::open(dir.path());
        assert!(dir.path().join(RECORD).is_file());
    }
}
