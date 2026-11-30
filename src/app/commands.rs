//! Command descriptor tables — the single source of truth for every command's
//! label, accelerator, and icon. All three UI surfaces (menubar model,
//! context-menu buttons, `set_accels_for_action`) are derived from these arrays,
//! so adding or changing a command here keeps every surface in sync (POLICY.md
//! single-source-of-truth rule; ScrAP-9).

use crate::icons::Icon;

pub(crate) const WELCOME: &str = r#"# Welcome to Scribobulate!

We're so glad you're here. Make yourself at home: this page is yours to read, scribble
on, or toss away. Nothing is saved unless you ask.

## A few ways to settle in

- **Open a document** with File ▸ Open, or hand one over from a terminal:

  ```sh
  scribobulate path/to/document.md
  ```

- **Write beside the finished page.** View ▸ Side by Side puts the editor and the
  preview next to each other, and the preview follows along as you type.
- **Leave a note for whoever reads next.** Select some text and choose Edit ▸ Annotate.
  Your comment lives right inside the Markdown, so it travels with the file, and any
  person or agent who opens it will find it there.
- **Let your agents get to work.** When something rewrites an open file, the page
  refreshes on its own, and your unsaved edits are never quietly overwritten.
- **Find your way around.** Press F1 whenever you like for every keyboard shortcut.

Happy writing, and thank you for stopping by!
"#;

// ── command descriptor table (single source of truth for labels/accels/icons) ─
// All three surfaces — menubar model, context-menu buttons, set_accels_for_action
// — are derived from these arrays.  Add/change a command here; nothing else drifts.

/// Platform-correct human label for a GTK accelerator string (e.g. `"<Primary>o"`
/// → `"Ctrl+O"`), or `None` for an empty accel. Wraps `accelerator_parse` +
/// `accelerator_get_label` — the single derivation the pane context menu, the
/// toolbar tooltips, and the keyboard-shortcuts window all share, so a
/// shortcut hint is always rendered the same, platform-correct way (single
/// source of truth, ScrAP-9).
///
/// Takes the **declared** string and re-spells it for the host first
/// ([`crate::accel::for_host`]), exactly as `register_accelerators` does — so the
/// hint a surface shows and the key the app binds are derived from one string by
/// one transform, and cannot disagree about which modifier this platform uses.
pub(crate) fn accel_hint(accel: &str) -> Option<String> {
    if accel.is_empty() {
        return None;
    }
    let accel = crate::accel::for_host(accel);
    gtk::accelerator_parse(accel.as_ref())
        .map(|(k, m)| gtk::accelerator_get_label(k, m).to_string())
}

/// A toolbar/tooltip string joining a command label with its accelerator hint in
/// parentheses when it has one — `"Open (Ctrl+O)"` (GNOME HIG: toolbar controls
/// carry tooltips, and the tooltip includes the accel — TDD 16.4).
/// Falls back to the bare label for commands with no shortcut.
pub(crate) fn tooltip_with_accel(label: &str, accel: &str) -> String {
    match accel_hint(accel) {
        Some(hint) => format!("{label} ({hint})"),
        None => label.to_string(),
    }
}

pub(crate) struct Cmd {
    pub(crate) action: &'static str,
    pub(crate) label: &'static str,
    /// The command's accelerator, **as declared** — the one place it is written
    /// down, in GTK's accelerator format. Empty string = no keyboard shortcut.
    ///
    /// Every consumer re-spells this for the host through [`crate::accel`] before
    /// using it: `set_accels_for_action`, the menu item's `accel` display
    /// attribute, the context-menu hint, the toolbar tooltip and the shortcuts
    /// window. So the declared string is not necessarily the keystroke a given
    /// platform ends up with, and no surface may read this field raw.
    ///
    /// The transform exists because GTK4 dropped GTK3's Quartz `<Primary>`→Command
    /// mapping, leaving `<Primary>` as *Control* on macOS while the platform's own
    /// command modifier is Command (which GTK spells `<Meta>` there). That is a
    /// difference in spelling only — `accel` stays the single source of truth, and
    /// `accel::tests::bindings_are_unique_on_every_platform` proves the
    /// re-spelling introduces no collision. Write the Linux/Windows spelling here;
    /// a keystroke macOS reserves for itself is handled in `accel::MAC_RESERVED`,
    /// not by a second field and never by a per-surface special case.
    pub(crate) accel: &'static str,
    /// The toolbar/menu icon for this command (all symbolic — GTK4Rs/AP-174).
    pub(crate) icon: Icon,
    /// When true, insert a section separator before this item in both the menu
    /// bar model and the context-menu popup box.
    pub(crate) section_start: bool,
    /// When true, this command is a boolean toggle: the toolbar renders a
    /// `GtkToggleButton` and the menu item is checkable (bound to a stateful
    /// boolean action). False for ordinary one-shot commands.
    pub(crate) is_toggle: bool,
}

