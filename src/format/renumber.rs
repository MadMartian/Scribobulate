//! Keeping a numbered list numbered when items join or leave it. Pure and GTK-free: Enter,
//! every deletion, both indent commands and every paste ask [`renumbered`] what else their
//! edit changes.
//!
//! ## The rules
//!
//! * **A list that gained or lost an item is numbered in sequence**, whole, from the number
//!   it started at. When its first item goes, the next one takes that number. Lists that
//!   become one count on from the first of them.
//! * **A list that becomes two keeps its numbers**, unless an item of it went in the same
//!   edit. Then each part starts from the number the list did.
//! * **Any other list stays as written**: one the edit only came near, one nested under an
//!   item that changed, and one that arrived whole in a paste.
//! * **Nesting survives.** When a number changes width, the lines under its item move with
//!   its content column (List-structure CAM row 1).
//!
//! ## Which items are in which list
//!
//! The Markdown parser is asked, over the text before the edit and the text after it, so
//! that a delimiter, a quotation, a loose list, a code block and an escaped marker
//! (`1\. text`) mean here what they mean in the preview. What stands before the edit and
//! what stands after it is the same text in both, so an item there is recognised by its
//! distance from the start or from the end.
//!
//! The caller passes the lists around the edit, not the document ([`outside_lists`]
//! finds where they end), and must itself know whether that passage is inside a code block.

use super::indent::{Line, TAB_STOP};
use super::quote::quote_prefix_len;
use pulldown_cmark::{Event, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

/// The longest number CommonMark reads as a list marker has nine digits.
const MAX_NUMBER: u64 = 999_999_999;

/// Text to replace, in char offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Splice {
    pub(crate) at: Range<usize>,
    pub(crate) with: String,
}

impl Splice {
    /// How many characters longer it leaves the text.
    pub(crate) fn growth(&self) -> isize {
        self.with.chars().count() as isize - self.at.len() as isize
    }
}

/// An edit to a passage: replace the chars `at` with `with`.
#[derive(Clone, Debug)]
pub(crate) struct Change<'a> {
    pub(crate) at: Range<usize>,
    pub(crate) with: &'a str,
    /// `with` opens one new item, straight after the item the edit is in.
    pub(crate) adds_item: bool,
}

/// A line that earlier deletions took apart, an item or what parted two lists, and that is
/// still there without its marker or its text. When the line goes too, so did what it was,
/// although by then nothing in the text says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TakenApart {
    /// The line, counted from the start of the passage or document it is held against.
    pub(crate) line: usize,
    /// The line as it was, as far as it says what it was.
    pub(crate) was: String,
}

/// What an edit comes to once the lists around it are counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Renumbered {
    /// The edit's own text. Only a new item's number differs from what was asked for.
    pub(crate) with: String,
    /// The changes to make as well, in order, in offsets of the text once `with` is in it.
    pub(crate) splices: Vec<Splice>,
}

/// Where the character at `at` stands once `splices` are made.
pub(crate) fn moved(splices: &[Splice], at: usize) -> usize {
    let before = splices.iter().take_while(|s| s.at.start < at);
    before.fold(at, |now, s| {
        // Inside what is replaced: no further than the end of what replaces it.
        let into = (at - s.at.start).min(s.with.chars().count());
        if at < s.at.end {
            now - (at - s.at.start) + into
        } else {
            now.saturating_add_signed(s.growth())
        }
    })
}

/// [`moved`] for many places, in order.
pub(crate) fn all_moved(splices: &[Splice], places: &[usize]) -> Vec<usize> {
    let mut before = splices.iter().peekable();
    let mut growth = 0;
    (places.iter())
        .map(|&at| {
            while let Some(done) = before.next_if(|s| s.at.end <= at) {
                growth += done.growth();
            }
            at.saturating_add_signed(growth)
        })
        .collect()
}

/// A list item, in byte offsets of the text it was read from.
struct Item {
    /// From its marker, not from what indents it, to its end.
    range: Range<usize>,
    /// Which list it is in.
    list: usize,
    /// Whether that list is numbered.
    numbered: bool,
    /// How many lists it is in, one inside the other.
    depth: usize,
}

/// A code block, in byte offsets of the text it was read from.
struct Code {
    range: Range<usize>,
    fenced: bool,
    /// How much is written in it. What indents it is not, but for what goes further.
    len: usize,
}

/// What the parser makes of a passage.
struct Reading {
    /// In order.
    items: Vec<Item>,
    /// The code blocks, in order.
    code: Vec<Code>,
    /// Every block, span and piece of text in it, but no number of a list. Two passages
    /// with the same shape are the same document with other numbers.
    shape: String,
}

