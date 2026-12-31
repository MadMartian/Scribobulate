//! The editors that are connected, and which of them had a window last in front. A
//! connection says nothing about whether a session is open: the locks do
//! (`resident.rs`).
//!
//! **What a Manager that runs as administrator withholds is decided here** (TDD 33.23,
//! 33.24). Only an editor that runs so too may update, is offered it, or is started again:
//! an ordinary one could otherwise install, or come back, with those rights unasked. An
//! ordinary Manager treats every editor alike.

use std::collections::BTreeMap;
use std::io;

use sessions::messages::{Editor, FromEditor, Notice, Say, Tell, Who};
use sessions::SessionName;
use updater::platform::update::Platform;

use crate::resident::{EVERYDAY, LOG_TARGET};

/// What can be told something: an editor's connection.
pub(crate) trait Told {
    /// Without ever waiting. An error means the connection is of no more use.
    fn tell(&self, tell: &Tell) -> io::Result<()>;
    /// Whether it runs as administrator, by the system's word and never its own.
    fn is_elevated(&self) -> bool;
}

impl Told for Editor {
    fn tell(&self, tell: &Tell) -> io::Result<()> {
        Editor::tell(self, tell)
    }

    fn is_elevated(&self) -> bool {
        Editor::is_elevated(self)
    }
}

pub(crate) struct Editors<C> {
    joined: BTreeMap<u64, Joined<C>>,
    /// Those whose window came to the front, the last one last.
    front: Vec<u64>,
    /// Whether this Manager runs as administrator.
    elevated: bool,
    /// Whether it has rights the user's ordinary programs lack.
    outranks_the_user: bool,
}

struct Joined<C> {
    who: Who,
    connection: C,
    /// Asked of the connection once, as it joined.
    elevated: bool,
    /// A line of its own was not understood, and the log has said so.
    refused: bool,
    quitting: bool,
}

/// How the log names an editor.
fn named(who: &Who) -> String {
    match who {
        Who::Everyday => format!("session {EVERYDAY}"),
        Who::Named(name) => format!("session {}", name.key()),
        Who::Separate => "a separate copy".to_owned(),
    }
}

impl<C: Told> Editors<C> {
    pub(crate) fn new() -> Self {
        Self {
            joined: BTreeMap::new(),
            front: Vec::new(),
            elevated: false,
            outranks_the_user: false,
        }
    }

    /// The editors of a Manager that runs on `platform`.
    pub(crate) fn under(platform: &Platform) -> Self {
        Self {
            elevated: platform.is_elevated(),
            outranks_the_user: platform.outranks_the_user(),
            ..Self::new()
        }
    }

    /// Whether this Manager changes sessions (`managing.rs` says which does not).
    pub(crate) fn may_change_sessions(&self) -> bool {
        !self.outranks_the_user
    }

    /// The connected editor that has the session `name`: the newest, where an older
    /// connection has yet to end.
    pub(crate) fn of_the_session(&self, name: &SessionName) -> Option<u64> {
        let mut joined = self.joined.iter().rev();
        joined
            .find(|(_, editor)| crate::managing::is(&editor.who, name))
            .map(|(id, _)| *id)
    }

    /// The editor of `session`, the everyday one being `None`, that joined last.
    pub(crate) fn of(&self, session: &crate::restart::Session) -> Option<u64> {
        let mut joined = self.joined.iter().rev();
        joined
            .find(|(_, editor)| crate::managing::is_the(&editor.who, session))
            .map(|(id, _)| *id)
    }

    /// The names of the sessions that are connected, as typed: one that has saved nothing yet
    /// has its name nowhere else.
    pub(crate) fn names(&self) -> Vec<SessionName> {
        let all = self.joined.values().map(|editor| &editor.who);
        all.filter_map(|who| match who {
            Who::Named(name) => Some(name.clone()),
            Who::Everyday | Who::Separate => None,
        })
        .collect()
    }

