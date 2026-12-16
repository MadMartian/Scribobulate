//! `HTML Format`, the Windows clipboard's HTML: UTF-8 behind a header of byte offsets.
//!
//! GDK registers the format and passes its bytes through both ways untouched, so the
//! header is this application's to write and to read. Built on every platform, so that
//! the one that needs it is not the only one that tests it.

/// The offsets are written at a fixed width, so that the header's own length is known
/// before they are.
const DIGITS: usize = 10;

const OPEN: &str = "<html><body>\r\n<!--StartFragment-->";
const CLOSE: &str = "<!--EndFragment-->\r\n</body></html>";

/// `fragment` as `HTML Format`.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "Windows' own flavour")
)]
pub(crate) fn encode(fragment: &str) -> String {
    let header = |html: usize, start: usize, end: usize, whole: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{html:0DIGITS$}\r\nEndHTML:{whole:0DIGITS$}\r\n\
             StartFragment:{start:0DIGITS$}\r\nEndFragment:{end:0DIGITS$}\r\n"
        )
    };
    let html = header(0, 0, 0, 0).len();
    let start = html + OPEN.len();
    let end = start + fragment.len();
    let whole = end + CLOSE.len();
    header(html, start, end, whole) + OPEN + fragment + CLOSE
}

/// The HTML in `bytes`, or `None` when the header does not describe them.
///
/// The whole document where the header gives one, and not the fragment alone: a
/// spreadsheet marks its fragment inside the `<table>`, so the fragment is rows of nothing.
/// What surrounds a fragment is, by the format's own definition, only the elements that
/// enclose it.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "Windows' own flavour")
)]
pub(crate) fn decode(bytes: &[u8]) -> Option<&[u8]> {
    let header_end = bytes.iter().position(|b| *b == b'<')?;
    let header = std::str::from_utf8(&bytes[..header_end]).ok()?;
    // An offset that is absent is written as -1, which does not parse.
    let offset = |name: &str| -> Option<usize> {
        header
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|value| value.trim().parse().ok())
    };
    let between = |start: &str, end: &str| bytes.get(offset(start)?..offset(end)?);
    between("StartHTML", "EndHTML")
        .filter(|html| !html.is_empty())
        .or_else(|| between("StartFragment", "EndFragment"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice<'a>(whole: &'a str, start: &str, end: &str) -> &'a str {
        let at = |name: &str| -> usize {
            let value = whole.split(&format!("{name}:")).nth(1).expect(name);
            value[..DIGITS].parse().expect(name)
        };
        &whole[at(start)..at(end)]
    }

    #[test]
    fn the_offsets_name_what_they_say_in_bytes() {
        let whole = encode("<b>é</b>");
        assert_eq!(slice(&whole, "StartFragment", "EndFragment"), "<b>é</b>");
        let html = slice(&whole, "StartHTML", "EndHTML");
        assert!(
            html.starts_with("<html>") && html.ends_with("</html>"),
            "{html}"
        );
        assert_eq!(decode(whole.as_bytes()), Some(html.as_bytes()));
    }

    #[test]
    fn a_fragment_marked_inside_its_table_is_read_with_the_table() {
        let html = "<html><body><table><!--StartFragment--><tr><td>a</td></tr>\
                    <!--EndFragment--></table></body></html>";
        let header = |h: usize, f: usize, g: usize, e: usize| {
            format!("Version:1.0\r\nStartHTML:{h:09}\r\nEndHTML:{e:09}\r\nStartFragment:{f:09}\r\nEndFragment:{g:09}\r\n")
        };
        let base = header(0, 0, 0, 0).len();
        let at = |s: &str| base + html.find(s).expect(s);
        let whole = header(base, at("<tr>"), at("<!--End"), base + html.len()) + html + "\0";
        assert_eq!(decode(whole.as_bytes()), Some(html.as_bytes()));
    }

    #[test]
    fn no_document_offsets_falls_back_to_the_fragment_and_nonsense_to_nothing() {
        let body = "<b>a</b>";
        let header = "Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:0077\r\nEndFragment:0085\r\n";
        assert_eq!(header.len(), 77);
        let whole = header.to_owned() + body;
        assert_eq!(decode(whole.as_bytes()), Some(body.as_bytes()));
        for bad in [
            "",
            "no header",
            "<b>a</b>",
            "StartHTML:5\r\nEndHTML:99999\r\n<b>",
            "StartHTML:9\r\nEndHTML:2\r\n<b>",
        ] {
            assert_eq!(decode(bad.as_bytes()), None, "{bad:?}");
        }
    }
}
