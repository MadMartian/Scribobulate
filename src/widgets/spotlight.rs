//! `Spotlight` — the one-shot golden glow played around a span the reader has just been
//! taken to, so the eye finds it: by Focus Here (TDD 9.41), by the find bar's
//! *Show me* (TDD 11.23), and by Go To Line, around the whole line (TDD 9.20).
//!
//! # The pattern
//!
//! A *spotlight* in the Yellow Fade Technique's family (37signals, 2004): one shot,
//! bloom then fade, about a second and a half, never a repeating blink. The shape is
//! the find-indicator's, a rounded box around the text rather than a fill behind it.
//! The colour is the tab strip's drop-target yellow (`preview/css.rs`,
//! `tab-drop-pulse`), but not its timing: that one loops for as long as a drag hovers,
//! and a loop over a text range would be an alarm, not a pointer.
//!
//! # Why an overlay widget, not a layer of the view
//!
//! Both panes already sit in a `GtkOverlay` (the editor's in `SplitView`, the preview's
//! built by `preview::render`), and the editor is a stock `sourceview::View` with no
//! `snapshot_layer` of its own to draw in. One widget floated over either pane is one
//! painter for both. It takes no input (`can-target` off), so the pane beneath keeps
//! every click.
//!
//! # Where the geometry comes from
//!
//! The box is measured in the view's frame-clock `after-paint`, never in the tick or in
//! `snapshot`: a tick runs at UPDATE, before paint, and reads the previous frame's
//! scroll (GTK4Rs/AP-142); an `iter_location` inside `snapshot` validates during paint
//! (GTK4Rs/AP-22). After a paint the on-screen lines are valid, so the box is taken from
//! the part of the span that is on screen, and re-taken every frame so it follows a
//! scroll that is still travelling.
//!
//! # Reduced motion
//!
//! A tick callback consults no animation setting, so this one does: with
//! `gtk-enable-animations` off, or GTK ≥ 4.22's `gtk-interface-reduced-motion` asking to
//! reduce, nothing plays and the selection alone marks the span.

use crate::saferizer::owned_mark::keep_in_place;
use gtk::glib;
use gtk::graphene;
use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

/// The whole glow, bloom and fade, in microseconds (GDK frame time's unit).
pub(crate) const DURATION_US: i64 = 1_500_000;
/// The share of [`DURATION_US`] spent rising to full strength.
const BLOOM: f64 = 0.12;
/// How long the span may stay off screen before the glow gives up (a scroll that never
/// arrives must not leave a widget ticking forever).
const GIVE_UP_US: i64 = 4_000_000;
/// The rounded box's corner radius and its inset outside the text, in pixels.
const RADIUS: f32 = 4.0;
const PAD: f64 = 2.0;

/// Strength of the glow at progress `t` (0 at start, 1 at the end): a quick ease-out
/// rise over [`BLOOM`], then a quadratic ease-out fade to nothing.
pub(crate) fn envelope(t: f64) -> f64 {
    if !(0.0..1.0).contains(&t) {
        return 0.0;
    }
    if t < BLOOM {
        let u = t / BLOOM;
        1.0 - (1.0 - u) * (1.0 - u)
    } else {
        let u = (t - BLOOM) / (1.0 - BLOOM);
        (1.0 - u) * (1.0 - u)
    }
}

/// The glow drawn at strength `k` (0..=1): `(blur, spread, fill_alpha, edge_alpha)`.
/// Blur and spread span the tab strip pulse's two keyframes (4px/1px to 12px/5px).
pub(crate) fn glow(k: f64) -> (f32, f32, f32, f32) {
    let k = k.clamp(0.0, 1.0) as f32;
    (4.0 + 8.0 * k, 1.0 + 4.0 * k, 0.25 * k, k)
}

/// An axis-aligned rectangle in one coordinate space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Box2 {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Box2 {
    fn bottom(self) -> f64 {
        self.y + self.h
    }
    fn right(self) -> f64 {
        self.x + self.w
    }
}

