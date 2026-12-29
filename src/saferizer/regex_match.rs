//! The first search of a compiled regular expression, with a failure of it an `Err`.
//!
//! glib-rs's `Regex::match_` and `match_full` assert, in a debug build, that a search which
//! fails leaves no match record. GLib leaves one, so a pattern that reaches the library's
//! match limit ended the process there. Both are banned by `clippy.toml`.

use gtk::glib;
use gtk::glib::translate::{from_glib_full, IntoGlib, ToGlibPtr};

/// Search `subject` with `re`: the record of its first match, from which `next` finds the
/// others. `Err` where the search itself failed, which leaves nothing found.
pub(crate) fn match_full<'input>(
    re: &glib::Regex,
    subject: &'input glib::GStr,
    options: glib::RegexMatchFlags,
) -> Result<glib::MatchInfo<'input>, glib::Error> {
    // SAFETY: the pattern and the subject are live for the call, and the record borrows the
    // subject for `'input`, which the returned type holds it to. Each of the two out
    // pointers is left NULL or set to an object this function then owns.
    unsafe {
        let mut info = std::ptr::null_mut();
        let mut error = std::ptr::null_mut();
        glib::ffi::g_regex_match_full(
            re.to_glib_none().0,
            subject.as_ptr(),
            subject.len() as _,
            0,
            options.into_glib(),
            &mut info,
            &mut error,
        );
        if error.is_null() {
            Ok(from_glib_full(info))
        } else {
            if !info.is_null() {
                glib::ffi::g_match_info_unref(info);
            }
            Err(from_glib_full(error))
        }
    }
}
