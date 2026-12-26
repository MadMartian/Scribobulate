//! **Where the first row of a list item's text stands**: how far its baseline is below the
//! top of its line, so that the marker drawn beside it can stand on the same one.
//!
//! A row is as tall as the tallest face drawn on it, and which faces those are is the text's
//! own affair: Japanese, Urdu or an emoji in a page set in a Latin font takes another. So the
//! baseline cannot be told from the page's font. GTK keeps the row it laid out to itself, but
//! for `iter_location`, which a paint may not call (GTK4Rs/AP-22, GTK4Rs/AP-89), and which
//! gives no baseline. The row is therefore laid out again here, from the text and its tags.
//!
//! That costs a layout for each marker on screen, so what it finds is remembered: see
//! [`FirstRows`].

use gtk::pango;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

/// What a first row's place depends on beside the text and its tags: the context's serial (the
/// font, its size and the language), the width it wraps at, and the height of its whole line,
/// which changes when a picture on it is loaded or resized.
type Laid = (u32, i32, i32);

/// The first rows laid out so far, by the offset their line begins at.
///
/// Stale when the text changes, and every render that changes it replaces the list markers:
/// `set_list_markers` is the one place this is cleared. Anything else that moves a row is in
/// the [`Laid`] it was found for.
#[derive(Default)]
pub(crate) struct FirstRows(RefCell<HashMap<i32, (Laid, f32)>>);

impl FirstRows {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// How far below the top of the line at `first`, `height` tall, its first row's baseline
    /// is. `column` is the width between the view's own margins and `ascent` that of the
    /// page's font, which a line that begins with something other than text is given.
    pub(super) fn baseline(
        &self,
        view: &gtk::TextView,
        first: &gtk::TextIter,
        height: i32,
        column: i32,
        ascent: f32,
    ) -> f32 {
        let laid = (view.pango_context().serial(), column, height);
        if let Some((_, found)) = self
            .0
            .borrow()
            .get(&first.offset())
            .filter(|(at, _)| *at == laid)
        {
            return *found;
        }
        let found = lay_out(view, first, column, ascent);
        self.0.borrow_mut().insert(first.offset(), (laid, found));
        found
    }
}

/// More characters than fit on a row, for each of its own heights the row is wide: a letter is
/// seldom narrower than a fifth of that.
const PER_ROW_HEIGHT: i32 = 8;

fn lay_out(view: &gtk::TextView, first: &gtk::TextIter, column: i32, ascent: f32) -> f32 {
    // A tag's property holds where it has the highest priority of those that set it, and
    // `tags()` lists them by priority. Scale is the exception: see `style`.
    let (mut above, mut wrap) = (view.pixels_above_lines(), view.wrap_mode());
    let (mut left, mut right) = (0, 0);
    for tag in first.tags() {
        if tag.is_pixels_above_lines_set() {
            above = tag.pixels_above_lines();
        }
        if tag.property::<bool>("wrap-mode-set") {
            wrap = tag.wrap_mode();
        }
        if tag.is_left_margin_set() {
            left = tag.left_margin() - view.left_margin();
        }
        if tag.is_right_margin_set() {
            right = tag.right_margin() - view.right_margin();
        }
    }
    let above = above as f32;
    let control = crate::widgets::disclosure::height_at(first);
    // A table or a picture: the marker stands at its top, as beside a row of plain text.
    if first.child_anchor().is_some() && control.is_none() {
        return above + ascent;
    }

    let width = (column - left - right).max(1);
    let mut end = *first;
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    let most = (width as f32 / ascent.max(1.0)) as i32 * PER_ROW_HEIGHT;
    if end.offset() - first.offset() > most {
        end.set_offset(first.offset() + most.max(1));
    }

    let (mut text, attrs) = (String::new(), pango::AttrList::new());
    let mut at = *first;
    while at < end {
        let mut next = at;
        next.forward_to_tag_toggle(gtk::TextTag::NONE);
        if next > end || next <= at {
            next = end;
        }
        let from = text.len();
        // `slice`, which keeps a character for each thing anchored in the text.
        text.push_str(&at.slice(&next));
        style(&attrs, &at, from..text.len());
        for (index, _) in text[from..].match_indices(ANCHOR) {
            let mut child = at;
            child.forward_chars(text[from..from + index].chars().count() as i32);
            shape(&attrs, &child, from + index);
        }
        at = next;
    }
    let layout = view.create_pango_layout(Some(&text));
    layout.set_attributes(Some(&attrs));
    if wrap != gtk::WrapMode::None {
        layout.set_wrap(match wrap {
            gtk::WrapMode::Char => pango::WrapMode::Char,
            gtk::WrapMode::WordChar => pango::WrapMode::WordChar,
            _ => pango::WrapMode::Word,
        });
        layout.set_width(width * pango::SCALE);
    }
    above + layout.baseline() as f32 / pango::SCALE as f32
}

