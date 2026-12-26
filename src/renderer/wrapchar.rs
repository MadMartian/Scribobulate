//! The paragraph-level wrap decision for GTK below 4.7: which paragraphs of a render get
//! the `wrap-char` tag. The mechanism, the trade-off and the derivation of the limit are
//! in [`crate::tags`]'s `wrap` module; this is the one place that applies it, called by
//! both render routes (the full walk and a region walk) once every margin and scale tag
//! is on, so the width a paragraph really has is readable from the buffer.

use super::Renderer;
use crate::tags::TagName;
use gtk::pango;
use gtk::prelude::*;
use std::collections::HashMap;

/// The pixel GTK's text view keeps for the caret at the end of a line, outside the width
/// it wraps to.
const CARET_PX: i32 = 1;

/// The desktop's body font size in pixels: `gtk-font-name`'s size at `gtk-xft-dpi`.
/// 16 px (12 pt at 96 dpi, larger than any default) when there is no display to ask, so
/// the answer errs toward switching a paragraph rather than letting a run overflow.
fn body_em_px() -> f64 {
    const FALLBACK: f64 = 16.0;
    let Some(settings) = gtk::Settings::default() else {
        return FALLBACK;
    };
    let points = settings
        .gtk_font_name()
        .map(|name| gtk::pango::FontDescription::from_string(&name))
        .map(|d| f64::from(d.size()) / f64::from(gtk::pango::SCALE))
        .filter(|p| *p > 0.0)
        .unwrap_or(12.0);
    let dpi = match settings.gtk_xft_dpi() {
        d if d > 0 => f64::from(d) / 1024.0,
        _ => 96.0,
    };
    (points * dpi / 72.0).max(1.0)
}

/// How wide text will be drawn, a character at a time.
///
/// Each distinct character of each face is measured once, so a paragraph costs a table
/// lookup per character however long it is. The sum stands in for the shaped run: each
/// advance is rounded up to a whole pixel, which outweighs what kerning adds.
struct Advances {
    layout: pango::Layout,
    /// The preview's body face at its zoomed size: the desktop's font in the theme's family.
    body: pango::FontDescription,
    em: f64,
    faces: HashMap<pango::FontDescription, HashMap<char, i32>>,
}

impl Advances {
    fn new(family: Option<&str>, em: f64) -> Self {
        let mut body = gtk::Settings::default()
            .and_then(|s| s.gtk_font_name())
            .map(|name| pango::FontDescription::from_string(&name))
            .unwrap_or_default();
        if let Some(family) = family {
            body.set_family(family);
        }
        Self {
            layout: pango::Layout::new(&crate::pangospan::widget_font_context()),
            body,
            em,
            faces: HashMap::new(),
        }
    }

    /// The face a run under `tags` (ascending priority) is drawn in, as GTK resolves it:
    /// the last tag to state a family, weight or style wins, and scales multiply.
    fn face(&self, tags: &[gtk::TextTag]) -> pango::FontDescription {
        let mut face = self.body.clone();
        let mut scale = 1.0;
        for tag in tags {
            if let Some(family) = tag.family().filter(|_| tag.is_family_set()) {
                face.set_family(&family);
            }
            if tag.is_weight_set() {
                face.set_weight(pango::Weight::__Unknown(tag.weight()));
            }
            if tag.is_style_set() {
                face.set_style(tag.style());
            }
            if tag.is_scale_set() {
                scale *= tag.scale();
            }
        }
        face.set_absolute_size(self.em * scale * f64::from(pango::SCALE));
        face
    }

    /// The width in pixels of each of `chars` in `face`, appended to `out`.
    fn measure(&mut self, face: pango::FontDescription, chars: &[char], out: &mut Vec<i32>) {
        self.layout.set_font_description(Some(&face));
        let known = self.faces.entry(face).or_default();
        for &c in chars {
            let px = *known.entry(c).or_insert_with(|| {
                self.layout.set_text(c.encode_utf8(&mut [0; 4]));
                let (_ink, logical) = self.layout.extents();
                pango::units_to_double(logical.width()).ceil() as i32
            });
            out.push(px);
        }
    }
}

