//! The checks for a newer version and what is told of them, once for every session (TDD
//! §32, 33.20): the schedule, one check at a time, what is announced and that it is
//! announced once, the version skipped and the first-time question.
//!
//! A check nobody asked for starts only while an editor that holds a session is joined, or
//! an early failure would be told to nobody.
//!
//! What a check found it can install is kept here; `updating.rs` carries it out.
//!
//! It decides and words nothing: an editor writes the sentences from what it is told.
//! `resident.rs` runs each fetch off the main thread and hands back what came of it.
//!
//! **Nothing is sent without consent or a reader's request.** A check starts only in
//! [`Updates::tick`], whose rule is `updater::check_is_due`, and on an editor's `check`.

use std::time::{Duration, Instant};

use sessions::messages::{Consent, Notice, Reason, Say, Tell, Version, Who};
use updater::{
    CheckFailure, Finding, Offer, Opening, Origin, Source, UpdateSession, Why, RECHECK_INTERVAL,
};

use crate::editors::{Editors, Told};
use crate::record::Record;

const LOG_TARGET: &str = "scribobulate::manager";

/// What a fetch brought back; `None` when it ended without a word.
pub(crate) type Fetched = Option<Result<Vec<u8>, updater::FetchError>>;

/// A version to speak of, until a reader has answered it.
struct News {
    version: updater::Version,
    /// The editor that shows it.
    shown: Option<u64>,
}

pub(crate) struct Updates {
    record: Record,
    /// `None` in a build that could believe no answer: it asks nothing and checks nothing.
    source: Option<Source>,
    /// Whether a fetch is out.
    checking: bool,
    /// Those who asked, to be answered by it.
    askers: Vec<u64>,
    /// What the last check that answered found newer.
    offer: Option<Offer>,
    /// Whether this installation can replace itself.
    can_update: bool,
    /// The version last spoken of.
    announced: Option<updater::Version>,
    news: Option<News>,
    /// The first-time question, while it is unanswered, with who shows it.
    question: Option<Option<u64>>,
    /// Whether this Manager has counted its one launch.
    has_launch: bool,
    /// When to look next whether a check is due.
    next_look: Instant,
}

impl Updates {
    pub(crate) fn new(record: Record, source: Option<Source>, now: Instant) -> Self {
        Self {
            record,
            source,
            checking: false,
            askers: Vec::new(),
            offer: None,
            can_update: false,
            announced: None,
            news: None,
            question: None,
            has_launch: false,
            next_look: now,
        }
    }

    /// Whether this installation can replace itself, as asked beside each fetch.
    pub(crate) fn can_update(&mut self, can: bool) {
        self.can_update = can;
    }

    /// What `version` is installed from, if it is the one found and can be installed here.
    /// An editor's words choose nothing else.
    pub(crate) fn installable(&self, version: Version) -> Option<(Offer, Source)> {
        let offer = self
            .offer
            .filter(|offer| said_version(offer.version) == version)
            .filter(|offer| offer.download.is_some() && self.can_update)?;
        Some((offer, self.source.clone()?))
    }

    /// What `version` is announced as: installable from here, or not.
    fn announcement(&self, version: updater::Version) -> Notice {
        let version = said_version(version);
        match self.installable(version) {
            Some((offer, _)) => Notice::Updatable {
                version,
                size: offer.download.map_or(0, |download| download.size),
            },
            None => Notice::Available(version),
        }
    }

    fn consent(&self) -> Consent {
        let saved = self.record.saved();
        match (saved.automatic, saved.asked) {
            (true, _) => Consent::On,
            (false, true) => Consent::Off,
            (false, false) => Consent::Unasked,
        }
    }

    fn is_automatic(&self) -> bool {
        self.source.is_some() && self.record.saved().automatic
    }

    fn is_genuine(&self) -> bool {
        self.source.as_ref().is_some_and(Source::is_genuine)
    }

    /// Keep what came of a check, unless it was a rehearsal's: the published copy shares
    /// the record and would go by it (TDD 32.10).
    fn keep(&mut self, change: impl FnOnce(&mut UpdateSession)) {
        if self.is_genuine() {
            self.record.amend(change);
        }
    }

    /// `id` has joined `editors`.
    pub(crate) fn joined<C: Told>(&mut self, editors: &mut Editors<C>, id: u64, who: &Who) {
        self.record.refresh();
        editors.tell(id, &Tell::Automatic(self.consent()));
        // A launch, for the question on the second one, is the first editor of this
        // Manager's life.
        if *who != Who::Separate && !self.has_launch && self.source.is_some() {
            self.has_launch = true;
            match updater::opening(self.record.saved()) {
                Opening::Remember => self.record.amend(|saved| saved.launched = true),
                Opening::Ask => self.question = Some(None),
                Opening::Nothing => {}
            }
        }
        self.settle(editors);
    }

