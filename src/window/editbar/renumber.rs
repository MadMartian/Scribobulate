//! Numbered lists keep counting when an item joins or leaves them (TDD 10.29–10.32). The
//! rule is the pure [`format::renumbered`]; this module finds the lists around an edit in
//! the editor's buffer, and hears the edits GTK makes itself.
//!
//! # Which edits
//!
//! Only what the user does to a list by hand: Enter ([`super::newline`]), the indent
//! commands ([`super::edit`], [`super::listindent`]), every paste ([`crate::clipboard`]), and
//! every deletion and typing over a selection, which this module wires. **Not a buffer
//! signal** (GTK4Rs/AP-73, GTK4Rs/AP-303): `delete-range` and `changed` fire for a reload, an
//! undo replay and a paste as well. The view's `backspace` and `delete-from-cursor` are emitted
//! only for someone deleting: the keys, their word and line forms, and Cut and Delete, which
//! are routed through the latter.
//!
//! # One undo step
//!
//! Such a signal's own handler makes the deletion. This one runs first, emits the signal
//! again itself, and listens to the buffer only for as long as that takes: the deleted range
//! is known there before it goes. When other numbers must follow, that is also where a user
//! action is opened, inside GTK's own, so the two share one undo step. When none must, which
//! is nearly always, nothing is opened and the deletion is exactly GTK's.
//!
//! **Nothing here edits the buffer from inside `insert-text` or `delete-range`**: the numbers
//! are changed once those have been emitted to everyone, because a handler that comes later
//! still reads the iterators they carry (GtkSourceView's search is one), and any edit leaves
//! them invalid.

use super::super::*;
use crate::saferizer::owned_mark::{keep_in_place, places_held};
use crate::saferizer::BufferText;
use crate::window::spelling;
use crate::window::undo::{part_from_last_step, UndoGroup};
use format::{Change, Renumbered, Splice, TakenApart};
use glib::translate::IntoGlib;
use std::ops::Range;
use support::forensics::contain::contained;

/// The text of line `line` without its line break. `None` past the last line.
fn line_text(buf: &gtk::TextBuffer, line: i32) -> Option<String> {
    let start = buf.iter_at_line(line)?;
    let mut end = start;
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    Some(BufferText::of_range(buf, &start, &end).into_string())
}

/// How many lines a search for the end of the lists reads at first. Each further reading
/// is twice the last, so that a long one costs few calls and a short one little text.
const LINES_READ: i32 = 32;

/// The passage holding every list that touches lines `first..=last`, from the start of a
/// line to the end of one.
fn lists_around(buf: &gtk::TextBuffer, first: i32, last: i32) -> (gtk::TextIter, gtk::TextIter) {
    let line_start = |line: i32| buf.iter_at_line(line).unwrap_or_else(|| buf.end_iter());
    let below_blank = |line: i32| {
        line == 0 || line_text(buf, line - 1).is_none_or(|above| format::is_blank(&above))
    };
    let place = |from: &gtk::TextIter, text: &str, at: usize| {
        buf.iter_at_offset(from.offset() + text[..at].chars().count() as i32)
    };

    // The edit may take away what parts line `first` from the list above, or be that.
    let mut start = line_start(first);
    let mut lines = LINES_READ;
    while start.line() > 0 {
        let from = line_start((start.line() - lines).max(0));
        let text = BufferText::of_range(buf, &from, &start);
        let last = format::outside_lists(text.as_str(), below_blank(from.line())).last();
        start = last.map_or(from, |at| place(&from, text.as_str(), at));
        if last.is_some() {
            break;
        }
        lines = lines.saturating_mul(2);
    }

    let mut end = line_start(last.saturating_add(1));
    let mut lines = LINES_READ;
    while !end.is_end() {
        let to = line_start(end.line().saturating_add(lines));
        let text = BufferText::of_range(buf, &end, &to);
        let next = format::outside_lists(text.as_str(), below_blank(end.line())).next();
        end = next.map_or(to, |at| place(&end, text.as_str(), at));
        if next.is_some() {
            break;
        }
        lines = lines.saturating_mul(2);
    }
    // Up to the last line's break, unless that line is the document's.
    if !end.is_end() {
        end.backward_line();
        if !end.ends_line() {
            end.forward_to_line_end();
        }
    }
    (start, end)
}

