//! What a session may be called, and the one place everything spelled from a name is
//! derived: the key (folder, application ID and program name), the application ID, the
//! state folder, the program name, the window-title suffix and a short tag.
//!
//! **The rules** (TDD 8.10, 8.11): [`MIN_NAME_LEN`] to [`MAX_NAME_LEN`] ASCII letters, digits, spaces,
//! hyphens and underscores, starting with a letter or digit and not ending with a space.
//! A name is never repaired into a valid one; it is refused with a reason.
//!
//! **The key** is one reversible spelling: letters lower-cased, digits as they are, a space
//! `_s`, a hyphen `_h`, an underscore `__`, and a `_` ahead of a leading digit. It holds no
//! hyphen and never starts with a digit, so it is valid as a D-Bus name element, and two
//! different names keep different keys where a desktop turns every `-` into `_`. A name of
//! letters and digits starting with a letter is its own lower-cased key.

use std::fmt;
use std::path::PathBuf;

/// The shortest name accepted, in characters as typed.
pub const MIN_NAME_LEN: usize = 3;

/// The longest name accepted, in characters.
pub const MAX_NAME_LEN: usize = 32;

/// The folder, under the everyday session's, that holds every named session's.
pub const INSTANCES_DIR: &str = "instances";

/// Separates the program name from the key in a named session's program name.
const PROGRAM_NAME_SEPARATOR: char = '-';

/// Separates the title from the name in a named session's window title.
const TITLE_SEPARATOR: &str = " | ";

/// A validated session name. Holding one is proof it passed [`SessionName::parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionName {
    /// The spelling identity is keyed on.
    key: String,
    /// The name as typed, shown in window titles and lists.
    shown: String,
}

/// Why a name was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooShort(usize),
    TooLong(usize),
    Disallowed(char),
    /// It starts with a space, a hyphen or an underscore.
    BadStart(char),
    TrailingSpace,
    /// Windows would take the session's folder for this device.
    Device(&'static str),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "it is empty"),
            Self::TooShort(len) => {
                let s = if *len == 1 { "" } else { "s" };
                write!(
                    f,
                    "it is {len} character{s} long; it needs at least {MIN_NAME_LEN}"
                )
            }
            Self::TooLong(len) => {
                write!(
                    f,
                    "it is {len} characters long; the limit is {MAX_NAME_LEN}"
                )
            }
            Self::Disallowed(c) => write!(
                f,
                "it contains {c:?}; only ASCII letters, digits, spaces, hyphens and \
                 underscores are allowed"
            ),
            Self::BadStart(c) => {
                write!(
                    f,
                    "it starts with {c:?}; it must start with a letter or a digit"
                )
            }
            Self::TrailingSpace => write!(f, "it ends with a space"),
            Self::Device(device) => {
                write!(f, "Windows keeps the name {device} for a device")
            }
        }
    }
}

impl std::error::Error for NameError {}

impl SessionName {
    /// `raw` as a session name, under the rules above and, on Windows, its device names.
    pub fn parse(raw: &str) -> Result<Self, NameError> {
        Self::parse_on(raw, cfg!(windows))
    }

    /// [`parse`](Self::parse), saying whether the folder will be a Windows one.
    fn parse_on(raw: &str, windows: bool) -> Result<Self, NameError> {
        let Some(first) = raw.chars().next() else {
            return Err(NameError::Empty);
        };
        let len = raw.chars().count();
        if len > MAX_NAME_LEN {
            return Err(NameError::TooLong(len));
        }
        if let Some(bad) = raw
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_')))
        {
            return Err(NameError::Disallowed(bad));
        }
        if !first.is_ascii_alphanumeric() {
            return Err(NameError::BadStart(first));
        }
        if raw.ends_with(' ') {
            return Err(NameError::TrailingSpace);
        }
        // Last, so that a name wrong in another way as well is told of that.
        if len < MIN_NAME_LEN {
            return Err(NameError::TooShort(len));
        }
        let key = key_of(raw);
        if windows {
            if let Some(device) = support::devicename::windows_device_name(&key) {
                return Err(NameError::Device(device));
            }
        }
        Ok(Self {
            key,
            shown: raw.to_owned(),
        })
    }

