//! The arithmetic of Side by Side at a picture (TDD 7.5i): one short line of the editor
//! stands for a picture's whole height, so the two are matched by the fraction passed, and
//! the preview glides over what one scroll of the editor cannot show.

/// How long the preview takes to cross a picture, and how long it has left at least after
/// each further scroll, both in microseconds. The second is what bounds how far behind a
/// reader who keeps scrolling it can be.
pub(crate) const GLIDE_US: i64 = 200_000;
pub(crate) const RETARGETED_US: i64 = 100_000;

/// The longest step one frame counts for, so that a stalled frame is not a jump.
const FRAME_CAP_US: i64 = 33_000;

/// How far into a block `to` pixels tall is the place as far through it as `into` is through
/// its counterpart of `from` pixels. Never the block's end, which is the next line's top.
pub(crate) fn same_fraction(into: i32, from: i32, to: i32) -> i32 {
    if from <= 0 || to <= 0 {
        return 0;
    }
    let into = i64::from(into.clamp(0, from - 1));
    let at = (into * i64::from(to) * 2 + i64::from(from)) / (i64::from(from) * 2);
    (at as i32).min(to - 1)
}

/// The places in the block of `to` pixels which [`same_fraction`] takes back to `at` in the
/// block of `from`, as `lo..hi`: a taller block has many for one pixel of a short one, and a
/// pane already on one of them is where it should be.
pub(crate) fn places_for(at: i32, from: i32, to: i32) -> std::ops::Range<i32> {
    if from <= 0 || to <= 0 {
        return 0..0;
    }
    let edge = |halves: i64| {
        // The least place that rounds to `halves / 2` pixels of `from` or more.
        let n = halves * i64::from(to);
        let d = i64::from(from) * 2;
        ((n + d - 1).div_euclid(d) as i32).clamp(0, to)
    };
    let lo = edge(2 * i64::from(at) - 1);
    let hi = if at >= from - 1 {
        to
    } else {
        edge(2 * i64::from(at) + 1)
    };
    lo..hi
}

/// One frame of a glide at `at` towards `target`, `frame_us` after the last and with
/// `left_us` to go: where it is now, and what it has left.
pub(crate) fn step(at: f64, target: f64, frame_us: i64, left_us: i64) -> (f64, i64) {
    let frame = frame_us.clamp(0, FRAME_CAP_US);
    if frame >= left_us {
        return (target, 0);
    }
    (
        at + (target - at) * frame as f64 / left_us as f64,
        left_us - frame,
    )
}

/// Whether going from `from` to `to` in one step, in a pane `page` tall, would carry the
/// reader past much of the picture covering `picture`: a third of the pane or more.
pub(crate) fn leaps_over(from: f64, to: f64, page: f64, picture: (f64, f64)) -> bool {
    let (lo, hi) = (from.min(to), from.max(to));
    let passed = hi.min(picture.1) - lo.max(picture.0);
    hi - lo > page / 3.0 && passed > page / 3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fraction_of_one_block_is_that_fraction_of_the_other() {
        assert_eq!(same_fraction(0, 18, 1400), 0);
        assert_eq!(same_fraction(9, 18, 1400), 700);
        assert_eq!(same_fraction(700, 1400, 18), 9);
        assert_eq!(same_fraction(1399, 1400, 18), 17);
        assert_eq!(same_fraction(40, 18, 1400), 1322);
        assert_eq!(same_fraction(-4, 18, 1400), 0);
        assert_eq!(same_fraction(5, 0, 1400), 0);
    }

    #[test]
    fn a_pixel_of_the_short_block_comes_back_to_itself() {
        for k in 0..18 {
            assert_eq!(same_fraction(same_fraction(k, 18, 1400), 1400, 18), k);
        }
    }

    #[test]
    fn every_place_in_the_tall_block_is_one_of_the_places_for_its_pixel() {
        for into in 0..1400 {
            let k = same_fraction(into, 1400, 18);
            let places = places_for(k, 18, 1400);
            assert!(places.contains(&into), "{into} is not in {places:?} of {k}");
        }
        // And the place a pixel is sent to is one of its own.
        for k in 0..18 {
            assert!(places_for(k, 18, 1400).contains(&same_fraction(k, 18, 1400)));
        }
    }

    #[test]
    fn a_glide_arrives_in_its_time_without_a_large_step() {
        let (mut at, mut left, mut frames, mut largest) = (0.0, GLIDE_US, 0, 0.0f64);
        while left > 0 {
            let (next, remaining) = step(at, 1400.0, 16_667, left);
            largest = largest.max(next - at);
            (at, left, frames) = (next, remaining, frames + 1);
        }
        assert_eq!(at, 1400.0);
        assert_eq!(frames, 12);
        assert!(largest < 120.0, "{largest}");
    }

    #[test]
    fn a_stalled_frame_is_not_a_jump() {
        let (at, left) = step(0.0, 1400.0, 5_000_000, GLIDE_US);
        assert_eq!(left, GLIDE_US - FRAME_CAP_US);
        assert!(at < 250.0, "{at}");
    }

    #[test]
    fn only_a_step_past_much_of_a_picture_leaps_over_it() {
        let picture = (1000.0, 2400.0);
        assert!(leaps_over(964.0, 2418.0, 600.0, picture));
        assert!(leaps_over(2418.0, 964.0, 600.0, picture));
        assert!(!leaps_over(1000.0, 1078.0, 600.0, picture));
        assert!(!leaps_over(0.0, 900.0, 600.0, picture));
        assert!(!leaps_over(900.0, 1150.0, 600.0, picture));
    }
}
