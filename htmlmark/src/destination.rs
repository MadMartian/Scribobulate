//! Where a link in an untrusted document may lead: the schemes admitted, what counts as a
//! relative reference, and what may cross the clipboard. The one owner of those answers,
//! for the reader here and for an application's own gates.

/// Schemes a document link is allowed to open via the default handler.  A
/// Markdown document is untrusted content (TDD 2.7): without this gate a link
/// like `file:///etc/passwd`, `smb://…`, or a desktop-action URI would be handed
/// straight to `launch_default_for_uri`.  Restrict to the web/mail schemes a
/// reader actually expects.  Scheme match is case-insensitive (RFC 3986 §3.1).
pub fn is_allowed_url(url: &str) -> bool {
    match scheme_of(url) {
        Some(scheme) => {
            matches!(
                scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "mailto"
            )
        }
        // No scheme (e.g. a bare relative anchor) — nothing safe to launch.
        None => false,
    }
}

/// `href` as it may cross the **clipboard**, in or out, as a link or image destination —
/// or `None` when it may not.
///
/// Wider than `is_exportable_href` by one thing: a relative reference needs no
/// fragment. An exported file is moved and sent on, where `sibling.md` names nothing;
/// clipboard content may be pasted into a file that sits beside the one it names, so the
/// destination is kept as written. What makes a reference *relative* is the same positive
/// allowlist, never "no scheme was recognised".
///
/// That allowlist admits only the percent-encoded spelling of a space or an accented
/// letter, and file names are full of both, so one written raw comes back encoded — the
/// same destination. Encoding first admits nothing new: a colon or a control character is
/// left as it is, and still refuses the whole.
pub fn clipboard_destination(href: &str) -> Option<String> {
    let href = href.trim_matches(|c: char| c.is_ascii_whitespace());
    if is_allowed_url(href) {
        return Some(href.to_owned());
    }
    let mut encoded = String::with_capacity(href.len());
    for c in href.chars() {
        if c == ' ' || !c.is_ascii() {
            for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        } else {
            encoded.push(c);
        }
    }
    is_relative_reference(&encoded).then_some(encoded)
}

/// `href` as a whole address, as read on the page at `base`: RFC 3986 § 5.2, for a `base`
/// that is an `http` or `https` address. A place within the page (`#here`) is left alone.
///
/// This admits nothing: what comes back still has to pass a gate.
pub fn resolve(base: &str, href: &str) -> String {
    // As a browser does first. What it repairs is then read as it reads it.
    let href: String = href
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let has_scheme = href.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if href.is_empty() || href.starts_with('#') || has_scheme {
        return href;
    }
    let Some((scheme, rest)) = base.split_once("://") else {
        return href;
    };
    if href.starts_with("//") {
        return format!("{scheme}:{href}");
    }
    let rest = &rest[..rest.find('#').unwrap_or(rest.len())];
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let path = &path[..path.find('?').unwrap_or(path.len())];
    if href.starts_with('?') {
        let path = if path.is_empty() { "/" } else { path };
        return format!("{scheme}://{host}{path}{href}");
    }
    let (named, after) = href.split_at(href.find(['?', '#']).unwrap_or(href.len()));
    let folder = match path.rfind('/') {
        Some(end) if !named.starts_with('/') => &path[..=end],
        None if !named.starts_with('/') => "/",
        _ => "",
    };
    let whole = format!("{folder}{named}");
    let mut kept: Vec<&str> = Vec::new();
    let mut segments = whole.split('/').skip(1).peekable();
    while let Some(segment) = segments.next() {
        let is_dots = matches!(segment, "." | "..");
        if segment == ".." {
            kept.pop();
        }
        if !is_dots {
            kept.push(segment);
        } else if segments.peek().is_none() {
            // A folder, so it keeps its slash.
            kept.push("");
        }
    }
    format!("{scheme}://{host}/{}{after}", kept.join("/"))
}

