//! X11: a window the reader asked for, brought to them wherever it is (TDD 33.40).
//!
//! `present` asks as an application does, and KWin refuses that for a window on another
//! virtual desktop or activity. [`ask_for_the_front`] asks as the reader's own action (EWMH
//! `_NET_ACTIVE_WINDOW`, source 2): the window manager then activates the window and, by
//! the reader's own setting, goes to its desktop and activity or brings it to theirs. KWin
//! 5.27 goes there by default.
//!
//! **A request made so is not refused for coming late**, so this module refuses it itself:
//! it is made only for a launch that says when the reader chose, and only if the reader is
//! still where they chose ([`is_still_wanted`]): no window is active, or the active one is of
//! the program the choice was made in or of this one, and was not used since. The time alone
//! does not say so: Alt+Tab and the taskbar go to a window without using it. Wayland has no
//! such request, and macOS and Windows are left as they are.

/// Ask for `window`, already presented, to be given to the reader. `right` is the token of
/// the launch that asked for it; without one that says when, nothing is asked.
pub fn ask_for_the_front(window: &impl gtk::glib::object::IsA<gtk::Window>, right: Option<&str>) {
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some((right, chosen)) = right.and_then(|right| Some((right, time_of(right)?))) {
        x11::ask(window.as_ref(), right, chosen);
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = (window, right);
}

/// The X server time in a startup-notification token, which ends `_TIME<time>`. Zero is
/// X11's word for no time.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn time_of(right: &str) -> Option<u32> {
    let (_, time) = right.rsplit_once("_TIME")?;
    time.parse().ok().filter(|&time| time != 0)
}

/// The window that is active as the request is about to be made.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
enum Active {
    None,
    Window {
        /// The process it says it is of.
        of: Option<u32>,
        /// When the reader last used it, where it says.
        used: Option<u32>,
    },
}

/// The processes whose windows the reader may be on with their choice still standing.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
struct Parties<'a> {
    /// The launch's token, which GTK makes as `<program>-<pid>-<host>-…` of the process the
    /// choice was made in.
    right: &'a str,
    /// This process, whose window `present` may have made active already.
    own: u32,
    host: &'a str,
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
impl Parties<'_> {
    fn include(&self, pid: u32) -> bool {
        pid == self.own || self.right.contains(&format!("-{pid}-{}-", self.host))
    }
}

/// Whether a choice made at `chosen` still stands: nothing is active, or the active window
/// is of one of the `parties` and was not used after it. One that does not say either is
/// taken for another application's that the reader has gone to. X11 times wrap.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn is_still_wanted(active: Active, chosen: u32, parties: &Parties) -> bool {
    match active {
        Active::None => true,
        Active::Window { of, used } => {
            of.is_some_and(|pid| parties.include(pid))
                && used.is_some_and(|used| used.wrapping_sub(chosen) as i32 <= 0)
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod x11;

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutations: the first `_TIME` taken; no time read as time zero; zero taken for a time.
    #[test]
    fn the_time_of_a_choice_is_read_from_its_token() {
        assert_eq!(time_of("a_TIMEb-1-host-x-0_TIME4521"), Some(4521));
        assert_eq!(time_of("a-token"), None);
        assert_eq!(time_of("x_TIME0"), None);
        assert_eq!(time_of("x_TIME"), None);
    }

    const PARTIES: Parties = Parties {
        right: "scribobulate-41-box-scribobulate-0_TIME100",
        own: 7,
        host: "box",
    };

    fn on(of: Option<u32>, used: Option<u32>, chosen: u32) -> bool {
        is_still_wanted(Active::Window { of, used }, chosen, &PARTIES)
    }

    /// TDD 33.40. Mutations: a later use ignored; the choosing window's own last key taken
    /// as later; times compared without wrapping; a window that does not say when it was
    /// used taken as unused.
    #[test]
    fn a_choice_stands_until_the_reader_uses_another_window() {
        assert!(is_still_wanted(Active::None, 100, &PARTIES));
        assert!(on(Some(41), Some(99), 100));
        assert!(on(Some(41), Some(100), 100));
        assert!(!on(Some(41), Some(101), 100));
        assert!(!on(Some(41), Some(5), u32::MAX - 5));
        assert!(on(Some(41), Some(u32::MAX - 5), 5));
        assert!(!on(Some(41), None, 100));
    }

    /// TDD 33.40: the reader who goes to another window without using it. Mutations: any
    /// process's window taken; the choosing process's refused; this one's refused; a window
    /// that does not say whose it is taken; the number matched as part of a longer one; the
    /// host not matched.
    #[test]
    fn a_choice_stands_only_on_a_window_of_those_it_is_between() {
        assert!(on(Some(41), Some(1), 100), "where it was made");
        assert!(on(Some(7), Some(1), 100), "what was asked for");
        assert!(!on(Some(42), Some(1), 100));
        assert!(!on(None, Some(1), 100));
        assert!(!on(Some(1), Some(1), 100));
        let elsewhere = Parties {
            host: "other",
            ..PARTIES
        };
        assert!(!elsewhere.include(41));
    }
}
