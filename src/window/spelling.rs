//! Spell checking on screen (TDD §31): the underlines, what is waiting to be checked, and
//! the commands that act on an underlined word. The only spelling code that touches GTK;
//! what is misspelled is [`crate::spell`]'s to say.
//!
//! **[`refresh`] is the one way underlines come to match a document.** Everything that
//! puts text on screen or changes a checker setting calls it: the typing pause
//! (`livepreview`), open, reload, tab switch, cross-window move, session restore, crash
//! recovery, view-mode switch, and the settings themselves ([`use_dictionary`],
//! [`ignore_word`]). It brings the window's ACTIVE tab up to date and no other; a tab not
//! on screen is brought up to date by the switch that shows it.
//!
//! **Only what changed is checked.** While checking is on, each edit adds the range it
//! touched to the tab's work list and moves everything already on it
//! ([`TabSpelling::waiting`]). `refresh` adds the text whose kind the edit changed (prose
//! that an opened fence turned into code) and works through the list in slices of
//! [`SLICE`], each an idle callback of its own after the first. An edit stops the slices;
//! the next `refresh` goes on with whatever is still listed. Nothing is cancelled, because
//! no slice is ever interrupted. All of it runs on the main thread: what an edit changed is
//! too little for a worker to save anything on.
//!
//! **Off costs nothing.** With no dictionary in use there is no handler on any buffer, no
//! list and no slice, and `refresh` returns at once.
//!
//! Underlining is a `GtkTextTag`, which neither dirties the document nor adds an undo step
//! nor moves the view, and which GtkSourceView's own highlighting leaves alone. GTK draws
//! the error underline in its own colour, so there is none to choose here.

use super::*;
use crate::saferizer::BufferText;
use crate::spell::ranges::Ranges;
use crate::spell::{check, dictionary, ignore, skip};
use std::time::{Duration, Instant};

/// The longest one slice of checking holds the main loop. A frame is 16 ms; this leaves
/// most of it to whatever else the window is doing.
const SLICE: Duration = Duration::from_millis(4);

/// How much text is judged between looks at the clock.
const CHUNK_CHARS: usize = 2048;

pub(crate) const IGNORE_GLOBAL: &str = "spell-ignore-global";
pub(crate) const IGNORE_INSTANCE: &str = "spell-ignore-instance";
/// The handler-less twin the Ignore Word row names, so it greys with its two items, as
/// `change-case-available` does for Change Case.
pub(crate) const IGNORE_AVAILABLE: &str = "spell-ignore-available";

thread_local! {
    /// Moves whenever the dictionary in use changes, "none" included. A tab checked under
    /// another value is checked afresh when shown.
    static DICTIONARY_EPOCH: Cell<u64> = const { Cell::new(1) };
    /// Moves whenever a word is ignored. A tab behind on this only loses underlines.
    static IGNORE_EPOCH: Cell<u64> = const { Cell::new(1) };
}

/// The name of the underline's tag.
pub(super) const UNDERLINE: &str = "scrib-misspelled";

/// Where the underlines between `from` and `to` start and end, in order and in turn.
pub(super) fn underlines_between(
    buffer: &gtk::TextBuffer,
    from: &gtk::TextIter,
    to: &gtk::TextIter,
) -> Vec<i32> {
    let Some(tag) = buffer.tag_table().lookup(UNDERLINE) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    let mut at = *from;
    if at.has_tag(&tag) {
        places.push(at.offset());
    }
    while at.forward_to_tag_toggle(Some(&tag)) && at < *to {
        places.push(at.offset());
    }
    if places.len() % 2 == 1 {
        places.push(to.offset());
    }
    places
}

/// Put underlines back at `places`, as [`underlines_between`] gives them, after an edit that
/// rewrote the text around the words and not the words.
pub(super) fn put_back_underlines(buffer: &gtk::TextBuffer, places: &[i32]) {
    let Some(tag) = buffer.tag_table().lookup(UNDERLINE) else {
        return;
    };
    for ends in places.chunks_exact(2) {
        let [start, end] = [ends[0], ends[1]].map(|at| buffer.iter_at_offset(at));
        buffer.apply_tag(&tag, &start, &end);
    }
}

