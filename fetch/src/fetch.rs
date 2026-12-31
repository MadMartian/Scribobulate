//! Everything this application fetches over HTTP(S): remote images, for the "Show Unsafe
//! Images" path, which is what the rest of this comment is about; the one document
//! that File ▸ Import ▸ From URL names ([`fetch_document`]); the update manifest
//! ([`fetch_manifest`]) and the installer it names ([`download`]), both over HTTPS alone.
//!
//! ## Why this exists rather than `gio::File::for_uri(url)`
//!
//! Handing an `https://` URI to GIO looks like it costs no dependency: `GFile`
//! takes a URI, `GdkTexture::from_file` takes a `GFile`, and on a GNOME desktop
//! it works. What it actually does is ask **GVfs** to resolve the scheme, and
//! the process that claims `http`/`https` is `gvfsd-http`, a separate daemon
//! that ships with the Linux desktop stack and **has no macOS build at all** —
//! Homebrew has no `gvfs` formula. So the same call that renders a README banner
//! on Linux answers `Operation not supported` on macOS, for every remote image,
//! with no log line (measured with GLib's own `gio info https://…`, i.e. with
//! this application out of the picture). It is not fixable by installing
//! anything (GTK4Rs/AP-292).
//!
//! The scheme's availability is therefore a property of the *host's desktop
//! stack*, not of the toolkit the project depends on — the same class of hidden
//! platform requirement as the D-Bus session bus behind single-instance
//! activation, and answered the same way: supply the transport ourselves and
//! hand off to the machinery every platform already shares. An explicit HTTP GET
//! into a byte buffer plus `GdkTexture::from_bytes` reaches the identical
//! `GdkPixbuf` loader chain the file path would have (GTK4Rs/AP-66, GTK4Rs/AP-66),
//! so *what decodes* is unchanged; only *who fetched the bytes* is.
//!
//! ## What this module does not change
//!
//! A fetch blocks the thread it runs on, which is never the main one: an image's is a
//! thread of GLib's I/O pool, held one at a time (`imagecache::remote`). It is
//! **bounded**, where GVfs offered no timeout at all: [`IMAGE_TIMEOUT`] caps how long the
//! next image waits, and [`limits::MAX_REMOTE_IMAGE_BYTES`] caps the allocation.
//! The policy decision of *whether* a URL may be fetched is not made here at
//! all: `links::resolve_image` makes it, and only ever produces
//! `ImageResolution::Remote` for an `http`/`https` URL with the toggle on. The
//! scheme test below is a seam guard against a future caller, not the gate.
//!
//! ## What every fetch keeps to
//!
//! Each is made through [`request`]: it has a time by which it is over, whatever the server
//! sends ([`deadline`]), and a panic in the HTTP client is one failed fetch. A server's own
//! words, in an error, are cleaned before anyone can log them ([`FetchError::transport`]).

mod certificate;
mod deadline;
pub mod download;
pub mod limits;

use deadline::Limit;
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

/// How long to wait for the TCP+TLS connection before giving up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long an image may take, from looking up its host to its last byte. Other images wait
/// for this one, so it is deliberately short rather than generous enough for a large
/// download over a bad link. An image that cannot arrive in this long renders as the
/// ordinary "Could not load image" placeholder.
const IMAGE_TIMEOUT: Duration = Duration::from_secs(5);

/// The same for the update manifest, which is fetched off the main thread.
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(15);

/// The same for an imported document. Longer, because the reader is waiting for this one
/// thing; bounded, because it holds a document I/O slot.
const DOCUMENT_TIMEOUT: Duration = Duration::from_secs(30);

/// What an import asks for, best first. Some sites keep a Markdown copy of each page for
/// whoever asks.
const DOCUMENT_TYPES: &str = "text/markdown, text/html;q=0.9, application/xhtml+xml;q=0.9, \
                              text/plain;q=0.8, */*;q=0.1";

/// Redirects to follow. Badge and asset URLs in real documents redirect once or
/// twice (`github.com` → a CDN); a chain longer than this is a loop or a tarpit.
const MAX_REDIRECTS: u32 = 5;

