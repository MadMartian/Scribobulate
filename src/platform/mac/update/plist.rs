//! What a bundle's `Info.plist` says, read from the file as it is now.

use std::ffi::c_void;
use std::io::Read;
use std::path::Path;

type CFTypeRef = *const c_void;
type CFIndex = isize;

/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;

/// Far more than an `Info.plist` holds.
const MAX_BYTES: u64 = 1 << 20;

/// Longer than any value read here; one that does not fit is refused, not cut.
const MAX_VALUE: usize = 256;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, length: CFIndex) -> CFTypeRef;
    fn CFPropertyListCreateWithData(
        alloc: CFTypeRef,
        data: CFTypeRef,
        options: usize,
        format: *mut CFIndex,
        error: *mut CFTypeRef,
    ) -> CFTypeRef;
    fn CFStringCreateWithCString(
        alloc: CFTypeRef,
        string: *const std::ffi::c_char,
        encoding: u32,
    ) -> CFTypeRef;
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFStringGetCString(string: CFTypeRef, buffer: *mut u8, size: CFIndex, encoding: u32) -> u8;
    fn CFRelease(cf: CFTypeRef);
}

/// The part of an `Info.plist` an update is decided by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Info {
    pub(super) identifier: String,
    pub(super) version: String,
    /// The oldest macOS it starts on.
    pub(super) minimum_system: String,
}

impl Info {
    /// What the bundle at `bundle` says of itself, or `None` if it does not say it all.
    pub(super) fn of(bundle: &Path) -> Option<Self> {
        let file = std::fs::File::open(bundle.join("Contents/Info.plist")).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        // SAFETY: documented CoreFoundation API. Each object created is a +1 reference
        // released once here; the type of the property list is checked before it is used as
        // a dictionary, and it outlives the values borrowed from it.
        unsafe {
            let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as CFIndex);
            if data.is_null() {
                return None;
            }
            let list = CFPropertyListCreateWithData(
                std::ptr::null(),
                data,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            CFRelease(data);
            if list.is_null() {
                return None;
            }
            let info = (CFGetTypeID(list) == CFDictionaryGetTypeID())
                .then(|| {
                    Some(Self {
                        identifier: value(list, c"CFBundleIdentifier")?,
                        version: value(list, c"CFBundleShortVersionString")?,
                        minimum_system: value(list, c"LSMinimumSystemVersion")?,
                    })
                })
                .flatten();
            CFRelease(list);
            info
        }
    }
}

/// The string `dictionary` holds under `key`.
///
/// # Safety
/// `dictionary` is a live `CFDictionary`.
unsafe fn value(dictionary: CFTypeRef, key: &std::ffi::CStr) -> Option<String> {
    let mut buffer = [0_u8; MAX_VALUE];
    // SAFETY: the caller vouches for the dictionary. The key is released once; the value is
    // borrowed, checked for its type and copied out before anything is released, into a
    // buffer whose own size is given.
    let copied = unsafe {
        let key = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), UTF8);
        if key.is_null() {
            return None;
        }
        let value = CFDictionaryGetValue(dictionary, key);
        CFRelease(key);
        !value.is_null()
            && CFGetTypeID(value) == CFStringGetTypeID()
            && CFStringGetCString(value, buffer.as_mut_ptr(), MAX_VALUE as CFIndex, UTF8) != 0
    };
    let text = std::ffi::CStr::from_bytes_until_nul(&buffer).ok()?;
    copied.then(|| text.to_str().ok().map(str::to_owned))?
}

#[cfg(test)]
mod tests {
    use super::Info;

    fn list(body: &str) -> Vec<u8> {
        format!("<?xml version=\"1.0\"?><plist version=\"1.0\">{body}</plist>").into_bytes()
    }

    #[test]
    fn a_bundles_own_description_is_read() {
        let info = Info::parse(&list(
            "<dict><key>CFBundleIdentifier</key><string>a.b</string>\
             <key>CFBundleShortVersionString</key><string>1.2.3</string>\
             <key>LSMinimumSystemVersion</key><string>26.0</string></dict>",
        ))
        .expect("it says everything");
        assert_eq!(
            (&*info.identifier, &*info.version, &*info.minimum_system),
            ("a.b", "1.2.3", "26.0")
        );
    }

    #[test]
    fn anything_else_is_no_description() {
        let long = "x".repeat(super::MAX_VALUE);
        for bytes in [
            Vec::new(),
            b"not a list".to_vec(),
            list("<array/>"),
            list("<dict/>"),
            list(
                "<dict><key>CFBundleIdentifier</key><integer>4</integer>\
                 <key>CFBundleShortVersionString</key><string>1</string>\
                 <key>LSMinimumSystemVersion</key><string>1</string></dict>",
            ),
            list(&format!(
                "<dict><key>CFBundleIdentifier</key><string>{long}</string>\
                 <key>CFBundleShortVersionString</key><string>1</string>\
                 <key>LSMinimumSystemVersion</key><string>1</string></dict>"
            )),
        ] {
            assert_eq!(Info::parse(&bytes), None);
        }
    }
}
