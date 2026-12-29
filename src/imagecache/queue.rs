//! Which remote image is fetched next, and who is waiting for it: the pure half of
//! [`super::remote`].
//!
//! Each address is held once however many images ask for it, so they share one request. An
//! address nobody waits for any more is never asked for: the page may have been rendered
//! again, closed, or shown without its unsafe images since.
//!
//! A server that does not answer holds the one request for as long as the fetch allows, so
//! once one has failed to, its other addresses wait until no other server's is left.

use std::collections::{HashMap, HashSet, VecDeque};

/// `W` is what one waiting image left behind.
pub(super) struct FetchQueue<W> {
    /// Addresses asked for and not begun, oldest first.
    waiting: VecDeque<String>,
    /// Addresses being fetched.
    running: Vec<String>,
    /// Who waits for each of both.
    waiters: HashMap<String, Vec<W>>,
    /// Servers whose last request got no answer, while an address of theirs is waiting.
    silent: HashSet<String>,
}

/// Whether a request was answered at all, be it with a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Server {
    Answered,
    Silent,
}

/// The server `uri` names, port included.
fn server_of(uri: &str) -> String {
    let rest = uri.split_once("://").map_or(uri, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = authority.rsplit('@').next().unwrap_or(authority);
    host.to_ascii_lowercase()
}

impl<W> FetchQueue<W> {
    pub(super) fn new() -> Self {
        Self {
            waiting: VecDeque::new(),
            running: Vec::new(),
            waiters: HashMap::new(),
            silent: HashSet::new(),
        }
    }

    /// Have `waiter` told when `uri` has been fetched. Those waiting for it who have
    /// stopped being `wanted` are let go: every render asks anew, and the address can wait
    /// for its turn through many of them.
    pub(super) fn ask(&mut self, uri: &str, waiter: W, wanted: impl Fn(&W) -> bool) {
        if let Some(waiters) = self.waiters.get_mut(uri) {
            waiters.retain(wanted);
            waiters.push(waiter);
            return;
        }
        self.waiters.insert(uri.to_owned(), vec![waiter]);
        self.waiting.push_back(uri.to_owned());
    }

    /// The address to fetch now, with at most `cap` out at once. Addresses all of whose
    /// waiters have stopped being `wanted` are dropped on the way.
    pub(super) fn start_next(&mut self, cap: usize, wanted: impl Fn(&W) -> bool) -> Option<String> {
        if self.running.len() >= cap {
            return None;
        }
        while let Some(uri) = self.next_in_turn() {
            if self
                .waiters
                .get(&uri)
                .is_some_and(|w| w.iter().any(&wanted))
            {
                self.running.push(uri.clone());
                return Some(uri);
            }
            self.waiters.remove(&uri);
        }
        None
    }

    /// The oldest address of a server not known to be silent, or else the oldest.
    fn next_in_turn(&mut self) -> Option<String> {
        let silent = &self.silent;
        let answering = |uri: &String| silent.is_empty() || !silent.contains(&server_of(uri));
        let at = self.waiting.iter().position(answering).unwrap_or(0);
        self.waiting.remove(at)
    }

    /// `uri` has been fetched, or could not be. Whoever was waiting for it.
    pub(super) fn finish(&mut self, uri: &str, server: Server) -> Vec<W> {
        self.running.retain(|running| running != uri);
        match server {
            Server::Answered => self.silent.remove(&server_of(uri)),
            Server::Silent => self.silent.insert(server_of(uri)),
        };
        if !self.silent.is_empty() {
            let waiting: HashSet<String> = self.waiting.iter().map(|w| server_of(w)).collect();
            self.silent.retain(|server| waiting.contains(server));
        }
        self.waiters.remove(uri).unwrap_or_default()
    }

    /// Whether anybody has asked for `uri` and not been answered.
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(super) fn holds(&self, uri: &str) -> bool {
        self.waiters.contains_key(uri)
    }
}

#[cfg(test)]
mod tests {
    use super::{server_of, FetchQueue, Server};

    /// A waiter here is its number and whether its image is still on a page.
    fn queue(asked: &[(&str, u32, bool)]) -> FetchQueue<(u32, bool)> {
        let mut queue = FetchQueue::new();
        for (uri, number, wanted) in asked {
            queue.ask(uri, (*number, *wanted), |_| true);
        }
        queue
    }

    fn start(queue: &mut FetchQueue<(u32, bool)>, cap: usize) -> Option<String> {
        queue.start_next(cap, |waiter| waiter.1)
    }

    fn told(waiters: Vec<(u32, bool)>) -> Vec<u32> {
        waiters.into_iter().map(|w| w.0).collect()
    }

    #[test]
    fn addresses_are_fetched_in_the_order_they_were_asked_for() {
        let mut q = queue(&[("a", 1, true), ("b", 2, true)]);
        assert_eq!(start(&mut q, 2).as_deref(), Some("a"));
        assert_eq!(start(&mut q, 2).as_deref(), Some("b"));
        assert_eq!(start(&mut q, 2), None);
    }

    #[test]
    fn no_more_than_the_cap_are_out_at_once() {
        let mut q = queue(&[("a", 1, true), ("b", 2, true)]);
        assert_eq!(start(&mut q, 1).as_deref(), Some("a"));
        assert_eq!(start(&mut q, 1), None);
        q.finish("a", Server::Answered);
        assert_eq!(start(&mut q, 1).as_deref(), Some("b"));
    }

    #[test]
    fn one_address_is_fetched_once_for_everybody_waiting() {
        let mut q = queue(&[("a", 1, true), ("a", 2, true)]);
        assert_eq!(start(&mut q, 2).as_deref(), Some("a"));
        // Asked for again while it is being fetched.
        q.ask("a", (3, true), |w| w.1);
        assert_eq!(start(&mut q, 2), None);
        let told = told(q.finish("a", Server::Answered));
        assert_eq!(told, [1, 2, 3]);
        assert!(
            q.finish("a", Server::Answered).is_empty(),
            "each is told once"
        );
    }

    #[test]
    fn an_address_nobody_wants_any_more_is_never_fetched() {
        let mut q = queue(&[("a", 1, false), ("b", 2, false), ("b", 3, true)]);
        assert_eq!(start(&mut q, 2).as_deref(), Some("b"));
        assert_eq!(start(&mut q, 2), None);
        // Dropped, not stuck: a later page can ask for it.
        q.ask("a", (4, true), |w| w.1);
        assert_eq!(start(&mut q, 2).as_deref(), Some("a"));
    }

    #[test]
    fn a_page_rendered_again_and_again_leaves_one_waiter() {
        let mut q = queue(&[("busy", 0, true)]);
        assert_eq!(start(&mut q, 1).as_deref(), Some("busy"));
        for render in 1..=50 {
            // Only the newest render's image is still on the page.
            q.ask("a", (render, true), |_| false);
        }
        assert_eq!(told(q.finish("a", Server::Answered)), [50]);
    }

    #[test]
    fn a_silent_server_waits_until_no_other_is_left() {
        let mut q = queue(&[
            ("http://dead/1", 1, true),
            ("http://dead/2", 2, true),
            ("http://dead/3", 3, true),
            ("http://good/1", 4, true),
        ]);
        let mut order = Vec::new();
        while let Some(uri) = start(&mut q, 1) {
            let server = match server_of(&uri).as_str() {
                "dead" => Server::Silent,
                _ => Server::Answered,
            };
            q.finish(&uri, server);
            if uri == "http://good/1" {
                // Asked for after the silent server's others were put back.
                q.ask("http://late/1", (5, true), |w| w.1);
            }
            order.push(uri);
        }
        assert_eq!(
            order,
            [
                "http://dead/1",
                "http://good/1",
                "http://late/1",
                "http://dead/2",
                "http://dead/3"
            ]
        );
        assert!(q.silent.is_empty(), "nothing is kept about a server");
    }

    #[test]
    fn a_server_that_answers_again_is_not_put_back() {
        let mut q = queue(&[
            ("http://a/1", 1, true),
            ("http://a/2", 2, true),
            ("http://a/3", 3, true),
        ]);
        for (uri, server) in [
            ("http://a/1", Server::Silent),
            ("http://a/2", Server::Answered),
        ] {
            assert_eq!(start(&mut q, 1).as_deref(), Some(uri));
            q.finish(uri, server);
        }
        q.ask("http://b/1", (4, true), |w| w.1);
        assert_eq!(start(&mut q, 1).as_deref(), Some("http://a/3"));
    }

    #[test]
    fn a_server_is_its_host_and_port_without_the_rest() {
        for uri in [
            "http://Host:80/a",
            "https://host:80?q=/x@y",
            "http://me:pw@host:80#f",
        ] {
            assert_eq!(server_of(uri), "host:80", "{uri}");
        }
        assert_ne!(server_of("http://host:81/"), "host:80");
    }
}