/// Sent as `User-Agent`. Some CDNs answer a request with no product token with a
/// 403, so this is functional rather than cosmetic.
const USER_AGENT: &str = concat!("Scribobulate/", env!("SCRIB_VERSION"));

/// The same for whatever concerns an update: which version is running is nobody's business
/// but the reader's (TDD 32.27).
const UPDATE_USER_AGENT: &str = "Scribobulate";

/// The schemes this module will fetch. Kept as a list rather than an `is_https`
/// test so it says the same thing `links::resolve_image` does.
const FETCHABLE_SCHEMES: &[&str] = &["http", "https"];

/// Why a remote image did not produce bytes. Separate variants because they are
/// separate stories for whoever reads the log: a 404 is the document's fault, a
/// transport error is the network's, and `TooLarge` is a refusal *we* made.
#[derive(Debug)]
pub enum FetchError {
    /// The URI carries a scheme this module does not fetch.
    UnsupportedScheme,
    /// The connection, TLS handshake, or transfer failed (also: timed out). Made by
    /// [`FetchError::transport`].
    Transport(String),
    /// The server's certificate was refused, so nothing was asked of it. Made by
    /// [`FetchError::certificate`].
    Certificate(String),
    /// The server answered, with a status that is not a success.
    Status(u16),
    /// The response body passed its cap and was abandoned unread. Worded for an image;
    /// an import and an update check word it for themselves.
    TooLarge,
}

impl FetchError {
    /// A failure as the HTTP client words it. It quotes the server, as much as 64 KiB of a
    /// redirect's address, so it is cleaned here, once, for every log line it ends in.
    fn transport(error: impl std::fmt::Display) -> Self {
        Self::Transport(support::quoted::logged(&error.to_string()))
    }

    /// The same for a refused certificate.
    fn certificate(error: impl std::fmt::Display) -> Self {
        Self::Certificate(support::quoted::logged(&error.to_string()))
    }
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::UnsupportedScheme => write!(f, "unsupported URL scheme"),
            FetchError::Transport(msg) => write!(f, "transport error: {msg}"),
            FetchError::Certificate(msg) => write!(f, "certificate refused: {msg}"),
            FetchError::Status(code) => write!(f, "HTTP status {code}"),
            FetchError::TooLarge => write!(
                f,
                "image exceeds the {} MiB remote-image limit",
                limits::MAX_REMOTE_IMAGE_BYTES / (1024 * 1024)
            ),
        }
    }
}

/// The process-wide agent. Built once: a `rustls` client configuration parses the
/// bundled root store, which is not work to repeat per image in a document that
/// carries twenty of them. `ureq::Agent` is internally shared and its connection
/// pool is the reason a document's second image from the same host is faster.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // The time limit is `ureq`'s, for finding the host and connecting; what holds for the
        // rest is `deadline`'s.
        deadline::agent(config().timeout_global(Some(IMAGE_TIMEOUT)).build())
    })
}

/// Make `call`, which connects and reads the whole answer, in no more than `time`.
fn request<T>(
    time: Duration,
    call: impl FnOnce() -> Result<T, FetchError>,
) -> Result<T, FetchError> {
    deadline::hold(Limit::after(time), call).unwrap_or_else(|| Err(client_failed()))
}

/// What a panic in the HTTP client is reported as.
fn client_failed() -> FetchError {
    FetchError::transport("the HTTP client failed on the answer")
}

