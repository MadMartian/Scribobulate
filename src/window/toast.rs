//! The floating toast furniture: the persistent conflict prompt and the shared,
//! auto-dismissing info notice ("File reloaded from disk." / "File saved.").
//!
//! Split out of `reload.rs` once the info notice grew a second caller: reload owned
//! the toasts only because it was the first thing that needed one, and leaving the
//! save path to reach across into `reload::` for its notice would have been an odd
//! dependency to read. The two kinds are deliberately different shapes — the
//! conflict toast is a *prompt* that persists until answered, the info toast is a
//! *notice* that fades (see [`winstate::InfoToast`]).

use super::*;
use crate::icons::Icon;
use crate::widgets::wrapbox::ToolbarWrapBox;
use std::time::Duration;

/// The toast shell's designed margin from the bottom-right corner of the content
/// overlay. Named (not a bare literal) because it is also the *base* the visible-area
/// clamp (which insets the toast further when the window overflows a small screen)
/// adds its overflow inset onto — both the shell and the clamp must agree on it, or a
/// normal-width display would shift the toast. Shared with `reload.rs`, which applies
/// the same clamp when it shows the conflict toast.
pub(super) const TOAST_MARGIN_END: i32 = 20;

/// The toast shell's margin from the bottom edge of the content overlay.
pub(super) const TOAST_MARGIN_BOTTOM: i32 = 20;

/// The most characters a line of a prompt or a notice holds before it wraps.
const LINE_CHARS: i32 = 44;
/// The fewest characters wide a prompt's text is. Beside an open sidebar in a narrow window
/// the document has room for about one word a line; at this width the prompt covers part of
/// the sidebar instead, until answered.
const PROMPT_LEAST_CHARS: i32 = 16;
/// Space between a prompt's parts.
const PROMPT_SPACING: i32 = 10;

/// How long an info notice of a few words stays up before auto-dismissing (TDD 5.4: "~2.5 s").
const INFO_TOAST_TIME: Duration = Duration::from_millis(2500);
/// The characters read within [`INFO_TOAST_TIME`].
const INFO_TOAST_CHARS: usize = 40;
/// What each further character adds: about 20 are read in a second.
const TIME_PER_CHAR: Duration = Duration::from_millis(50);
/// The longest an info notice stays, whatever its length.
const INFO_TOAST_MOST: Duration = Duration::from_secs(15);

/// How long an info notice saying `text` stays up, so that it can be read (TDD 25.14).
fn time_to_read(text: &str) -> Duration {
    let further = text.chars().count().saturating_sub(INFO_TOAST_CHARS);
    let further = u32::try_from(further).unwrap_or(u32::MAX);
    (INFO_TOAST_TIME + TIME_PER_CHAR.saturating_mul(further)).min(INFO_TOAST_MOST)
}
/// The most lines an info notice's text takes before it shortens in the middle of the last
/// with "…". Every sentence of the app's own fits, in the narrowest window too: what does
/// not is a long list or path of the reader's.
const INFO_TOAST_MAX_LINES: i32 = 16;

/// How long the matching status-bar announcement stays up. Deliberately longer than
/// the visual toast: the toast is glanceable and its job is done once seen, while
/// the status line is what a screen reader announces, and that wants a wider window.
pub(crate) const INFO_STATUS_TIME: Duration = Duration::from_secs(4);

/// Put `message` and a row of answers in `card`. The answers are to the right of the
/// message where `text`, the message's text, stands on one line and the message and every
/// answer in one row fit the width the card may have. In every other case, a text of more
/// than one line or too little room, they are under it, at its right edge.
///
/// A text is of one line by its own breaks and its label's widest, not by what the answers
/// leave it. All of it follows from measuring, so it holds as the text, its size or the
/// width change, and cannot alternate at the boundary. The message narrows, and the answers
/// take further rows, so that neither sets a least width of more than itself (TDD 9.38).
/// The message stays first in focus and reading order.
pub(super) fn message_with_answers(
    card: &gtk::Box,
    message: &impl IsA<gtk::Widget>,
    text: &Label,
    spacing: i32,
) -> ToolbarWrapBox {
    let flow = ToolbarWrapBox::new(spacing, spacing);
    flow.set_shrinks_children(true);
    flow.set_hexpand(true);
    let text = text.downgrade();
    flow.set_stacks_when(move || text.upgrade().is_some_and(|t| !stands_on_one_line(&t)));
    let answers = ToolbarWrapBox::new(spacing, spacing);
    answers.set_shrinks_children(true);
    answers.set_halign(gtk::Align::End);
    flow.append(message);
    flow.append(&answers);
    card.append(&flow);
    answers
}

