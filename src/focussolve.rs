//! Where to scroll the leading pane so that one place shows near the vertical middle of
//! BOTH panes of Side by Side (TDD 9.41).
//!
//! The unknown is the leader's scroll value `v`; the follower's position is a function of
//! it (the scroll sync's mapping). The place's height in either viewport never rises as
//! `v` does, so the values that show it in both panes form one interval, and the balance
//! `(leader - middle) + (follower - middle)` crosses zero in it at most once. Both are
//! found by bisection. The follower's mapping is a staircase (a picture is one editor
//! line), so there may be no exact zero: the two sides of the crossing are compared.
//!
//! All lengths are in pixels. A place taller than a viewport counts as its first
//! viewport-full.

/// Rounding between the two panes' whole-pixel painting.
const SLACK: f64 = 1.0;
/// How close the two sides of a crossing are brought.
const TOLERANCE: f64 = 0.5;

/// One viewport and the height of the place's row in it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub(crate) page: f64,
    pub(crate) row: f64,
}

impl Window {
    /// The lowest the row can start and still be all in view.
    fn lowest(self) -> f64 {
        self.page - self.row.min(self.page)
    }

    fn middle(self) -> f64 {
        self.lowest() / 2.0
    }
}

/// The leading pane: the scroll value that puts the place at its top edge, and its range.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Leader {
    pub(crate) view: Window,
    pub(crate) at_top: f64,
    pub(crate) lower: f64,
    pub(crate) max: f64,
}

impl Leader {
    fn clamp(self, value: f64) -> f64 {
        value.min(self.max).max(self.lower)
    }

    /// The value that centres the place in this pane alone, as nearly as the range allows.
    pub(crate) fn centred(self) -> f64 {
        self.clamp(self.at_top - self.view.middle())
    }
}

/// The last value in `[good, bad]` that `holds`, given that `good` does and `bad` does
/// not, and that it holds on one side of a single boundary.
fn boundary(mut good: f64, mut bad: f64, holds: impl Fn(f64) -> bool) -> f64 {
    while (bad - good).abs() > TOLERANCE {
        let mid = good + (bad - good) / 2.0;
        if holds(mid) {
            good = mid;
        } else {
            bad = mid;
        }
    }
    good
}

/// The leader's value that shows the place in both panes, as near both middles as can be.
/// `follower_at(v)` is how far down the follower's viewport the place starts while the
/// leader is at `v`; it never rises as `v` does. `None` when no value shows it in both.
pub(crate) fn in_both(
    leader: Leader,
    follower: Window,
    follower_at: impl Fn(f64) -> f64,
) -> Option<f64> {
    // From the place at the leader's bottom edge to the place at its top one.
    let low = leader.clamp(leader.at_top - leader.view.lowest());
    let high = leader.clamp(leader.at_top);

    // The least value at which the follower's place has risen into view from below.
    let under = |v: f64| follower_at(v) <= follower.lowest() + SLACK;
    let first = if under(low) {
        low
    } else if under(high) {
        boundary(high, low, under)
    } else {
        return None;
    };
    // The greatest at which it has not yet left by the top.
    let over = |v: f64| follower_at(v) >= -SLACK;
    let last = if over(high) {
        high
    } else if over(low) {
        boundary(low, high, over)
    } else {
        return None;
    };
    if first > last {
        return None;
    }

    let balance =
        |v: f64| (leader.at_top - v - leader.view.middle()) + (follower_at(v) - follower.middle());
    if balance(first) <= 0.0 {
        return Some(first);
    }
    if balance(last) >= 0.0 {
        return Some(last);
    }
    let below = boundary(first, last, |v| balance(v) > 0.0);
    let above = (below + TOLERANCE).min(last);
    Some(if balance(below).abs() <= balance(above).abs() {
        below
    } else {
        above
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shows(at: f64) -> bool {
        (-SLACK..=PANE.lowest() + SLACK).contains(&at)
    }

    const PANE: Window = Window {
        page: 500.0,
        row: 20.0,
    };

    fn leader(at_top: f64) -> Leader {
        Leader {
            view: PANE,
            at_top,
            lower: 0.0,
            max: 10_000.0,
        }
    }

    fn solve(leader: Leader, follower_at: impl Fn(f64) -> f64) -> Option<(f64, f64, f64)> {
        in_both(leader, PANE, &follower_at).map(|v| (v, leader.at_top - v, follower_at(v)))
    }

    #[test]
    fn panes_that_move_together_both_centre_it() {
        let (_, lead, follow) = solve(leader(3000.0), |v| 3000.0 - v).expect("a solution");
        assert!((lead - 240.0).abs() <= 1.0, "{lead}");
        assert!((follow - 240.0).abs() <= 1.0, "{follow}");
    }

    #[test]
    fn a_jump_takes_the_best_side_that_shows_it_in_both() {
        // A picture: below 2900 the follower is 1400 px further from the place.
        let follow = |v: f64| {
            if v < 2900.0 {
                4400.0 - v
            } else {
                3000.0 - v
            }
        };
        let (v, lead, at) = solve(leader(3000.0), follow).expect("a solution");
        assert!((2900.0..=2901.0).contains(&v), "{v}");
        assert!(shows(lead) && shows(at), "{lead} {at}");
    }

    #[test]
    fn a_follower_that_runs_behind_is_still_shown() {
        // The crossing of the balance is inside the part that shows both.
        let (_, lead, at) = solve(leader(3000.0), |v| 3000.0 - v + 400.0).expect("a solution");
        assert!(shows(lead) && shows(at), "{lead} {at}");
        assert!((lead - 40.0).abs() <= 1.0, "{lead}");
    }

    #[test]
    fn the_start_and_end_of_the_document_clamp() {
        let (v, ..) = solve(leader(30.0), |v| 30.0 - v).expect("near the start");
        assert_eq!(v, 0.0);
        assert_eq!(leader(30.0).centred(), 0.0);
        let near_end = Leader {
            max: 9_700.0,
            ..leader(10_000.0)
        };
        let (v, lead, _) = solve(near_end, |v| 10_000.0 - v).expect("near the end");
        assert_eq!(v, 9_700.0);
        assert_eq!(lead, 300.0);
        assert_eq!(near_end.centred(), 9_700.0);
    }

    #[test]
    fn a_follower_that_cannot_show_it_has_no_solution() {
        assert_eq!(solve(leader(3000.0), |_| 900.0), None);
        assert_eq!(solve(leader(3000.0), |_| -100.0), None);
        // A jump from below the pane to above it.
        let follow = |v: f64| if v < 2800.0 { 900.0 } else { -900.0 };
        assert_eq!(solve(leader(3000.0), follow), None);
        assert_eq!(leader(3000.0).centred(), 2760.0);
    }

    #[test]
    fn a_place_taller_than_the_view_is_its_first_row() {
        let tall = Leader {
            view: Window {
                page: 500.0,
                row: 2000.0,
            },
            ..leader(3000.0)
        };
        assert_eq!(tall.centred(), 3000.0);
        let (v, ..) = solve(tall, |v| 3000.0 - v).expect("a solution");
        assert_eq!(v, 3000.0);
    }
}
