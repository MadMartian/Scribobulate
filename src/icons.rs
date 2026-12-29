//! Compile-checked icon names (GTK4Rs/AP-48).
//!
//! Icon names passed to `Button::from_icon_name` / `Widget::set_icon_name` /
//! `Image::from_icon_name` are stringly-typed: a typo, or a name absent from the
//! active icon theme and the bundled fallback set, silently renders the
//! broken-image placeholder with **no** compile error. This enum centralises the
//! icon-name literals the app hands to those calls, so a typo becomes a compile
//! error and the whole set is enumerable and testable (see the resolution test
//! at the bottom of this file).
//!
//! Scope: this covers BOTH the direct-literal call sites AND the icon names
//! carried as data in the command-descriptor tables (`crate::app::commands` —
//! `Cmd`, `ViewCmd`, `FmtCmd`). `Cmd`/`ViewCmd` carry an [`Icon`]; `FmtCmd` carries
//! an `Option<Icon>` (`None` = "no icon, fall back to the glyph" — the old
//! empty-string sentinel). Every variant has a real call site, so the whole set is
//! enumerated by [`Icon::every`] — derived from an exhaustive `match`, so a new
//! variant cannot be added without joining it — and resolution-checked in one place.

/// A compile-checked icon name. Call [`Icon::name`] to get the freedesktop icon
/// name string to hand to a GTK icon-consuming constructor/setter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    /// The application's own icon, named by application ID (GTK resolves a
    /// window's icon and the About dialog's logo by app ID, not by filename).
    /// This literal is the source of truth: `crate::APP_ID` is *defined as*
    /// `Icon::App.name()`, so this arm must not refer back to it.
    /// Bundled in the GResource: before that it resolved ONLY where
    /// `packaging/linux/install.sh` had dropped it into `hicolor`, so any uninstalled run — every
    /// `cargo run`, and any packaging path that does not install into an icon
    /// theme — put the broken-image placeholder in the About dialog. Note this
    /// masks itself on a developer box: once `packaging/linux/install.sh` has run the icon
    /// resolves from hicolor forever after. The same gap is *unmaskable* on
    /// **Windows**, which has no `packaging/linux/install.sh` step at all (the staged tree ships
    /// only gvsbuild's stock Adwaita + hicolor), so the title bar, taskbar and
    /// Alt+Tab all fell back to GTK's generic default until this was bundled.
    /// Not `-symbolic`: it keeps its own palette instead of being recoloured to
    /// the theme foreground.
    App,
    /// GTK's built-in broken-image placeholder (not a `-symbolic` name); always
    /// present on every GTK4 install. Used for a failed inline image.
    ImageMissing,
    /// Tab-strip "scroll left" chevron.
    GoPrevious,
    /// Tab-strip "scroll right" chevron.
    GoNext,
    /// Close affordance (tab close ×, sidebar-pane close, find-bar close).
    WindowClose,
    /// Outline "expand all" header button (bundled fallback for Adwaita).
    ExpandAll,
    /// Outline "collapse all" header button (bundled fallback for Adwaita).
    CollapseAll,
    /// Find-bar "previous match".
    GoUp,
    /// Find-bar "next match".
    GoDown,
    /// The sidebar panes' filter toggle (the outline's and the annotations viewer's
    /// magnifier). GTK itself bundles this name in its own resources — `GtkSearchEntry`
    /// draws it — so it resolves on every GTK 4 install whatever the host theme carries.
    SystemSearch,
    /// Find-bar history drop-downs (recent searches / recent replacements).
    /// Bundled: the name is a *legacy* freedesktop action that this host's
    /// Adwaita 41 still carries, which proves nothing about the Adwaita 50 the
    /// Windows staging tree ships — the same drift that cost
    /// `emblem-synchronizing-symbolic` (see `data/resources.gresource.xml`). A
    /// host theme that has it still wins; our copy is the fallback.
    DocumentOpenRecent,
    /// Conflict toast warning glyph.
    DialogWarning,
    /// Info toast: reload / generic-refresh notice. Also File ▸ Reload.
    ViewRefresh,
    /// Info toast: successful-save notice. Also File ▸ Save.
    DocumentSave,
    /// Toolbar "move tab to new window".
    SendTo,
    /// Toolbar outline-sidebar toggle.
    ViewList,
    /// Toolbar annotations-viewer toggle. An APP-OWNED name (`scribobulate-*`),
    /// bundled in the GResource: the generic name this used to carry,
    /// `mail-mark-important-symbolic`, resolves in a host theme that draws it as
    /// something unrelated (Breeze: a badged envelope), and a host theme beats a
    /// bundled icon of the same name. No host carries a `scribobulate-*` name, so
    /// the bundled speech-bubble art always wins.
    Annotations,
    /// The toolbar Annotate section's Comment button. APP-OWNED and bundled, like
    /// [`Icon::Annotations`], whose speech bubble it shares: no host theme names an
    /// "add a comment" glyph.
    AnnotateComment,
    /// The toolbar Annotate section's Add button (suggest an addition). APP-OWNED and
    /// bundled: no host theme names a "suggest an insertion" glyph.
    AnnotateAdd,
    /// The toolbar Annotate section's Replace button (suggest a replacement).
    /// APP-OWNED and bundled, for the same reason as [`Icon::AnnotateAdd`].
    AnnotateReplace,
    /// The toolbar Annotate section's Delete button (suggest a deletion). APP-OWNED
    /// and bundled, for the same reason as [`Icon::AnnotateAdd`].
    AnnotateDelete,
    /// Toolbar "go to line".
    GoJump,
    /// Toolbar "show unsafe images" toggle. An APP-OWNED name (`scribobulate-*`),
    /// bundled in the GResource, for the same reason as [`Icon::Annotations`]: the
    /// generic `emblem-photos-symbolic` it used to carry is drawn by Breeze as two
    /// overlapping rectangles, and is absent from gvsbuild's Adwaita 50.0 (GTK4Rs/AP-48),
    /// so a generic name gave a different glyph, or a placeholder, per platform.
    /// The bundled framed-landscape art now draws everywhere. Also stands in the page for
    /// an image that is still being fetched.
    UnsafeImages,
    /// Toolbar split "swap panes" toggle.
    ObjectFlipHorizontal,
    /// Toolbar split "vertical split" toggle.
    ObjectFlipVertical,
    /// Toolbar zoom-in: a magnifier outline holding a plus. An APP-OWNED name
    /// (`scribobulate-*`), bundled in the GResource. Adwaita's own `zoom-in-symbolic`
    /// (41 and 43) is a filled rounded square with the glyph cut out, far heavier than
    /// the line glyphs beside it, and a host theme beats a bundled icon of the same
    /// name (GTK4Rs/AP-102), so only an app-owned name lets the line art draw.
    ZoomIn,
    /// Toolbar zoom-reset: the same magnifier holding "1:1". APP-OWNED and bundled,
    /// for the reason given on [`Icon::ZoomIn`].
    ZoomOriginal,
    /// Toolbar zoom-out: the same magnifier holding a minus. APP-OWNED and bundled,
    /// for the reason given on [`Icon::ZoomIn`].
    ZoomOut,

    // ── command-descriptor-table icons (crate::app::commands) ─────────────────
    // Toolbar/menu buttons built from FILE_CMDS / EDIT_CMDS / VIEW_CMDS /
    // FORMAT_CMDS. All SYMBOLIC on purpose (GTK4Rs/AP-174: a symbolic icon recolours to
    // the theme foreground, so it stays visible on a dark variant). The nine
    // former full-colour names — document-new/open/save/save-as, edit-copy/cut/
    // delete/select-all, application-exit — were swapped to their `-symbolic`
    // variants (Wave 13); all verified present in breeze, breeze-dark, and Adwaita.
    /// File ▸ New Document.
    DocumentNew,
    /// File ▸ Open.
    DocumentOpen,
    /// File ▸ Save As.
    DocumentSaveAs,
    /// File ▸ Auto-Reload toggle. Bundled fallback for the same reason as
    /// the generic name `emblem-photos-symbolic` — absent from gvsbuild's Adwaita 50.0.
    EmblemSynchronizing,
    /// File ▸ Load Unsafe Linked Documents toggle; also Format ▸ Insert Link and
    /// Edit ▸ Copy Link Location (all three name a *link*, and the enum is a
    /// name-per-glyph, not a name-per-command — `EditCopy` already serves Copy
    /// and Copy Full Path the same way).
    InsertLink,
    /// File/Edit ▸ Exit (menu only — Exit is not on the toolbar).
    ApplicationExit,
    /// View ▸ Preview toggle.
    DocumentPageSetup,
    /// View ▸ Edit toggle.
    DocumentEdit,
    /// View ▸ Side by Side toggle.
    ViewDual,
    /// Edit ▸ Undo.
    EditUndo,
    /// Edit ▸ Redo.
    EditRedo,
    /// Edit ▸ Copy; also File ▸ Copy Full Path.
    EditCopy,
    /// Edit ▸ Cut.
    EditCut,
    /// Edit ▸ Paste.
    EditPaste,
    /// Edit ▸ Copy Document (bundled fallback — no standard whole-document-copy
    /// icon exists on the common themes; ships in `data/icons`).
    CopyDocument,
    /// Edit ▸ Delete.
    EditDelete,
    /// Edit ▸ Select All.
    EditSelectAll,
    /// Edit ▸ Focus Here (TDD 9.41). Bundled: a viewfinder closing on a dot; no
    /// common theme names "show this place in the other pane".
    FocusHere,
    /// Edit ▸ Find.
    EditFind,
    /// Edit ▸ Find & Replace.
    EditFindReplace,
    /// Format ▸ Bold.
    FormatTextBold,
    /// Format ▸ Italic.
    FormatTextItalic,
    /// Format ▸ Strikethrough.
    FormatTextStrikethrough,
    /// Format ▸ Superscript.
    FormatTextSuperscript,
    /// Format ▸ Subscript.
    FormatTextSubscript,
    /// Format ▸ Bulleted List.
    FormatListUnordered,
    /// Format ▸ Numbered List.
    FormatListOrdered,
    /// Format ▸ Task List. APP-OWNED and bundled: no common theme names a checklist
    /// glyph, and the text glyph it replaces (U+2611) drew from the colour-emoji font
    /// on Linux, a filled blue box that ignored the theme (TDD 9.31).
    TaskList,
    /// Format ▸ Increase Indent.
    FormatIndentMore,
    /// Format ▸ Decrease Indent.
    FormatIndentLess,
    /// Format ▸ Insert Image.
    InsertImage,
    /// Format ▸ Insert Table.
    ViewGrid,
    /// The paused-animation corner badge (TDD 27.8). The
    /// STATE glyph, never `media-playback-start-symbolic` — that is the
    /// click-to-play idiom, and this paint-only badge offers no interaction
    /// to promise. Both names ship in GTK's own icon set; verified by
    /// render, not `has_icon` (GTK4Rs/AP-48; GTK4Rs/AP-174 is this project's own
    /// instance of the same lesson). Painted directly by
    /// `animation::paintable::badge`, never through `format_button`'s
    /// glyph-fallback path, so this is `MustResolve` below.
    MediaPlaybackPause,
}