/// Whether all of `label`'s text is on one line at the widest the label asks to be.
fn stands_on_one_line(label: &Label) -> bool {
    let whole = label.create_pango_layout(Some(&label.text()));
    let widest = label.measure(gtk::Orientation::Horizontal, -1).1;
    whole.line_count() == 1 && whole.pixel_size().0 <= widest
}

/// Have `label`, the text of a prompt or a notice, wrap rather than widen past a line's most.
pub(super) fn wrap_lines(label: &Label) {
    label.set_xalign(0.0);
    label.set_wrap(true);
    // A file name can be longer than a line without a space in it.
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_max_width_chars(LINE_CHARS);
}

/// Build a prompt: the toast shell with its icon and wrapping text, and a row for its
/// buttons beside or under them ([`message_with_answers`]). Callers append their buttons to
/// the row.
fn build_prompt(icon_name: &str, text: &str) -> (gtk::Box, Label, ToolbarWrapBox) {
    let (toast, icon, label) = build_toast_shell(icon_name, text);
    // Felt only where the prompt would otherwise reach the left edge.
    toast.set_margin_start(PROMPT_SPACING);
    icon.set_valign(gtk::Align::Start);
    wrap_lines(&label);
    label.set_width_chars(PROMPT_LEAST_CHARS);
    toast.remove(&icon);
    toast.remove(&label);
    let message = gtk::Box::new(gtk::Orientation::Horizontal, PROMPT_SPACING);
    message.append(&icon);
    message.append(&label);
    let buttons = message_with_answers(&toast, &message, &label, PROMPT_SPACING);
    (toast, label, buttons)
}

/// Test-only: the row holding `prompt`'s buttons.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(super) fn answers_of(prompt: &gtk::Box) -> gtk::Widget {
    prompt
        .first_child()
        .and_then(|flow| flow.last_child())
        .expect("a prompt has a row of buttons")
}

/// Build the floating toast shell shared by the prompts and the info toast: a hidden,
/// bottom-right-anchored `GtkBox` with an icon and a label already appended. The icon
/// and label are handed back as well as parented, so the info toast can retarget them
/// per notice.
fn build_toast_shell(icon_name: &str, text: &str) -> (gtk::Box, gtk::Image, Label) {
    let toast = gtk::Box::new(gtk::Orientation::Horizontal, PROMPT_SPACING);
    toast.add_css_class("conflict-toast");
    toast.set_halign(gtk::Align::End);
    toast.set_valign(gtk::Align::End);
    toast.set_margin_end(TOAST_MARGIN_END);
    toast.set_margin_bottom(TOAST_MARGIN_BOTTOM);
    toast.set_visible(false);
    let icon = gtk::Image::from_icon_name(icon_name);
    let label = Label::new(Some(text));
    toast.append(&icon);
    toast.append(&label);
    (toast, icon, label)
}

/// Build the floating conflict toast (hidden until a conflict arises).  "Reload"
/// discards local edits for the on-disk version; "Dismiss" keeps editing and
/// suppresses further conflict prompts until the next save/reload.
pub(super) fn make_conflict_toast(window: &ApplicationWindow) -> gtk::Box {
    let (toast, _label, buttons) =
        build_prompt(Icon::DialogWarning.name(), "File changed on disk.");

    let reload = gtk::Button::with_label("Reload");
    reload.add_css_class("suggested-action");
    let dismiss = gtk::Button::with_label("Dismiss");
    buttons.append(&reload);
    buttons.append(&dismiss);

    reload.connect_clicked(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_| {
            super::reload::reload_from_disk(&w);
        }
    ));
    dismiss.connect_clicked(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_| {
            if let Some(st) = state(&w) {
                st.suppress_conflict.set(true);
                st.chrome().conflict_toast.set_visible(false);
            }
            // The backing-loss prompt stood down while this one was up (they share a
            // corner). Answering this one is what lets it back, and nothing else would
            // re-derive it here — a document can be BOTH lost and in conflict, which
            // is exactly the state a flagged file returning with other content is in.
            sync_backing_loss_toast(&w);
            // The recovery prompt yields the corner the same way (TDD 22.7): recovered
            // work over a file that changed since the crash raises both.
            sync_recovery_toast(&w);
        }
    ));
    toast
}