/// Does `href` POSITIVELY look like a relative reference an artefact can resolve?
///
/// # This is an allowlist, and the previous version's failure is why
///
/// The second limb of `is_exportable_href` used to read `!has_uri_scheme(href)` —
/// "relative" inferred from "my scheme parser did not recognise this". That is a
/// rejection test standing in for an admission test, and it inherits every disagreement
/// between the two parsers involved. `has_uri_scheme` implements RFC 3986 §3.1, where
/// a scheme is `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`; the engine reading the
/// artefact implements the WHATWG URL Standard, which **strips leading C0 controls and
/// spaces, and removes every tab, LF and CR anywhere in the URL, before it parses the
/// scheme at all**. So a destination our parser rejects as malformed is one the engine
/// repairs and runs, and the fragment limb then admitted it:
///
/// ```text
/// [a](<{TAB}javascript:alert(1)//#x>)   // {TAB} is a literal U+0009
/// ```
///
/// Blacklisting tab, LF and CR would close the payloads that were measured and leave the
/// class open, because the class is *the two parsers disagree*, not *these characters*.
/// So this asks what a relative reference IS, and anything it cannot recognise loses its
/// destination and keeps its text — the direction that costs a link rather than the one
/// that emits script.
///
/// Admitted:
/// * a same-document fragment (`#section`);
/// * a path whose characters are drawn from the unreserved/sub-delims set plus `/`,
///   `.`, `%`, `#` and `?` — enough for `TECH.md#map`, `./sub/PLAN.md#caf%C3%A9` and a
///   query string, and nothing that can carry a scheme.
///
/// Refused, each deliberately:
/// * anything containing a colon, whatever surrounds it — a relative path does not need
///   one here, and it is the only character that can make a scheme;
/// * **a protocol-relative `//host/path`**, which is not a relative reference at all: it
///   inherits the artefact's scheme, so from a `file://` page it is a filesystem fetch,
///   and on Windows a `//host/share` is a UNC path reaching SMB;
/// * any C0 control, space or DEL, which is what the engine strips or rejects, so our
///   opinion of the rest is worthless once it has;
/// * any non-ASCII byte: an artefact link in this project is a document path, and
///   admitting the percent-encoded form only keeps this decidable.
pub fn is_relative_reference(href: &str) -> bool {
    if href.is_empty() || href.starts_with("//") {
        return false;
    }
    href.chars().all(|c| {
        matches!(c,
            'a'..='z' | 'A'..='Z' | '0'..='9'
            | '-' | '.' | '_' | '~'            // unreserved (RFC 3986 §2.3)
            | '!' | '$' | '&' | '\'' | '(' | ')'
            | '*' | '+' | ',' | ';' | '='      // sub-delims
            | '/' | '%' | '#' | '?' | '@'      // path, escape, fragment, query
        )
    })
}

