//! What a launch hands over as a file: its address, checked before anything opens it. Used
//! by the macOS handoff, and compiled everywhere so that it is tested everywhere.

/// Whether `uri` is a `file://` URI with no remote host component.
///
/// QA finding R1-S04: the previous check was `uri.starts_with("file://")`, a
/// prefix test that also accepts `file://some-host/share/x` — a URI naming a
/// REMOTE host, which `gio::File::for_uri` would then happily resolve as
/// such. A real scheme parse costs nothing extra and is the honest way to
/// express "local files only": accept an absent host (`file:///path`, the
/// normal form) or an explicit `localhost`, reject everything else.
pub(crate) fn is_local_file_uri(uri: &str) -> bool {
    let Ok(parsed) = glib::Uri::parse(uri, glib::UriFlags::NONE) else {
        return false;
    };
    if !parsed.scheme().eq_ignore_ascii_case("file") {
        return false;
    }
    matches!(
        parsed.host().as_deref(),
        None | Some("") | Some("localhost")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TDD 8.7: only a file of this machine's is opened on another process's say. Mutation:
    /// always yes, or the scheme or the host unchecked.
    #[test]
    fn only_a_local_file_is_accepted() {
        for uri in [
            "file:///tmp/a.md",
            "FILE:///tmp/a.md",
            "file://localhost/tmp/a.md",
        ] {
            assert!(is_local_file_uri(uri), "{uri}");
        }
        for uri in [
            "file://elsewhere/share/a.md",
            "https://localhost/a.md",
            "/tmp/a.md",
            "a.md",
            "",
        ] {
            assert!(!is_local_file_uri(uri), "{uri}");
        }
    }
}