impl Renderer {
    /// Give every paragraph in `[from, to)` that holds a run too wide to be sure of
    /// fitting the narrowest pane a `wrap-char` tag naming the pane it does need, when
    /// this GTK needs it. Code blocks are skipped: they keep their own mode.
    pub(crate) fn mark_wide_runs(&self, from: i32, to: i32) {
        if !crate::tags::wrap_policy().char_for_wide_runs {
            return;
        }
        let cfg = &crate::config::config().view;
        let default_left = f64::from(crate::theme::px(cfg.left_margin, self.zoom));
        let default_right = f64::from(crate::theme::px(cfg.right_margin, self.zoom));
        let em = body_em_px() * self.zoom;
        let pane = f64::from(crate::window::MIN_WINDOW_WIDTH);
        let mut advances = Advances::new(crate::pangospan::page_family(&self.theme).as_deref(), em);

        // From the start of the line `from` falls in: a region begins where the summary
        // line it belongs to is still open, and a paragraph is decided as a whole.
        let mut line = self.buf().iter_at_offset(from);
        line.set_line_offset(0);
        while line.offset() < to {
            // A paragraph the region only partly rewrote (a summary line whose collapsed
            // preview came or went) may carry a mark decided against its old text.
            for tag in line.tags() {
                let mut first = line;
                if tag.name().is_some_and(|n| crate::tags::is_wrap_char(&n)) && first.forward_char()
                {
                    self.buf().remove_tag(&tag, &line, &first);
                }
            }
            let mut end = line;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            if end.offset() > line.offset() {
                self.mark_line(
                    &line,
                    &end,
                    &mut advances,
                    pane,
                    default_left,
                    default_right,
                );
            }
            if !line.forward_line() {
                break;
            }
        }
    }

    fn mark_line(
        &self,
        line: &gtk::TextIter,
        end: &gtk::TextIter,
        advances: &mut Advances,
        pane: f64,
        default_left: f64,
        default_right: f64,
    ) {
        let (mut left, mut right, mut scale) = (default_left, default_right, 1.0);
        for tag in line.tags() {
            if tag
                .name()
                .is_some_and(|n| TagName::is_code_block(n.as_str()))
            {
                return;
            }
            // Ascending priority, so the last tag to set a margin wins, and scales multiply,
            // as in layout.
            if tag.is_left_margin_set() {
                left = f64::from(tag.left_margin());
            }
            if tag.is_right_margin_set() {
                right = f64::from(tag.right_margin());
            }
            if tag.is_scale_set() {
                scale *= tag.scale();
            }
        }
        // An anchored child is one U+FFFC; it breaks like a space for this purpose.
        let text = self.buf().slice(line, end, true).replace('\u{FFFC}', " ");
        let limit = crate::tags::run_limit(pane - left - right, advances.em * scale);
        let runs = crate::tags::runs_longer_than(&text, limit);
        if runs.is_empty() {
            return;
        }
        let widths = self.advances_of(line, end, &text, advances);
        let widest = runs
            .into_iter()
            .map(|run| {
                widths[run]
                    .iter()
                    .fold(0, |sum: i32, w| sum.saturating_add(*w))
            })
            .max()
            .unwrap_or(0);
        let need = widest.saturating_add((left + right) as i32 + CARET_PX);
        if let Some(tag) = crate::tags::tag_for_need(&self.buf().tag_table(), need) {
            let mut first_end = *line;
            first_end.forward_char();
            self.buf().apply_tag(&tag, line, &first_end);
        }
    }

    /// The width of every character of `text`, the paragraph `[line, end)`, each in the
    /// face its own tags give it. One walk along the tag toggles, so linear in both.
    fn advances_of(
        &self,
        line: &gtk::TextIter,
        end: &gtk::TextIter,
        text: &str,
        advances: &mut Advances,
    ) -> Vec<i32> {
        let chars: Vec<char> = text.chars().collect();
        let mut widths = Vec::with_capacity(chars.len());
        let mut at = *line;
        while widths.len() < chars.len() {
            let face = advances.face(&at.tags());
            let mut next = at;
            if !next.forward_to_tag_toggle(None::<&gtk::TextTag>) || next.offset() > end.offset() {
                next = *end;
            }
            let from = widths.len();
            let to = ((next.offset() - line.offset()) as usize).clamp(from + 1, chars.len());
            advances.measure(face, &chars[from..to], &mut widths);
            at = next;
        }
        widths
    }
}
