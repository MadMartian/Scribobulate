//! Answering the callers of the Manager's channel, each on a thread of its own and only a
//! few at once. How one is waited for, and how long it may stay silent, is for each
//! system's [`rendezvous`](super::rendezvous).

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// How many callers are answered at once; further ones are closed unread.
pub(super) const MAX_CONNECTIONS: usize = 16;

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