/// The passage [`lists_around`] an edit, as it stands before that edit.
struct Around {
    text: String,
    /// Where it starts, as an offset and as a line. The edit is below, so neither moves.
    from: i32,
    line: i32,
}

impl Around {
    /// `None` when no list there can need counting: there is no numbered one, or what looks
    /// like one is the text of a code or HTML block. Or when that could not be told: a panic
    /// is kept here, because most of what asks this runs in a callback of GTK's, where one
    /// ends the program. Then the edit is made with no number changed.
    fn read(buf: &gtk::TextBuffer, range: &Range<i32>) -> Option<Self> {
        contained(|| Self::find(buf, range)).flatten()
    }

    fn find(buf: &gtk::TextBuffer, range: &Range<i32>) -> Option<Self> {
        let line = |at| buf.iter_at_offset(at).line();
        let (mut from, to) = lists_around(buf, line(range.start), line(range.end));
        let mut text = BufferText::of_range(buf, &from, &to).into_string();
        if !format::has_numbered_item(&text) {
            return None;
        }
        // The line it starts on may be inside a block that opened further up.
        let above = BufferText::of_range(buf, &buf.start_iter(), &from).into_string();
        if format::may_hold_blocks(&above) {
            let whole = format!("{above}{text}");
            if let Some(end) = format::end_of_block_over(&whole, above.len()) {
                let past = whole[..end].chars().count() as i32;
                if past > range.start || !whole[..end].ends_with('\n') {
                    return None;
                }
                from = buf.iter_at_offset(past);
                text = whole[end..].to_string();
            }
        }
        Some(Self {
            text,
            from: from.offset(),
            line: from.line(),
        })
    }

    /// What replacing `range` with `with` comes to, whether or not it has been done. The
    /// edit alone, after a panic, as in [`Around::read`].
    fn count(
        &self,
        range: &Range<i32>,
        with: &str,
        adds_item: bool,
        apart: Option<&TakenApart>,
    ) -> Renumbered {
        contained(|| self.counted(range, with, adds_item, apart)).unwrap_or_else(|| as_asked(with))
    }

    fn counted(
        &self,
        range: &Range<i32>,
        with: &str,
        adds_item: bool,
        apart: Option<&TakenApart>,
    ) -> Renumbered {
        #[cfg(test)]
        assert!(!COUNTING_FAILS.get(), "asked to fail");
        let apart = apart.and_then(|apart| {
            Some(TakenApart {
                line: apart.line.checked_sub(self.line as usize)?,
                was: apart.was.clone(),
            })
        });
        let change = Change {
            at: (range.start - self.from) as usize..(range.end - self.from) as usize,
            with,
            adds_item,
        };
        let mut done = format::renumbered(&self.text, &change, apart.as_ref());
        let base = self.from as usize;
        for Splice { at, .. } in &mut done.splices {
            *at = at.start + base..at.end + base;
        }
        done
    }
}

#[cfg(test)]
thread_local! {
    /// Has every count panic, for the test that this harms nothing.
    static COUNTING_FAILS: Cell<bool> = const { Cell::new(false) };
}

/// An edit that puts `with` in and changes no number.
fn as_asked(with: &str) -> Renumbered {
    Renumbered {
        with: with.to_string(),
        splices: Vec::new(),
    }
}

/// What replacing `range` with `with` comes to, before it is done.
fn count_before(
    buf: &gtk::TextBuffer,
    range: &Range<i32>,
    with: &str,
    adds_item: bool,
    apart: Option<&TakenApart>,
) -> Renumbered {
    Around::read(buf, range).map_or_else(
        || as_asked(with),
        |around| around.count(range, with, adds_item, apart),
    )
}

