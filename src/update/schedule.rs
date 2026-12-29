//! When to ask the reader, when to check, and what is worth announcing.

use super::Version;
use crate::session::UpdateSession;
use std::time::Duration;

/// How long after one automatic check the next is due.
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// How often a running copy looks whether a check is due, which is also how soon a check
/// that failed is tried again.
pub(crate) const RECHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// What a launch owes the reader before any check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opening {
    /// The first launch: say nothing, and remember that it happened.
    Remember,
    /// The question has not been put yet, and this is not the first launch.
    Ask,
    Nothing,
}

/// What this launch owes the reader (TDD 32.2).
pub(crate) fn opening(saved: &UpdateSession) -> Opening {
    match (saved.asked, saved.launched) {
        (true, _) => Opening::Nothing,
        (false, false) => Opening::Remember,
        (false, true) => Opening::Ask,
    }
}

/// Whether an automatic check is due at `now`, in seconds since 1970. Never without the
/// reader's consent. A last check in the future means the clock was moved, so it says
/// nothing about when the next is due.
pub(crate) fn check_is_due(saved: &UpdateSession, now: i64) -> bool {
    saved.automatic
        && saved.last_check.is_none_or(|last| {
            now.checked_sub(last)
                .and_then(|since| u64::try_from(since).ok())
                .is_none_or(|since| since >= CHECK_INTERVAL.as_secs())
        })
}

/// Whether an automatic check that found `version` says so: not one the reader skipped,
/// nor anything older than it (TDD 32.6).
pub(crate) fn is_worth_announcing(version: Version, saved: &UpdateSession) -> bool {
    saved
        .skipped
        .as_deref()
        .and_then(|skipped| skipped.parse::<Version>().ok())
        .is_none_or(|skipped| version > skipped)
}

/// Keep the newest version ever believed to be out, so that no older one is believed later
/// (TDD 32.10).
pub(crate) fn remember(saved: &mut UpdateSession, believed: Version) {
    let known = saved.newest.as_deref().and_then(|v| v.parse().ok());
    if known.is_none_or(|known: Version| believed > known) {
        saved.newest = Some(believed.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_version_believed_is_kept() {
        let mut saved = UpdateSession::default();
        for (believed, kept) in [
            ("1.9.0", "1.9.0"),
            ("1.10.0", "1.10.0"),
            ("1.9.9", "1.10.0"),
        ] {
            remember(&mut saved, believed.parse().unwrap());
            assert_eq!(saved.newest.as_deref(), Some(kept));
        }
        saved.newest = Some("junk".to_owned());
        remember(&mut saved, "1.0.0".parse().unwrap());
        assert_eq!(saved.newest.as_deref(), Some("1.0.0"));
    }

    const NOW: i64 = 1_800_000_000;
    const DAY: i64 = 24 * 60 * 60;

    #[test]
    fn the_question_waits_for_the_second_launch_and_is_put_once() {
        let mut saved = UpdateSession::default();
        assert_eq!(opening(&saved), Opening::Remember);
        saved.launched = true;
        assert_eq!(opening(&saved), Opening::Ask);
        saved.asked = true;
        assert_eq!(opening(&saved), Opening::Nothing);
        saved.launched = false;
        assert_eq!(opening(&saved), Opening::Nothing, "answered on the menu");
    }

    #[test]
    fn a_check_needs_consent_and_a_day_since_the_last() {
        let due = |automatic, last_check| {
            let saved = UpdateSession {
                automatic,
                last_check,
                ..Default::default()
            };
            check_is_due(&saved, NOW)
        };
        assert!(!due(false, None), "never without consent");
        assert!(!due(false, Some(NOW - 9 * DAY)));
        assert!(due(true, None));
        assert!(!due(true, Some(NOW - DAY + 1)));
        assert!(due(true, Some(NOW - DAY)));
        assert!(due(true, Some(NOW + DAY)), "the clock was moved back");
        assert!(due(true, Some(i64::MIN)), "a damaged file");
    }

    #[test]
    fn a_skipped_version_is_quiet_and_a_newer_one_is_not() {
        let announces = |version: &str, skipped: Option<&str>| {
            let saved = UpdateSession {
                skipped: skipped.map(str::to_owned),
                ..Default::default()
            };
            is_worth_announcing(version.parse().unwrap(), &saved)
        };
        assert!(announces("1.5.0", None));
        assert!(!announces("1.5.0", Some("1.5.0")));
        assert!(!announces("1.4.9", Some("1.5.0")));
        assert!(announces("1.5.1", Some("1.5.0")));
        assert!(announces("1.5.0", Some("nonsense")));
    }
}
