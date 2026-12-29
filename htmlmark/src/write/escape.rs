//! What has to be escaped for text to be read back as itself.

/// The length of the longest run of `c` in `text`.
use crate::work::charge;

pub(super) fn longest_run(text: &str, c: char) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for at in text.chars() {
        run = if at == c { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// Text inside raw HTML, on one line: a blank line would end the HTML and begin Markdown
/// in the middle of it. A brace is written as a reference too, so that an annotation
/// opener in it is not one.
pub(super) fn html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '{' => out.push_str("&#123;"),
            '\n' | '\r' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

/// Append `text` to `out` so that it reads as itself wherever it stands in a line. What
/// matters only at the start of one is [`line_start`]'s.
pub(super) fn text(text: &str, out: &mut String) {
    charge(text.len());
    let mut previous = out.chars().next_back();
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        let next = rest.clone().next();
        if needs_escape(previous, c, next, rest.as_str()) {
            out.push('\\');
        }
        // A line break in the model's text is a space: breaks are their own inline.
        out.push(if c == '\n' || c == '\r' { ' ' } else { c });
        previous = Some(c);
    }
}

fn needs_escape(previous: Option<char>, c: char, next: Option<char>, after: &str) -> bool {
    let within_word = |p: Option<char>| p.is_some_and(char::is_alphanumeric);
    match c {
        '\\' | '`' | '*' | '[' | ']' | '<' => true,
        // `snake_case` is a word, and reads as one.
        '_' => !(within_word(previous) && within_word(next)),
        // This application's own tight constructs, and the annotation openers: `{++`,
        // `{--`, `{~~`, `{==` and `{>>` are all broken by escaping the character after
        // the brace.
        '~' | '^' => true,
        '=' => previous == Some('=') || previous == Some('{') || next == Some('='),
        '+' | '>' => previous == Some('{'),
        // A pair is also read as a dash.
        '-' => previous == Some('-') || previous == Some('{'),
        '&' => starts_reference(after),
        _ => false,
    }
}

/// Whether what follows an `&` makes it a character reference.
fn starts_reference(after: &str) -> bool {
    let name = after.split(|c: char| !c.is_ascii_alphanumeric() && c != '#');
    let len = name.map(str::len).next().unwrap_or_default();
    len > 0 && after[len..].starts_with(';')
}

/// Escape what opens a block at the start of a line. `line` is already written by
/// [`text`]; `continues` says a line of the same paragraph stands above it, which lets a
/// few more characters mean something.
pub(super) fn line_start(line: &str, continues: bool) -> String {
    charge(line.len());
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let after_digits = &line[digits..];
    let ends_marker = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\n']);
    if digits > 0 && after_digits.starts_with(['.', ')']) && ends_marker(&after_digits[1..]) {
        return format!("{}\\{after_digits}", &line[..digits]);
    }
    let opens = match line.chars().next() {
        Some('#') => {
            let rest = line.trim_start_matches('#');
            ends_marker(rest)
        }
        Some('>') => true,
        Some('-' | '+') => ends_marker(&line[1..]),
        // Under a line of text these could underline it, or make it a table's header.
        Some('=') => continues && line.trim_end().bytes().all(|b| b == b'='),
        Some(':' | '|') => continues,
        _ => false,
    };
    if opens {
        format!("\\{line}")
    } else {
        line.to_owned()
    }
}

/// Escape what a heading reads at the end of its line: closing `#`s and an attribute
/// block.
pub(super) fn heading_end(line: &str) -> String {
    let trimmed = line.trim_end();
    if trimmed.ends_with('#') || trimmed.ends_with('}') {
        let (head, last) = trimmed.split_at(trimmed.len() - 1);
        return format!("{head}\\{last}");
    }
    trimmed.to_owned()
}

/// A link or image destination. Written bare when it can be; whitespace, control
/// characters and angle brackets are percent-encoded because nothing else carries them.
pub(super) fn destination(destination: &str) -> String {
    let mut out = String::with_capacity(destination.len());
    let balanced = parens_balanced(destination);
    let mut rest = destination.chars();
    while let Some(c) = rest.next() {
        match c {
            c if c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '\\' | '{') => {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
            '(' | ')' if !balanced => {
                out.push('\\');
                out.push(c);
            }
            '&' if starts_reference(rest.as_str()) => out.push_str("\\&"),
            _ => out.push(c),
        }
    }
    out
}

/// A link or image title, quotes included.
pub(super) fn title(title: &str) -> String {
    let mut out = String::from("\"");
    let mut previous = None;
    let mut rest = title.chars();
    while let Some(c) = rest.next() {
        let opens_annotation = previous == Some('{') && matches!(c, '+' | '-' | '~' | '=' | '>');
        if matches!(c, '"' | '\\')
            || opens_annotation
            || (c == '&' && starts_reference(rest.as_str()))
        {
            out.push('\\');
        }
        out.push(if c.is_whitespace() { ' ' } else { c });
        previous = Some(c);
    }
    out.push('"');
    out
}

/// The parentheses in `s` nest and close in order — the condition under which a bare
/// destination may contain them.
///
/// **Every parenthesis counts, a backslash before one included.** `s` is a VALUE, which
/// has no escapes; the writer then doubles a backslash before punctuation, so `x\).png`
/// is emitted as `x\\).png`, where the `)` is bare. Treating the value's backslash as an
/// escape here passed exactly that destination as balanced.
pub fn parens_balanced(s: &str) -> bool {
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            _ => {}
        }
    }
    depth == 0
}