/// Whether `text`, put between `start` and `end`, would be whole lines there.
fn arrives_whole(
    buf: &gtk::TextBuffer,
    start: &gtk::TextIter,
    text: &str,
    end: &gtk::TextIter,
) -> bool {
    let (mut from, mut to) = (*start, *end);
    from.set_line_offset(0);
    if !to.ends_line() {
        to.forward_to_line_end();
    }
    format::is_whole_lines(
        BufferText::of_range(buf, &from, start).as_str(),
        text,
        BufferText::of_range(buf, end, &to).as_str(),
    )
}

/// Whose place the page keeps once an edit is made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shows {
    /// The caret's, wherever the edit leaves it, as after any key.
    Caret,
    /// The lines there are on it: a middle click edits where the pointer is.
    SameLines,
}

/// Make `splices`, `shift` characters from where they say, in as few edits as leave every
/// other place held in the text where it was. The caller holds the undo step, and keeps the
/// caret and selection.
///
/// Each edit runs all that watches the text, the title's look at whether the document is
/// saved among it, so one for each number of a long list froze the window.
fn make(view: &gtk::TextView, splices: &[Splice], shift: i32, shows: Shows) {
    let buf = &view.buffer();
    // None or one takes nothing with it, and where the page is may be long to find.
    if splices.len() < 2 {
        return rewrite(buf, splices, shift);
    }
    // GTK keeps the page on the line at its top, as long as that line is there.
    let (first_shown, _) = view.line_at_y(view.visible_rect().y());
    let top = first_shown.offset();
    let kept = first_whole_row(view);
    let held: Vec<usize> = places_held(buf)
        .into_iter()
        .chain([top, kept.offset()])
        .map(|at| (at - shift).max(0) as usize)
        .collect();
    let is_held = |from: usize, to: usize| held.iter().any(|at| (from..=to).contains(at));
    // Apart where a place lies between two, and around one that touches such a place.
    let together = |a: &Splice, b: &Splice| !is_held(a.at.start, b.at.end);
    let is_above = |run: &[Splice]| run.last().is_some_and(|s| s.at.end as i32 + shift <= top);
    if splices
        .chunk_by(together)
        .any(|run| run.len() > 1 && is_above(run))
    {
        hold_page(view, &kept, shows);
    }
    // From the last to the first, so that none moves the next.
    for run in splices.chunk_by(together).rev() {
        rewrite(buf, run, shift);
    }
}

/// The start of the first row that the page shows all of. Its line may start far above.
fn first_whole_row(view: &gtk::TextView) -> gtk::TextIter {
    let top = view.visible_rect().y();
    // By where the text is, as the lines below the edit may be rewritten already: until one
    // is measured again, `line_yrange` gives it the height of all it was rewritten with.
    let (mut row, _) = view.line_at_y(top);
    let x = view.iter_location(&row).x();
    // An empty line has no text to be at.
    row = view.iter_at_location(x, top).unwrap_or(row);
    if view.iter_location(&row).y() < top {
        view.forward_display_line(&mut row);
    }
    row
}

/// Keep the page on the lines it shows while GTK measures those above it again, which an
/// edit is about to rewrite.
///
/// A new line has no height until it is measured, and with thousands of them above it the
/// page would slide away. When the caret is to be on it and does not fit, as after a long
/// paste, the page goes only as far as brings it there.
///
/// It is told by `row`, which is the [`first_whole_row`] and must be where no change is made
/// over it, or its mark is carried off to where that change starts.
fn hold_page(view: &gtk::TextView, row: &gtk::TextIter, shows: Shows) {
    let shown = view.visible_rect();
    let kept = view.iter_location(row);
    let above = kept.y() - shown.y();
    let room = shown.height() - kept.height();
    if room <= 0 {
        return;
    }
    let down = (f64::from(above) / f64::from(room)).clamp(0.0, 1.0);
    let mark = crate::codeview::move_or_create_mark(&view.buffer(), "scrib-kept-page", row);
    keep_in_place(&mark);
    // Once the caret is where the edit leaves it, and before anything is drawn.
    glib::idle_add_local_full(
        glib::Priority::DEFAULT,
        glib::clone!(
            #[weak]
            view,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let caret = view.buffer().get_insert();
                let past = match shows {
                    Shows::Caret => past_page(&view, &mark, shown.height() - above),
                    Shows::SameLines => None,
                };
                let (mark, down) = past.map_or((&mark, down), |edge| (&caret, edge));
                #[expect(clippy::disallowed_methods, reason = "the reader is typing here")]
                crate::farscroll::scroll_to_mark_when_ready(&view, mark, 0.0, true, 0.0, down);
                glib::ControlFlow::Break
            }
        ),
    );
}