    /// What `id` asked for. The source to fetch from, when a check is to start.
    pub(crate) fn said<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        id: u64,
        said: Say,
        now: Instant,
    ) -> Option<Source> {
        let mut fetch = None;
        match said {
            Say::Check => match &self.source {
                Some(source) => {
                    if !self.askers.contains(&id) {
                        self.askers.push(id);
                    }
                    if !self.checking {
                        self.checking = true;
                        fetch = Some(source.clone());
                    }
                }
                None => editors.tell(id, &failed(Reason::NoKey)),
            },
            Say::Automatic(on) => self.choose(editors, on, now),
            Say::QuestionSeen => {
                if self.question.is_some() {
                    self.record.amend(|saved| saved.asked = true);
                }
            }
            Say::Skip(version) => self.skip(editors, version),
            Say::Dismiss(version) => self.answered(version),
            // Carrying an update out is `updating.rs`'s.
            Say::Update(_)
            | Say::Cancel
            | Say::Asking
            | Say::Ready
            | Say::NotClosing
            | Say::Quitting => {}
            Say::Join(_) | Say::Front => {}
            // The window and the sessions are `resident.rs`'s and `managing.rs`'s.
            Say::Manage(_) | Say::NotRenamed(_) | Say::Shared => {}
        }
        self.settle(editors);
        fetch
    }

    /// The reader's answer about automatic checks: in force at once, in every session.
    fn choose<C: Told>(&mut self, editors: &mut Editors<C>, on: bool, now: Instant) {
        log::info!(
            target: LOG_TARGET,
            "updates: automatic checks {}",
            if on { "on" } else { "off" }
        );
        self.record.answer(|saved| {
            saved.automatic = on;
            saved.asked = true;
        });
        self.question = None;
        if on {
            self.next_look = now;
        } else {
            // Nothing unasked is to reach another editor now.
            self.news = None;
        }
        editors.tell_all(&Tell::Automatic(self.consent()));
    }

    /// Everyone is told, the one who skipped too: by that it knows it was heard.
    fn skip<C: Told>(&mut self, editors: &mut Editors<C>, version: Version) {
        log::info!(target: LOG_TARGET, "updates: {version} skipped");
        let skipping = version.to_string().parse::<updater::Version>().ok();
        if let Some(skipping) = skipping.filter(|_| self.is_genuine()) {
            self.record.answer(|saved| {
                // Only ever raised: a later one may have been skipped in another session.
                let kept = saved.skipped.as_deref().and_then(|text| text.parse().ok());
                if kept < Some(skipping) {
                    saved.skipped = Some(skipping.to_string());
                }
            });
        }
        self.answered(version);
        editors.tell_all(&Tell::Withdraw(version));
    }

    fn answered(&mut self, version: Version) {
        let is_it = |news: &News| said_version(news.version) == version;
        if self.news.as_ref().is_some_and(is_it) {
            self.news = None;
        }
    }

    /// Look whether a check is due, if it is time to. The source to fetch from if so.
    pub(crate) fn tick<C: Told>(
        &mut self,
        editors: &Editors<C>,
        now: Instant,
        unix_now: i64,
    ) -> Option<Source> {
        if now < self.next_look || editors.recipient().is_none() {
            return None;
        }
        self.next_look = now + recheck_interval();
        if !self.record.refresh()
            || self.checking
            || !updater::check_is_due(self.record.saved(), unix_now)
        {
            return None;
        }
        let source = self.source.clone()?;
        self.checking = true;
        Some(source)
    }

    /// How long until the next look, or `None` when only an event can bring one about.
    pub(crate) fn wait<C: Told>(&self, editors: &Editors<C>, now: Instant) -> Option<Duration> {
        (!self.checking && self.is_automatic() && editors.recipient().is_some())
            .then(|| self.next_look.saturating_duration_since(now))
    }

    /// Whether a reader waits for an answer.
    pub(crate) fn is_answering<C: Told>(&self, editors: &Editors<C>) -> bool {
        self.askers.iter().any(|id| editors.is_connected(*id))
    }

    /// The Manager ends: an answer that could not be written is tried once more.
    pub(crate) fn ending(&mut self) {
        self.record.refresh();
    }

    /// The fetch is back.
    pub(crate) fn checked<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        fetched: Fetched,
        unix_now: i64,
    ) {
        self.checking = false;
        let mut askers = std::mem::take(&mut self.askers);
        askers.retain(|id| editors.is_connected(*id));
        let Some(source) = &self.source else { return };
        let finding = match fetched {
            None => Finding::Failed(CheckFailure::cut_short()),
            Some(fetched) => updater::conclude(
                fetched,
                updater::running_version(),
                self.record.saved().newest.as_deref(),
                Origin::current(),
                source.keys(),
                updater::MAX_INSTALLER_BYTES,
            ),
        };
        match &finding {
            Finding::Failed(failure) => {
                log::warn!(target: LOG_TARGET, "updates: check failed: {}", failure.logged);
            }
            found => log::info!(target: LOG_TARGET, "updates: check found {found:?}"),
        }
        if let Some(version) = finding.announced() {
            self.keep(|saved| updater::remember(saved, version));
        }
        // Only an answer counts, so a check that failed is tried again within the hour.
        if !matches!(finding, Finding::Failed(_)) {
            self.keep(|saved| saved.last_check = Some(unix_now));
        }
        match finding {
            Finding::Newer(offer) => {
                self.offer = Some(offer);
                self.newer(editors, &askers, offer.version);
            }
            Finding::UpToDate => {
                let own = updater::running_version().parse().ok();
                let notice = own.map(|own| Notice::UpToDate(said_version(own)));
                let notice = notice.unwrap_or(Notice::NoneKnown(None));
                self.offer = None;
                self.no_news(editors, &askers, notice);
            }
            Finding::NoneKnown(version) => {
                self.offer = None;
                let notice = Notice::NoneKnown(version.map(said_version));
                self.no_news(editors, &askers, notice);
            }
            Finding::Failed(failure) => {
                let why = reason(failure.why);
                for id in &askers {
                    editors.tell(*id, &failed(why));
                }
                // Turned off while the check was out: the reader wants to hear nothing.
                if askers.is_empty() && self.is_automatic() {
                    if let Some(id) = editors.recipient() {
                        editors.tell(id, &Tell::CheckFailedQuietly(why));
                    }
                }
            }
            // `conclude` does not look at this copy's disk.
            Finding::Installed(_) => {}
        }
        self.settle(editors);
    }

    fn newer<C: Told>(
        &mut self,
        editors: &mut Editors<C>,
        askers: &[u64],
        version: updater::Version,
    ) {
        let news = Tell::Notice(self.announcement(version));
        let mut shown = None;
        for id in askers {
            let is_session = editors.is_session(*id);
            editors.tell(*id, &news);
            // A separate copy hears its answer and goes: the sessions have not.
            if is_session && editors.is_connected(*id) {
                shown = Some(*id);
            }
        }
        // It is up in an asker's window now: no other session keeps it up.
        if let Some(here) = shown {
            for id in editors.ids() {
                if editors.is_session(id) && !askers.contains(&id) {
                    editors.tell(id, &Tell::Withdraw(said_version(version)));
                }
            }
            if let Some(news) = self.news.as_mut().filter(|news| news.version == version) {
                news.shown = Some(here);
            }
        }
        // An answer alone moves to no other session: only what would be announced anyway.
        let is_news = self.is_automatic()
            && self.announced != Some(version)
            && updater::is_worth_announcing(version, self.record.saved());
        if is_news {
            // The notice of an older one, wherever it is up, is out of date.
            if let Some(older) = self.announced.filter(|older| *older < version) {
                editors.tell_all(&Tell::Withdraw(said_version(older)));
            }
            self.announced = Some(version);
            self.news = Some(News { version, shown });
        }
    }

    fn no_news<C: Told>(&mut self, editors: &mut Editors<C>, askers: &[u64], notice: Notice) {
        self.news = None;
        for id in askers {
            editors.tell(*id, &Tell::Notice(notice));
        }
    }

    /// Put what is unanswered in an editor, if it is in none.
    pub(crate) fn settle<C: Told>(&mut self, editors: &mut Editors<C>) {
        if let Some(shown) = &mut self.question {
            deliver(editors, shown, Notice::Question);
        }
        if let Some(version) = self.news.as_ref().map(|news| news.version) {
            let notice = self.announcement(version);
            if let Some(news) = &mut self.news {
                deliver(editors, &mut news.shown, notice);
            }
        }
    }
}