/// The URL scheme of `url` when it is a genuine URL reference, or `None` when `url`
/// is really a **local filesystem path** (which must never be scheme-sniffed). Shared
/// by [`is_allowed_url`], `resolve_image`, and the doc-link gate so "does this
/// reference have a scheme" is answered identically everywhere — the external-launch
/// gate and the internal-navigation gate must never disagree about it (exactly this
/// kind of drift — one gate silently being asked a question meant for the other — was
/// the root cause of a real bug).
///
/// A colon alone does NOT make a scheme. A naive "text before the first `:`" test
/// misclassifies every local path that happens to contain a colon as a URL and refuses
/// it: a Windows drive path (`C:\dir\img.png` → bogus scheme `"C"`), a relative path
/// with a colon in a segment (`assets/notes:v2.png`), or a same-directory file whose
/// name contains a colon (`report:draft.md`) — all paths, none URLs.
///
/// So a scheme is recognised per RFC 3986 §3.1 — `ALPHA *( ALPHA / DIGIT / "+" / "-" /
/// "." )` immediately followed by `:` — AND accepted only when it is either
/// **hierarchical** (`scheme://…`, e.g. `http`/`https`/`file`/`smb`) or the single
/// bare-colon scheme this app actually launches, `mailto:`. Every other bare-colon
/// form returns `None` and is treated as a local reference:
///  • a path with a colon (`report:draft.md`, `C:\…`) then resolves + containment-checks
///    as the local file it is — the bug this fixes;
///  • an unhandled dangerous bare-colon scheme (`javascript:`, `data:`) is *still* never
///    launched — with no `//` it is not a hierarchical URL, is not `mailto`, and so
///    falls through to local resolution where it fails to resolve and is rendered inert
///    **in this process**. Security is preserved by fall-through, not by naming each
///    dangerous scheme.
///
/// # That qualifier is load-bearing, and it was missing
///
/// "Rendered inert" is a property of **this** consumer, not of the value. The moment the
/// same href is written into an artefact — an exported HTML file — it is read by an
/// engine applying RFC 3986 §3.1, where a colon alone makes a scheme, and `javascript:`
/// executes. This comment previously closed on the unqualified claim, and it is the
/// comment a maintainer reads before touching the parser; the register entry that had
/// the lesson right (GTK4Rs/AP-247, *"no handler is registered for this scheme" is not a
/// safety property*) is not what gets read at the moment of the edit.
///
/// So anything bound for serialisation asks `is_exportable_href`, which does NOT
/// consult this function at all. **Do not wire it back in.** The first fix did — it
/// admitted a destination when this parser's stricter twin found no scheme — and that
/// inherited every disagreement between an RFC 3986 parser and the WHATWG one the
/// reader actually runs, which repairs a malformed scheme before parsing it. The export
/// gate asks what a relative reference IS instead. Answering "not a scheme" is not the
/// same question as "safe to serialise", whichever parser answers it (GEP-82, GEP-53).
pub fn scheme_of(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once(':')?;
    // RFC 3986 scheme token: non-empty, first char ALPHA, remainder ALPHA/DIGIT/+/-/.
    let mut chars = scheme.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !first_ok || !rest_ok {
        return None;
    }
    // Accept only a hierarchical `scheme://…` or the bare-colon `mailto:` we launch.
    if rest.starts_with("//") || scheme.eq_ignore_ascii_case("mailto") {
        Some(scheme)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_web_and_mail_schemes() {
        assert!(is_allowed_url("http://example.com"));
        assert!(is_allowed_url("https://example.com/page"));
        assert!(is_allowed_url("mailto:user@example.com"));
        // Case-insensitive per RFC 3986.
        assert!(is_allowed_url("HTTPS://example.com"));
    }

    #[test]
    fn rejects_dangerous_and_schemeless_urls() {
        assert!(!is_allowed_url("file:///etc/passwd"));
        assert!(!is_allowed_url("smb://host/share"));
        assert!(!is_allowed_url("javascript:alert(1)"));
        assert!(!is_allowed_url("/etc/passwd")); // no scheme
        assert!(!is_allowed_url("relative/anchor")); // no scheme
    }

    #[test]
    fn scheme_of_recognizes_urls_but_not_colon_bearing_paths() {
        // Genuine URLs: hierarchical `scheme://…` and the bare-colon `mailto:`.
        assert_eq!(scheme_of("http://example.com"), Some("http"));
        assert_eq!(scheme_of("https://example.com/p"), Some("https"));
        assert_eq!(scheme_of("file:///etc/passwd"), Some("file"));
        assert_eq!(scheme_of("smb://host/share"), Some("smb"));
        assert_eq!(scheme_of("mailto:user@example.com"), Some("mailto"));
        assert_eq!(scheme_of("HTTPS://x"), Some("HTTPS")); // case preserved; caller lowercases

        // Local paths that merely CONTAIN a colon are NOT schemes (GEP-46).
        assert_eq!(scheme_of("C:\\Users\\me\\img.png"), None); // Windows drive letter
        assert_eq!(scheme_of("C:/Users/me/img.png"), None); // ditto, forward slashes
        assert_eq!(scheme_of("assets/notes:v2.png"), None); // colon in a later segment
        assert_eq!(scheme_of("report:draft.md"), None); // colon in the first segment
        assert_eq!(scheme_of("relative/path.md"), None); // no colon at all
        assert_eq!(scheme_of("#section"), None); // bare fragment

        // Dangerous BARE-colon schemes are not recognised as launchable schemes, but
        // that is safe: with no `//` they fall through to (failing) local resolution
        // and are never launched — security is preserved by fall-through.
        assert_eq!(scheme_of("javascript:alert(1)"), None);
        assert_eq!(scheme_of("data:text/html,<script>"), None);

        // A colon-bearing path is therefore treated as a schemeless local reference,
        // not blocked as a "disallowed scheme".
        assert!(!is_allowed_url("report:draft.md"));
        assert!(!is_allowed_url("C:/Users/me/img.png"));
    }

    #[test]
    fn a_clipboard_destination_is_a_web_address_or_a_relative_reference() {
        for kept in [
            "https://example.com/a?b=c",
            "mailto:a@example.com",
            "sibling.md",
            "../img/a%20b.png",
            "#section",
        ] {
            assert_eq!(super::clipboard_destination(kept).as_deref(), Some(kept));
        }
        assert_eq!(
            super::clipboard_destination(" my café.png\n").as_deref(),
            Some("my%20caf%C3%A9.png")
        );
        for dropped in [
            "javascript:alert(1)",
            "\tjavascript:alert(1)",
            "java\nscript:alert(1)",
            "data:image/png;base64,AAAA",
            "file:///etc/passwd",
            "//host/share",
            "C:\\x.png",
            "",
        ] {
            assert_eq!(super::clipboard_destination(dropped), None, "{dropped:?}");
        }
    }

    /// RFC 3986 § 5.4's own examples, but for the two that name a place in the page.
    #[test]
    fn a_relative_reference_resolves_as_the_standard_says() {
        for (href, whole) in [
            ("g:h", "g:h"),
            ("g", "http://a/b/c/g"),
            ("./g", "http://a/b/c/g"),
            ("g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("g#s", "http://a/b/c/g#s"),
            ("g?y#s", "http://a/b/c/g?y#s"),
            (";x", "http://a/b/c/;x"),
            (".", "http://a/b/c/"),
            ("./", "http://a/b/c/"),
            ("..", "http://a/b/"),
            ("../g", "http://a/b/g"),
            ("../..", "http://a/"),
            ("../../../g", "http://a/g"),
            ("/./g", "http://a/g"),
            ("/../g", "http://a/g"),
            ("g..", "http://a/b/c/g.."),
            ("./g/.", "http://a/b/c/g/"),
            ("g/../h", "http://a/b/c/h"),
            ("g?y/../x", "http://a/b/c/g?y/../x"),
            ("", ""),
            ("#s", "#s"),
        ] {
            assert_eq!(resolve("http://a/b/c/d;p?q", href), whole, "{href}");
        }
        assert_eq!(resolve("https://a", "g"), "https://a/g");
        assert_eq!(resolve("https://a?q", "?r"), "https://a/?r");
        assert_eq!(resolve("https://a#f/g", "h"), "https://a/h");
        assert_eq!(resolve("not an address", "h"), "h");
    }

    /// What a browser would repair into a scheme is not mistaken for a path.
    #[test]
    fn resolving_a_dangerous_reference_does_not_make_it_safe() {
        for href in [
            "javascript:alert(1)//#x",
            "\tjava\nscript:x",
            "data:text/html,x",
        ] {
            let whole = resolve("https://a/b", href);
            assert_eq!(clipboard_destination(&whole), None, "{href:?} -> {whole}");
        }
    }
}
