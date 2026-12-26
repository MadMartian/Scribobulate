//! **The face a task's box is written in**: two glyphs, `☐` and `☑`, drawn by this
//! application and embedded in the file with their characters, and the space after them.
//!
//! **Why not an installed face.** Left to the platform's font fallback, `☑` went to the
//! colour emoji face while `☐`, which that face does not have, went to a symbol face
//! (MEASURED on Linux: Noto Color Emoji and Noto Sans Symbols2). Cairo writes a colour
//! glyph to a PDF as a picture with no text, so the tick could not be copied, and it stood
//! half as wide again as the empty box. Asking for text presentation (U+FE0E) changes
//! nothing (MEASURED, Pango 1.50), and a named face holds only where it is installed. A
//! face of our own is one answer for every machine, so there is no fallback to get wrong.
//!
//! **What reaches the file.** Cairo embeds a user font as a Type 3 font: vector outlines
//! in the ink of the text, and the map back to characters that copying and reading aloud
//! use. The box and tick are [`crate::taskbox`]'s, the shapes the preview draws.

use super::BASE_PT;
use crate::taskbox::{
    checkmark_path, rounded_rect, CHECKMARK_STROKE, DESIGN_RADIUS, DESIGN_SIDE, DESIGN_STROKE,
};
use gtk::cairo::{self, ffi};
use std::ffi::c_ulong;

/// The box's side in ems: with its stroke, as tall as a capital letter.
const SIDE: f64 = 0.72;
/// How far below the baseline the box's lower edge runs, in ems, so that it sits level with
/// the letters beside it to the eye.
const DROP: f64 = 0.04;
/// The outline's width, in ems.
const STROKE: f64 = DESIGN_STROKE * SIDE / DESIGN_SIDE;
/// The width of either box, in ems: its ink and no more. An extractor (poppler) takes this
/// width for the size of the letters, and by it judges whether the gap after the box is a
/// space, so room given to the glyph itself joined the box to the word (`☑milk`).
const ADVANCE: f64 = SIDE + STROKE;
/// The width of the space written after a box, for a reader that copies what is written
/// rather than inferring it. Where the item's text begins is the caller's.
const SPACE_ADVANCE: f64 = 0.25;
/// The room after a box beside that space, in ems: an outline needs more than a letter.
const ROOM: f64 = 0.1;

/// The width a box takes beside its item, less the space after it, in points.
pub(super) const WIDTH_PT: f64 = (ADVANCE + ROOM) * BASE_PT;

/// Cairo's callback for one glyph, in a space one em square. The glyph is its character:
/// cairo maps the two one to one where a face states no other mapping.
unsafe extern "C" fn render_glyph(
    _face: *mut ffi::cairo_scaled_font_t,
    glyph: c_ulong,
    cr: *mut ffi::cairo_t,
    extents: *mut ffi::cairo_text_extents_t,
) -> ffi::cairo_status_t {
    let is = |character: char| c_ulong::from(u32::from(character)) == glyph;
    let blank = is(' ');
    // SAFETY: cairo hands both pointers live for the length of the call, and the context
    // borrowed here takes a reference of its own.
    let cr = unsafe {
        (*extents).x_advance = if blank { SPACE_ADVANCE } else { ADVANCE };
        cairo::Context::from_raw_none(cr)
    };
    if blank {
        return ffi::STATUS_SUCCESS;
    }
    let ticked = is(crate::export::TASK_DONE);
    match draw_box(&cr, ticked) {
        Ok(()) => ffi::STATUS_SUCCESS,
        Err(error) => error.into(),
    }
}

/// The box on the baseline, and the checkmark in it where `ticked`.
fn draw_box(cr: &cairo::Context, ticked: bool) -> Result<(), cairo::Error> {
    let unit = SIDE / DESIGN_SIDE;
    let (x, y) = (STROKE / 2.0, DROP - SIDE);
    cr.set_line_width(STROKE);
    rounded_rect(cr, x, y, SIDE, SIDE, DESIGN_RADIUS * unit);
    cr.stroke()?;
    if ticked {
        cr.set_line_width(CHECKMARK_STROKE * unit);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        checkmark_path(cr, x, y, SIDE);
        cr.stroke()?;
    }
    Ok(())
}

/// The face. One serves a whole export, so the file embeds one.
pub(super) fn new() -> cairo::FontFace {
    // SAFETY: the constructor returns a reference of the caller's, which the wrapper takes
    // (never null: cairo answers a failure with an object in an error state), and the
    // callback is a plain function that lives as long as the program.
    unsafe {
        let face = ffi::cairo_user_font_face_create();
        ffi::cairo_user_font_face_set_render_glyph_func(face, Some(render_glyph));
        cairo::FontFace::from_raw_full(face)
    }
}

/// Write `character`, one of the two boxes, and a space, with its left end on the baseline at
/// (`x`, `y`), in the context's own ink.
pub(super) fn show(cr: &cairo::Context, face: &cairo::FontFace, character: char, x: f64, y: f64) {
    cr.save().ok();
    cr.set_font_face(face);
    cr.set_font_size(BASE_PT);
    cr.move_to(x, y);
    cr.show_text(&format!("{character} ")).ok();
    cr.restore().ok();
}
