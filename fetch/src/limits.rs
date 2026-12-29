//! How much of an answer is read, whatever its sender says about its size.

/// Maximum number of bytes `fetch` will read from a remote image
/// response before abandoning it.
///
/// **Why a cap exists at all.** A remote image is fetched only on the opt-in
/// "Show Unsafe Images" path, but the URL still comes out of an untrusted
/// document. Without a cap, a `Content-Length`-less response that never ends is an unbounded
/// allocation — the network's version of the character
/// device the application's document cap cannot see. The limit is enforced against the
/// bytes actually read, never against the advertised `Content-Length`, because
/// that header is written by the same party as the body.
///
/// **Why 16 MiB.** Measured against real inline document images rather than
/// guessed: a 1280 px photographic JPEG from Wikimedia is 583 KiB, and the badge
/// SVGs a README banner is usually made of are 0.8–5 KiB. 16 MiB is ~27× the
/// photographic case, so no image a document legitimately embeds comes near it,
/// while an endless response is cut off after a bounded allocation. Re-measure
/// rather than re-reason if this ever needs raising.
///
/// **What it does not bound.** Decoding, not transfer, is where an image bomb
/// pays off — a few MiB of PNG can decode to gigabytes of pixels, and that
/// exposure is identical for a local file, so it is not this constant's job and
/// is not addressed here (`GdkTexture` owns the decode either way).
pub const MAX_REMOTE_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// The largest update manifest this application downloads, in bytes. One naming four
/// installers is under 1 KiB, and its signature is checked only once all of it is here, so
/// this is what an answer from anybody else can cost.
pub const MAX_UPDATE_MANIFEST_BYTES: usize = 64 * 1024;

/// The largest document File ▸ Import ▸ From URL downloads, in bytes. Below
/// the application's document cap, because a server chooses how much it sends and no page of text
/// comes near this.
pub const MAX_FETCHED_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;
