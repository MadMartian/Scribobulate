//! Which filenames are devices. On Windows a filename can name a DEVICE rather than a
//! file (`nul.md` is the NUL device), so opening it reaches the device: every reader and
//! writer of a path asks here first (TDD 1.4a).

use std::fmt;
#[cfg(any(test, feature = "test-support"))]
use std::path::Path;

/// Windows device names, reserved with or without an extension (`CON.md` too).
///
/// MEASURED on Windows 10 (19045) with `RtlIsDosDeviceName_U`, the call Win32 path
/// conversion makes, and `GetFullPathNameW`, which turns each of these into `\\.\<name>`:
/// the superscript `COM¹`–`COM³` and `LPT¹`–`LPT³` are devices, and so are `CONIN$` and
/// `CONOUT$`; `COM0`, `LPT0`, `COM⁴` and `CLOCK$` are not, so they stay ordinary names
/// here rather than refusing a file Windows itself would open.
const WINDOWS_DEVICE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
    "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// The device a filename names on Windows, if it names one — its canonical spelling from
/// [`WINDOWS_DEVICE_NAMES`], so a caller can show it without echoing the filename.
///
/// Win32 decides on the part of the name before its first `.` or `:`, with trailing
/// spaces dropped, in any letter case, so `nul.md`, `Nul.Md.`, `nul .md`, `nul.tar.gz`
/// and `nul:stream` are all the NUL device while ` nul.md` and `nulbyte.md` are files
/// (MEASURED, as the table above). A trailing dot or space on the whole name is the
/// same rule seen from the other end: it falls after the first `.`, or is trimmed.
///
/// A pure name rule: what the application's Windows filename rules apply, and the
/// fallback of [`host_windows_device`] where Windows cannot be asked. On a Windows host the app asks
/// Windows instead, because newer releases reportedly stopped reserving a device name
/// with an extension; measured on Windows 10, the two agree on every name
/// above and below.
pub fn windows_device_name(name: &str) -> Option<&'static str> {
    let stem = name
        .split(['.', ':'])
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ');
    WINDOWS_DEVICE_NAMES
        .iter()
        .copied()
        .find(|d| d.eq_ignore_ascii_case(stem))
}

/// What a device refusal calls a device Windows reports that the name rule does not know.
/// Never the filename: the refusal must not echo a hostile name.
const UNLISTED_DEVICE: &str = "This name";

/// The device `name` addresses, given what the host answered when asked
/// ([`host_device_behind_name`]). Split out so the decision is testable
/// on every host with any answer.
///
/// - Not asked, or the call failed (`None`): the name rule decides, as it did before Windows was asked.
/// - An ordinary file (`Some(None)`): no device, whatever the name rule says — on a
///   Windows that no longer reserves `nul.md`, that is a real file.
/// - A device (`Some(Some(spelled))`): refused, named canonically — the name rule's
///   spelling, else the host's matched against [`WINDOWS_DEVICE_NAMES`], else
///   [`UNLISTED_DEVICE`].
fn device_from_host_answer(answer: Option<Option<String>>, name: &str) -> Option<&'static str> {
    match answer {
        None => windows_device_name(name),
        Some(None) => None,
        Some(Some(spelled)) => Some(
            windows_device_name(name)
                .or_else(|| {
                    WINDOWS_DEVICE_NAMES
                        .iter()
                        .copied()
                        .find(|d| d.eq_ignore_ascii_case(&spelled))
                })
                .unwrap_or(UNLISTED_DEVICE),
        ),
    }
}

/// The device `name` addresses on a Windows host: what Windows answers, with the name
/// rule as the fallback where it cannot be asked.
pub fn host_windows_device(name: &str) -> Option<&'static str> {
    device_from_host_answer(host_device_behind_name(name), name)
}

/// The device `name` addresses on the host this runs on: none off Windows.
pub fn device_on_this_host(name: &str) -> Option<&'static str> {
    if cfg!(windows) {
        host_windows_device(name)
    } else {
        None
    }
}

/// Why a path is refused for naming a device. Carries the device's canonical name, never
/// the filename, so a message cannot echo a hostile name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceRefusal(pub &'static str);

impl fmt::Display for DeviceRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let device = self.0;
        write!(
            f,
            "{device} is a Windows device name, not a file: Windows reserves it under \
             any extension, so this path would reach the device instead"
        )
    }
}

/// What the host says `name` addresses: `Some(Some(device))` with the device as the host
/// spells it, `Some(None)` for an ordinary filename, `None` where the host was not or
/// could not be asked.
///
/// - **Windows**: asked of Windows, because the answer depends on the release — Windows 10
///   reserves `nul.md`, newer releases reportedly do not (`platform::win32::device_name`).
/// - **Linux and macOS**: `None`. A filename never names a device there; the caller's
///   rules already say so without asking.
#[cfg(windows)]
fn host_device_behind_name(name: &str) -> Option<Option<String>> {
    crate::platform::win32::device_name::device_behind_name(name)
}