    /// The name a folder called `key` belongs to, its letters in lower case, or `None` if
    /// `key` is no session's key.
    pub fn from_key(key: &str) -> Option<Self> {
        let mut rest = key.chars();
        if key.starts_with('_') && key[1..].starts_with(|c: char| c.is_ascii_digit()) {
            rest.next();
        }
        let mut name = String::with_capacity(key.len());
        while let Some(c) = rest.next() {
            name.push(match c {
                '_' => match rest.next()? {
                    's' => ' ',
                    'h' => '-',
                    '_' => '_',
                    _ => return None,
                },
                c => c,
            });
        }
        // Only the one spelling a name is given counts: no capitals, no needless `_`.
        Self::parse(&name).ok().filter(|parsed| parsed.key == key)
    }

    /// The lower-cased, escaped name: identity everywhere a name is not shown.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The name as typed, for display.
    pub fn shown(&self) -> &str {
        &self.shown
    }
}

/// The key of a name that passed the rules.
fn key_of(name: &str) -> String {
    let mut key = String::with_capacity(name.len() + 1);
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        key.push('_');
    }
    for c in name.chars() {
        match c {
            ' ' => key.push_str("_s"),
            '-' => key.push_str("_h"),
            '_' => key.push_str("__"),
            c => key.push(c.to_ascii_lowercase()),
        }
    }
    key
}

/// The application ID: `base` for the everyday session, `base.<key>` for a named one.
pub fn app_id_for(base: &str, name: Option<&SessionName>) -> String {
    match name {
        Some(name) => format!("{base}.{}", name.key()),
        None => base.to_owned(),
    }
}

/// A name that stands beside an application ID and says one more thing about it, such as
/// which process lost the bus. It is never the ID of another session: it has a hyphen, and
/// no key holds one (GEP-119). One without does not compile where it is a constant.
#[derive(Debug, Clone, Copy)]
pub struct Beside(&'static str);

impl Beside {
    pub const fn new(what: &'static str) -> Self {
        let bytes = what.as_bytes();
        let mut at = 0;
        while at < bytes.len() && bytes[at] != b'-' {
            at += 1;
        }
        assert!(at < bytes.len(), "a session could have this ID");
        Self(what)
    }

    /// The name beside `app_id`.
    pub fn of(self, app_id: &str) -> String {
        format!("{app_id}.{}", self.0)
    }
}

/// The program name to set before the application runs, or `None` to leave GLib's
/// own (the everyday session). `program` is `argv[0]`; GLib would use its file name.
pub fn program_name_for(program: &str, name: Option<&SessionName>) -> Option<String> {
    let name = name?;
    let base = std::path::Path::new(program)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.to_owned());
    Some(format!("{base}{PROGRAM_NAME_SEPARATOR}{}", name.key()))
}

/// The session's state folder, given the everyday session's.
pub fn state_dir_for(app_state: PathBuf, name: Option<&SessionName>) -> PathBuf {
    match name {
        Some(name) => app_state.join(INSTANCES_DIR).join(name.key()),
        None => app_state,
    }
}

/// What a window title ends with after the application name: nothing for the everyday
/// session, ` | <name as typed>` for a named one.
pub fn title_suffix(name: Option<&SessionName>) -> String {
    name.map(|name| format!("{TITLE_SEPARATOR}{}", name.shown()))
        .unwrap_or_default()
}

/// A short, stable tag for a named session, for names that must fit a tight limit
/// (the macOS rendezvous socket path is capped at 104 bytes, and a long name would
/// overrun it). FNV-1a over the key: fixed by this function, not by the standard
/// library's hasher, whose output may change between Rust releases, because two
/// different builds must derive the same tag to find each other.
pub fn short_tag(name: &SessionName) -> String {
    format!("{:08x}", fnv1a(name.key().as_bytes()))
}

/// FNV-1a, 32 bits: fixed here rather than taken from the standard library's hasher.
pub(crate) fn fnv1a(bytes: &[u8]) -> u32 {
    const OFFSET: u32 = 0x811c_9dc5;
    const PRIME: u32 = 0x0100_0193;
    bytes
        .iter()
        .fold(OFFSET, |h, b| (h ^ u32::from(*b)).wrapping_mul(PRIME))
}

#[cfg(test)]
mod tests;