/// What `GtkTextBuffer` holds in the place of an anchored widget.
const ANCHOR: char = '\u{fffc}';

/// Give `range` of the text the face and the size its tags give it at `at`.
fn style(attrs: &pango::AttrList, at: &gtk::TextIter, range: std::ops::Range<usize>) {
    let put = |mut attr: pango::Attribute| {
        attr.set_start_index(range.start as u32);
        attr.set_end_index(range.end as u32);
        attrs.change(attr);
    };
    let mut face = pango::FontDescription::new();
    // In order of priority: `merge` and `change` replace what a lower one set. GTK
    // multiplies the scales, as `renderer::wrapchar` does: a superscript in a heading is
    // both.
    let mut scale = None;
    for tag in at.tags() {
        face.merge(tag.font_desc().as_ref(), true);
        if tag.is_scale_set() {
            scale = Some(scale.unwrap_or(1.0) * tag.scale());
        }
        if tag.is_rise_set() {
            put(pango::AttrInt::new_rise(tag.rise()).upcast());
        }
    }
    if let Some(scale) = scale {
        put(pango::AttrFloat::new_scale(scale).upcast());
    }
    if !face.set_fields().is_empty() {
        put(pango::AttrFontDesc::new(&face).upcast());
    }
}

/// Give the character at `index` the room of the widget anchored at `at`, which stands on the
/// baseline.
fn shape(attrs: &pango::AttrList, at: &gtk::TextIter, index: usize) {
    let Some(anchor) = at.child_anchor() else {
        return;
    };
    let widgets = anchor.widgets();
    let Some(widget) = widgets.first() else {
        return;
    };
    let height = crate::widgets::disclosure::height_at(at).unwrap_or_else(|| widget.height());
    let room = pango::Rectangle::new(
        0,
        -height * pango::SCALE,
        widget.width() * pango::SCALE,
        height * pango::SCALE,
    );
    let mut attr = pango::AttrShape::new(&room, &room);
    attr.set_start_index(index as u32);
    attr.set_end_index((index + ANCHOR.len_utf8()) as u32);
    attrs.change(attr);
}

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    /// The row laid out here is as tall as GTK's where two tags scale one run, as a
    /// superscript in a heading does: the scales multiply.
    ///
    /// Mutation: taking the last tag's scale alone puts the baseline about half as far down.
    #[gtktest::test]
    fn two_scales_on_a_run_multiply_as_gtk_draws_them() {
        let view = gtk::TextView::new();
        let buffer = view.buffer();
        buffer.set_text("Heading\n");
        let baseline = |view: &gtk::TextView| {
            let first = view.buffer().start_iter();
            FirstRows::default().baseline(view, &first, 0, 600, 0.0)
        };
        let plain = baseline(&view);
        let plain_height = view.iter_location(&buffer.start_iter()).height();
        for scale in [2.0, 0.5] {
            let tag = gtk::TextTag::builder().scale(scale).build();
            buffer.tag_table().add(&tag);
            buffer.apply_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
        }
        let height = view.iter_location(&buffer.start_iter()).height();
        assert!(
            (height - plain_height).abs() <= 1,
            "precondition: GTK multiplies 2.0 by 0.5: {plain_height} then {height}"
        );
        let scaled = baseline(&view);
        assert!(
            (scaled - plain).abs() <= 1.0,
            "the baseline was {plain} unscaled and is {scaled}"
        );
    }
}
