//! How long a request may take, and what becomes of one that `ureq` fails to end.
//!
//! **`ureq`'s own time limits do not bound a request.** Each is handed to one read of the
//! connection, and a read that brings a single byte has kept to it: a server that sends a
//! byte now and then holds the request open for as long as it likes, most easily during the
//! TLS handshake, which `rustls` reads in a loop of its own under the one limit it was
//! given. So the limit here is a point in time, and it is kept beneath the encryption, where
//! every byte passes ([`Bounded`]): once it has passed, no read is begun and none is waited
//! for.
//!
//! The limit belongs to the request and the connection may outlive it in `ureq`'s pool, so a
//! connection does not hold one: it asks for that of the request this thread is making
//! ([`hold`]). Outside a request there is none, and the read is refused rather than left
//! unbounded.
//!
//! `ureq` keeps the interface used here outside its version promise, so an upgrade may need
//! this file changed; it cannot change silently, because the types would no longer fit.

use super::download::Progress;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    time::Duration as Wait, Buffers, ConnectProxyConnector, ConnectionDetails, Connector,
    NextTimeout, RustlsConnector, TcpConnector, Transport,
};

/// How often a wait looks whether its request was cancelled.
pub(super) const TURN: Duration = Duration::from_millis(200);

/// What bounds one request.
#[derive(Debug)]
pub(super) struct Limit {
    until: Instant,
    pace: Option<Pace>,
    /// What can cancel it.
    progress: Option<Arc<Progress>>,
}

impl Limit {
    pub(super) fn after(time: Duration) -> Self {
        Self {
            until: Instant::now() + time,
            pace: None,
            progress: None,
        }
    }

    pub(super) fn or_cancelled(self, progress: &Arc<Progress>) -> Self {
        Self {
            progress: Some(Arc::clone(progress)),
            ..self
        }
    }

    /// How much longer it may wait; `None` once it is over.
    fn left(&self) -> Option<Duration> {
        let is_cancelled = self.progress.as_ref().is_some_and(|p| p.is_cancelled());
        let is_slow = self.pace.as_ref().is_some_and(Pace::is_broken);
        let left = self.until.saturating_duration_since(Instant::now());
        (!is_cancelled && !is_slow && !left.is_zero()).then_some(left)
    }
}

/// The least a server must send. Only time spent waiting for it counts, so a disk that is
/// slow to take what arrived is not held against the server.
#[derive(Debug)]
pub(super) struct Pace {
    bytes: usize,
    within: Duration,
    waited: Duration,
    arrived: usize,
}

impl Pace {
    /// `bytes` in every `within` of waiting.
    pub(super) fn new(bytes: usize, within: Duration) -> Self {
        Self {
            bytes,
            within,
            waited: Duration::ZERO,
            arrived: 0,
        }
    }

    fn note(&mut self, waited: Duration, arrived: usize) {
        self.waited += waited;
        self.arrived += arrived;
        if self.arrived >= self.bytes {
            (self.waited, self.arrived) = (Duration::ZERO, 0);
        }
    }

    fn is_broken(&self) -> bool {
        self.waited >= self.within
    }
}

thread_local! {
    /// The limit of the request this thread is making.
    static LIMIT: RefCell<Option<Limit>> = const { RefCell::new(None) };
}

/// Make a request, connecting and reading its answer included, under `limit`. `None` if the
/// HTTP client panicked, which a server can make `ureq` do (a chunked redirect cut short, in
/// 3.4.0). That is a failed request and no crash (`forensics::contain`).
pub(super) fn hold<T>(limit: Limit, request: impl FnOnce() -> T) -> Option<T> {
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            LIMIT.set(None);
        }
    }
    LIMIT.set(Some(limit));
    let _held = Held;
    support::forensics::contain::contained(request)
}

/// The answer has begun: from here the request has `total` more, as long as it keeps `pace`.
pub(super) fn go_on(total: Duration, pace: Pace) {
    LIMIT.with_borrow_mut(|limit| {
        if let Some(limit) = limit {
            limit.until = Instant::now() + total;
            limit.pace = Some(pace);
        }
    });
}