/// Build the floating **recovery** prompt (hidden until a crash recovery happens).
///
/// A persistent prompt rather than a fading notice, and the distinction is the same one
/// this module's doc draws between the conflict toast and the info toast: a notice that
/// fades is right for something already done and needing no answer, while this offers a
/// choice the user must be able to take at their own pace. Automatic application is safe
/// for the *file* — nothing is written without an explicit save — but a user who never
/// saw the notice would have no way to know their buffer differs from disk and no route
/// back to it.
///
/// "Discard recovery" is deliberately **not** a second recovery pipeline run backwards:
/// the tab is by then an ordinary dirty tab, so reverting it is the existing reload path,
/// and the recovery data then goes away on its own because the tab is clean and the
/// governing invariant says a clean document has none. One rule, not a special case.
pub(super) fn make_recovery_toast(window: &ApplicationWindow) -> (gtk::Box, Label) {
    let (toast, label, buttons) =
        build_prompt(Icon::ViewRefresh.name(), "Recovered unsaved changes.");

    let keep = gtk::Button::with_label("Keep");
    keep.add_css_class("suggested-action");
    let discard = gtk::Button::with_label("Discard recovery");
    buttons.append(&keep);
    buttons.append(&discard);

    keep.connect_clicked(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_| dismiss_recovery_toast(&w)
    ));
    discard.connect_clicked(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_| {
            // Revert to what is on disk, or to the page an untitled tab opened on. That alone clears the dirty flag, and the
            // dirtiness choke point then removes the recovery data — so this must NOT
            // also delete it by hand, which would be the second deletion path
            // GTK4Rs/AP-108/GEP-25 warn about.
            super::reload::discard_recovery(&w);
            dismiss_recovery_toast(&w);
        }
    ));
    (toast, label)
}

/// Build the floating **backing-loss** prompt: the file behind this document was
/// truncated or deleted, so the buffer is now its only copy, and Save puts it back.
///
/// **Why a prompt and not just the status line.** The loss already has a persistent
/// status-bar line, and that line NAMES the remedy ("save to restore it") without
/// offering it. This is the actionable surface: two surfaces, one fact, different jobs
/// — the line states the condition for as long as it holds, the prompt carries the
/// control. That division is the Derived-view CAM's shape rather than a duplication,
/// and it is why this toast must never grow a second copy of the *condition* logic:
/// both derive from `backing_loss` and nothing else.
///
/// **Save is the ACTION, not a handler.** The button binds `win.save` by name, so its
/// sensitivity is GTK's to drive from the one `SimpleAction` every other Save surface
/// uses (POLICY § single source of truth). Wiring a click handler here would be a
/// second Save path that could diverge from the menu's — and it would have to
/// re-derive an enablement rule `save_enabled` already owns, which is precisely the
/// rule that makes Save live for a clean buffer over a lost file.
///
/// Contrast the recovery prompt above, whose Keep/Discard are genuinely not actions
/// and so are hand-wired correctly.
pub(super) fn make_backing_loss_toast(window: &ApplicationWindow) -> (gtk::Box, Label) {
    let (toast, label, buttons) = build_prompt(Icon::DialogWarning.name(), "");

    let save = gtk::Button::with_label("Save");
    save.add_css_class("suggested-action");
    save.set_action_name(Some("win.save"));
    let dismiss = gtk::Button::with_label("Dismiss");
    buttons.append(&save);
    buttons.append(&dismiss);

    dismiss.connect_clicked(glib::clone!(
        #[weak(rename_to = w)]
        window,
        move |_| {
            // Retires the PROMPT, never the protection. The buffer is still the only
            // copy, so the ⚠ badge, the close prompt and the crash-recovery snapshot
            // all stay — they derive from `backing_loss`, which this does not touch.
            // Same rule as the conflict prompt's Dismiss: answering a question must
            // never quietly reduce what is guarding the document.
            if let Some(st) = state(&w) {
                st.suppress_backing_toast.set(true);
                st.chrome().backing_loss_toast.set_visible(false);
            }
            // The recovery notice waits behind this prompt (TDD 22.8).
            sync_recovery_toast(&w);
        }
    ));
    (toast, label)
}

