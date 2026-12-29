//! Fetching a remote image off the main thread, and telling whoever waits for it.
//!
//! The request runs on GLib's I/O pool and carries the address out and the encoded bytes
//! back, nothing else. Everything after it is on the main thread: the decode, the cache
//! entry and the callbacks. What to fetch next is [`super::queue`]'s to say.

use super::loader::LoadedImage;
use super::queue::{FetchQueue, Server};
use crate::docio::budget;
use crate::fetch::FetchError;
use std::cell::RefCell;

/// How many images are fetched at once, over all windows. A slow server holds a thread of
/// the pool the crash-recovery snapshots are written on, so [`budget`] decides.
const MAX_CONCURRENT: usize = budget::cap(budget::Consumer::ImageFetch);

/// An image waiting for an address. Both closures must hold widgets weakly: a request can
/// outlast the window that asked.
struct Waiter {
    wanted: Box<dyn Fn() -> bool>,
    then: Box<dyn FnOnce(Option<LoadedImage>)>,
}

thread_local! {
    static QUEUE: RefCell<FetchQueue<Waiter>> = RefCell::new(FetchQueue::new());
}

/// Fetch `uri` and pass the image to `then`, or `None` if there is none to be had. `then`
/// runs from the main loop, never from inside this call, and not at all once `wanted`
/// answers false; when nobody wants the image before its turn comes, no request is made.
/// The outcome is remembered in the cache if anybody still wants it when it comes.
pub(crate) fn when_fetched(
    uri: &str,
    wanted: impl Fn() -> bool + 'static,
    then: impl FnOnce(Option<LoadedImage>) + 'static,
) {
    let waiter = Waiter {
        wanted: Box::new(wanted),
        then: Box::new(then),
    };
    QUEUE.with(|queue| {
        queue
            .borrow_mut()
            .ask(uri, waiter, |waiter| (waiter.wanted)());
    });
    // Begun from the main loop, not here: a render that is thrown away again (the one a
    // disclosure toggle takes its offsets from) has let go of its images by then.
    gtk::glib::MainContext::default().spawn_local(fetch_waiting());
}

async fn fetch_waiting() {
    let next = || {
        QUEUE.with(|queue| {
            queue
                .borrow_mut()
                .start_next(MAX_CONCURRENT, |waiter| (waiter.wanted)())
        })
    };
    while let Some(uri) = next() {
        let fetched = on_pool(uri.clone()).await;
        let server = match fetched {
            Err(FetchError::Transport(_)) => Server::Silent,
            _ => Server::Answered,
        };
        // Out of the queue first: a callback may ask for another image.
        let mut waiters = QUEUE.with(|queue| queue.borrow_mut().finish(&uri, server));
        // Closed, or shown without its unsafe images, since: what came is not even decoded.
        waiters.retain(|waiter| (waiter.wanted)());
        if waiters.is_empty() {
            continue;
        }
        let image = super::loader::keep_remote_image(&uri, fetched);
        for waiter in waiters {
            if (waiter.wanted)() {
                (waiter.then)(image.clone());
            }
        }
    }
}

async fn on_pool(uri: String) -> Result<Vec<u8>, FetchError> {
    #[expect(
        clippy::disallowed_methods,
        reason = "sanctioned dispatcher for docio::budget::Consumer::ImageFetch; the admission gate is the queue above"
    )]
    let fetched = gtk::gio::spawn_blocking(move || crate::fetch::fetch_image_bytes(&uri)).await;
    match fetched {
        Ok(fetched) => fetched,
        // Raised again here, so that the crash report is written.
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Whether an image waits for `uri`: what a render has asked for, before anything is sent.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) fn is_awaited(uri: &str) -> bool {
    QUEUE.with(|queue| queue.borrow().holds(uri))
}