impl Reading {
    fn of(text: &str) -> Self {
        let (mut items, mut code) = (Vec::new(), Vec::new());
        let mut shape = String::with_capacity(text.len());
        // Per open list: whether it is numbered, and which it is.
        let mut open: Vec<(bool, usize)> = Vec::new();
        let mut lists = 0;
        let mut in_code = false;
        let parsed = crate::renderer::NormalizedMd::new(text);
        for (event, range) in parsed.parse().into_offset_iter() {
            // dispatch-selector: only lists, their items and code are told apart.
            match &event {
                Event::Start(Tag::List(first)) => {
                    open.push((first.is_some(), lists));
                    lists += 1;
                    shape.push_str(if first.is_some() { "\0(1" } else { "\0(-" });
                }
                Event::Start(Tag::Item) => {
                    if let Some(&(numbered, list)) = open.last() {
                        let above = items.last().map(|last: &Item| last.range.start);
                        let start = marker_from(text, range.start, above, numbered);
                        items.push(Item {
                            range: start..range.end,
                            list,
                            numbered,
                            depth: open.len(),
                        });
                    }
                    shape.push_str("\0*");
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    in_code = true;
                    code.push(Code {
                        range,
                        fenced: kind.is_fenced(),
                        len: 0,
                    });
                    let _ = write!(shape, "\0{kind:?}");
                }
                Event::Text(words) => {
                    if let Some(block) = code.last_mut().filter(|_| in_code) {
                        block.len += words.len();
                    }
                    shape.push_str(words);
                }
                Event::SoftBreak => shape.push('\n'),
                Event::End(end) => {
                    if matches!(end, TagEnd::List(_)) {
                        open.pop();
                    }
                    in_code &= !matches!(end, TagEnd::CodeBlock);
                    shape.push_str("\0)");
                }
                other => {
                    let _ = write!(shape, "\0{other:?}");
                }
            }
        }
        Self { items, code, shape }
    }
}

/// Where the marker of the item that the parser says starts at `start` is: after `above`,
/// the marker of the item before it.
///
/// The parser takes what indents a marker, at most three columns, off its position in
/// bytes. A tab is more columns than bytes, so that may be too much, and the start it gives
/// be on the line above.
fn marker_from(text: &str, start: usize, above: Option<usize>, numbered: bool) -> usize {
    let below = above.map_or(0, |above| above + 1);
    let found = (start.max(below)..=start + 3).find(|&at| {
        let Some(marker) = text.get(at..) else {
            return false;
        };
        let digits = digits_at(marker);
        let is_marker = match numbered {
            true => digits > 0 && marker[digits..].starts_with(['.', ')']),
            false => marker.starts_with(['-', '*', '+']),
        };
        // Other markers are all that may stand before one. What stands before the item
        // above has been looked at: a line may hold thousands.
        let before = &text.as_bytes()[above.unwrap_or(0)..at];
        let line = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |n| n + 1);
        is_marker && (before[line..].iter()).all(|b| b" \t>-*+.)0123456789".contains(b))
    });
    found.unwrap_or_else(|| {
        (start..text.len())
            .find(|&at| text.is_char_boundary(at))
            .unwrap_or(text.len())
    })
}

