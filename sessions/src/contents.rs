//! What of a closed session's folder is the session (TDD 33.6, 33.11): all of it but what
//! tells of a crash and the unsaved work of a copy that still runs beside it. Both programs
//! go by it: Save As in the editor, rename and delete in the session manager.

use std::path::Path;

use crate::replace::Contents;
use crate::swapfile;

/// What is moved aside, and what is left.
pub const CONTENTS: Contents = Contents {
    divided: swapfile::SWAP_DIR_NAME,
    stays,
};

fn stays(entry: &Path) -> bool {
    entry
        .file_name()
        .is_some_and(support::forensics::is_forensic_file)
        || is_of_a_running_copy(entry)
}

/// Whether `file` is unsaved work, whole or being written, of a copy that runs: a separate
/// one beside a session keeps its own there.
fn is_of_a_running_copy(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    if !swapfile::looks_like_swap_file(&name) && !swapfile::is_stray_temp_name(&name) {
        return false;
    }
    swapfile::read_head(file)
        .and_then(|head| swapfile::decode_head(&head))
        .is_some_and(|header| swapfile::owner_is_live(header.owner_pid))
}

/// Whether a copy that still runs keeps its unsaved work in the session in `folder`: that
/// folder is neither to be moved nor to be removed.
pub fn is_shared(folder: &Path) -> bool {
    std::fs::read_dir(folder.join(swapfile::SWAP_DIR_NAME)).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| is_of_a_running_copy(&entry.path()))
    })
}

/// Whether `entry`, of a session's folder, is anything of a session: not the folder of
/// recovery copies with none in it, nor what only tells of a crash.
pub(crate) fn is_something(entry: &Path) -> bool {
    let name = entry.file_name().unwrap_or_default();
    if support::forensics::is_forensic_file(name) {
        return false;
    }
    let is_empty = || std::fs::read_dir(entry).is_ok_and(|mut entries| entries.next().is_none());
    name != swapfile::SWAP_DIR_NAME || !is_empty()
}

/// End what a Save As, a rename or a delete left undone in `folder`. For whoever holds that
/// session's lock.
pub fn settle(folder: &Path) -> std::io::Result<()> {
    crate::replace::settle(folder, CONTENTS)
}

/// Whether some of the session in `folder` is still aside there, for [`settle`] to put back.
pub fn is_incomplete(folder: &Path) -> bool {
    crate::replace::is_incomplete(folder)
}

/// How many documents' unsaved work the closed session in `folder` holds. One that cannot
/// be read counts: it may be the only copy of somebody's text.
pub fn unsaved_documents(folder: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder.join(swapfile::SWAP_DIR_NAME)) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| swapfile::looks_like_swap_file(&entry.file_name().to_string_lossy()))
        .filter(|entry| !is_of_a_running_copy(&entry.path()))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swapfile::{encode, SwapHeader};

    /// TDD 33.6: what tells of a crash stays with the folder, all else gives way, and unsaved
    /// work is counted whether it can be read or not. Mutations: a log or a crash report
    /// moved aside; a damaged copy not counted; a file being written counted.
    #[test]
    fn a_closed_session_gives_way_but_for_what_tells_of_a_crash() {
        let folder = tempfile::tempdir().unwrap();
        let swap = folder.path().join(swapfile::SWAP_DIR_NAME);
        assert_eq!(unsaved_documents(folder.path()), 0, "no folder of them");
        std::fs::create_dir_all(&swap).unwrap();
        let id = swapfile::DocId::generate();
        let whole = SwapHeader {
            doc_id: id.clone(),
            path: None,
            untitled: true,
            baseline_digest: String::new(),
            on_disk: None,
            written_at: 1,
            // This process: nobody else's, so its session is closed.
            owner_pid: std::process::id(),
            app_version: "1".into(),
        };
        let whole_name = swapfile::swap_file_name(None, &id);
        std::fs::write(swap.join(&whole_name), encode(&whole, "text").unwrap()).unwrap();
        let damaged = swapfile::swap_file_name(None, &swapfile::DocId::generate());
        std::fs::write(swap.join(&damaged), "not a copy").unwrap();
        std::fs::write(swap.join(".being-written"), "").unwrap();
        assert_eq!(unsaved_documents(folder.path()), 2);

        for stay in ["scribobulate.log", "crash-20261231T000000Z-1.log"] {
            assert!(stays(&folder.path().join(stay)), "{stay}");
        }
        for gives_way in ["session.toml", "ignored-words.toml"] {
            assert!(!stays(&folder.path().join(gives_way)), "{gives_way}");
        }
        assert!(!stays(&swap.join(&whole_name)) && !stays(&swap.join(&damaged)));
    }

    /// TDD 22.14, 33.6: the unsaved work of a separate copy that still runs stays, and is not
    /// counted, until that copy ends. Mutation: moved aside, and so deleted.
    #[test]
    fn the_work_of_a_copy_that_still_runs_stays() {
        #[cfg(not(target_os = "linux"))]
        println!("SKIPPED [33.6]: another process is given this program's name by a link");
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            use std::time::{Duration, Instant};
            let (folder, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let swap = folder.path().join(swapfile::SWAP_DIR_NAME);
            std::fs::create_dir_all(&swap).unwrap();
            // Its name is what is looked at.
            let program = bin.path().join("scribobulate");
            std::os::unix::fs::symlink("/bin/sleep", &program).unwrap();
            let mut copy = std::process::Command::new(&program)
                .arg0("sleep")
                .arg("60")
                .spawn()
                .unwrap();
            let (pid, deadline) = (copy.id(), Instant::now() + Duration::from_secs(10));
            while !swapfile::owner_is_live(pid) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            let is_live = swapfile::owner_is_live(pid);
            let id = swapfile::DocId::generate();
            let header = SwapHeader {
                doc_id: id.clone(),
                path: None,
                untitled: true,
                baseline_digest: String::new(),
                on_disk: None,
                written_at: 1,
                owner_pid: pid,
                app_version: "1".into(),
            };
            let file = swap.join(swapfile::swap_file_name(None, &id));
            std::fs::write(&file, encode(&header, "theirs").unwrap()).unwrap();
            let running = (stays(&file), unsaved_documents(folder.path()));
            copy.kill().unwrap();
            copy.wait().unwrap();
            assert!(is_live, "precondition");
            assert_eq!(running, (true, 0));
            let ended = (stays(&file), unsaved_documents(folder.path()));
            assert_eq!(ended, (false, 1), "the control");
        }
    }
}