pub(crate) const FILE_CMDS: [Cmd; 9] = [
    // Relabeled "New Document" (operator decision) — opens a
    // new TAB in the current window rather than a new window (View ▸ New
    // Window, below, is the old window-spawning behavior). Ctrl+N moves to
    // New Window; Ctrl+T is free for this because Insert Table
    // moved to Ctrl+Shift+T (see FORMAT_CMDS).
    Cmd {
        action: "app.new",
        label: "New Document",
        accel: "<Primary>t",
        icon: Icon::DocumentNew,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "app.open",
        label: "Open",
        accel: "<Primary>o",
        icon: Icon::DocumentOpen,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.save",
        label: "Save",
        accel: "<Primary>s",
        icon: Icon::DocumentSave,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.save-as",
        label: "Save As…",
        accel: "<Primary><Shift>s",
        icon: Icon::DocumentSaveAs,
        section_start: false,
        is_toggle: false,
    },
    // Revert the buffer to the on-disk version; confirms first
    // if there are unsaved edits. Disabled until a file is open.
    Cmd {
        action: "win.reload",
        label: "Reload",
        accel: "",
        icon: Icon::ViewRefresh,
        section_start: false,
        is_toggle: false,
    },
    // Copies the open document's absolute path to the clipboard.
    // Disabled until a file is open.
    Cmd {
        action: "win.copy-path",
        label: "Copy Full Path",
        accel: "<Primary><Alt><Shift>f",
        icon: Icon::EditCopy,
        section_start: true,
        is_toggle: false,
    },
    // Toggle live auto-reload of external file changes.
    // Default on; checkable menu item + toolbar toggle button.
    Cmd {
        action: "win.auto-reload",
        label: "Auto-Reload",
        accel: "",
        icon: Icon::EmblemSynchronizing,
        section_start: false,
        is_toggle: true,
    },
    // A DEDICATED per-tab security toggle for local-link navigation containment —
    // deliberately NOT a reuse of "Show Unsafe Images"
    // (that toggle governs image loading; overloading one label onto two
    // unrelated consents would let a user who ticked it for pictures silently
    // grant filesystem navigation). The two remain distinct per-tab consents
    // over different content — but they are deliberately NAMED alike, on the
    // same axis, which is what this label is for. Default off; genuinely
    // per-tab (`TabState.allow_outside_links` — see that field's own doc
    // comment for the full scope/persistence/no-inheritance rationale, which
    // belongs at the field's definition, not this label table).
    //
    // NAMING (operator decision): the label names the RISK ("Unsafe"), not the
    // MECHANISM ("Outside This Document's Folder"), matching its sibling "Show
    // Unsafe Images". This HONOURS rather than overrides the standing "no
    // euphemism" instruction — this is a security control the user is being
    // asked to consent to, and "Unsafe" is if anything blunter than naming the
    // directory rule. Do not "restore" a mechanism-shaped label on the belief
    // that the risk-shaped one is softer; it isn't, and that reading is the
    // reason this paragraph exists.
    Cmd {
        action: "win.allow-outside-links",
        label: "Load Unsafe Linked Documents",
        accel: "",
        icon: Icon::InsertLink,
        section_start: false,
        is_toggle: true,
    },
    Cmd {
        action: "app.quit",
        label: "Exit",
        accel: "<Primary>q",
        icon: Icon::ApplicationExit,
        section_start: true,
        is_toggle: false,
    },
];

// ── VIEW_CMDS — drives View menu radio items and (Phase 3) toolbar toggles ────
// action_target maps to the "s"-typed state of win.view-mode.
// Accelerators are registered with the detailed "win.view-mode::<target>"
// syntax in setup_app so GTK displays the hint in the menu automatically.

pub(crate) struct ViewCmd {
    pub(crate) action_target: &'static str,
    pub(crate) label: &'static str,
    pub(crate) icon: Icon,
    pub(crate) accel: &'static str,
}

pub(crate) const VIEW_CMDS: [ViewCmd; 3] = [
    ViewCmd {
        action_target: "preview",
        label: "Preview",
        icon: Icon::DocumentPageSetup,
        accel: "<Alt><Shift>v",
    },
    ViewCmd {
        action_target: "edit",
        label: "Edit",
        icon: Icon::DocumentEdit,
        accel: "<Alt><Shift>e",
    },
    ViewCmd {
        action_target: "split",
        label: "Side by Side",
        icon: Icon::ViewDual,
        // NOT "<Alt><Shift>2" — a <Shift>+digit accelerator can never fire on a
        // layout where the digit's shifted glyph differs (researcher-verified
        // GDK defect, GTK4Rs/AP-51): gdk_key_event_matches uppercases
        // the spec's keyval for the exact-match check, which is a no-op for
        // digits, so the produced '@' never matches a spec'd '2'.
        accel: "<Alt>2",
    },
];

/// The seven per-section toolbar groups, in canonical left-to-right order. The
/// single source of these stable strings for: the `app.show-tbtn-<id>` action
/// names (`window/toolbarchrome.rs`), the `View ▸ Toolbar` submenu build
/// (`build_menubar` below), the section-box array order (`window/toolbar.rs`),
/// and the persisted `session::ToolbarSections` flags — kept in one place so
/// those four sites can never drift (the `FORMAT_CMDS`/`build_format_menu` typo
/// class of bug the codebase has already been bitten by). Order here IS the
/// canonical toolbar order (invariant I7); never
/// reorder without reordering the section boxes to match.
pub(crate) const TBTN_SECTION_IDS: [&str; TBTN_SECTION_COUNT] = [
    "file", "edit", "format", "annotate", "view", "split", "zoom",
];

/// How many toolbar sections there are: the length of every per-section array.
pub(crate) const TBTN_SECTION_COUNT: usize = 7;

/// `show-toolbar` — the whole-bar toggle's action name (`app.` scope, unprefixed).
pub(crate) const TOOLBAR_SHOW_ACTION: &str = "show-toolbar";

/// The action name for one toolbar section, e.g. `show-tbtn-format` (`app.` scope,
/// unprefixed). The one place the string is assembled.
pub(crate) fn toolbar_section_action(id: &str) -> String {
    format!("show-tbtn-{id}")
}

/// Which group of the toolbar-layout menu a toggle sits in. Every surface draws a
/// separator where the group changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarToggleGroup {
    /// The whole-bar `Show` toggle.
    WholeBar,
    /// One per-section toggle.
    Section,
}

/// One toggle of the toolbar layout, as every surface that offers the layout shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolbarToggle {
    /// The plain label; `mnem` gives its access-key form.
    pub(crate) label: String,
    /// The `app.`-scoped action name, unprefixed (`show-tbtn-zoom`).
    pub(crate) action: String,
    pub(crate) group: ToolbarToggleGroup,
}

impl ToolbarToggle {
    /// The detailed name a menu item or actionable widget binds: `app.<action>`.
    pub(crate) fn detailed_action(&self) -> String {
        format!("app.{}", self.action)
    }
}

