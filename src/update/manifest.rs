//! The update manifest: the small signed file each release carries, naming its version and
//! its installers (SCHEMA § Update manifest).
//!
//! One TOML file whose first line is a comment holding an Ed25519 signature over every
//! byte after that line. One file rather than a manifest and a signature beside it, so a
//! release made between two downloads cannot pair one with the other's.
//!
//! **The signature is checked over the raw bytes before anything is parsed** ([`open`]),
//! so an unsigned file never reaches the TOML reader.
//!
//! Compiled into `xtask` as well, which writes these files, so the format has one
//! definition. Nothing in it may name another module.

use ring::signature::{UnparsedPublicKey, ED25519};

/// The manifest's name among a release's files.
pub(crate) const FILE_NAME: &str = "scribobulate-update.toml";

/// What the first line holds ahead of the signature's hexadecimal digits.
pub(crate) const SIGNATURE_PREFIX: &str = "# signature: ";

/// Whose manifest it is. Signed with the rest, so that one the same key signs for another
/// program is never taken for this one's.
pub(crate) const PRODUCT: &str = "Scribobulate";

/// The format this application reads. Raised only by a change an older copy must not
/// misread; a new key alone needs no new number, because an unknown key is ignored.
pub(crate) const FORMAT: u32 = 1;

/// What a release offers.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub(crate) format: u32,
    /// [`PRODUCT`].
    pub(crate) product: String,
    /// The release's version, `MAJOR.MINOR.PATCH`.
    pub(crate) version: String,
    #[serde(default, rename = "installer")]
    pub(crate) installers: Vec<Installer>,
}

/// One downloadable installer.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Installer {
    pub(crate) name: String,
    /// Its size in bytes.
    pub(crate) size: u64,
    /// Its SHA-256, in lower-case hexadecimal.
    pub(crate) sha256: String,
}

/// What is read ahead of the rest, so that a later format or another program's manifest is
/// reported as one rather than as damage.
#[derive(serde::Deserialize)]
struct Head {
    format: u32,
    product: Option<String>,
}

/// Why a manifest was not believed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No signature where one belongs.
    Unsigned,
    /// A signature none of the keys made over these bytes.
    NotOurs,
    /// Signed, and in a format this version does not know.
    LaterFormat(u32),
    /// Signed, and another program's, or nobody's in particular.
    OtherProduct,
    /// Signed, and not a manifest.
    Unreadable(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Unsigned => write!(f, "the update information is not signed"),
            Refusal::NotOurs => write!(
                f,
                "the update information is not signed by the Scribobulate project"
            ),
            Refusal::LaterFormat(_) => {
                write!(f, "the update information is in a newer format")
            }
            Refusal::OtherProduct => {
                write!(f, "the update information is not about Scribobulate")
            }
            Refusal::Unreadable(_) => write!(f, "the update information is damaged"),
        }
    }
}

/// The manifest in `bytes`, if one of `keys` (hexadecimal public keys) signed it.
pub(crate) fn open(bytes: &[u8], keys: &[impl AsRef<str>]) -> Result<Manifest, Refusal> {
    let body = authenticate(bytes, keys)?;
    let unreadable = |why: String| Refusal::Unreadable(why);
    let text = std::str::from_utf8(body).map_err(|e| unreadable(e.to_string()))?;
    let Head { format, product } = toml::from_str(text).map_err(|e| unreadable(e.to_string()))?;
    if format != FORMAT {
        return Err(Refusal::LaterFormat(format));
    }
    if product.as_deref() != Some(PRODUCT) {
        return Err(Refusal::OtherProduct);
    }
    toml::from_str(text).map_err(|e| unreadable(e.to_string()))
}

/// The signed part of `bytes`, once one of `keys` is known to have signed it.
fn authenticate<'a>(bytes: &'a [u8], keys: &[impl AsRef<str>]) -> Result<&'a [u8], Refusal> {
    let end = bytes
        .iter()
        .position(|b| *b == b'\n')
        .ok_or(Refusal::Unsigned)?;
    let (line, body) = (&bytes[..end], &bytes[end + 1..]);
    let signature = line
        .strip_prefix(SIGNATURE_PREFIX.as_bytes())
        .and_then(|digits| std::str::from_utf8(digits).ok())
        .and_then(from_hex)
        .ok_or(Refusal::Unsigned)?;
    keys.iter()
        .filter_map(|key| from_hex(key.as_ref()))
        .any(|key| {
            UnparsedPublicKey::new(&ED25519, key)
                .verify(body, &signature)
                .is_ok()
        })
        .then_some(body)
        .ok_or(Refusal::NotOurs)
}

/// The bytes `digits` spell, or `None` if they are not pairs of hexadecimal digits.
pub(crate) fn from_hex(digits: &str) -> Option<Vec<u8>> {
    let digits = digits.as_bytes();
    if digits.is_empty() || !digits.len().is_multiple_of(2) {
        return None;
    }
    let value = |digit: u8| char::from(digit).to_digit(16);
    digits
        .chunks_exact(2)
        .map(|pair| u8::try_from(value(pair[0])? * 16 + value(pair[1])?).ok())
        .collect()
}

/// A released version, ordered as releases are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl std::str::FromStr for Version {
    type Err = String;

    /// `MAJOR.MINOR.PATCH` and nothing else, which is all a release here is ever called.
    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("not a version: {text:?}");
        let number = |part: &str| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten().ok_or_else(bad)
        };
        let parts: Vec<&str> = text.split('.').collect();
        let [major, minor, patch] = parts[..] else {
            return Err(bad());
        };
        Ok(Self {
            major: number(major)?,
            minor: number(minor)?,
            patch: number(patch)?,
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            major,
            minor,
            patch,
        } = self;
        write!(f, "{major}.{minor}.{patch}")
    }
}
