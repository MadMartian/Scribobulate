//! Which section of a reloaded document is which section of the one it replaced, so a
//! reload keeps what the reader opened and closed (TDD 2.26p). Pure; no GTK.
//!
//! A [`FoldKey`] is a source offset, so new text invalidates every one. An edit drops the
//! map for that reason (TDD 2.26l). A reload has both whole texts in hand at one moment,
//! so its sections can be paired and the reader's state re-keyed.
//!
//! **A pairing is made only when nothing else could be meant.** In order:
//!
//! 1. **By title**, under the same enclosing titles. Titles repeat (`Details`), so
//!    sections sharing one are told apart by unchanged content, and those left over are
//!    paired in order only where the same number stands between the same neighbours.
//! 2. **By unchanged content**, for a section whose title was edited in place: it must
//!    stand between the same neighbours, and its content must occur there once.
//!
//! Anything else is unrecognised, and the new text's own `open` attribute applies.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use super::{FoldKey, FoldState};
use crate::renderer::disclosure::{opening_delimiter, scan_document};
use crate::renderer::frontmatter::Show;

/// One foldable section, in document order.
struct Section {
    key: FoldKey,
    open_in_source: bool,
    /// Its title and every enclosing title, interned: equal in both texts when all are.
    title_path: usize,
    /// A digest of its body, nested sections included.
    content: u64,
}

/// Title paths met so far, shared by the two texts. Interned level by level, so a deeply
/// nested document costs one lookup a section and not one copy of the path.
type TitlePaths = HashMap<(Option<usize>, String), usize>;

/// Every section of `md` a reader could have folded. An unclosed one cannot be.
fn sections(md: &str, paths: &mut TitlePaths) -> Vec<Section> {
    let mut found: Vec<Section> = Vec::new();
    let mut bodies: Vec<std::ops::Range<usize>> = Vec::new();
    // Indices of the sections enclosing the one being read, innermost last.
    let mut enclosing: Vec<usize> = Vec::new();
    let mut children: Vec<Vec<usize>> = Vec::new();
    for span in scan_document(md, Show::AsDisclosure) {
        let key = span.fold_key();
        let Some(body) = span.body else { continue };
        let (written, title_end) = title(md, key);
        // A label never closed is not in the delimiter; the pre-scan has its words.
        let title = match span.label {
            Some(label) if written.is_empty() => label,
            _ => written,
        };
        // A body's range opens at the block, tags and all; what the title already says
        // is not content, or retitling a section would change both at once.
        let start = body.start.max(title_end);
        let body = start..body.end.max(start);
        while enclosing
            .last()
            .is_some_and(|&i| key.source_offset() >= bodies[i].end)
        {
            enclosing.pop();
        }
        let parent = enclosing.last().copied();
        let path = (parent.map(|i| found[i].title_path), title);
        let next = paths.len();
        let index = found.len();
        if let Some(i) = parent {
            children[i].push(index);
        }
        found.push(Section {
            key,
            open_in_source: span.open,
            title_path: *paths.entry(path).or_insert(next),
            content: 0,
        });
        bodies.push(body);
        children.push(Vec::new());
        enclosing.push(index);
    }
    // Innermost first, each taking its children's digests instead of their text, so the
    // whole document is read once however deep it nests.
    for i in (0..found.len()).rev() {
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        let mut from = bodies[i].start;
        for &child in &children[i] {
            md.get(from..bodies[child].start).hash(&mut digest);
            found[child].content.hash(&mut digest);
            from = bodies[child].end;
        }
        md.get(from..bodies[i].end).hash(&mut digest);
        found[i].content = digest.finish();
    }
    found
}

/// The section's title as written, and where it ends. Without the `<details>` tag:
/// whether the source says `open` is not part of what a section is called.
fn title(md: &str, key: FoldKey) -> (String, usize) {
    let at = key.source_offset();
    let range = opening_delimiter(md, at).unwrap_or(at..at);
    let delimiter = md.get(range.clone()).unwrap_or_default();
    let title = match delimiter.split_once('>') {
        Some((_tag, rest)) => rest.trim().to_owned(),
        None => delimiter.trim().to_owned(),
    };
    (title, range.end)
}