/// The box to draw around a span whose first character's rect is `start` and whose
/// last edge's rect is `end`, inside the text column `[left, right)`, clipped to
/// `viewport`. One display row: from the start's x to the end's. Several rows: the full
/// text column, since the rows between run edge to edge. `None` when nothing of the
/// span is inside the viewport.
pub(crate) fn span_box(
    start: Box2,
    end: Box2,
    left: f64,
    right: f64,
    viewport: Box2,
) -> Option<Box2> {
    let one_row = (start.y - end.y).abs() < 0.5;
    let (x0, x1) = if one_row {
        (start.x.min(end.x), start.x.max(end.x).max(start.x + 1.0))
    } else {
        (left, right)
    };
    let (y0, y1) = (start.y, end.bottom().max(start.bottom()));
    let (x0, x1) = ((x0 - PAD).max(viewport.x), (x1 + PAD).min(viewport.right()));
    let (y0, y1) = (
        (y0 - PAD).max(viewport.y),
        (y1 + PAD).min(viewport.bottom()),
    );
    (x0 < x1 && y0 < y1).then_some(Box2 {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

use super::motionpref::motion_allowed;
#[cfg(test)]
use super::motionpref::motion_permitted;

#[cfg(test)]
thread_local! {
    static MOTION_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// A test's answer to "may the glow move", in place of the desktop's, for as long as the
/// guard lives — so a test can play the glow, or prove it stays still, without writing
/// the process-wide `GtkSettings` every later test reads. Dropping it (a failed assert
/// included) restores the desktop's answer.
#[cfg(all(test, feature = "gtk-integration-tests"))]
pub(crate) struct MotionOverride(());

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl MotionOverride {
    pub(crate) fn set(allowed: bool) -> Self {
        MOTION_OVERRIDE.with(|m| m.set(Some(allowed)));
        Self(())
    }
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
impl Drop for MotionOverride {
    fn drop(&mut self) {
        MOTION_OVERRIDE.with(|m| m.set(None));
    }
}

fn may_move(view: &gtk::TextView) -> bool {
    #[cfg(test)]
    if let Some(allowed) = MOTION_OVERRIDE.with(std::cell::Cell::get) {
        return allowed;
    }
    motion_allowed(&view.settings())
}

mod imp {
    use super::*;
    use gtk::gdk;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    pub(crate) struct Spotlight {
        /// The box to draw, in this widget's own coordinates; `None` while the span is
        /// off screen.
        pub(super) rect: Cell<Option<graphene::Rect>>,
        /// Current strength, 0..=1.
        pub(super) strength: Cell<f64>,
        /// The view's `after-paint` handler and the clock it is on, disconnected when
        /// the glow ends.
        pub(super) after_paint: RefCell<Option<(gdk::FrameClock, glib::SignalHandlerId)>>,
        /// The span's two ends, as marks so typing above them moves them too.
        pub(super) marks: RefCell<Option<(gtk::TextMark, gtk::TextMark)>>,
        /// Box the span's rows from edge to edge, however little text they hold.
        pub(super) whole_rows: Cell<bool>,
        /// Or a widget anchored in the view — a table cell, whose text is not in the
        /// buffer — boxed whole instead of a span.
        pub(super) widget: RefCell<Option<glib::WeakRef<gtk::Widget>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Spotlight {
        const NAME: &'static str = "ScribSpotlight";
        type Type = super::Spotlight;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Spotlight {
        fn dispose(&self) {
            self.obj().release();
        }
    }

    impl WidgetImpl for Spotlight {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let k = self.strength.get();
            let Some(rect) = self.rect.get() else { return };
            if k <= 0.0 {
                return;
            }
            let (blur, spread, fill_a, edge_a) = glow(k);
            let yellow = |a: f32| gdk::RGBA::new(1.0, 1.0, 0.0, a);
            let corner = graphene::Size::new(RADIUS, RADIUS);
            let rounded = gtk::gsk::RoundedRect::new(rect, corner, corner, corner, corner);
            snapshot.append_outset_shadow(&rounded, &yellow(edge_a), 0.0, 0.0, spread, blur);
            snapshot.push_rounded_clip(&rounded);
            snapshot.append_color(&yellow(fill_a), &rect);
            snapshot.pop();
            snapshot.append_border(&rounded, &[1.5; 4], &[yellow(edge_a); 4]);
        }
    }
}

glib::wrapper! {
    /// See the module header.
    pub(crate) struct Spotlight(ObjectSubclass<imp::Spotlight>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Spotlight {
    /// Aim at `[start, end)` of `view`'s buffer.
    fn hold(&self, view: &gtk::TextView, start: i32, end: i32) {
        let buf = view.buffer();
        let ma = buf.create_mark(None, &buf.iter_at_offset(start.min(end)), true);
        let mb = buf.create_mark(None, &buf.iter_at_offset(start.max(end)), false);
        keep_in_place(&ma);
        keep_in_place(&mb);
        self.imp().marks.replace(Some((ma, mb)));
    }

    /// The box drawn now, in this widget's coordinates.
    #[cfg(all(test, feature = "gtk-integration-tests"))]
    pub(crate) fn boxed(&self) -> Option<graphene::Rect> {
        self.imp().rect.get()
    }

    /// Disconnect from the view and drop the marks. Idempotent.
    fn release(&self) {
        let imp = self.imp();
        if let Some((clock, id)) = imp.after_paint.take() {
            // The handler may already be gone: disposing an object drops every handler on
            // it, and a window closed mid-glow can dispose its frame clock while this still
            // holds a ref. A second disconnect is a GLib-CRITICAL ("has no handler with
            // id"), fatal under G_DEBUG=fatal-criticals. Seen in CI's Linux in-process run
            // (Ubuntu 26.04's GTK); GTK 4.6.9 keeps the handlers and does not show it.
            // SAFETY: `clock` is a live GObject (a strong ref is held) and `as_raw` is the
            // id GLib issued for a handler on it; the call only reads.
            let connected = unsafe {
                glib::gobject_ffi::g_signal_handler_is_connected(clock.as_ptr().cast(), id.as_raw())
                    != 0
            };
            if connected {
                clock.disconnect(id);
            }
        }
        if let Some((a, b)) = imp.marks.take() {
            for m in [a, b] {
                if let Some(buf) = m.buffer() {
                    buf.delete_mark(&m);
                }
            }
        }
    }

    /// Re-measure the box from the view, after a paint (see the module header).
    fn measure_from(&self, view: &gtk::TextView) {
        let imp = self.imp();
        if let Some(w) = imp.widget.borrow().as_ref() {
            imp.rect.set(self.widget_box(view, w));
            return;
        }
        let marks = imp.marks.borrow();
        let Some((ma, mb)) = marks.as_ref() else {
            return;
        };
        let buf = view.buffer();
        if ma.buffer().as_ref() != Some(&buf) || !view.is_mapped() {
            imp.rect.set(None);
            return;
        }
        let (mut s, mut e) = (buf.iter_at_mark(ma), buf.iter_at_mark(mb));
        let vis = view.visible_rect();
        // Only the on-screen part is measured, so a long span validates no line off
        // screen. A view with no allocation answers the last line (GTK4Rs/AP-263).
        if vis.height() <= 0 {
            imp.rect.set(None);
            return;
        }
        let (top, _) = view.line_at_y(vis.y());
        let (bottom, _) = view.line_at_y(vis.y() + vis.height() - 1);
        let mut bottom_end = bottom;
        bottom_end.forward_to_line_end();
        if s < top {
            s = top;
        }
        if e > bottom_end {
            e = bottom_end;
        }
        if s > e {
            imp.rect.set(None);
            return;
        }
        let r = |it: &gtk::TextIter| {
            let g = view.iter_location(it);
            Box2 {
                x: f64::from(g.x()),
                y: f64::from(g.y()),
                w: f64::from(g.width()),
                h: f64::from(g.height()),
            }
        };
        let viewport = Box2 {
            x: f64::from(vis.x()),
            y: f64::from(vis.y()),
            w: f64::from(vis.width()),
            h: f64::from(vis.height()),
        };
        let left = viewport.x + f64::from(view.left_margin());
        let right = viewport.right() - f64::from(view.right_margin());
        let (mut first, mut last) = (r(&s), r(&e));
        if imp.whole_rows.get() {
            (first.x, last.x) = (left, right);
        }
        let Some(b) = span_box(first, last, left, right, viewport) else {
            imp.rect.set(None);
            return;
        };
        // Buffer → view widget → this widget.
        let (wx, wy) =
            view.buffer_to_window_coords(gtk::TextWindowType::Widget, b.x as i32, b.y as i32);
        let Some((x, y)) = view.translate_coordinates(self, f64::from(wx), f64::from(wy)) else {
            imp.rect.set(None);
            return;
        };
        imp.rect.set(Some(graphene::Rect::new(
            x as f32, y as f32, b.w as f32, b.h as f32,
        )));
    }

    /// The box around an anchored widget, in this widget's coordinates, after a paint.
    /// Before its anchor line validates an anchored child sits at a parked, off-screen
    /// position, so the first frames may miss; it is re-measured every frame.
    fn widget_box(
        &self,
        view: &gtk::TextView,
        w: &glib::WeakRef<gtk::Widget>,
    ) -> Option<graphene::Rect> {
        let w = w.upgrade()?;
        if !w.is_mapped() || !view.is_mapped() {
            return None;
        }
        let b = w.compute_bounds(self)?;
        let pad = PAD as f32;
        let r = graphene::Rect::new(
            b.x() - pad,
            b.y() - pad,
            b.width() + 2.0 * pad,
            b.height() + 2.0 * pad,
        );
        let own = graphene::Rect::new(0.0, 0.0, self.width() as f32, self.height() as f32);
        r.intersection(&own)
    }
}

/// Play the glow over `[start, end)` (buffer char offsets) of `view`, floated on
/// `overlay` — the `GtkOverlay` the view's scroller sits in. Replaces a glow already
/// playing there. Does nothing when the desktop asks for no motion.
pub(crate) fn play(overlay: &gtk::Overlay, view: &gtk::TextView, start: i32, end: i32) {
    begin(overlay, view, |spot| spot.hold(view, start, end));
}

/// [`play`] around the whole of the line `at` is on: every row it wraps to, the full width
/// of the text column, so a short or an empty line glows as wide as a long one.
pub(crate) fn play_line(overlay: &gtk::Overlay, view: &gtk::TextView, at: &gtk::TextIter) {
    let (mut start, mut end) = (*at, *at);
    start.set_line_offset(0);
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    begin(overlay, view, |spot| {
        spot.imp().whole_rows.set(true);
        spot.hold(view, start.offset(), end.offset());
    });
}

/// [`play`] around a widget anchored in `view` (a table cell) rather than a span.
pub(crate) fn play_widget(
    overlay: &gtk::Overlay,
    view: &gtk::TextView,
    target: &impl IsA<gtk::Widget>,
) {
    let target = target.as_ref().downgrade();
    begin(overlay, view, move |spot| {
        spot.imp().widget.replace(Some(target));
    });
}

fn begin(overlay: &gtk::Overlay, view: &gtk::TextView, aim: impl FnOnce(&Spotlight)) {
    // At most one per pane: a second play moves the spotlight, it does not add one.
    let mut child = overlay.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        if let Ok(old) = c.downcast::<Spotlight>() {
            old.release();
            overlay.remove_overlay(&old);
        }
    }
    if !may_move(view) {
        return;
    }
    let Some(clock) = view.frame_clock() else {
        return;
    };

    let spot: Spotlight = glib::Object::new();
    spot.set_can_target(false);
    spot.set_can_focus(false);
    spot.set_halign(gtk::Align::Fill);
    spot.set_valign(gtk::Align::Fill);
    overlay.add_overlay(&spot);
    overlay.set_clip_overlay(&spot, true);

    aim(&spot);

    let id = clock.connect_after_paint(glib::clone!(
        #[weak]
        spot,
        #[weak]
        view,
        move |_| {
            let had = spot.imp().rect.get();
            spot.measure_from(&view);
            if spot.imp().rect.get() != had {
                spot.queue_draw();
            }
        }
    ));
    spot.imp().after_paint.replace(Some((clock, id)));

    // The clock starts when the span is first on screen, so a far scroll's travel does
    // not use up the glow before the reader can see it.
    let began = std::rc::Rc::new(std::cell::Cell::new(None::<i64>));
    let armed_at = std::rc::Rc::new(std::cell::Cell::new(None::<i64>));
    spot.add_tick_callback(move |spot, clock| {
        let now = clock.frame_time();
        let armed = *armed_at.get().get_or_insert(now);
        armed_at.set(Some(armed));
        let t0 = match began.get() {
            Some(t0) => t0,
            None if spot.imp().rect.get().is_some() => {
                began.set(Some(now));
                now
            }
            None if now - armed > GIVE_UP_US => return finish(spot),
            None => return glib::ControlFlow::Continue,
        };
        let t = (now - t0) as f64 / DURATION_US as f64;
        spot.imp().strength.set(envelope(t));
        spot.queue_draw();
        if t >= 1.0 {
            return finish(spot);
        }
        glib::ControlFlow::Continue
    });
}

/// End the glow: release the view and take the widget out of its overlay on the next
/// idle, not inside its own tick (GTK4Rs/AP-30's rule for unparenting mid-dispatch).
fn finish(spot: &Spotlight) -> glib::ControlFlow {
    spot.release();
    spot.imp().strength.set(0.0);
    let weak = spot.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(spot) = weak.upgrade() {
            if let Some(overlay) = spot.parent().and_downcast::<gtk::Overlay>() {
                overlay.remove_overlay(&spot);
            }
        }
    });
    glib::ControlFlow::Break
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_blooms_then_fades_to_nothing() {
        assert_eq!(envelope(0.0), 0.0);
        assert!(
            (envelope(BLOOM) - 1.0).abs() < 1e-9,
            "full strength at the end of the bloom"
        );
        assert!(envelope(0.5) > 0.0 && envelope(0.5) < 1.0);
        assert!(envelope(0.9) < envelope(0.5), "fading");
        assert_eq!(envelope(1.0), 0.0, "gone at the end");
        assert_eq!(envelope(-0.1), 0.0);
        assert_eq!(envelope(1.5), 0.0);
        // One pulse: rises, then never rises again.
        let samples: Vec<f64> = (0..=100).map(|i| envelope(f64::from(i) / 100.0)).collect();
        let peak = samples
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert!(
            samples[peak..].windows(2).all(|w| w[1] <= w[0]),
            "no second pulse"
        );
    }

    #[test]
    fn reduced_motion_or_animations_off_keep_the_glow_still() {
        assert!(motion_permitted(true, None), "GTK < 4.22, animations on");
        assert!(motion_permitted(true, Some(0)), "no preference");
        assert!(!motion_permitted(true, Some(1)), "reduce");
        assert!(!motion_permitted(false, None), "animations off");
        assert!(!motion_permitted(false, Some(0)));
    }

    /// The two ends of `glow`'s range are the `tab-drop-pulse` keyframes in
    /// `preview/css.rs` (blur/spread 4px 1px → 12px 5px), which this restates.
    #[test]
    fn the_glow_ranges_from_nothing_to_its_peak() {
        assert_eq!(glow(0.0), (4.0, 1.0, 0.0, 0.0));
        assert_eq!(glow(1.0), (12.0, 5.0, 0.25, 1.0));
    }

    const VP: Box2 = Box2 {
        x: 0.0,
        y: 100.0,
        w: 500.0,
        h: 300.0,
    };

    fn at(x: f64, y: f64) -> Box2 {
        Box2 {
            x,
            y,
            w: 1.0,
            h: 20.0,
        }
    }

    #[test]
    fn a_one_row_span_boxes_its_own_width() {
        let b = span_box(at(50.0, 150.0), at(120.0, 150.0), 10.0, 490.0, VP).unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (48.0, 148.0, 74.0, 24.0));
    }

    #[test]
    fn a_several_row_span_boxes_the_text_column() {
        let b = span_box(at(50.0, 150.0), at(120.0, 190.0), 10.0, 490.0, VP).unwrap();
        assert_eq!((b.x, b.y), (8.0, 148.0));
        assert_eq!((b.right(), b.bottom()), (492.0, 212.0));
    }

    #[test]
    fn the_box_is_clipped_to_the_viewport_and_absent_outside_it() {
        let b = span_box(at(50.0, 90.0), at(120.0, 390.0), 10.0, 490.0, VP).unwrap();
        assert_eq!((b.y, b.bottom()), (100.0, 400.0));
        assert_eq!(
            span_box(at(50.0, 500.0), at(120.0, 520.0), 10.0, 490.0, VP),
            None,
            "below the viewport"
        );
    }
}
