//! A session's recovery copies on disk, as far as both programs need to know them: what one
//! is called, what its header says, and whether the program that wrote it still runs. The
//! application's own `swapfile` says when one exists and what is recovered from it.

pub mod codec;
pub mod naming;

use std::io::Read;
use std::path::Path;

pub use codec::{decode, encode, SwapDecodeError};
pub use naming::{is_stray_temp_name, looks_like_swap_file, swap_file_name, TEMP_SUFFIX};

/// Directory under the user state directory holding every swap file.
pub const SWAP_DIR_NAME: &str = "swap";

/// Number of hex characters in a [`DocId`] — 128 bits.
const DOC_ID_HEX_LEN: usize = 32;

/// A document's identity for the life of its tab: 128 random bits, lowercase hex.
///
/// Allocated when a tab is created and carried unchanged through everything that would
/// otherwise break a path-derived identity — a save, a Save As, a rename on disk, a move
/// to another window. It is persisted in the session so a restored tab can be correlated
/// with its swap file, and written into the swap header, which is the authoritative copy.
///
/// **Random, not sequential.** A counter would be shorter, but two instances started
/// independently (via `--new-instance`, or on a platform with no single-instance
/// transport) would both begin at 1 and collide in a shared directory — silently, and
/// only for users who had a crash, which is the worst possible audience for a rare bug.
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DocId(String);

impl DocId {
    /// Allocate a fresh identity.
    ///
    /// Sourced from GLib's UUID generator rather than a hand-rolled RNG or a new
    /// dependency: it is already linked, it is seeded from the platform's random source,
    /// and 128 bits of it is exactly what is wanted. The dashes are stripped because the
    /// value lands in a filename, where a shorter unbroken token reads better.
    pub fn generate() -> Self {
        Self(glib::uuid_string_random().replace('-', "").to_lowercase())
    }

