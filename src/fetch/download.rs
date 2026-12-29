//! Downloading one large file of a known size into a writer: a new version's installer
//! (`update::transfer`).
//!
//! What sets it apart from the other fetches is how long it takes, so it can be watched and
//! cancelled ([`Progress`]), and one deadline for the whole would suit nobody. It has
//! [`ANSWER_TIMEOUT`] until the server begins to answer; from then on the server must keep
//! sending at least [`PACE_BYTES`] in every [`PACE_WITHIN`], and one that does has until
//! [`TOTAL_TIMEOUT`]. [`deadline`] keeps all three, and hears a cancel within moments.

use super::deadline::{self, Limit, Pace};
use super::{agent, call_failure, client_failed, is_fetchable, FetchError, UPDATE_USER_AGENT};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How long finding the server, connecting, following its redirects and reading its headers
/// may take together.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// The least that must arrive in every [`PACE_WITHIN`]: 1 KB/s, far less than
/// [`TOTAL_TIMEOUT`] needs, so that a line which is only sometimes poor is not given up.
const PACE_BYTES: usize = 20 * 1024;
const PACE_WITHIN: Duration = Duration::from_secs(20);
/// How long the file itself may take: 45 MB at 25 KB/s, a poor mobile connection.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How much is read at a time.
const READ_BYTES: usize = 64 * 1024;

/// How far a download is, and the way to stop it. Shared between the thread it runs on and
/// whoever shows it.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    received: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    /// How many bytes have arrived.
    pub(crate) fn received(&self) -> u64 {
        self.received.load(Ordering::Relaxed)
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Why a download did not finish.
#[derive(Debug)]
pub(crate) enum DownloadError {
    /// The server or the way to it. [`FetchError::TooLarge`] is more than the size expected.
    Fetch(FetchError),
    /// It ended before the size expected.
    Incomplete,
    /// What arrived could not be written.
    Store(std::io::Error),
    Cancelled,
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownloadError::Fetch(FetchError::TooLarge) => {
                write!(f, "more was sent than the size expected")
            }
            DownloadError::Fetch(error) => write!(f, "{error}"),
            DownloadError::Incomplete => write!(f, "less was sent than the size expected"),
            DownloadError::Store(error) => write!(f, "could not be written: {error}"),
            DownloadError::Cancelled => write!(f, "cancelled"),
        }
    }
}

/// GET `uri`, over HTTPS alone, redirects included, and write exactly `size` bytes of it
/// `into` the writer. One byte more or less is a failure, whatever the server's headers
/// said, and never more than one byte past `size` is read.
///
/// **Blocks the calling thread** for up to [`ANSWER_TIMEOUT`] and [`TOTAL_TIMEOUT`].
pub(crate) fn download(
    uri: &str,
    size: u64,
    into: &mut dyn Write,
    progress: &Arc<Progress>,
) -> Result<(), DownloadError> {
    download_over(uri, true, Patience::USUAL, size, into, progress)
}

/// [`download`] without the encryption, for a server on this machine. Not in a published
/// build, nor in an optimised one that is no rehearsal (`update::Source`).
#[cfg(any(test, rehearsal_build, all(debug_assertions, not(published_build))))]
pub(crate) fn download_unencrypted(
    uri: &str,
    size: u64,
    into: &mut dyn Write,
    progress: &Arc<Progress>,
) -> Result<(), DownloadError> {
    download_over(uri, false, Patience::USUAL, size, into, progress)
}

/// How long to put up with a server.
struct Patience {
    answer: Duration,
    total: Duration,
    pace: (usize, Duration),
}

impl Patience {
    const USUAL: Self = Self {
        answer: ANSWER_TIMEOUT,
        total: TOTAL_TIMEOUT,
        pace: (PACE_BYTES, PACE_WITHIN),
    };
}