/// The application ID — also the app's icon name, which is why it lives here
/// beside the literal rather than at a crate root. The two roles genuinely are one
/// string: GTK resolves a window's icon and the About dialog's logo by app ID.
///
/// **Defined once, in the module both crate roots already share.** It used to be
/// declared separately in `src/lib.rs` AND `src/gtk_suite.rs` — the second crate
/// root the main-thread GTK suite needs — where the suite's copy was dead code
/// masked by that root's `#![allow(dead_code)]`, so nothing would have reported the
/// two drifting apart. The cross-reference gate's check 4 compares the roots' module
/// lists and does not see constants, so it could not have caught it either. Both
/// roots now re-export this one definition.
///
/// `allow(dead_code)` is narrow and load-bearing, exactly as `suite_registry::Case`'s
/// is: `tests/icon_resolution.rs` pulls this file in with `#[path]` to check icon-name
/// resolution and has no application to identify, so the constant is genuinely unread
/// in that one compilation. The alternative — leaving the definition in the crate
/// roots so that target never sees it — is the duplication this moved here to remove.
#[allow(dead_code)]
pub(crate) const APP_ID: &str = Icon::App.name();

impl Icon {
    /// The freedesktop icon name for this icon.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Icon::App => "com.extollit.scribobulate",
            Icon::ImageMissing => "image-missing",
            Icon::GoPrevious => "go-previous-symbolic",
            Icon::GoNext => "go-next-symbolic",
            Icon::WindowClose => "window-close-symbolic",
            Icon::ExpandAll => "expand-all-symbolic",
            Icon::CollapseAll => "collapse-all-symbolic",
            Icon::GoUp => "go-up-symbolic",
            Icon::GoDown => "go-down-symbolic",
            Icon::SystemSearch => "system-search-symbolic",
            Icon::DocumentOpenRecent => "document-open-recent-symbolic",
            Icon::DialogWarning => "dialog-warning-symbolic",
            Icon::ViewRefresh => "view-refresh-symbolic",
            Icon::DocumentSave => "document-save-symbolic",
            Icon::SendTo => "send-to-symbolic",
            Icon::ViewList => "view-list-symbolic",
            Icon::Annotations => "scribobulate-annotations-symbolic",
            Icon::AnnotateComment => "scribobulate-annotate-comment-symbolic",
            Icon::AnnotateAdd => "scribobulate-annotate-add-symbolic",
            Icon::AnnotateReplace => "scribobulate-annotate-replace-symbolic",
            Icon::AnnotateDelete => "scribobulate-annotate-delete-symbolic",
            Icon::GoJump => "go-jump-symbolic",
            Icon::UnsafeImages => "scribobulate-unsafe-images-symbolic",
            Icon::ObjectFlipHorizontal => "object-flip-horizontal-symbolic",
            Icon::ObjectFlipVertical => "object-flip-vertical-symbolic",
            Icon::ZoomIn => "scribobulate-zoom-in-symbolic",
            Icon::ZoomOriginal => "scribobulate-zoom-original-symbolic",
            Icon::ZoomOut => "scribobulate-zoom-out-symbolic",
            Icon::DocumentNew => "document-new-symbolic",
            Icon::DocumentOpen => "document-open-symbolic",
            Icon::DocumentSaveAs => "document-save-as-symbolic",
            Icon::EmblemSynchronizing => "emblem-synchronizing-symbolic",
            Icon::InsertLink => "insert-link-symbolic",
            Icon::ApplicationExit => "application-exit-symbolic",
            Icon::DocumentPageSetup => "document-page-setup-symbolic",
            Icon::DocumentEdit => "document-edit-symbolic",
            Icon::ViewDual => "view-dual-symbolic",
            Icon::EditUndo => "edit-undo-symbolic",
            Icon::EditRedo => "edit-redo-symbolic",
            Icon::EditCopy => "edit-copy-symbolic",
            Icon::EditCut => "edit-cut-symbolic",
            Icon::EditPaste => "edit-paste-symbolic",
            Icon::CopyDocument => "copy-document-symbolic",
            Icon::EditDelete => "edit-delete-symbolic",
            Icon::EditSelectAll => "edit-select-all-symbolic",
            Icon::FocusHere => "scribobulate-focus-here-symbolic",
            Icon::EditFind => "edit-find-symbolic",
            Icon::EditFindReplace => "edit-find-replace-symbolic",
            Icon::FormatTextBold => "format-text-bold-symbolic",
            Icon::FormatTextItalic => "format-text-italic-symbolic",
            Icon::FormatTextStrikethrough => "format-text-strikethrough-symbolic",
            Icon::FormatTextSuperscript => "format-text-superscript-symbolic",
            Icon::FormatTextSubscript => "format-text-subscript-symbolic",
            Icon::FormatListUnordered => "format-list-unordered-symbolic",
            Icon::FormatListOrdered => "format-list-ordered-symbolic",
            Icon::TaskList => "scribobulate-task-list-symbolic",
            Icon::FormatIndentMore => "format-indent-more-symbolic",
            Icon::FormatIndentLess => "format-indent-less-symbolic",
            Icon::InsertImage => "insert-image-symbolic",
            Icon::ViewGrid => "view-grid-symbolic",
            Icon::MediaPlaybackPause => "media-playback-pause-symbolic",
        }
    }
}