/// `timeout`, or what is left of this thread's request where that is shorter.
fn bounded(timeout: NextTimeout) -> Result<NextTimeout, ureq::Error> {
    let over = ureq::Error::Timeout(timeout.reason);
    let Some(left) = LIMIT.with_borrow(|limit| limit.as_ref().and_then(Limit::left)) else {
        return Err(over);
    };
    let after = if timeout.after.is_not_happening() {
        left
    } else {
        left.min(*timeout.after)
    };
    // `ureq` takes zero for a second.
    if after.is_zero() {
        return Err(over);
    }
    Ok(NextTimeout {
        after: Wait::Exact(after),
        ..timeout
    })
}

/// An agent whose every connection is [`Bounded`]. What `ureq`'s own is made of, with that
/// put in; left out is its warning that this build cannot use a SOCKS proxy.
pub(super) fn agent(config: ureq::config::Config) -> ureq::Agent {
    ureq::Agent::with_parts(
        config,
        ().chain(ConnectProxyConnector::default())
            .chain(TcpConnector::default())
            .chain(Bound)
            .chain(RustlsConnector::default()),
        BoundedResolver::default(),
    )
}

/// Looks up a host in what is left of the request's time.
#[derive(Debug, Default)]
struct BoundedResolver(DefaultResolver);

impl Resolver for BoundedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        self.0.resolve(uri, config, bounded(timeout)?)
    }
}

/// Puts [`Bounded`] around every connection.
#[derive(Debug)]
struct Bound;

impl<In: Transport> Connector<In> for Bound {
    type Out = Bounded<In>;

    fn connect(
        &self,
        _details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        Ok(chained.map(Bounded))
    }
}

/// A connection that waits no longer than the request being made over it may.
#[derive(Debug)]
struct Bounded<In>(In);

impl<In: Transport> Transport for Bounded<In> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.0.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.0.transmit_output(amount, bounded(timeout)?)
    }

    /// Wait in turns, so that a cancel is heard while the server is silent.
    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        let asked = Instant::now();
        loop {
            let still = NextTimeout {
                after: if timeout.after.is_not_happening() {
                    timeout.after
                } else {
                    Wait::Exact(timeout.after.saturating_sub(asked.elapsed()))
                },
                ..timeout
            };
            let bounded = bounded(still)?;
            let turn = NextTimeout {
                after: Wait::Exact(TURN.min(*bounded.after)),
                ..bounded
            };
            let before = self.0.buffers().input().len();
            let began = Instant::now();
            let waited = self.0.await_input(turn);
            let arrived = self.0.buffers().input().len().saturating_sub(before);
            LIMIT.with_borrow_mut(|limit| {
                if let Some(pace) = limit.as_mut().and_then(|limit| limit.pace.as_mut()) {
                    pace.note(began.elapsed(), arrived);
                }
            });
            match waited {
                Err(ureq::Error::Timeout(_)) => {}
                other => return other,
            }
        }
    }

    fn is_open(&mut self) -> bool {
        self.0.is_open()
    }

    fn is_tls(&self) -> bool {
        self.0.is_tls()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(20);

    /// Whether a server that sends `bytes` after each `wait` keeps a pace of 100 in 20 s.
    fn keeps_up(bytes: usize, wait: Duration) -> bool {
        let mut pace = Pace::new(100, WINDOW);
        (0..100).all(|_| {
            pace.note(wait, bytes);
            !pace.is_broken()
        })
    }

    #[test]
    fn a_pace_is_an_amount_in_a_time_and_not_a_sign_of_life() {
        assert!(keeps_up(100, WINDOW), "just enough");
        assert!(!keeps_up(99, WINDOW), "just too little");
        assert!(keeps_up(10, Duration::from_secs(1)));
        assert!(!keeps_up(1, Duration::from_secs(1)), "a trickle is silence");
        assert!(keeps_up(0, Duration::ZERO), "nothing was waited for");
    }

    #[test]
    fn outside_a_request_nothing_is_waited_for() {
        let forever = NextTimeout {
            after: Wait::NotHappening,
            reason: ureq::Timeout::Global,
        };
        assert!(bounded(forever).is_err());
        let left = hold(Limit::after(WINDOW), || bounded(forever)).expect("no panic");
        assert!(left.is_ok_and(|left| *left.after <= WINDOW));
        assert!(bounded(forever).is_err(), "the limit goes with its request");
    }

    #[test]
    fn a_request_that_panics_has_failed_and_leaves_no_limit_behind() {
        assert_eq!(
            hold(Limit::after(WINDOW), || -> u8 { panic!("on purpose") }),
            None
        );
        assert!(LIMIT.with_borrow(Option::is_none));
    }
}