    /// Parse an id read back from a session file or a swap header, rejecting anything
    /// that is not exactly 32 lowercase hex characters.
    ///
    /// Validated rather than trusted because the value is interpolated into a filename:
    /// an id carrying `../` or a path separator would otherwise let a hand-edited (or
    /// corrupted) session file steer a write outside the swap directory. The swap
    /// directory is under the user's own state directory so this is a robustness
    /// boundary rather than a privilege one — but it costs one comparison.
    pub fn from_hex(text: &str) -> Option<Self> {
        let ok = text.len() == DOC_ID_HEX_LEN
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        ok.then(|| Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A swap file's frontmatter header: everything needed to recover the document it
/// belongs to, without consulting the session file or anything else.
///
/// Field order is the order it serialises in, and it is chosen for a human reading the
/// first few lines of a recovered file — identity, then what it is, then when.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct SwapHeader {
    /// Identity; correlates to a restored tab.
    pub doc_id: DocId,
    /// The twin's absolute path. `None` for an untitled buffer — and also for the rare
    /// document whose path is not representable as text, which is why `untitled` is
    /// carried separately rather than inferred from this being absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Whether the document was never saved. **Explicit, not inferred**: a header that
    /// lost its `path` must not silently become an untitled recovery, because that turns
    /// "we could not name your file" into "you never had one".
    pub untitled: bool,
    /// [`content_digest`] of the twin's content as of the last load or save. Lets
    /// recovery detect that the file changed on disk since the crash.
    pub baseline_digest: String,
    /// Whether this process ever saw a file at `path`. The digest alone cannot say: an
    /// empty file and a name never written both digest empty. Absent from snapshots of
    /// earlier builds (see [`recovery::had_file_on_disk`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_disk: Option<bool>,
    /// Unix epoch seconds. Drives the recovery notice's wording and stale-swap pruning.
    pub written_at: i64,
    /// The pid that wrote this snapshot — the liveness guard's input (see
    /// [`recovery::disposition`]).
    pub owner_pid: u32,
    /// Which build wrote it. Costs one line and is worth having in a post-crash forensic
    /// read, where the swap file may be the only artefact with a version stamp on it.
    pub app_version: String,
}

/// How many leading bytes of a swap file are enough to read its header (the codec's
/// terminator search is bounded to about 8 KiB).
pub const HEADER_PEEK_BYTES: usize = 16 * 1024;

/// The header at the start of `head`, a snapshot's first [`HEADER_PEEK_BYTES`] at least.
pub fn decode_head(head: &[u8]) -> Option<SwapHeader> {
    // Lossy: the peek may end inside a multi-byte character of the body, which the header
    // does not care about and a strict UTF-8 check would refuse the whole file for.
    decode(String::from_utf8_lossy(head).as_bytes())
        .ok()
        .map(|(header, _)| header)
}

/// The first bytes of the recovery copy at `path`, enough for its header; `None` if it is
/// missing or cannot be read. Through std's handle: GIO's allows no delete on Windows.
pub fn read_head(path: &Path) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(HEADER_PEEK_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    Some(head)
}

/// The program that writes recovery copies.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const EDITOR: &str = "scribobulate";

/// Whether `pid` is a live instance of this application.
///
/// **Conservative in the safe direction, deliberately.** A false "live" means we skip a
/// recovery and the user silently loses work — the one outcome this whole feature exists
/// to prevent — while a false "not live" costs at worst a duplicated tab. So this
/// answers `true` only on positive confirmation, and `false` wherever it cannot tell.
///
/// Confirmation is available on Linux through `/proc` and
/// `support::platform::linux::process::is_ending`, on macOS through
/// `support::platform::mac::process::executable_name`, and on Windows through
/// `support::platform::win32::process::is_another_copy`. On any other platform it still returns
/// `false`, which means two concurrent instances there (reachable only via
/// `--new-instance`, or where there is no single-instance transport) could each recover
/// the other's live snapshot into a tab of its own — a bounded limitation, and preferred
/// to guessing at liveness.
///
/// **The three confirming arms answer the same question by different mechanisms.**
/// `proc_pidpath` stops answering once the process is gone, so on macOS "the name resolved"
/// already implies "the process exists". `/proc` answers a while longer, and says that the
/// process is ending. On Windows a terminated process still answers `OpenProcess` for as long
/// as any handle to it is held, so existence has to be established separately — see
/// `support::platform::win32::process` for the measurements and for
/// why a false "live" is the failure that matters.
pub fn owner_is_live(pid: u32) -> bool {
    if pid == std::process::id() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        // One whose core is being written writes nothing more, and keeps its name meanwhile.
        comm.trim() == EDITOR && !support::platform::linux::process::is_ending(pid)
    }
    #[cfg(target_os = "macos")]
    {
        support::platform::mac::process::executable_name(pid).as_deref() == Some(EDITOR)
    }
    #[cfg(windows)]
    {
        support::platform::win32::process::is_another_copy(pid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::DocId;

    #[test]
    fn a_generated_id_is_32_lowercase_hex_characters() {
        let id = DocId::generate();
        assert_eq!(id.as_str().len(), 32);
        assert!(DocId::from_hex(id.as_str()).is_some());
    }

    #[test]
    fn two_generated_ids_differ() {
        assert_ne!(DocId::generate(), DocId::generate());
    }

    #[test]
    fn a_valid_id_round_trips() {
        let doc_id = "3f2ac91b4d5e6f708192a3b4c5d6e7f8";
        assert_eq!(DocId::from_hex(doc_id).expect("valid").as_str(), doc_id);
    }

    #[test]
    fn ids_that_could_steer_a_write_out_of_the_directory_are_rejected() {
        assert!(DocId::from_hex("../../../etc/passwd").is_none());
        assert!(DocId::from_hex("3f2ac91b4d5e6f70/192a3b4c5d6e7f8").is_none());
    }

    #[test]
    fn wrong_length_or_case_or_alphabet_is_rejected() {
        assert!(DocId::from_hex("3f2a").is_none(), "too short");
        assert!(
            DocId::from_hex("3f2ac91b4d5e6f708192a3b4c5d6e7f80").is_none(),
            "too long"
        );
        assert!(
            DocId::from_hex("3F2AC91B4D5E6F708192A3B4C5D6E7F8").is_none(),
            "uppercase — one id must have exactly one spelling, or a case-insensitive \
             filesystem gets two files for one document"
        );
        assert!(
            DocId::from_hex("g2ac91b4d5e6f708192a3b4c5d6e7f8z").is_none(),
            "non-hex"
        );
    }
}