/// What happens when an icon name fails to resolve — the contract the resolution audit
/// holds each name to.
///
/// `allow(dead_code)` for the same narrow reason [`APP_ID`] carries it: the app binary
/// never reads this — `tests/icon_resolution.rs` does, pulling this file in with
/// `#[path]`, and the completeness gate below reads it under `cfg(test)`. Compiled
/// unconditionally so that target checks the real partition rather than a second copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum Resolution {
    /// A miss renders the broken-image placeholder (GTK4Rs/AP-48). The audit must fail.
    MustResolve,
    /// `format_button` gives this one a short text glyph (B, I, •, 1., …), so a miss
    /// degrades rather than breaking. The audit reports it and carries on.
    GlyphFallback,
}

#[allow(dead_code)] // read by tests/icon_resolution.rs (see `Resolution`)
impl Icon {
    /// The first icon in the enumeration order — the head of [`Icon::next`]'s chain.
    pub(crate) const FIRST: Icon = Icon::App;

    /// The next icon after `self`, or `None` at the end of the chain.
    ///
    /// **This exists so the audit ranges over the enum instead of over a list somebody
    /// maintains** (QA round 5, M-5; GEP-24). It replaces the `ALL` and
    /// `GLYPH_FALLBACK` arrays, which were two hand-written partitions of the variant
    /// set with nothing tying them to it: adding a 50th variant and forgetting to list
    /// it left `icon_resolution` reporting *"audited 49 names"* and exiting 0 — an audit
    /// that silently stops covering the thing it was added to cover. MEASURED: the two
    /// arrays did in fact still cover all 49 variants, so this closes an enforcement
    /// gap rather than a live miss, which is the moment to close it.
    ///
    /// Rust has no reflection over variants, so completeness has to be manufactured.
    /// A `match` is exhaustive, so writing an arm is compulsory; chaining each variant
    /// to the next makes the enumeration *derived from* those compulsory arms rather
    /// than from a separate list. A new variant cannot compile without an arm, and
    /// [`tests::every_variant_is_reachable_and_audited`] catches the one remaining
    /// evasion — an arm that returns `None` and orphans the tail.
    pub(crate) const fn next(self) -> Option<Icon> {
        match self {
            Icon::App => Some(Icon::ImageMissing),
            Icon::ImageMissing => Some(Icon::GoPrevious),
            Icon::GoPrevious => Some(Icon::GoNext),
            Icon::GoNext => Some(Icon::WindowClose),
            Icon::WindowClose => Some(Icon::ExpandAll),
            Icon::ExpandAll => Some(Icon::CollapseAll),
            Icon::CollapseAll => Some(Icon::GoUp),
            Icon::GoUp => Some(Icon::GoDown),
            Icon::GoDown => Some(Icon::SystemSearch),
            Icon::SystemSearch => Some(Icon::DocumentOpenRecent),
            Icon::DocumentOpenRecent => Some(Icon::DialogWarning),
            Icon::DialogWarning => Some(Icon::ViewRefresh),
            Icon::ViewRefresh => Some(Icon::DocumentSave),
            Icon::DocumentSave => Some(Icon::SendTo),
            Icon::SendTo => Some(Icon::ViewList),
            Icon::ViewList => Some(Icon::Annotations),
            Icon::Annotations => Some(Icon::AnnotateComment),
            Icon::AnnotateComment => Some(Icon::AnnotateAdd),
            Icon::AnnotateAdd => Some(Icon::AnnotateReplace),
            Icon::AnnotateReplace => Some(Icon::AnnotateDelete),
            Icon::AnnotateDelete => Some(Icon::GoJump),
            Icon::GoJump => Some(Icon::UnsafeImages),
            Icon::UnsafeImages => Some(Icon::ObjectFlipHorizontal),
            Icon::ObjectFlipHorizontal => Some(Icon::ObjectFlipVertical),
            Icon::ObjectFlipVertical => Some(Icon::ZoomIn),
            Icon::ZoomIn => Some(Icon::ZoomOriginal),
            Icon::ZoomOriginal => Some(Icon::ZoomOut),
            Icon::ZoomOut => Some(Icon::DocumentNew),
            Icon::DocumentNew => Some(Icon::DocumentOpen),
            Icon::DocumentOpen => Some(Icon::DocumentSaveAs),
            Icon::DocumentSaveAs => Some(Icon::EmblemSynchronizing),
            Icon::EmblemSynchronizing => Some(Icon::InsertLink),
            Icon::InsertLink => Some(Icon::ApplicationExit),
            Icon::ApplicationExit => Some(Icon::DocumentPageSetup),
            Icon::DocumentPageSetup => Some(Icon::DocumentEdit),
            Icon::DocumentEdit => Some(Icon::ViewDual),
            Icon::ViewDual => Some(Icon::EditUndo),
            Icon::EditUndo => Some(Icon::EditRedo),
            Icon::EditRedo => Some(Icon::EditCopy),
            Icon::EditCopy => Some(Icon::EditCut),
            Icon::EditCut => Some(Icon::EditPaste),
            Icon::EditPaste => Some(Icon::CopyDocument),
            Icon::CopyDocument => Some(Icon::EditDelete),
            Icon::EditDelete => Some(Icon::EditSelectAll),
            Icon::EditSelectAll => Some(Icon::FocusHere),
            Icon::FocusHere => Some(Icon::EditFind),
            Icon::EditFind => Some(Icon::EditFindReplace),
            Icon::EditFindReplace => Some(Icon::FormatTextBold),
            Icon::FormatTextBold => Some(Icon::FormatTextItalic),
            Icon::FormatTextItalic => Some(Icon::FormatTextStrikethrough),
            Icon::FormatTextStrikethrough => Some(Icon::FormatTextSuperscript),
            Icon::FormatTextSuperscript => Some(Icon::FormatTextSubscript),
            Icon::FormatTextSubscript => Some(Icon::FormatListUnordered),
            Icon::FormatListUnordered => Some(Icon::FormatListOrdered),
            Icon::FormatListOrdered => Some(Icon::TaskList),
            Icon::TaskList => Some(Icon::FormatIndentMore),
            Icon::FormatIndentMore => Some(Icon::FormatIndentLess),
            Icon::FormatIndentLess => Some(Icon::InsertImage),
            Icon::InsertImage => Some(Icon::ViewGrid),
            Icon::ViewGrid => Some(Icon::MediaPlaybackPause),
            Icon::MediaPlaybackPause => None,
        }
    }

