//! Command descriptor tables — the single source of truth for every command's
//! label and icon. The menubar model and context-menu buttons are derived from these
//! arrays, so adding or changing a command here keeps every surface in sync (POLICY.md
//! single-source-of-truth rule; ScrAP-9). A command's keystrokes are the keymap's
//! (`crate::keymap`, one file per platform), read under the command's detailed
//! action name; [`command_names`] lists every name a keymap may use.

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
- **Find your way around.** Help ▸ Keyboard Shortcuts lists every shortcut, and says
  where your own keymap lives if you would like to change one.

Happy writing, and thank you for stopping by!
"#;

// ── command descriptor table (single source of truth for labels and icons) ─────
// The menubar model and context-menu buttons are derived from these arrays; each
// command's keystrokes come from the keymap (`crate::keymap`) under its detailed
// action name.

/// Platform-correct human label for a GTK accelerator string (e.g. `"<Control>o"`
/// → `"Ctrl+O"`, `"<Meta>o"` → `"⌘O"`), or `None` for an empty accel. Wraps
/// `accelerator_parse` + `accelerator_get_label` — the single derivation the pane
/// context menu, the toolbar tooltips, and the keyboard-shortcuts window all share.
/// The string comes from the keymap (`crate::keymap`), already in this platform's
/// spelling, so the hint a surface shows is the key the app binds.
pub(crate) fn accel_hint(accel: &str) -> Option<String> {
    if accel.is_empty() {
        return None;
    }
    let label = gtk::accelerator_parse(accel).map(|(k, m)| gtk::accelerator_get_label(k, m))?;
    Some(
        if crate::accel::Platform::host() == crate::accel::Platform::Mac {
            mac_menu_order(&label)
        } else {
            label.to_string()
        },
    )
}

/// The modifier glyphs in the order the macOS menu bar (AppKit's `NSMenu`) prints
/// them, ⌃⌥⇧⌘ — and so the order every other surface showing a shortcut uses there.
pub(crate) const MAC_MODIFIER_GLYPHS: [&str; 4] = ["\u{2303}", "\u{2325}", "\u{21E7}", "\u{2318}"];

/// GTK's macOS accelerator label with its leading modifier glyphs put in the menu
/// bar's order: GTK writes ⇧ first (`⇧⌃⌥⌘A`), the menu bar writes `⌃⌥⇧⌘A`.
fn mac_menu_order(label: &str) -> String {
    let is_mod = |c: char| MAC_MODIFIER_GLYPHS.iter().any(|g| g.starts_with(c));
    let split = label.find(|c: char| !is_mod(c)).unwrap_or(label.len());
    let (mods, key) = label.split_at(split);
    let mut out: String = MAC_MODIFIER_GLYPHS
        .iter()
        .filter(|g| mods.contains(**g))
        .copied()
        .collect();
    out.push_str(key);
    out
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

impl Cmd {
    /// The keystroke every surface shows for this command, or `""` (`crate::keymap`).
    pub(crate) fn accel(&self) -> &'static str {
        crate::keymap::primary(self.action)
    }

    /// Every keystroke bound to this command, for the keyboard-shortcuts window.
    pub(crate) fn all_accels(&self) -> String {
        crate::keymap::all(self.action)
    }
}

pub(crate) const FILE_CMDS: [Cmd; 9] = [
    // Relabeled "New Document" (operator decision) — opens a
    // new TAB in the current window rather than a new window (View ▸ New
    // Window is the old window-spawning behavior).
    Cmd {
        action: "app.new",
        label: "New Document",
        icon: Icon::DocumentNew,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "app.open",
        label: "Open",
        icon: Icon::DocumentOpen,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.save",
        label: "Save",
        icon: Icon::DocumentSave,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.save-as",
        label: "Save As…",
        icon: Icon::DocumentSaveAs,
        section_start: false,
        is_toggle: false,
    },
    // Revert the buffer to the on-disk version; confirms first
    // if there are unsaved edits. Disabled until a file is open.
    Cmd {
        action: "win.reload",
        label: "Reload",
        icon: Icon::ViewRefresh,
        section_start: false,
        is_toggle: false,
    },
    // Copies the open document's absolute path to the clipboard.
    // Disabled until a file is open.
    Cmd {
        action: "win.copy-path",
        label: "Copy Full Path",
        icon: Icon::EditCopy,
        section_start: true,
        is_toggle: false,
    },
    // Toggle live auto-reload of external file changes.
    // Default on; checkable menu item + toolbar toggle button.
    Cmd {
        action: "win.auto-reload",
        label: "Auto-Reload",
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
        icon: Icon::InsertLink,
        section_start: false,
        is_toggle: true,
    },
    Cmd {
        action: "app.quit",
        label: "Exit",
        icon: Icon::ApplicationExit,
        section_start: true,
        is_toggle: false,
    },
];

