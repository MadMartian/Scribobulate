//! What each order of events leaves this session in, and what it has said.

use super::*;

#[derive(Clone, Copy, Debug)]
enum Event {
    Ask,
    Close,
    GoOn,
    /// The update is told to be over.
    Over,
    Cancel,
    /// Cancel on a notice left up from an update that has ended.
    StaleCancel,
    Quit,
    QuitCalledOff,
    /// A window opened from outside outlives the quit.
    QuitOutlived,
    /// The system ends the application, or the Manager is lost.
    System,
    Departed,
}

use Event::*;

fn happens(event: Event, app: &gtk::Application) {
    let under_way = || UNDER.set(crate::app::update::theirs(NEW).map(|new| (new, 0, Step::Asking)));
    match event {
        Ask => ask(app),
        Close => close(),
        GoOn => {
            go_on();
            over();
        }
        Over => over(),
        Cancel => {
            under_way();
            cancel();
        }
        StaleCancel => cancel(),
        Quit => {
            reader_quits();
            crate::session::freeze_while(|| true);
        }
        QuitCalledOff => {
            crate::session::thaw();
            quit_called_off();
        }
        QuitOutlived => {
            crate::session::thaw();
            tick(app);
        }
        System => system_is_closing(),
        Departed => departed(false),
    }
}

fn part() -> &'static str {
    PART.with_borrow(|part| match part {
        Part::Idle => "idle",
        Part::Asked(_) => "asked",
        Part::Closing(_) => "closing",
        Part::Quitting(_) => "quitting",
        Part::Refused => "refused",
        Part::Ending(_) => "ending",
    })
}

/// The events, whether a question is up meanwhile, and what is left.
struct Order(&'static [Event], bool, &'static str, &'static [Say]);

const A: Say = Say::Asking;
const R: Say = Say::Ready;
const N: Say = Say::NotClosing;
const C: Say = Say::Cancel;
const Q: Say = Say::Quitting;

const ORDERS: &[Order] = &[
    Order(&[Ask], false, "asked", &[A, R]),
    Order(&[Ask, Close], false, "closing", &[A, R]),
    Order(&[Close], false, "refused", &[N]),
    Order(&[Ask, GoOn], false, "idle", &[A, R]),
    Order(&[Ask, GoOn], true, "idle", &[A]),
    Order(&[Ask, Close, GoOn], false, "idle", &[A, R]),
    Order(&[Ask, Cancel], false, "refused", &[A, R, C]),
    Order(&[Ask, Cancel], true, "refused", &[A, C]),
    Order(&[Ask, Close, Cancel], false, "refused", &[A, R, C, N]),
    Order(&[Cancel, Close], false, "refused", &[C, N]),
    Order(&[Cancel, Ask], false, "refused", &[C]),
    Order(&[Cancel, GoOn, Ask], false, "asked", &[C, A, R]),
    // Cancel that crossed the news that the version is installed.
    Order(&[Cancel, Over, Ask], false, "asked", &[C, A, R]),
    Order(&[StaleCancel, Ask], false, "asked", &[A, R]),
    Order(&[Ask, Quit], false, "quitting", &[A, R, A]),
    Order(&[Ask, Quit], true, "quitting", &[A, A]),
    Order(&[Ask, Close, Quit], false, "quitting", &[A, R]),
    Order(&[Quit], false, "idle", &[]),
    Order(&[Ask, Quit, Close], false, "refused", &[A, R, A, N]),
    Order(&[Ask, Quit, QuitCalledOff], false, "refused", &[A, R, A, N]),
    Order(
        &[Ask, Quit, QuitCalledOff, Close],
        false,
        "refused",
        &[A, R, A, N, N],
    ),
    Order(&[Ask, Quit, QuitOutlived], false, "refused", &[A, R, A, N]),
    Order(&[Ask, Quit, GoOn], false, "idle", &[A, R, A]),
    Order(&[Ask, Quit, Cancel], false, "refused", &[A, R, A, C]),
    Order(&[Ask, System], false, "ending", &[A, R, N]),
    Order(&[System, Ask], false, "ending", &[]),
    Order(&[Ask, System, GoOn], false, "ending", &[A, R, N]),
    Order(&[Ask, Quit, System], false, "ending", &[A, R, A]),
    Order(&[Ask, Departed], false, "idle", &[A, R, Q]),
    Order(&[Ask, Quit, Departed], false, "idle", &[A, R, A, Q]),
    Order(&[System, Departed], false, "idle", &[]),
];

/// TDD 32.15, 32.33. Mutations: a refusal forgotten before the `go-on`; a `ready` not taken
/// back by a quit; a quit that a window outlives left unanswered; a Cancel heeded with no
/// update under way; a refusal kept though the update is over.
#[gtktest::test]
fn each_order_of_events_leaves_the_session_as_it_should_and_says_what_it_should() {
    for (number, Order(events, is_edited, left, said)) in ORDERS.iter().enumerate() {
        updating(&format!("updating.order{number}"), |updating| {
            let _edited = updating.window(*is_edited);
            let row = format!("{events:?}, edited: {is_edited}");
            for event in *events {
                happens(*event, &updating.rig.app);
            }
            assert_eq!(part(), *left, "{row}");
            // What was said before it has arrived once this has.
            managerlink::say(&Say::Check);
            updating.manager.hears(Say::Check, 1);
            let mut heard = updating.manager.heard();
            heard.retain(|say| *say != Say::Check);
            assert_eq!(heard, *said, "{row}");
            crate::session::thaw();
        });
    }
}