/// The two texts' sections being paired: indices into each, and the partner found so far
/// for each old one.
struct Pairing<'a> {
    old: &'a [Section],
    new: &'a [Section],
    partner: Vec<Option<usize>>,
}

impl Pairing<'_> {
    /// Pair the sections of `old` and `new` whose content occurs exactly once in each.
    fn by_content(&mut self, old: &[usize], new: &[usize]) {
        let mut seen: HashMap<u64, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for &i in old {
            seen.entry(self.old[i].content).or_default().0.push(i);
        }
        for &i in new {
            seen.entry(self.new[i].content).or_default().1.push(i);
        }
        for (olds, news) in seen.into_values() {
            if let ([o], [n]) = (olds.as_slice(), news.as_slice()) {
                self.partner[*o] = Some(*n);
            }
        }
    }

    /// The unpaired stretches of `old` and `new` between neighbours already paired.
    /// Stops where the pairs change order: past that, "between the same neighbours" has
    /// no meaning.
    fn gaps<'i>(&self, old: &'i [usize], new: &'i [usize]) -> Vec<(&'i [usize], &'i [usize])> {
        let mut gaps = Vec::new();
        let (mut o, mut n) = (0, 0);
        for at in 0..=old.len() {
            let end = match old.get(at) {
                None => new.len(),
                Some(&i) => match self.partner[i] {
                    None => continue,
                    // `new` ascends, being in document order.
                    Some(partner) => match new.binary_search(&partner) {
                        Ok(end) => end,
                        Err(_) => continue,
                    },
                },
            };
            if end < n {
                break;
            }
            gaps.push((&old[o..at], &new[n..end]));
            (o, n) = (at + 1, end + 1);
        }
        gaps
    }
}

/// For each of `old`, the one of `new` it became, if that can be told.
fn pair(old: &[Section], new: &[Section]) -> Vec<Option<usize>> {
    let mut pairing = Pairing {
        old,
        new,
        partner: vec![None; old.len()],
    };

    let mut by_title: HashMap<usize, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (i, section) in old.iter().enumerate() {
        by_title.entry(section.title_path).or_default().0.push(i);
    }
    for (i, section) in new.iter().enumerate() {
        by_title.entry(section.title_path).or_default().1.push(i);
    }
    for (olds, news) in by_title.values() {
        pairing.by_content(olds, news);
        for (o, n) in pairing.gaps(olds, news) {
            if o.len() == n.len() {
                for (&o, &n) in o.iter().zip(n) {
                    pairing.partner[o] = Some(n);
                }
            }
        }
    }

    let olds: Vec<usize> = (0..old.len()).collect();
    let news: Vec<usize> = (0..new.len()).collect();
    for (o, n) in pairing.gaps(&olds, &news) {
        pairing.by_content(o, n);
    }
    pairing.partner
}