    /// Every icon, in declaration order. Derived from [`Icon::next`], so it cannot
    /// drift from the enum.
    pub(crate) fn every() -> impl Iterator<Item = Icon> {
        std::iter::successors(Some(Icon::FIRST), |icon| icon.next())
    }

    /// Which resolution contract this icon has.
    ///
    /// Exhaustive on purpose (same reasoning as [`Icon::next`]): a new variant must be
    /// classified, and classifying it is a decision with a visible justification rather
    /// than an omission from an array nobody re-reads. This replaces the `ALL` /
    /// `GLYPH_FALLBACK` split; the reasoning behind that split is preserved here,
    /// because it is the reasoning a new variant has to be classified against.
    ///
    /// **`MustResolve`** — every variant used at a call site with **no** fallback (a
    /// bare `from_icon_name` / `set_icon_name`: the direct-literal sites plus the
    /// `FILE`/`EDIT`/`VIEW` toolbar `Cmd`/`ViewCmd` buttons). A miss renders the
    /// broken-image placeholder (GTK4Rs/AP-48).
    ///
    /// [`Icon::App`] is in this class for the same reason but with a quieter symptom:
    /// the window's `icon_name` has no fallback either, and a miss there hands the
    /// title bar, taskbar and Alt+Tab to GTK's generic default rather than drawing a
    /// placeholder — which is exactly why it went unnoticed on Windows until someone
    /// looked at the title bar. It resolves from the bundled GResource, so the
    /// assertion holds on every platform and without `packaging/linux/install.sh`.
    ///
    /// `InsertLink` is `MustResolve` despite being a format icon, because it is ALSO
    /// used without a fallback (the File ▸ Load Unsafe Linked Documents toolbar
    /// toggle).
    ///
    /// **`GlyphFallback`** — the eleven `FmtCmd`-only icons (Format toolbar:
    /// bold/italic/strike/super/sub, the two list icons, the two indent icons, insert-image, insert-table).
    /// `format_button` verifies each with its own `has_icon` check and falls back to a
    /// short glyph, so a non-resolving format icon degrades gracefully instead of
    /// showing a placeholder. Four of them (super/subscript, the two lists)
    /// legitimately do NOT resolve on Adwaita/hicolor — they ship in Breeze — which is
    /// exactly why they carry a glyph fallback.
    pub(crate) const fn resolution(self) -> Resolution {
        match self {
            Icon::App
            | Icon::ImageMissing
            | Icon::GoPrevious
            | Icon::GoNext
            | Icon::WindowClose
            | Icon::ExpandAll
            | Icon::CollapseAll
            | Icon::GoUp
            | Icon::GoDown
            | Icon::SystemSearch
            | Icon::DocumentOpenRecent
            | Icon::DialogWarning
            | Icon::ViewRefresh
            | Icon::DocumentSave
            | Icon::SendTo
            | Icon::ViewList
            | Icon::Annotations
            | Icon::AnnotateComment
            | Icon::AnnotateAdd
            | Icon::AnnotateReplace
            | Icon::AnnotateDelete
            | Icon::GoJump
            | Icon::UnsafeImages
            | Icon::ObjectFlipHorizontal
            | Icon::ObjectFlipVertical
            | Icon::ZoomIn
            | Icon::ZoomOriginal
            | Icon::ZoomOut
            | Icon::DocumentNew
            | Icon::DocumentOpen
            | Icon::DocumentSaveAs
            | Icon::EmblemSynchronizing
            | Icon::InsertLink
            | Icon::ApplicationExit
            | Icon::DocumentPageSetup
            | Icon::DocumentEdit
            | Icon::ViewDual
            | Icon::EditUndo
            | Icon::EditRedo
            | Icon::EditCopy
            | Icon::EditCut
            | Icon::EditPaste
            | Icon::CopyDocument
            | Icon::EditDelete
            | Icon::EditSelectAll
            | Icon::FocusHere
            | Icon::EditFind
            | Icon::EditFindReplace
            // A Format command, so `format_button` still checks it, but bundled under
            // an app-owned name: it resolves everywhere, and a miss is a defect.
            | Icon::TaskList
            | Icon::MediaPlaybackPause => Resolution::MustResolve,
            Icon::FormatTextBold
            | Icon::FormatTextItalic
            | Icon::FormatTextStrikethrough
            | Icon::FormatTextSuperscript
            | Icon::FormatTextSubscript
            | Icon::FormatListUnordered
            | Icon::FormatListOrdered
            | Icon::FormatIndentMore
            | Icon::FormatIndentLess
            | Icon::InsertImage
            | Icon::ViewGrid => Resolution::GlyphFallback,
        }
    }
}

