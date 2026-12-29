//! The CSS properties the reader takes from a `style` attribute, and no others.
//!
//! Applications that write HTML for a clipboard often say "bold" in a style rather than a
//! tag, and one wraps its whole output in `<b style="font-weight:normal">`.

use crate::table::Align;
use crate::work::charge;

/// The lightest numeric weight that reads as bold, as CSS's own `bolder` treats it.
const BOLD_FROM: u32 = 600;

/// What a `style` attribute says about the properties that matter here. `None` where it
/// says nothing, which is not the same as saying "normal".
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Style {
    pub(super) bold: Option<bool>,
    pub(super) italic: Option<bool>,
    pub(super) struck: bool,
    pub(super) align: Option<Align>,
    /// `display: none`, so the page does not show it.
    pub(super) hidden: bool,
    pub(super) drawn_list: Option<DrawnList>,
    /// `white-space: pre` exactly. `pre-wrap` is how some editors mark ordinary prose.
    pub(super) preformatted: bool,
}

/// What a word processor says of a list it wrote as paragraphs, each with its marker as
/// text: `mso-list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DrawnList {
    /// An item, and how deep it is; the outermost is 1.
    Item(usize),
    /// The marker.
    Marker,
}

/// The deepest level a word processor writes.
const MAX_LIST_LEVEL: usize = 9;

fn drawn_list(value: &str) -> Option<DrawnList> {
    if value == "ignore" {
        return Some(DrawnList::Marker);
    }
    let level = value
        .split_ascii_whitespace()
        .find_map(|word| word.strip_prefix("level"))?;
    let level: usize = level.parse().ok()?;
    Some(DrawnList::Item(level.clamp(1, MAX_LIST_LEVEL)))
}

pub(super) fn parse(style: &str) -> Style {
    charge(style.len());
    let mut out = Style::default();
    for declaration in style.split(';') {
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        let value = value.trim().to_ascii_lowercase();
        let value = value.trim_end_matches("!important").trim_end();
        match property.trim().to_ascii_lowercase().as_str() {
            "font-weight" => out.bold = weight(value).or(out.bold),
            "font-style" => match value {
                "italic" | "oblique" => out.italic = Some(true),
                "normal" => out.italic = Some(false),
                _ => {}
            },
            "text-decoration" | "text-decoration-line" => {
                out.struck = value.split_ascii_whitespace().any(|v| v == "line-through");
            }
            "text-align" => out.align = align(value).or(out.align),
            "display" => out.hidden = value == "none",
            "mso-list" => out.drawn_list = drawn_list(value),
            "white-space" => out.preformatted = value == "pre",
            _ => {}
        }
    }
    out
}

fn weight(value: &str) -> Option<bool> {
    match value {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        number => number.parse::<u32>().ok().map(|n| n >= BOLD_FROM),
    }
}

/// An alignment keyword, as CSS's `text-align` and HTML's `align` both spell it.
pub(super) fn align(value: &str) -> Option<Align> {
    match value.trim().to_ascii_lowercase().as_str() {
        "left" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" => Some(Align::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_is_read_both_ways() {
        assert_eq!(parse("font-weight:normal").bold, Some(false));
        assert_eq!(
            parse("color:red; Font-Weight: 700 !important").bold,
            Some(true)
        );
        assert_eq!(parse("font-weight:599").bold, Some(false));
        assert_eq!(parse("font-weight:600").bold, Some(true));
        assert_eq!(parse("color:red").bold, None);
    }

    #[test]
    fn only_exact_pre_is_preformatted() {
        assert!(parse("white-space: pre").preformatted);
        assert!(!parse("white-space: pre-wrap").preformatted);
    }

    #[test]
    fn the_other_properties() {
        assert!(parse("text-decoration: line-through red").struck);
        assert!(!parse("text-decoration: underline").struck);
        assert_eq!(parse("font-style:italic").italic, Some(true));
        assert_eq!(parse("text-align:right").align, Some(Align::Right));
        assert_eq!(parse("text-align:start").align, None);
        assert_eq!(parse("nonsense;;:;").bold, None);
    }
}