/// One tab's spell checking.
#[derive(Default)]
pub(crate) struct TabSpelling {
    /// The underline, made on first use and kept with the buffer.
    tag: std::cell::OnceCell<gtk::TextTag>,
    /// The edit handlers, held only while checking is on.
    handlers: RefCell<Vec<glib::SignalHandlerId>>,
    /// Text not yet checked. Moves with every edit.
    waiting: RefCell<Ranges>,
    /// Which text is prose, as of the last parse, moved by every edit since.
    prose: RefCell<Ranges>,
    /// Edited since that parse.
    edited: Cell<bool>,
    /// The [`DICTIONARY_EPOCH`] this tab was last started on; 0 before the first.
    checked_for: Cell<u64>,
    /// The [`IGNORE_EPOCH`] its underlines reflect.
    ignoring_for: Cell<u64>,
    /// The idle working through [`waiting`](Self::waiting), while there is one.
    slices: RefCell<Option<glib::SourceId>>,
    /// While a context menu is open on the editor: the underlined word it was opened on,
    /// or `Some(None)` for one opened anywhere else. The outer `None` is "no menu".
    menu_word: RefCell<Option<Option<Word>>>,
}

/// An underlined word: where it was when it was looked up, and what it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Word {
    start: i32,
    end: i32,
    pub(crate) text: String,
}

impl TabSpelling {
    pub(super) fn tag(&self, buffer: &sourceview::Buffer) -> &gtk::TextTag {
        self.tag.get_or_init(|| {
            let tag = gtk::TextTag::builder()
                .name(UNDERLINE)
                .underline(gtk::pango::Underline::Error)
                .build();
            buffer.tag_table().add(&tag);
            tag
        })
    }

    /// Stop everything but the underlines themselves.
    fn power_down(&self, buffer: &sourceview::Buffer) {
        for id in self.handlers.take() {
            buffer.disconnect(id);
        }
        if let Some(id) = self.slices.take() {
            id.remove();
        }
        self.waiting.take();
        self.prose.take();
        self.edited.set(false);
    }
}

// ── bringing underlines up to date ───────────────────────────────────────────

/// Make the active tab's underlines match its text and the checker's settings. See the
/// module doc.
pub(crate) fn refresh(window: &ApplicationWindow) {
    if let Some(tab) = state(window) {
        match dictionary::in_use() {
            Some(dictionary) => bring_up_to_date(&tab, &dictionary),
            None => clear(&tab),
        }
    }
    update_ignore_action_state(window);
}

/// Remove every underline, if checking ever drew one here.
fn clear(tab: &TabState) {
    if tab.spelling.checked_for.replace(0) != 0 {
        let buffer = &tab.editor_buf;
        let (start, end) = buffer.bounds();
        buffer.remove_tag(tab.spelling.tag(buffer), &start, &end);
    }
}

fn bring_up_to_date(tab: &Rc<TabState>, dictionary: &dictionary::Loaded) {
    // Only an editor on screen is marked (TDD 31.3); switching to a mode that shows it
    // comes back here.
    if !tab.view_mode.get().is_editor_visible() {
        return;
    }
    let spelling = &tab.spelling;
    let ignoring = IGNORE_EPOCH.get();
    if spelling.checked_for.replace(DICTIONARY_EPOCH.get()) != DICTIONARY_EPOCH.get() {
        follow_edits(tab);
        *spelling.prose.borrow_mut() = prose_of(tab);
        let all = 0..tab.editor_buf.char_count() as usize;
        spelling.waiting.borrow_mut().add(all);
    } else {
        if spelling.ignoring_for.get() != ignoring {
            drop_ignored(tab, dictionary);
        }
        if spelling.edited.get() {
            let now = prose_of(tab);
            let before = spelling.prose.replace(now.clone());
            let mut waiting = spelling.waiting.borrow_mut();
            for range in before.differences(&now) {
                waiting.add(range);
            }
        }
    }
    spelling.ignoring_for.set(ignoring);
    spelling.edited.set(false);
    // The first slice runs here rather than on an idle, so a document of ordinary size is
    // already marked when it is first drawn (TDD 31.5).
    check_slice(tab, dictionary);
    if !spelling.waiting.borrow().is_empty() && spelling.slices.borrow().is_none() {
        schedule_slices(tab);
    }
}

fn prose_of(tab: &TabState) -> Ranges {
    skip::prose(BufferText::of(&tab.editor_buf).as_str())
}