    /// Whether `id` may have an update installed by this Manager.
    pub(crate) fn may_update(&self, id: u64) -> bool {
        !self.elevated || self.is_elevated(id)
    }

    /// Whether `id` is connected and runs as administrator.
    pub(crate) fn is_elevated(&self, id: u64) -> bool {
        self.joined.get(&id).is_some_and(|editor| editor.elevated)
    }

    /// Whether this Manager may start again a session whose editor did, or did not, run as
    /// administrator.
    pub(crate) fn may_start_again(&self, was_elevated: bool) -> bool {
        !self.elevated || was_elevated
    }

    /// `tell` as an editor that is, or is not, elevated is to hear it.
    fn suited(&self, elevated: bool, tell: Tell) -> Tell {
        if !self.elevated {
            return tell;
        }
        Tell::Notice(match tell {
            Tell::Notice(Notice::Updatable { version, size }) if elevated => {
                Notice::UpdatableToClose { version, size }
            }
            // The release page, which is all it is offered.
            Tell::Notice(Notice::Updatable { version, .. }) => Notice::Available(version),
            Tell::Notice(Notice::Leaving(version)) => Notice::LeavingToClose(version),
            other => return other,
        })
    }

    /// `id` is new with every connection.
    pub(crate) fn join(&mut self, id: u64, who: Who, connection: C) {
        log::info!(target: LOG_TARGET, "{}: editor joined", named(&who));
        let joined = Joined {
            who,
            elevated: connection.is_elevated(),
            connection,
            refused: false,
            quitting: false,
        };
        self.joined.insert(id, joined);
    }

    /// What `id` asked for, if anything: that its window is in front is noted here.
    pub(crate) fn hear(&mut self, id: u64, heard: FromEditor) -> Option<Say> {
        // One let go may still be heard from.
        let editor = self.joined.get_mut(&id)?;
        match heard {
            FromEditor::Said(Say::Front) => {
                self.front.retain(|other| *other != id);
                self.front.push(id);
            }
            FromEditor::Said(said) => {
                editor.quitting |= said == Say::Quitting;
                log::debug!(target: LOG_TARGET, "{}: said {said:?}", named(&editor.who));
                return Some(said);
            }
            FromEditor::Refused => {
                if !std::mem::replace(&mut editor.refused, true) {
                    log::warn!(
                        target: LOG_TARGET,
                        "{}: a line that is not understood was dropped",
                        named(&editor.who)
                    );
                }
            }
            FromEditor::Gone => self.forget(id),
        }
        None
    }

    /// Whether `id` has said that it ends of its own accord.
    pub(crate) fn is_quitting(&self, id: u64) -> bool {
        self.joined.get(&id).is_some_and(|editor| editor.quitting)
    }

    pub(crate) fn is_connected(&self, id: u64) -> bool {
        self.joined.contains_key(&id)
    }

    /// Whether `id` is connected and holds a session.
    pub(crate) fn is_session(&self, id: u64) -> bool {
        self.joined
            .get(&id)
            .is_some_and(|editor| editor.who != Who::Separate)
    }

    /// Whether any editor with a session is connected.
    pub(crate) fn has_session(&self) -> bool {
        self.joined
            .values()
            .any(|editor| editor.who != Who::Separate)
    }

    /// Who `id` is, while connected.
    pub(crate) fn who(&self, id: u64) -> Option<&Who> {
        self.joined.get(&id).map(|editor| &editor.who)
    }

    pub(crate) fn ids(&self) -> Vec<u64> {
        self.joined.keys().copied().collect()
    }

    fn forget(&mut self, id: u64) {
        if let Some(editor) = self.joined.remove(&id) {
            log::info!(target: LOG_TARGET, "{}: editor gone", named(&editor.who));
        }
        self.front.retain(|other| *other != id);
    }

