//! Character references in text and attribute values.

use pulldown_cmark::{Event, Parser};
use std::borrow::Cow;

/// The longest reference looked for, `&` and `;` included. HTML's longest name is
/// `&CounterClockwiseContourIntegral;`, so anything longer is an ampersand in prose.
const MAX_REFERENCE_LEN: usize = 34;

/// `text` with its character references replaced by the characters they name. Anything
/// that is not a complete reference is left as it is.
pub(super) fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        match reference(rest) {
            Some((decoded, len)) => {
                out.push_str(&decoded);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The characters the reference at the start of `at` names, and its length.
fn reference(at: &str) -> Option<(Cow<'static, str>, usize)> {
    let len = at
        .bytes()
        .take(MAX_REFERENCE_LEN)
        .position(|b| b == b';')
        .map(|semicolon| semicolon + 1)?;
    let whole = &at[..len];
    let body = &whole[1..len - 1];
    if !body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#') {
        return None;
    }
    let known = match body {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "nbsp" | "#160" => "\u{a0}",
        _ if body.starts_with('#') => {
            return numeric(&body[1..]).map(|c| (Cow::Owned(c.to_string()), len));
        }
        _ => return looked_up(whole).map(|decoded| (Cow::Owned(decoded), len)),
    };
    Some((Cow::Borrowed(known), len))
}

/// The character a numeric reference names, from what follows its `#`.
fn numeric(digits: &str) -> Option<char> {
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => digits.parse(),
    };
    // Zero and what is not a character are shown as one that could not be.
    let shown = |code| char::from_u32(code).filter(|c| *c != '\0');
    Some(shown(code.ok()?).unwrap_or(char::REPLACEMENT_CHARACTER))
}

/// CommonMark uses HTML's own table of references, and the Markdown parser already
/// carries it, so it is asked rather than copied.
fn looked_up(whole: &str) -> Option<String> {
    let mut decoded = String::new();
    for event in Parser::new(whole) {
        if let Event::Text(t) = event {
            decoded.push_str(&t);
        }
    }
    (decoded != whole && !decoded.is_empty()).then_some(decoded)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn references_become_their_characters_and_other_ampersands_stay() {
        assert_eq!(decode("a &amp; b &lt;c&gt; &quot;"), "a & b <c> \"");
        assert_eq!(decode("&eacute;&#233;&#xE9;&hellip;&apos;"), "ééé…'");
        assert_eq!(decode("AT&T; R&D &nosuch; &"), "AT&T; R&D &nosuch; &");
        assert_eq!(decode("&amp;lt;"), "&lt;", "decoded once, not twice");
        assert_eq!(decode("&é; x"), "&é; x", "a boundary inside a character");
    }

    #[test]
    fn numeric_references_are_read_in_both_bases() {
        assert_eq!(decode("&#65;&#x42;&#X43;&#8212;"), "ABC\u{2014}");
        assert_eq!(decode("&#0;&#xD800;"), "\u{fffd}\u{fffd}");
        assert_eq!(decode("&#;&#x;&#6a;"), "&#;&#x;&#6a;");
    }
}
