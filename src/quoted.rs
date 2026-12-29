//! Text from outside made safe to repeat, in a log line or a notice.
//!
//! What a server, a document or a file says can hold a line break that forges a log line,
//! a bidirectional override that reorders what a reader sees, or a megabyte of anything.
//! [`escaped`] answers the first two and [`within`] all three. The result is plain text:
//! show it as that, never as Pango markup.

/// How much of an address or an error from outside a log line repeats, in characters.
pub(crate) const LOGGED_CHARS: usize = 300;

/// `text` as a log line may repeat it.
pub(crate) fn logged(text: &str) -> String {
    within(text, LOGGED_CHARS)
}

/// The first `most` characters of `text`, [`escaped`], and "…" where that is not all.
pub(crate) fn within(text: &str, most: usize) -> String {
    let mut out = String::new();
    for (n, c) in text.chars().enumerate() {
        if n == most {
            out.push('…');
            break;
        }
        push_escaped(&mut out, c);
    }
    out
}

/// `text` with every control character, line break and bidirectional mark escaped, and
/// nothing cut.
pub(crate) fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        push_escaped(&mut out, c);
    }
    out
}

fn push_escaped(out: &mut String, c: char) {
    let bidi = matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    );
    if c.is_control() || bidi {
        out.extend(c.escape_unicode());
    } else {
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_repeated_is_one_short_readable_line() {
        assert_eq!(logged("a plain ü line"), "a plain ü line");
        assert_eq!(
            logged("a\r\nb\u{85}\u{1b}[2J"),
            "a\\u{d}\\u{a}b\\u{85}\\u{1b}[2J"
        );
        assert_eq!(logged("a\u{202E}b\u{2028}"), "a\\u{202e}b\\u{2028}");
        assert_eq!(within("abc", 3), "abc", "exactly the most is all of it");
        assert_eq!(within("abcd", 3), "abc…");
        let long = "\u{202E}".repeat(1 << 16);
        assert_eq!(logged(&long).matches('\\').count(), LOGGED_CHARS);
    }
}