// ── VIEW_CMDS — drives View menu radio items and (Phase 3) toolbar toggles ────
// action_target maps to the "s"-typed state of win.view-mode. Each mode's keymap
// command is the detailed "win.view-mode::<target>" ([`ViewCmd::command`]).

pub(crate) struct ViewCmd {
    pub(crate) action_target: &'static str,
    pub(crate) label: &'static str,
    pub(crate) icon: Icon,
}

impl ViewCmd {
    /// The keymap name of this mode's command, `win.view-mode::<target>`.
    pub(crate) fn command(&self) -> String {
        format!("win.view-mode::{}", self.action_target)
    }

    /// The keystroke every surface shows for this mode, or `""`.
    pub(crate) fn accel(&self) -> &'static str {
        crate::keymap::primary(&self.command())
    }

    /// Every keystroke bound to this command, for the keyboard-shortcuts window.
    pub(crate) fn all_accels(&self) -> String {
        crate::keymap::all(&self.command())
    }
}

pub(crate) const VIEW_CMDS: [ViewCmd; 3] = [
    ViewCmd {
        action_target: "preview",
        label: "Preview",
        icon: Icon::DocumentPageSetup,
    },
    ViewCmd {
        action_target: "edit",
        label: "Edit",
        icon: Icon::DocumentEdit,
    },
    ViewCmd {
        action_target: "split",
        label: "Side by Side",
        icon: Icon::ViewDual,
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
        icon: Icon::EditUndo,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.redo",
        label: "Redo",
        icon: Icon::EditRedo,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.copy",
        label: "Copy",
        icon: Icon::EditCopy,
        section_start: true,
        is_toggle: false,
    },
    Cmd {
        action: "win.cut",
        label: "Cut",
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
    Cmd {
        action: "win.copy-document",
        label: "Copy Document",
        icon: Icon::CopyDocument,
        section_start: false,
        is_toggle: false,
    },
    // Copies the URL of the Markdown link (or image) the editor caret sits in —
    // the browser's "Copy Link Location", aimed at the source rather than at a
    // rendered anchor. Enabled only with the editor visible AND a link under the
    // caret (`window::copylink`), so it is greyed everywhere in preview-only mode
    // and everywhere the caret is in ordinary prose. No shipped keymap binds it;
    // menu, toolbar and context menu reach it.
    Cmd {
        action: "win.copy-link-location",
        label: "Copy Link Location",
        icon: Icon::InsertLink,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.delete",
        label: "Delete",
        icon: Icon::EditDelete,
        section_start: false,
        is_toggle: false,
    },
    Cmd {
        action: "win.select-all",
        label: "Select All",
        icon: Icon::EditSelectAll,
        section_start: true,
        is_toggle: false,
    },
    Cmd {
        action: "win.find",
        label: "Find",
        icon: Icon::EditFind,
        section_start: true,
        is_toggle: false,
    },
    Cmd {
        action: "win.find-replace",
        label: "Find & Replace",
        icon: Icon::EditFindReplace,
        section_start: false,
        is_toggle: false,
    },
];

/// Focus Here's either-direction command (TDD 9.41): the Edit toolbar button beside
/// Select All, `Ctrl+J`, and the Edit menu's one Focus Here item (relabelled for where it
/// leads, `menubar::update_focus_menu_label`). Not an `EDIT_CMDS` row, whose items take a
/// fixed label; the context menus offer the directed commands (`menubar::FOCUS_HERE`).
/// Its shortcut is the keymap's `win.focus-here`, like every other command's.
pub(crate) const FOCUS_HERE_TOOLBAR: Cmd = Cmd {
    action: "win.focus-here",
    label: "Focus Here in the Other Pane",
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
}

impl FmtCmd {
    /// The keymap name of this command, `win.format::<target>`.
    pub(crate) fn command(&self) -> String {
        format!("win.format::{}", self.target)
    }

    /// The keystroke every surface shows for this command, or `""`.
    pub(crate) fn accel(&self) -> &'static str {
        crate::keymap::primary(&self.command())
    }

    /// Every keystroke bound to this command, for the keyboard-shortcuts window.
    pub(crate) fn all_accels(&self) -> String {
        crate::keymap::all(&self.command())
    }
}