// RESOLUTION for every `Icon` name (GTK4Rs/AP-48) is gated by the
// `tests/icon_resolution.rs` integration target, not by a test body here. It walks
// `Icon::every()` and classifies with `Icon::resolution`, which is why both are
// compiled unconditionally rather than gated to `cfg(test)`.
//
// It stays its OWN `harness = false` target — rather than joining the main-thread
// suite in `src/gtk_suite.rs`, which could now reach these tables directly — because
// its assertion is *about* process-global state. It registers a GResource and an icon
// theme search path and then asks whether every name resolves; in a process shared
// with 147 other bodies that answer becomes order-dependent, and can go wrong in the
// dangerous direction: a name resolving because a *sibling* body put something on the
// search path, while the shipped app misses it and renders the broken-image
// placeholder. GTK cannot be un-initialised, so the isolation has to come from having
// its own process. Its `--render <DIR>` evidence mode also needs its own argv, which a
// shared runner owns. See POLICY's testing section.

// NOTE the imports live inside each body rather than at module scope. This file is
// compiled TWICE — once as `crate::icons`, and once more as a `#[path]` module of the
// `tests/icon_resolution.rs` target — and a module-scope `use super::*` reads as unused
// in the second compilation, which is a hard error under the pipeline's `-D warnings`.
// Same dual-compilation quirk `APP_ID`'s narrow `allow(dead_code)` exists for.
#[cfg(test)]
mod tests {