/// Keep the work list and the prose map in step with every edit, whoever makes it.
fn follow_edits(tab: &Rc<TabState>) {
    let mut handlers = tab.spelling.handlers.borrow_mut();
    if !handlers.is_empty() {
        return;
    }
    let edited = |tab: &TabState, edit: &dyn Fn(&mut Ranges)| {
        edit(&mut tab.spelling.waiting.borrow_mut());
        edit(&mut tab.spelling.prose.borrow_mut());
        tab.spelling.edited.set(true);
    };
    // Both run BEFORE the edit is made, while the offsets still name the old text. The
    // line-ending repair (`crate::lineendings`) is connected at the buffer's birth, so
    // where it replaces an insertion it stops that one before it reaches here.
    let weak = Rc::downgrade(tab);
    handlers.push(tab.editor_buf.connect_insert_text(move |_, at, text| {
        if let Some(tab) = weak.upgrade() {
            let (at, len) = (at.offset() as usize, text.chars().count());
            edited(&tab, &|ranges| ranges.inserted(at, len));
            tab.spelling.waiting.borrow_mut().add(at..at + len);
        }
    }));
    let weak = Rc::downgrade(tab);
    handlers.push(tab.editor_buf.connect_delete_range(move |_, start, end| {
        if let Some(tab) = weak.upgrade() {
            let (a, b) = (start.offset() as usize, end.offset() as usize);
            let gone = a.min(b)..a.max(b);
            edited(&tab, &|ranges| ranges.deleted(gone.clone()));
            tab.spelling
                .waiting
                .borrow_mut()
                .add(gone.start..gone.start);
        }
    }));
}

/// Work through the list on idles, until it is empty or the reader edits.
fn schedule_slices(tab: &Rc<TabState>) {
    let weak = Rc::downgrade(tab);
    let id = glib::idle_add_local(move || {
        let Some(tab) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let spelling = &tab.spelling;
        if let Some(dictionary) = dictionary::in_use().filter(|_| !spelling.edited.get()) {
            check_slice(&tab, &dictionary);
            if let Some(window) = window_of_content_box(&tab.content_box) {
                update_ignore_action_state(&window);
            }
            if !spelling.waiting.borrow().is_empty() {
                return glib::ControlFlow::Continue;
            }
        }
        spelling.slices.take();
        glib::ControlFlow::Break
    });
    tab.spelling.slices.replace(Some(id));
}

#[cfg(test)]
thread_local! {
    /// How many characters have been judged, for TDD 31.9's tests.
    pub(super) static CHARS_CHECKED: Cell<usize> = const { Cell::new(0) };
}

/// Check waiting text for up to [`SLICE`].
fn check_slice(tab: &TabState, dictionary: &dictionary::Loaded) {
    let until = Instant::now() + SLICE;
    loop {
        let next = tab.spelling.waiting.borrow_mut().take_front(CHUNK_CHARS);
        let Some(range) = next else { return };
        check_range(tab, dictionary, range);
        if Instant::now() >= until {
            return;
        }
    }
}

/// Re-mark the whole words in and around `range`.
fn check_range(tab: &TabState, dictionary: &dictionary::Loaded, range: std::ops::Range<usize>) {
    let buffer = &tab.editor_buf;
    let mut start = buffer.iter_at_offset(range.start as i32);
    let mut end = buffer.iter_at_offset(range.end as i32);
    // One past the longest word, so a run cut short here is already too long to judge.
    let (mut cut_start, mut cut_end) = (true, true);
    for _ in 0..=check::MAX_WORD_CHARS {
        if !start.backward_char() {
            cut_start = false;
            break;
        }
        if !check::may_join_word(start.char()) {
            start.forward_char();
            cut_start = false;
            break;
        }
    }
    for _ in 0..=check::MAX_WORD_CHARS {
        if end.is_end() || !check::may_join_word(end.char()) {
            cut_end = false;
            break;
        }
        end.forward_char();
    }
    // A word the limit cut through is far from the edit, so it is left as it is marked.
    if cut_start {
        let text = BufferText::of_range(buffer, &start, &end);
        start.forward_chars(check::cut_word(text.as_str().chars()) as i32);
    }
    if cut_end {
        let text = BufferText::of_range(buffer, &start, &end);
        end.backward_chars(check::cut_word(text.as_str().chars().rev()) as i32);
    }
    let text = BufferText::of_range(buffer, &start, &end);
    #[cfg(test)]
    CHARS_CHECKED.set(CHARS_CHECKED.get() + (end.offset() - start.offset()) as usize);
    let wrong = check::misspelled(
        text.as_str(),
        start.offset() as usize,
        &tab.spelling.prose.borrow(),
        |word| dictionary.is_correct(word) || ignore::is_ignored(&dictionary.tag, word),
    );
    let tag = tab.spelling.tag(buffer);
    buffer.remove_tag(tag, &start, &end);
    for word in wrong {
        buffer.apply_tag(
            tag,
            &buffer.iter_at_offset(word.start as i32),
            &buffer.iter_at_offset(word.end as i32),
        );
    }
}