/// What every fetch has in common. Each says for itself how long it may take.
fn config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .max_redirects(MAX_REDIRECTS)
        .user_agent(USER_AGENT)
        // Verify against the MACHINE's trust store, not the bundled Mozilla
        // roots this crate defaults to. Both routes replaced here already did:
        // Linux fetched through glib-networking/GnuTLS, Windows through GLib's
        // in-process `GWinHttpVfs` on WinHTTP. Defaulting to `WebPki` would
        // therefore have broken remote images on every desktop behind a
        // TLS-inspecting proxy or carrying a private root — machines where the
        // feature worked before this change — which is a regression on two
        // platforms delivered by a fix for a third, and the hardest kind to
        // attribute afterwards. The proxy half is the `win-system-proxy`
        // feature (env vars first, then the per-user Windows settings).
        //
        // One deliberate BEHAVIOUR CHANGE, not a preservation: measured on
        // Windows, the route this replaces ignored `HTTPS_PROXY`/`ALL_PROXY`
        // entirely (WinHTTP reads system configuration only), so a machine
        // that sets those for other tooling will now route image fetches
        // through them. Kept, because one proxy rule across all three
        // platforms is worth more than bug-for-bug fidelity to a backend
        // that is being removed.
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
}

/// Whether this module will fetch `uri`: a fetchable scheme followed by `//`, so that a
/// path that merely contains a colon is not mistaken for a URL (GEP-46).
pub fn is_fetchable(uri: &str) -> bool {
    uri.split_once(':').is_some_and(|(scheme, rest)| {
        rest.starts_with("//")
            && FETCHABLE_SCHEMES
                .iter()
                .any(|fetchable| scheme.eq_ignore_ascii_case(fetchable))
    })
}

/// GET `uri` and return the response body, or the reason there is none.
///
/// **Blocks the calling thread** for up to [`IMAGE_TIMEOUT`]; see the module
/// comment for why that is accepted here and what bounds it.
pub fn fetch_image_bytes(uri: &str) -> Result<Vec<u8>, FetchError> {
    fetch_capped(uri, limits::MAX_REMOTE_IMAGE_BYTES, IMAGE_TIMEOUT)
}

/// [`fetch_image_bytes`] with the byte cap and the time supplied — the production
/// caller passes the limits, and a test passes small
/// ones so the refusal boundary is exercised over a real HTTP response instead of
/// 16 MiB of loopback traffic.
fn fetch_capped(uri: &str, cap: usize, time: Duration) -> Result<Vec<u8>, FetchError> {
    if !is_fetchable(uri) {
        return Err(FetchError::UnsupportedScheme);
    }
    request(time, || {
        let mut response = agent().get(uri).call().map_err(call_failure)?;
        read_capped(&mut response.body_mut().as_reader(), cap)
    })
}

fn call_failure(err: ureq::Error) -> FetchError {
    match err {
        // `ureq` reports a non-success status as an error by default; keep it a
        // status, because "the server said 404" and "the server never answered"
        // are different things to anyone reading the log.
        ureq::Error::StatusCode(code) => FetchError::Status(code),
        other if certificate::refused(&other) => FetchError::certificate(other),
        other => FetchError::transport(other),
    }
}

/// A document as the server sent it.
#[derive(Debug)]
pub struct FetchedDocument {
    pub bytes: Vec<u8>,
    /// The `Content-Type` header, as written.
    pub content_type: Option<String>,
    /// Where it was found once every redirect was followed.
    pub address: String,
}

/// GET the document at `uri`. **Blocks the calling thread** for up to
/// [`DOCUMENT_TIMEOUT`], so it is called on the document I/O pool.
pub fn fetch_document(uri: &str) -> Result<FetchedDocument, FetchError> {
    document_within(uri, DOCUMENT_TIMEOUT)
}

fn document_within(uri: &str, time: Duration) -> Result<FetchedDocument, FetchError> {
    use ureq::ResponseExt;
    if !is_fetchable(uri) {
        return Err(FetchError::UnsupportedScheme);
    }
    request(time, || {
        let mut response = agent()
            .get(uri)
            .config()
            .timeout_global(Some(time))
            .build()
            .header("Accept", DOCUMENT_TYPES)
            .call()
            .map_err(call_failure)?;
        let content_type = response
            .headers()
            .get("content-type")
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
        let address = response.get_uri().to_string();
        let bytes = read_capped(
            &mut response.body_mut().as_reader(),
            limits::MAX_FETCHED_DOCUMENT_BYTES,
        )?;
        Ok(FetchedDocument {
            bytes,
            content_type,
            address,
        })
    })
}