/// How many digits `text` starts with.
fn digits_at(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

/// The number `text` starts with.
fn number_at(text: &str) -> Option<u64> {
    text[..digits_at(text)].parse().ok()
}

/// `with` from [`Change`] with its new item numbered as the item before it.
///
/// What was nested under that item is under the new one now, and is nested in it only at
/// the width it was written for. The number it takes is then a respelling like any other.
fn at_the_neighbours_number(with: &str) -> Option<String> {
    let at = with.find(|c: char| !(c.is_whitespace() || c == '>'))?;
    let neighbour = number_at(&with[at..])?.checked_sub(1)?;
    let rest = &with[at + digits_at(&with[at..])..];
    Some(format!("{}{neighbour}{rest}", &with[..at]))
}

/// Where the number of the item that `line` may open starts, and how many digits it has.
fn number_of(line: &str) -> Option<(usize, usize)> {
    let quote = quote_prefix_len(line);
    let at = line.len() - line[quote..].trim_start_matches([' ', '\t']).len();
    let digits = digits_at(&line[at..]);
    let mut after = line[at + digits..].chars();
    let opens = digits > 0
        && matches!(after.next(), Some('.' | ')'))
        && matches!(after.next(), None | Some(' ' | '\t' | '\r' | '\n'));
    opens.then_some((at, digits))
}

/// `text` with every number that may open an item read as `1`, at its width.
#[cfg(test)]
fn opening_at_one(text: &str) -> String {
    opening_at_one_on(text, |_| true)
}

/// `text` with the numbers that may open an item read as `1`, at their width, on the lines
/// that `on` picks, by their place in it.
///
/// A list that starts at any other number is no list straight under a paragraph: the second
/// item of a nested list, say, once the first is gone, or an item pasted there.
fn opening_at_one_on(text: &str, on: impl Fn(usize) -> bool) -> String {
    text.split('\n')
        .enumerate()
        .map(|(i, raw)| {
            let Some((at, digits)) = number_of(raw).filter(|_| on(i)) else {
                return Cow::Borrowed(raw);
            };
            // Not by a format's width: that has a limit, and passing it is a panic.
            let zeros = "0".repeat(digits - 1);
            Cow::Owned(format!("{}{zeros}1{}", &raw[..at], &raw[at + digits..]))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` with the line `apart` is about as it was.
fn put_together(text: &str, apart: &TakenApart) -> String {
    text.split('\n')
        .enumerate()
        .map(|(i, line)| match i == apart.line {
            true => Cow::Borrowed(apart.was.as_str()),
            false => Cow::Borrowed(line),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Byte offset of char `at` of `text`, or its end.
fn byte_of(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(b, _)| b)
}

/// What `change` to the passage `text` comes to with its lists counted. See the module docs.
pub(crate) fn renumbered(
    text: &str,
    change: &Change<'_>,
    apart: Option<&TakenApart>,
) -> Renumbered {
    let neighbours = at_the_neighbours_number(change.with).filter(|_| change.adds_item);
    let is_new = neighbours.is_some();
    let with = neighbours.as_deref().unwrap_or(change.with);
    let mut done = counted(text, change, apart, with, is_new);
    if is_new && done.as_ref().is_none_or(|(_, displaced)| *displaced > 0) {
        // With a wide space after the neighbour's marker, what follows may be at its level
        // beside the new item's own number, and not beside the neighbour's.
        let instead = counted(text, change, apart, change.with, true);
        let cost = |done: &Option<(_, usize)>| done.as_ref().map(|(_, displaced)| *displaced);
        // One that could not be counted without changing the tree is no reason to take
        // another that does.
        if cost(&instead).is_some_and(|cost_of_it| cost_of_it < cost(&done).unwrap_or(1)) {
            done = instead;
        }
    }
    done.map_or_else(
        || Renumbered {
            with: change.with.to_string(),
            splices: Vec::new(),
        },
        |(done, _)| done,
    )
}

/// [`renumbered`] with `with` put in for the edit's own text, and how many items it takes
/// away, moves to another level or makes of what was none, and code it indents otherwise. `new_item` is whether `with` opens one. `None` when the lists cannot be
/// counted without changing anything else.
fn counted(
    text: &str,
    change: &Change<'_>,
    apart: Option<&TakenApart>,
    with: &str,
    new_item: bool,
) -> Option<(Renumbered, usize)> {
    let edit = byte_of(text, change.at.start)..byte_of(text, change.at.end);
    let was = match apart {
        Some(apart) => Cow::Owned(put_together(text, apart)),
        None => Cow::Borrowed(text),
    };
    let now = format!("{}{with}{}", &text[..edit.start], &text[edit.end..]);
    let Reading {
        items: old,
        code: old_code,
        ..
    } = Reading::of(&was);
    // On a line that opens no item, Enter only goes on with what looks like one: a new
    // item could be none but the first of a list below, which is not the line's own.
    let line = text[..edit.start].rfind('\n').map_or(0, |n| n + 1);
    let opens = |item: &Item| (line..edit.start).contains(&item.range.start);
    if change.adds_item && !old.iter().any(opens) {
        return None;
    }

    // The text after the edit as the parser is asked about it. What stood before the edit
    // reads as it did. A new item has something in it, since an empty one would not keep an
    // unindented line under it.
    let probed = edit.start + with.len();
    let probe = if change.adds_item { "x" } else { "" };
    let plain = format!("{}{probe}{}", &now[..probed], &now[probed..]);
    // Where a number has to be read as `1`, by line from the one the edit starts on: a line
    // of the new text, or one that opened an item, and opens none at the number it has.
    // Anywhere else the number is read as written, as the preview will read it: a line of
    // text would be an item at `1`, and a tab may be read otherwise for it.
    let lines_of_new = with.matches('\n').count();
    let past_new = lines_of_new + usize::from(!(with.is_empty() || with.ends_with('\n')));
    let opened = lines_opened(&was, &old, text[..edit.end].matches('\n').count());
    let items_now = lines_opened(
        &plain,
        &Reading::of(&plain).items,
        plain[..edit.start].matches('\n').count(),
    );
    let at_one = |line: usize| {
        (line < past_new || opened.contains(&(line - lines_of_new))) && !items_now.contains(&line)
    };
    let probed_text = format!(
        "{}{}",
        &plain[..edit.start],
        opening_at_one_on(&plain[edit.start..], at_one),
    );
    let mut reading = Reading::of(&probed_text);
    let unprobed = |at: usize| if at > probed { at - probe.len() } else { at };
    let ranges = (reading.items.iter_mut().map(|item| &mut item.range))
        .chain(reading.code.iter_mut().map(|code| &mut code.range));
    for range in ranges {
        *range = unprobed(range.start)..unprobed(range.end);
    }
    let mut new: Vec<&Item> = reading.items.iter().collect();

    // Which old item each item is, if it is one.
    let kept = text.len() - edit.end;
    let from_start: HashMap<usize, usize> = (old.iter().enumerate())
        .map(|(i, item)| (item.range.start, i))
        .collect();
    let from_end: HashMap<usize, usize> = (old.iter().enumerate())
        .map(|(i, item)| (was.len() - item.range.start, i))
        .collect();
    let mut origins: Vec<Option<usize>> = new
        .iter()
        .map(|item| {
            let left = now.len() - item.range.start;
            if item.range.start < edit.start {
                from_start.get(&item.range.start).copied()
            } else if left <= kept {
                from_end.get(&left).copied()
            } else {
                None
            }
        })
        .collect();
    // Items the probe reads that the edit's own text does not: none is numbered, but each
    // still counts against the number the new item was given.
    let probed_only = new.len();
    // What was no item below the edit is one now only if it is at its own number, and never
    // by a new item, which is empty yet: with a word in it, a paragraph goes on as it did.
    if (new.iter().zip(&origins)).any(|(item, o)| o.is_none() && item.range.start >= probed) {
        let read: HashSet<usize> = match change.adds_item {
            true => HashSet::new(),
            false => (Reading::of(&now).items.iter())
                .map(|item| item.range.start)
                .collect(),
        };
        (new, origins) = (new.into_iter().zip(origins))
            .filter(|(item, origin)| {
                let at = item.range.start;
                origin.is_some() || at < probed || read.contains(&at)
            })
            .unzip();
    }
    let probed_only = probed_only - new.len();
    let stayed: HashSet<usize> = origins.iter().flatten().copied().collect();
    let in_place = (new.iter().zip(&origins))
        .filter(|(item, origin)| origin.is_some_and(|o| old[o].depth == item.depth));
    let gained = (new.iter().zip(&origins)).filter(|(item, origin)| {
        origin.is_none() && !(edit.start..probed).contains(&item.range.start)
    });
    // Code below the edit whose own indentation is not what it was.
    let len_of = |code: &Code| code.len;
    let recoded = (old_code.iter().rev().map(len_of))
        .zip(reading.code.iter().rev().map(len_of))
        .filter(|(was, is)| was != is);
    // The parser may say of two items that they start at one place.
    let gone = old.len().saturating_sub(in_place.count());
    let displaced = gone + gained.count() + recoded.count() + probed_only;
    let lost: HashSet<usize> = (old.iter().enumerate())
        .filter(|(i, item)| item.numbered && !stayed.contains(i))
        .map(|(_, item)| item.list)
        .collect();

    let mut started: HashMap<usize, u64> = HashMap::new();
    for item in old.iter().filter(|item| item.numbered) {
        (started.entry(item.list))
            .or_insert_with(|| number_at(&was[item.range.start..]).unwrap_or(1));
    }

    // Per list the edit touched, the number its next item takes. One with no item that was
    // there before is not a list the edit joined.
    let mut next: HashMap<usize, u64> = HashMap::new();
    let mut touched: HashSet<usize> = HashSet::new();
    // Per list, one that its items were in: another makes it two lists run together.
    let mut from: HashMap<usize, usize> = HashMap::new();
    for (item, origin) in new.iter().zip(&origins).filter(|(item, _)| item.numbered) {
        match origin {
            Some(o) => {
                let list = old[*o].list;
                if lost.contains(&list) || *from.entry(item.list).or_insert(list) != list {
                    touched.insert(item.list);
                }
                next.entry(item.list)
                    .or_insert(started.get(&list).copied().unwrap_or(1));
            }
            None => {
                touched.insert(item.list);
            }
        }
    }
    next.retain(|list, _| touched.contains(list));
    let mut respelled: Vec<(&Item, u64)> = Vec::new();
    for &item in &new {
        if let Some(next) = next.get_mut(&item.list) {
            respelled.push((item, *next));
            *next += 1;
        }
    }
    // The parser reads no item where one was to be added, or none of a list that was there
    // (the text is code, say, or a paragraph's), or a number would grow past what is a
    // marker: the edit is made as it was asked for.
    let joins = |item: &Item| item.range.start >= edit.start && item.range.start < probed;
    if (new_item && !respelled.iter().any(|(item, _)| joins(item)))
        || next.values().any(|&next| next > MAX_NUMBER + 1)
    {
        return None;
    }

    // Whatever was not foreseen: an edit may leave a list uncounted, never rearranged.
    let shape_after = |respelt: &[(Range<usize>, String)]| {
        let to = |at: usize| if at > probed { at + probe.len() } else { at };
        let mut after = String::with_capacity(probed_text.len() + respelt.len());
        let mut from = 0;
        // Where the text from the edit on starts in it: only that was read as if every
        // number in it were `1`, and it must be again, or the two are not alike.
        let mut edited = None;
        for (at, with) in respelt {
            if edited.is_none() && at.end > edit.start {
                let start = edit.start.max(from);
                edited = Some((after.len() + start.min(to(at.start))).checked_sub(from)?);
            }
            after.push_str(probed_text.get(from..to(at.start))?);
            after.push_str(with);
            from = to(at.end);
        }
        let edited = edited.or((after.len() + edit.start).checked_sub(from))?;
        after.push_str(probed_text.get(from..)?);
        let (above, below) = after.split_at_checked(edited)?;
        let below = opening_at_one_on(below, at_one);
        Some(Reading::of(&format!("{above}{below}")).shape)
    };
    let is_same = |respelt: &Vec<(Range<usize>, String)>| {
        respelt.is_empty() || shape_after(respelt).is_some_and(|shape| shape == reading.shape)
    };
    let respell_by = |(tabs, gap)| respell(&now, &reading, &respelled, tabs, gap);
    let mut respelt = respell_by((Tabs::Stay, Gap::Space))?;
    if !is_same(&respelt) {
        if !now.contains('\t') {
            return None;
        }
        // Each is tried only where those before it would change the document.
        respelt = [
            (Tabs::Move, Gap::Space),
            (Tabs::Stay, Gap::Columns),
            (Tabs::Respace, Gap::Columns),
        ]
        .into_iter()
        .find_map(|how| respell_by(how).filter(is_same))?;
    }
    let mut splices = in_chars(&now, respelt);
    let mut with = with.to_string();
    if new_item {
        take_own(&mut with, change.at.start, &mut splices);
    }
    Some((Renumbered { with, splices }, displaced))
}

/// The lines of `text` that an item of `items` opens on, from line `from` on, counted from
/// there. `items` are in order.
fn lines_opened(text: &str, items: &[Item], from: usize) -> HashSet<usize> {
    let (mut line, mut read) = (0, 0);
    items
        .iter()
        .filter_map(|item| {
            let start = item.range.start.max(read);
            line += text.get(read..start)?.matches('\n').count();
            read = start;
            line.checked_sub(from)
        })
        .collect()
}

/// Make the changes that fall in the new item's own text `with`, which starts at char `at`,
/// in that text: its number belongs there, not in a change to it.
fn take_own(with: &mut String, at: usize, splices: &mut Vec<Splice>) {
    let own = at..at + with.chars().count();
    let first = splices.partition_point(|s| s.at.start < own.start);
    let past = splices.partition_point(|s| s.at.start < own.end);
    let mut growth = 0;
    let taken: Vec<Splice> = splices.drain(first..past).collect();
    for splice in &taken {
        let from = (splice.at.start - own.start).saturating_add_signed(growth);
        let to = from + splice.at.len();
        with.replace_range(byte_of(with, from)..byte_of(with, to), &splice.with);
        growth += splice.growth();
    }
    for later in &mut splices[first..] {
        let moved = |at: usize| at.saturating_add_signed(growth);
        later.at = moved(later.at.start)..moved(later.at.end);
    }
}

/// Whether each of `splices` starts where the one before ended or after, and is of whole
/// characters of `text`. All that uses them, here and in the editor, may take it for granted.
///
/// They come from where the parser says things are, and it has been wrong about that, on
/// text that no one would write (GTK4Rs/AP-258: nothing catches a panic in a GTK callback).
fn are_in_order(text: &str, splices: &[(Range<usize>, String)]) -> bool {
    let mut end = 0;
    splices.iter().all(|(at, _)| {
        let follows = end <= at.start && text.get(at.clone()).is_some();
        end = at.end;
        follows
    })
}

/// `splices` of `text`, in order, with their byte offsets as char offsets.
fn in_chars(text: &str, splices: Vec<(Range<usize>, String)>) -> Vec<Splice> {
    let (mut byte, mut char) = (0, 0);
    let mut chars_to = |to: usize| {
        char += text[byte..to].chars().count();
        byte = to;
        char
    };
    splices
        .into_iter()
        .map(|(at, with)| Splice {
            at: chars_to(at.start)..chars_to(at.end),
            with,
        })
        .collect()
}

/// How wide a tab after a marker is taken to be. The preview reads it as one space, unless
/// the text before the tabs are read that way has it in a code block: then it goes to a
/// column. A number of another width can turn either into the other.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gap {
    /// As wide as it is in bytes.
    Space,
    /// To the column, where it is still a tab as the parser reads the text.
    Columns,
}

/// Whether what is indented with tabs moves with the number it is under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tabs {
    /// Not where it reaches the item without: a tab goes to a column, whatever is above.
    Stay,
    Move,
    /// Move, and make spaces of the tabs after the markers under a number of another
    /// width, and of those that indent the lines that move, so that they read the same
    /// wherever the text before them ends.
    Respace,
}

/// The replacements, in order and in bytes of `text`, that give `numbers` to its items and
/// keep every line in the item it was in. `None` when a number is not where it should be.
fn respell(
    text: &str,
    reading: &Reading,
    numbers: &[(&Item, u64)],
    tabs: Tabs,
    gap_is: Gap,
) -> Option<Vec<(Range<usize>, String)>> {
    // Columns as the parser counts them: a tab after the first word of a line is a space.
    let measured = crate::renderer::NormalizedMd::new(text);
    let (written, text) = (text, measured.as_str());
    // Where the last item with a number of another width ends.
    let mut widened_to = 0;
    let mut splices = Vec::new();
    let mut moves = Moves::default();
    let mut indents = Indents::default();
    let mut numbers = numbers.iter().peekable();
    // Per code block, the column its text starts at. For that, the items open at a place:
    // where each ends, and the column of its content.
    let mut owns = Vec::with_capacity(reading.code.len());
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut code_left = reading.code.iter().peekable();
    // Where the item measured last ends, the lines in it, and the first with text after it.
    let mut measured_last: Option<(usize, usize, Vec<usize>, usize)> = None;
    // The line and the column of the item read last, and where it starts.
    let (mut line, mut column, mut read) = (0, 0, 0);
    for item in &reading.items {
        let start = item.range.start;
        // From there on, not from the start of the line: it may hold thousands of items.
        let since = text.get(read..start)?;
        (line, column) = match since.rfind('\n') {
            Some(newline) => (read + newline + 1, columns(&since[newline + 1..], 0)),
            None => (line, columns(since, column)),
        };
        let is_first_there = since.contains('\n') || read == 0;
        read = start;
        let digits = digits_at(text.get(start..)?);
        let mut by = 0;
        if let Some((_, number)) = numbers.next_if(|(numbered, _)| numbered.range.start == start) {
            let was = number_at(&text[start..])?;
            if !text[start + digits..].starts_with(['.', ')']) {
                return None;
            }
            if was != *number {
                let spelling = number.to_string();
                by = spelling.len() as isize - digits as isize;
                splices.push((start..start + digits, spelling));
            }
        }

        let marker = column + digits + 1;
        let after = text.get(start + digits + 1..)?;
        let gap = &after[..after.len() - after.trim_start_matches([' ', '\t']).len()];
        let is_empty =
            after[gap.len()..].is_empty() || after[gap.len()..].starts_with(['\n', '\r']);
        let wide_after = |marker: usize| match gap_is {
            Gap::Space => gap.len(),
            Gap::Columns => columns(gap, marker) - marker,
        };
        // Where the content starts with the marker ending at `marker`. Five columns or more
        // after it, or nothing at all, count as one.
        let content_after = |marker: usize| {
            let wide = wide_after(marker);
            marker + if is_empty || wide > TAB_STOP { 1 } else { wide }
        };
        let content = content_after(marker);
        // How far a number of another width moves the content.
        let mut shift = by;
        if by != 0 {
            widened_to = widened_to.max(item.range.end);
        }
        let gap_at = start + digits + 1..start + digits + 1 + gap.len();
        let respaced = tabs == Tabs::Respace
            && start < widened_to
            && written.get(gap_at.clone())?.contains('\t');
        if respaced {
            // As wide as it reads now, wherever the number leaves it. Where it is wide
            // enough to start code, what is past that is the code's own text: written as
            // it is read, its tabs stay.
            let wide = wide_after(marker);
            let spelling = match wide > TAB_STOP {
                true => gap.to_string(),
                false => " ".repeat(wide),
            };
            splices.push((gap_at, spelling));
        } else if by != 0 {
            let now_at = content_after(marker.saturating_add_signed(by));
            shift = now_at as isize - content as isize;
        }
        while let Some(code) = code_left.next_if(|code| code.range.start < start) {
            owns.push(own_column(&mut open, code));
        }
        open.push((item.range.end, content));
        let moved = moves.of(line);
        if shift == 0 && moved == 0 && !moves.lifted.contains_key(&line) {
            continue;
        }
        // The same line may hold an item in this one.
        *moves.along.entry(line).or_default() += shift;
        // The first on a line that moved holds the others, and all that is under them.
        let lifted = moves.lifted.get(&line).filter(|_| is_first_there);
        let along = shift + lifted.copied().unwrap_or(0);
        // Items on one line are each in the one before, and so are the lines in them. There
        // may be thousands: none looks again at what is not in the one before.
        let outer = measured_last.take().filter(|(of, ..)| *of == line);
        if outer.is_none() {
            htmlmark::work::charge(item.range.len());
        }
        let (mut under, past_outer) = match outer {
            Some((_, end, under, next)) => (under, Some((end, next))),
            None => (
                (text.get(item.range.clone())?.match_indices('\n'))
                    .map(|(newline, _)| start + newline + 1)
                    .collect(),
                None,
            ),
        };
        let (mut nearest, mut has_tabs) = (isize::MAX, false);
        under.retain(|&line| {
            htmlmark::work::charge(1);
            if line >= item.range.end {
                return false;
            }
            // A line short of the content is a paragraph's, continued without indentation.
            let run = indents.of(text, line).at(column);
            let held = run.filter(|(_, run)| run.to >= content);
            if let Some((_, run)) = held {
                has_tabs |= run.tabbed_to > column;
                nearest = nearest.min(run.to as isize + moves.of(line));
            }
            held.is_some()
        });
        let will_be = content as isize + moved + shift;
        if !(tabs == Tabs::Stay && has_tabs && nearest >= will_be) {
            for &line in &under {
                if let Some((run, _)) = indents.of(text, line).at(column) {
                    moves.push(line, run, column, along);
                }
            }
        }
        // What stood too far left to be in this item must still do so.
        let next = match past_outer {
            Some((end, next)) if end == item.range.end => next,
            _ => past_blank_lines(text, item.range.end),
        };
        measured_last = Some((line, item.range.end, under, next));
        if let Some((run, Run { to: reach, .. })) = indents.of(text, next).at(column) {
            let over = (*reach as isize + moves.of(next)) - will_be + 1;
            if *reach < content && over > 0 {
                moves.push(next, run, column, -over);
                moves.lifted.insert(next, -over);
            }
        }
    }

    owns.extend(code_left.map(|code| own_column(&mut open, code)));
    let mut code = reading.code.iter().zip(owns).peekable();
    for (line, runs) in moves.lines {
        while code.next_if(|(code, _)| code.range.end <= line).is_some() {}
        // A fence is no code itself. Without one, the first line is.
        let in_code = code.peek().filter(|(code, _)| {
            code.range.start < line
                || (!code.fenced && !text[line..code.range.start].contains('\n'))
        });
        // Indentation that several items share moves once, by all of them.
        for (run, Shared { column, by }) in runs.by_run {
            let Some(run) = indents.of(text, line).runs.get(run) else {
                continue;
            };
            let (mut space, mut from) = run.past(&text[line..], column);
            let mut end = run.to;
            if let Some(&(_, own)) = in_code {
                // The rest is the code's own.
                let mut at = from;
                for (i, c) in text[line..][space.clone()].char_indices() {
                    if at >= own {
                        (space.end, end) = (space.start + i, at);
                        break;
                    }
                    at = columns(c.encode_utf8(&mut [0; 4]), at);
                }
            }
            // Tabs that are read as spaces here may not be once the number is wider: in
            // the last attempts, spaces are made of them, the whole run of them.
            let tabbed = tabs == Tabs::Respace
                && written[line + run.bytes.start..line + space.end].contains('\t');
            if tabbed {
                (space.start, from) = (run.bytes.start, run.from);
            }
            let space = line + space.start..line + space.end;
            let start = space.start;
            if by == 0 || space.is_empty() {
                continue;
            }
            if tabbed || text[space.clone()].contains('\t') {
                let wide = (end - from).saturating_add_signed(by);
                splices.push((space, " ".repeat(wide)));
            } else if by > 0 {
                // Over a space that is there, not beside it: Undo puts the caret back where
                // it was only from a change that took something out.
                splices.push((start..start + 1, " ".repeat(by.unsigned_abs() + 1)));
            } else {
                let gone = by.unsigned_abs().min(space.len());
                splices.push((start..start + gone, String::new()));
            }
        }
    }
    splices.sort_by_key(|(at, _)| at.start);
    (numbers.next().is_none() && are_in_order(text, &splices)).then_some(splices)
}

/// Where the first line from `at` on that is not blank starts, or the last line.
fn past_blank_lines(text: &str, mut at: usize) -> usize {
    while let Some(end) = text[at..].find('\n') {
        htmlmark::work::charge(end + 1);
        if !is_blank(&text[at..at + end]) {
            break;
        }
        at += end + 1;
    }
    at
}

/// The column that the text of `code` starts at, `open` being the items that may hold it:
/// where each ends, and the column of its content.
fn own_column(open: &mut Vec<(usize, usize)>, code: &Code) -> usize {
    while (open.last()).is_some_and(|&(end, _)| end <= code.range.start) {
        open.pop();
    }
    let content = open.last().map_or(0, |&(_, content)| content);
    content + if code.fenced { 0 } else { TAB_STOP }
}

/// How far lines move, each by where it starts.
#[derive(Default)]
struct Moves {
    lines: BTreeMap<usize, LineMoves>,
    /// How much longer the markers on a line get, those read so far.
    along: HashMap<usize, isize>,
    /// Lines moved left to stay out of the item above, and with them what is under them.
    lifted: HashMap<usize, isize>,
}

/// How far what indents a line moves. There may be thousands of items on one line, each
/// moving thousands of lines: their moves are added up as they come, never listed.
#[derive(Default)]
struct LineMoves {
    total: isize,
    /// By run of what indents the line.
    by_run: BTreeMap<usize, Shared>,
}

/// The move of a run of spaces and tabs.
struct Shared {
    /// The furthest left of the items' markers it moves for.
    column: usize,
    by: isize,
}

impl Moves {
    /// Move run `run` of `line` by `by` for an item whose marker is at `column`.
    fn push(&mut self, line: usize, run: usize, column: usize, by: isize) {
        let moves = self.lines.entry(line).or_default();
        moves.total += by;
        let shared = (moves.by_run.entry(run)).or_insert(Shared { column, by: 0 });
        shared.column = shared.column.min(column);
        shared.by += by;
    }

    /// How far the end of what was read of `line` moves.
    fn of(&self, line: usize) -> isize {
        htmlmark::work::charge(1);
        let moved = self.lines.get(&line).map_or(0, |moves| moves.total);
        moved + self.along.get(&line).unwrap_or(&0)
    }
}

/// A run of spaces and tabs in what indents a line, quotation markers and all.
struct Run {
    /// Where it is, in bytes from the start of the line.
    bytes: Range<usize>,
    /// The columns it starts and ends at.
    from: usize,
    to: usize,
    /// The column after its last tab, or nought.
    tabbed_to: usize,
}

impl Run {
    /// What of it reaches past `column`, in bytes of `line`, and the column that starts at.
    fn past(&self, line: &str, column: usize) -> (Range<usize>, usize) {
        let mut at = self.from;
        for (i, c) in line[self.bytes.clone()].char_indices() {
            htmlmark::work::charge(1);
            let next = columns(c.encode_utf8(&mut [0; 4]), at);
            if next > column {
                return (self.bytes.start + i..self.bytes.end, at);
            }
            at = next;
        }
        (self.bytes.end..self.bytes.end, at)
    }
}

/// The runs of a line that have something after them on it: a blank line has nothing to
/// move.
struct Indent {
    runs: Vec<Run>,
}

impl Indent {
    /// Of the line `text` starts with.
    fn of(text: &str) -> Self {
        let mut runs = Vec::new();
        let mut open: Option<Run> = None;
        let mut column = 0;
        for (i, c) in text.char_indices() {
            htmlmark::work::charge(1);
            let next = columns(c.encode_utf8(&mut [0; 4]), column);
            match c {
                ' ' | '\t' => {
                    let run = open.get_or_insert(Run {
                        bytes: i..i,
                        from: column,
                        to: column,
                        tabbed_to: 0,
                    });
                    (run.bytes.end, run.to) = (i + 1, next);
                    if c == '\t' {
                        run.tabbed_to = next;
                    }
                }
                '\n' | '\r' => break,
                _ => {
                    runs.extend(open.take());
                    if c != '>' {
                        break;
                    }
                }
            }
            column = next;
        }
        Self { runs }
    }

    /// The run that goes past `column` from it or before, and which it is.
    fn at(&self, column: usize) -> Option<(usize, &Run)> {
        let at = self.runs.partition_point(|run| run.to <= column);
        let run = self.runs.get(at).filter(|run| run.from <= column)?;
        Some((at, run))
    }
}

/// [`Indent`] per line, each read once.
#[derive(Default)]
struct Indents(HashMap<usize, Indent>);

impl Indents {
    fn of(&mut self, text: &str, line: usize) -> &Indent {
        (self.0.entry(line)).or_insert_with(|| Indent::of(&text[line..]))
    }
}

/// The column reached after `text`, which starts at column `from`.
fn columns(text: &str, from: usize) -> usize {
    text.chars().fold(from, |column, c| match c {
        '\t' => column + TAB_STOP - column % TAB_STOP,
        _ => column + 1,
    })
}

/// Where the lines of `text`, which are whole, stand outside every list, so that the lists
/// above and the lists below are different ones. It may miss some.
///
/// `below_blank` is whether the line above `text` is blank or missing: directly under a
/// paragraph, an unindented line only continues it.
pub(crate) fn outside_lists(text: &str, below_blank: bool) -> impl Iterator<Item = usize> + '_ {
    let mut at = 0;
    let mut below_blank = below_blank;
    text.split_inclusive('\n').filter_map(move |line| {
        let (start, was_below_blank) = (at, below_blank);
        at += line.len();
        below_blank = is_blank(line);
        stands_outside_lists(line, was_below_blank).then_some(start)
    })
}

fn stands_outside_lists(line: &str, below_blank: bool) -> bool {
    let mut body = line[quote_prefix_len(line)..].chars();
    match body.next() {
        None | Some(' ' | '\t' | '\r' | '\n') => false,
        Some('-' | '*' | '+') if body.next().is_none_or(char::is_whitespace) => false,
        Some(_) => below_blank && number_of(line).is_none(),
    }
}

/// Whether a code or HTML block of `text`, which can hold blank lines, may be open
/// somewhere below its start. Only the parser can say, and most documents need not ask it.
pub(crate) fn may_hold_blocks(text: &str) -> bool {
    ["```", "~~~"].iter().any(|fence| text.contains(fence))
        || (text.as_bytes().windows(2))
            .any(|pair| pair[0] == b'<' && b"!?pPsStT".contains(&pair[1]))
}

/// Where the code or HTML block that `at` is inside of ends, if it is inside one.
pub(crate) fn end_of_block_over(text: &str, at: usize) -> Option<usize> {
    let parsed = crate::renderer::NormalizedMd::new(text);
    let blocks = parsed.parse().into_offset_iter();
    blocks
        .take_while(|(_, range)| range.start < at)
        .find_map(|(event, range)| {
            let is_text = matches!(event, Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock));
            (is_text && range.end > at).then_some(range.end)
        })
        // Past its last line's break, which may not be counted in.
        .map(|end| match text[..end].ends_with('\n') {
            true => end,
            false => text[end..].find('\n').map_or(text.len(), |n| end + n + 1),
        })
}

/// Whether pasting `text` puts whole lines in, rather than text inside one: `before` and
/// `after` are the rest of the lines it starts and ends on.
pub(crate) fn is_whole_lines(before: &str, text: &str, after: &str) -> bool {
    let starts =
        before.chars().all(|c| c.is_whitespace() || c == '>') || text.starts_with(['\n', '\r']);
    let ends = after.trim().is_empty() || text.ends_with('\n');
    starts && ends
}

/// Whether any line of `text` could open a numbered item.
pub(crate) fn has_numbered_item(text: &str) -> bool {
    text.split('\n').any(|line| {
        let mut rest = line;
        loop {
            rest = rest.trim_start_matches([' ', '\t', '>']);
            if number_of(rest).is_some() {
                return true;
            }
            // It may stand behind a bullet.
            match rest.strip_prefix(['-', '*', '+']) {
                Some(behind) if behind.starts_with([' ', '\t']) => rest = behind,
                _ => return false,
            }
        }
    })
}

/// Whether `line` holds nothing but, perhaps, a quotation's marker.
pub(crate) fn is_blank(line: &str) -> bool {
    line[quote_prefix_len(line)..].trim().is_empty()
}

/// What a deletion that turned the line `was` into `now` took apart, as [`TakenApart::was`]
/// has it: a numbered item, when `now` is no item at all.
pub(crate) fn lost_marker(was: &str, now: &str) -> Option<String> {
    let (before, after) = (Line::parse(was), Line::parse(now));
    let (marker, None) = (before.marker?, after.marker) else {
        return None;
    };
    marker.ordered?;
    let to = before.quote.len() + before.ws_len + marker.len;
    Some(format!("{} x", was.get(..to)?))
}

#[cfg(test)]
pub(super) mod tests;