pub(crate) const FORMAT_CMDS: [FmtCmd; 18] = [
    FmtCmd {
        target: "bold",
        group: FormatGroup::Text,
        label: "Bold",
        icon: Some(Icon::FormatTextBold),
        glyph: "B",
    },
    FmtCmd {
        target: "italic",
        group: FormatGroup::Text,
        label: "Italic",
        icon: Some(Icon::FormatTextItalic),
        glyph: "I",
    },
    FmtCmd {
        target: "strike",
        group: FormatGroup::Text,
        label: "Strikethrough",
        icon: Some(Icon::FormatTextStrikethrough),
        glyph: "S",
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
    },
    FmtCmd {
        target: "code-span",
        group: FormatGroup::Text,
        label: "Code Span",
        icon: None,
        glyph: "`",
    },
    FmtCmd {
        target: "sup",
        group: FormatGroup::Text,
        label: "Superscript",
        icon: Some(Icon::FormatTextSuperscript),
        glyph: "x²",
    },
    FmtCmd {
        target: "sub",
        group: FormatGroup::Text,
        label: "Subscript",
        icon: Some(Icon::FormatTextSubscript),
        glyph: "x₂",
    },
    FmtCmd {
        target: "code-block",
        group: FormatGroup::Block,
        label: "Code Block",
        icon: None,
        glyph: "```",
    },
    FmtCmd {
        target: "quote",
        group: FormatGroup::Block,
        label: "Quote",
        icon: None,
        glyph: "❝",
    },
    // List block commands. Breeze ships format-list-{un,}ordered-symbolic; the glyph
    // fallback covers themes that don't (format_button, GTK4Rs/AP-48).
    FmtCmd {
        target: "bulleted-list",
        group: FormatGroup::Block,
        label: "Bulleted List",
        icon: Some(Icon::FormatListUnordered),
        glyph: "•",
    },
    FmtCmd {
        target: "numbered-list",
        group: FormatGroup::Block,
        label: "Numbered List",
        icon: Some(Icon::FormatListOrdered),
        glyph: "1.",
    },
    // GFM task/checkbox list: prefixes every line with `- [ ] ` (toggles off if
    // already a task list). No common theme ships a "checklist" symbolic icon, so the
    // app bundles its own under an app-owned name. It used to be the text glyph ☑, and
    // Pango drew that from the colour-emoji font on Linux — a filled blue box that
    // stayed blue on a dark theme beside a row of monochrome glyphs (TDD 9.31). The
    // fallback glyph is plain text with no emoji form, for a theme lookup that fails.
    FmtCmd {
        target: "task-list",
        group: FormatGroup::Block,
        label: "Task List",
        icon: Some(Icon::TaskList),
        glyph: "[x]",
    },
    // List nesting. Tab / Shift+Tab on a list item does the same in the editor
    // (`editbar::listindent`) — a key the editor takes only on a list line, so it
    // is not a keymap command. Breeze and Adwaita both ship
    // format-indent-{more,less}-symbolic; the arrow glyphs cover any theme that does not.
    FmtCmd {
        target: "indent",
        group: FormatGroup::Block,
        label: "Increase Indent",
        icon: Some(Icon::FormatIndentMore),
        glyph: "⇥",
    },
    FmtCmd {
        target: "dedent",
        group: FormatGroup::Block,
        label: "Decrease Indent",
        icon: Some(Icon::FormatIndentLess),
        glyph: "⇤",
    },
    FmtCmd {
        target: "hr",
        group: FormatGroup::Block,
        label: "Horizontal Bar",
        icon: None,
        glyph: "—",
    },
    // Tier-2 insertions: open a field dialog (window.rs insert_link/image/table)
    // rather than wrapping the selection inline. Same win.format::<target> plumbing.
    FmtCmd {
        target: "link",
        group: FormatGroup::Insert,
        label: "Insert Link…",
        icon: Some(Icon::InsertLink),
        glyph: "🔗",
    },
    FmtCmd {
        target: "image",
        group: FormatGroup::Insert,
        label: "Insert Image…",
        icon: Some(Icon::InsertImage),
        glyph: "🖼",
    },
    FmtCmd {
        target: "table",
        group: FormatGroup::Insert,
        label: "Insert Table…",
        icon: Some(Icon::ViewGrid),
        glyph: "▦",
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

// ── INLINE_ACCEL_CMDS — commands with no menu-table row ───────────────────────
/// A command that has no `FILE_CMDS` / `EDIT_CMDS` / `FORMAT_CMDS` / `VIEW_CMDS` row:
/// tab and window navigation, zoom, the sidebars, Go To Line, the annotation walk and
/// the Keyboard Shortcuts window. It gives the command a label and a Keyboard
/// Shortcuts group; its keystrokes come from the keymap like every other command's
/// (`crate::keymap`), so the binding, the menu hint, the context-menu hint, the
/// toolbar tooltip and the Keyboard Shortcuts window all read one table.
pub(crate) struct InlineCmd {
    /// The detailed action name, which is also the command's keymap name.
    pub(crate) action: &'static str,
    /// The shortcuts-window group heading this row appears under.
    pub(crate) group: &'static str,
    /// Human label: the shortcuts-window title AND the toolbar-tooltip base label.
    pub(crate) label: &'static str,
}

impl InlineCmd {
    /// The keystroke every surface shows for this command, or `""`.
    pub(crate) fn accel(&self) -> &'static str {
        crate::keymap::primary(self.action)
    }
}

pub(crate) const INLINE_ACCEL_CMDS: &[InlineCmd] = &[
    InlineCmd {
        action: "win.close-tab",
        group: "File",
        label: "Close Tab",
    },
    // An "Uncommon command" (CAM.md): pulled out of `FILE_CMDS` (operator,
    // 2026-09-02) because a `FILE_CMDS` row auto-generates a toolbar button, and this
    // one sat confusingly close to Save/Save As there.
    InlineCmd {
        action: "win.save-all",
        group: "File",
        label: "Save All",
    },
    InlineCmd {
        action: "win.rename",
        group: "File",
        label: "Rename Document",
    },
    // Step through the find bar's matches without the find bar focused (TDD 11.21);
    // with the bar closed, open it. Uncommon commands (CAM.md): Edit menu only.
    InlineCmd {
        action: "win.find-next",
        group: "Edit",
        label: "Find Next",
    },
    InlineCmd {
        action: "win.find-previous",
        group: "Edit",
        label: "Find Previous",
    },
    // A granted exception (CAM.md), with no shortcut until the reader binds one: Edit menu
    // and the editor's context menu only (TDD 31.22).
    InlineCmd {
        action: "app.spell-check",
        group: "Edit",
        label: "Check Spelling",
    },
    // Back / Forward through the window's document-visit history (TDD §23). The mouse
    // thumb buttons drive the same actions as gestures in `window/navhistory.rs`;
    // the Keyboard Shortcuts window describes keys, so they are not listed (TDD 23.6).
    InlineCmd {
        action: "win.nav-back",
        group: "Navigate",
        label: "Back",
    },
    InlineCmd {
        action: "win.nav-forward",
        group: "Navigate",
        label: "Forward",
    },
    InlineCmd {
        action: "win.outline",
        group: "View",
        label: "Outline",
    },
    InlineCmd {
        action: "win.annotations",
        group: "View",
        label: "Annotations",
    },
    // The sidebar filters (TDD 12.26, 20.24, 20.25): show the pane if it is hidden, open
    // its filter box and focus it — or, pressed again from inside the box, close it.
    // Labelled "Jump to …" rather than "Filter …" for the View popover's access keys:
    // every letter of "Filter Outline" and "Filter Annotations" is already another View
    // item's key. The search buttons themselves are named "Filter outline" /
    // "Filter annotations", which is what they look like.
    InlineCmd {
        action: "win.filter-outline",
        group: "View",
        label: "Jump to Heading",
    },
    InlineCmd {
        action: "win.filter-annotations",
        group: "View",
        label: "Jump to Comment",
    },
    // View ▸ Full Screen (CAM.md, Uncommon commands; TDD 7.30): a menu item and each
    // platform's own key, no toolbar button. Listed under View, beside the menu it is on.
    InlineCmd {
        action: "win.fullscreen",
        group: "View",
        label: "Full Screen",
    },
    InlineCmd {
        action: "win.go-to-line",
        group: "Navigate",
        label: "Go To Line",
    },
    // Focus Here (TDD 9.41): the toolbar's either-pane command.
    InlineCmd {
        action: "win.focus-here",
        group: "Navigate",
        label: "Focus Here in the Other Pane",
    },
    InlineCmd {
        action: "win.annotate",
        group: "Annotate",
        label: "Comment",
    },
    // The three suggested edits (TDD 17.79): each is one target of the parameterised
    // `win.suggest`.
    InlineCmd {
        action: "win.suggest::add",
        group: "Annotate",
        label: "Suggest Addition",
    },
    InlineCmd {
        action: "win.suggest::replace",
        group: "Annotate",
        label: "Suggest Replacement",
    },
    InlineCmd {
        action: "win.suggest::delete",
        group: "Annotate",
        label: "Suggest Deletion",
    },
    // Read the next / previous annotation's comment: the keyboard path to a margin
    // marker, which is self-drawn and so not in the a11y tree.
    InlineCmd {
        action: "win.next-annotation",
        group: "Annotate",
        label: "Next Annotation",
    },
    InlineCmd {
        action: "win.prev-annotation",
        group: "Annotate",
        label: "Previous Annotation",
    },
    InlineCmd {
        action: "win.zoom-in",
        group: "Zoom",
        label: "Zoom In",
    },
    InlineCmd {
        action: "win.zoom-out",
        group: "Zoom",
        label: "Zoom Out",
    },
    InlineCmd {
        action: "win.zoom-reset",
        group: "Zoom",
        label: "Reset Zoom",
    },
    InlineCmd {
        action: "win.new-window",
        group: "Windows & Tabs",
        label: "New Window",
    },
    InlineCmd {
        action: "win.move-tab-new-window",
        group: "Windows & Tabs",
        label: "Move Tab to New Window",
    },
    // Shortcut-only (CAM.md, Uncommon commands; TDD 15.23): Cmd+M on macOS, and on no
    // menu, because a Mac application does not offer Minimize from its own menus. Only
    // macOS's keymap binds it, so it is listed in the Keyboard Shortcuts window there
    // alone.
    InlineCmd {
        action: "win.minimize",
        group: "Windows & Tabs",
        label: "Minimize",
    },
    InlineCmd {
        action: "win.previous-tab",
        group: "Windows & Tabs",
        label: "Previous Tab",
    },
    InlineCmd {
        action: "win.next-tab",
        group: "Windows & Tabs",
        label: "Next Tab",
    },
    InlineCmd {
        action: "win.show-help-overlay",
        group: "Windows & Tabs",
        label: "Keyboard Shortcuts",
    },
];

/// The inline command descriptor for `action`, or `None` when `action` has no
/// inline row (it's a menu-table command).
pub(crate) fn inline_cmd(action: &str) -> Option<&'static InlineCmd> {
    INLINE_ACCEL_CMDS.iter().find(|c| c.action == action)
}