/// The edge of the page, 0 its top and 1 its bottom, that the caret would be past, were
/// the row of `kept` the first whole one on it, with `below` pixels from its top down.
fn past_page(view: &gtk::TextView, kept: &gtk::TextMark, below: i32) -> Option<f64> {
    let buf = view.buffer();
    let [caret, kept] = [&buf.get_insert(), kept].map(|mark| buf.iter_at_mark(mark));
    if caret < kept {
        return Some(0.0);
    }
    let height = view.iter_location(&caret).height();
    (rows_between(view, kept, &caret, below) + height > below).then_some(1.0)
}

/// How many pixels the row of `to` is below that of `from`, or some number over `enough`.
///
/// Counted line by line, because GTK knows how far apart two lines are only once it has
/// measured all between them.
fn rows_between(
    view: &gtk::TextView,
    mut from: gtk::TextIter,
    to: &gtk::TextIter,
    enough: i32,
) -> i32 {
    let around = view.pixels_above_lines() + view.pixels_below_lines();
    let mut sum = 0;
    while from.line() != to.line() && sum <= enough {
        let mut end = from;
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        let (first, last) = (view.iter_location(&from), view.iter_location(&end));
        sum += last.y() + last.height() - first.y() + around;
        from.forward_line();
    }
    if from.line() != to.line() {
        return sum;
    }
    sum + view.iter_location(to).y() - view.iter_location(&from).y()
}

/// Make all of `run` by one edit, from the first of them to the end of the last.
fn rewrite(buf: &gtk::TextBuffer, run: &[Splice], shift: i32) {
    let ([first, ..], [.., last]) = (run, run) else {
        return;
    };
    let base = first.at.start;
    let mut from = buf.iter_at_offset(base as i32 + shift);
    let mut to = buf.iter_at_offset(last.at.end as i32 + shift);
    let old = BufferText::of_range(buf, &from, &to);
    let mut kept = old.as_str().chars();
    let (mut with, mut at) = (String::with_capacity(old.as_str().len() + run.len()), base);
    for change in run {
        with.extend(kept.by_ref().take(change.at.start - at));
        with.push_str(&change.with);
        at = change.at.end;
        if !change.at.is_empty() {
            kept.nth(change.at.len() - 1);
        }
    }
    let underlined: Vec<usize> = spelling::underlines_between(buf, &from, &to)
        .into_iter()
        .map(|at| (at - shift) as usize)
        .collect();
    buf.delete(&mut from, &mut to);
    buf.insert(&mut from, &with);
    // They would come back by themselves, but only once the reader pauses.
    let underlined: Vec<i32> = format::all_moved(run, &underlined)
        .into_iter()
        .map(|at| at as i32 + shift)
        .collect();
    spelling::put_back_underlines(buf, &underlined);
}

/// Make all of `splices`, the caret and selection staying on their characters. The caller
/// holds the undo step.
fn splice_all(view: &gtk::TextView, splices: &[Splice]) {
    let buf = view.buffer();
    if splices.is_empty() {
        return;
    }
    let ends = [buf.get_insert(), buf.selection_bound()].map(|mark| {
        let at = buf.iter_at_mark(&mark).offset() as usize;
        format::moved(splices, at) as i32
    });
    make(view, splices, 0, Shows::Caret);
    let [insert, bound] = ends.map(|at| buf.iter_at_offset(at));
    buf.select_range(&insert, &bound);
}

