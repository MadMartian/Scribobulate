//! Whether GTK is still measuring a text view that was given another width.
//!
//! The lines of a re-wrapped page keep their old heights until GTK reaches them, so nothing
//! about a line says that its height is out of date.

use crate::saferizer::qdata_key::QdataKey;

const REWRAPPING: QdataKey<bool> = QdataKey::new("scrib-rewrapping");

/// `view` has another width: it is being measured until GTK says otherwise. One wait at a
/// time, for a later width only holds that wait back longer.
pub(crate) fn note_rewrap(view: &gtk::TextView) {
    if is_rewrapping(view) {
        return;
    }
    REWRAPPING.set(view, true);
    super::after_line_heights_validated(view, |view| REWRAPPING.set(view, false));
}

/// Whether the heights of `view`'s lines may still be those of another width.
pub(crate) fn is_rewrapping(view: &gtk::TextView) -> bool {
    REWRAPPING.get(view).unwrap_or(false)
}
