//! What waits for the Manager's main thread. An editor can write lines without end, so
//! each editor's thread waits until its last one has been dealt with: what editors queue
//! stays small, and one that floods slows nobody but itself. What is not an editor's goes
//! ahead of it, so that `look` and `leave` are answered in time.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::time::Duration;

use sessions::messages::{FromEditor, Hearer};

/// Held while an editor's line is dealt with; dropping it lets that editor's thread go on.
pub(crate) struct Handled {
    _waited_for: SyncSender<()>,
}

/// An editor's line, or one that has to wait its turn behind nothing else.
pub(crate) trait Queued {
    /// Whether this came from an editor's connection, and so waits behind what did not.
    fn is_an_editors(&self) -> bool;
}

/// What an editor's thread calls with each thing it hears: `event` makes of it what is
/// queued. Returns once that has been dealt with, or the Manager is gone.
pub(crate) fn hearer<E: Send + 'static>(
    events: Sender<E>,
    event: impl Fn(FromEditor, Handled) -> E + Send + 'static,
) -> Hearer {
    Box::new(move |from| {
        let (handled, wait) = mpsc::sync_channel(0);
        let handled = Handled {
            _waited_for: handled,
        };
        if events.send(event(from, handled)).is_ok() {
            // Ends when the other end is dropped: nothing is ever sent.
            let _ = wait.recv();
        }
    })
}

pub(crate) struct Inbox<E> {
    arriving: Receiver<E>,
    first: VecDeque<E>,
    editors: VecDeque<E>,
}

impl<E: Queued> Inbox<E> {
    pub(crate) fn new(arriving: Receiver<E>) -> Self {
        Self {
            arriving,
            first: VecDeque::new(),
            editors: VecDeque::new(),
        }
    }

    fn sort(&mut self, event: E) {
        if event.is_an_editors() {
            self.editors.push_back(event);
        } else {
            self.first.push_back(event);
        }
    }

    /// The next one, if one is here.
    pub(crate) fn waiting(&mut self) -> Option<E> {
        while let Ok(event) = self.arriving.try_recv() {
            self.sort(event);
        }
        self.first.pop_front().or_else(|| self.editors.pop_front())
    }

    /// The next one, waiting for it for up to `limit`, or for as long as it takes.
    pub(crate) fn wait(&mut self, limit: Option<Duration>) -> Option<E> {
        if let Some(event) = self.waiting() {
            return Some(event);
        }
        let event = match limit {
            Some(limit) => self.arriving.recv_timeout(limit).ok(),
            None => self.arriving.recv().ok(),
        };
        self.sort(event?);
        self.waiting()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    enum Event {
        /// Held until the event is dropped, which is what is under test.
        Editor(#[expect(dead_code)] Handled),
        Other,
    }

    impl Queued for Event {
        fn is_an_editors(&self) -> bool {
            matches!(self, Self::Editor(_))
        }
    }

    /// Mutations: a hearer that does not wait; one that waits for ever once the Manager is
    /// gone.
    #[test]
    fn an_editor_that_writes_without_end_has_one_line_waiting() {
        let (events, arriving) = mpsc::channel();
        let mut hear = hearer(events, |_, handled| Event::Editor(handled));
        let said = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&said);
        let writing = std::thread::spawn(move || {
            for _ in 0..3 {
                hear(FromEditor::Refused);
                counted.fetch_add(1, Ordering::SeqCst);
            }
        });
        let mut inbox = Inbox::new(arriving);
        let first = inbox.wait(None).expect("its first line");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(said.load(Ordering::SeqCst), 0, "it waits");
        assert!(inbox.waiting().is_none(), "and queues no more");

        drop(first);
        let second = inbox.wait(None).expect("its second line");
        assert_eq!(said.load(Ordering::SeqCst), 1);
        drop(second);
        // The Manager ends with the third line queued.
        drop(inbox);
        writing.join().unwrap();
    }

    /// Mutation: one queue, taken in the order of arrival.
    #[test]
    fn what_is_not_an_editors_goes_ahead_of_what_is() {
        let (events, arriving) = mpsc::channel();
        let (handled, _wait) = mpsc::sync_channel(0);
        let line = Event::Editor(Handled {
            _waited_for: handled,
        });
        events.send(line).unwrap();
        events.send(Event::Other).unwrap();
        let mut inbox = Inbox::new(arriving);
        assert!(matches!(inbox.wait(None), Some(Event::Other)));
        assert!(matches!(inbox.wait(None), Some(Event::Editor(_))));
        assert!(inbox.wait(Some(Duration::ZERO)).is_none());
    }
}
