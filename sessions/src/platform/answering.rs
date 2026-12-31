//! Answering the callers of the Manager's channel, each on a thread of its own and only a
//! few at once. How one is waited for, and how long it may stay silent, is for each
//! system's [`rendezvous`](super::rendezvous). An editor that joins gives up its caller's
//! place for one of [`Places`], so that editors never keep a caller out.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// How many callers are answered at once; further ones are closed unread.
pub(super) const MAX_CONNECTIONS: usize = 16;

/// How many editors are connected at once; a further one is closed unanswered, and tries
/// again later.
pub(super) const MAX_EDITORS: usize = 64;

/// The places of the editors that are connected.
#[derive(Clone, Default)]
pub(super) struct Places(Arc<AtomicUsize>);

/// One editor's place, given back when this is dropped.
pub(super) struct Place(Arc<AtomicUsize>);

impl Places {
    pub(super) fn take(&self) -> Option<Place> {
        let taken = self
            .0
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |taken| {
                (taken < MAX_EDITORS).then_some(taken + 1)
            });
        taken.ok().map(|_| Place(Arc::clone(&self.0)))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Answer every caller `next` gives, from here on and for as long as the process lives.
/// `next` blocks for one and returns `None` when it has none to give, having paused if it
/// failed; it holds whatever must last as long as the channel is served.
pub(super) fn serve<C: Send + 'static>(
    mut next: impl FnMut() -> Option<C> + Send + 'static,
    answer: impl Fn(C) -> io::Result<()> + Send + Sync + 'static,
) -> io::Result<()> {
    let answer = Arc::new(answer);
    let connections = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("listen".into())
        .spawn(move || loop {
            let Some(caller) = next() else {
                continue;
            };
            if connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                connections.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let (answer, open) = (Arc::clone(&answer), Arc::clone(&connections));
            let spawned = std::thread::Builder::new()
                .name("answer".into())
                .spawn(move || {
                    if let Err(e) = answer(caller) {
                        log::debug!("a connection was dropped: {e}");
                    }
                    open.fetch_sub(1, Ordering::SeqCst);
                });
            if spawned.is_err() {
                connections.fetch_sub(1, Ordering::SeqCst);
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutations: no limit; a place not given back.
    #[test]
    fn editors_have_so_many_places_and_get_one_back() {
        let places = Places::default();
        let mut held: Vec<_> = std::iter::from_fn(|| places.take())
            .take(MAX_EDITORS + 1)
            .collect();
        assert_eq!(held.len(), MAX_EDITORS);
        held.pop();
        assert!(places.take().is_some());
    }
}