/// Show or hide the backing-loss prompt for `window`'s active tab.
///
/// Derived from `backing_loss` ALONE — never from a monitor event — so a loss that was
/// never concluded (a file gone only for the instant of somebody's rename-over) cannot
/// raise a prompt any more than it can raise the status line (TDD 3.4, 3.5). One bound,
/// both surfaces.
///
/// Called on every tab switch as well as whenever the loss changes, because the widget
/// is window-shared while the state it reports is per tab — the same obligation
/// [`sync_recovery_toast`] carries, for the same reason.
pub(crate) fn sync_backing_loss_toast(window: &ApplicationWindow) {
    apply_backing_loss_toast(window);
    // The recovery notice stands down while this prompt is up, and takes the corner
    // back when it goes, so it is re-derived with every change here.
    sync_recovery_toast(window);
}

fn apply_backing_loss_toast(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    let chrome = st.chrome();
    let Some(loss) = st.backing_loss.get() else {
        // The file is back. Retire the suppression with the condition, so a LATER loss
        // raises a fresh prompt instead of being swallowed by an answer the user gave
        // about a different event.
        st.suppress_backing_toast.set(false);
        chrome.backing_loss_toast.set_visible(false);
        return;
    };
    // Every toast is bottom-end aligned in one overlay, so two visible at once would
    // sit on top of each other. The conflict prompt wins while it is up: it asks about
    // content that would be DISCARDED by the wrong answer, which is the more
    // consequential question, and it retires by itself. This one returns on the next
    // sync once that is answered.
    if st.suppress_backing_toast.get() || chrome.conflict_toast.is_visible() {
        chrome.backing_loss_toast.set_visible(false);
        return;
    }
    chrome.backing_loss_toast_label.set_text(loss.prompt());
    super::chrome_fit::apply_visible_area_inset(&chrome.backing_loss_toast, TOAST_MARGIN_END);
    chrome.backing_loss_toast.set_visible(true);
}

/// Clear the recovery notice for the active tab and hide the shared widget.
fn dismiss_recovery_toast(window: &ApplicationWindow) {
    if let Some(st) = state(window) {
        st.recovered_at.set(None);
        st.chrome().recovery_toast.set_visible(false);
    }
}

/// Show the recovery prompt for `window`'s active tab, if that tab has one outstanding.
///
/// Called both when a recovery is first applied and on every tab switch, since the widget
/// is window-shared while the state it reports is per tab.
pub(crate) fn sync_recovery_toast(window: &ApplicationWindow) {
    let Some(st) = state(window) else { return };
    let chrome = st.chrome();
    // A recovery notice is a statement about *unsaved* recovered content, so the moment
    // the document stops being dirty — saved, reverted, reloaded — it retires itself.
    //
    // Not a tidiness rule: a stale notice here is actively dangerous, because its
    // "Discard recovery" button reverts the tab to what is on disk. Left standing after
    // a save, that button would throw away work the user had just committed, while the
    // label went on describing a recovery that no longer has anything to do with what
    // they are looking at. Found by the Derived-view CAM's column B (persistence
    // events), which is exactly the class the happy path hides.
    if !st.is_dirty() {
        st.recovered_at.set(None);
    }
    let Some(when) = st.recovered_at.get() else {
        chrome.recovery_toast.set_visible(false);
        return;
    };
    // Every toast is bottom-end aligned in one overlay, and the conflict prompt takes
    // the corner while it is up — the rule the backing-loss prompt already follows,
    // for the same reason. Recovered work over a file that changed since the crash
    // raises both (TDD 22.7), and drawn second this one covered the conflict prompt
    // entirely: the reader was not told the file had changed until they had answered
    // Keep, and a Save in the meantime went ahead. The notice is not lost, only
    // deferred — `recovered_at` still holds it, and answering the conflict re-syncs it.
    // The backing-loss prompt takes it too: recovered work whose file was deleted
    // raises both, and drawn one over the other the recovery's buttons were unreachable.
    if chrome.conflict_toast.is_visible() || chrome.backing_loss_toast.is_visible() {
        chrome.recovery_toast.set_visible(false);
        return;
    }
    let stamp = glib::DateTime::from_unix_local(when)
        .and_then(|d| d.format("%H:%M"))
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "an earlier session".to_string());
    chrome
        .recovery_toast_label
        .set_text(&format!("Recovered unsaved changes from {stamp}."));
    super::chrome_fit::apply_visible_area_inset(&chrome.recovery_toast, TOAST_MARGIN_END);
    chrome.recovery_toast.set_visible(true);
}

