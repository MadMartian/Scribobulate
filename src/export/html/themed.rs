//! The exported file's look: what the active theme and the review apparatus add to the
//! structure [`super::structure`] writes.

use super::structure::{escape, escape_attr, img_element, AheadOf, Presentation};
use super::{base64, claim_class, number_room_attr, task_marker_html, SpriteUris};
use crate::annotate::ClaimStyle;
use crate::export::{Align, ExportDoc, ImageRef, ImageSource};
use crate::theme::Theme;
use std::fmt::Write as _;

/// The theme is here because a construct's HTML can depend on a theme key — a task
/// item's marker is a `<input type=checkbox>` unless the theme states a glyph or a
/// sprite for it, in which case the artefact must show what the preview shows (TDD
/// 25.3).
pub(super) struct Themed<'a> {
    pub(super) doc: &'a ExportDoc,
    pub(super) theme: &'a Theme,
    /// Shared with `stylesheet`, so a sprite named by both the sheet and the body is
    /// decoded and encoded once for the whole artefact.
    pub(super) uris: &'a SpriteUris,
}

impl Presentation for Themed<'_> {
    fn heading_attrs(&self, id: &str, out: &mut String) {
        let _ = write!(out, " id=\"{}\"", escape_attr(id));
    }

    /// The emoji-free alias (`anchors`) as an empty anchor of its own, so
    /// `#escalations` reaches `## 🚨 Escalations` in the artefact as it does on
    /// screen. Empty and inline, it changes nothing a reader sees.
    fn heading_lead(&self, alias: Option<&str>, out: &mut String) {
        if let Some(alias) = alias {
            self.anchor(alias, out);
        }
    }

    /// The level's marker, INSIDE the heading element and after its text — the
    /// artefact's half of `renderer::emit::insert_heading_marker`. Inline rather
    /// than a `::after` pseudo-element so it inherits the heading's own line box
    /// and lands on the last line of a wrapped heading, which is where the
    /// preview puts it.
    ///
    /// `height` from the theme with `width: auto`, mirroring the preview's
    /// "height from `heading_marker_size`, width from the sprite's aspect" — a
    /// square box here would stretch the non-square markers the preview does not.
    /// `vertical-align: baseline` is what the preview gets for free from Pango
    /// placing the shape on the baseline.
    fn heading_tail(&self, level: u8, out: &mut String) {
        let slot = crate::theme::heading_slot(level);
        if let Some((uri, _, _)) = self.theme.sprites.heading_marker[slot]
            .as_ref()
            .and_then(|r| self.uris.get(r))
        {
            let h = self.theme.metrics.heading_marker_size[slot];
            let _ = write!(
                out,
                " <img src=\"{uri}\" alt=\"\" style=\"height: {h}px; width: auto; \
                 vertical-align: baseline;\">"
            );
        }
    }

    fn anchor(&self, name: &str, out: &mut String) {
        let _ = write!(out, "<span id=\"{}\"></span>", escape_attr(name));
    }

    /// The list is CLASSED per list, but the marker is SUPPRESSED per item — the two are
    /// not the same question, and answering the second with the first is what made a
    /// mixed list lose its plain items' bullets. This class is the semantic "this list
    /// contains tasks" (GitHub's markup shape), carrying no marker rule of its own. The
    /// suppression belongs to `li.task-list-item`, because only an item that draws its
    /// own checkbox has anything to stand in for it — which is exactly the preview's
    /// model, where markers are drawn per item in the gutter.
    fn list_attrs(&self, has_tasks: bool) -> &'static str {
        if has_tasks {
            " class=\"task-list\""
        } else {
            ""
        }
    }

    /// A browser hangs a number to the left of the list's indent, whatever stands there: a
    /// quote's bar, or the edge of the page.
    fn number_room(&self, widest: u64) -> String {
        number_room_attr(self.theme, widest)
    }

    fn item_attrs(&self, is_task: bool) -> &'static str {
        if is_task {
            " class=\"task-list-item\""
        } else {
            ""
        }
    }

    /// The theme may stand a glyph or a sprite in for the drawn checkbox (TDD 18.24).
    /// Where it does, the artefact shows what the PREVIEW shows (25.3) rather than a
    /// control the preview is not drawing.
    fn task_marker(&self, checked: bool) -> Option<String> {
        task_marker_html(self.theme, checked, self.uris)
    }

    fn task_gutter(&self, ahead_of: AheadOf) -> (&'static str, &'static str) {
        let open = match ahead_of {
            AheadOf::Text => "<span class=\"task-gutter\">",
            AheadOf::Block => "<span class=\"task-gutter ahead\">",
        };
        (open, "</span>")
    }

    fn cell_break(&self) -> &'static str {
        super::structure::BREAK
    }

    fn cell_attrs(&self, align: Option<&Align>) -> &'static str {
        match align {
            // An unaligned column is flush left (TDD 2.2d) and must SAY so: a browser's
            // default sheet centres `<th>`, so no class means a centred header.
            Some(Align::Left) | Some(Align::None) | None => " class=\"a-l\"",
            Some(Align::Center) => " class=\"a-c\"",
            Some(Align::Right) => " class=\"a-r\"",
        }
    }

    /// The claim highlight.
    ///
    /// **The `id` here and the comment ([`Self::comment_in_line`]) ride the TAIL fragment
    /// only.** A claim spanning inline markup is several fragments, and emitting both per
    /// fragment wrote the comment N times and N duplicate `id="claim-N"` — invalid HTML,
    /// and it makes the comment's own back-link ambiguous (F-AP-B-204). The other fragments
    /// carry the class alone, which is what the highlight styling reads.
    fn claim_open(&self, idx: usize, style: ClaimStyle, tail: bool, out: &mut String) {
        let class = claim_class(style);
        if tail {
            let _ = write!(out, "<span class=\"{class}\" id=\"claim-{}\">", idx + 1);
        } else {
            let _ = write!(out, "<span class=\"{class}\">");
        }
    }

    fn claim_close(&self, _style: ClaimStyle, out: &mut String) {
        out.push_str("</span>");
    }

    /// The comment beside its claim — the in-file review loop is the product thesis, so an
    /// export that drops the review is the wrong document (TDD 25.13). A `<span>`: a browser
    /// ends the paragraph at an `<aside>`, and what follows the comment would be outside it.
    fn comment_in_line(&self, idx: usize, out: &mut String) {
        if let Some(text) = self.comment_text(idx) {
            let _ = write!(out, "<span class=\"comment\" role=\"note\">{text}</span>");
        }
    }

    /// It has no claim, so its number leads to itself.
    fn comment_block(&self, idx: usize, out: &mut String) {
        if let Some(text) = self.comment_text(idx) {
            let _ = writeln!(
                out,
                "<aside class=\"comment\" id=\"claim-{}\">{text}</aside>",
                idx + 1
            );
        }
    }

    fn image(&self, img: &ImageRef, out: &mut String) {
        match &img.source {
            // A data URI, so the artefact still renders after being moved, renamed or
            // sent on — a relative path breaks the moment the file is moved, which is
            // the only reason anyone exported it (TDD 25.12).
            ImageSource::Embedded { bytes, mime } => {
                img_element(img, &format!("data:{mime};base64,{}", base64(bytes)), out);
            }
            ImageSource::Remote(url) => img_element(img, &escape_attr(url), out),
            // A visible placeholder with the reason, never a silent gap — the same
            // choice the preview makes, so a reader can tell an image was expected.
            ImageSource::Missing(reason) => {
                let _ = write!(
                    out,
                    "<span class=\"missing-image\" title=\"{}\">{}</span>",
                    escape_attr(reason),
                    escape(reason)
                );
            }
        }
    }
}

impl Themed<'_> {
    /// A comment as it is shown wherever it stands: its number, which leads to its claim, and
    /// its words. `None` for a bare highlight, which has no comment (TDD 17.67).
    fn comment_text(&self, idx: usize) -> Option<String> {
        let comment = &self.doc.annotations.get(idx)?.comment;
        let number = idx + 1;
        (!comment.is_empty()).then(|| {
            format!(
                "<a href=\"#claim-{number}\">{number}</a> {}",
                escape(comment)
            )
        })
    }
}