fn download_over(
    uri: &str,
    https_only: bool,
    patience: Patience,
    size: u64,
    into: &mut dyn Write,
    progress: &Arc<Progress>,
) -> Result<(), DownloadError> {
    // The cancellation ends the read as a transport error; say which it was.
    let failure = |error: FetchError| {
        if progress.is_cancelled() {
            DownloadError::Cancelled
        } else {
            DownloadError::Fetch(error)
        }
    };
    if !is_fetchable(uri) {
        return Err(failure(FetchError::UnsupportedScheme));
    }
    let limit = Limit::after(patience.answer).or_cancelled(progress);
    let done = deadline::hold(limit, || {
        let mut response = agent()
            .get(uri)
            .config()
            .https_only(https_only)
            .timeout_global(Some(patience.answer + patience.total))
            .user_agent(UPDATE_USER_AGENT)
            .build()
            .call()
            .map_err(|error| DownloadError::Fetch(call_failure(error)))?;
        let (bytes, within) = patience.pace;
        deadline::go_on(patience.total, Pace::new(bytes, within));
        copy_exactly(&mut response.body_mut().as_reader(), size, into, progress)
    });
    match done.unwrap_or_else(|| Err(DownloadError::Fetch(client_failed()))) {
        Err(DownloadError::Fetch(error)) => Err(failure(error)),
        other => other,
    }
}

/// Move `size` bytes and find that they are all there is.
fn copy_exactly(
    from: &mut impl Read,
    size: u64,
    into: &mut dyn Write,
    progress: &Progress,
) -> Result<(), DownloadError> {
    // One byte more than expected, so that too long is told from exact.
    let mut from = from.take(size.saturating_add(1));
    let mut buffer = vec![0; READ_BYTES];
    let mut received = 0;
    loop {
        if progress.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let count = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(DownloadError::Fetch(FetchError::transport(e))),
        };
        received += count as u64;
        if received > size {
            return Err(DownloadError::Fetch(FetchError::TooLarge));
        }
        into.write_all(&buffer[..count])
            .map_err(DownloadError::Store)?;
        progress.received.store(received, Ordering::Relaxed);
    }
    if received < size {
        return Err(DownloadError::Incomplete);
    }
    into.flush().map_err(DownloadError::Store)
}

#[cfg(test)]
mod tests {
    use super::deadline::TURN;
    use super::*;
    use std::net::TcpListener;
    use std::time::Instant;