/// Show `notice` in another editor if the one that had it has gone.
fn deliver<C: Told>(editors: &mut Editors<C>, shown: &mut Option<u64>, notice: Notice) {
    if shown.is_some_and(|id| !editors.is_connected(id)) {
        *shown = None;
    }
    while shown.is_none() {
        let Some(id) = editors.recipient() else { break };
        // One that cannot be told is let go, and the next is tried.
        editors.tell(id, &Tell::Notice(notice));
        *shown = editors.is_connected(id).then_some(id);
    }
}

/// How long until the next look, which a test of the running program shortens.
fn recheck_interval() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var("SCRIB_UPDATE_TEST_INTERVAL_MS")
        .ok()
        .and_then(|text| text.parse().ok())
    {
        return Duration::from_millis(millis);
    }
    RECHECK_INTERVAL
}

fn failed(why: Reason) -> Tell {
    Tell::Notice(Notice::CheckFailed(why))
}

/// `version` as a message carries it.
fn said_version(version: updater::Version) -> Version {
    let text = version.to_string();
    let mut numbers = text.split('.').map(|number| number.parse().unwrap_or(0));
    Version {
        major: numbers.next().unwrap_or(0),
        minor: numbers.next().unwrap_or(0),
        patch: numbers.next().unwrap_or(0),
    }
}

fn reason(why: Why) -> Reason {
    match why {
        Why::WentWrong => Reason::WentWrong,
        Why::GithubError(code) => Reason::GithubError(code),
        Why::Unreachable => Reason::Unreachable,
        Why::Certificate => Reason::Certificate,
        Why::Damaged => Reason::Damaged,
        Why::OutOfDate => Reason::OutOfDate,
        Why::Unsigned => Reason::Unsigned,
        Why::NotOurs => Reason::NotOurs,
        Why::NewerFormat => Reason::NewerFormat,
        Why::OtherProduct => Reason::OtherProduct,
    }
}

#[cfg(test)]
mod tests;