/// Build the shared, button-less info notice (TDD §5.4). Its icon and text are set
/// per notice by [`show_info_toast`]; it starts hidden and unlabelled.
pub(super) fn make_info_toast() -> winstate::InfoToast {
    let (widget, icon, label) = build_toast_shell(Icon::ViewRefresh.name(), "");
    // Felt only where the notice would otherwise reach the left edge.
    widget.set_margin_start(PROMPT_SPACING);
    icon.set_valign(gtk::Align::Start);
    // A sentence is shown whole (TDD 25.14). Only past the last line does it shorten, so
    // that no list of patterns can outgrow the window; the status bar has the whole text.
    wrap_lines(&label);
    label.set_lines(INFO_TOAST_MAX_LINES);
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    winstate::InfoToast::new(widget, icon, label)
}

/// Show the shared info notice AND announce the same thing in the status bar.
///
/// Both, not either: the visual toast fades, but the status label carries
/// `GTK_ACCESSIBLE_ROLE_STATUS`, so the status push is what a screen reader announces
/// (aria-live=polite) — TDD 16.3. The push is ephemeral (a timed
/// self-pop by `ctx`), leaving the persistent base message ("Unsaved changes" / "")
/// untouched underneath.
pub(super) fn show_info_toast(
    window: &ApplicationWindow,
    icon_name: &str,
    toast_text: &str,
    status_text: &str,
) {
    let Some(st) = state(window) else { return };
    // Keep the bottom-right notice on screen when the toolbar min-width
    // has forced the window wider than the monitor. `TOAST_MARGIN_END` is the shell's
    // designed inset (build_toast_shell); the helper adds only the overflow, so this
    // is a no-op on any normal-width display.
    super::chrome_fit::apply_visible_area_inset(st.chrome().info_toast.widget(), TOAST_MARGIN_END);
    st.chrome()
        .info_toast
        .show(icon_name, toast_text, time_to_read(toast_text));
    // Through the chrome, never re-resolved through the window/tab at fire time:
    // the handle must be retracted from the stack that issued it. See
    // `WindowChrome::push_timed_notice`.
    st.chrome().push_info_notice(status_text, INFO_STATUS_TIME);
}

/// The crash-recovery safety net has stopped working for this document.
///
/// Deliberately worded around the *net*, not the document: the user's file is untouched
/// and still saveable, and telling someone mid-edit that a save failed when it did not is
/// worse than silence. Shown once per transition into the failed state — the persistent
/// half of the report is the status-bar entry `window::swap` pushes alongside it, which
/// stays up for as long as the condition lasts.
pub(super) fn show_swap_failure_toast(window: &ApplicationWindow) {
    show_info_toast(
        window,
        Icon::DialogWarning.name(),
        "Unsaved changes are not being backed up.",
        "Unsaved changes are not being backed up",
    );
}

/// File patterns on the command line matched nothing (TDD 8.18): say which, in the
/// window the launch opened or brought forward. A timed notice, CAM Status-notice row 3.
pub(crate) fn show_unmatched_patterns_notice(window: &ApplicationWindow, patterns: &[String]) {
    if patterns.is_empty() {
        return;
    }
    let list = patterns.join(", ");
    show_info_toast(
        window,
        Icon::DialogWarning.name(),
        &format!("No files match {list}."),
        &format!("No files match {list}"),
    );
}