impl FoldState {
    /// The reader's state in `before`, re-keyed to `after`, the text that replaced it.
    /// Both are the CLEANED source, the space a [`FoldKey`] is measured in.
    ///
    /// What is carried is what the reader SAW, open or closed, and not that they toggled
    /// it: the new text may state another default for the same section.
    pub(crate) fn carried(&self, before: &str, after: &str) -> FoldState {
        let mut carried = FoldState::default();
        if self.toggled.is_empty() {
            return carried;
        }
        let mut paths = TitlePaths::new();
        let old = sections(before, &mut paths);
        let new = sections(after, &mut paths);
        for (was, partner) in old.iter().zip(pair(&old, &new)) {
            let Some(now) = partner.map(|i| &new[i]) else {
                continue;
            };
            if self.toggled.contains(&was.key) {
                let collapsed = self.is_collapsed(was.key, was.open_in_source);
                carried.set_collapsed(now.key, now.open_in_source, collapsed);
            }
        }
        carried
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(tag: &str, title: &str, body: &str) -> String {
        format!("{tag}\n<summary>{title}</summary>\n\n{body}\n\n</details>\n\n")
    }

    fn closed(title: &str, body: &str) -> String {
        block("<details>", title, body)
    }

    /// Toggle the sections of `before` at `toggled` (document order), reload as `after`,
    /// and report which of `after`'s sections are then open.
    fn open_after(before: &str, toggled: &[usize], after: &str) -> Vec<bool> {
        let mut folds = FoldState::default();
        let spans = scan_document(before, Show::AsDisclosure);
        for &i in toggled {
            folds.toggle(spans[i].fold_key());
        }
        let folds = folds.carried(before, after);
        scan_document(after, Show::AsDisclosure)
            .iter()
            .map(|s| !folds.is_collapsed(s.fold_key(), s.open))
            .collect()
    }

    #[test]
    fn a_section_stays_open_wherever_the_change_is() {
        let (one, two) = (closed("One", "body one"), closed("Two", "body two"));
        let before = format!("Lead.\n\n{one}{two}Tail.\n");
        let two_edited = closed("Two", "body two, changed");
        for (what, after, want) in [
            ("nowhere", before.clone(), vec![false, true]),
            (
                "above",
                format!("Lead, longer.\n\n{one}{two}Tail.\n"),
                vec![false, true],
            ),
            (
                "below",
                format!("Lead.\n\n{one}{two}Tail, longer.\n"),
                vec![false, true],
            ),
            (
                "inside",
                format!("Lead.\n\n{one}{two_edited}Tail.\n"),
                vec![false, true],
            ),
            (
                "a section added before",
                format!("Lead.\n\n{}{one}{two}Tail.\n", closed("New", "fresh")),
                vec![false, false, true],
            ),
            (
                "a section removed before",
                format!("Lead.\n\n{two}Tail.\n"),
                vec![true],
            ),
            (
                "sections swapped",
                format!("Lead.\n\n{two}{one}Tail.\n"),
                vec![true, false],
            ),
        ] {
            assert_eq!(open_after(&before, &[1], &after), want, "changed {what}");
        }
    }

    /// TDD 2.26s: a label never closed is still the title a section is known by.
    #[test]
    fn a_section_whose_label_is_never_closed_is_known_by_that_label() {
        let unclosed = |title: &str, body: &str| {
            format!("<details>\n<summary>{title}\n\n{body}\n\n</details>\n\n")
        };
        let before = unclosed("One", "a") + &unclosed("Two", "b");
        // Swapped, and what is in them rewritten: only the labels say which is which.
        let after = unclosed("Two", "c") + &unclosed("One", "d");
        assert_eq!(open_after(&before, &[0], &after), [false, true]);
    }

    #[test]
    fn a_retitled_section_is_known_by_its_content_and_its_place() {
        let one = closed("One", "body one");
        let before = format!("{one}{}", closed("Two", "body two"));
        let retitled = format!("{one}{}", closed("Second", "body two"));
        assert_eq!(open_after(&before, &[1], &retitled), [false, true]);
        // Title and content both new: nothing says it is the same section.
        let replaced = format!("{one}{}", closed("Second", "other"));
        assert_eq!(open_after(&before, &[1], &replaced), [false, false]);
        // The same placeholder body under another title, on the other side of a section
        // that stayed: one removed and another added, not one renamed.
        let elsewhere = format!("{}{one}", closed("Second", "body two"));
        assert_eq!(open_after(&before, &[1], &elsewhere), [false, false]);
    }

    #[test]
    fn a_nested_section_is_carried_with_its_parent_and_apart_from_it() {
        let nest =
            |outer: &str, body: &str| closed(outer, &format!("intro\n\n{}", closed("Inner", body)));
        let before = nest("Outer", "deep");
        assert_eq!(
            open_after(&before, &[0, 1], &nest("Outer", "deeper")),
            [true, true]
        );
        assert_eq!(
            open_after(&before, &[1], &nest("Outer", "deeper")),
            [false, true]
        );
        // The parent's new title renames the path of everything in it.
        assert_eq!(
            open_after(&before, &[0, 1], &nest("Shell", "deep")),
            [true, true]
        );
        // The same title under two parents names two sections, whatever is put between.
        let before = nest("Linux", "a") + &nest("Windows", "b");
        let after = nest("Linux", "a2") + &nest("macOS", "c") + &nest("Windows", "b2");
        assert_eq!(
            open_after(&before, &[2, 3], &after),
            [false, false, false, false, true, true]
        );
    }

    #[test]
    fn sections_sharing_a_title_are_told_apart_or_left_to_the_source() {
        let log = |bodies: &[&str]| -> String { bodies.iter().map(|b| closed("Log", b)).collect() };
        // Unchanged content names each one.
        assert_eq!(
            open_after(&log(&["a", "b"]), &[1], &log(&["new", "a", "b"])),
            [false, false, true]
        );
        // All changed, none added or removed: their order names them.
        assert_eq!(
            open_after(&log(&["a", "b"]), &[1], &log(&["a2", "b2"])),
            [false, true]
        );
        // One in, one out: the count is the same and the open one is gone. The new one
        // must not take its place.
        assert_eq!(
            open_after(&log(&["a", "b", "c"]), &[2], &log(&["new", "a", "b"])),
            [false, false, false]
        );
        // One added and the open one changed as well: either could be it.
        assert_eq!(
            open_after(&log(&["a", "b"]), &[1], &log(&["x", "y", "z"])),
            [false, false, false]
        );
    }

    #[test]
    fn what_the_reader_saw_is_carried_and_not_the_toggle() {
        let as_open = block("<details open>", "One", "body");
        let as_closed = closed("One", "body");
        // Closed by the reader in a section the source opens.
        assert_eq!(open_after(&as_open, &[0], &as_open), [false]);
        assert_eq!(open_after(&as_open, &[0], &as_closed), [false]);
        // Opened by the reader, and now open in the source as well.
        assert_eq!(open_after(&as_closed, &[0], &as_open), [true]);
        // Never touched: the source's word is the only one.
        assert_eq!(open_after(&as_closed, &[], &as_open), [true]);
        assert_eq!(open_after(&as_open, &[], &as_closed), [false]);
    }

    #[test]
    fn front_matter_and_sections_in_a_container_are_carried_too() {
        let before = "---\ntitle: a\n---\n\n> <details>\n> <summary>Quoted</summary>\n>\n> q\n>\n> </details>\n";
        let after = before.replace("title: a", "title: longer");
        assert_eq!(open_after(before, &[0, 1], &after), [true, true]);
        assert_eq!(open_after(before, &[0], &after), [true, false]);
    }

    #[test]
    fn two_sections_written_as_one_html_block_are_two_sections() {
        let compact = |a: &str| {
            format!("<details><summary>A</summary>{a}</details>\n<details><summary>B</summary>b</details>\n")
        };
        assert_eq!(
            open_after(&compact("a"), &[1], &compact("longer")),
            [false, true]
        );
    }

    #[test]
    fn an_unclosed_section_is_passed_over() {
        let before = "<details>\n<summary>One</summary>\n\nbody\n";
        assert_eq!(open_after(before, &[0], before), [false]);
    }

    /// Every section of a deeply nested document keeps its state. The cost bound (digests
    /// built from each other, paths interned) is not measured here.
    #[test]
    fn deep_nesting_is_carried() {
        const DEPTH: usize = 200;
        let doc = "<details>\n\n".repeat(DEPTH) + "core\n\n" + &"</details>\n\n".repeat(DEPTH);
        let all: Vec<usize> = (0..DEPTH).collect();
        assert_eq!(
            open_after(&doc, &all, &format!("Lead.\n\n{doc}")),
            vec![true; DEPTH]
        );
    }
}