    /// Every variant is reachable from [`Icon::FIRST`], so the audit really does range
    /// over the enum (QA round 5, M-5).
    ///
    /// **What the compiler already guarantees, and the one hole it leaves.** `name`,
    /// `next` and `resolution` are exhaustive matches, so a new variant cannot compile
    /// without an arm in each — that is what makes this enumeration enforced rather
    /// than remembered. The evasion left is `Icon::NewOne => None`: a legal arm that
    /// terminates the chain early and orphans every variant after it, silently
    /// shrinking the audited set exactly as a forgotten array entry used to.
    ///
    /// So the count is checked against a source that cannot lie about it: the arm count
    /// of `name`, which the compiler proves is the whole variant set. Reading this
    /// file's own text is the same tactic `forensics::signal.rs` uses, and it inherits
    /// that module's lesson about boundaries — the region is delimited by items the
    /// language guarantees are unique (`const fn name`, and the first `\n    }` closing
    /// it), and a failure to find them is an assertion rather than a silent fallback.
    #[test]
    fn every_variant_is_reachable_and_audited() {
        use super::Icon;
        let source = include_str!("icons.rs");
        let start = source
            .find("pub(crate) const fn name(self) -> &'static str {")
            .expect("icons.rs must define `name` — the exhaustive match this counts");
        let body = &source[start..];
        let end = body.find("\n    }").expect("`name`'s match must close");
        let arms = body[..end].matches("Icon::").count();

        let reachable: Vec<Icon> = Icon::every().collect();
        assert_eq!(
            reachable.len(),
            arms,
            "{} variants are reachable from Icon::FIRST but `name` has {arms} arms — a \
             variant exists that `next` does not chain to, so the resolution audit \
             would report success while never looking at it. Link it into the chain.",
            reachable.len()
        );

        // Names are distinct, so a mis-chained variant cannot hide behind a duplicate.
        let mut names: Vec<&str> = reachable.iter().map(|i| i.name()).collect();
        names.sort_unstable();
        let distinct = names.len();
        names.dedup();
        assert_eq!(names.len(), distinct, "two variants share an icon name");
    }