/// Replace `range` with `with` and renumber the lists that gain or lose an item by it, as
/// one undo step. `adds_item` as in [`Change`]. Returns the text put there and the changes
/// made besides, for [`format::moved`]; the caret is the caller's to place.
///
/// The other changes come first wherever they can, because Redo leaves the caret at the last
/// change it makes; and each takes text out first, because Undo puts the caret back where it
/// stood when text was taken out.
pub(super) fn replace_counted(
    view: &gtk::TextView,
    range: Range<i32>,
    with: &str,
    adds_item: bool,
) -> Renumbered {
    replace_showing(view, range, with, adds_item, Shows::Caret)
}

/// [`replace_counted`], and what the page `shows` after it.
fn replace_showing(
    view: &gtk::TextView,
    range: Range<i32>,
    with: &str,
    adds_item: bool,
    shows: Shows,
) -> Renumbered {
    let buf = &view.buffer();
    let done = count_before(buf, &range, with, adds_item, None);
    let _grp = UndoGroup::new(buf);
    let end = range.start + done.with.chars().count() as i32;
    // In order, so each kind is a run of them.
    let above = (done.splices).partition_point(|s| s.at.end as i32 <= range.start);
    let below = (done.splices).partition_point(|s| (s.at.start as i32) < end);
    let (rest, below) = done.splices.split_at(below.max(above));
    let (above, within) = rest.split_at(above);
    make(view, below, range.end - end, shows);
    make(view, above, 0, shows);
    let shift = above.iter().map(|s| s.growth() as i32).sum::<i32>();
    let length = buf.char_count();
    let mut at = buf.iter_at_offset(range.start + shift);
    if !range.is_empty() {
        buf.delete(&mut at, &mut buf.iter_at_offset(range.end + shift));
    }
    if !done.with.is_empty() {
        buf.insert(&mut at, &done.with);
    }
    // A handler may have put in other text than it was given, and then they are not its.
    if buf.char_count() - length == end - range.end {
        make(view, within, shift, shows);
    }
    done
}

/// Paste `text` over `range`, as one undo step: numbered items that arrive as whole lines
/// take their place in the list they land in (TDD 10.32), and any other text lands as it is.
/// Returns where the pasted text ends.
pub(crate) fn paste_counted(
    view: &gtk::TextView,
    range: Range<i32>,
    text: &str,
    shows: Shows,
) -> i32 {
    let buf = &view.buffer();
    let (mut start, mut end) = (
        buf.iter_at_offset(range.start),
        buf.iter_at_offset(range.end),
    );
    // As the buffer will take it, or no place in it is where it is counted to be: it makes
    // line breaks of lone carriage returns, and refuses a text with a NUL altogether, for
    // which Markdown has a character.
    let text = text.replace('\0', "\u{fffd}");
    let text = &*crate::lineendings::repair_insertion(&text, end.char() == '\n');
    let after = range.start as usize + text.chars().count();
    // One that ends in a carriage return completes a line break, whose line feed is there
    // already. No caret can be between the two.
    let past = i32::from(text.ends_with('\r'));
    // Pasted over items, any text takes them out of their list.
    if start.line() != end.line() || arrives_whole(buf, &start, text, &end) {
        let done = replace_showing(view, range, text, false, shows);
        return format::moved(&done.splices, after) as i32 + past;
    }
    let _grp = UndoGroup::new(buf);
    buf.delete(&mut start, &mut end);
    buf.insert(&mut start, text);
    after as i32 + past
}

/// Whether a paste over `range` could renumber anything, from what stands there.
pub(crate) fn is_by_a_numbered_list(buf: &gtk::TextBuffer, range: &Range<i32>) -> bool {
    Around::read(buf, range).is_some()
}

/// The numbers that follow a deletion, and the undo group it shares with them.
struct Following {
    _group: UndoGroup,
    splices: Vec<Splice>,
}

impl Following {
    /// What must follow the deletion of `range`, which is about to happen.
    fn deletion(
        buf: &gtk::TextBuffer,
        range: &Range<i32>,
        apart: Option<&TakenApart>,
    ) -> Option<Self> {
        let splices = count_before(buf, range, "", false, apart).splices;
        (!splices.is_empty()).then(|| Self {
            _group: UndoGroup::new(buf),
            splices,
        })
    }
}