/// Take the underline off every word now on an ignore list (TDD 31.4): no word needs
/// checking again for that.
fn drop_ignored(tab: &TabState, dictionary: &dictionary::Loaded) {
    let buffer = &tab.editor_buf;
    let tag = tab.spelling.tag(buffer);
    let mut at = buffer.start_iter();
    while at.starts_tag(Some(tag)) || at.forward_to_tag_toggle(Some(tag)) {
        if let Some(word) = word_at(tab, &at) {
            at = buffer.iter_at_offset(word.end);
            if ignore::is_ignored(&dictionary.tag, &word.text) {
                buffer.remove_tag(tag, &buffer.iter_at_offset(word.start), &at);
            }
        }
    }
}

// ── settings ─────────────────────────────────────────────────────────────────

/// Check with `dictionary` from now on, in every window; `None` turns checking off and
/// frees the one in use (TDD 31.4, 31.23).
pub(crate) fn use_dictionary(app: &Application, dictionary: Option<dictionary::Loaded>) {
    let off = dictionary.is_none();
    dictionary::set_in_use(dictionary);
    DICTIONARY_EPOCH.set(DICTIONARY_EPOCH.get() + 1);
    for window in windows_of(app) {
        if off {
            for tab in winstate::tabs_for_window(&window) {
                tab.spelling.power_down(&tab.editor_buf);
            }
        }
        refresh(&window);
    }
}

/// When `window` comes to the front, take in what another instance has done to the list of
/// words ignored globally since it was last read (TDD 31.16). Costs one look at the file's
/// date. Wired once per window.
pub(crate) fn follow_other_instances(window: &ApplicationWindow) {
    window.connect_is_active_notify(|window| {
        if let Some(app) = window.application() {
            take_in_global_list(&app);
        }
    });
}

pub(super) fn take_in_global_list(app: &Application) {
    if dictionary::in_use().is_none() || !ignore::changed_elsewhere() {
        return;
    }
    ignore::load();
    // Checked afresh: the reader may have taken a word off the list as well.
    DICTIONARY_EPOCH.set(DICTIONARY_EPOCH.get() + 1);
    windows_of(app).for_each(|w| refresh(&w));
}

fn windows_of(app: &Application) -> impl Iterator<Item = ApplicationWindow> {
    app.windows()
        .into_iter()
        .filter_map(|w| w.downcast::<ApplicationWindow>().ok())
}

// ── the word a command acts on ───────────────────────────────────────────────

/// The underlined word `at` is inside of.
fn word_at(tab: &TabState, at: &gtk::TextIter) -> Option<Word> {
    let tag = tab.spelling.tag.get()?;
    if !at.has_tag(tag) {
        return None;
    }
    let (mut start, mut end) = (*at, *at);
    if !start.starts_tag(Some(tag)) {
        start.backward_to_tag_toggle(Some(tag));
    }
    end.forward_to_tag_toggle(Some(tag));
    Some(Word {
        start: start.offset(),
        end: end.offset(),
        text: BufferText::of_range(&tab.editor_buf, &start, &end).into_string(),
    })
}

/// The underlined word the selection covers exactly, spaces around it aside; with nothing
/// selected, the one the caret is in or touching (TDD 31.18).
fn word_at_caret(tab: &TabState) -> Option<Word> {
    let buffer = &tab.editor_buf;
    if let Some((mut start, mut end)) = buffer.selection_bounds() {
        while start < end && start.char().is_whitespace() {
            start.forward_char();
        }
        while start < end {
            let mut last = end;
            last.backward_char();
            if !last.char().is_whitespace() {
                break;
            }
            end = last;
        }
        return word_at(tab, &start).filter(|w| (w.start, w.end) == (start.offset(), end.offset()));
    }
    let caret = buffer.iter_at_mark(&buffer.get_insert());
    word_at(tab, &caret).or_else(|| {
        let mut before = caret;
        before.backward_char().then(|| word_at(tab, &before))?
    })
}