/// THE list of toolbar-layout toggles, in display order: `Show`, then one per section in
/// canonical `TBTN_SECTION_IDS` order. View ▸ Toolbar and the toolbar's own right-click
/// menu are both built by walking this, so a toggle added here reaches both and a toggle
/// cannot be added to one alone (TDD 9.40).
pub(crate) fn toolbar_toggles() -> Vec<ToolbarToggle> {
    let show = ToolbarToggle {
        label: "Show".to_string(),
        action: TOOLBAR_SHOW_ACTION.to_string(),
        group: ToolbarToggleGroup::WholeBar,
    };
    let sections = TBTN_SECTION_IDS.iter().map(|id| ToolbarToggle {
        label: title_case(id),
        action: toolbar_section_action(id),
        group: ToolbarToggleGroup::Section,
    });
    std::iter::once(show).chain(sections).collect()
}

/// `zoom` → `Zoom`. The section label is derived from its ID so there is no second list.
fn title_case(id: &str) -> String {
    let mut chars = id.chars();
    match chars.next() {
        Some(head) => head.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub(crate) const EDIT_CMDS: [Cmd; 11] = [
    Cmd {
        action: "win.undo",
        label: "Undo",
        accel: "<Primary>z",
        icon: Icon::EditUndo,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.redo",
        label: "Redo",
        accel: "<Primary><Shift>z",
        icon: Icon::EditRedo,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.copy",
        label: "Copy",
        accel: "<Primary>c",
        icon: Icon::EditCopy,
        section_start: true,
        is_toggle: false,
    },
    Cmd {
        action: "win.cut",
        label: "Cut",
        accel: "",
        icon: Icon::EditCut,
        section_start: false,
        is_toggle: false,
    },
    // Paste into the editor at its caret. No declared accelerator, the same as Cut:
    // Ctrl+V stays the text widget's own binding, as Ctrl+X does for Cut. Enabled
    // whenever the editor is visible, never gated on what the clipboard holds.
    Cmd {
        action: "win.paste",
        label: "Paste",
        accel: "",
        icon: Icon::EditPaste,
        section_start: false,
        is_toggle: false,
    },
    // Copies the WHOLE document's raw Markdown source (never the rendered
    // preview text) to the clipboard, regardless of the tab's current view
    // mode — distinct from win.copy, which only ever copies the current
    // *selection* (operator-requested). Bundled
    // "copy-document-symbolic" icon (data/icons) — no standard "copy whole
    // document" icon exists on any common icon theme, researcher-verified.
    // Ctrl+Shift+C (Cmd+Shift+C on macOS): Ctrl+Alt+C is Task List's, and a third
    // modifier to tell them apart has no key most Linux and Windows keyboards press.
    Cmd {
        action: "win.copy-document",
        label: "Copy Document",
        accel: "<Primary><Shift>c",
        icon: Icon::CopyDocument,
        section_start: false,
        is_toggle: false,
    },
    // Copies the URL of the Markdown link (or image) the editor caret sits in —
    // the browser's "Copy Link Location", aimed at the source rather than at a
    // rendered anchor. Enabled only with the editor visible AND a link under the
    // caret (`window::copylink`), so it is greyed everywhere in preview-only mode
    // and everywhere the caret is in ordinary prose. No accelerator: every
    // layout-stable <Primary><Alt>+letter this would plausibly take is already
    // claimed (`l` by Insert Link, `c`/`u`/`o`/`h`/`m`/`n` by the format and
    // annotate commands), and inventing a <Shift>+punctuation one is the
    // GTK4Rs/AP-51 trap. Menu, toolbar and context menu reach it; the Keyboard
    // Shortcuts window correctly omits an unbound command.
    Cmd {
        action: "win.copy-link-location",
        label: "Copy Link Location",
        accel: "",
        icon: Icon::InsertLink,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.delete",
        label: "Delete",
        accel: "",
        icon: Icon::EditDelete,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.select-all",
        label: "Select All",
        accel: "<Primary>a",
        icon: Icon::EditSelectAll,
        section_start: true,
        is_toggle: false,
    },
    Cmd {
        action: "win.find",
        label: "Find",
        accel: "<Primary>f",
        icon: Icon::EditFind,
        section_start: true,
        is_toggle: false,
    },
    Cmd {
        action: "win.find-replace",
        label: "Find & Replace",
        accel: "<Primary>h",
        icon: Icon::EditFindReplace,
        section_start: false,
        is_toggle: false,
    },
];

/// Focus Here's either-direction command (TDD 9.41): the Edit toolbar button beside
/// Select All, `Ctrl+J`, and the Edit menu's one Focus Here item (relabelled for where it
/// leads, `menubar::update_focus_menu_label`). Not an `EDIT_CMDS` row, whose items take a
/// fixed label; the context menus offer the directed commands (`menubar::FOCUS_HERE`). Its accelerator lives in `INLINE_ACCEL_CMDS`, the one table
/// every surface reads it from, so `accel` here stays empty.
pub(crate) const FOCUS_HERE_TOOLBAR: Cmd = Cmd {
    action: "win.focus-here",
    label: "Focus Here in the Other Pane",
    accel: "",
    icon: Icon::FocusHere,
    section_start: false,
    is_toggle: false,
};

/// Where a Format command sits: formatting a run of text, changing a block, or inserting
/// something. The Format menu's sections and the Keyboard Shortcuts window's Format,
/// Blocks and Insert groups are both derived from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatGroup {
    Text,
    Block,
    Insert,
}

// ── FORMAT_CMDS — drives the Format menu, toolbar section, and accelerators ────
// All six non-heading commands target the single parameterised win.format action
// (win.format::<target>); Heading 1–6 is built separately (a menu submenu and a
// toolbar combo) but shares the same action with targets h1..h6.  `icon` is tried
// first; if the theme lacks it the toolbar falls back to the short `glyph` label
// so the bar never shows a broken-image placeholder.
pub(crate) struct FmtCmd {
    pub(crate) target: &'static str,
    /// Which part of the Format menu and which Keyboard Shortcuts group the command
    /// belongs to: the one definition both read.
    pub(crate) group: FormatGroup,
    pub(crate) label: &'static str,
    pub(crate) icon: Option<Icon>,
    pub(crate) glyph: &'static str,
    pub(crate) accel: &'static str,
}

pub(crate) const FORMAT_CMDS: [FmtCmd; 18] = [
    FmtCmd {
        target: "bold",
        group: FormatGroup::Text,
        label: "Bold",
        icon: Some(Icon::FormatTextBold),
        glyph: "B",
        accel: "<Primary>b",
    },
    FmtCmd {
        target: "italic",
        group: FormatGroup::Text,
        label: "Italic",
        icon: Some(Icon::FormatTextItalic),
        glyph: "I",
        accel: "<Primary>i",
    },
    FmtCmd {
        target: "strike",
        group: FormatGroup::Text,
        label: "Strikethrough",
        icon: Some(Icon::FormatTextStrikethrough),
        glyph: "S",
        accel: "<Primary><Shift>x",
    },
    // Highlight (`==text==`, mark). No reliable freedesktop symbolic icon on the
    // common themes, so `icon` is empty and the toolbar falls back to the "H" glyph
    // (same pattern as Code Span / Quote, GTK4Rs/AP-48) — "H" keeps the
    // single-letter grouping with Bold/Italic/Strikethrough.
    FmtCmd {
        target: "highlight",
        group: FormatGroup::Text,
        label: "Highlight",
        icon: None,
        glyph: "H",
        // <Primary><Alt>h — a layout-stable unshifted letter ("h" for Highlight),
        // avoiding the <Shift>+letter/punctuation matcher traps (GTK4Rs/AP-51/ScrAP-51). Verified free both in ~/.config/kglobalshortcutsrc and among the
        // app's own accelerators; same <Primary><Alt> family as the other
        // non-standard-shortcut format commands.
        accel: "<Primary><Alt>h",
    },
    FmtCmd {
        target: "code-span",
        group: FormatGroup::Text,
        label: "Code Span",
        icon: None,
        glyph: "`",
        accel: "<Primary>grave",
    },
    FmtCmd {
        target: "sup",
        group: FormatGroup::Text,
        label: "Superscript",
        icon: Some(Icon::FormatTextSuperscript),
        glyph: "x²",
        accel: "<Primary><Shift>p",
    },
    FmtCmd {
        target: "sub",
        group: FormatGroup::Text,
        label: "Subscript",
        icon: Some(Icon::FormatTextSubscript),
        glyph: "x₂",
        accel: "<Primary><Shift>b",
    },
    FmtCmd {
        target: "code-block",
        group: FormatGroup::Block,
        label: "Code Block",
        icon: None,
        glyph: "```",
        // GTK4Rs/AP-51: <Primary><Shift>grave never fires
        // (Shift+` produces `~` on a US layout, and GDK's accelerator matcher
        // only case-maps letters, not punctuation). Swapped Shift for Alt on
        // the same physical key — reliable and layout-stable, per GTK4Rs/AP-51's
        // resolution option 1. No collision in ~/.config/kglobalshortcutsrc.
        accel: "<Primary><Alt>grave",
    },
    FmtCmd {
        target: "quote",
        group: FormatGroup::Block,
        label: "Quote",
        icon: None,
        glyph: "❝",
        // GTK4Rs/AP-51: <Primary><Shift>period never fires
        // (Shift+. produces `>`). Same Alt-for-Shift swap as Code Block.
        accel: "<Primary><Alt>period",
    },
    // List block commands. Their natural accelerators (Word/Docs use Ctrl+Shift+7/8)
    // are <Shift>+digit, which GDK can never match on a layout where the shifted
    // glyph differs (GTK4Rs/AP-51) — so, like Code Block / Quote / Horizontal
    // Bar, they take the layout-stable <Primary><Alt> family: `u` for unordered
    // (bulleted), `o` for ordered (numbered). Both confirmed free of a WM binding in
    // ~/.config/kglobalshortcutsrc. Breeze ships format-list-{un,}ordered-symbolic;
    // the glyph fallback covers themes that don't (format_button, GTK4Rs/AP-48).
    FmtCmd {
        target: "bulleted-list",
        group: FormatGroup::Block,
        label: "Bulleted List",
        icon: Some(Icon::FormatListUnordered),
        glyph: "•",
        accel: "<Primary><Alt>u",
    },
    FmtCmd {
        target: "numbered-list",
        group: FormatGroup::Block,
        label: "Numbered List",
        icon: Some(Icon::FormatListOrdered),
        glyph: "1.",
        accel: "<Primary><Alt>o",
    },
    // GFM task/checkbox list: prefixes every line with `- [ ] ` (toggles off if
    // already a task list). No standard "checklist" symbolic icon exists on the
    // common themes, so `icon` is empty and `format_button` falls back to the ☑
    // glyph (same pattern as Code Span / Quote / Horizontal Bar, GTK4Rs/AP-48).
    // Accelerator <Primary><Alt>c — "c" for Checklist (the sibling list commands use
    // a semantic letter: u=unordered, o=ordered). The more obvious Ctrl+Alt+{K,T,L}
    // are all claimed in ~/.config/kglobalshortcutsrc (layout switch / Konsole /
    // lock), and a <Shift>+digit is an GTK4Rs/AP-51 trap; `c` is an unshifted letter
    // (layout-stable) and verified free both in KDE's globals and among the app's
    // accelerators (Code Block is <Primary><Alt>grave, not c).
    FmtCmd {
        target: "task-list",
        group: FormatGroup::Block,
        label: "Task List",
        icon: None,
        glyph: "☑",
        accel: "<Primary><Alt>c",
    },
    // List nesting. Ctrl+] / Ctrl+[ is the indent pair of VS Code and Google Docs; on
    // macOS Cmd+] / Cmd+[ already belongs to Back/Forward (`accel::MAC_RESERVED`), so
    // it moves there. Tab / Shift+Tab on a list item does the same in the editor
    // (`editbar::listindent`) — a key the editor takes only on a list line, so it
    // cannot be an application accelerator. Breeze and Adwaita both ship
    // format-indent-{more,less}-symbolic; the arrow glyphs cover any theme that does not.
    FmtCmd {
        target: "indent",
        group: FormatGroup::Block,
        label: "Increase Indent",
        icon: Some(Icon::FormatIndentMore),
        glyph: "⇥",
        accel: "<Primary>bracketright",
    },
    FmtCmd {
        target: "dedent",
        group: FormatGroup::Block,
        label: "Decrease Indent",
        icon: Some(Icon::FormatIndentLess),
        glyph: "⇤",
        accel: "<Primary>bracketleft",
    },
    FmtCmd {
        target: "hr",
        group: FormatGroup::Block,
        label: "Horizontal Bar",
        icon: None,
        glyph: "—",
        // GTK4Rs/AP-51: <Primary><Shift>minus never fires
        // (Shift+- produces `_`). Same Alt-for-Shift swap as Code Block.
        accel: "<Primary><Alt>minus",
    },
    // Tier-2 insertions: open a field dialog (window.rs insert_link/image/table)
    // rather than wrapping the selection inline. Same win.format::<target> plumbing.
    FmtCmd {
        target: "link",
        group: FormatGroup::Insert,
        label: "Insert Link…",
        icon: Some(Icon::InsertLink),
        glyph: "🔗",
        accel: "<Primary>l",
    },
    FmtCmd {
        target: "image",
        group: FormatGroup::Insert,
        label: "Insert Image…",
        icon: Some(Icon::InsertImage),
        glyph: "🖼",
        accel: "<Primary><Alt>i",
    },
    FmtCmd {
        target: "table",
        group: FormatGroup::Insert,
        label: "Insert Table…",
        icon: Some(Icon::ViewGrid),
        glyph: "▦",
        // Moved off Ctrl+T (operator decision) so app.new (File
        // ▸ New Document) can claim it. Ctrl+Alt+T was the first candidate but
        // is already claimed by the operator's window manager (spawns a new
        // terminal); confirmed unused in FORMAT_CMDS/EDIT_CMDS.
        accel: "<Primary><Shift>t",
    },
];

/// A key the EDITOR takes for a Format command only in some places, so it cannot be
/// an application accelerator (it would steal the key everywhere else). It is
/// advertised in the Keyboard Shortcuts window beside the command's accelerator,
/// with `context` saying where it works; `editbar::listindent` is the handler, and
/// its tests hold the handler to this table.
pub(crate) struct EditorKey {
    /// The `win.format` target the key performs.
    pub(crate) target: &'static str,
    /// The row title in the Keyboard Shortcuts window.
    pub(crate) label: &'static str,
    /// The key, as a declared accelerator string.
    pub(crate) accel: &'static str,
    /// Where the key does this.
    pub(crate) context: &'static str,
}

/// Tab / Shift+Tab on a list item: Increase / Decrease Indent.
pub(crate) const EDITOR_KEYS: [EditorKey; 2] = [
    EditorKey {
        target: "indent",
        label: "Indent List Item",
        accel: "Tab",
        context: "On a list item",
    },
    EditorKey {
        target: "dedent",
        label: "Dedent List Item",
        accel: "<Shift>Tab",
        context: "On a list item",
    },
];

// ── INLINE_ACCEL_CMDS — the SSOT for commands with NO Cmd-table row ────────────
/// A command whose accelerator is registered *inline* in
/// `setup::register_accelerators` because it has no FILE/EDIT/FORMAT/VIEW `Cmd`
/// row: tab/window navigation, zoom, the outline toggle, Go To Line, and the
/// keyboard-shortcuts-help overlay.
///
/// This table is the **single source of truth** for the FOUR surfaces that would
/// otherwise each hand-copy these accelerator strings (QA M-4):
///   1. the binding — `setup::register_accelerators` calls `set_accels_for_action`
///      from `accels`;
///   2. the menu-bar hint — set by GTK itself, from the accelerator surface 1
///      registered (`gtk_action_muxer_get_primary_accel` returns `accels[0]`). The
///      menubar model deliberately sets no `accel` attribute of its own; the
///      context-menu popover, which is hand-built widgets rather than a `GMenu` and so
///      gets no such fallback, does read [`inline_accel`];
///   3. the shortcuts-window display row — `shortcuts::interface_xml` derives its
///      rows from this table;
///   4. the toolbar tooltip — `window::toolbar` builds tooltips via
///      [`inline_tooltip`].
///
/// Before this table those four drifted (the reviewer caught zoom-in bound to
/// `<Primary>plus`+`<Primary>equal` but displayed only `plus`); now every surface
/// reads the one list, so a change is a one-line edit here — the same
/// single-source-of-truth contract the Cmd tables already satisfy (POLICY.md).
pub(crate) struct InlineCmd {
    /// The full `win.*` action name bound via `set_accels_for_action`.
    pub(crate) action: &'static str,
    /// The shortcuts-window group heading this row appears under.
    pub(crate) group: &'static str,
    /// Human label: the shortcuts-window title AND the toolbar-tooltip base label.
    pub(crate) label: &'static str,
    /// Every accelerator bound to the action. The FIRST is canonical — the only
    /// one shown in the menu hint, shortcuts window, and tooltip; the rest are
    /// aliases (Ctrl+= for Ctrl++, Ctrl+Tab for Ctrl+PageDown, Ctrl+? for F1) that
    /// are still bound. Display and binding both derive from this one list, so
    /// they can never disagree.
    pub(crate) accels: &'static [&'static str],
}