    /// The partition is total and the classes are non-empty — a `resolution` that
    /// answered `GlyphFallback` for everything would make the audit unfailable.
    #[test]
    fn the_resolution_partition_covers_both_classes() {
        use super::{Icon, Resolution};
        let must = Icon::every()
            .filter(|i| i.resolution() == Resolution::MustResolve)
            .count();
        let glyph = Icon::every()
            .filter(|i| i.resolution() == Resolution::GlyphFallback)
            .count();
        assert_eq!(must + glyph, Icon::every().count());
        assert!(
            must > 0 && glyph > 0,
            "{must} must-resolve, {glyph} fallback"
        );
        assert_eq!(
            Icon::App.resolution(),
            Resolution::MustResolve,
            "the window/About icon has no fallback either — see `resolution`"
        );
        assert_eq!(
            Icon::FormatTextBold.resolution(),
            Resolution::GlyphFallback,
            "format-bar icons degrade to a glyph rather than a placeholder"
        );
    }

    /// Every app-owned (`scribobulate-*`) name is bundled: its SVG is in `data/icons`
    /// and listed in the GResource manifest. No host theme carries these names, so the
    /// bundle is their only source; `tests/icon_resolution.rs` catches a miss only on a
    /// run with a display, and this catches it on every `cargo test`.
    #[test]
    fn every_app_owned_icon_is_bundled() {
        use super::Icon;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let manifest = std::fs::read_to_string(root.join("resources.gresource.xml")).unwrap();
        let owned: Vec<&str> = Icon::every()
            .map(Icon::name)
            .filter(|n| n.starts_with("scribobulate-"))
            .collect();
        assert!(owned.len() >= 3, "found only {owned:?}");
        let unbundled: Vec<&str> = owned
            .into_iter()
            .filter(|name| {
                let listed = ["actions", "emblems"].iter().find(|dir| {
                    manifest.contains(&format!("<file>scalable/{dir}/{name}.svg</file>"))
                });
                !listed.is_some_and(|dir| {
                    root.join(format!("icons/scalable/{dir}/{name}.svg"))
                        .is_file()
                })
            })
            .collect();
        assert!(
            unbundled.is_empty(),
            "app-owned icon names with no bundled SVG in the manifest: {unbundled:?}"
        );
    }

