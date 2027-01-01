//! The persistent prompts at every width of the window, with the app's theme sheets
//! installed: their padding and borders are part of what has to fit.

use super::testkit::{
    new_window_sized, resize_until_reached, test_app_suffixed, Teardown, ThemeSheet,
};
use super::*;
use crate::testpump::{drain_for, until, Clock};
use std::time::Duration;

const HEIGHT: i32 = 700;
const WIDE: i32 = 1000;
/// How far apart the widths looked at between the narrowest and [`WIDE`] are.
const STEP: usize = 16;

/// The text of every toast `percent` of its size, for as long as it lives.
struct TextSize(gtk::CssProvider);

impl TextSize {
    fn new(percent: u32) -> Self {
        let provider = gtk::CssProvider::new();
        provider.load_from_data(&format!(".conflict-toast {{ font-size: {percent}%; }}"));
        let display = gtk::gdk::Display::default().expect("a display");
        let priority = gtk::STYLE_PROVIDER_PRIORITY_USER;
        gtk::style_context_add_provider_for_display(&display, &provider, priority);
        Self(provider)
    }
}

impl Drop for TextSize {
    fn drop(&mut self) {
        let display = gtk::gdk::Display::default().expect("a display");
        gtk::style_context_remove_provider_for_display(&display, &self.0);
    }
}