/// The keystroke a command shows, from the keymap in force, or `None` when it has
/// none. `action` is the detailed action name (`win.suggest::add`).
pub(crate) fn shortcut_for(action: &str) -> Option<&'static str> {
    crate::keymap::active().primary(action)
}

/// The six heading levels' keymap names, `win.format::h1` … `h6`. Headings are not
/// `FORMAT_CMDS` rows (the menu builds them as a submenu, the toolbar as a combo).
pub(crate) fn heading_command(level: u8) -> String {
    format!("win.format::h{level}")
}

/// Every command name a keymap may bind, for the guards; the application asks
/// [`command_label`], which answers the same question for one name.
/// A keymap line naming anything else is that line's mistake (TDD 28.5).
#[cfg(test)]
pub(crate) fn command_names() -> Vec<String> {
    command_labels().into_iter().map(|(name, _)| name).collect()
}

/// The label of the command a keymap names `name`, or `None` when no command has that
/// name.
pub(crate) fn command_label(name: &str) -> Option<String> {
    command_labels()
        .into_iter()
        .find_map(|(n, label)| (n == name).then_some(label))
}

/// The label the menus and the Keyboard Shortcuts window give heading level `level`.
pub(crate) fn heading_label(level: u8) -> String {
    format!("Heading {level}")
}