/// The underlined word at `(x, y)` in `tab`'s editor (WIDGET coordinates), or `None`
/// anywhere that is not on one: past the end of a line, in the gutter, on any other word
/// (TDD 31.15).
fn word_at_pointer(tab: &TabState, x: f64, y: f64) -> Option<Word> {
    let (bx, by) =
        tab.editor
            .window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
    // `iter_at_position`, not `iter_at_location`: the latter answers with the nearest gap
    // between characters, which for the right half of a word's last letter is outside it.
    let (at, _) = tab.editor.iter_at_position(bx, by)?;
    // GTK answers with the nearest character for a point beside the line, which is where
    // the gutter and the space after the text are.
    let glyph = tab.editor.iter_location(&at);
    let (left, right) = (glyph.x(), glyph.x() + glyph.width());
    (left.min(right)..left.max(right))
        .contains(&bx)
        .then(|| word_at(tab, &at))?
}

/// A context menu is opening at `(x, y)` in `tab`'s editor: until [`menu_closed`], the
/// Ignore Word commands act on the word there and not on the caret's. Returns that word.
pub(super) fn menu_opening(tab: &TabState, x: f64, y: f64) -> Option<Word> {
    let word = word_at_pointer(tab, x, y);
    tab.spelling.menu_word.replace(Some(word.clone()));
    if let Some(window) = window_of_content_box(&tab.content_box) {
        update_ignore_action_state(&window);
    }
    word
}

pub(super) fn menu_closed(tab: &TabState) {
    tab.spelling.menu_word.take();
    if let Some(window) = window_of_content_box(&tab.content_box) {
        update_ignore_action_state(&window);
    }
}

/// What to offer for `word` (TDD 31.12), in order.
pub(super) fn corrections(word: &Word) -> Vec<String> {
    let max_chars = crate::config::config().spell_check.suggest_max_chars;
    dictionary::in_use()
        .map(|d| crate::spell::suggest::corrections(&d, &word.text, max_chars))
        .unwrap_or_default()
}

/// Replace `word` with `correction` as one undo step, leaving any selection elsewhere as
/// it is. Nothing happens if the word is no longer where it was looked up, or is no longer
/// the same word (TDD 31.13, 31.14).
pub(super) fn correct(tab: &TabState, word: &Word, correction: &str) {
    let buffer = &tab.editor_buf;
    // `iter_at_offset` clamps, so a shortened document is caught by the comparison.
    let mut start = buffer.iter_at_offset(word.start);
    let mut end = buffer.iter_at_offset(word.end);
    let same = BufferText::of_range(buffer, &start, &end).as_str() == word.text;
    if !same || is_part_of_longer_word(buffer, &start, &end) {
        log::debug!("spelling: the word changed under the menu; nothing corrected");
        return;
    }
    // A deletion and an insertion: two changes are what make the group a step of its own
    // (`window::undo`).
    let _step = super::undo::UndoGroup::new(buffer);
    // The correction goes in at the word's start, and pushes along a selection that ends
    // there.
    let selected = buffer
        .selection_bounds()
        .is_some_and(|(_, to)| to.offset() == word.start)
        .then(|| {
            let at = |mark| buffer.iter_at_mark(&mark).offset();
            (at(buffer.get_insert()), at(buffer.selection_bound()))
        });
    buffer.delete(&mut start, &mut end);
    buffer.insert(&mut start, correction);
    if let Some((caret, bound)) = selected {
        buffer.select_range(&buffer.iter_at_offset(caret), &buffer.iter_at_offset(bound));
    }
}