#[cfg(not(windows))]
fn host_device_behind_name(name: &str) -> Option<Option<String>> {
    let _ = name;
    None
}

/// The filesystem's own answer to whether `path`'s name is a device on this host — the
/// oracle the device tests decide by. It writes `contents` to `path`
/// UNSCREENED and reports whether `path`'s directory, which must start empty, then lists
/// anything: a device swallows the write and leaves nothing.
///
/// No name rule decides what the tests expect, because which names are devices depends
/// on the Windows release: Windows 10 reserves `nul.md`, newer releases reportedly do
/// not, and on Linux and macOS no name is a device. Only names whose device swallows a
/// write harmlessly belong here — `NUL`, and a `COM`/`LPT` port the host does not have,
/// whose open fails — never `CON`, `PRN` or `AUX`.
#[cfg(any(test, feature = "test-support"))]
pub fn host_makes_a_file_of(path: &Path, contents: &str) -> bool {
    let dir = path.parent().expect("a path in a directory");
    assert_eq!(
        std::fs::read_dir(dir).expect("list the directory").count(),
        0,
        "the oracle needs an empty directory"
    );
    let _ = std::fs::write(path, contents);
    std::fs::read_dir(dir).expect("list the directory").count() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **Every spelling Win32 maps to a device is one, and its near neighbours are not
    /// (TDD 1.4a).** Each name on both sides was MEASURED on Windows 10 with
    /// `RtlIsDosDeviceName_U` (see [`WINDOWS_DEVICE_NAMES`]); a pure name rule, so it is
    /// asserted on every host.
    #[test]
    fn the_windows_device_name_rule_matches_what_win32_measured() {
        let devices = [
            ("nul", "NUL"),
            ("NUL", "NUL"),
            ("nul.md", "NUL"),
            ("Nul.Md", "NUL"),
            ("nul.md.", "NUL"),
            ("nul.md ", "NUL"),
            ("nul .md", "NUL"),
            ("nul..md", "NUL"),
            ("nul.", "NUL"),
            ("nul ", "NUL"),
            ("nul:stream", "NUL"),
            ("nul.tar.gz", "NUL"),
            ("con.md", "CON"),
            ("prn.md", "PRN"),
            ("aux.md", "AUX"),
            ("com1.md", "COM1"),
            ("COM9.txt", "COM9"),
            ("lpt1.md", "LPT1"),
            ("lpt9.md", "LPT9"),
            ("com¹.md", "COM¹"),
            ("com².md", "COM²"),
            ("COM³.md", "COM³"),
            ("lpt¹.md", "LPT¹"),
            ("lpt³.md", "LPT³"),
            ("conin$", "CONIN$"),
            ("CONOUT$", "CONOUT$"),
            ("conin$.md", "CONIN$"),
            ("conout$.md", "CONOUT$"),
        ];
        for (name, device) in devices {
            assert_eq!(windows_device_name(name), Some(device), "{name:?}");
        }
        for file in [
            "nulbyte.md",
            "nulx.md",
            "xnul.md",
            " nul.md",
            "nul_.md",
            "con-x.md",
            "com.md",
            "com0.md",
            "lpt0.md",
            "com10.md",
            "lpt10.md",
            "com⁴.md",
            "com⁰.md",
            "clock$.md",
            "config$",
            "notes.md",
            "",
        ] {
            assert_eq!(windows_device_name(file), None, "{file:?}");
        }
    }

    /// **Windows's answer decides, the name rule only where Windows was not asked.**
    /// A Windows that makes `nul.md` a file (reportedly 11) answers "a
    /// file", and the name is then usable; a Windows 10 answer of `\\.\nul` is the NUL
    /// device; a failed call falls back to the rule. Pure over the answer, so every
    /// host checks every case.
    #[test]
    fn the_host_answer_decides_and_the_name_rule_is_the_fallback() {
        let file = Some(None);
        let device = |spelled: &str| Some(Some(spelled.to_owned()));
        assert_eq!(device_from_host_answer(file.clone(), "nul.md"), None);
        assert_eq!(device_from_host_answer(file, "COM1.txt"), None);
        assert_eq!(
            device_from_host_answer(device("nul"), "nul.md"),
            Some("NUL")
        );
        assert_eq!(device_from_host_answer(None, "nul.md"), Some("NUL"));
        assert_eq!(device_from_host_answer(None, "nulbyte.md"), None);
        // Named canonically, never by the filename: from the rule where it knows the
        // name, else the host's spelling matched against the list, else generically.
        assert_eq!(
            device_from_host_answer(device("CON"), "unlisted.md"),
            Some("CON")
        );
        assert_eq!(
            device_from_host_answer(device("SOMEDEV"), "unlisted.md"),
            Some(UNLISTED_DEVICE)
        );
    }
}