/// What one editor's deletions have to remember.
#[derive(Default)]
struct Deletions {
    /// A deletion is being made by [`Deletions::run`].
    busy: Cell<bool>,
    /// The line the last deletions took apart, by its number in the document. Any
    /// change that is not another deletion in the same line forgets it, so the line it
    /// names never moves while it is held.
    apart: RefCell<Option<TakenApart>>,
}

impl Deletions {
    /// What must follow the deletion of `[start, end)`, which is about to happen.
    fn about_to_delete(
        &self,
        buf: &gtk::TextBuffer,
        start: &gtk::TextIter,
        end: &gtk::TextIter,
    ) -> Option<Following> {
        let line = start.line();
        if line == end.line() {
            // Someone editing a marker by hand is left alone (TDD 10.31), but what it was
            // is kept, for when the rest of the line goes.
            let was = line_text(buf, line)?;
            let column = |at: &gtk::TextIter| at.line_offset() as usize;
            let now: String = (was.chars().take(column(start)))
                .chain(was.chars().skip(column(end)))
                .collect();
            let line = line as usize;
            let mut apart = self.apart.borrow_mut();
            apart.take_if(|held| held.line != line);
            if let Some(was) = format::lost_marker(&was, &now) {
                *apart = Some(TakenApart { line, was });
            } else if apart.is_none() && format::is_blank(&now) && !format::is_blank(&was) {
                *apart = Some(TakenApart { line, was });
            }
            return None;
        }
        // Whatever this leaves, the lines below it have moved.
        let apart = self.taken_apart_in(buf, line..=end.line());
        Following::deletion(buf, &(start.offset()..end.offset()), apart.as_ref())
    }

    /// The line taken apart, if it is one of `lines`, which are about to go or be joined.
    fn taken_apart_in(
        &self,
        buf: &gtk::TextBuffer,
        lines: std::ops::RangeInclusive<i32>,
    ) -> Option<TakenApart> {
        self.apart.take().filter(|a| {
            let line = a.line as i32;
            // The marker may have been typed again since.
            lines.contains(&line)
                && line_text(buf, line).is_some_and(|now| {
                    format::is_blank(&now) || format::lost_marker(&a.was, &now).is_some()
                })
        })
    }

    /// Run `delete`, which deletes from `view` as GTK does, and renumber what follows.
    fn run(self: &Rc<Self>, view: &sourceview::View, delete: impl FnOnce()) {
        let buf = view.buffer();
        // A step just redone would take this one into itself (`UndoGroup`). Only with
        // nothing left to redo, since opening an action drops that.
        if !buf.can_redo() {
            drop(UndoGroup::new(&buf));
        }
        self.busy.set(true);
        let following: Rc<RefCell<Option<Following>>> = Rc::default();
        let heard = Cell::new(false);
        let listening = buf.connect_delete_range(glib::clone!(
            #[strong(rename_to = this)]
            self,
            #[strong]
            following,
            move |buf, start, end| {
                if !heard.replace(true) {
                    let found = this.about_to_delete(buf, start, end);
                    following.replace(found);
                }
            }
        ));
        delete();
        buf.disconnect(listening);
        if let Some(following) = following.take() {
            splice_all(view.upcast_ref(), &following.splices);
        }
        self.busy.set(false);
    }
}

/// Renumber what is left of a list when the user deletes items in `view` (see the module
/// docs).
pub(crate) fn wire_item_deletions(view: &sourceview::View) {
    let deletions = Rc::new(Deletions::default());
    view.connect_backspace(glib::clone!(
        #[strong]
        deletions,
        move |view| {
            if !deletions.busy.get() {
                deletions.run(view, || view.emit_backspace());
                view.stop_signal_emission_by_name("backspace");
            }
        }
    ));
    view.connect_delete_from_cursor(glib::clone!(
        #[strong]
        deletions,
        move |view, what, count| {
            if !deletions.busy.get() {
                deletions.run(view, || view.emit_delete_from_cursor(what, count));
                view.stop_signal_emission_by_name("delete-from-cursor");
            }
        }
    ));
    wire_typing_over_items(view, &deletions);
    view.buffer().connect_changed(move |_| {
        if !deletions.busy.get() {
            deletions.apart.take();
        }
    });
}

