//! The language the reader asked macOS for.
//!
//! GLib takes it from the environment (`LANG` and its kin), which a terminal sets and
//! Finder does not, so an application opened from Finder or the Dock has none to read.
//! CoreFoundation answers the same either way.

use std::ffi::c_void;

type CFTypeRef = *const c_void;
type CFIndex = isize;

/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFLocaleCopyPreferredLanguages() -> CFTypeRef;
    fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
    fn CFStringGetCString(string: CFTypeRef, buffer: *mut u8, size: CFIndex, encoding: u32) -> u8;
    fn CFRelease(cf: CFTypeRef);
}

/// The first of System Settings' preferred languages: `en-CA`.
pub(crate) fn preferred_language() -> Option<String> {
    // A language identifier is a few characters; one that does not fit is refused by
    // `CFStringGetCString`, not cut.
    let mut buffer = [0_u8; 64];
    // SAFETY: documented CoreFoundation API. The array is a +1 reference released on
    // every path; the string is borrowed from it and read before that. The size passed is
    // the buffer's own, and a successful call writes a NUL within it.
    let copied = unsafe {
        let languages = CFLocaleCopyPreferredLanguages();
        if languages.is_null() {
            return None;
        }
        let copied = CFArrayGetCount(languages) > 0
            && CFStringGetCString(
                CFArrayGetValueAtIndex(languages, 0),
                buffer.as_mut_ptr(),
                buffer.len() as CFIndex,
                UTF8,
            ) != 0;
        CFRelease(languages);
        copied
    };
    let name = std::ffi::CStr::from_bytes_until_nul(&buffer).ok()?;
    let name = name.to_str().ok().filter(|n| copied && !n.is_empty())?;
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    /// Every Mac has one, whatever the environment says.
    #[test]
    fn the_system_names_a_language() {
        let language = super::preferred_language().expect("a preferred language");
        assert!(
            language.starts_with(|c: char| c.is_ascii_lowercase()),
            "{language}"
        );
    }
}