/// GET the update manifest at `uri`, over HTTPS alone: `ureq` tests every request it makes,
/// so a redirect to plain HTTP is refused as well. **Blocks the calling thread** for up to
/// [`MANIFEST_TIMEOUT`], so it is called off the main thread.
pub fn fetch_manifest(uri: &str) -> Result<Vec<u8>, FetchError> {
    manifest_over(
        uri,
        true,
        limits::MAX_UPDATE_MANIFEST_BYTES,
        MANIFEST_TIMEOUT,
    )
}

/// [`fetch_manifest`] without the encryption, for a server on this machine. Not in a
/// published build, nor in an optimised one that is no rehearsal (`update::Source`).
#[cfg(any(
    test,
    feature = "test-support",
    rehearsal_build,
    all(debug_assertions, not(published_build))
))]
pub fn fetch_manifest_unencrypted(uri: &str) -> Result<Vec<u8>, FetchError> {
    manifest_over(
        uri,
        false,
        limits::MAX_UPDATE_MANIFEST_BYTES,
        MANIFEST_TIMEOUT,
    )
}

fn manifest_over(
    uri: &str,
    https_only: bool,
    cap: usize,
    time: Duration,
) -> Result<Vec<u8>, FetchError> {
    if !is_fetchable(uri) {
        return Err(FetchError::UnsupportedScheme);
    }
    request(time, || {
        let mut response = agent()
            .get(uri)
            .config()
            .https_only(https_only)
            .timeout_global(Some(time))
            .user_agent(UPDATE_USER_AGENT)
            .build()
            .call()
            .map_err(call_failure)?;
        read_capped(&mut response.body_mut().as_reader(), cap)
    })
}

