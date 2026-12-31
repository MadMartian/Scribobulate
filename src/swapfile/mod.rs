//! **Swap files** — periodic full-content recovery snapshots of dirty buffers, so an
//! unclean exit no longer discards every unsaved edit.
//!
//! A *swap file* here is a **periodic full-content snapshot of a dirty buffer**,
//! rewritten on a debounce. The name is borrowed from vim, and one difference is worth
//! stating so it does not over-promise: vim's `.swp` is an incremental journal held open
//! for the whole edit session and doubling as a lock, so a second vim opening the same
//! file finds it and warns. These are neither incremental nor a lock — they are simpler,
//! never partially applied, and carry no mutual-exclusion claim.
//!
//! This module is the **display-free core**: the content digest and the recovery decisions,
//! over the header codec and the naming scheme, which the session manager reads too
//! (`sessions::swapfile`). Everything here is a pure function over
//! plain data and is unit-tested with no display (gtk4-rs guardrail #4). The GTK and
//! filesystem edges live in `window/swap.rs` (writing, the debounce, the invariant) and
//! `window/swaprecovery.rs` (the startup pass).
//!
//! # The governing invariant
//!
//! > **A swap file exists for a document if and only if its buffer is at risk** — it is
//! > dirty, or its file was deleted or truncated so the buffer is the only copy.
//!
//! Every deletion rule collapses into that one statement: a save makes the document
//! clean and its file whole, so its swap goes; an undo back to the on-disk content makes
//! it clean, so its swap goes; discarding an unsaved tab makes the document cease to
//! exist, so its swap goes. Implementing the invariant at the single place dirtiness is recomputed — rather
//! than teaching each of save / save-as / discard / reload / revert its own deletion
//! rule — is what makes every *future* path that changes dirtiness correct without being
//! individually taught (POLICY § "one path, not two"; GTK4Rs/AP-108, GEP-25).
//!
//! Two properties fall out of the invariant for free, and both are load-bearing
//! elsewhere:
//!
//! - **A non-empty swap directory at startup means the last exit was unclean.** A clean
//!   quit resolves every dirty tab through Save or Discard, and both delete. So no
//!   "clean shutdown" marker file is needed — the directory's emptiness *is* the marker.
//! - **Absence of a swap always means "clean".** A session file listing a tab with no
//!   swap is never evidence that a swap was lost.
//!
//! # Self-sufficiency
//!
//! > **The swap file is self-sufficient. `session.toml` is advisory.**
//!
//! Nothing transactionally couples the swap directory to the session file: they are
//! written by different paths at different moments, and a crash can land between them,
//! so the two *will* drift. Every fact needed to recover a document — which file it
//! belongs to, whether it was untitled, what its on-disk baseline was — therefore lives
//! in the swap file's own header. The session file only helps decide *which window and
//! tab* to put the content back into, and recovery must be correct without it. That
//! principle decides the recovery algorithm's shape: **header first, session as a
//! hint** — never session-first with the header as confirmation.

pub(crate) mod digest;
pub(crate) mod recovery;

use std::path::{Path, PathBuf};

pub(crate) use digest::content_digest;
pub(crate) use recovery::{claim_doc_id, sync_action, DocIdClaim, SwapDisposition, SwapSync};
pub(crate) use sessions::swapfile::{
    decode_head, encode, is_stray_temp_name, looks_like_swap_file, swap_file_name, DocId,
    SwapDecodeError, SwapHeader, HEADER_PEEK_BYTES, SWAP_DIR_NAME, TEMP_SUFFIX,
};

/// The swap directory, `<state dir>/swap`, or `None` where no state directory resolves.
///
/// Reached through [`crate::session::state_directory`] — the single lookup in the tree
/// for the user state directory — rather than resolving XDG again here. That is not
/// merely tidiness: it inherits the Windows/macOS fallback and the warn-once behaviour
/// that GEP-42 exists to preserve, both of which a second lookup would have to
/// re-derive and would eventually get wrong.
///
/// **State, not config.** TECH.md's platform notes state the rule this follows outright
/// — "configuration should roam between machines; session state should not". A swap file
/// is machine-generated, host-local and short-lived; syncing one between machines would
/// offer a recovery prompt on a machine where the crash never happened.
pub(crate) fn swap_directory() -> Option<PathBuf> {
    crate::session::state_directory().map(|dir| dir.join(SWAP_DIR_NAME))
}

/// The full path of `doc_id`'s swap file, given the document's backing path.
pub(crate) fn swap_path(path: Option<&Path>, doc_id: &DocId) -> Option<PathBuf> {
    swap_directory().map(|dir| dir.join(swap_file_name(path, doc_id)))
}

/// The temporary file a snapshot is written to before being renamed over [`swap_path`].
///
/// A sibling of its destination by construction — see [`TEMP_SUFFIX`] for why that is a
/// correctness requirement rather than a convention.
pub(crate) fn swap_temp_path(path: Option<&Path>, doc_id: &DocId) -> Option<PathBuf> {
    swap_path(path, doc_id).map(|mut p| {
        let mut name = p.file_name().unwrap_or_default().to_os_string();
        name.push(TEMP_SUFFIX);
        p.set_file_name(name);
        p
    })
}

/// Parse a complete swap file back into its header and body, as `sessions::swapfile` does,
/// with the body screened.
///
/// The document readers refuse a NUL (TDD 1.4a, 5.5) because a NUL is valid UTF-8 yet
/// truncates GLib's text handling; a snapshot body feeds the same buffer, so it takes the
/// same screen rather than a second definition of "binary".
pub(crate) fn decode(bytes: &[u8]) -> Result<(SwapHeader, String), SwapDecodeError> {
    let (header, body) = sessions::swapfile::decode(bytes)?;
    crate::docio::content::screen(body.as_bytes())
        .map_err(|refusal| SwapDecodeError::Malformed(format!("body {refusal}")))?;
    Ok((header, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nul_in_the_body_is_malformed_not_recovered() {
        let header = SwapHeader {
            doc_id: DocId::generate(),
            path: None,
            untitled: true,
            baseline_digest: String::new(),
            on_disk: None,
            written_at: 1,
            owner_pid: 1,
            app_version: "1".into(),
        };
        let bytes = encode(&header, "before\0after\n").expect("encodes");
        assert!(
            matches!(decode(&bytes), Err(SwapDecodeError::Malformed(why)) if why.contains("NUL")),
            "a snapshot body is refused a NUL as a document is"
        );
    }

    #[test]
    fn a_temp_is_co_located_with_the_snapshot_it_will_replace() {
        // rename(2) is atomic only within one filesystem, so the temp must be a sibling
        // of its destination — asserted on the shape, since a future refactor that put
        // it in a temp directory would silently degrade the promote into a copy.
        // The real paths, from the functions the writer calls — comparing the parents of
        // two bare file names compares `Some("")` with `Some("")` and proves nothing.
        let doc = Path::new("notes.md");
        let id = DocId::generate();
        let dest = swap_path(Some(doc), &id).expect("a state directory");
        let temp = swap_temp_path(Some(doc), &id).expect("a temp path");
        assert_eq!(
            temp.parent(),
            dest.parent(),
            "the temp and its destination must be siblings"
        );
        assert_ne!(dest.parent(), Some(Path::new("")), "a real directory");
        assert!(temp.to_string_lossy().starts_with(&*dest.to_string_lossy()));
    }
}
