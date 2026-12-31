//! Cutting what arrives on a connection into lines, holding no more than one message of
//! one that has no end.

use super::MAX_MESSAGE_BYTES;

/// A line that is no message: too long, or not text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unreadable;

/// What has arrived and is not yet a whole line.
#[derive(Debug, Default)]
pub(crate) struct Lines {
    held: Vec<u8>,
    /// The rest of a line already refused for its length is being thrown away.
    skipping: bool,
}

impl Lines {
    /// Add what was read. Give a bounded amount, and take every line before the next.
    pub(crate) fn push(&mut self, read: &[u8]) {
        self.held.extend_from_slice(read);
    }

    /// The next whole line, newline included, or `None` until more arrives. A line too
    /// long is refused once, however much of it there is.
    pub(crate) fn next(&mut self) -> Option<Result<String, Unreadable>> {
        loop {
            let Some(end) = self.held.iter().position(|byte| *byte == b'\n') else {
                if self.held.len() < MAX_MESSAGE_BYTES {
                    return None;
                }
                self.held.clear();
                return (!std::mem::replace(&mut self.skipping, true)).then_some(Err(Unreadable));
            };
            let line: Vec<u8> = self.held.drain(..=end).collect();
            if std::mem::take(&mut self.skipping) {
                continue;
            }
            if line.len() > MAX_MESSAGE_BYTES {
                return Some(Err(Unreadable));
            }
            return Some(String::from_utf8(line).map_err(|_| Unreadable));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(lines: &mut Lines) -> Vec<Result<String, Unreadable>> {
        std::iter::from_fn(|| lines.next()).collect()
    }

    /// Mutations: a part line given out; the rest of a read thrown away.
    #[test]
    fn lines_are_whole_however_they_arrive() {
        let mut lines = Lines::default();
        lines.push(b"one\ntw");
        assert_eq!(all(&mut lines), [Ok("one\n".into())]);
        lines.push(b"o\nthree\n");
        assert_eq!(all(&mut lines), [Ok("two\n".into()), Ok("three\n".into())]);
    }

    /// Mutations: the limit off by one; the tail of a long line read as a line of its
    /// own; a long line refused more than once; the line after it lost.
    #[test]
    fn a_line_too_long_is_refused_once_and_the_next_is_read() {
        let longest = format!("{}\n", "x".repeat(MAX_MESSAGE_BYTES - 1));
        let mut lines = Lines::default();
        lines.push(longest.as_bytes());
        assert_eq!(all(&mut lines), [Ok(longest.clone())]);
        lines.push(format!("x{longest}").as_bytes());
        assert_eq!(all(&mut lines), [Err(Unreadable)]);

        let mut refused = 0;
        for _ in 0..8 {
            lines.push(&[b'y'; MAX_MESSAGE_BYTES]);
            refused += all(&mut lines).len();
            assert!(lines.held.len() < MAX_MESSAGE_BYTES);
        }
        lines.push(b"tail\nafter\n");
        assert_eq!(refused, 1);
        assert_eq!(all(&mut lines), [Ok("after\n".into())]);
    }

    #[test]
    fn what_is_not_text_is_refused() {
        let mut lines = Lines::default();
        lines.push(b"\xff\xfe\nfine\n");
        assert_eq!(all(&mut lines), [Err(Unreadable), Ok("fine\n".into())]);
    }
}