pub(crate) const INLINE_ACCEL_CMDS: &[InlineCmd] = &[
    InlineCmd {
        action: "win.close-tab",
        group: "File",
        label: "Close Tab",
        accels: &["<Primary>w"],
    },
    // Save every tab in this window that needs writing (dirty or deleted backing
    // file). An "Uncommon command" (CAM.md) — pulled out of `FILE_CMDS` (operator,
    // 2026-09-02) because a `FILE_CMDS` row auto-generates a toolbar button, and
    // this one sat confusingly close to Save/Save As there. Keeps its menu item
    // (menubar.rs's ad-hoc File-menu section) and its accelerator; loses only the
    // toolbar presence. Accel is layout-stable <Primary><Alt>s (save family), not
    // <Shift>+letter (and not <Primary><Shift>s, which is Save As).
    InlineCmd {
        action: "win.save-all",
        group: "File",
        label: "Save All",
        accels: &["<Primary><Alt>s"],
    },
    // Rename the open document — F2, the Explorer/Nautilus convention. A bare
    // F-key is layout-stable and `accel::map` returns it unchanged on every
    // platform (it rewrites only `<Primary>`/`<Meta>` and the MAC_RESERVED pairs),
    // so it needs no per-platform spelling; `MAC_RESERVED` does not claim it, and
    // `accel::tests::bindings_are_unique_on_every_platform` is what proves it
    // collides with nothing. F1/F8/F9 were the only F-keys bound before it.
    InlineCmd {
        action: "win.rename",
        group: "File",
        label: "Rename Document",
        accels: &["F2"],
    },
    // Back / Forward through the window's document-visit history (TDD §23). The
    // browser bindings, deliberately: Alt+Left/Alt+Right canonical, plus the
    // dedicated Back/Forward keys a keyboard may carry as aliases. Both are
    // layout-stable non-letter keys, so neither is an GTK4Rs/AP-51 <Shift>+glyph trap,
    // and both were verified free of the app's own accelerators and of a
    // ~/.config/kglobalshortcutsrc WM binding (KDE claims Meta+Alt+Left/Right for
    // "Switch Window Left/Right" — a different combination).
    //
    // On macOS this declared spelling is overridden — not by this table, which
    // stays the same on every platform per the accelerator SSOT rule, but by
    // `accel::MAC_RESERVED`, to Cmd+[ / Cmd+] (Safari/Finder's own Back/Forward).
    // Option+Left/Right is reserved there for word navigation in the editor
    // instead (`macwordnav`). Measured: this action was never actually reachable
    // from the editor on that key to begin with — `GtkSourceView`'s own
    // `move-words` class binding (also default-bound to Alt+Left/Right, and a
    // *word-transposition* edit, not navigation) fires first and wins. But every
    // native macOS text field still binds Option+Left/Right to word movement, and
    // this action has no more business contesting that key than `move-words`
    // does, so it moves regardless of which of the two used to win.
    //
    // The two mouse thumb buttons drive the same actions but cannot appear in this
    // table: it is the accelerator SSOT, and buttons 8/9 are not expressible as an
    // accelerator string. They are gestures in `window/navhistory.rs`, and their
    // absence from the Keyboard Shortcuts window is correct — that window
    // describes keys (TDD 23.6).
    InlineCmd {
        action: "win.nav-back",
        group: "Navigate",
        label: "Back",
        accels: &["<Alt>Left", "XF86Back"],
    },
    InlineCmd {
        action: "win.nav-forward",
        group: "Navigate",
        label: "Forward",
        accels: &["<Alt>Right", "XF86Forward"],
    },
    InlineCmd {
        action: "win.outline",
        group: "View",
        label: "Outline",
        accels: &["F9"],
    },
    InlineCmd {
        action: "win.annotations",
        group: "View",
        label: "Annotations",
        accels: &["F8"],
    },
    // The sidebar filters (TDD 12.26, 20.24, 20.25): show the pane if it is hidden, open
    // its filter box and focus it — or, pressed again from inside the box, close it.
    // Shift+ the pane's own F-key, so each filter sits beside the toggle it belongs to;
    // both were unbound. An F-key with <Shift> is not the GTK4Rs/AP-51 trap (that is
    // <Shift>+digit/punctuation, whose keyval the modifier changes — F9 stays F9), and
    // `accel::map` returns bare F-keys unchanged on every platform.
    //
    // Labelled "Jump to …" rather than "Filter …" for the View popover's access keys:
    // every letter of "Filter Outline" and "Filter Annotations" is already another View
    // item's key, and "Jump to Heading" / "Jump to Comment" say what the reader is
    // using the filter for. The search buttons themselves are named "Filter outline" /
    // "Filter annotations", which is what they look like.
    InlineCmd {
        action: "win.filter-outline",
        group: "View",
        label: "Jump to Heading",
        accels: &["<Shift>F9"],
    },
    InlineCmd {
        action: "win.filter-annotations",
        group: "View",
        label: "Jump to Comment",
        accels: &["<Shift>F8"],
    },
    InlineCmd {
        action: "win.go-to-line",
        group: "Navigate",
        label: "Go To Line",
        accels: &["<Primary>g"],
    },
    // Focus Here (TDD 9.41): the toolbar's either-pane command. J for "jump": macOS
    // apps already use Cmd+J for Jump to Selection, and Ctrl+J is unbound here and in
    // GtkTextView/GtkSourceView's own key bindings.
    InlineCmd {
        action: "win.focus-here",
        group: "Navigate",
        label: "Focus Here in the Other Pane",
        accels: &["<Primary>j"],
    },
    // Annotate the preview selection. Ctrl+Alt+M — the Google-Docs
    // "add comment" convention (M for coMMent), and a layout-stable <Primary><Alt>+letter
    // (an unshifted letter sidesteps the GTK4Rs/AP-51 <Shift>+digit trap). Confirmed free of a
    // FORMAT/EDIT/FILE accel and of a ~/.config/kglobalshortcutsrc WM binding. Inline
    // (not a Cmd-table row) while the menu/toolbar surfaces are a follow-up — like
    // Go To Line, it is keyboard- and (soon) menu-reachable without a toolbar button.
    InlineCmd {
        action: "win.annotate",
        group: "Annotate",
        label: "Comment",
        accels: &["<Primary><Alt>m"],
    },
    // The three suggested edits (TDD 17.79), Comment's siblings: Ctrl+Alt+Shift with the
    // command's initial. Shifted because the bare Primary+Alt letters clash on macOS
    // (Cmd+Opt+D toggles the Dock) and on some Linux desktops (Ctrl+Alt+D shows the
    // desktop). Detailed names: each is one target of the parameterised `win.suggest`.
    InlineCmd {
        action: "win.suggest::add",
        group: "Annotate",
        label: "Suggest Addition",
        accels: &["<Primary><Alt><Shift>a"],
    },
    InlineCmd {
        action: "win.suggest::replace",
        group: "Annotate",
        label: "Suggest Replacement",
        accels: &["<Primary><Alt><Shift>r"],
    },
    InlineCmd {
        action: "win.suggest::delete",
        group: "Annotate",
        label: "Suggest Deletion",
        accels: &["<Primary><Alt><Shift>d"],
    },
    // Read the NEXT annotation's comment (the a11y read path for margin markers).
    // The margin marker is self-drawn, so it is not in the a11y tree and a pointer
    // click was the only way to reach a comment; this is the parallel keyboard path
    // D1 always owed. Ctrl+Alt+N — "next", same layout-stable <Primary><Alt>+letter
    // family as Annotate's Ctrl+Alt+M (an unshifted letter sidesteps the GTK4Rs/AP-51
    // <Shift>+punctuation trap). Verified free of every FILE/EDIT/VIEW/FORMAT accel
    // and of a ~/.config/kglobalshortcutsrc WM binding.
    InlineCmd {
        action: "win.next-annotation",
        group: "Annotate",
        label: "Next Annotation",
        accels: &["<Primary><Alt>n"],
    },
    // Read the PREVIOUS annotation's comment. The counterpart to Next, and not
    // optional garnish: with only a forward walk, overshooting an annotation costs a
    // lap of the entire document to get back one step. Ctrl+Alt+P — the same
    // layout-stable <Primary><Alt>+letter family, and the conventional "previous" to
    // Next's N. Verified free of every FILE/EDIT/VIEW/FORMAT accel; KDE's
    // ~/.config/kglobalshortcutsrc binds Meta+Alt+P (cycle-panels), a different
    // modifier set, so there is no WM collision.
    InlineCmd {
        action: "win.prev-annotation",
        group: "Annotate",
        label: "Previous Annotation",
        accels: &["<Primary><Alt>p"],
    },
    // Ctrl++ and, as an alias for keyboards where + needs Shift, Ctrl+= — both
    // bound; only Ctrl++ is displayed. (This alias is exactly what used to be
    // dropped from the shortcuts window / tooltip — QA M-4's live drift.)
    InlineCmd {
        action: "win.zoom-in",
        group: "Zoom",
        label: "Zoom In",
        accels: &["<Primary>plus", "<Primary>equal"],
    },
    InlineCmd {
        action: "win.zoom-out",
        group: "Zoom",
        label: "Zoom Out",
        accels: &["<Primary>minus"],
    },
    InlineCmd {
        action: "win.zoom-reset",
        group: "Zoom",
        label: "Reset Zoom",
        accels: &["<Primary>0"],
    },
    InlineCmd {
        action: "win.new-window",
        group: "Windows & Tabs",
        label: "New Window",
        accels: &["<Primary>n"],
    },
    InlineCmd {
        action: "win.move-tab-new-window",
        group: "Windows & Tabs",
        label: "Move Tab to New Window",
        accels: &["<Primary><Shift>n"],
    },
    // Both the GNOME (Ctrl+PageUp/Down) and browser/VS Code (Ctrl+Tab /
    // Ctrl+Shift+Tab) conventions are bound as aliases; the GNOME one is canonical.
    InlineCmd {
        action: "win.previous-tab",
        group: "Windows & Tabs",
        label: "Previous Tab",
        accels: &["<Primary>Page_Up", "<Primary><Shift>Tab"],
    },
    InlineCmd {
        action: "win.next-tab",
        group: "Windows & Tabs",
        label: "Next Tab",
        accels: &["<Primary>Page_Down", "<Primary>Tab"],
    },
    // The keyboard-shortcuts-help overlay: F1 (the universal Help key, freed from
    // app.about which never needed one) plus Ctrl+? (the GtkShortcutsWindow
    // convention, kept for GNOME muscle memory). F1 is canonical.
    InlineCmd {
        action: "win.show-help-overlay",
        group: "Windows & Tabs",
        label: "Keyboard Shortcuts",
        accels: &["F1", "<Primary>question"],
    },
];

