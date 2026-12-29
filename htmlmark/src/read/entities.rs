//! Character references in text and attribute values.

use crate::work::charge;
use pulldown_cmark::{Event, Parser};
use std::borrow::Cow;
use std::collections::HashMap;

/// The longest reference looked for, `&` and `;` included. HTML's longest name is
/// `&CounterClockwiseContourIntegral;`, so anything longer is an ampersand in prose.
const MAX_REFERENCE_LEN: usize = 34;

/// Reads character references, remembering the named ones a page has used: each is found by
/// running a parser, and a page may hold a million.
#[derive(Debug, Default)]
pub(super) struct References {
    /// What each name between `&` and `;` stands for, or that it stands for nothing.
    named: HashMap<String, Option<String>>,
}

impl References {
    /// `text` with its character references replaced by the characters they name. Anything
    /// that is not a complete reference is left as it is.
    pub(super) fn decode<'t>(&mut self, text: &'t str) -> Cow<'t, str> {
        if !text.contains('&') {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(amp) = rest.find('&') {
            charge(amp + 1);
            out.push_str(&rest[..amp]);
            rest = &rest[amp..];
            let len = self.reference(rest, &mut out).unwrap_or_else(|| {
                out.push('&');
                1
            });
            rest = &rest[len..];
        }
        charge(rest.len());
        out.push_str(rest);
        Cow::Owned(out)
    }

    /// Add what the reference at the start of `at` names to `out`, and say how long the
    /// reference is.
    fn reference(&mut self, at: &str, out: &mut String) -> Option<usize> {
        let window = &at.as_bytes()[..at.len().min(MAX_REFERENCE_LEN)];
        let semicolon = window.iter().position(|b| *b == b';');
        charge(semicolon.unwrap_or(window.len()));
        let semicolon = semicolon?;
        let body = &at[1..semicolon];
        let digits = body.strip_prefix('#');
        let name = digits.unwrap_or(body);
        if !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        if let Some(digits) = digits {
            out.push(numeric(digits)?);
            return Some(semicolon + 1);
        }
        if !self.named.contains_key(body) {
            let found = looked_up(&at[..=semicolon]);
            self.named.insert(body.to_owned(), found);
        }
        out.push_str(self.named.get(body)?.as_deref()?);
        Some(semicolon + 1)
    }
}

/// What the numbers from 0x80 mean: HTML reads them as Windows' Latin encoding, which is
/// what the mail and word processors that write them mean. `\0` where that has no
/// character.
const FROM_0X80: [char; 32] = [
    '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘',
    '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
];

/// The character a numeric reference names, from what follows its `#`.
fn numeric(digits: &str) -> Option<char> {
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => digits.parse(),
    };
    // Zero and what is not a character are shown as one that could not be.
    let code = code.ok()?;
    let windows = code
        .checked_sub(0x80)
        .and_then(|at| FROM_0X80.get(at as usize));
    let shown = windows.copied().or_else(|| char::from_u32(code));
    let shown = shown.filter(|c| *c != '\0');
    Some(shown.unwrap_or(char::REPLACEMENT_CHARACTER))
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
    use super::References;

    fn decode(text: &str) -> String {
        References::default().decode(text).into_owned()
    }

    #[test]
    fn references_become_their_characters_and_other_ampersands_stay() {
        assert_eq!(decode("a &amp; b &lt;c&gt; &quot;"), "a & b <c> \"");
        assert_eq!(decode("&eacute;&#233;&#xE9;&hellip;&apos;"), "ééé…'");
        assert_eq!(decode("AT&T; R&D &nosuch; &"), "AT&T; R&D &nosuch; &");
        assert_eq!(decode("&amp;lt;"), "&lt;", "decoded once, not twice");
        assert_eq!(decode("&é; x"), "&é; x", "a boundary inside a character");
    }

    #[test]
    fn a_number_windows_wrote_is_the_character_it_meant() {
        assert_eq!(
            decode("don&#146;t &#150; &#x80;"),
            "don\u{2019}t \u{2013} \u{20ac}"
        );
        assert_eq!(decode("&#129;&#160;"), "\u{fffd}\u{a0}");
    }

    #[test]
    fn numeric_references_are_read_in_both_bases() {
        assert_eq!(decode("&#65;&#x42;&#X43;&#8212;"), "ABC\u{2014}");
        assert_eq!(decode("&#0;&#xD800;"), "\u{fffd}\u{fffd}");
        assert_eq!(decode("&#;&#x;&#6a;&#+65;"), "&#;&#x;&#6a;&#+65;");
    }
}