    /// The editor to give news to: one this Manager may update before one it may only point
    /// to the release page, and of those the one whose window was last in front, or else any
    /// that is connected. Never a separate copy, which is asked nothing.
    pub(crate) fn recipient(&self) -> Option<u64> {
        let by_front = || self.front.iter().rev().chain(self.joined.keys()).copied();
        let sessions = || by_front().filter(|id| self.is_session(*id));
        sessions()
            .find(|id| self.may_update(*id))
            .or_else(|| sessions().next())
    }

    /// Tell one editor, letting it go if it cannot be told.
    pub(crate) fn tell(&mut self, id: u64, tell: &Tell) {
        let Some(editor) = self.joined.get(&id) else {
            return;
        };
        let tell = self.suited(editor.elevated, tell.clone());
        if let Err(e) = editor.connection.tell(&tell) {
            log::warn!(target: LOG_TARGET, "{}: cannot be told: {e}", named(&editor.who));
            self.forget(id);
        }
    }

    pub(crate) fn tell_all(&mut self, tell: &Tell) {
        for id in self.ids() {
            self.tell(id, tell);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    #[derive(Clone, Default)]
    struct Fake {
        told: Rc<RefCell<Vec<Tell>>>,
        deaf: bool,
        elevated: bool,
    }

    impl Told for Fake {
        fn tell(&self, tell: &Tell) -> io::Result<()> {
            if self.deaf {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            self.told.borrow_mut().push(tell.clone());
            Ok(())
        }

        fn is_elevated(&self) -> bool {
            self.elevated
        }
    }

    fn joined(ids: &[u64]) -> (Editors<Fake>, Vec<Fake>) {
        let mut editors = Editors::new();
        let fakes: Vec<Fake> = ids
            .iter()
            .map(|id| {
                let fake = Fake::default();
                editors.join(*id, Who::Everyday, fake.clone());
                fake
            })
            .collect();
        (editors, fakes)
    }

    fn last(editors: &Editors<Fake>) -> Option<u64> {
        editors.front.last().copied()
    }

    fn front(editors: &mut Editors<Fake>, id: u64) {
        editors.hear(id, FromEditor::Said(Say::Front));
    }

    /// TDD 33.18: the Manager ends under no editor of a session. Mutations: a separate
    /// copy counted; one that has gone still counted.
    #[test]
    fn a_session_is_there_while_its_editor_is_connected() {
        let (mut editors, _fakes) = joined(&[1]);
        editors.join(2, Who::Separate, Fake::default());
        assert!(editors.has_session());
        editors.hear(1, FromEditor::Gone);
        assert!(!editors.has_session());
    }

    /// Mutations: the first to say so kept as the front one; one that has gone, or never
    /// joined, left there; the one before it forgotten.
    #[test]
    fn the_front_editor_is_the_last_to_say_so_of_those_connected() {
        let (mut editors, _fakes) = joined(&[1, 2, 3]);
        assert_eq!(last(&editors), None);
        front(&mut editors, 2);
        front(&mut editors, 1);
        assert_eq!(last(&editors), Some(1));
        front(&mut editors, 2);
        front(&mut editors, 9);
        assert_eq!(last(&editors), Some(2));
        editors.hear(2, FromEditor::Gone);
        assert_eq!(last(&editors), Some(1));
        front(&mut editors, 2);
        assert_eq!(
            last(&editors),
            Some(1),
            "one that has gone says nothing more"
        );
    }

    /// Mutations: one told in place of all, or all in place of one; one that cannot be
    /// told kept.
    #[test]
    fn one_or_all_are_told_and_one_that_cannot_be_is_let_go() {
        let (mut editors, fakes) = joined(&[1, 2]);
        editors.tell(2, &Tell::Close);
        assert_eq!(*fakes[0].told.borrow(), []);
        assert_eq!(*fakes[1].told.borrow(), [Tell::Close]);
        let deaf = Fake {
            deaf: true,
            ..Fake::default()
        };
        editors.join(3, Who::Separate, deaf);
        front(&mut editors, 3);
        editors.tell_all(&Tell::GoOn);
        assert_eq!(*fakes[0].told.borrow(), [Tell::GoOn]);
        assert_eq!(*fakes[1].told.borrow(), [Tell::Close, Tell::GoOn]);
        assert_eq!(editors.joined.keys().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(last(&editors), None);
    }

    /// TDD 33.23. Mutations: an ordinary editor offered the update; an elevated one offered
    /// the restarting kind; an ordinary Manager changing anything; a separate copy, or
    /// news told to all, passed by.
    #[test]
    fn an_elevated_manager_offers_the_update_to_an_elevated_editor_alone() {
        use sessions::messages::Version;
        use updater::platform::update::testing::StandIn;
        let version = Version {
            major: 9,
            minor: 9,
            patch: 9,
        };
        let updatable = Tell::Notice(Notice::Updatable { version, size: 7 });
        let leaving = Tell::Notice(Notice::Leaving(version));
        for manager_elevated in [false, true] {
            let stand_in = StandIn::new();
            if manager_elevated {
                stand_in.be_elevated();
            }
            let mut editors = Editors::under(&stand_in.platform());
            let ordinary = Fake::default();
            let elevated = Fake {
                elevated: true,
                ..Fake::default()
            };
            editors.join(1, Who::Everyday, ordinary.clone());
            editors.join(2, Who::Separate, elevated.clone());
            editors.tell_all(&updatable);
            editors.tell_all(&leaving);
            editors.tell_all(&Tell::Close);
            let heard = |fake: &Fake| fake.told.borrow().clone();
            assert_eq!(editors.may_update(1), !manager_elevated);
            assert!(editors.may_update(2));
            assert_eq!(editors.may_start_again(false), !manager_elevated);
            assert!(editors.may_start_again(true));
            if !manager_elevated {
                let both = [updatable.clone(), leaving.clone(), Tell::Close];
                assert_eq!(heard(&ordinary), both);
                assert_eq!(heard(&elevated), both);
                continue;
            }
            let left = Tell::Notice(Notice::LeavingToClose(version));
            let page = Tell::Notice(Notice::Available(version));
            let offer = Tell::Notice(Notice::UpdatableToClose { version, size: 7 });
            assert_eq!(heard(&ordinary), [page, left.clone(), Tell::Close]);
            assert_eq!(heard(&elevated), [offer, left, Tell::Close]);
        }
    }

    /// Mutations: none but the one in front; a separate copy given the news.
    #[test]
    fn news_goes_to_the_one_in_front_or_else_to_any_but_a_separate_copy() {
        let (mut editors, _fakes) = joined(&[2]);
        editors.join(1, Who::Separate, Fake::default());
        front(&mut editors, 1);
        assert_eq!(editors.recipient(), Some(2));
        editors.join(3, Who::Everyday, Fake::default());
        front(&mut editors, 3);
        assert_eq!(editors.recipient(), Some(3));
        editors.hear(3, FromEditor::Gone);
        editors.hear(2, FromEditor::Gone);
        assert_eq!(editors.recipient(), None);
    }

    /// TDD 33.23. Mutations: the ordinary one in front given it all the same; nobody given
    /// it when none is elevated; the one in front passed over by an ordinary Manager.
    #[test]
    fn an_elevated_manager_gives_news_to_an_elevated_session_before_the_one_in_front() {
        use updater::platform::update::testing::StandIn;
        for manager_elevated in [false, true] {
            let stand_in = StandIn::new();
            if manager_elevated {
                stand_in.be_elevated();
            }
            let mut editors = Editors::under(&stand_in.platform());
            editors.join(1, Who::Everyday, Fake::default());
            front(&mut editors, 1);
            assert_eq!(editors.recipient(), Some(1));
            let elevated = Fake {
                elevated: true,
                ..Fake::default()
            };
            editors.join(2, Who::Everyday, elevated);
            let wanted = if manager_elevated { 2 } else { 1 };
            assert_eq!(editors.recipient(), Some(wanted));
        }
    }
}