/// Text being typed over a selection, from before GTK deletes the selection until the text
/// is in.
struct TypedOver {
    /// Keeps the deletion, the text and the numbers one undo step.
    _group: UndoGroup,
    around: Around,
    selection: Range<i32>,
    apart: Option<TakenApart>,
    /// How long the document was.
    length: i32,
}

/// The input method context of `view`, which hands it every character typed: straight from
/// the keyboard, or from an input method, then or later.
fn input_method(view: &sourceview::View) -> Option<gtk::IMContext> {
    let controllers = view.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|i| {
            controllers
                .item(i)
                .and_downcast::<gtk::EventControllerKey>()
        })
        .find_map(|keys| keys.im_context())
}

/// Whether `object` is emitting its signal `name` at this moment.
fn is_emitting(object: &glib::Object, name: &str) -> bool {
    let signal = glib::subclass::SignalId::lookup(name, object.type_());
    // SAFETY: `object` is a live object. The hint returned is null, or belongs to the
    // innermost emission in progress on it and is read before that can end.
    let hint = unsafe { glib::gobject_ffi::g_signal_get_invocation_hint(object.as_ptr()).as_ref() };
    hint.is_some_and(|hint| signal.is_some_and(|signal| signal.into_glib() == hint.signal_id))
}

/// Renumber the list that typing over a selection in `view` takes items from.
///
/// GTK deletes the selection and inserts the text from its own handler of the input
/// method's `commit`, as two undo steps (`gtk_text_view_commit_text`, gtktextview.c, 4.6.9
/// and 4.22.4). It opens a user action before it touches either, so that is where this one
/// is opened around both; and as this module's own handler of `commit` was connected after
/// GTK's, it runs with the text in place. Whether a user action is that one is asked of the
/// context, never told from the text.
///
/// Text shown while it is composed is not covered. An input method that shows it has GTK
/// delete the selection when composing begins and insert the text whenever it ends, with the
/// main loop between, and one undo step cannot be held open over that. A dead key is such
/// input on Linux and is not on macOS or Windows, where its character is committed like any
/// other.
fn wire_typing_over_items(view: &sourceview::View, deletions: &Rc<Deletions>) {
    let Some(context) = input_method(view) else {
        log::warn!("the editor has no input method: a list typed over keeps its numbers");
        return;
    };
    let typed: Rc<RefCell<Option<TypedOver>>> = Rc::default();
    let opening = Cell::new(false);
    view.buffer().connect_begin_user_action(glib::clone!(
        #[strong]
        typed,
        #[strong]
        deletions,
        #[weak]
        context,
        move |buf| {
            // Ordinary typing has no selection, and one inside a line holds no item.
            let Some((start, end)) = buf.selection_bounds() else {
                return;
            };
            if start.line() == end.line()
                || !is_emitting(context.upcast_ref(), "commit")
                || opening.get()
            {
                return;
            }
            let selection = start.offset()..end.offset();
            if let Some(around) = Around::read(buf, &selection) {
                opening.set(true);
                part_from_last_step(buf);
                opening.set(false);
                typed.replace(Some(TypedOver {
                    _group: UndoGroup::new(buf),
                    around,
                    selection,
                    apart: deletions.taken_apart_in(buf, start.line()..=end.line()),
                    length: buf.char_count(),
                }));
            }
        }
    ));
    context.connect_commit(glib::clone!(
        #[weak]
        view,
        move |_, _| {
            let Some(over) = typed.take() else {
                return;
            };
            let buf = view.buffer();
            let Range { start, end } = over.selection;
            // What is there now, which a handler may have made other than what was typed.
            let after = end + buf.char_count() - over.length;
            let (from, to) = (buf.iter_at_offset(start), buf.iter_at_offset(after));
            let text = BufferText::of_range(&buf, &from, &to).into_string();
            let done = (over.around).count(&(start..end), &text, false, over.apart.as_ref());
            splice_all(view.upcast_ref(), &done.splices);
        }
    ));
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests;