/// Whether the text between `start` and `end`, itself a word, has grown into a longer one
/// (`helo` in `helo-world`).
fn is_part_of_longer_word(
    buffer: &sourceview::Buffer,
    start: &gtk::TextIter,
    end: &gtk::TextIter,
) -> bool {
    // As far as the word rule looks from a character beside the word, and one more.
    const REACH: i32 = crate::words::MAX_MARKS as i32 + 2;
    let (mut from, mut to) = (*start, *end);
    from.backward_chars(REACH);
    to.forward_chars(REACH);
    let around: Vec<char> = BufferText::of_range(buffer, &from, &to)
        .as_str()
        .chars()
        .collect();
    let first = (start.offset() - from.offset()) as usize;
    let after = (end.offset() - from.offset()) as usize;
    let is_word = |i: usize| crate::words::is_word_char_at(&around, i);
    (first > 0 && is_word(first - 1)) || (after < around.len() && is_word(after))
}

// ── Ignore Word ──────────────────────────────────────────────────────────────

/// Register `window`'s Ignore Word commands, disabled until a word is there to ignore.
pub(super) fn register_actions(window: &ApplicationWindow) {
    for (name, scope) in [
        (IGNORE_GLOBAL, ignore::Scope::Global),
        (IGNORE_INSTANCE, ignore::Scope::Instance),
    ] {
        let action = nested_submenu_action(window, name, None, move |window, _| {
            ignore_word(window, scope)
        });
        action.set_enabled(false);
        window.add_action(&action);
    }
    let available = gtk::gio::SimpleAction::new(IGNORE_AVAILABLE, None);
    available.set_enabled(false);
    window.add_action(&available);
}

/// The word Ignore Word would act on now.
fn ignore_target(window: &ApplicationWindow) -> Option<Word> {
    let tab = state(window).filter(|t| t.view_mode.get().is_editor_visible())?;
    let from_menu = tab.spelling.menu_word.borrow().clone();
    from_menu.unwrap_or_else(|| word_at_caret(&tab))
}

/// Set the Ignore Word commands' enabled state: the one place it is decided. Called
/// wherever the answer can change: [`refresh`], each slice, a context menu opening or
/// closing, and the editor's caret and selection moving.
pub(crate) fn update_ignore_action_state(window: &ApplicationWindow) {
    let enabled = dictionary::in_use().is_some() && ignore_target(window).is_some();
    for name in [IGNORE_GLOBAL, IGNORE_INSTANCE, IGNORE_AVAILABLE] {
        set_action_enabled(window, name, enabled);
    }
}

fn ignore_word(window: &ApplicationWindow, scope: ignore::Scope) {
    let (Some(word), Some(dictionary)) = (ignore_target(window), dictionary::in_use()) else {
        return;
    };
    if let Err(e) = ignore::add(scope, &dictionary.tag, &word.text) {
        log::warn!("spelling: could not save an ignored word: {e}");
        if let Some(chrome) = winstate::chrome(window) {
            chrome.push_timed_notice(IGNORE_NOT_SAVED, super::toast::INFO_STATUS_TIME);
        }
    }
    IGNORE_EPOCH.set(IGNORE_EPOCH.get() + 1);
    if let Some(app) = window.application() {
        windows_of(&app).for_each(|w| refresh(&w));
    }
}

pub(super) const IGNORE_NOT_SAVED: &str =
    "Word ignored until you quit; the list could not be saved";

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl TabSpelling {
    /// Whether every check asked for has been made.
    pub(super) fn is_settled(&self) -> bool {
        self.waiting.borrow().is_empty() && self.slices.borrow().is_none()
    }

    /// Whether this tab holds nothing that costs while checking is off (TDD 31.23).
    pub(super) fn is_powered_down(&self) -> bool {
        self.handlers.borrow().is_empty() && self.prose.borrow().is_empty() && self.is_settled()
    }
}

/// Every underlined word in `tab`, in order, with where it starts.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn underlined(tab: &TabState) -> Vec<(i32, String)> {
    let mut words = Vec::new();
    let Some(tag) = tab.spelling.tag.get() else {
        return words;
    };
    let mut at = tab.editor_buf.start_iter();
    while at.starts_tag(Some(tag)) || at.forward_to_tag_toggle(Some(tag)) {
        if let Some(word) = word_at(tab, &at) {
            at = tab.editor_buf.iter_at_offset(word.end);
            words.push((word.start, word.text));
        }
    }
    words
}

/// The underlined word at `offset`, as a right-click there would capture it.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn word_for_test(tab: &TabState, offset: i32) -> Word {
    word_at(tab, &tab.editor_buf.iter_at_offset(offset)).expect("an underlined word")
}