/// Every icon, text and button under `root`.
fn parts(root: &gtk::Widget, out: &mut Vec<gtk::Widget>) {
    if root.is::<gtk::Button>() || root.is::<Label>() || root.is::<gtk::Image>() {
        out.push(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        parts(&widget, out);
        child = widget.next_sibling();
    }
}

/// The space between a prompt's message and its buttons.
const PROMPT_GAP: i32 = 10;

/// The most lines a prompt's text may take: more is a column a word wide.
const MOST_LINES: i32 = 5;

/// What is wrong with how `prompt` lies in `window`: a part outside it, a text cut, a
/// button over another or not where a click reaches it.
fn faults(prompt: &gtk::Box, window: &ApplicationWindow) -> Vec<String> {
    let bounds = |widget: &gtk::Widget| {
        let b = widget.compute_bounds(window).expect("in the window");
        (b.x(), b.y(), b.x() + b.width(), b.y() + b.height())
    };
    let (width, height) = (window.width() as f32, window.height() as f32);
    let mut all = vec![prompt.clone().upcast()];
    parts(prompt.upcast_ref(), &mut all);
    let mut faults = Vec::new();
    let mut buttons: Vec<(f32, f32, f32, f32)> = Vec::new();
    for part in &all {
        let (left, top, right, bottom) = bounds(part);
        if left < 0.0 || top < 0.0 || right > width || bottom > height {
            faults.push(format!(
                "{} at {left},{top} to {right},{bottom} in {width}x{height}",
                part.type_()
            ));
        }
        // A button's caption is one of the parts; its own text is checked there.
        if let Some(label) = part.downcast_ref::<Label>() {
            let (text_width, text_height) = label.layout().pixel_size();
            if text_width > label.width() || text_height > label.height() {
                faults.push(format!("{:?} is cut", label.text()));
            }
            // A button's own caption is one line or wraps to the button.
            let lines = label.layout().line_count();
            if lines > MOST_LINES {
                faults.push(format!("{:?} takes {lines} lines", label.text()));
            }
        }
        if part.is::<gtk::Button>() {
            let middle = window.pick(
                f64::from((left + right) / 2.0),
                f64::from((top + bottom) / 2.0),
                // Save is off in this window, which has nothing to save.
                gtk::PickFlags::INSENSITIVE,
            );
            if !middle.is_some_and(|hit| hit == *part || hit.is_ancestor(part)) {
                faults.push("a click misses a button".to_owned());
            }
            if buttons
                .iter()
                .any(|o| right > o.0 && left < o.2 && bottom > o.1 && top < o.3)
            {
                faults.push("one button over another".to_owned());
            }
            buttons.push((left, top, right, bottom));
        }
    }
    if buttons.len() != 2 {
        faults.push(format!("{} buttons", buttons.len()));
    }
    faults
}

/// TDD 9.38, 3.5, 22.3: each prompt is whole at the window's least width, in normal text and
/// in a quarter larger, with the outline shut and open, and none widens that least width.
#[gtktest::test]
fn every_prompt_is_whole_in_the_narrowest_window() {
    let _teardown = Teardown::new();
    let _app_sheet = ThemeSheet::of_the_app();
    let _sheet = ThemeSheet::install(&crate::theme::active());
    let app = test_app_suffixed("promptnarrow");
    let window = new_window_sized(&app, "IT", "text\n", MIN_WINDOW_WIDTH, HEIGHT);
    window.present();
    until(Clock::Frame, "the window to be narrow", || {
        window.width() == MIN_WINDOW_WIDTH
    });
    let chrome = winstate::chrome(&window).expect("chrome");
    chrome
        .recovery_toast_label
        .set_text("Recovered unsaved changes from 14:32.");
    let losses = [
        winstate::BackingLoss::Deleted,
        winstate::BackingLoss::Truncated,
    ];
    let mut found = Vec::new();
    for (percent, sidebar) in [(100, false), (125, false), (100, true), (125, true)] {
        change_action_state(&window, "outline", &sidebar.to_variant());
        let _size = TextSize::new(percent);
        let mut check = |what: &str, prompt: &gtk::Box| {
            prompt.set_visible(true);
            until(Clock::Frame, "the prompt to be laid out", || {
                prompt.is_mapped() && prompt.width() > 0
            });
            drain_for(Clock::Frame, Duration::from_millis(100));
            assert_eq!(
                window.measure(gtk::Orientation::Horizontal, -1).0,
                MIN_WINDOW_WIDTH,
                "{what} sets the window's floor"
            );
            for fault in faults(prompt, &window) {
                found.push(format!("{percent}%, sidebar {sidebar}, {what}: {fault}"));
            }
            prompt.set_visible(false);
        };
        check("recovery", &chrome.recovery_toast);
        check("conflict", &chrome.conflict_toast);
        for loss in losses {
            chrome.backing_loss_toast_label.set_text(loss.prompt());
            check("backing loss", &chrome.backing_loss_toast);
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Whether the buttons of `prompt` are beside its message, which is checked to be what its
/// text (`one_line`: of one line at its widest) and the room call for, with the message
/// first and the row at the card's right edge.
fn is_beside(prompt: &gtk::Box, one_line: bool, what: &str, found: &mut Vec<String>) -> bool {
    let flow = prompt.first_child().expect("the message and its buttons");
    let message = flow.first_child().expect("the message");
    let buttons = flow.last_child().expect("the buttons");
    let bounds = |widget: &gtk::Widget| widget.compute_bounds(&flow).expect("in the prompt");
    let (said, answers) = (bounds(&message), bounds(&buttons));
    let natural = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Horizontal, -1).1;
    let fits = one_line && natural(&message) + PROMPT_GAP + natural(&buttons) <= flow.width();
    let beside = answers.y() < said.y() + said.height();
    if beside != fits {
        found.push(format!(
            "{what}: beside {beside}, but {} and {} in {}",
            natural(&message),
            natural(&buttons),
            flow.width()
        ));
    }
    if beside && answers.x() < said.x() + said.width() {
        found.push(format!("{what}: the buttons are over the message"));
    }
    if (answers.x() + answers.width() - flow.width() as f32).abs() > 1.0 {
        found.push(format!("{what}: the buttons are not at the right edge"));
    }
    let tallest = said.height().max(answers.height());
    if beside && flow.height() as f32 > tallest + 1.0 {
        found.push(format!(
            "{what}: {} high for parts of {tallest}",
            flow.height()
        ));
    }
    beside
}

/// Texts too long for one line at a prompt's widest, or broken by their writer.
const SEVERAL_LINES: [&str; 2] = [
    "Recovered unsaved changes from a time long enough ago to need a second line.",
    "File changed.\nOn disk.",
];

/// TDD 9.38: a prompt's buttons are to the right of its text where the text is of one line
/// and all of it fits, and under it in every other case, as the window is resized and the
/// text changes with the prompt up. The prompt is whole at every width.
#[gtktest::test]
fn a_prompts_buttons_are_beside_its_text_only_on_one_line() {
    let _teardown = Teardown::new();
    let _app_sheet = ThemeSheet::of_the_app();
    let _sheet = ThemeSheet::install(&crate::theme::active());
    let app = test_app_suffixed("promptbeside");
    let window = new_window_sized(&app, "IT", "text\n", WIDE, HEIGHT);
    window.present();
    let chrome = winstate::chrome(&window).expect("chrome");
    let recovered = "Recovered unsaved changes from 14:32.";
    chrome.recovery_toast_label.set_text(recovered);
    chrome
        .backing_loss_toast_label
        .set_text(winstate::BackingLoss::Deleted.prompt());
    // Whether each text is of one line, where that does not turn on the font. What surely
    // takes several is in `SEVERAL_LINES`.
    let prompts = [
        ("recovery", &chrome.recovery_toast, Some(true)),
        ("conflict", &chrome.conflict_toast, Some(true)),
        ("backing loss", &chrome.backing_loss_toast, None),
    ];
    for (_, prompt, _) in prompts {
        prompt.set_visible(true);
    }
    let mut found = Vec::new();
    let settle = |width: i32| resize_until_reached(&window, width, HEIGHT);
    for (percent, sidebar) in [(100, false), (125, false), (100, true), (125, true)] {
        change_action_state(&window, "outline", &sidebar.to_variant());
        let _size = TextSize::new(percent);
        settle(WIDE);
        let loss = chrome.backing_loss_toast_label.layout().line_count() == 1;
        let widths = (MIN_WINDOW_WIDTH..WIDE).step_by(STEP).chain([WIDE]);
        for width in widths.rev() {
            settle(width);
            for (name, prompt, known) in prompts {
                let one_line = known.unwrap_or(loss);
                let what = format!("{percent}%, sidebar {sidebar}, {width} px, {name}");
                let beside = is_beside(prompt, one_line, &what, &mut found);
                if width == WIDE && known.is_some_and(|one_line| beside != one_line) {
                    found.push(format!("{what}: beside {beside} in a wide window"));
                }
                if width == MIN_WINDOW_WIDTH && beside {
                    found.push(format!("{what}: beside in the narrowest window"));
                }
                // A click is aimed only where no other prompt lies over this one.
                for fault in faults(prompt, &window) {
                    if fault != "a click misses a button" {
                        found.push(format!("{what}: {fault}"));
                    }
                }
            }
        }
    }
    change_action_state(&window, "outline", &false.to_variant());
    settle(WIDE);
    let texts = SEVERAL_LINES.iter().map(|text| (*text, false));
    for (text, one_line) in texts.chain([(recovered, true)]) {
        chrome.recovery_toast_label.set_text(text);
        drain_for(Clock::Frame, Duration::from_millis(100));
        let beside = is_beside(&chrome.recovery_toast, one_line, text, &mut found);
        if beside != one_line {
            found.push(format!("{text:?}: beside {beside} in a wide window"));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// TDD 25.14, 9.38: the passing notice of a failure shows its whole sentence in a wide window
/// and in the narrowest, as its text grows and beside an open outline, and never widens that
/// least width. Only one too long for any window shortens (TDD 8.18), and it stays inside too.
/// Mutations: the text kept to one line; let narrow to a word a line; no most lines.
#[gtktest::test]
fn a_failures_passing_notice_is_whole_in_any_window() {
    let _teardown = Teardown::new();
    let _app_sheet = ThemeSheet::of_the_app();
    let _sheet = ThemeSheet::install(&crate::theme::active());
    let app = test_app_suffixed("failurenarrow");
    let window = new_window_sized(&app, "IT", "text\n", WIDE, HEIGHT);
    window.present();
    let chrome = winstate::chrome(&window).expect("chrome");
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    let sentences = [
        super::export::describe_export_error(&denied),
        crate::export::too_deep_to_export().to_string(),
    ]
    .map(|why| format!("Export failed — {why}"));
    let endless = format!("No files match {}", "/a/long/folder/*.md, ".repeat(200));
    let toast = chrome.info_toast.widget().clone();
    let mut found = Vec::new();
    for (percent, sidebar) in [(100, false), (125, false), (100, true), (125, true)] {
        change_action_state(&window, "outline", &sidebar.to_variant());
        let _size = TextSize::new(percent);
        for width in [WIDE, MIN_WINDOW_WIDTH] {
            resize_until_reached(&window, width, HEIGHT);
            for (text, fits) in sentences
                .iter()
                .map(|sentence| (sentence, true))
                .chain([(&endless, false)])
            {
                super::toast::show_export_toast(&chrome, text);
                until(Clock::Frame, "the notice to be laid out", || {
                    toast.is_mapped() && toast.width() > 0
                });
                drain_for(Clock::Frame, Duration::from_millis(100));
                let what = format!("{percent}%, sidebar {sidebar}, {width} px, {text:.40}");
                assert_eq!(
                    window.measure(gtk::Orientation::Horizontal, -1).0,
                    MIN_WINDOW_WIDTH,
                    "{what}: it sets the window's floor"
                );
                let mut all = vec![toast.clone().upcast()];
                parts(toast.upcast_ref(), &mut all);
                for part in &all {
                    let b = part.compute_bounds(&window).expect("in the window");
                    let (right, bottom) = (b.x() + b.width(), b.y() + b.height());
                    let (w, h) = (window.width() as f32, window.height() as f32);
                    if b.x() < 0.0 || b.y() < 0.0 || right > w || bottom > h {
                        found.push(format!("{what}: {} outside", part.type_()));
                    }
                }
                let label = all.iter().find_map(|part| part.downcast_ref::<Label>());
                let layout = label.expect("the text").layout();
                if layout.is_ellipsized() == fits {
                    found.push(format!("{what}: shortened {}", !fits));
                }
                chrome.info_toast.hide();
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