/// Every command name a keymap may bind, with the label its menu (or the Keyboard
/// Shortcuts window) gives it: the one list [`command_names`] and the keymap's log both
/// read.
pub(crate) fn command_labels() -> Vec<(String, String)> {
    FILE_CMDS
        .iter()
        .chain(EDIT_CMDS.iter())
        .map(|c| (c.action.to_string(), c.label.to_string()))
        .chain(VIEW_CMDS.iter().map(|c| (c.command(), c.label.to_string())))
        .chain(
            FORMAT_CMDS
                .iter()
                .map(|c| (c.command(), c.label.to_string())),
        )
        .chain((1..=6).map(|n| (heading_command(n), heading_label(n))))
        .chain(
            INLINE_ACCEL_CMDS
                .iter()
                .map(|c| (c.action.to_string(), c.label.to_string())),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    /// GTK's ⇧-first macOS label is put in the menu bar's ⌃⌥⇧⌘ order; the key is kept.
    #[test]
    fn mac_menu_order_puts_shift_after_option() {
        assert_eq!(
            mac_menu_order("\u{21E7}\u{2303}\u{2325}\u{2318}A"),
            "\u{2303}\u{2325}\u{21E7}\u{2318}A"
        );
        assert_eq!(mac_menu_order("\u{21E7}\u{2318}Z"), "\u{21E7}\u{2318}Z");
        assert_eq!(
            mac_menu_order("\u{21E7}\u{2325}\u{2318}F"),
            "\u{2325}\u{21E7}\u{2318}F"
        );
        assert_eq!(mac_menu_order("F2"), "F2");
    }

    use super::*;

    // Pure table-lookup tests — no `gtk::init()` needed, so they run under plain
    // `cargo test` / `cargo llvm-cov` (the `commands` module is IN the coverage
    // gate). The label-DERIVING helpers wrap `accelerator_get_label`, which DOES
    // require an initialized GTK, so they're tested in `gtk_integration_tests`.

    /// A Format button with no icon draws its glyph as text, and that text must not be
    /// a pictograph a colour-emoji font claims (TDD 9.31): Task List's ☑ (U+2611, in
    /// Miscellaneous Symbols) was drawn by Pango from the colour-emoji font on Linux, a
    /// filled blue box that stayed blue on a dark theme. Miscellaneous Symbols and the
    /// supplementary planes are where those pictographs live; Dingbats is not excluded
    /// wholesale because Quote's ❝ is a text-only character there.
    #[test]
    fn a_format_button_drawn_as_text_draws_no_emoji() {
        let pictograph = |c: char| ('\u{2600}'..='\u{26FF}').contains(&c) || c >= '\u{1F000}';
        for cmd in FORMAT_CMDS.iter().filter(|c| c.icon.is_none()) {
            assert!(
                !cmd.glyph.chars().any(pictograph),
                "{} is drawn as {:?}, which a colour-emoji font draws in its own colours",
                cmd.label,
                cmd.glyph
            );
        }
    }

    /// Task List is drawn by the app's own symbolic icon, which follows the theme.
    #[test]
    fn task_list_is_drawn_by_a_bundled_symbolic_icon() {
        let task = FORMAT_CMDS
            .iter()
            .find(|c| c.target == "task-list")
            .expect("a Task List command");
        assert_eq!(task.icon, Some(Icon::TaskList));
        assert_eq!(
            task.icon.map(Icon::name),
            Some("scribobulate-task-list-symbolic")
        );
    }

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
    fn shortcut_for_reads_the_keymap_for_any_command() {
        // Pinned per platform rather than read back from the keymap (GEP-18).
        #[cfg(target_os = "macos")]
        const ZOOM_IN: &str = "<Meta>plus";
        #[cfg(not(target_os = "macos"))]
        const ZOOM_IN: &str = "<Control>plus";
        #[cfg(target_os = "macos")]
        const SAVE: &str = "<Meta>s";
        #[cfg(not(target_os = "macos"))]
        const SAVE: &str = "<Control>s";
        assert_eq!(
            shortcut_for("win.zoom-in"),
            Some(ZOOM_IN),
            "an inline command"
        );
        assert_eq!(shortcut_for("win.save"), Some(SAVE), "a File-menu command");
        assert_eq!(shortcut_for("win.reload"), None, "no shipped shortcut");
        assert_eq!(shortcut_for("win.nonexistent"), None);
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

    // GTK4 dropped GTK3's Quartz `<Primary>`→⌘ map, so `<Primary>` / `<Control>`
    // labels as the Control glyph U+2303 (⌃) on that backend (GTK4Rs/AP-160;
    // measured on GTK 4.22.4/macOS, 2026-07-30). The macOS keymap spells Command
    // `<Meta>`, which GTK labels ⌘ — the platform's actual command modifier, and the
    // key `register_accelerators` binds. Asserting ⌘ for Open's keymap entry is the
    // load-bearing half of the Cmd-not-Ctrl contract (TDD 9.36): a macOS keymap that
    // said `Ctrl+O` would label ⌃ and fail here.
    //
    // Per GEP-18, the expected glyph is a `#[cfg]`'d *constant*, never derived
    // by calling the function under test — deriving it would make the test agree
    // with itself.
    #[cfg(target_os = "macos")]
    const PRIMARY_MOD_LABEL: &str = "\u{2318}"; // ⌘ COMMAND — never ⌃, never "Ctrl"
    #[cfg(not(target_os = "macos"))]
    const PRIMARY_MOD_LABEL: &str = "Ctrl";

    /// On macOS a hint lists its modifiers as the menu bar does, ⌃⌥⇧⌘, not GTK's
    /// ⇧-first order, so a tooltip and the menu bar agree (TDD 28.1).
    #[gtktest::test]
    fn mac_hint_modifiers_follow_the_menu_bar_order() {
        if crate::accel::Platform::host() != crate::accel::Platform::Mac {
            println!("SKIPPED [TDD 28.1]: the menu bar's modifier order is macOS's");
            return;
        }
        assert_eq!(
            accel_hint("<Control><Shift><Alt><Meta>a").as_deref(),
            Some("\u{2303}\u{2325}\u{21E7}\u{2318}A")
        );
    }

    #[gtktest::test]
    fn accel_hint_none_for_empty_and_platform_labelled_otherwise() {
        assert_eq!(accel_hint(""), None, "empty accel has no hint");
        let open = FILE_CMDS
            .iter()
            .find(|c| c.action == "app.open")
            .expect("Open is a File command");
        let hint = accel_hint(open.accel()).expect("Open has a hint");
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
        let tip = tooltip_with_accel("Open", crate::keymap::primary("app.open"));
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