/// Read at most `cap` bytes, refusing anything longer.
///
/// Reads `cap + 1` so that "exactly at the cap" is admitted and the first byte
/// past it is a refusal — a `take(cap)` alone cannot tell a body that ended from
/// one that was truncated, and would hand a half-image to the decoder as if it
/// were whole. Generic over the reader (rather than taking `ureq`'s) so the
/// boundary behaviour is testable with no network.
fn read_capped<R: Read>(reader: &mut R, cap: usize) -> Result<Vec<u8>, FetchError> {
    let mut buf = Vec::new();
    reader
        .take(cap as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(FetchError::transport)?;
    if buf.len() > cap {
        return Err(FetchError::TooLarge);
    }
    Ok(buf)
}

#[cfg(test)]
mod fetch_tests {
    use super::{fetch_capped, fetch_image_bytes, is_fetchable, read_capped, FetchError};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    /// A loopback server that says `start` and then one byte at a time, often enough that no
    /// single read is ever kept waiting, until the client hangs up or [`Trickle::FOR`] is
    /// over.
    pub(super) struct Trickle(std::net::SocketAddr);

    impl Trickle {
        const FOR: Duration = Duration::from_secs(20);

        pub(super) fn after(start: &[u8]) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let address = listener.local_addr().expect("local addr");
            let start = start.to_vec();
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept()?;
                let _ = stream.read(&mut [0u8; 2048])?;
                stream.write_all(&start)?;
                let began = Instant::now();
                while began.elapsed() < Self::FOR {
                    stream.write_all(b"a")?;
                    std::thread::sleep(Duration::from_millis(20));
                }
                std::io::Result::Ok(())
            });
            Self(address)
        }

        pub(super) fn url(&self, scheme: &str) -> String {
            format!("{scheme}://{}/f", self.0)
        }

        /// Fails unless the client gave up long before this server did. Half its time, so
        /// that a machine under load does not fail it.
        pub(super) fn outlasted(&self, asked: Instant) {
            assert!(asked.elapsed() < Self::FOR / 2, "{:?}", asked.elapsed());
        }
    }

    /// Every fetch but the download, which has its own rule, with a time given to it.
    type TimedFetch = fn(&str, Duration) -> Result<(), FetchError>;
    const FETCHES: [(&str, TimedFetch); 3] = [
        ("image", |url, time| {
            fetch_capped(url, 1 << 20, time).map(|_| ())
        }),
        ("document", |url, time| {
            super::document_within(url, time).map(|_| ())
        }),
        ("manifest", |url, time| {
            super::manifest_over(url, false, 1 << 20, time).map(|_| ())
        }),
    ];

    /// TDD 14.12, 30.10, 32.26. In the TLS handshake (the start of a record that never ends),
    /// in the headers and in the body. Mutation: leave `Bound` out of the agent.
    #[test]
    fn no_fetch_outlasts_its_time_however_steadily_the_server_sends() {
        let stages: [(&str, &[u8]); 3] = [
            ("https", b"\x16\x03\x03\x40\x00"),
            ("http", b"HTTP/1.1 200 OK\r\nX: "),
            ("http", b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n"),
        ];
        for (what, fetch) in FETCHES {
            for (scheme, start) in stages {
                let server = Trickle::after(start);
                let asked = Instant::now();
                let result = fetch(&server.url(scheme), Duration::from_millis(500));
                let start = String::from_utf8_lossy(start);
                assert!(
                    matches!(result, Err(FetchError::Transport(_))),
                    "{what}, {start:?}: {result:?}"
                );
                server.outlasted(asked);
            }
        }
    }

    /// Serve `answer` once, as it is, and hang up.
    fn serve_raw(answer: &'static [u8]) -> OneShot {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let url = format!("http://{}/f", listener.local_addr().expect("local addr"));
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept()?;
            let _ = stream.read(&mut [0u8; 2048])?;
            stream.write_all(answer)
        });
        OneShot { url, server }
    }

    /// `ureq` 3.4.0 panics on this one. Mutation: call it uncontained.
    #[test]
    fn an_answer_the_http_client_panics_on_is_a_failed_fetch() {
        const CUT_SHORT: &[u8] = b"HTTP/1.1 302 Found\r\nLocation: /g\r\n\
                                   Transfer-Encoding: chunked\r\n\r\n0\r\n";
        for (what, fetch) in FETCHES {
            let result = fetch(&serve_raw(CUT_SHORT).url, Duration::from_secs(10));
            let Err(FetchError::Transport(why)) = result else {
                panic!("{what}: {result:?}");
            };
            assert!(why.contains("client failed"), "{what}: {why}");
        }
        let url = serve_raw(CUT_SHORT).url;
        let result = super::download::download_unencrypted(
            &url,
            1,
            &mut Vec::new(),
            &std::sync::Arc::default(),
        );
        assert!(
            matches!(
                result,
                Err(super::download::DownloadError::Fetch(
                    FetchError::Transport(_)
                ))
            ),
            "{result:?}"
        );
    }

    /// What a server puts in a redirect's address comes back in the client's error.
    /// Mutation: `error.to_string()` as it is.
    #[test]
    fn an_error_does_not_repeat_the_server_at_length_or_unescaped() {
        let answer = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://\u{202E}[{}\r\nContent-Length: 0\r\n\r\n",
            "x".repeat(40_000)
        );
        let answer: &'static [u8] = answer.into_bytes().leak();
        for (what, fetch) in FETCHES {
            let result = fetch(&serve_raw(answer).url, Duration::from_secs(10));
            let Err(FetchError::Transport(why)) = result else {
                panic!("{what}: {result:?}");
            };
            assert!(why.contains("xxx"), "{what}: the control, it quotes: {why}");
            assert!(why.chars().count() < 1000, "{what}: {}", why.len());
            assert!(why.contains("\\u{202e}"), "{what}: {why}");
            assert!(!why.contains('\u{202E}'), "{what}: {why}");
        }
    }

    /// TDD 32.27: an update check says which program asks and not which version of it.
    #[test]
    fn an_update_request_does_not_say_which_version_asks() {
        let version = env!("SCRIB_VERSION");
        let sent = |fetch: &dyn Fn(&str)| {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            let url = format!("http://{}/f", listener.local_addr().expect("local addr"));
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("a request");
                let mut request = vec![0u8; 4096];
                let length = stream.read(&mut request).expect("a request");
                let _ = stream.write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n");
                String::from_utf8_lossy(&request[..length]).into_owned()
            });
            fetch(&url);
            server.join().expect("the server")
        };
        let image = sent(&|url| drop(fetch_image_bytes(url)));
        assert!(image.contains(version), "the control: {image}");
        let manifest = sent(&|url| drop(super::fetch_manifest_unencrypted(url)));
        let installer = sent(&|url| {
            let progress = std::sync::Arc::default();
            let _ = super::download::download_unencrypted(url, 1, &mut Vec::new(), &progress);
        });
        for request in [manifest, installer] {
            assert!(
                request
                    .to_lowercase()
                    .contains("user-agent: scribobulate\r\n"),
                "{request}"
            );
            assert!(!request.contains(version), "{request}");
        }
    }

    /// Serve one canned HTTP response on a loopback port and return its URL.
    ///
    /// A real server rather than a mock because the thing worth testing is that
    /// *this application's own HTTP client* reaches an image, which is the whole
    /// point of GTK4Rs/AP-292 — a mock would re-test the mock. Loopback keeps it
    /// deterministic and offline: the suite must never depend on a host being up.
    /// A loopback server that answers exactly one request, and the thread serving it.
    struct OneShot {
        url: String,
        server: std::thread::JoinHandle<std::io::Result<()>>,
    }

    impl OneShot {
        /// Joins the server and fails the test on any error it hit, so a server-side
        /// fault reads as itself rather than as a confusing client-side mismatch.
        fn served(self) {
            self.server
                .join()
                .expect("the server thread panicked")
                .expect("the server answered the request");
        }
    }

    fn serve_once(status_line: &str, body: Vec<u8>) -> OneShot {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let head = format!(
            "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nContent-Type: image/png\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept()?;
            // Drain the request line/headers so the client is not writing
            // into a closed socket while we answer.
            let mut scratch = [0u8; 2048];
            let _ = stream.read(&mut scratch)?;
            stream.write_all(head.as_bytes())?;
            stream.write_all(&body)
        });
        OneShot {
            url: format!("http://{addr}/image.png"),
            server,
        }
    }

    #[test]
    fn fetches_a_body_over_http() {
        let server = serve_once("200 OK", b"\x89PNG\r\n\x1a\nnot-really".to_vec());
        assert_eq!(
            fetch_image_bytes(&server.url).expect("fetch"),
            b"\x89PNG\r\n\x1a\nnot-really"
        );
        server.served();
    }

    #[test]
    fn a_non_success_status_is_reported_as_a_status() {
        // Not folded into `Transport`: "the server said 404" and "the server
        // never answered" are different stories in the log.
        let server = serve_once("404 Not Found", b"nope".to_vec());
        assert!(matches!(
            fetch_image_bytes(&server.url),
            Err(FetchError::Status(404))
        ));
        server.served();
    }

    #[test]
    fn a_response_past_the_cap_is_refused_rather_than_truncated() {
        let server = serve_once("200 OK", vec![b'x'; 64]);
        assert!(matches!(
            fetch_capped(&server.url, 16, super::IMAGE_TIMEOUT),
            Err(FetchError::TooLarge)
        ));
        // Not `served()`: a client that refuses mid-body may close before the server
        // finishes writing, so the server's write result is not part of this claim.
    }

    #[test]
    fn a_refused_connection_is_a_transport_error() {
        // Bind then drop, so the port is real, unused and refuses immediately.
        let addr = TcpListener::bind("127.0.0.1:0")
            .expect("bind")
            .local_addr()
            .expect("addr");
        let url = format!("http://{addr}/image.png");
        assert!(matches!(
            fetch_image_bytes(&url),
            Err(FetchError::Transport(_))
        ));
    }

    #[test]
    fn a_non_http_scheme_never_reaches_the_network() {
        assert!(matches!(
            fetch_image_bytes("file:///etc/passwd"),
            Err(FetchError::UnsupportedScheme)
        ));
    }

    #[test]
    fn the_agent_verifies_against_the_platform_trust_store() {
        // Asserted on the CONFIGURATION, not on a successful fetch, because no
        // reachable host can tell the two root stores apart — a public
        // certificate chains in both, so every live check (and every screenshot)
        // is satisfied whichever one answered. Delete the explicit selection and
        // `ureq` silently reverts to its bundled Mozilla roots, breaking only the
        // machines behind a TLS-inspecting proxy that nobody here has. So this is
        // the only guard that can see the property at all.
        assert!(matches!(
            super::agent().config().tls_config().root_certs(),
            ureq::tls::RootCerts::PlatformVerifier
        ));
    }

    #[test]
    fn every_failure_says_what_happened() {
        assert_eq!(
            FetchError::UnsupportedScheme.to_string(),
            "unsupported URL scheme"
        );
        assert_eq!(
            FetchError::Transport("connection refused".into()).to_string(),
            "transport error: connection refused"
        );
        assert_eq!(FetchError::Status(503).to_string(), "HTTP status 503");
    }

    #[test]
    fn reads_a_body_under_the_cap_whole() {
        let mut src = &b"abcdef"[..];
        assert_eq!(read_capped(&mut src, 16).unwrap(), b"abcdef");
    }

    #[test]
    fn admits_a_body_of_exactly_the_cap() {
        // The boundary the `cap + 1` read exists for: at the cap is fine, one
        // byte past it is not — an off-by-one here silently truncates or refuses
        // a legitimate image.
        let mut src = &b"abcdef"[..];
        assert_eq!(read_capped(&mut src, 6).unwrap(), b"abcdef");
    }

    #[test]
    fn refuses_a_body_one_byte_over_the_cap() {
        let mut src = &b"abcdef"[..];
        assert!(matches!(
            read_capped(&mut src, 5),
            Err(FetchError::TooLarge)
        ));
    }

    #[test]
    fn only_http_and_https_are_fetchable() {
        assert!(is_fetchable("http://example.com/i.png"));
        assert!(is_fetchable("https://example.com/i.png"));
        // Case-insensitive per RFC 3986.
        assert!(is_fetchable("HTTPS://example.com/i.png"));
        // Everything else, including the schemes `resolve_image` refuses.
        assert!(!is_fetchable("file:///etc/passwd"));
        assert!(!is_fetchable("smb://host/share/i.png"));
        assert!(!is_fetchable("ftp://host/i.png"));
        // A local path that merely contains a colon is not a URL (GEP-46).
        assert!(!is_fetchable("assets/notes:v2.png"));
        assert!(!is_fetchable("/home/user/i.png"));
    }

    #[test]
    fn too_large_names_the_limit_in_mib() {
        assert_eq!(
            FetchError::TooLarge.to_string(),
            "image exceeds the 16 MiB remote-image limit"
        );
    }

    /// TDD 32.9. The server is one that would answer, so it is the scheme that is refused
    /// and not a dead port: the same address without the rule is the control.
    #[test]
    fn the_manifest_is_never_fetched_unencrypted() {
        let body = b"format = 1".to_vec();
        let server = serve_once("200 OK", body.clone());
        match super::fetch_manifest(&server.url) {
            Err(FetchError::Transport(why)) => assert!(why.contains("https"), "{why}"),
            other => panic!("expected a refusal of plain HTTP, got {other:?}"),
        }
        assert_eq!(
            super::fetch_manifest_unencrypted(&server.url).expect("fetch"),
            body
        );
        server.served();
    }

    #[test]
    fn a_manifest_past_its_cap_is_refused() {
        let server = serve_once("200 OK", vec![b'x'; 65]);
        assert!(matches!(
            super::manifest_over(&server.url, false, 64, super::MANIFEST_TIMEOUT),
            Err(FetchError::TooLarge)
        ));
        server.served();
    }
}