    /// The zoom buttons draw our own line-art magnifiers. Adwaita's stock zoom glyphs
    /// are filled squares, and a host theme beats a bundled icon of the same name
    /// (GTK4Rs/AP-102), so these must stay app-owned names.
    #[test]
    fn the_zoom_icons_carry_app_owned_names() {
        use super::Icon;
        for icon in [Icon::ZoomIn, Icon::ZoomOriginal, Icon::ZoomOut] {
            assert!(
                icon.name().starts_with("scribobulate-"),
                "{icon:?} is {} — a host theme would draw it",
                icon.name()
            );
        }
    }

    /// Every bundled icon file decodes through gdk-pixbuf, the loader GTK's icon theme
    /// uses for an SVG. `has_icon` answers from the name index alone, so a file the
    /// loader cannot read passes every resolution check and draws the broken-image
    /// placeholder. Two did: a long comment before `<svg` pushed the root element out of
    /// the loader's format sniff ("Unrecognized image file format"), and a host theme
    /// carrying the same name hid it on every Linux desktop that looked.
    #[test]
    fn every_bundled_icon_file_decodes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/icons");
        let mut files = Vec::new();
        let mut dirs = vec![root];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "svg") {
                    files.push(path);
                }
            }
        }
        assert!(files.len() >= 8, "found only {files:?}");
        let failed: Vec<String> = files
            .iter()
            .filter_map(|f| {
                gtk::gdk_pixbuf::Pixbuf::from_file(f)
                    .err()
                    .map(|e| format!("{}: {e}", f.display()))
            })
            .collect();
        assert!(
            failed.is_empty(),
            "bundled icons gdk-pixbuf cannot decode: {failed:?}"
        );
    }
}