    /// A server that answers one request with `head` and `body`, then holds the connection
    /// open for as long as the test lives.
    fn serve(head: &str, body: Vec<u8>) -> (String, std::sync::mpsc::Sender<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let url = format!("http://{}/f", listener.local_addr().expect("address"));
        let head = format!("HTTP/1.1 {head}\r\n\r\n");
        let (hold, held) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.read(&mut [0u8; 2048]);
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = held.recv();
        });
        (url, hold)
    }

    fn fetched(head: &str, body: &[u8], size: u64) -> (Result<(), DownloadError>, Vec<u8>, u64) {
        let (url, _hold) = serve(head, body.to_vec());
        let (mut into, progress) = (Vec::new(), Arc::default());
        let result = download_unencrypted(&url, size, &mut into, &progress);
        (result, into, progress.received())
    }

    /// TDD 32.13. The control and the three ways a body can disagree with its size.
    #[test]
    fn exactly_the_expected_size_is_accepted() {
        let body = vec![7; READ_BYTES + 3];
        let size = body.len() as u64;
        let honest = format!("200 OK\r\nContent-Length: {size}");
        let (result, into, received) = fetched(&honest, &body, size);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!((into, received), (body.clone(), size));

        // The server says how much it sends, and it is more than was signed.
        let (result, into, _) = fetched(&honest, &body, size - 1);
        assert!(
            matches!(result, Err(DownloadError::Fetch(FetchError::TooLarge))),
            "{result:?}"
        );
        assert!(into.len() < body.len(), "the excess is not written");

        // It says less and stops there.
        let (result, ..) = fetched(&honest, &body, size + 1);
        assert!(
            matches!(result, Err(DownloadError::Incomplete)),
            "{result:?}"
        );
    }

    /// A server that never stops sending costs no more than the size expected.
    #[test]
    fn an_endless_body_is_abandoned_at_the_size_expected() {
        struct Endless(u64);
        impl Read for Endless {
            fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
                self.0 += buffer.len() as u64;
                Ok(buffer.len())
            }
        }
        let (mut from, mut into) = (Endless(0), Vec::new());
        let size = 3 * READ_BYTES as u64;
        let result = copy_exactly(&mut from, size, &mut into, &Progress::default());
        assert!(matches!(
            result,
            Err(DownloadError::Fetch(FetchError::TooLarge))
        ));
        assert_eq!(from.0, size + 1);
        assert!(into.len() as u64 <= size);
    }

    /// A connection lost half way: the length was promised and did not come.
    #[test]
    fn a_connection_that_ends_early_is_a_failure() {
        let (url, hold) = serve("200 OK\r\nContent-Length: 10", b"half!".to_vec());
        drop(hold);
        let result = download_unencrypted(&url, 10, &mut Vec::new(), &Arc::default());
        assert!(result.is_err(), "{result:?}");
    }

    /// TDD 32.14. Mutation: without the turns in `await_input` this waits out the pace.
    #[test]
    fn a_cancel_is_heard_while_the_server_is_silent() {
        let (url, _hold) = serve("200 OK\r\nContent-Length: 10", b"half!".to_vec());
        let progress: Arc<Progress> = Arc::default();
        let theirs = Arc::clone(&progress);
        let worker =
            std::thread::spawn(move || download_unencrypted(&url, 10, &mut Vec::new(), &theirs));
        while progress.received() < 5 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let asked = Instant::now();
        progress.cancel();
        let result = worker.join().unwrap();
        assert!(
            matches!(result, Err(DownloadError::Cancelled)),
            "{result:?}"
        );
        assert!(asked.elapsed() < PACE_WITHIN / 4, "{:?}", asked.elapsed());
    }

    /// Silence is a failure however long the whole may take.
    #[test]
    fn a_server_that_falls_silent_is_given_up() {
        let (url, _hold) = serve("200 OK\r\nContent-Length: 10", b"half!".to_vec());
        let stall = Duration::from_millis(500);
        let patience = Patience {
            pace: (PACE_BYTES, stall),
            ..Patience::USUAL
        };
        let asked = Instant::now();
        let result = download_over(&url, false, patience, 10, &mut Vec::new(), &Arc::default());
        assert!(
            matches!(result, Err(DownloadError::Fetch(FetchError::Transport(_)))),
            "{result:?}"
        );
        assert!(asked.elapsed() >= stall, "{:?}", asked.elapsed());
    }

    /// TDD 32.26. A server that goes on sending next to nothing is as good as silent, before
    /// it has answered and after. The first header never ends, so that nothing but the time
    /// ends the wait. Mutation: count any byte as keeping up, or do not end the answer's own
    /// time.
    #[test]
    fn a_server_that_only_trickles_is_given_up() {
        for head in [
            "HTTP/1.1 200 OK\r\nX: ",
            "HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n",
        ] {
            let server = super::super::fetch_tests::Trickle::after(head.as_bytes());
            let time = Duration::from_millis(500);
            let patience = Patience {
                answer: time,
                pace: (PACE_BYTES, time),
                ..Patience::USUAL
            };
            let progress = Arc::default();
            let asked = Instant::now();
            let url = server.url("http");
            let result = download_over(&url, false, patience, 100_000, &mut Vec::new(), &progress);
            assert!(
                matches!(result, Err(DownloadError::Fetch(FetchError::Transport(_)))),
                "{head:?}: {result:?}"
            );
            assert!(asked.elapsed() >= time, "{head:?}: refused, not given up");
            server.outlasted(asked);
        }
    }

    /// Two turns of nothing between two halves is not silence, and loses nothing.
    #[test]
    fn a_pause_is_waited_out() {
        assert_eq!(in_two_halves(TURN * 2, Patience::USUAL), b"firstafter");
    }

    /// TDD 32.26. The time to answer ends with the answer: what follows may take longer than
    /// that, as every large installer does. Mutation: leave out `go_on`.
    #[test]
    fn a_download_may_take_longer_than_the_answer() {
        let answer = Duration::from_secs(2);
        let patience = Patience {
            answer,
            ..Patience::USUAL
        };
        assert_eq!(in_two_halves(answer + answer / 4, patience), b"firstafter");
    }

    /// TDD 32.26. What a poor mobile connection needs: 25 KB/s, and gone for ten seconds now
    /// and then. Mutations: shorten any of the times, or ask for more in [`PACE_WITHIN`].
    #[test]
    fn a_poor_line_is_not_given_up() {
        const GONE: Duration = Duration::from_secs(10);
        let sent = |bytes: usize| Duration::from_secs_f64(bytes as f64 / 25_000.0);
        let Patience {
            answer,
            total,
            pace: (bytes, within),
        } = Patience::USUAL;
        // Two servers' certificates and headers, the first being the redirect's.
        assert!(answer >= GONE + sent(50_000), "{answer:?} to answer");
        assert!(within >= GONE + sent(bytes), "{bytes} bytes in {within:?}");
        assert!(total >= sent(45_000_000), "{total:?} for an installer");
    }

    /// TDD 32.26. The whole has a limit too, whatever the pace, and it is the generous one.
    /// Mutation: give `go_on` another time.
    #[test]
    fn a_download_has_a_generous_limit_and_no_more() {
        let server = super::super::fetch_tests::Trickle::after(
            b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n",
        );
        let total = Duration::from_secs(1);
        let patience = Patience {
            total,
            pace: (1, PACE_WITHIN),
            ..Patience::USUAL
        };
        let (url, asked) = (server.url("http"), Instant::now());
        let progress = Arc::default();
        let result = download_over(&url, false, patience, 100_000, &mut Vec::new(), &progress);
        assert!(
            matches!(result, Err(DownloadError::Fetch(FetchError::Transport(_)))),
            "{result:?}"
        );
        assert!(asked.elapsed() >= total && progress.received() > 0);
        server.outlasted(asked);
    }

    /// What arrives of ten bytes when the second half comes `pause` after the first.
    fn in_two_halves(pause: Duration, patience: Patience) -> Vec<u8> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/f", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 2048]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nfirst");
            std::thread::sleep(pause);
            let _ = stream.write_all(b"after");
        });
        let mut into = Vec::new();
        download_over(&url, false, patience, 10, &mut into, &Arc::default())
            .expect("the whole of it");
        into
    }

    /// TDD 32.13. The server would answer, so it is the scheme that is refused; the
    /// unencrypted download that follows is the control. Then the same for a redirect:
    /// the rule belongs to every request, and `ureq` is told so once for all of them.
    #[test]
    fn an_installer_is_never_downloaded_unencrypted() {
        let (url, _hold) = serve("200 OK\r\nContent-Length: 2", b"ok".to_vec());
        let mut into = Vec::new();
        match download(&url, 2, &mut into, &Arc::default()) {
            Err(DownloadError::Fetch(FetchError::Transport(why))) => {
                assert!(why.contains("https"), "{why}");
            }
            other => panic!("expected a refusal of plain HTTP, got {other:?}"),
        }
        assert!(into.is_empty());
        download_unencrypted(&url, 2, &mut into, &Arc::default()).expect("the control");
        assert_eq!(into, b"ok");
    }

    #[test]
    fn a_missing_file_and_a_full_disk_are_told_apart() {
        let (result, ..) = fetched("404 Not Found\r\nContent-Length: 0", b"", 2);
        assert!(matches!(
            result,
            Err(DownloadError::Fetch(FetchError::Status(404)))
        ));

        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (url, _hold) = serve("200 OK\r\nContent-Length: 2", b"ok".to_vec());
        let result = download_unencrypted(&url, 2, &mut Full, &Arc::default());
        assert!(matches!(result, Err(DownloadError::Store(_))), "{result:?}");
    }
}