/// The inline command descriptor for `action`, or `None` when `action` has no
/// inline-registered accelerator (it's a Cmd-table command or has no shortcut).
pub(crate) fn inline_cmd(action: &str) -> Option<&'static InlineCmd> {
    INLINE_ACCEL_CMDS.iter().find(|c| c.action == action)
}

/// The canonical (first) accelerator string for an inline command, for the
/// menu-bar `accel` attribute — the SSOT the menu hint reads instead of a
/// hand-copied literal (QA M-4).
pub(crate) fn inline_accel(action: &str) -> Option<&'static str> {
    inline_cmd(action).map(|c| c.accels[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    // Pure table-lookup tests — no `gtk::init()` needed, so they run under plain
    // `cargo test` / `cargo llvm-cov` (the `commands` module is IN the coverage
    // gate). The label-DERIVING helpers wrap `accelerator_get_label`, which DOES
    // require an initialized GTK, so they're tested in `gtk_integration_tests`.

    /// The toolbar-layout list is Show first, then one toggle per section in canonical
    /// order, each naming the action its section is registered under.
    #[test]
    fn toolbar_toggles_are_show_then_every_section_in_canonical_order() {
        let toggles = toolbar_toggles();
        assert_eq!(toggles.len(), 1 + TBTN_SECTION_IDS.len());
        assert_eq!(toggles[0].label, "Show");
        assert_eq!(toggles[0].detailed_action(), "app.show-toolbar");
        assert_eq!(toggles[0].group, ToolbarToggleGroup::WholeBar);
        let labels: Vec<&str> = toggles[1..].iter().map(|t| t.label.as_str()).collect();
        assert_eq!(
            labels,
            ["File", "Edit", "Format", "Annotate", "View", "Split", "Zoom"]
        );
        for (toggle, id) in toggles[1..].iter().zip(TBTN_SECTION_IDS) {
            assert_eq!(toggle.group, ToolbarToggleGroup::Section);
            assert_eq!(toggle.detailed_action(), format!("app.show-tbtn-{id}"));
        }
    }

    /// Every toggle has an access key in `MENU_MNEMONICS`, and no two share one, so each
    /// surface built from the list offers the same letters and none collide there.
    #[test]
    fn toolbar_toggles_each_have_a_distinct_access_key() {
        let mut keys = Vec::new();
        for toggle in toolbar_toggles() {
            let marked = crate::app::mnem(&toggle.label);
            let (key, _) = crate::app::access_markup(&marked);
            let key = key.unwrap_or_else(|| panic!("{:?} has no access key", toggle.label));
            assert!(
                !keys.contains(&key),
                "{:?} reuses access key {key:?}",
                toggle.label
            );
            keys.push(key);
        }
    }

    #[test]
    fn title_case_capitalises_the_first_letter_only() {
        assert_eq!(title_case("zoom"), "Zoom");
        assert_eq!(title_case(""), "");
    }

    #[test]
    fn inline_accel_resolves_canonical_accel_from_the_table() {
        // A known inline command resolves to its canonical (first) accel; a
        // Cmd-table command / unknown action does not.
        assert_eq!(inline_accel("win.zoom-in"), Some("<Primary>plus"));
        assert_eq!(inline_accel("win.show-help-overlay"), Some("F1"));
        assert_eq!(
            inline_accel("win.save"),
            None,
            "save is a Cmd-table command"
        );
        assert_eq!(inline_accel("win.nonexistent"), None);
        assert!(inline_cmd("win.zoom-in").is_some());
        assert!(inline_cmd("win.save").is_none());
    }

    #[test]
    fn inline_table_has_no_duplicate_actions() {
        // Each action appears once, so `inline_cmd`'s first-match lookup is
        // unambiguous and `register_accelerators` binds each exactly once.
        for (i, a) in INLINE_ACCEL_CMDS.iter().enumerate() {
            for b in &INLINE_ACCEL_CMDS[i + 1..] {
                assert_ne!(a.action, b.action, "duplicate inline action {:?}", a.action);
            }
        }
    }

    /// Cut, Copy and Paste are Edit-table rows. The table is what builds the Edit menu,
    /// the toolbar's Edit section and the editor's context menu, so a row missing here
    /// is missing from all three at once — which is how Paste was absent from every
    /// surface but the keyboard (TDD 9.37).
    #[test]
    fn the_edit_table_carries_cut_copy_and_paste() {
        for action in ["win.cut", "win.copy", "win.paste"] {
            assert!(
                EDIT_CMDS.iter().any(|c| c.action == action),
                "{action} is missing from EDIT_CMDS, so from the Edit menu, toolbar and \
                 context menu"
            );
        }
    }
}

/// GTK-object tests for the accelerator-LABEL helpers: `accelerator_get_label`
/// requires an initialized GTK, so — like `shortcuts.rs` — these use `#[gtktest::test]`
/// behind the `gtk-integration-tests` feature (QA M-2; a typo in the label
/// derivation would otherwise surface only in live UI).
#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests {
    use super::*;

    // GTK4 dropped GTK3's Quartz `<Primary>`→⌘ map, so a *declared* `<Primary>`
    // labels as the Control glyph U+2303 (⌃) on that backend (GTK4Rs/AP-160;
    // measured on GTK 4.22.4/macOS, 2026-07-30). That is precisely why
    // `accel_hint` re-spells the declared string through `accel::for_host`
    // first: on macOS `<Primary>o` becomes `<Meta>o`, which GTK labels with the
    // Command glyph U+2318 (⌘) — the platform's actual command modifier, and the
    // same key `register_accelerators` binds. Asserting ⌘ here is therefore the
    // load-bearing half of the Cmd-not-Ctrl fix: revert the transform and this
    // fails, because the label would fall back to ⌃.
    //
    // Per GEP-18, the expected glyph is a `#[cfg]`'d *constant*, never derived
    // by calling the function under test — deriving it would make the test agree
    // with itself.
    #[cfg(target_os = "macos")]
    const PRIMARY_MOD_LABEL: &str = "\u{2318}"; // ⌘ COMMAND — never ⌃, never "Ctrl"
    #[cfg(not(target_os = "macos"))]
    const PRIMARY_MOD_LABEL: &str = "Ctrl";

    #[gtktest::test]
    fn accel_hint_none_for_empty_and_platform_labelled_otherwise() {
        assert_eq!(accel_hint(""), None, "empty accel has no hint");
        let hint = accel_hint("<Primary>o").expect("Ctrl+O has a hint");
        // Assert the platform prefix + key without pinning the exact glyph
        // spelling GTK chooses beyond the per-platform constant above (GEP-18).
        assert!(
            hint.contains(PRIMARY_MOD_LABEL),
            "hint {hint:?} should name the platform modifier ({PRIMARY_MOD_LABEL:?})"
        );
        assert!(hint.contains('O'), "hint {hint:?} should name the O key");
    }

    #[gtktest::test]
    fn tooltip_with_accel_appends_hint_or_bare_label() {
        assert_eq!(
            tooltip_with_accel("Open", ""),
            "Open",
            "no accel → bare label, no parentheses"
        );
        let tip = tooltip_with_accel("Open", "<Primary>o");
        assert!(
            tip.starts_with("Open ("),
            "tooltip {tip:?} keeps the label first"
        );
        assert!(tip.ends_with(')'), "tooltip {tip:?} closes the parenthesis");
        assert!(
            tip.contains(PRIMARY_MOD_LABEL),
            "tooltip {tip:?} embeds the accel hint"
        );
    }
}
