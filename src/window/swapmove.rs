//! The crash-recovery copies of a session that is being saved under another name: brought up
//! to date, and moved to the new session's folder (TDD 33.4, 33.9).
//!
//! Each file moves by one rename, so at any moment a document's unsaved text is in one of
//! the two folders: never in none, and never in both, which would offer it twice.

use super::swap::{flush_now, flush_window_swaps, sync_tab_swap, write_on_this_thread};
use super::*;
use crate::swapfile;
use std::path::{Path, PathBuf};

fn tabs(app: &Application) -> Vec<Rc<TabState>> {
    app.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
        .flat_map(|w| winstate::tabs_for_window(&w))
        .collect()
}

/// Start writing every copy that is due.
pub(crate) fn flush_every_window(app: &Application) {
    for window in app.windows() {
        if let Ok(window) = window.downcast::<ApplicationWindow>() {
            flush_window_swaps(&window);
        }
    }
}

/// Whether a copy is being written. Its end puts it in the folder it was started for.
pub(crate) fn is_a_write_out(app: &Application) -> bool {
    tabs(app).iter().any(|tab| tab.swap.in_flight.get())
}

/// Copies moved to another session's folder. They go back when this is dropped, unless
/// [kept](Self::keep).
#[must_use]
pub(crate) struct Moved {
    copies: Vec<(Rc<TabState>, PathBuf, PathBuf)>,
    there: PathBuf,
}

/// Move the copy of every open document into the session in `folder`. No write may be out.
/// Files of nobody's here, such as those of a separate copy, stay.
pub(crate) fn move_snapshots(app: &Application, folder: &Path) -> Result<Moved, String> {
    let there = folder.join(swapfile::SWAP_DIR_NAME);
    let mut moved = Moved {
        copies: Vec::new(),
        there: there.clone(),
    };
    for tab in tabs(app) {
        let Some(from) = tab.swap.on_disk.borrow().clone() else {
            continue;
        };
        let Some(name) = from.file_name() else {
            continue;
        };
        let to = there.join(name);
        crate::session::create_state_dir(&there).map_err(|e| e.to_string())?;
        if to.symlink_metadata().is_ok() {
            // A separate copy of that session files its work there.
            return Err(format!("{} is in the way", to.display()));
        }
        match std::fs::rename(&from, &to) {
            Ok(()) => {
                tab.swap.on_disk.replace(Some(to.clone()));
                moved.copies.push((tab, from, to));
            }
            // Somebody removed it. The text is in the tab, and is written anew.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tab.swap.on_disk.replace(None);
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(moved)
}

/// The whole session went to `folder`, the copies with it: go by where they are now. One
/// that is not there is written anew by [`protect_now`].
pub(crate) fn snapshots_were_moved(app: &Application, folder: &Path) {
    let there = folder.join(swapfile::SWAP_DIR_NAME);
    for tab in tabs(app) {
        let to = tab
            .swap
            .on_disk
            .borrow()
            .as_ref()
            .and_then(|from| Some(there.join(from.file_name()?)))
            .filter(|to| to.symlink_metadata().is_ok());
        tab.swap.on_disk.replace(to);
    }
}

impl Moved {
    /// The copies are where they belong.
    pub(crate) fn keep(mut self) {
        self.copies.clear();
    }
}

impl Drop for Moved {
    fn drop(&mut self) {
        for (tab, from, to) in self.copies.drain(..) {
            if let Err(e) = std::fs::rename(&to, &from) {
                log::error!("a recovery copy cannot be put back, so it is written anew: {e}");
                // On this thread, and only once it is written does the other go, which until
                // then may hold the only copy of the text: better offered in the wrong
                // session than in none.
                if !tab.wants_recovery_copy() {
                    sync_tab_swap(&tab);
                } else if !write_on_this_thread(&tab) {
                    log::error!("the only recovery copy of a document is {}", to.display());
                    // Tried again, as after any failure.
                    sync_tab_swap(&tab);
                }
            } else {
                tab.swap.on_disk.replace(Some(from));
            }
        }
        // Of use to nobody when empty, and what a session never saved leaves is nothing.
        let _ = std::fs::remove_dir(&self.there);
    }
}

/// Go on in the folder of the session this copy has become: write a copy now for each
/// document that needs one and has none on disk.
pub(crate) fn protect_now(app: &Application) {
    super::swap::forget_swap_dir();
    for tab in tabs(app) {
        if tab.swap.on_disk.borrow().is_some() {
            continue;
        }
        // Its ID was free in the old folder. A separate copy may use it in this one.
        tab.swap.id_claimed.set(false);
        if tab.wants_recovery_copy() {
            protect(&tab);
        }
    }
}

fn protect(tab: &Rc<TabState>) {
    sync_tab_swap(tab);
    flush_now(tab);
}