/// Something found while starting: the reader's keymap was not read, or some of its entries
/// were not applied (TDD 28.5; the text quotes nothing from the file, which the log does,
/// escaped); or the state folder is not used (Windows, as administrator). One notice, in the
/// window in front, shown as plain text. A timed notice, CAM Status-notice row 3.
/// `detail`, for the status bar, may be longer than the notice has room for.
pub(crate) fn show_startup_notice(window: &ApplicationWindow, notice: &str, detail: &str) {
    show_info_toast(
        window,
        Icon::DialogWarning.name(),
        notice,
        detail.trim_end_matches('.'),
    );
}

/// A clean reload just replaced the content under the user — flag it (TDD 5.4).
pub(super) fn show_reload_toast(window: &ApplicationWindow) {
    show_info_toast(
        window,
        Icon::ViewRefresh.name(),
        "File reloaded from disk.",
        "File reloaded",
    );
}

/// Confirm a successful write. Save is otherwise *silent* on success — the only
/// feedback is the unsaved indicator clearing, which is an absence, and absences are
/// easy to miss. Save As additionally renames the tab and title, but plain Save over
/// an unchanged-looking document had no positive acknowledgement at all.
pub(super) fn show_saved_toast(window: &ApplicationWindow) {
    show_info_toast(
        window,
        Icon::DocumentSave.name(),
        "File saved.",
        "File saved",
    );
}

/// Report why an export, or an import, produced nothing (TDD 25.14). One that worked is
/// `exporttoast`'s to report.
///
/// Takes the chrome rather than the window, because an export's completion lands
/// later and the notice must be retracted from the stack that issued it. Re-resolving
/// a stack through the tab at fire time answers "which window does this tab live in
/// *now*", which is a different question from "which stack owns this handle", and the
/// two diverge in exactly the cases the Status-notice CAM exists for (columns B/C).
pub(super) fn show_export_toast(chrome: &std::rc::Rc<winstate::WindowChrome>, text: &str) {
    super::chrome_fit::apply_visible_area_inset(chrome.info_toast.widget(), TOAST_MARGIN_END);
    chrome
        .info_toast
        .show(Icon::DocumentSaveAs.name(), text, time_to_read(text));
    chrome.push_timed_notice(text, INFO_STATUS_TIME.max(time_to_read(text)));
}

#[cfg(test)]
mod time_tests {
    use super::*;

    /// TDD 5.4, 25.14. Mutations: every notice given the short time; no end to a long one.
    #[test]
    fn a_notice_stays_as_long_as_its_text_takes_to_read() {
        assert_eq!(time_to_read("File reloaded from disk."), INFO_TOAST_TIME);
        let failure = "x".repeat(INFO_TOAST_CHARS + 100);
        assert_eq!(
            time_to_read(&failure),
            INFO_TOAST_TIME + TIME_PER_CHAR * 100
        );
        assert_eq!(time_to_read(&"x".repeat(5000)), INFO_TOAST_MOST);
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// **A long info notice wraps instead of growing past the window.** Measured, not
    /// read off its properties: past a line's most a notice stops asking for more width, so
    /// a 3000-character one asks for no more than a 1000-character one and can never spill
    /// past the window's left edge with its icon cut off. Mutation: without the widest
    /// line, the longer notice asks for about three times the width.
    #[gtktest::test]
    fn a_long_info_notice_stops_growing_at_the_cap() {
        let _teardown = crate::window::testkit::Teardown::new();
        let toast = make_info_toast();
        let natural = |text: &str| {
            toast.show(Icon::DialogWarning.name(), text, Duration::from_secs(60));
            toast.widget().measure(gtk::Orientation::Horizontal, -1).1
        };
        let short = natural("File saved.");
        let long = natural(&"x".repeat(1000));
        let longer = natural(&"x".repeat(3000));
        assert!(short < long, "precondition: a short notice is narrower");
        assert_eq!(
            longer, long,
            "a notice past the cap must not keep growing: 1000 chars {long} px, 3000 chars \
             {longer} px"
        );
    }
}
