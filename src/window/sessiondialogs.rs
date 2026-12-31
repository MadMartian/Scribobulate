//! What Sessions ▸ Save As shows: the name asked for, the question before a closed session is
//! replaced, and why the session was not saved. What it does is `app::rebind`'s.

use super::*;
use std::future::Future;
use std::task::{Poll, Waker};

/// Ask for a session's name. `refusal` says, for each text typed, why it cannot be one.
pub(crate) fn ask_session_name(
    window: &ApplicationWindow,
    current: &str,
    refusal: impl Fn(&str) -> Result<(), String> + 'static,
    on_name: impl Fn(&str) + 'static,
) {
    input_form(
        window,
        "Save Session As",
        &[("Name", current.to_owned())],
        FieldExtras {
            validate: Some(LiveValidate {
                field: 0,
                check: Box::new(refusal),
            }),
            ..Default::default()
        },
        "Save",
        0,
        move |_, values| {
            if let Some(name) = values.first() {
                on_name(name);
            }
        },
    );
}

/// The reader's answer to a yes-or-no question. No answer, its window having gone, is no.
#[derive(Default)]
struct Answer {
    given: Cell<Option<bool>>,
    waiting: Cell<Option<Waker>>,
}

/// Gives the answer; dropped without one, it gives no.
struct Answering(Rc<Answer>);

impl Answering {
    fn give(&self, yes: bool) {
        if self.0.given.get().is_none() {
            self.0.given.set(Some(yes));
            if let Some(waker) = self.0.waiting.take() {
                waker.wake();
            }
        }
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.give(false);
    }
}

/// Ask whether the closed session `name`, which holds the unsaved work of `unsaved`
/// documents, may be replaced (TDD 33.6).
pub(crate) fn ask_to_replace_session(
    window: &ApplicationWindow,
    name: &str,
    unsaved: usize,
) -> impl Future<Output = bool> {
    let work = match unsaved {
        0 => String::new(),
        1 => " It also holds unsaved work in one document, which will be lost.".to_owned(),
        n => format!(" It also holds unsaved work in {n} documents, which will be lost."),
    };
    let answer = Rc::new(Answer::default());
    let answering = Answering(Rc::clone(&answer));
    let dialog = confirm_dialog(
        window,
        gtk::MessageType::Warning,
        &format!("Replace the session “{name}”?"),
        &format!(
            "A session with that name exists and is closed. This one will take its place, and \
             the windows it remembers will be forgotten.{work}"
        ),
        &[
            ("_Cancel", ResponseType::Cancel),
            ("_Replace", ResponseType::Accept),
        ],
        ResponseType::Cancel,
        move |_, response| answering.give(response == ResponseType::Accept),
    );
    // GTK leaves it up otherwise, and the session it asks about claimed. Its handler, and the
    // answer with it, go when it does.
    dialog.set_destroy_with_parent(true);
    std::future::poll_fn(move |cx| match answer.given.get() {
        Some(yes) => Poll::Ready(yes),
        None => {
            answer.waiting.set(Some(cx.waker().clone()));
            Poll::Pending
        }
    })
}

/// Say why the session was not saved as `name`.
pub(crate) fn say_session_not_saved(window: &ApplicationWindow, name: &str, why: &str) {
    confirm_dialog(
        window,
        gtk::MessageType::Error,
        &format!("The session was not saved as “{name}”"),
        why,
        &[("_Close", ResponseType::Close)],
        ResponseType::Close,
        |_, _| {},
    );
}
