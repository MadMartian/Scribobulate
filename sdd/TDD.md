# Test-Driven Development Rubrics

| # | Functional area | Rubrics |
|---|-----------------|---------|
| 1 | Opening & displaying documents | 1.1 – 1.12 |
| 2 | Rendering fidelity | 2.1 – 2.27 |
| 3 | Live reload (external edits) | 3.1 – 3.7 |
| 4 | Editing & saving | 4.1 – 4.15 |
| 5 | Reconciliation (conflict handling) | 5.1 – 5.8 |
| 6 | Resource footprint (viability gate) | 6.1 – 6.15 |
| 7 | Window & layout | 7.0b – 7.34 |
| 8 | Single-instance lifecycle | 8.1 – 8.24 |
| 9 | Menu bar, toolbar, and actions | 9.1 – 9.51 |
| 10 | Markdown formatting commands | 10.1 – 10.32 |
| 11 | Find & replace | 11.1 – 11.28 |
| 12 | Document outline | 12.1 – 12.30 |
| 13 | Preview zoom | 13.1 – 13.12 |
| 14 | Show Unsafe Images | 14.1 – 14.15 |
| 15 | Tabbed documents | 15.1 – 15.24 |
| 16 | Keyboard-shortcuts help & status surfaces | 16.1 – 16.19 |
| 17 | Annotation & review (CriticMarkup) | 17.1 – 17.83 |
| 18 | Preview reading themes | 18.1 – 18.66 |
| 19 | Local document-link navigation | 19.1 – 19.13 |
| 20 | Annotations viewer | 20.1 – 20.25 |
| 21 | Crash forensics | 21.1 – 21.16 |
| 22 | Crash recovery (swap files) | 22.1 – 22.21 |
| 23 | Back / Forward navigation history | 23.1 – 23.16 |
| 24 | Renaming an open document | 24.1 – 24.14 |
| 25 | Exporting a document | 25.1 – 25.36 |
| 26 | Self-contained macOS bundle | 26.1 – 26.12 |
| 27 | Animated images | 27.1 – 27.10 |
| 28 | Keymaps | 28.1 – 28.6 |
| 29 | Formatted content on the clipboard | 29.1 – 29.12 |
| 30 | Importing a document | 30.1 – 30.10 |
| 31 | Spell checking | 31.1 – 31.24 |
| 32 | Updates, installing and removing | 32.1 – 32.34 |
| 33 | Sessions | 33.1 – 33.41 |

---

## 1. Opening & displaying documents

### 1.1 Open from command line
- **Given** a path to an existing `.md` file passed as a launch argument
- **When** the application starts
- **Then** the file's rendered content is displayed in the preview pane

### 1.2 Open through the interface always lands in the current window
- **Given** the application is already running, with a window focused
- **When** the user opens a Markdown file via File ▸ Open (the file chooser)
- **Then** the file lands as a tab of THAT window — reusing a blank/untouched tab if one exists (1.5), otherwise added as a genuinely new tab — never spawning a separate window merely because no tab happened to be blank
- **And** this differs from a CLI/D-Bus batch launch's narrower rule (1.6/15.15): File ▸ Open is always invoked from a specific window the user is already working in, so it always targets that window, while a batch launch has no such window in mind and falls back to a brand-new one when nothing blank is available to reuse
- **And** the chooser accepts **several files at once**: the whole selection lands in that same window as one batch — the first as the visible tab (reusing the blank one if there is one), the rest as background tabs rendered by the deferred mechanism of 1.7 — so a multi-selection differs from a single one only in how many tabs it produces, never in which window they land in
- **And** a selection that is already open is focused rather than duplicated (8.2/15.16), per file, so a selection mixing open and unopened files opens only the ones that are not open yet

### 1.3 Open a path that does not exist
- **Given** a launch argument pointing to a file that does not exist
- **When** the application starts
- **Then** the user is shown an empty editable document targeting that path (creatable on save), not an error crash

### 1.4 Open a very large document
- **Given** a Markdown file of several megabytes
- **When** it is opened
- **Then** the document renders and the window stays responsive (no indefinite freeze)

### 1.4c Document file access never freezes the window
- **Given** a document on a slow or unresponsive filesystem (a stalled network share, a spun-down drive, a synced folder)
- **When** it is opened, saved, reloaded, or re-read because it changed on disk
- **Then** the window keeps redrawing and responding to input for the whole time the filesystem takes to answer — the operation completes, fails or is refused when the answer arrives, and nothing is lost by waiting
- **And** this holds for a session restore of many documents too: the windows already on screen stay live while the remaining tabs' files are read

### 1.4d A document read the application is still waiting on cannot delay a crash-recovery snapshot
- **Given** several open documents whose files are being read at once — a checkout or a sync rewriting a whole tree — on a filesystem that is slow to answer
- **When** a crash-recovery snapshot of an unsaved document falls due
- **Then** it is written promptly rather than queued behind the document reads: the application's own file access never occupies enough of the shared I/O capacity to delay the mechanism that protects unsaved work

### 1.4e A document operation that takes a moment says so
- **Given** an Open, Save, Save As or Reload whose filesystem is slow to answer
- **When** the operation has been outstanding for about half a second
- **Then** the status bar reports it ("Saving…", "Reloading…", "Opening…") and stops reporting it the moment the operation ends, however it ends
- **And** an operation that completes faster than that shows **nothing at all** — the indicator must never blink on an ordinary local-disk save, or it becomes noise and stops being read
- **And** the live-reload watcher's own unprompted re-reads are silent: only an operation the user asked for reports progress

### 1.4a Refuse a path that is not a document
- **Given** a launch argument or an Open selection naming a path that is not a regular file (a FIFO, socket or device) or a regular file larger than the load limit
- **When** the application tries to open it
- **Then** the path is refused before it is read, the tab shows a refusal notice naming the reason, and the tab carries no backing path — so a later save cannot write the notice over the user's file
- **And** a path that merely does not exist is unaffected, still opening as an empty creatable document (1.3)
- **And** on Windows, a filename Windows treats as a device is refused the same way, from its name alone, before anything opens it. Which names those are is asked of Windows, because it depends on the release: on Windows 10 they are `NUL`, `CON`, `PRN`, `AUX`, `COM1`–`COM9`, `LPT1`–`LPT9`, their superscript forms `COM¹`–`COM³` and `LPT¹`–`LPT³`, `CONIN$` and `CONOUT$`, under any extension, in any letter case, and with trailing dots or spaces (`nul.md`, `Nul.Md.`, `nul .md`); a release that treats such a name with an extension as an ordinary file (reportedly Windows 11) opens, saves and exports it like any other file. Where Windows cannot be asked, the Windows 10 list decides. The notice says it is a Windows device name, not a file. Opening one reaches the device: `nul.md` read as an empty document with a backing path. A Save As to such a name is refused with the same reason ("Could not save the file"), and the document stays untitled. On Linux and macOS these are ordinary names
- **And** a regular file within the limit whose bytes contain a NUL (a zero byte) is refused the same way once it has been read — the notice says it holds a NUL and is binary data rather than text, and the tab carries no backing path — because the editor cannot hold a NUL, and a document the editor could not take must never be one a save can write back: admitted, it opened an empty editor against the file's full text, a tab already marked unsaved, and a Save with nothing typed replaced the file with nothing. This holds for every route a document is read by: Open in any form, session restore, link navigation and crash recovery
- **And** a file whose bytes are not UTF-8 at all is likewise not opened as text: the tab shows a notice that it could not be opened, again with no backing path

### 1.4b Survive a pathologically structured document
- **Given** a small Markdown file whose structure is nested far past anything a person would write (e.g. thousands of nested blockquotes)
- **When** it is opened
- **Then** the document opens and the application stays alive — no crash and no freeze — with copy-as-Markdown remaining correct over the whole document even where it is no longer character-precise inside the over-nested construct

### 1.5 Opening a file from a blank window reuses its blank tab
- **Given** a window containing a blank/untouched tab (from File ▸ New Document, View ▸ New Window, or a no-argument launch) that the user has not edited
- **When** the user opens a Markdown file from that window
- **Then** the file loads into that blank tab in place, considering every tab in the window — not only the one currently active — so no extra empty tab or window is left behind

### 1.6 Reuse never discards unsaved work (CLI/D-Bus batch launch only)
- **Given** no tab in the active window qualifies as blank/untouched (every tab has unsaved edits)
- **When** a CLI or D-Bus batch launch (a second `scribobulate <file>` invocation, or an `open` forward to the running instance) has no reusable blank tab to target
- **Then** the file(s) open in a brand-new window, and every existing window and tab with unsaved edits is left completely untouched
- **And** this rubric does NOT apply to interactive File ▸ Open — see 1.2, whose own "And" clause is the authoritative statement of File ▸ Open's contract: it always lands in the window the user invoked it from (reusing a blank tab if one exists, else adding a genuinely new tab), regardless of whether every existing tab is dirty. A batch launch has no "window the user is already working in" to target, which is why it falls back to a new window instead.

### 1.7 Opening or restoring many documents does not freeze the UI
- **Given** a large batch of Markdown files opened at once (a CLI/D-Bus batch launch, or a File ▸ Open multi-selection) **or** a saved session with many tabs being restored at startup
- **When** the application loads them
- **Then** the first (visible) document renders and the window becomes interactive promptly, while the remaining documents' tabs load in the background — the UI never freezes rendering every document up front
- **And** both bulk-load paths (open and restore) share one deferred-rendering mechanism: a background tab's preview is built either by the pre-render pump (one tab per timer tick, so input and paint interleave) or on the tab's first activation, whichever comes first — a tab restored in a non-default view mode / split arrangement replays that layout when it is first activated (7.2)
- *(File reads themselves stay synchronous; it is the per-document rendering, not the I/O, that is deferred.)*

### 1.8 A still-loading background tab shows a loading spinner
- **Given** one or more tabs added in the background by a bulk open/restore whose previews have not yet been rendered
- **When** the tab strip is shown
- **Then** each not-yet-rendered tab displays a small loading spinner beside its title, which clears the moment that tab's preview is built (by the pre-render pump or on first activation), so the user can see which tabs are still pending
- **And** a tab the pre-render pump does not warm (one restored in Edit or Split mode, which renders only on first activation) stops spinning once the pump reaches it, so no spinner runs indefinitely in an idle window

### 1.9 A document that begins with a UTF-8 byte-order mark
- **Given** a Markdown file whose bytes begin `EF BB BF` — the encoding Windows tooling emits by default (PowerShell's `Set-Content -Encoding utf8`, and Notepad for years), so an ordinary authoring path rather than a curiosity
- **When** it is opened
- **Then** it renders exactly as the byte-identical file without the mark: a leading `# Heading` is a heading and appears in the outline, rather than the mark being carried into the first token and the whole first line rendering literally
- **And** only the document's *first* character is treated this way — a `U+FEFF` anywhere else is ordinary content and is preserved
- **And** the mark's removal is invisible to every comparison the application makes about that file: saving it does not raise a spurious "changed on disk" prompt, and its crash-recovery snapshot does not report a spurious stale baseline
- **And** the file on disk is untouched until the user saves it; an explicit save then writes the buffer, so the mark is not restored — the application holds no per-document encoding state and its own writes are BOM-less UTF-8

### 1.10 A document containing lone carriage returns
- **Given** text whose lines are separated by a bare `\r` with no `\n` — the classic Mac OS convention, which a keyboard/mouse sharing tool's clipboard bridge still converts to when the receiving machine is a Mac, and which macOS itself abandoned in 2001
- **When** it arrives by ANY route — a file being opened, reloaded, restored from a session or recovered from a crash snapshot, or text pasted, dropped or middle-click-pasted into the editor
- **Then** it renders exactly as the same document written with `\n`: headings are headings, blank lines separate blocks, and lists are lists — rather than the whole document collapsing into a single heading in the preview and a single entry in the outline while the editor pane beside it shows the lines laid out correctly
- **And** that split between the two panes is the defining symptom, because GTK treats a bare `\r` as a line separator and the Markdown parser does not
- **And** the repair is invisible to every comparison the application makes about the file: opening one does not mark it modified, saving it does not raise a spurious "changed on disk" prompt, and its crash-recovery snapshot does not report a spurious stale baseline
- **And** the file on disk is untouched until the user saves it; an explicit save then writes the buffer, so the document gains the line endings the rest of the platform uses
- **And** `\r\n` is **not** affected — a Windows-authored document parses correctly as it is, and this application does not rewrite it (the separate question of whether a save should preserve CRLF is deliberately left where it already sits, `tests/MANUAL-TEST.md` §4.2)
- **And** an **undo never puts a lone `\r` back**. On every document reachable in normal use this costs nothing to observe — undo restores exactly the bytes the delete removed, `\r\n` pairs included — because no buffer holds a lone `\r` in the first place. Where the two would differ, the rule wins: a buffer that somehow held one has it repaired on the replay rather than restored verbatim, since byte-exact undo of a sequence no buffer may legally contain is worth less than the rule every derived surface depends on

### 1.11 What a copy puts on the clipboard
- **Given** a selection in the editor, in a document with syntax highlighting active
- **When** the reader copies or cuts it, by any route — the keybinding, the Edit menu, the context menu or the selection bubble
- **Then** what lands on the clipboard as text is **plain text**, not a rich buffer: pasting it into an application that takes text yields the Markdown source, and pasting it back into this one inserts it as a single edit (what is offered beside the text is 29.9)
- **And** a cut removes the selection and is a **single** undo step — one Ctrl+Z restores the document exactly as it was, never half of it
- **And** the same holds for the PRIMARY selection on the platforms that have one: selecting text publishes it, and clearing the selection **releases** PRIMARY rather than claiming it for an empty string, so other applications' middle-click paste is unaffected
- **And** none of this depends on rich formatting surviving an in-application paste — a Markdown document cannot represent a syntax-highlight tag, so carrying one was never meaningful

### 1.11a What a middle-click paste inserts
- **Given** a PRIMARY selection on a platform that has one, published by **any** application including this one
- **When** the reader middle-clicks in the **editor**
- **Then** the text is inserted as **plain text** at the click position, exactly once, and as a **single** undo step — one Ctrl+Z removes the whole paste
- **And** the bytes arrive unchanged: a selection containing `\r\n` inserts `\r\n`, because a rich buffer-to-buffer transfer is what used to split a paste into one edit per syntax-highlight tag and corrupt line endings across the split (ScrAP-312)
- **And** a middle-click in the **preview** does nothing — it is not an editable surface, and it must not paste, scroll or move the caret
- **And** every other text field in the application keeps the platform's own middle-click paste; this changes one view, not the process
- *(Not verified on every platform: PRIMARY middle-click is an X11 convention that Quartz and Win32 do not share, so this rubric is exercised on Linux. The unaffected memory behaviour of selecting is GTK4Rs/AP-318's, not this rubric's.)*


### 1.12 The file dialogs remember the last folder used
- **Given** the reader has picked a file in an Open, Save As or Export dialog, in this run or an earlier one
- **When** they next open any of those dialogs
- **Then** it starts in the folder of the file last picked, even when the active document lives somewhere else
- **And** when no file has been picked yet, or that folder no longer exists, it starts in the active document's folder
---

## 2. Rendering fidelity

### 2.1 Basic formatting
- **Given** a document using headings, bold, italic, ordered and unordered lists, links, and blockquotes
- **When** it is rendered
- **Then** each element appears with its corresponding visual formatting

### 2.1a Heading tiers render at five levels; h6 folds onto h5
- **Given** a document containing headings at all six Markdown levels (`#` … `######`)
- **When** it is rendered in the preview and listed in the outline
- **Then** the preview shows **five** distinct heading tiers (h1 largest through h5), each visibly larger than the next, with h5 at body size but bold
- **And** `######` (h6) renders **identically** to `#####` (h5) — no distinct sixth tier exists on any surface (the buffer registers `h1`–`h5` only and the renderer folds h6 onto the `h5` tag), and the outline applies the same fold (an h6 entry takes the h5 row style)
- *(Format ▸ Heading still offers all six for valid Markdown authoring — see 10.4 — but h6 and h5 are indistinguishable once rendered: a deliberate fold, since h4 is already body-adjacent and leaves no room for a distinct sixth tier below it.)*

### 2.20 Source line breaks follow CommonMark
- **Given** a paragraph whose source wraps across several lines separated by a **single** newline each (e.g. `Line one\nLine two\nLine three`)
- **When** it is rendered
- **Then** the lines flow as **one** line of text, each single newline (a CommonMark *soft break*) rendered as a space, and the text wraps to the width of the pane
- **And** a *hard break* — two or more trailing spaces, or a backslash, before the newline — still renders as a line break
- **And** an inline `<br>`, in any spelling HTML allows, is a hard break too, on the page, in an export and in a copy's HTML, and in a table cell as in a paragraph; the newline after the tag adds no space, a tag that ends its block adds nothing, and a copy across one yields the tag as written
- **And** in a heading a `<br>` shows as a space, and the heading's `#anchor` is the one GitHub gives it (`# Foo<br>Bar` is `#foobar`)
- **And** a blank line (two newlines) still starts a new, separated paragraph
- **And** the same holds in every inline context: inside a list item (tight or loose, at the item's content margin — see 2.4a), a blockquote, emphasis or a link, and beside inline code; a setext heading written across two lines renders on one line, and its outline label and `#anchor` read the break as a space (`#foo-bar`), as an export does
- **And** the export (HTML and PDF) and find over a collapsed disclosure body read a soft break as the same space, so a phrase across one is found and exported as the page shows it
- **And** a copy across a soft break still yields the Markdown source, newline included (2.8)
- **And** all of the above holds for a CRLF document exactly as for an LF one: a `\r\n` soft break is one space, no `\r` reaches the page, and its copy yields `\r\n`

### 2.2 Tables
- **Given** a GitHub-flavored Markdown table
- **When** it is rendered
- **Then** it appears as a laid-out table with aligned columns and even cell borders, not raw pipe text
- **And** it fits the preview pane width — wide cells wrap onto multiple lines (every cell border spans the full row height) rather than forcing a horizontal scrollbar; narrowing the window re-wraps the cells
- *(Cells are selectable, with working links — §2.9, §2.9a — but are per-cell selection islands.)*

### 2.2·a11y Text views use a screen-reader-safe wrap mode (no AT-SPI abort)
- **Given** the preview, under any GTK, with or without a screen reader (Orca/AT-SPI) reading it
- **When** AT-SPI requests the text-run attributes of the preview view or a run under the inline-code tag
- **Then** the app does **not** abort: no tag in the preview's table and not the view itself carries `WordChar` below GTK **4.7**, because GTK 4.6's AT-SPI path (`gtkatspitextbuffer.c`) casts the raw `GtkWrapMode` to `PangoWrapMode` untranslated and `WordChar`(3) is out of range → `pango_wrap_mode_to_string`'s `g_assert_not_reached()` (GTK4Rs/AP-136; the translation first appears in 4.7.0). On GTK **4.7 and later** the preview view and the CodeInline tag wrap at words and break within a word only when it cannot fit (`WordChar`)
- **And** below 4.7 the view and the inline-code tag wrap at **words** (`Word`), and which paragraphs may break inside a word is 2.2·wrap's rule. Code blocks keep character wrapping

### 2.2·wrap A word breaks only where it cannot fit
- **Given** a heading, paragraph, list item or quote in the preview, in any theme, the reader's own included, at any zoom
- **When** the pane is given a width, by opening, resizing or a sidebar
- **Then** every line ends between words if the paragraph's longest word fits the pane; if that word does not fit, the paragraph breaks inside words and stays inside the pane
- *(On GTK below 4.7 such a paragraph breaks its other words too, because GTK takes one wrap mode per paragraph; from 4.7 only the word that cannot fit is broken. "Word" is text with no Unicode line-break opportunity inside it: a slash or hyphen is one, an underscore is not. On GTK below 4.7 a paragraph is judged by its text's own measured width, rounded up by a few pixels, so a word within a few pixels of the pane's width may break. A pane narrower than the 360 px window floor, as with the outline open at the floor, can still be outrun by a word too short to have been measured. Tests: `preview::wrapchar_tests`, `preview::render`, the splice tag tests.)*

### 2.2a Table header row is visually distinguished
- **Given** a GFM table (the header row is the row above the `---` delimiter row)
- **When** it is rendered
- **Then** the header row's cells are **bold on a faint grayish, theme-aware fill** (the `cell-head` CSS class), distinguishing the header from the body rows, which are plain

### 2.2d A column's delimiter-row alignment reaches the page AND the preview
- **Given** a GFM table whose delimiter row states alignments — `|:---|---:|:---:|---|`
- **When** it is rendered in the preview and exported to PDF and HTML
- **Then** each column's cells are aligned as its delimiter stated — flush left for `:---` and for a bare `---`, flush right for `---:`, centred for `:---:` — **in all three**, and a cell that is nothing but a link is aligned the same way as a text cell
- **And** the preview and the export agree column for column: this is Document Rendering CAM row 17, and it was previously broken in the direction that rule does not look — the exports honoured the delimiter row and the preview hardcoded flush-left, so the same document read differently on screen and on the page
- **And** aligning a link-only cell **moves its text, never its box**: the cell's border still spans the full width of its column, so the table's column rules stay straight down the page (§2.2's "even cell borders"). An alignment that resizes the cell instead shrink-wraps its border to the caption and the rules step in and out row by row — the shape the first fix for this rubric shipped

### 2.2b Tab-separated tables render as tables
- **Given** a table whose cells and/or `---` delimiter row are separated by hard tabs (e.g. pasted from a spreadsheet), which GFM alone would reject as a table
- **When** it is rendered
- **Then** it appears as a real laid-out table, not a literal paragraph of pipes and em-dashes — inline hard tabs are normalised to spaces before parsing (length-preservingly, exempting leading indentation and verbatim code), so offsets/scroll-sync/copy are unaffected (ScrAP-75)
- **And** every surface derived from the document reads that same normalised text, not only the rendered page: the **outline** lists exactly the headings the page shows (a tab-padded table never becomes a phantom heading, and a hard tab inside a heading reads as a space, as on the page), the **export** produces a table, and an **annotation** made over a cell's text in the editor wraps that cell's content and never a span crossing a cell boundary

### 2.9 Links within table cells
- **Given** a table cell containing a Markdown hyperlink — **whether the link is the cell's entire content** (`[#1](https://github.com/…)`) **or sits beside other content** (`☑ [#1](…) filed`), which are the two shapes a reader cannot tell apart
- **When** it is rendered
- **Then** the link appears with the reading theme's link styling — the same colour and underline a link in body text has, whichever of the two cases it is — and hovering it shows a pointer cursor and its URL
- **And** activating it does exactly what the same link does in body text: an external URL opens in the system browser, a same-document `#fragment` scrolls to that heading, and a local document reference opens or is visibly refused — never stripped, never rendered as inert text, and never routed to a different policy because of which case it is

### 2.9a Selecting text in a table cell works the way it does in body text
- **Given** a table cell in the preview, including one whose text is, or contains, a link
- **When** the reader selects its text with the mouse
- **Then** a triple-click selects the whole cell, a double-click selects a word and dragging on from it extends the selection by whole words, and a drag selects from where it started to where the pointer is
- **And** a drag that starts inside text already selected makes a new selection; it never picks the selected text up to drag it somewhere else
- **And** a link in a cell is only its text: clicking the link follows it, clicking elsewhere in the cell does not, and a drag across the link's text selects it without following it, so its caption can be copied
- **And** clicking a link whose text is selected clears the selection without following the link, as its text cursor promises; the next click follows it
- **And** returning to a document after following a link from one of its table cells leaves that cell as the reader left it; nothing in it becomes selected

### 2.9b Selected text in a table cell always looks selected
- **Given** a table cell whose text is painted with a background of its own (inline code, a highlight, an annotation, a suggested edit)
- **When** the reader selects some or all of it, in the cell or as part of a larger selection
- **Then** the selected part shows the selection's colour, as it does in body text, and the rest of the cell keeps its own
- **And** a selection running across a whole table shows on its header row as it does on the rows below
- **And** a Find match inside the selection still shows as a match

### 2.13 Blockquote bar color adapts to the desktop theme
- **Given** a document containing a blockquote, rendered under the **System** reading theme (§18) on a light or dark desktop theme
- **When** it is displayed
- **Then** the left-bar color uses the desktop accent color — not a value hardcoded to a specific light- or dark-scheme (the quoted text itself uses the normal body-text color)

### 2.14 Code and link colors adapt to the desktop theme
- **Given** a document with fenced code blocks, inline code, and hyperlinks, rendered under the **System** reading theme (§18) on a dark desktop theme
- **When** it is displayed
- **Then** the code-block and inline-code backgrounds are subtly distinct from the view background (not a light-scheme grey slab), link text is readable against the background, and syntax-highlighted tokens are from a dark-scheme palette — none of these elements use light-theme hardcoded values

### 2.15 Theme change triggers live re-render
- **Given** a document window is open
- **When** the desktop color scheme toggles between light and dark (e.g. via system settings)
- **Then** the rendered document re-colors within the same window without requiring a manual reload, and without re-reading the file from disk

### 2.11 Blockquote left-bar indicator
- **Given** a document containing a `>` blockquote
- **When** it is rendered
- **Then** a vertical coloured bar appears on the left of the quoted text, aligned with the surrounding normal-text column, with the blockquote body indented to the right of the bar — matching the visual convention used in email clients for quoted sections

### 2.11a Multi-line blockquote body is uniformly indented
- **Given** a multi-line blockquote (several `>` source lines in one quoted paragraph) that wraps at the current viewport width
- **When** it is rendered
- **Then** **every** line of the quote — first, middle, last, and every wrapped continuation — sits at the same left inset past the accent bar, at any window width; no line collapses toward the bar (regression guard for the GtkTextView `one_style_cache` dropped-margin artifact — the tag is applied per line, content-only, GTK4Rs/AP-72)

### 2.11b A nested blockquote gets its own bar and its own indent
- **Given** a blockquote containing a further `>` level (and a third below that), including one whose inner quote is followed by more outer-level content
- **When** it is rendered, and separately exported to HTML and PDF
- **Then** **each nesting level draws its own accent bar** at its own left offset, and every level's bar is visible **simultaneously** — the outer bar runs the full height of the outer quote, past the inner region rather than stopping where the inner one begins
- **And** each level's bar **starts and ends on that level's own text** — a nested bar begins level with the first line the nested level itself contributes, never reaching up over the parent's preceding line or the blank line separating them
- **And** the quoted text steps in by exactly one level's worth per depth, on **both** sides (a blockquote sets a left *and* a right margin), with every wrapped continuation line at its own level's inset — 2.11a holds per level, not only at depth 1
- **And** the per-level indent is carried by the **depth's own tag**, exactly as `li-{depth}` carries `depth · list_step`: one quote tag per logical line, holding that line's full depth, rather than one tag per level accumulating onto each other. That keeps the quote's margin out-prioritising a code block's inside it, which is why the quote tag is registered where it is and must stay non-accumulative (GTK4Rs/AP-96, GTK4Rs/AP-96) — and a **list inside a quote** still nests correctly, because `li-{depth}` is accumulative and adds onto whichever quote depth is the line's base
- **And** the **background does not nest**: `blockquote_bg` paints ONE continuous panel over the outermost quote and every level inside it inherits that fill (operator, 2026-08-28). Depth is carried by the bars alone, so 18.29's single-panel contract is unchanged and an inner level never paints a second fill over its parent's
- **And** depth is **clamped at `MAX_QUOTE_DEPTH`** (6, mirroring `MAX_LIST_DEPTH`): past the cap a level renders at the cap's indent and bar rather than stepping further, so a pathologically nested document still opens and stays responsive (1.4b) and can never narrow the content column to nothing nor push the preview over-wide (2.2·a11y)
- **And** a **sprite-tiled** bar (18.28) tiles per level, each keeping the document-anchored phase, so the levels cannot drift against one another while scrolling
- **And** a **single-level** quote is byte-identical to before this rubric existed

### 2.11c A quote in a list item has its bar beside its own text
- **Given** a blockquote inside a list item, at any depth of either, including one list or quote between two others
- **When** it is rendered at any zoom, and separately exported to HTML and PDF
- **Then** each quote's accent bar stands one quote step left of that quote's own text, right of the bullet, number or task box of the item it is in, and never at the page's margin
- **And** where a list lies between two quotes, the outer bar stays beside the outer quote's text and the inner bar stands beside the inner quote's
- **And** a panel the theme draws behind the quote (18.29) begins at the outermost quote's bar, as does a heading's or a section's band inside that quote, and a quoted code block's card (18.62) begins at the quoted text

### 2.10 Block separation after tables
- **Given** a Markdown table followed immediately by a heading or paragraph
- **When** it is rendered
- **Then** the heading or paragraph begins on its own line, separated from the table — not on the same visual line as the table grid

### 2.3 Syntax-highlighted code
- **Given** a fenced code block annotated with a language (e.g. ```` ```rust ````)
- **When** it is rendered
- **Then** the code appears in a monospace block with language-appropriate syntax highlighting

### 2.3a Code-block card stays within its own lines
- **Given** a fenced code block immediately followed by text with no blank line between them — e.g. a hard-broken loose continuation paragraph wedged under a code block inside a nested list item
- **When** it is rendered
- **Then** the code block's coloured card wraps only its own lines (its uniform inner padding above and below the code) and does **not** paint over the following line's text — the abutting paragraph reads on its own clear line below the card (regression guard for the self-drawn decoration re-adding the tag-supplied line padding, GTK4Rs/AP-127)

### 2.3b A code block offers a one-gesture copy button
- **Given** a rendered fenced (or indented) code block
- **When** the pointer rests anywhere over the block
- **Then** a small copy button is revealed in the block's top-right corner, inside the card and clear of the code's right edge; it takes an accent border and the pointer cursor when the pointer is on the button itself, and it disappears again when the pointer leaves the block
- **And** that cursor is correct on the **first** pointer movement that reaches the button — arriving in a single motion from outside the block, with no further movement, shows the pointer cursor, not the text cursor it would show if the answer were computed before the button existed
- **And when** the button is clicked
- **Then** the clipboard holds **exactly that block's code** — every line of it, including any scrolled off screen, with **no** ```` ``` ```` fences, no container `> `/indent markers, and no trailing blank line (deliberately *not* 2.8h's selection→source mapping: a selection is mapped back to Markdown, whereas this answers "give me the code")
- **And** the button shows a checkmark in place of the copy glyph for about a second, then returns to the copy glyph, leaving no selection and no caret movement behind
- **And** this holds at **top level and inside every container** — a list item, a blockquote, a nested list — and for a **one-line** block, whose card is too short for the button's full corner inset (the button centres in what there is rather than vanishing)
- **And** in a block **taller than the pane** the button rides the top of the visible portion, so a long block is copyable without scrolling back to its first line
- **And** the reveal follows the **document**, not only the pointer: with the pointer resting still and the content scrolled underneath it, the block that is now under the pointer shows the button and the block that has moved away loses it — the reader who scrolls a long block and reaches for the button finds it there, without having to move the mouse first
- **And** it survives **zoom** at every level (it is sized from one text row plus the block's own inner padding, both already zoom-scaled) and every installed **reading theme** (drawn in the theme's own page ink on the theme's code-block fill — no literal colour)

### 2.4 Task lists
- **Given** a list using `- [ ]` and `- [x]` items
- **When** it is rendered
- **Then** each item shows a checkbox reflecting its checked state, drawn in the left gutter, and the checkbox is the item's **sole** marker — no bullet or number is drawn before it (the renderer skips the list marker for a task item), at every nesting depth
- **And** clicking anywhere on the drawn checkbox — including its left edge — toggles the source `[ ]`↔`[x]`: the tab goes dirty, one Ctrl+Z reverts the toggle, and the preview re-renders (the checkbox is interactive, not an inert widget), in preview-only and split modes alike
- **And** copy is unaffected: a selection that takes in a task item's marker reconstructs its `- [ ]` / `- [x]` source, box included, in a tight list and a loose one alike

### 2.4a List content margin and inter-item spacing (drawn gutter)
- **Given** a bulleted, ordered, **or** task list whose items span more than one visual line — a long item that soft-wraps, or an item written across several source lines — at any nesting depth
- **When** it is rendered
- **Then** the marker sits alone in a left **gutter** (drawn, not buffer text) and **every** line of the item's text — the first line, every soft wrap, and every hard-broken source line — left-justifies to the item's uniform content margin, never re-outdenting to the marker column or left of it (every content line carries the same `left_margin` with `indent=0`, so no line can outdent — GTK4Rs/AP-95)
- **And** a **loose** item — paragraphs separated by a blank line — renders its later paragraphs at that same content margin too, not outdented (fixed by the uniform margin; the former per-line-style-cache outdent is gone)
- **And** a gap separates adjacent items (spacing appears **between** items, not within an item — the item's first line opens the gap above, whatever the item before it ends with, a closed disclosure included), applied identically to bulleted, ordered, and task lists
- **And** an item inside a **container** — a blockquote, or an enclosing list item — indents relative to *that container's* content margin, **marker included**: a quoted list sits wholly inside the quote, the innermost one where quotes nest (never crossing to or left of the quote's accent bar, and never lopsided — indented on one side only), and each nesting level steps in by exactly one level's worth from the level above it, no more (POLICY Document Rendering CAM row 2; GTK4Rs/AP-96)
- **And** the **marker itself** (bullet dot, ordered number, or task checkbox) stays **top-aligned on the item's first visual line** — level with the first line of the item's text — no matter how many lines the item wraps to, and never drifts toward the vertical middle of a multi-line item; a single-line item is unaffected (GTK4Rs/AP-145)
- **And** whatever script, font or size that first line is written in, a number stands on its baseline and a bullet or a task box is level with a capital letter on it

### 2.4b Empty list items draw no marker
- **Given** a list item with **no content** after its marker — an empty bullet (`- `), an empty number (`1. `), or an empty task (`- [ ]` on its own line)
- **When** it is rendered
- **Then** the gutter draws **nothing** for that item — no bullet dot, no number, and **no checkbox** — because a marker renders only when the item has text/content; a content-less checkbox is not a special case (the renderer records no gutter marker for an item that produced no buffer content)
- **And** empty items interleaved with content items suppress only themselves: the content items keep their markers, kinds, and order (an ordered list's counter still advances across a skipped empty item), and copy of the empty item's source (`- [ ]`) is unaffected

### 2.4c A numbered list counts from its own first number
- **Given** a numbered list whose first item is written with any number, not only 1
- **When** it is rendered or exported
- **Then** the first item shows that number and each later item shows one more than the item before it, whatever number the source gives the later items (as CommonMark counts)
- **And** each list counts by itself: a list nested in an item neither takes nor changes the outer list's count

### 2.4d A number too wide for the gutter is drawn smaller
- **Given** a numbered list whose number is too wide for the space left of the item's text
- **When** it is rendered
- **Then** the number is shown whole, at a smaller size on the same baseline: it is not cut by the pane's edge, does not cross the bar of a quote around the list, and does not move the item's text
- **And** a number that fits is drawn at the size of the item's text

### 2.4e A number keeps the mark written after it
- **Given** a numbered list written with either of the two marks Markdown allows after a number, `1.` or `1)`
- **When** it is rendered in the preview
- **Then** each number is followed by the mark the author wrote (an exported page numbers its lists `1.` throughout: HTML has no way to state the other)

### 2.4f A marker stands on the first line of whatever its item begins with
- **Given** a list item that begins with something other than plain text: a quote, a code block, a heading, a list of its own, a table, a picture or a collapsible section, at any depth
- **When** it is rendered or exported
- **Then** the item's bullet, number or task box stands level with the first line of that content, never alone on a line above it; an item that begins with a list shows both markers on that line
- **And** beside a heading it stands on the heading's baseline
- **And** on a collapsible section's line the marker, the arrow and the caption are level with one another, whatever the theme draws the arrow as and at every zoom, and in a section outside a list the arrow and the caption are; a press anywhere on the arrow folds or unfolds the section
- **And** two such items in a row keep the space between items clear, so two quotes that begin two items are two quotes and not one
- **And** a heading that begins an item is exported to PDF as a heading, and a picture as the picture

### 2.4g An exported web page gives a wide number the room it needs
- **Given** a numbered list whose widest number has three digits or more
- **When** it is exported to HTML and opened in a browser
- **Then** every number is shown whole at the size of the item's text, clear of the bar of a quote around the list and of the page's edge, however many digits it has; the list's text begins further right to make that room
- **And** a list whose numbers have one or two digits, a list of bullets or tasks, and a list under a theme that draws its own marker in place of numbers begin where they do without this

### 2.5 Inline images
- **Given** a document referencing an image by a path relative to the document's folder (e.g. `![](logo.png)` or `![](img/logo.png)`)
- **When** it is rendered with "Show Unsafe Images" off (the default)
- **Then** the image is displayed inline at its location — the path is resolved against the **document's directory**, not the process working directory
- **And** an image whose path resolves *outside* the document's directory (an absolute path elsewhere, a `..` traversal, or a symlink under the folder that points outside) is **blocked**: a broken-image placeholder icon (`image-missing`) is shown in its place — see 2.7 and §14
- **And** when the image renders, its alt text is **not** also shown (the picture stands in for it); when the image **cannot** be shown — blocked by policy, unresolvable path, or a file/URL that fails to decode — a broken-image placeholder icon is shown in its place (never a silent fallback to bare alt text), with the reason in its tooltip (see §14.9)
- **And** *nothing* the alt text is made of is shown, in either case and in every container context: an alt is inline Markdown, so besides plain words it may hold an inline-code span (`` ![see `--flag` here](x.png) ``), a link, another image, or a raw-HTML `<img>` — and none of them renders, is clickable, is resolved, or is fetched. The picture (or its placeholder) is the whole of what the alt becomes
- **And** a **destination is a URL, not a raw path**: `![](A%20file.svg)` displays the file named `A file.svg`, as it does on GitHub — and the app's own **Insert Image / Insert Link ▸ Browse** writes that encoded form — for a saved document and an untitled one alike (the relative-vs-absolute choice and the encoding are independent), so a file chosen from the picker is one the app can read back. A raw space (`![](A file.svg)`) is **not** an image in Markdown and is deliberately not made into one: it renders as literal text, which is what the reader's own Markdown says
- **And** a contained local image whose **path contains a colon** — a colon in the filename (`assets/notes:v2.png`), or a Windows drive letter (`C:\pics\x.png`) — still renders: the colon is **not** mistaken for a URL scheme and the reference wrongly refused (a genuine `file://`/`smb://` scheme is still blocked; GEP-46)
*(The "raw space stays literal" half is a deliberate decision, not an unimplemented case: making it render means rewriting the buffer before parsing, and that pre-pass is contractually length-preserving — `%20` adds two bytes per space and would drift scroll-sync, copy offsets and annotation spans (ScrAP-75).)*

### 2.21 Wide images fit the preview pane
- **Given** a document with an image wider than the current preview viewport (a narrow window or a split pane)
- **When** it is rendered
- **Then** the image is scaled down to fit the pane width (aspect ratio preserved) and renders fully — it does **not** blank out or force a horizontal scrollbar
- **And** the image re-fits when the pane width changes (window resize, split toggle)
- **And** an image narrower than the pane keeps its natural size, left-aligned — it is **not** stretched to fill the column
- **And** this fit is decided **at 100% zoom**, and is then scaled by the zoom level (13.11) — so above 100% an image that had been fitted to the pane grows past it and the preview offers a horizontal scrollbar for it. Everything above describes the default view, which is where the no-scrollbar guarantee holds; a reader who has deliberately zoomed in has asked for the larger image and gets the scrollbar with it

### 2.21b An `<img>`'s declared width and height size it in the preview
- **Given** a raw-HTML `<img>` with a `width` and/or `height` attribute, as a bare tag or as a `<picture>`'s fallback
- **When** it is rendered
- **Then** the image is drawn that many CSS pixels wide and/or tall, scaled by the zoom level like every pixel metric (13.11); when only one is given the other follows the image's own aspect ratio, and when both are given both are taken as written
- **And** the declared size is still clamped to the pane's width under 2.21 (aspect preserved), so `width="5000"` fits the pane rather than forcing a scrollbar at 100% zoom
- **And** a value that is not a positive whole number of pixels (`100` or `100px`) — a percentage, `auto`, `0`, a negative, another unit — is ignored, and the image keeps its natural size on that axis
- **And** a Markdown `![alt](src)` image, which carries no such attribute, is unchanged
- **And** an HTML or PDF export carries the same declared size (at zoom 1.0), read by the same parse: the HTML `<img>` is written at that width or height with the other following its aspect, and the PDF draws it at that many CSS pixels converted to points, each still clamped to the column (HTML `max-width: 100%`, PDF page width)
- **Rationale** an author who writes `width="100"` is almost always shrinking a large logo or badge to a sensible size, and a viewer that draws it at the pane's width reads as ignoring the author. The attribute only scales an image that was already admitted and decoded, so it adds no decode or memory cost

### 2.23 Rich image embeds — raw-HTML `<picture>` and `<img>`
- **Given** a document with a raw-HTML `<picture>` element (ordered `<source srcset=…>` candidates followed by an `<img src=…>` fallback), or a bare `<img src=…>` element
- **When** it is rendered
- **Then** a `<picture>` shows as a **single** inline image — the first candidate the app can actually decode (its `<source>`s in order, then the `<img>` fallback) — using the same display machinery as a Markdown image (fits the pane per 2.21, selectable/tinted per 2.18, broken-image placeholder per 2.5); the raw HTML fragments are **not** shown as literal text. This holds whether the `<picture>` is written across multiple lines or on a single line
- **And** the fallback grouping is established **only** by an enclosing `<picture>`: a `<source>` and an `<img>` (or several `<img>`s) that are **not** wrapped in a `<picture>` render as **independent** images — an ungrouped `<source>` never suppresses a sibling `<img>`
- **And** each candidate `src` is subject to the **same** "Show Unsafe Images" / document-containment gate as a Markdown image (2.5, 2.7, §14): a remote, escaping, or other-scheme `src` is blocked, and an `onerror`/script attribute is never executed
- **And** a candidate whose image format the system has no decoder for (e.g. AVIF with no AVIF loader installed) is skipped in favour of the next candidate in its `<picture>`; when a format's decoder **is** installed, that candidate renders; if nothing in the group can be decoded, the broken-image placeholder is shown (with the `<img>` fallback's `src` in its tooltip). WebP, GIF and PNG always decode (2.23a)
- **And** raw HTML outside the rendered allowlist — `<picture>`/`<source>`/`<img>` plus `<details>`/`<summary>` (2.26) and an inline `<br>` (2.20) — (e.g. `<script>`, `<iframe>`, `<div>`) continues to be dropped entirely — neither rendered nor shown as literal text (sanitize-by-omission is unchanged)
- **And** an animated WebP, GIF or APNG plays, per §27

### 2.23a A WebP, GIF, PNG or BMP shows on every platform
- **Given** a document with a WebP (lossy, lossless or transparent), a GIF or a PNG — still or animated — or a BMP
- **When** it is rendered on Linux, macOS or Windows
- **Then** it shows with the same pixels on all three, with its transparency kept, whether or not the system has an image loader for that format
- **And** the format is recognised from the file's contents, so a WebP saved with a `.png` name still shows
- **And** the same holds for remote images and theme sprites, and for PDF export, which uses the first frame (⚠ the remote limb is UNVERIFIED — no driven harness on any seat has had outbound network; every other limb is measured, PDF export by decompressing the embedded streams)

### 2.23l A BMP in any ordinary layout shows with its colours
- **Given** a document with a BMP of any colour depth, with or without a palette or run-length compression, stored either way up, under an old or a new header
- **When** it is rendered or exported to PDF
- **Then** it shows as a still picture with its colours
- **And** one that declares transparency and marks every pixel fully transparent shows opaque

### 2.23b A damaged, hostile or oversized image never crashes or hangs the app
- **Given** an image that is cut off, malformed, crafted to crash a decoder, claims a size beyond the pixel limit, is bigger than the file size limit, or is not a regular file (such as a named pipe)
- **When** it is rendered
- **Then** the broken-image placeholder shows (or the next `<picture>` candidate), and the window stays responsive
- **And** an animation whose leading frames decode and whose remainder is cut off plays the frames it has and stays on the last one, rather than giving way to the placeholder — the reader sees the content that exists
- **And** an image over the pixel limit is refused before any memory is set aside for its pixels
- **And** the file size limit can be changed in the configuration file

### 2.23c An SVG that may use XInclude is refused, and the reader is told why, wherever the decoder in use is not known to be fixed
- **Given** a document referencing an SVG that uses XInclude — local or remote, plain or gzip-compressed, in any text encoding, with the XInclude namespace under any prefix or hidden behind character references, entities, or an SVG embedded inside it — on any platform where the SVG decoder this run actually loaded is not known to be a release with the published XInclude memory-corruption flaw fixed (an older release, or one whose version cannot be established)
- **When** it is rendered, used as a theme sprite, or exported to PDF
- **Then** the SVG is never handed to the image decoder: the broken-image placeholder shows in its place, as for any image that cannot be shown (2.23b), and its tooltip says it was blocked because SVGs that may use XInclude are refused while the decoder has a security flaw
- **And** the status bar of the window holding that document says so once, naming the image — or counting them when several are refused together — rather than once per image or once per re-render; the notice follows the document, never simply the window in front
- **And** when that document is not the one in front of its window, the notice names the document too (e.g. "xinclude.md: Blocked 5 images: …"); when several documents in one window refuse images at the same time (e.g. a session restore) they share one notice that counts them (e.g. "Blocked 7 images in 2 documents: …"); and a document closed before its notice is shown gets none
- **And** a refused theme sprite, which no document shows, is reported in the window in front as the theme's (e.g. "Blocked theme image rule.svg: …"), once per image content however often the theme is reloaded, and in the same notice as that window's document images when both are refused at once (e.g. "Blocked image a.svg and theme image rule.png: …", or, when that document is not in front, "Blocked image a.svg in doc.md and theme image rule.png: …", the document named beside its own images so the theme's is not attributed to it), never as two notices, one hiding the other; a PDF export only logs its refusals, since the exported document's preview has already reported them
- **And** the refusal errs towards refusing: an SVG that only *might* reach XInclude (one that declares entities, uses an encoding the check cannot read, or embeds a `data:` URI whose payload does not decode) is refused too, while an ordinary SVG — including one embedding raster images, or one whose text merely says "data:" (e.g. "Source data: World Bank") — still shows, whether or not a comma comes later in the file
- **And** where the SVG decoder this run loaded is a fixed release (at or above the floor in `packaging/librsvg-floor`, read from the decoder actually in use, never from one merely installed), nothing is refused on this account and an SVG that uses XInclude renders as the decoder renders it, with no placeholder and no notice; whether the screen is on is decided once per run and logged
- **And** on macOS that proof is the app bundle's: run from the bundle, which carries a fixed decoder, nothing is refused as long as the bundle's decoder is the one actually in use; if the bundle cannot make it so (its loader list could not be installed, or names any other SVG decoder), it refuses; the same binary run from outside the bundle (from the build directory, say) refuses

### 2.23k A Windows install carries an SVG decoder without the published XInclude flaw
- **Given** a Windows installer produced by the build pipeline
- **When** it is installed and opens an SVG
- **Then** the SVG decoder doing the work is a release in which the XInclude flaw is fixed, at or above `packaging/librsvg-floor`, and the pipeline refuses to produce an installer whose staged decoder is below it, or whose version it cannot read

### 2.23d The XInclude screen is judged by the decoder it protects (Linux, Windows, and macOS outside the app bundle)
- **Given** an SVG that the platform's own image decoder would act on an XInclude in, however its content is layered — character references, percent or base64 `data:` URIs in any header spelling, CSS escapes, compression, a non-UTF-8 text encoding, nesting, and any combination of these
- **When** the screen of 2.23c inspects it
- **Then** it is refused before the decoder sees it

### 2.23e The XInclude differential test judges the screen by the decoder, never by a model of it
- **Given** a generated or mutated SVG that the screen lets through
- **When** the test asks whether the screen was right
- **Then** the answer comes from the decoder the platform actually loads, by whether the include's fallback was drawn, and a failure names that decoder's version and shows the smallest input that leaks

### 2.23f The XInclude differential test cannot trigger the flaw it guards against
- **Given** a runtime whose decoder still has the use-after-free
- **When** the test runs on it
- **Then** no input reaches the decoder unless nothing it decodes to holds a DOCTYPE or an entity declaration, checked on what each input decodes to under every layer, not on the bytes the generator wrote — so the run is safe on every platform's pipeline

### 2.23g The differential test's oracle is proven able to see an include before it is trusted
- **Given** any run, pipeline or long
- **When** it starts, before any generated input
- **Then** a control SVG whose include the decoder acts on is decoded with no screen and must show its marker, and the same SVG with its include in another namespace must not; if either fails, the run fails and names the decoder's version, rather than reporting every generated input as safe

### 2.23h A pipeline run of the differential test is reproducible and bounded; a long run is on demand
- **Given** a pipeline run on any platform
- **When** the test runs
- **Then** it covers the same generated inputs as every other pipeline run and finishes within its bound, while a developer can ask for a longer run over fresh inputs without changing code (POLICY § Unit tests)

### 2.23i What the XInclude screen costs honest SVGs is reported
- **Given** a long run, and a sample of the inputs the screen refused
- **When** the decoder judges that sample
- **Then** the run reports how many of them the decoder would not have acted on, and that count is not a failure

### 2.23j An SVG saved as UTF-16 or compressed as `.svgz` shows like any other SVG
- **Given** a document referencing an SVG that is UTF-16 text (with a byte-order mark, or an XML declaration) or gzip-compressed (`.svgz`), and that the XInclude screen of 2.23c does not refuse
- **When** it is rendered, used as a theme sprite, or exported to PDF, on Linux, macOS or Windows
- **Then** it shows exactly as the same picture saved as plain UTF-8 does: at its declared size, and re-rendered sharp at a zoomed size (13.11)
- **And** its declared size is held to the same pixel limit as any image (2.23b), and a compressed one is refused if it expands past the image size limit or holds another compressed layer, without expanding it further

### 2.25 A Markdown construct the renderer cannot render is visible, never silently dropped
- **Given** a document containing constructs from parser extensions this build does not handle — math (`$E=mc^2$`, `$$…$$`), footnotes (`[^1]` and its definition), a definition list, and a wikilink
- **When** it is rendered, and when it is exported
- **Then** each appears as its own **literal source text** — the reader sees what they wrote, unstyled — and nothing vanishes
- **And** the parser is asked for **only** the extensions the renderer has handlers for, so those constructs never become parser events at all
- **And** the three event dispatchers match the parser's `Event`, `Tag` and `TagEnd` vocabularies **exhaustively**: a parser upgrade that adds a construct fails to compile rather than rendering it as nothing
- **Rationale** the failure mode this pins is *silence*: an enabled-but-unhandled extension is dropped, not degraded, so `$E=mc^2$` rendered empty and `[^1]` vanished with every gate green (ScrAP-78)

### 2.26 Disclosure blocks render as a collapsed summary
- **Given** a document containing a raw-HTML `<details>` element with a `<summary>`
- **When** it is rendered
- **Then** the summary shows as a single line carrying a disclosure indicator, its body is **not** shown, and none of the raw HTML appears as literal text
- **And** the collapsed line shows a short **preview of the body's opening text ending in an ellipsis**, in a dimmed secondary colour taken from the active reading theme — so a collapsed block still hints at what it contains rather than hiding it entirely. The ellipsis takes the place of a full stop or space it would follow, so the two never read as four dots
- **And** the preview never alters the document's copyable source: copying the collapsed block yields its Markdown, with no preview text or ellipsis introduced

### 2.26a Activating a summary toggles its body
- **Given** a rendered collapsed disclosure block
- **When** the user activates its summary
- **Then** the body appears beneath the summary, whose label stays and whose dimmed preview of the body goes, the disclosure indicator reflects the open state, and activating it again hides the body
- **And** the whole **summary line** is the click target — the label, and the empty space to the right of it — not merely the indicator, which stays small because it reads as an indicator set in prose rather than as a button dropped into a paragraph
- **And** a click on the indicator itself toggles exactly **once**, and drag-selecting the summary's own text does not toggle at all
- **And** the pointer shows the **hand cursor** across that whole line, not the I-beam it would show over ordinary prose — an affordance that works while looking inert is one a reader never tries

### 2.26b A disclosure marked `open` renders expanded
- **Given** a `<details open>` element
- **When** it is rendered
- **Then** its body is visible without any user action, and it can still be collapsed like any other disclosure

### 2.26c Markdown inside a disclosure body renders as Markdown
- **Given** a disclosure whose body contains fenced code, lists, emphasis, inline code, links, blockquotes, tables or images
- **When** the body is shown
- **Then** each construct renders exactly as the same construct renders at top level — the body is ordinary document content, not literal text and not a reduced subset
- **And** a disclosure nested **inside** a container — a blockquote or a list item — renders and toggles there exactly as it does at top level
- **And** after the block is collapsed and expanded again its body is decorated exactly as a full render decorates it — an annotation's highlight over a claim in the body included, not only the claim's text

### 2.26d A malformed disclosure degrades predictably
- **Given** a `<details>` with no `<summary>`, or whose body is not separated by the blank lines CommonMark requires, or which is never closed
- **When** it is rendered
- **Then** a missing `<summary>` shows the label "Details"; a body without blank lines renders as **literal text** rather than parsed Markdown (matching CommonMark and GitHub — this is correct, not a defect); and an unclosed `<details>` does not swallow the remainder of the document
- **And** that literal text is the block's **body**, so it folds with the block: a closed unspaced disclosure hides it and an `open` one shows it, exactly as a spaced body behaves. Emitted outside the block instead, a collapsed disclosure would print the body it had just hidden and its own control would be a visible no-op
- **And** toggling it is **lossless in both directions**: the body returns on expand. Its rendered body is not a range of Markdown events, so the region splice cannot reproduce it and the toggle takes the full-re-render path instead
- **And** an unclosed `<details>` shows its summary text as an ordinary line with **no disclosure control** — there is nothing it could fold, and everything after it renders exactly as it would if the tag were absent
- **And given** an unspaced body that also contains a `<script>` element
- **Then** the body's own text appears as literal text and the script's text appears nowhere — the allowlist still governs which elements may contribute text at all, so showing an allowlisted element's own text is not a licence for its children's
- **And** that holds however the element is spelled and wherever its close tag sits: a self-closing `<script/>` suppresses exactly as `<script>` does (HTML5 does not acknowledge the flag on a non-void element), the same applies to every element whose content HTML parses as text rather than markup (`<style>`, `<textarea>`, `<title>`, `<xmp>`, `<iframe>`, `<noembed>`, `<noframes>`, `<plaintext>`), and no close tag written inside one of them can release it
- **And given** an unspaced body containing an HTML comment, a doctype, a CDATA section or a processing instruction
- **Then** the rest of the body still appears, and the construct itself appears nowhere — none of them is an element, so none can open a suppression that never closes and silently delete the remainder of the block
- **Rationale** browsers close an unclosed `<details>` implicitly at the end of its parent, making the rest of the document its body; that is deliberately not copied, because a document is untrusted content (TDD 2.7) and an authoring slip — or a half-typed tag in a live-preview session — must not be able to hide a document

### 2.26e Sibling and nested disclosures toggle independently
- **Given** a document with two sibling disclosures, and a disclosure nested inside another
- **When** the user toggles one of them
- **Then** its siblings are unaffected, an inner disclosure toggles independently of its outer, and re-expanding an outer disclosure restores the inner one's **own** prior state rather than resetting it
- **And** that holds for siblings that share one raw-HTML block — two adjacent `<details>` with no blank line between them, or a compact one-line `<details><summary>…</summary>…</details>`, which CommonMark makes a single type-6 block. A disclosure's identity is its own `<details>` tag's source offset, not its block's, so siblings in one block are two blocks to the reader in every respect: two folds, two bodies, two hidden-match records
- **And** what stands outside a block looks and copies the same whether the block is open or closed, also where its two tags stand in different quotes, lists or items (`- <details>` with its `</details>` below the list), and opening it in place gives the page a full redraw would

### 2.26f A collapsed body claims no space in the pane
- **Given** a collapsed disclosure whose body contains a table or image wider than the preview pane
- **When** the document is displayed
- **Then** no horizontal scrollbar appears and the preview does not blank — content inside a collapsed block imposes no width on the pane (the GTK4Rs/AP-139 over-wide chain must not be reachable through collapsed content)

### 2.26g A disclosure exports as it renders
- **Given** a document containing disclosure blocks, both collapsed and `open`
- **When** it is exported to HTML or to PDF
- **Then** each disclosure's summary **and its full body** appear in the artefact, with the body's Markdown rendered as Markdown — an export is the document, not the viewport, so a collapsed block is never omitted
- **And** the artefact reproduces the preview's *omissions* as exactly as its content, for raw HTML written across **more than one line** as well as on one: every walk over a raw-HTML block scans the whole accumulated block, never a line at a time, so a `<script>` whose open and close tags sit on different lines — which is how one is normally written — cannot be dropped from the pane and present in the file
- **And** an HTML export carries a real `<details>` element, so the reader of the artefact gets the affordance too; its `open` attribute follows the **document**, never the reader's fold state. A PDF has no such affordance, so it lays every body out unconditionally
- **Rationale** the preview and the export are two consumers of one event stream and agree only for constructs both were taught; a construct added to the renderer alone is silently absent from every export, and the artefact still opens looking finished (Document Rendering CAM row 17)

### 2.26h Toggling a disclosure holds the reader's place
- **Given** a document being read at some position, with a collapsed disclosure above that position
- **When** the reader expands or collapses that disclosure
- **Then** the reader stays on the same *content* — the view is never thrown back to the top of the document, nor clamped to its end, nor moved by the length of the block that opened
- **And** content below the toggled block moves with it, down as the block opens and up as it closes, which is what the reader asked for
- **And given** the reading position is **inside** a block the reader is collapsing
- **Then** the view settles on that block's summary line — the nearest position that still exists

### 2.26i A toggle does not make the document travel
- **Given** a long document being read some distance down, with a disclosure block above the reading position
- **When** the reader expands or collapses that block
- **Then** the view does not visibly travel — the document never drops to its top and glides back — and the line under the reader's eye is still under it when the transition finishes
- **And** this does not degrade with document length: a longer document must not make the transition more visible
- **And** it holds wherever the block sits, whatever comes after it and when nothing does, and however its body is written; a summary line that was in view stays at the height it was clicked at
- **Rationale** 2.26h promises the destination; this promises the journey. They are different failures — a re-render that lands correctly after visibly throwing the reader to the top satisfies 2.26h and is still the thing the reader complains about

### 2.26j Everything that points into the document survives a toggle
- **Given** a document containing a disclosure, with headings, links, an image and a table positioned **below** it
- **When** the reader expands or collapses that disclosure
- **Then** copying any selection below the block yields that selection's own Markdown, activating a link below it opens that link's own target, the outline still scrolls to the heading it names, and find still lands on the match it reports
- **And** nothing below the toggled block addresses the wrong text — a reference that silently *acts* on the wrong place is the failure here, not a redraw glitch

### 2.26k An unreachable image is fetched at most once per URL per TTL, not once per toggle
- **Given** a document containing a remote image, with "Show Unsafe Images" enabled, whose host is slow or unreachable
- **When** the reader toggles a disclosure several times
- **Then** the dead URL is requested **at most once per TTL**, not once per toggle — a toggle that lands while a negative entry is live does no network work at all
- **And** each attempt that does run is **bounded** (14.12) rather than open-ended, so the cost of a failure is a known quantity
- **And** the negative entry expires on a deliberately short TTL, so a transient outage does not read as permanent for the rest of the session; a re-attempt roughly once a minute per URL is the contract, not a defect
- **And** no toggle waits for the attempt: the window goes on answering while one runs (14.13)
- **Rationale** a toggle re-walks the document, so every image tag is re-visited, and an uncached fetch would re-run per toggle

### 2.26l An edit forgets which blocks the reader had collapsed
- **Given** a document open in split mode with one or more disclosures collapsed by the reader
- **When** the user types anywhere in the editor — above, inside or below a collapsed block
- **Then** every block returns to the state the document states for it (`<details open>` expanded, plain `<details>` collapsed), and no block is left collapsed that the document does not itself mark collapsed
- **And** the reset takes effect on the **keystroke**, not on the debounced re-render that follows it, so a disclosure toggled during that window is decided against the edited source rather than against the pre-edit one
- **And given** a control the reader activates in the window between the keystroke and the re-render — a control the PREVIOUS render built
- **Then** it acts on **its own block**, wherever the edit moved it, per 2.26n. This rubric governs the fold MAP, which is dropped; it does not govern the control, which carries the block's own text and re-resolves at the click
- **And** no block other than the one whose summary the reader activates ever changes its collapsed state as a result of an edit
- **Rationale** a fold is keyed on the source byte offset of its opening raw-HTML block, and an edit moves every offset after it. Re-keying the surviving MAP would have to define a disclosure's identity across an edit that can split, merge or delete one — a guess the reader cannot predict — so the map is dropped instead, matching HTML, where a disclosure's state is the `open` attribute and therefore a property of the document rather than of the reader. Left unreset, a stale key silently reverts a collapsed block mid-typing or, when it collides with a different block's new start offset, **collapses the wrong block** — hiding content the reader never asked to hide. **Resolving the one control the reader is pointing at is a narrower question than persisting the map**, and the two are deliberately answered differently: this rubric's earlier wording made the control's activation a stated no-op, which was the right floor against a wrong-block toggle and the wrong answer for the reader, who got a live control that silently did nothing

### 2.26m A source flush that moves nothing leaves the reader's controls alive
- **Given** a document open in split mode whose preview shows at least one disclosure, and a reader who has typed and collapsed a block
- **When** any path flushes the editor's text into the tab's source without changing what the preview was rendered from — **Ctrl+S** being the one the reader meets, a zoom re-render and an annotation mutation being the others
- **Then** every disclosure control in the pane still acts on the click that follows, toggling its own block
- **And** the reader's collapsed blocks are still collapsed, because nothing the fold keys index has moved
- **And** the same holds for a flush whose text differs only in CriticMarkup, in any mode: an annotation's delimiters are extracted before the walk that mints a fold key, so the space the keys are measured in is byte-identical either side of the edit
- **Rationale** in split mode the editor buffer is the text a fold key indexes and `tab.source` is deliberately stale, so a flush that makes the two agree moves nothing. Invalidating on it stranded every control in the pane, silently and indefinitely — the reader saw a dead UI with no cause visible at either end, self-healing on the next keystroke, which is why it was reported repeatedly and never reproduced on demand. The predicate a fold map is cleared on is "has the text these keys index moved?", and the mode is part of that question

### 2.26n A control resolves against the live document, and re-derives when it cannot
- **Given** a disclosure control built by one render, and an edit elsewhere in the document that moved its block without destroying it
- **When** the reader activates that control
- **Then** it toggles **its own** block at the block's new position
- **And given** an edit that removed the block the control names
- **Then** the activation changes no block's state at all
- **And given** a document holding two disclosures whose opening delimiters are **identical**, and an edit above them large enough that the control's captured offset no longer distinguishes them
- **Then** the activation toggles **neither** — and the pane is re-rendered, so the reader's next click acts on a control that names the current document
- **And** in no case does a block other than the one whose summary was activated change its collapsed state
- **Rationale** refusal is the floor, not the fix: a control that gives up whenever the document moved is useless in the session where it is most used, and one that gives up *silently* is the defect 2.26m records. Identity — the construct's own **opening delimiter**, carried beside the offset — is what distinguishes "moved" from "ambiguous", and the two have different answers: follow the first, decline the second **and say so by re-rendering**. An identity a document repeats cannot be disambiguated by proximity alone, so proximity is not consulted for one. The identity is the delimiter rather than the whole block because a block contains the reader's own typing, which would otherwise destroy the identity of the block being typed in

### 2.26o Every path that reinstalls a render's maps also re-mints its controls
- **Given** a path that rebuilds a render's buffer-keyed maps while keeping the existing widget tree — today the in-place annotation refresh
- **When** it completes
- **Then** the controls in that tree name the document the new maps were built from, and act on the click that follows
- **Rationale** the widget tree and the maps are two halves of one render. A path that refreshes one and not the other leaves controls addressing a document that no longer exists, which is the same defect as 2.26m by a shorter route

### 2.26p A reload keeps the sections the reader opened and closed
- **Given** a document shown with sections the reader has opened or closed
- **When** the document is reloaded, on its own or by command, whether or not its file changed
- **Then** every section that can still be recognised is open or closed as the reader left it, and any other is as the document states it (`<details open>` open, plain `<details>` closed)
- **Rationale** the reader did not make the change and may not have seen it, so losing their place in the document's sections would be unexplained; typing is their own act and has its own rule (2.26l). A section is recognised by its title and the titles around it, or, where its title changed in place, by its unchanged content. Where two sections could each be the one, neither is taken: opening the wrong section is worse than closing the right one

### 2.26q A task that begins with a disclosure shows one
- **Given** a task, in a bulleted or a numbered list, at any depth or in a quote, whose content begins with a `<details>` tag
- **When** it is rendered or exported
- **Then** it reads as a bullet that begins with one does: its box, then the arrow and the caption on the same line, then the body, which folds; and ticking the box still changes that task alone
- **And** a body written with no blank line before it is read as Markdown there, as GitHub reads it
- **And** a tag that comes after other text on the task's line begins no section, as in a bullet or a paragraph

### 2.26r Ticking a box leaves every disclosure as the reader set it
- **Given** a document in Preview or Split with disclosures the reader has opened or closed
- **When** the reader ticks or unticks any task's box, one inside an open disclosure included
- **Then** every disclosure stays open or closed as the reader left it

### 2.26s A mistake in a section's label costs no words
- **Given** a `<summary>` that is never closed, a second `<summary>` in a section, or a `<summary>` outside any section
- **When** the document is previewed, exported to HTML or PDF, or copied as rich text
- **Then** every word of it appears once, in the order written, and all four agree
- **And** a section is labelled by the first `<summary>` ahead of its content, closed or not, and every other `<summary>` is ordinary text
- **And** a label that is never closed ends at the next disclosure or summary tag, or else at the blank line that ends its block of HTML, so a tag still being typed takes nothing that follows from the page and changes no section below it

### 2.27 A document's front matter reads as metadata, not as content
- **Given** a document that opens with a front-matter block — YAML between `---` fences, or TOML between `+++` fences
- **When** it is displayed in the preview
- **Then** the block renders as a **collapsed disclosure** labelled *Frontmatter*, whose body is the metadata shown as a code block in its own dialect — the same summary line, the same fold, the same copy button and the same highlighting any disclosure and any fenced code block get, because they *are* those two renders rather than a third one written for this
- **And** no fence line reaches the page as text under either fold state — the collapsed summary's dimmed snippet of the metadata included, which shows it as the author wrote it: no `+++` or `---` fence, and straight quotes left straight
- **And** copying across the block yields the front matter the author wrote, fences included, with no `<details>` or summary label introduced
- **And** the outline sidebar lists no heading for it, the word count does not count it, and an HTML or PDF export omits it entirely — these surfaces carry what the document *says*, and front matter is what it says about **itself**
- **And** a document that merely opens with a horizontal rule is not front matter: the block must be closed, and its first line must carry a key rather than be blank
- **Rationale** front matter is not a Markdown construct, so the parser reads the opening `---` as a thematic break and the closing one as a **setext underline** — making the whole block one enormous heading, which the outline then listed as real document structure. The reader's own answer is that this is metadata: worth being able to see, not worth being read as prose, and not worth exporting. The deliberate asymmetry with rubric 2.26g (a disclosure exports as it renders) is recorded as a granted exception in [CAM.md](CAM.md#granted-cam-exceptions)

### 2.12 Links within blockquotes
- **Given** a blockquote containing a Markdown hyperlink
- **When** the user activates that link
- **Then** it opens in the system default browser — the link is not rendered as unclickable styled text

### 2.6 External links
- **Given** a rendered document containing a hyperlink to an external URL
- **When** the user activates that link
- **Then** it opens in the system default browser rather than navigating the preview pane away from the document, and the browser's window is **raised to the front** — the launch carries an activation token, so a window manager's focus-stealing prevention permits the raise even when the browser was already running (a tokenless launch opens the tab silently behind the app, which is indistinguishable from the link doing nothing; GTK4Rs/AP-99)

### 2.24 A click affordance activates only on a complete click
- **Given** a rendered document containing hyperlinks, and the reader using the mouse to select text
- **When** the pointer is pressed somewhere that is *not* a link — or on a *different* link — and released over a link
- **Then** that link does **not** activate: no browser launch, no tab opened, no scroll to a fragment; the selection the drag made is the only outcome
- **And** a swipe that begins *and* ends inside one link's caption (selecting the caption to copy it) likewise does not activate it — travelling further than the desktop's drag threshold makes it a drag, not a click
- **And** an ordinary click — press and release on the same link without dragging — activates it exactly as before (2.6, 2.17, §19)
- **And** the same rule holds for every pointer affordance the panes draw themselves: a gutter task checkbox (2.4), a right-margin comment marker (§17) and a code block's copy button (2.3b) each require their press and release to land on the same one, so a selection drag that happens to end over any of them leaves it alone

### 2.24a A press inside an existing selection belongs to the drag, not to the affordance under it
- **Given** a selection in the preview that covers a pointer affordance the text view draws itself — a link or a right-margin comment marker
- **When** the reader presses inside that selection, on the affordance
- **Then** the affordance does **not** activate: the click clears the selection instead, and the next click on it behaves normally (2.24). One wasted click, self-correcting, nothing at risk
- **And** this is **GTK's behaviour, deliberately left in place, not a defect of this application**: `gtk_text_view_click_gesture_pressed` claims the sequence for its own drag gesture on any single non-touch press whose iter lies inside the selection, in order to start a drag-and-drop, and it does so unconditionally rather than gated on the view being editable. A claim sets `DENIED` on every other gesture handling that sequence, `DENIED` is terminal, and it is **not** a cancellation — so the application's gesture receives `pressed` and then neither `released` nor `cancel`, which is why the click cannot be observed at all rather than merely arriving late (the same arbitration wall as GTK4Rs/AP-171; measured on an instrumented build against GTK 4.6.9)
- **And** it is **priced and deliberately not worked around**: claiming the sequence ourselves is the only way to out-rank GTK's claim, and it would buy this one self-correcting click at the cost of the case it steals — a press over an affordance would no longer be available to begin a selection drag, and because intent is unknowable at the moment the claim must be made, a press that *did* become a drag would end in nothing happening at all. A silent no-op that fixes itself is the better of the two silences
- **And** the rule does not reach a press **outside** the selection: that press is the application's as usual, and 2.24's complete-click contract governs it
- **And** it does not reach the gutter task checkbox or a code block's copy button either: those are widgets of their own, outside the text view's gesture arbitration, so a press on one inside a selection acts on the first click

### 2.22 Hovering a link reveals its target
- **Given** a rendered document containing a hyperlink whose caption differs from its URL
- **When** the pointer rests over the link text
- **Then** the link's URL shows in a tooltip **and** in the status bar (16.14), so the reader can see where a link leads before committing to a click (a Markdown document is untrusted content — TDD 2.7); hovering ordinary, non-link text shows no tooltip, and existing tooltips on rendered content (e.g. an image placeholder's) are unaffected

### 2.17 Same-document anchor links scroll to their heading
- **Given** a rendered document with a link whose target is a bare fragment (e.g. `[Skill loading](#2-skill-loading)`) and a heading whose GitHub-style slug matches
- **When** the user activates that link
- **Then** the preview scrolls to that heading rather than handing the fragment to an external opener; duplicate headings disambiguate as `slug`, `slug-1`, `slug-2` — including a heading far below the current viewport (a `scroll_to_iter` unvalidated-region hazard; see GTK4Rs/AP-22)
- **And** a heading containing emoji — anywhere in it, including flags, skin tones, joined sequences, keycaps and symbols shown as emoji — is also reached by the slug of its text with the emoji removed, as if they had never been typed (e.g. `#escalations` reaches `## 🚨 Escalations`, and `#roadmap-plans` reaches `## Roadmap 🚀 Plans`), while GitHub's own form (`#-escalations`) keeps working, so a document written for GitHub keeps every link it has
- **And** the emoji-free slugs disambiguate among themselves the same way (`#escalations`, `#escalations-1`), and **GitHub's slug always wins**: a fragment that is some heading's GitHub slug goes to that heading even when it is also another heading's emoji-free slug (with `## 🚨 Escalations` and `## Escalations` both present, `#escalations` goes to the plain one, exactly as on GitHub, and the emoji heading is reached by `#-escalations`). No link that resolved before emoji-free slugs existed changes its target
- **And** the first click on such a link lands even when it comes right after a mouse-wheel scroll, while the pane is still gliding to a stop; the same holds for an outline jump
- **And** the exported HTML answers to the same fragments as the preview (25.1)

### 2.7 Untrusted content is contained
- **Given** a document containing embedded HTML or script
- **When** it is rendered
- **Then** the content cannot read local files outside the document's folder or execute privileged actions (sandboxed rendering)
- **And given** an image whose `src` is an absolute path, a `..` traversal, or a symlink (under the doc folder) pointing outside the document's directory
- **When** it is rendered
- **Then** the file is **not** loaded — the canonicalized target must stay at or beneath the document's directory (an untitled document, having no directory, resolves no local images)
- **And given** an image or a document link whose path reaches a network share outside the document's folder — a Windows `\\host\share` path, any spelling of one, a path through an automounter's directory (any directory the automounter serves on macOS or Linux, such as the stock `/net`; on Linux, any the mount table lists as an automount point), or a symbolic link in the folder whose target is one. A chain of links too long to follow, or a link that cannot be read, is treated as one: where it leads is unknown. So, on Linux, is a path through the stock `/net` or `/misc` map wherever the mount table cannot be read: what those directories lead to is then unknown
- **When** it is rendered, or the link is clicked
- **Then** nothing touches the share: the path is refused before any filesystem call, whatever "Show Unsafe Images" or "Load Unsafe Linked Documents" says — reaching a share authenticates with the user's credentials, which neither toggle is consent to — and the reader is told it is a network share rather than that the file is missing. A document opened from a share still loads the images in its own folder
- **And given** an image, local or remote, whose header declares dimensions that decode past the project's pixel cap — a decompression bomb, which is small enough on disk to clear every byte limit and expands to hundreds of megabytes or more
- **When** it is rendered
- **Then** its dimensions are read from the header and it is refused **before** the decode, showing the ordinary broken-image placeholder — cost is part of the threat model, and a byte cap bounds the transfer while saying nothing about what it expands to
- **And given** a disclosure the reader has COLLAPSED, whose body contains a raw-HTML `<img>`
- **When** the document is rendered
- **Then** nothing is resolved, nothing is fetched and nothing is anchored for it — a reader's fold state is a privacy signal, so a remote image behind a fold they did not open must not report back, and a local one must not draw inside a region rendered as nothing

### 2.8 Rendered text is selectable and copyable as Markdown
- **Given** a rendered document with prose, headings, code blocks, bold/italic, and links
- **When** the user selects a region and copies (Ctrl+C)
- **Then** the clipboard contains the Markdown source that produced the visible selection — headings include their `#` prefix, bold text retains its `**` delimiters, code blocks include the fenced backticks — not the stripped rendered plain text
- **And** blockquote text participates in the continuous selection like ordinary prose (blockquotes are buffer text, not embedded widgets)
- **And** the copy is **character-precise**, not block-granular: a partial selection copies only the highlighted characters' source, reconstructing delimiters so the result is always valid Markdown (see 2.8a–2.8h)
- *(Only **tables** remain embedded selection islands; an in-cell selection copies that cell's own Markdown source, character-precise like body text — see 2.8f.)*

### 2.8a Within a construct, the enclosing delimiter is excluded; enclosed delimiters are included
- **Given** a rendered document containing a formatting construct — paired inline (bold, italic, code span, link), a **fenced code block**, **or** a leading-marker block (heading, single-line blockquote)
- **When** the user selects a region **entirely inside** one construct's content and copies
- **Then** the enclosing delimiter/marker is **excluded** (four letters of a heading copy no `#`; text inside bold copies no `**`; a link caption fragment copies neither the brackets nor the URL; two lines of a code block copy no ```` ``` ````)
- **And** the delimiters of any construct **fully enclosed** by the selection are **included**

### 2.8b Crossing a construct boundary balances the delimiters
- **Given** a selection that starts inside a construct and extends past its end (or vice-versa)
- **When** the user copies
- **Then** the construct's delimiters are reconstructed whole and artificially completed at the interior endpoint, so there are no dangling delimiters — e.g. selecting from the `k` of `strike` through `outs` of `~~strike out~~ outside` copies `~~ke out~~ outs`
- **And** spanning out of a link caption copies `[fragment](url)` with the **whole** URL

### 2.8c A whole-document selection copies the entire source (= Copy Document)
- **Given** any rendered document
- **When** the user Selects All in the preview and copies
- **Then** the clipboard holds the entire Markdown source, identical to the Copy Document command

### 2.8d Prose is character-precise
- **Given** a multi-paragraph document
- **When** the user selects a region of prose (within or across paragraphs) and copies
- **Then** the clipboard holds exactly that prose's source — no surrounding block is over-copied — with blank-line separators preserved between spanned blocks

### 2.8e Every selection yields well-formed Markdown
- **Given** any selection in the preview (including partial constructs, escapes/entities, images, tables, lists, blockquotes)
- **When** the user copies
- **Then** the clipboard always holds well-formed Markdown: an atomic token (an escape, entity, image, table) is copied whole rather than half; an image or table overlap copies the whole construct source, and a code block that overlaps copies per 2.8h — never an unclosed fence

### 2.8g Multi-line blockquotes and list items are character-precise
- **Given** a multi-line blockquote (`> a` / `> b`) or a list (bulleted, ordered, or task)
- **When** the user selects text *within* the block and copies
- **Then** the copy is the char-precise text with the leading markers **excluded** — no `>` on any quote line (including continuation lines), no `-`/`1.`/`[ ]` on an item — consistent with 2.8a
- **And** Selecting All (or spanning out of the block) reconstructs every marker: each quote line regains its `> ` (blank `>` lines and nested `>>` included), and each item its exact source marker with ordered numbers and task-box state preserved
- **And** a list item that itself contains a nested list or block structure (a loose item) is **also** char-precise: a within-item selection excludes every marker; a selection crossing from an outer item into a nested one reconstructs the nested marker with its indent, and a loose item's blank-line-separated paragraphs keep their separation

### 2.8f Table-cell selection copies the cell's Markdown, character-precise
- **Given** a rendered table whose cell contains formatted content (bold, code span, or a link) — a cell is a selection island, not part of the continuous buffer
- **When** the user selects text inside that cell and copies
- **Then** the clipboard holds the **cell's Markdown source** for the selection — formatting is preserved (`**bold**`, `` `code` ``, `[caption](url)`), not the stripped rendered plain text — and the delimiter rule of 2.8a/2.8b applies within the cell (a partial selection inside the bold run copies no `**`; a whole-cell or crossing selection reconstructs the delimiters)

### 2.8h Code-block selection is character-precise; the fences balance
- **Given** a rendered fenced code block of several lines
- **When** the user selects part of it — a fragment of one line, or whole lines — and copies
- **Then** the clipboard holds **exactly the selected code**, with **no** ```` ``` ```` fences and no other line of the block (consistent with 2.8a)
- **And given** a selection that starts outside the block and ends inside it (or the reverse)
- **When** the user copies
- **Then** **both** fences are reconstructed around the selected code, the closing fence on a line of its own, so the paste is a complete code block (2.8b/2.8e) — never an unclosed ```` ``` ````
- **And** an **indented** (4-space) code block behaves the same, its continuation indent preserved so the copy re-parses as the same block, and a code block inside a blockquote or list item excludes that container's `> `/indent markers within (2.8g)
- **And** annotating a selection inside a code block never writes into the block — a copy may be divided at a character; an annotation may not touch the block at all, and lands after it (17.59)

### 2.8i Copying across a collapsed disclosure includes its body
- **Given** a selection that spans a collapsed disclosure block
- **When** the user copies
- **Then** the clipboard contains the Markdown source **including** the collapsed body and its `<details>`/`<summary>` markup — a copy reflects the document, not what happens to be on screen
- **And** this holds for every anchored affordance the construct introduces: a widget anchored in the buffer contributes a `U+FFFC` that the source map must account for, and an unaccounted one silently omits the construct's source rather than failing loudly
### 2.17b A document can name a place with an HTML anchor
- **Given** a document holding an HTML anchor, spelled `<a id="x"></a>` or `<a name="x"></a>`, as GitHub honours it
- **When** the reader activates a link to `#x`, from the same document or from another one
- **Then** the view goes to that place, whichever container the anchor sits in: a paragraph, a list item, a block quote, a table cell (where it lands at the table), or a raw-HTML block
- **And** an anchor inside a heading, or with nothing visible between it and the next heading, names that heading: the link lands on the heading itself, the heading's own generated link keeps working, and Back/Forward treats the two links as one place
- **And** an anchor overrides nothing. A link that reaches a heading by its generated form keeps reaching it wherever an anchor of the same name sits, so no link that worked before anchors were read changes its target. Among anchors the first in the document wins, and an anchor beats a heading's emoji-free form
- **And** the anchor draws nothing and takes no space in the preview, adds no row to the outline, changes no heading's outline label or the numbering of repeated headings, and nothing else on the tag has any effect
- **And** text that only looks like an anchor names nothing: code, an HTML comment, image alt text, the contents of a script
- **And** an anchor inside a collapsed block has no position until the block opens, exactly as a heading there has none (2.17)
- **And** the exported HTML answers to the same names as the preview, by the same precedence (25.1)

### 2.18 Selecting over an image marks it as selected
- **Given** a rendered document containing an image
- **When** the user drag-selects (or Select-All) a region that spans the image
- **Then** a semi-transparent tint (the text-selection colour) appears over the image to show it is part of the selection, and clearing the selection removes it
- **And** the tint never blocks input — the selection drag passes through the image

### 2.19 Editor pane follows the desktop dark/light theme
- **Given** the editor (GtkSourceView) is shown (edit or split mode) under a dark — or light — desktop theme
- **When** it is displayed
- **Then** its background and syntax colours use a matching dark (or light) style scheme — the editor is not light while the rest of the app is dark (its scheme is set, not left on GtkSourceView's default)
- **And** toggling the desktop colour scheme updates the editor scheme live, alongside the preview re-render, without reopening the document

### 2.16 GtkSettings fallback when no XDG portal is present
- **Given** no `org.freedesktop.portal.Settings` backend is running (e.g. bare X11 session without a portal)
- **When** the application starts
- **Then** it falls back to `GtkSettings` for theme detection, renders with readable contrast, and does not crash or emit unhandled errors

---

## 3. Live reload (external edits)

> The defining workflow: an AI agent edits the Markdown file on disk while the
> human watches in Scribobulate.

### 3.1 External edit with no local changes
- **Given** a document is open with no unsaved edits in the editor pane
- **When** an external process modifies the file on disk
- **Then** the preview and editor update to reflect the new content without the user taking any action
- **And** this holds however the writer wrote it — in place, or by writing a temp beside the file and renaming it over the top (what vim, VS Code and `git checkout` do) — with no warning that the file was deleted and no conflict prompt

### 3.2 Reading position is preserved
- **Given** the user has scrolled partway through a long document
- **When** the document reloads from an external change
- **Then** the reading position stays approximately where it was

### 3.2a The outline and the caret come back with the reading position
- **Given** a document positioned partway down — scrolled in preview, or with the caret in a lower section in edit/split — with the outline highlighting that section, filtered or not
- **When** the file reloads because another process changed it
- **Then** the reading pane returns to the same place, the caret (edit/split) stays where the reader put it, and the outline's highlight ends on the same section — never the top entry, and never the previous section

### 3.2b A reload the reader asks for keeps their place too
- **Given** a document positioned partway down in any view mode — in Side by Side, scrolled in either pane — with the caret anywhere, on screen or not
- **When** the reader reloads it (File ▸ Reload, the toolbar button, the conflict prompt's Reload), whether the file is unchanged, changed, or replaces unsaved edits
- **Then** the shown panes stay approximately where they were and, where the editor is shown, the caret stays on its line
- **And** the keyboard is in the document (7.33)
- **And** a reload the reader did not ask for (3.1) leaves the keyboard where it was: in the page when the page had it, elsewhere when it was elsewhere
- **And** after either, Page Down pages the pane that has the keyboard, the preview of a split included

### 3.2c A reload keeps each pane of Side by Side where it was
- **Given** Side by Side, with the two panes at different places because one is scrolled as far as it goes, or with a line partly above an editor's top edge in Side by Side or Edit
- **When** the document reloads, whether the reader asked for it or not
- **Then** each pane shows what it showed before, within a line, and the text at the top of the editor does not shift
- **And** when the file is now shorter than a pane's place, that pane shows the end of the document
- **And** the next scroll in either pane, during the reload or after it, brings the other along

### 3.2d A reload in Preview leaves the page where it was
- **Given** a document in Preview, scrolled anywhere: with a row partly out of view at the top, inside a long paragraph, at the top or at the end
- **When** it reloads, whether the reader asked for it or not, once or many times
- **Then** the text at the top of the page has not moved, unless the change is above it or in that paragraph

### 3.2f Nothing else flashes up during a reload
- **Given** a document open in Preview or Side by Side, long and scrolled partway down, or short enough to fit its pane
- **When** the document reloads, whether the reader asked for it or not
- **Then** no other part of the document is shown on the way, not even for a moment
- **And** a page that fits is shown whole, never just its last lines with the rest blank

### 3.2e The reader's own scroll around a reload is kept
- **Given** a long document in Edit, Preview or Side by Side, scrolled to some place, which reloads because its file changed, once or several times in quick succession
- **When** the reader turns the wheel or presses Page Down, Page Up or an arrow key, before, during or after the reload
- **Then** the page ends at the place they were at, moved on by their scroll: the reload neither undoes the scroll nor loses the place
- **And** the caret is where the same keys would have put it without the reload, or at most one row of text from there

### 3.2g The reader's own scroll of the preview after an edit is kept
- **Given** a long document in Side by Side, scrolled to some place
- **When** the reader edits the text, and scrolls the preview by wheel or by key straight after
- **Then** the preview goes on from the place it showed, by as far as they scrolled

### 3.2h A reload does not take up an old jump again
- **Given** a document in Preview after a jump to a place that cannot reach the top of the page, because the document ends too soon below it (e.g. the last heading, in a document that fits its pane)
- **When** another process adds text at its end, once or many times
- **Then** the page stays where the jump left it

### 3.3 Rapid successive external edits
- **Given** an external agent writes the file many times in quick succession
- **When** the changes arrive
- **Then** updates are coalesced and the window remains responsive (no flicker storm or backlog)

### 3.4 File removed externally
- **Given** an open document
- **When** the file is deleted on disk **and is still gone about half a second later**
- **Then** the user is told "File deleted on disk — save to restore it" and the current content is retained in the editor (recoverable by saving)
- **And** a file that is gone only momentarily — the gap inside another program's replace-by-rename — raises no warning at all: the wait is what separates a replacement from a deletion, exactly as it does for an emptied file (3.5), and a watcher event reporting a deletion is not on its own evidence that one happened

### 3.5 File emptied externally
- **Given** an open document whose content as last loaded from disk is not blank
- **When** another program leaves the file **blank** — zero bytes, or nothing but spaces, tabs, line breaks and a byte-order mark (e.g. an `echo "$TYPO" > doc.md`, or a writer that opened the file for writing and then failed) — and it is still blank about half a second later
- **Then** the editor keeps its content rather than reloading to a blank page, the user is told "File was truncated — save to restore it", and the tab is badged and guarded exactly as for a deleted file (15.22), whether or not the buffer has unsaved edits
- **And** a writer that empties the file and fills it again within that half-second raises no warning — the new content reloads as any external edit does (3.1, 5.1)
- **And** a file that was already blank and is rewritten blank is ordinary content, not a truncation
- **And** an explicit File ▸ Reload honours the blank file: it loads it and clears the warning

### 3.6 A deleted or emptied file that comes back is never silently adopted
- **Given** a document flagged as deleted (3.4) or truncated (3.5), with or without unsaved edits
- **When** its file reappears with content
- **Then** if that content is exactly what was last loaded or saved, the warning clears quietly and nothing reloads
- **And** otherwise the editor keeps its content and the external-change conflict prompt appears (§5), exactly as for a document with unsaved edits; the warning, the close prompt and the crash-recovery snapshot all stay until the user chooses Reload or saves — dismissing the prompt keeps them
- **And** a reappearance that is still blank changes nothing
- **And** this applies only to a document that was *flagged* — a loss that was never concluded because the file came back inside 3.4's/3.5's wait is an ordinary external edit and reloads silently (3.1)

### 3.7 A lost file offers its remedy, not just a description of it
- **Given** a document whose file was truncated (3.5) or deleted (3.4), so the buffer is the only copy
- **When** the loss is recorded
- **Then** a floating prompt appears naming which loss happened and offering **Save** and **Dismiss**, alongside the persistent status line that states the condition — two surfaces with different jobs, the line naming the condition for as long as it holds and the prompt carrying the control
- **And** its Save is the same `win.save` command every other surface uses, so it is enabled exactly when Save is (which, over a lost file, is true even with a clean buffer — 9.13)
- **And** **Dismiss retires the prompt and nothing else**: the ⚠ badge, the close prompt and the crash-recovery snapshot all stay, because the buffer is still the only copy
- **And** the loss prompt takes precedence over the recovery notice (22.8), which shares the same corner and returns once the prompt is dismissed or the loss is retired
- **And** the dismissal retires when the loss does, so a *later* loss raises a fresh prompt rather than being swallowed by an answer given about an earlier one
- **And** where a document is both lost and in conflict (3.6), the conflict prompt takes precedence while it is shown and the loss prompt returns once it is answered — they share one corner, and the conflict prompt asks the question whose wrong answer discards content
- **And** the prompt is derived from the recorded loss alone, so a loss that was never concluded (3.4, 3.5) raises no prompt any more than it raises the status line
- **And** saving restores the file, which retires the loss, the prompt and the badge together

---

## 4. Editing & saving

### 4.1 Live preview while typing
- **Given** the editor pane has focus
- **When** the user types Markdown
- **Then** the preview pane reflects the changes promptly
- **And** this holds however large the document is and whenever the keystroke lands —
  including while a previous render of the same document is still laying itself out
- **And** a re-render never replaces the preview's `GtkTextBuffer`; it rebuilds the
  content of the buffer the view already holds. Handing a live `GtkTextView` a
  different buffer leaves the layout's cached line displays pointing at the freed one,
  and the next thing to touch that cache — GTK's own paint, or its input-method
  position update inside a scroll — kills the process (GTK4Rs/AP-258; unfixed in every GTK
  4 through 4.23, so it is avoided rather than waited out)

### 4.2 Source syntax highlighting
- **Given** the editor pane displaying Markdown source
- **When** the document contains headings, emphasis, code, and links
- **Then** the source text is syntax-highlighted as Markdown
- **And** a link or image is highlighted as exactly itself: text before it on the same line — a task checkbox and its caption, or another bracketed word — is never highlighted as part of the link's text or the image's description
- **And** underscores inside a word, as in `my_long_name`, are plain text and never highlighted as emphasis, so a long paragraph of such names opens about as fast as the same paragraph without underscores
- **And** emphasis is highlighted however long it is on its line, and a long line of delimiters that nothing closes does not add a search of the rest of the line for each one

### 4.3 Saving to disk
- **Given** unsaved edits in the editor
- **When** the user saves
- **Then** the on-disk file matches the editor content

### 4.9 A successful save is acknowledged with a transient notice
- **Given** a document with unsaved edits
- **When** the user saves it (Save, or Save As to a chosen path)
- **Then** a brief, button-less "File saved." toast appears for ~2.5 s and then auto-dismisses, and "File saved" is announced in the status bar — the same acknowledgement shape a reload gets (5.4), because otherwise a successful save's only feedback is the unsaved indicator *ceasing* to be shown, and an absence is easy to miss. The save and reload notices share one widget, so they can never overlap: whichever happened most recently is the one shown.

### 4.10 A second Save while one is still being written is dropped, not raced
- **Given** a save of a document that has not finished being written (a slow filesystem)
- **When** Save is invoked again for the same document
- **Then** exactly one write happens: the second request is discarded rather than started alongside the first
- **And** nothing is lost by discarding it — the document is still shown as having unsaved changes and Save is still available, so pressing it again once the first write lands writes the newest text

### 4.11 A save always writes the document it was invoked for
- **Given** a save that has been invoked for a document
- **When** the user switches to a different tab before the write completes
- **Then** the written file, the cleared unsaved-changes state, and the retired recovery data all belong to the document Save was invoked for — not to whichever document is on screen when the write finishes
- **And** the same holds for a Save As, and for an "Overwrite" confirmation answered after switching tabs

### 4.11a A save finishes in the window its document is in
- **Given** a save, or a Save As, that has not finished being written
- **When** the user moves the document's tab to another window before it finishes
- **Then** that window stops showing the document as unsaved once the write lands

### 4.4 Unsaved-changes indicator
- **Given** the user has made edits not yet written to disk
- **When** they look at the window
- **Then** an unsaved-changes indicator is visible, and it clears after saving
- **And** typing stays as prompt in a document of several megabytes as in a short one: keeping the indicator right costs no copy of the document, except at most one of the edited document when an edit leaves it exactly as long as the saved text

### 4.5 Saving a new document
- **Given** a document opened from a non-existent path (per 1.3) with content entered
- **When** the user saves
- **Then** the file is created on disk with that content

### 4.6 Saving does not disrupt the editor
- **Given** the editor pane has unsaved edits and the document has a file path
- **When** the user saves
- **Then** the on-disk file updates and the editor keeps its exact content, cursor position, and focus — the view does not flicker, reload, or reset from the save round-tripping through the file watcher
- **And** no false "File deleted on disk" notice appears — the atomic save's own write-temp-then-rename must not be misread as an external deletion by the file monitor (GTK4Rs/AP-62)

### 4.7 Save As names an untitled document and can relocate a titled one
- **Given** a new/untitled document (no backing file) with content entered
- **When** the user invokes Save (Ctrl+S) or Save As (File ▸ Save As… / Ctrl+Shift+S)
- **Then** a Save As file chooser appears; choosing a location writes the content, the window adopts that file (Copy Full Path / Reload become available), and the document then reads as saved (clean)
- **And** the window is retitled by the *same* formula every other naming path uses (15.7) — so a one-tab window reads "`saved-as.md` — Scribobulate", suffix included, and a window holding several tabs reads "`saved-as.md` (+*N* documents) — Scribobulate", keeping the count of its other documents rather than being retitled to the chosen filename alone
- **And given** a chosen filename that already ends in `.md` (case-insensitive)
- **Then** the file is saved with that single `.md` extension, never a doubled `notes.md.md`
- **And given** the document has just been Save-As'd (or is a first save of a previously-untitled document)
- **When** another process later deletes that file for real
- **Then** the "File deleted on disk" notice still appears — the self-save round-trip guard (TDD 4.6, GTK4Rs/AP-62) must not stay stuck armed from the Save As's own rename and swallow this later, genuine deletion (QA round-1 M1)
- **And given** a titled document
- **When** the user invokes Save As and picks a different file
- **Then** the content is written there and the window switches to backing the new file — the live-reload watcher now monitors the new file and no longer reacts to changes on the previous one

### 4.7a A Save As that fails changes nothing about the document
- **Given** a document that has a file, with or without unsaved changes
- **When** Save As cannot write the place the user chose
- **Then** the failure is reported, and the document still belongs to the file it had, with its changes still unsaved

### 4.8 Save stays available in preview-only mode when there are unsaved changes
- **Given** the window is in preview-only mode and the document has unsaved changes
- **When** the user looks at the Save command (menu bar / toolbar) and invokes it
- **Then** Save is enabled and writes the buffer to disk — Save writes the file, it does not mutate the buffer, so it is exempt from the preview-mode read-only lockout that greys the buffer-mutating actions
- **And** Save is disabled in every mode when the document is clean (nothing to write), and enabled in every mode (edit / split / preview) when it is dirty — its sensitivity tracks the unsaved-changes state, not the view mode
- **And given** the document is clean but its backing file has been **deleted** on disk (a genuine external deletion, not the app's own crash-safe self-rename), **then** the file monitor makes Save **enabled** while the "File deleted on disk — save to restore it" notice is shown, and activating Save re-creates the file with the buffer's content; once the file exists again (a successful save, a reload, or an external re-create) Save sensitivity returns to tracking the dirty flag. Pure predicate: `save_enabled(dirty, backing_missing) == dirty || backing_missing` (unit-tested in `winstate::decisions`).
- **And** Save As remains available in every mode regardless of dirty state (it can write a copy of even a clean document to a new path)

### 4.13 Option+Left/Right moves the caret by a word in every text surface, on macOS
<!-- Why this rubric is macOS-scoped BY MECHANISM rather than by convention: Option+Left/Right in the editor silently ran GtkSourceView's own `move-words` binding — a word-TRANSPOSITION edit, not navigation — instead of moving the caret, because macOS has no other claim on that key and, ON QUARTZ, GtkSourceView's own class binding wins over the app's Back/Forward accelerator (§23.6) declared on the same keystroke — an ordering measured to be REVERSED on Win32 and X11 (ScrAP-311), so this rubric is macOS-scoped by mechanism and not merely by convention. See macwordnav.rs and data/keymaps/macos.toml for the full mechanism, sourced to `gtksourceview.c:953`. -->
- **Given** any of this application's text surfaces has focus, on macOS — the document editor, the find field, the replace field, the Outline and Annotations filter boxes, the annotation comment entry, or the shared prompt field behind Go To Line, Rename and Insert Link/Image/Table
- **When** the reader presses Option+Left or Option+Right
- **Then** the caret moves one word back or forward, exactly as Ctrl+Left/Ctrl+Right already do on every platform (Linux/Windows convention) — Option is the macOS spelling of the same movement, not a second, different one
- **And** the buffer's content and word order are completely unchanged — this is caret movement only, never the word-transposition edit `GtkSourceView` itself would otherwise perform on this key (that edit is what wins the key on Quartz with no interceptor; on Win32 and X11 the accelerator wins instead and this rubric has nothing to guard — ScrAP-311)
- **And** Option+Shift+Left/Right extends the selection by a word instead of moving the caret, matching Ctrl+Shift+Left/Right
- **And** this does **not** invoke Back/Forward (23.6) — on macOS that command no longer shares this key (Cmd+[ / Cmd+] instead), so the two can never race
- **And** Ctrl+Left/Ctrl+Right keep working unchanged (GTK's own binding) — this adds a second spelling, it does not replace the first
- **And** the surfaces that are not the document editor were never *destructive* on this key, they were **inert**: nothing outside the editor is a `GtkSourceView`, so no `move-words` binding exists there to run, and `GtkText` binds word movement to Ctrl+Left/Right only. Doing nothing at all is the milder face of the same gap between GTK's Ctrl-based bindings and the Option-based convention every native macOS text field honours, and the rule is one rule across all of them
- **And** everything else those fields already answer for is untouched — Escape still closes the find bar, Enter still triggers a prompt form's default button, and a field's own Ctrl+Left/Right still moves by word

### 4.12 Save All writes every tab that needs saving
- **Given** a window with several tabs, of which more than one is dirty (or clean over a deleted backing file)
- **When** the user invokes Save All (File ▸ Save All or its accelerator — no toolbar control; an "Uncommon command", CAM.md)
- **Then** every such tab is written: titled tabs use the same content-gated Save as a single Save (including the overwrite prompt when the file changed on disk), and each untitled dirty tab gets a Save As chooser in turn
- **And** Save All is enabled whenever **any** tab in the window needs writing — not only when the *active* tab is dirty — and disabled when every tab is clean with its backing file present
- **And** a write started for one tab always lands on that tab even if the user switches tabs mid-batch (4.11), and a cancelled Save As / overwrite for one tab does not prevent the rest of the batch from continuing
- **And** when the batch finishes, the tab the user had focused when they invoked Save All is active again

### 4.12a A save does not write a document that was closed while it ran
- **Given** Save or Save All is waiting for a file chooser, a question, or a slow read or write
- **When** the user closes a document that is not yet written and discards the changes
- **Then** those changes are not written to the document's file

---

### 4.14 The editor keeps its scrollbar while you edit
- **Given** the editor pane holding a document longer than the pane, in any view mode
- **When** the reader edits it in a way that changes its length or scrolls it, such as pressing Enter to add a line
- **Then** the editor's scrollbar is still drawn whenever it would be drawn for an unedited document — on hover and while scrolling — without needing the window or the splitter to be resized to bring it back

### 4.15 The editor draws every script the preview draws
- **Given** a document with Latin, Japanese and Korean text, on a host with a face installed for each
- **When** it is shown in the editor, under any reading theme
- **Then** no character draws as a missing-glyph box
- **And** Latin and Japanese keep the faces, widths and line height the platform's `monospace` gives them
- **And** where the platform already falls back over every installed face, the editor's font is left as GTK sets it

## 5. Reconciliation (conflict handling)

### 5.1 External edit with unsaved local changes
- **Given** the editor has unsaved local edits
- **When** the file is changed on disk by another process
- **Then** the user is notified of the conflict and offered to reload (discarding local edits) or keep local edits — the local edits are never silently overwritten
- **And** Dismiss answers the prompt about the on-disk text it was raised for and nothing more: the file changing again to different content raises a fresh prompt, while a repeat of the dismissed text stays quiet. The Save overwrite guard (5.2) is unaffected either way
- **And** raising the prompt retracts any "File saved" / "File reloaded" toast and status entry still showing — the toast shares the prompt's corner and the acknowledgement is stale — and a truncation or deletion does the same (3.4, 3.5), so neither the toast nor the status text outlives the condition that supersedes it

### 5.2 Saving over an externally changed file
- **Given** the file on disk has changed since it was loaded, and the user has unsaved edits
- **When** the user saves
- **Then** the user is warned before their save overwrites the newer on-disk version

### 5.3 Choosing to reload discards cleanly
- **Given** a conflict notification (per 5.1)
- **When** the user chooses to reload
- **Then** the editor and preview both reflect the on-disk content and the unsaved indicator clears

### 5.4 Clean external edit auto-reloads with a transient notice
- **Given** the editor has **no** unsaved local edits and auto-reload is enabled
- **When** the file is changed on disk by another process
- **Then** the content is reloaded silently (no conflict prompt) and a brief, button-less "File reloaded from disk." toast appears for ~2.5 s then auto-dismisses; a further reload while it is still visible resets the timer rather than stacking a second toast

---

### 5.5 A document that stops being admissible is refused on re-read, not read anyway
- **Given** an open document whose file has since grown past the load limit, been replaced by something that is not a regular file, or come to contain a NUL byte (1.4a)
- **When** the application re-reads it — an explicit Reload, a save's check for external changes, or the live-reload watcher noticing it changed
- **Then** the read is refused rather than attempted: Reload reports why, a save asks before overwriting rather than assuming it is safe, and the watcher does nothing
- **And** the application never waits on it — the same admission test that guards the first read guards every later one

### 5.6 Overlapping re-reads of one document never apply an older answer
- **Given** a document being rewritten repeatedly on disk, so several reads of it are outstanding at once
- **When** those reads complete in an order other than the one they were started in
- **Then** only the newest read's content is applied; an older one is discarded rather than replacing the buffer with stale text and recording it as the saved baseline

### 5.7 A save's own write is never presented to the user as someone else's change
- **Given** a save's check of the file on disk is still out on the I/O pool when a save of this application's own lands and moves the clean baseline
- **When** that check comes back carrying the bytes from *before* that write
- **Then** the file is read again rather than judged against a baseline the read predates — the user is never asked whether to overwrite changes that are their own
- **And** the re-read is bounded, and a genuine external change found by it still raises the 5.2 warning: nothing is ever written on the assumption that a mismatch must have been self-inflicted

### 5.8 The question before a reload reloads the document it asks about
- **Given** the question whether to discard a document's unsaved changes and reload it is open
- **When** another tab comes to the front, such as for a file opened from outside, and the user then chooses Reload
- **Then** the document the question asked about is reloaded and shown, and the other keeps its unsaved changes
- **And** the question names the document it asks about, a very long name cut short as in 7.4c

## 6. Resource footprint (viability gate)

> Scribobulate exists because another popular Markdown viewer holds ~594 MiB of
> VRAM (a GPU-canvas self-rendered pipeline). These rubrics encode the reason the
> project exists.
> **They are a go/no-go gate: footprint must be proven on a minimal proof-of-concept
> before significant feature work begins.** If the chosen stack cannot meet 6.1 and
> 6.3, the project pivots to a different stack or is scrapped.

### 6.1 GPU memory under hard ceiling
- **Given** a typical Markdown document open in the application
- **When** GPU memory use is measured (e.g. `nvidia-smi` on Linux/NVIDIA)
- **Then** the process holds VRAM **under the ceiling POLICY § Footprint verification states** — and far below that viewer's ~594 MiB

### 6.2 No GPU compositing pipeline held
- **Given** the application is running with a document open
- **When** its rendering configuration is inspected
- **Then** preview rendering uses software compositing (no full GL/GLES pipeline held for the lifetime of the window)

### 6.3 System RAM stays bounded
- **Given** a typical Markdown document open, including the WebKit render process
- **When** total resident memory (RSS across all the app's processes) is measured
- **Then** it stays within an acceptable ceiling confirmed by the viability spike (target: well under a few hundred MiB; exact number set once measured), and does not climb without bound across repeated live-reload cycles

### 6.4 On macOS, GPU memory is fixed overhead — not a rendering cost
> macOS composites every visible window through the GPU, so a literal zero
> reading (6.1's Linux formulation) is unattainable there and is **not** the
> gate. What must hold is that whatever the process does hold is *fixed
> overhead* rather than a rendering pipeline — the distinguishing evidence is
> that it does not grow with what the app is asked to draw.

- **Given** a typical Markdown document open on macOS
- **When** the process's GPU memory and GPU engine utilization are measured (e.g. Activity Monitor / `ioreg`), first while the window is resized between small and maximized, and then with documents of very different sizes at a fixed window size
- **Then** the reading stays far below 6.1's ceiling, **does not grow with window area**, **does not grow with document size or complexity**, and GPU engine utilization for the process stays at or near zero throughout — while system RAM (6.3) *does* rise with document size, confirming the document is rendered on the CPU
- **And** a reading that scales with either dimension, or sustained GPU engine activity, means software compositing is not active and **fails** this gate — that, not a non-zero byte count, is the macOS signal that 6.2 has been violated
- **And** the reading is the process's own accelerator accounting — its IOAccelerator (AGX) allocations and GPU engine time — and **not** the window's backing store: the IOSurface every Cocoa window is composited from scales with window area for any application, so counting it as GPU memory fails a build that passes

### 6.5 On Windows, GPU memory is fixed overhead — not a rendering cost
> Windows composites every visible window through the GPU, so a literal zero reading
> is unattainable there and is **not** the gate. What must hold is that whatever the
> process does hold is *fixed overhead* rather than a rendering pipeline: the
> distinguishing evidence is that it does not grow with what the app is asked to draw.
> The Linux formulation of 6.1 — that the app appears as **no GPU client at all** —
> is a property of that platform's accounting and must not be read as a byte
> measurement on Windows, or a healthy build fails a gate it actually passes.

- **Given** a typical Markdown document open on Windows
- **When** the process's dedicated GPU memory and GPU engine utilisation are measured, first while the window is resized between small and maximised, and then with documents of very different sizes at a fixed window size
- **Then** the reading stays far below 6.1's ceiling, **does not grow with window area**, **does not grow with document size or complexity**, and GPU engine utilisation for the process stays at or near zero throughout — while system RAM (6.3) *does* rise with document size, confirming the document is rendered on the CPU
- **And** a reading that scales with either dimension, or sustained GPU engine activity, means software compositing is not active and **fails** this gate — that, not a non-zero byte count, is the Windows signal that 6.2 has been violated

### 6.6 A re-render does not grow memory without bound
- **Given** a document with a local image open in a release build (an animated WebP)
- **When** the preview is re-rendered many times — theme switch, zoom, or live reload — after a few warm-up renders are discarded
- **Then** process memory does not grow repeatedly across the remaining renders: growth beyond what one single allocation accounts for stays under a per-platform bound taken from measured clean traces
- **And** one allocation made once and retained, flat before and after it, is not reported as growth wherever in the run it lands
- **And** total growth across the window stays under an absolute ceiling, so "only one allocation" can never excuse an unbounded one
- **And** a document with no images stays similarly flat
- **And** this is growth, not a ceiling: a large document may sit high; it must not keep growing

### 6.7 The previous render’s decoded picture is gone
- **Given** a document whose preview has decoded an image
- **When** the preview is re-rendered and the application has dropped every reference to the previous picture, including the render node tree
- **Then** that previous decoded object is gone (a weak reference to it is empty), with no main-loop pump and no forced frame count
- **And** this is only asserted under the Cairo renderer this project pins — the GL renderer at our GTK floor never releases the texture

### 6.8 A local image is decoded once until the file or its displayed size changes
- **Given** a contained local image that has already been shown
- **When** the preview re-renders for a theme switch or a live reload that does not change that file or the size it is drawn at
- **Then** the already-decoded picture is reused — the file is not decoded again
- **And** when the file’s contents change on disk, or zoom/fit changes the size it is drawn at, the next render shows the new decode
- **And** the cache cannot grow past a stated byte budget (least-recently-used entries leave)
- **And** a local SVG still re-rasterises at each zoom step rather than stretching a natural-size bitmap (13.11)

### 6.9 Decoding an image again leaves nothing behind
- **Given** an animated WebP
- **When** it is decoded many times with the image cache emptied each time, as happens when the cache drops it or the file changes
- **Then** process memory does not keep climbing, by the same measure as 6.6
- **Evidence, recorded here rather than in a commit message because it is what makes this rubric trustworthy**: this gate was written RED, against the decode path it now forbids, and measured at **+1.05 MB per iteration** on Linux with `tests/fixtures/anim.webp` (the same leak is ~12 MB per iteration on the 900×670 `assets/splash.webp`). It turned green only when the decode moved off the gdk-pixbuf route. Restoring that route reddens it again at ~10 MB per iteration while the cold-cache PNG control stays flat — so the gate is known to be able to fail, in both directions, rather than assumed to be

### 6.10 A playing animation does not grow memory
- **Given** an animation playing through many loops
- **When** its memory is sampled across those loops, after warm-up
- **Then** memory does not grow repeatedly across the samples, by the same measure as 6.6
- **And** a single one-time allocation, flat before and after it, is not reported as growth wherever in the run it lands

### 6.11 The growth gate distinguishes a step from a climb
- **Given** a planted series that steps once and is flat either side
- **When** the growth assertion is applied to it
- **Then** it passes, for every position the step can occupy in the series — including a step far larger than the bound on growth
- **And given** a planted series that climbs on every sample
- **When** the same assertion is applied
- **Then** it fails, and its message names the growth it measured and the part one allocation explains
- **And given** a planted series that climbs, falls once by more than it has climbed, and climbs again
- **When** the same assertion is applied
- **Then** it still fails: growth is judged over every stretch of the series, so a fall cannot cancel a climb on either side of it, and the message names the stretch whose growth it reports
- **Evidence, recorded here for the same reason as 6.9's**: the predicate was mutation-tested against the REAL gates, not only planted series. Retaining every decode (`std::mem::forget` on the loaded image) reddens 6.9 on the animated WebP: 3.34–3.36 MB of residual over a ten-sample window cleared the bound by only ~6%, so 6.9 samples twenty, where the same mutation reads 9.35 MB, about three times it; the PNG control reddens at 30.7 MB, and retaining every presented frame reddens 6.10's playback half at 34.5 MB. The bound is `memgate::footprint::GROWTH_BOUNDS`; clean runs read at most ~1.25 MB (macOS playback)

### 6.12 A single allocation too large to be warm-up still fails
- **Given** a planted series with exactly one increase, larger than the absolute ceiling on total growth
- **When** the growth assertion is applied to it
- **Then** it fails, so that "only one allocation" alone can never pass an arbitrarily large one

### 6.13 Opening and closing a window leaves nothing of it behind
- **Given** a window held open throughout, as the reader's own is
- **When** a second window is opened from it (View ▸ New Window) and closed again, many times, after a few warm-up cycles are discarded
- **Then** process memory does not grow repeatedly across the remaining cycles, by the same measure as 6.6
- **And** every widget of a closed window, and its editor's buffer with the document's text, is gone once the application has dropped its references and the main loop has drained — the only survivors allowed are the toolkit's own (GTK's shared tooltip window), named in the test so the list can only shrink. A survivor is reported by type, which names the root a leaked subtree hangs from
- **And** the cycle is the application's own: the window is built by the production path and ended by the production close
- **Evidence, recorded here for the same reason as 6.9's**: a window kept about 0.6 MB per cycle with no plateau over 80 cycles, which 6.6–6.10 could not see because no render repeats a retention owned by a window. Three independent retentions were found by weak reference and each, reintroduced on its own, reddens the finalization half: the editor Annotate card and the find bar each had a closure, reached from widgets inside them, that owned the widget it hid, stranding the card and the bar with the editor they point at; and a tab's editor never finalized because GtkSourceView 5.4.1 keeps `view → gutter → renderer → view` alive once line numbers are shown, broken by removing the line-number renderer (disposing the view instead aborts on newer GtkSourceView). A residue of about 0.14 MB per cycle (release build, 80 cycles, linear) remained and was the menu models: GTK 4.6.9 keeps every submenu model bound to a menu bar alive after its window closes (GTK4Rs/AP-387), and a valgrind run of 20 cycles showed every still-reachable block whose count equalled the cycle count to be a `GMenu`, its items or their strings. Building the File, Edit and Help menus, and the parts of View and Format no window changes, once per application and freezing them takes that to about 3 KB per cycle (80 cycles: +0.24 MB from the tenth on, against +7.9 MB before), which is what remains of the two per-window menus, View ▸ Documents and Format's insert section, and the footprint half's bound absorbs it. Edit's Select All section became a third, small per-window section later, for Focus Here's label (9.41). The finalization half cannot see a model, so a second assertion in it holds two live windows to the same File and Help submenu and the same Edit sections apart from Select All's, and a unit test holds the shared/per-window split


### 6.14 A long paragraph draws in time that grows with its length
- **Given** a paragraph of many thousands of lines with no blank line between them and the same formatting throughout
- **When** the preview draws it, on opening the document or after an edit in split view
- **Then** the time it takes grows in proportion to the paragraph's length, not with its square: doubling the paragraph roughly doubles the time, and the window is not frozen for seconds or minutes (measured on Linux, 40 000 lines: about five minutes before, a quarter of a second after)
- **And** the preview shows exactly what it showed when the paragraph was written piece by piece — the same text, formatting, links, anchors and copy as Markdown — whether the whole document is drawn or a folded section is opened in place

### 6.15 A paragraph too long for one text run still wraps
- **Given** a paragraph of several hundred thousand characters, more than the text layout can measure as one run, at any zoom and under any theme
- **When** the preview draws it — on opening, after a live reload, a zoom or theme change, or when a folded section holding it is expanded
- **Then** it wraps to the pane's width like any paragraph, never one overprinted row with the rest of the pane blank
- **And** an ordinary document draws exactly as before; nothing is added to it

---

## 7. Window & layout

### 7.0b The window carries the application's own icon on every platform
- **Given** Scribobulate is running, installed or not
- **When** the user looks at the title bar, the taskbar button, or Alt+Tab
- **Then** each shows Scribobulate's own application icon, never the toolkit's
  generic default
- **And** this holds without any platform install step having populated a
  filesystem icon theme — the icon resolves from the binary's own bundle

### 7.0c The app follows the operating system's light/dark setting
- **Given** the reading theme is left on **System**
- **When** the user has the OS set to dark, or switches it while the app is running
- **Then** the app's chrome and editor render dark without a restart
- **And** the window's title bar renders dark with them — never a light caption
  above a dark app
- **And** switching back to light reverses both

### 7.0d A maximized window stays maximized while a menu or dropdown is open
- **Given** the window has been maximized using the operating system's own
  maximize button (not a command inside the app)
- **When** the user opens any menu or dropdown — a menu-bar menu, the toolbar's
  reading-theme picker, a right-click context menu
- **Then** the window still fills the screen, both while that menu is open and
  after it closes, with no band of stale desktop left along any edge
- **And** restoring the window afterwards returns it to exactly the size and
  position it had before it was maximized

### 7.0e The operating system's own menus name and picture the app correctly
- **Given** Scribobulate is installed
- **When** the user meets the app somewhere the *system* presents it rather than
  the app itself — a file's "Open with" menu, the default-apps settings, the
  task manager, the executable's own properties
- **Then** it is called **Scribobulate**, never a file name and never a file
  name with an extension on it
- **And** it is shown with Scribobulate's own icon, never a generic placeholder
- **And** the same holds for a build that has never been installed

### 7.1 Layout modes
- **Given** the application is running
- **When** the user switches layout
- **Then** they can view editor-only, preview-only, or a side-by-side split

### 7.2 Layout persists across sessions
- **Given** the user has chosen a layout and window size
- **When** they reopen the application
- **Then** the previous layout and window size are restored
- **And** the window that was in front is in front again, with the others behind it in the order they had

### 7.3 Split-pane arrangement
- **Given** the window is in side-by-side split mode
- **When** the user activates View ▸ Swap Panes (or the toolbar toggle)
- **Then** the editor and preview panes exchange positions (editor moves to the right / bottom pane, preview to the left / top) while scroll sync and zoom continue to work correctly
- **And when** the user activates View ▸ Vertical Split (or the toolbar toggle)
- **Then** the split reorients from left/right (horizontal) to top/bottom (vertical), with both panes retaining their content and scroll sync
- **And** both controls are disabled (greyed) when the window is not in split mode
- **And** Swap Panes and Vertical Split are one app-wide preference: changing either in any window applies at once to every tab in every open window, new tabs and new windows start with it, and it survives a session restart

### 7.4 Clean shutdown with unsaved changes
- **Given** unsaved edits exist — in a previously-loaded file **or** a new/untitled document the user has typed into
- **When** the user closes the window, or quits the application (Ctrl+Q / the Exit menu)
- **Then** they are prompted to save, discard, or cancel rather than losing work silently
- **And given** the unsaved document is untitled (never saved to a file)
- **When** the user chooses Save in that prompt
- **Then** a Save As file chooser appears; choosing a location writes the content and the window closes — the work is not lost
- **And** the prompt window carries the application's name as its caption, like every other modal confirmation the application raises (the overwrite warning, the save-error report) — a dialog left untitled is rendered as a lone "." by the Windows native frame, in its title bar and in the taskbar
- **And given** a pristine new/welcome window the user has **not** edited
- **When** the user closes it
- **Then** it closes immediately with no prompt (no false friction)
- **And given** a window has several tabs, more than one of them dirty
- **When** the user closes that window (or quits the application)
- **Then** they are prompted once per dirty tab, sequentially — switching to that tab so the prompt is visibly about it — and choosing Cancel at any point aborts the whole close, leaving every tab exactly as it was

### 7.4a Choosing Save while closing a tab saves that tab's document
- **Given** an action to save the unsaved changes of a tab that is closing, while another tab is in front
- **When** the user chooses Save
- **Then** the closing tab's changes are saved, and then it closes
- **And** no other document is written, and the tab in front keeps its own unsaved changes until such time as an action to save that tab is invoked
- **And** if the save fails or is cancelled, the closing tab stays open with its changes

### 7.4b Text typed while a close is saving is asked about
- **Given** the user chose Save when asked about a closing document, and the Save As chooser is still open or the file is still being written
- **When** they type in any document that is closing
- **Then** that text is asked about before its tab or window closes

### 7.4c The question on closing names the document it asks about
- **Given** a document with unsaved changes, in front or not
- **When** closing its tab, the other tabs, its window or the application asks about those changes
- **Then** the question names the document as its tab does, "Untitled" included
- **And** a very long name is cut short, so the question's buttons stay on the screen

### 7.4d A second quit while the first is still asking changes nothing
- **Given** the user has quit with two or more windows open, chose Save for an untitled document, and the Save As chooser is still open
- **When** they quit again, and then finish the chooser
- **Then** no second question opens, and the next start brings back every window that was open at the first quit

### 7.4e A document saved on the way out no longer counts as unsaved
- **Given** the user chose Save when asked about a document that is closing
- **When** its window stays open after all, for example because they cancel an update at the question about the next window
- **Then** the status bar no longer says "Unsaved changes", and Save and Save All are unavailable unless something else there is unsaved

### 7.5 Reading position survives a mode switch; split panes are line-accurately synced
- **Given** the user has scrolled partway through a document in one view mode
- **When** they switch to another mode (preview, edit, or side-by-side)
- **Then** the new view stays at approximately the same relative position rather than jumping back toward the top
- **And given** the user repeats the mode round trip several times
- **Then** the reading position does not accumulate — after several round trips it is still within tolerance of where it started, not several steps away from it, and in particular has not been walked to the end of the document
- **And given** side-by-side split with a document of uneven block heights (headings/code/tables mixed with prose)
- **When** the user scrolls either pane
- **Then** the other follows so the **same document position** stays aligned across both panes (the heading/line at the top of one is at the top of the other) — **line-accurate**, not merely the same 0–1 fraction, which drifts when a source line renders taller than the next; typing (which re-renders the preview) neither breaks the alignment nor blanks the preview
- **And given** any edit made there, with the caret on screen or scrolled out of view
- **When** the preview has re-rendered
- **Then** it shows the place the editor shows, and stays there; it never comes to rest at the end of the document
- **And** no other part of the document is seen in it on the way, not even for one frame
- **And** in edit/split the outline highlights the heading at the **caret** (the working position), tracked live as the caret moves
- **And given** a mode switch or an explicit Reload rebuilds the preview
- **Then** the rebuilt preview is never scrolled sideways — its content starts at the pane's left padding with no horizontal scrollbar, on every rebuild and not merely on most of them
- **And given** the editor is scrolled so that its top line is partly out of view
- **When** the user changes the view mode, or picks another theme from another tab, and is shown the editor again without having scrolled in between
- **Then** its text has not moved, unless the pane's new width wraps the paragraph at the top differently; that paragraph's text then stays at the top
- **And given** a long document whose editor is still being laid out after a mode switch
- **When** the user scrolls the editor by any means
- **Then** they stay where they scrolled to, and the next mode switch keeps that place
- **And** at the very end of a document the two still agree on the text at the top, so one pane may reach its end while the other stops short of its own: what shows last can be taller in one than in the other

### 7.5h The split stays aligned inside a block taller than the pane
- **Given** Side by Side, and a block that fills several screens: a paragraph of many lines or of one very long line, a code block or a table
- **When** the reader scrolls either pane to a place inside it
- **Then** the other pane shows at its top the same text, to within a row of either pane; in a table, the same row
- **And** scrolling one way through the block and past its edges never moves the other pane back, and never moves the pane being scrolled

### 7.5i The split goes through a picture
- **Given** Side by Side, and a picture written on a line of its own, taller than the pane
- **When** the editor's top edge is part of the way down that line
- **Then** the preview's top edge is the same part of the way down the picture, and the other way about; clicking into the other pane there moves neither
- **And** with a blank line under the picture at the editor's top edge, the preview is at the bottom of the picture, not back at its top
- **And when** the reader's scroll of the editor would carry the preview past the picture in one step
- **Then** the preview goes there over about a fifth of a second, so the picture is seen to pass, while the editor moves at once; scrolling on keeps it going without falling further behind
- **And** so it does however long that scroll has gone on, a flick still coasting included
- **And** it is there at once when animations are off or reduced motion is asked for, and for any move the reader did not make by scrolling the editor; taking hold of the preview stops it where it is

### 7.5g A scroll made just before leaving a tab reaches both panes
- **Given** Side by Side, in one of several tabs
- **When** the reader scrolls either pane and goes to another tab at once
- **Then** on return both panes show the place the reader scrolled to

### 7.6 A tab dragged into another window moves there
- **Given** two Scribobulate windows are open
- **When** the user drags a tab from one window's tab strip and drops it onto the other window's tab strip
- **Then** the tab (its content, undo history, and current view mode) moves into the destination window, and disappears from the source
- **And given** the same setup
- **When** the user drags a tab and drops it back onto its OWN window's strip
- **Then** nothing crosses window boundaries — that drag reorders in place (15.6) instead
- **And given** the same setup
- **When** the user drops the dragged tab anywhere else on the other window — its editor, its preview, its sidebar or its toolbar — rather than exactly on its tab strip
- **Then** the tab moves into that window exactly as if it had been dropped on the strip; no new window opens
- **And when** the user drops a tab anywhere on its OWN window off the strip
- **Then** the tab stays in that window and no new window opens; only a drop outside every Scribobulate window opens one (7.10)

> Formerly required holding Shift to cross a window boundary (a plain drag
> reordered in-window only); widgets/tab's custom tab strip retired
> that gate — it existed only to keep a hand-rolled `GtkDragSource` from
> racing `GtkNotebook`'s own private reorder gesture (GTK4Rs/AP-60), and
> a fully-owned strip has no second gesture to race. A plain drag now
> reorders, escalates to cross-window, or drops to the desktop based purely
> on where it ends up — matching ordinary browser tab-strip behavior.

### 7.7 A window emptied by a tab move closes itself
- **Given** a window has exactly one tab open
- **When** that tab is dragged into another window or dragged onto the desktop
- **Then** the now-empty source window closes automatically rather than being left open with nothing in it
- **And** it closes only once the platform has finished with the drag, not when the tab leaves: until then it stays where it is, open and unresponsive to input, never hidden or minimised; a tab that reaches it in the meantime (a new document, an opened file) makes it responsive again and keeps it open
- **And** a drag the platform reports as cancelled after a drop already took the tab leaves the tab where the drop put it, rather than also popping it out into a new window
- **And given** a window has exactly one tab open
- **Then** View ▸ Move Tab to New Window (menu item, toolbar button, and accelerator) is disabled — moving a window's only tab there would just leave an identical, empty-of-purpose window behind, so this specific path never arises through the command (TDD 15.4)

### 7.8 A single-tab window can still receive a dragged-in tab
- **Given** a window has only one document open
- **When** the user drags a tab from another window toward it (or, with only one Scribobulate window open, looks at its tab strip)
- **Then** the tab strip is always visible and accepts the drop, landing the dragged tab there — the strip no longer hides at exactly one tab, even when this is the only open Scribobulate window (see TDD 15.7: a hidden strip has zero allocated height and cannot be a drag source OR a drop target, which used to make a lone window's own sole tab permanently undraggable)

### 7.9 Dragging a tab shows where it can be dropped
- **Given** the user is dragging a tab
- **When** the drag passes anywhere over a Scribobulate window — its tab strip, editor, preview, sidebar or toolbar, its own window included
- **Then** that window's tab strip visibly highlights (glows) for as long as the drag hovers over the window, and stops as soon as it leaves
- **And when** something other than a Scribobulate tab is dragged over the window (a file, selected text)
- **Then** the strip does not highlight

### 7.9a A dragged tab is represented by an image of itself under the pointer
- **Given** the user has begun dragging a tab
- **When** the pointer moves, whether over a valid drop target or not
- **Then** an image of the dragged tab — its label and close button, at full strength — follows the pointer for the duration of the drag
- **And** the presence of a pointer-following *surface* does NOT satisfy this: a drag surface is created, correctly sized, and tracks the pointer even when nothing has been painted into it, in which case it shows whatever was already on screen behind it. Verify the **content** is the tab (correctly framed, its own label legible), not merely that something moves with the cursor — the two are indistinguishable at a glance and that is precisely how this went unnoticed

### 7.10 Dragging a tab onto the desktop opens a new window (X11)
- **Given** a Linux desktop running X11
- **When** the user drags a tab off its window's strip and releases it over empty desktop space
- **Then** a new window opens containing that tab

### 7.11 A tab's own `×` button closes it without switching to it first
- **Given** a window has two or more tabs open, and the tab in question is NOT the active one
- **When** the user clicks that tab's own `×` close button (revealed on hover, or always shown on the active tab)
- **Then** that specific tab closes — prompting to save first if it's dirty — without ever making it the active tab, and whichever tab was already active stays active throughout (unless the tab being closed WAS the active one, in which case a neighboring tab becomes active exactly as Ctrl+W already does)
- **And given** the window has exactly one tab
- **Then** clicking its `×` closes the whole window (same single-tab rule as Ctrl+W)

### 7.12 A tab's right-click context menu offers per-tab commands
- **Given** any tab in the strip
- **When** the user right-clicks it
- **Then** a context menu appears with Save, Save As, Close Tab, Close Other Tabs, Move to New Window, Copy Full Path, Copy Document, Reload, and Rename, each acting on THAT tab specifically (not necessarily the active one) — Close Other Tabs is disabled when it is the window's only tab, and Move to New Window is disabled under the same single-tab condition View ▸ Move Tab to New Window already uses (TDD 15.4)

### 7.13 The tab context menu is keyboard-navigable
- **Given** a tab's right-click context menu is open, each row showing one letter underlined
- **When** the user presses that bare letter (no modifier)
- **Then** the corresponding command runs on that tab — `s` = Save, `a` = Save As, `c` = Close Tab, `o` = Close Other Tabs, `m` = Move to New Window, `f` = Copy Full Path, `d` = Copy Document, `r` = Reload, `n` = Rename — with each letter matching the access letter of the same command's File-menu (or View-menu, for Move to New Window) surface where one exists and is not already taken in this menu
- **And** a disabled row (Close Other Tabs on the window's only tab; Save on a clean tab with its backing file present) ignores its access key

### 7.14 Close Other Tabs prompts for dirty tabs sequentially
- **Given** a window with several tabs, more than one of the OTHER tabs (not the right-clicked one) dirty
- **When** the user invokes Close Other Tabs on a tab
- **Then** the clean other tabs close immediately, and the dirty ones are prompted to save/discard **one at a time** — switching to each so its prompt is visibly about it — never several stacked dialogs at once (parity with §7.4's window-close sweep)
- **And** choosing Cancel (or backing out of a Save As) aborts the batch: the remaining un-prompted dirty tabs stay open, already-closed tabs stay closed, and focus returns to the kept tab

### 7.15 Reading position survives a horizontal window resize
- **Given** the user has scrolled partway through a long document in preview or split mode
- **When** the window is resized horizontally — narrower or wider, including a **repeated incremental drag** of the frame edge (not just a single step)
- **Then** the preview keeps the same reading line at the top of the viewport: the re-wrapped text does not drift upward toward the start of the document, not even cumulatively across the many resize steps of a drag (parity with §3.2 reload and §13.7 zoom — the reading position is preserved across every re-layout, rebuild *or* re-wrap)
- **And** this holds when an external reload arrives *during* the resize — the reload re-anchors to the same tracked reading line rather than to a transiently clamped near-top position

### 7.15a A new layout of the same text leaves each pane on the text it was showing
- **Given** Side by Side with its panes at the same place or at different ones, or Edit or Preview alone, scrolled anywhere in a document, its end included
- **When** the text is laid out anew: a zoom, a theme change, a resize of the window, a drag of the divider, the sidebar shown or hidden
- **Then** each pane shows at its top the text it showed there before, within a line, or is scrolled as far as it goes when the document now ends sooner
- **And** undoing the change, however often the two are repeated, brings back the same text
- **And** the reader's next scroll, or a command that goes somewhere, is not undone by it, and in Side by Side brings the other pane along
- **And** a click, a letter or a modifier key while the page is still being measured moves neither pane; only input that scrolls a pane is taken for the reader moving it

### 7.15b The preview scrolls no further than its text
- **Given** a document in Preview that is longer than the pane
- **When** the reader scrolls it to its end, straight after opening it or while the pane changes height
- **Then** the last line stands as far above the bottom edge as it always does, with no more empty space below it, and a reload does not change that

### 7.15c Typing brings the caret into view, however soon after a new layout
- **Given** a long document in Edit or Side by Side, scrolled until the caret is out of view
- **When** the text is laid out anew, by any change 7.15a names or a change of view that leaves the editor shown, and the user types at once
- **Then** the editor scrolls so that the caret is in view, as it does when they type later, without another key being needed
- **And** if the user scrolls away after typing, the editor stays where they scrolled it
- **And** Page Down and Page Up in a layout at rest move the page by a whole page, wherever on it the caret is, and so does the first press after Ctrl+Home or Ctrl+End: the page is not taken back to the end the first key went to

### 7.15d A page at its top keeps the space above its first line
- **Given** a document in Preview or Side by Side, with its page at the very top or so little scrolled that part of the empty space above the first line still shows
- **When** the text is laid out anew by any change 7.15a names, the document reloads, or the user changes between Preview and Side by Side, in the tab in front or in one behind it
- **Then** the page stands where it stood: that space is neither scrolled away nor brought back, and only grows and shrinks with the zoom
- **And** in Side by Side, scrolling the editor back to its very top brings the page to its very top

### 7.15g A long paste leaves the caret in view
- **Given** a document in Edit or Side by Side, and a clipboard holding many screens of text, plain or formatted
- **When** the user pastes it, at the end of the document or in the middle of it
- **Then** the editor scrolls to the caret after the pasted text, however long it is
- **And when** the user cuts a block that reaches far above the page
- **Then** the editor scrolls to the caret where the block was

### 7.15f A key that pages straight after a new layout goes on from the reader's place
- **Given** a long document in Preview or Side by Side, its preview focused, scrolled to some place
- **When** the text is laid out anew by a zoom or a resize, and the reader presses Page Down, Page Up or a line key while the page is still being measured
- **Then** the preview moves as far from the place it showed as the same key moves it once the page is measured, within two lines of text
- **And** Ctrl+Home or Ctrl+End ends at its end of the document though the page is still being measured, and a page or line key pressed at any moment after it counts from that end

### 7.16 Dragging a tab onto the desktop opens a new window (macOS)
- **Given** a macOS desktop
- **When** the user drags a tab off its window's strip and releases it over empty desktop space
- **Then** a new window opens containing that tab (same outcome as 7.10 on X11)

### 7.17 An installed Scribobulate carries its own icon everywhere
- **Given** Scribobulate has been installed for the platform — `packaging/linux/install.sh` on Linux, the `.app` bundle on macOS, or an equivalent OS packaging step — and is running
- **When** the user looks at the title bar, the taskbar/dock, or the window switcher
- **Then** each shows Scribobulate's own application icon, never the toolkit's generic default
- **And** an *uninstalled* run is not held to this: the surfaces the OS owns (taskbar/dock, switcher) may show a generic icon, because on some platforms an unpackaged binary has no application identity to attach one to
- **And** Help ▸ About shows the app icon as its logo even on an *uninstalled* run — that surface is served by the bundled GResource rather than by OS packaging, so it must hold either way

### 7.18 The app never becomes unresponsive after a popover-owning tab is closed, moved, or reloaded
- **Given** a contextual popover (e.g. the code-block marker popover) is open
- **When** the tab it belongs to is closed, moved to another window, or its document is reloaded from an external change
- **Then** the app remains fully responsive to clicks and keyboard input afterward — it never becomes silently unresponsive as though it still held an input grab

### 7.19 A dialog raised over a full-screen window opens inside it
- **Given** a document window has been put into the operating system's own full-screen mode using the OS's control (the green button on macOS), so it occupies the whole display
- **When** the user opens any dialog the app raises over that window — Help ▸ About, or the Save/Discard/Cancel prompt for unsaved changes
- **Then** the dialog appears at its own modest size, floating over the document window, in the same full-screen workspace — the display never switches away from the document to show the dialog somewhere else
- **And** the dialog is dismissable exactly as it is in a normal window: Escape closes About and cancels the confirmation, and all three confirmation buttons act
- **And** when it closes, the document window is showing its content again — fully painted, never a black or blank rectangle where the document was
- **And** the document window is still full-screen afterwards, and the green button still takes an ordinary window into full-screen as before

### 7.20 A tab opened into a full tab strip lands after the others and is visible
- **Given** a window whose tab strip already overflows — more open documents than fit, so the strip shows its scroll chevrons — and whose tabs have been through the states a real session puts them in (a background tab shows, then loses, its loading spinner; tabs are re-titled as documents open and save)
- **When** the user opens another document into that window, or creates a new one
- **Then** its tab is drawn **after** the last existing tab, evenly spaced with the rest — never on top of its left-hand neighbour, and never leaving two labels superimposed
- **And** the strip scrolls far enough to show the new tab **in full**: it is the active tab, so it must be visible, not clipped past the right-hand edge
- **And** the tabs that were already there stay evenly spaced, whatever changed their widths earlier in the session

### 7.22 A freshly opened document puts the working position at its beginning
- **Given** a document is opened, or restored from the previous session
- **When** it is first shown in the editor — by the view-mode action, the toolbar button, or session restore
- **Then** the caret sits at the beginning of the document, and the footer's line/column indicator reads the first line
- **And** the outline sidebar highlights the document's first section, not its last
- **And** this governs only a document's first showing; a later reload from disk, manual or automatic, is not a fresh open (3.2a covers the automatic one)

### 7.25 A window shows hover cursors however it was opened

- **Given** a window is opened while the pointer is somewhere else entirely — a second document opened from an already-running application, or a launch that puts the window somewhere the pointer is not
- **When** the pointer is moved onto text, a link, a task checkbox or a code block's copy button in that window
- **Then** each shows its own cursor on the first hover, with no click needed anywhere first to make cursors start working
- **And** leaving the window and returning keeps them working
- **And** this holds independently for every window the application opens — one window's behaviour never decides another's

### 7.26 The tab strip stays drawn while typing
- **Given** a document open in split mode
- **When** the reader types steadily, pausing between words, including after the tab's label has gained its unsaved-changes marker
- **Then** the tab strip is drawn on every frame — never blank — and no `Trying to snapshot … without a current allocation` warning names the tab strip
- **And** a relabel that leaves a tab's text unchanged does not lay the strip out again; one that changes it (a filename, the unsaved-changes marker, a deleted-file badge) has the strip laid out before it is next drawn

### 7.27 Dragging a tab onto the desktop opens a new window (Windows)
- **Given** a Windows desktop
- **When** the user drags a tab off its window's strip and releases it over empty desktop space
- **Then** a new window opens containing that tab (same outcome as 7.10 on X11 and 7.16 on macOS)

### 7.28 The split view stays drawn while typing
- **Given** a new, unsaved document in split mode (any arrangement)
- **When** the reader types steadily, with pauses both shorter and longer than the live-preview delay
- **Then** the tab strip, the preview and the editor are drawn on every frame — never blank, not even briefly — and no `Trying to snapshot … without a current allocation` warning appears
- **And** each preview re-render asks for the view to be re-measured, not merely re-allocated

### 7.29 A toolbar click lands on the button under the pointer
- **Given** a document window, whether in a normal window or the operating system's own full-screen mode
- **When** the reader clicks a toolbar button, including right after a tooltip has shown, the menu bar has slid in, or another window has had the focus
- **Then** that button acts on the first click: never a click that does nothing, never the neighbouring button
- **And** each button's tooltip follows the pointer, appearing for the button under it and hiding when the pointer leaves
- **And** in full screen the window's own buttons work whenever its title bar is showing, and leaving full screen gives the window its normal title bar back

### 7.30 A reader can always leave full screen
- **Given** a document window in full screen, however it got there — the reader's own choice, a restored session, the operating system's own control, or the window manager
- **When** the reader chooses View ▸ Full Screen, or presses its shortcut (the platform's usual one)
- **Then** the window leaves full screen and returns to the size it had before, and choosing it again puts the window back in full screen
- **And** the View menu shows whether the window is in full screen at that moment, whichever way it entered or left, and holds no second full-screen item beside it

### 7.31 Changing the view mode gives the keyboard to the document
- **Given** a document in any view mode, and the keyboard focus anywhere in its window (the document, the find or replace field, a sidebar's list or filter box, a toolbar button) or nowhere
- **When** the user changes to another view mode by shortcut, toolbar button or View menu, whether or not that pane has been shown before
- **Then** the document has the keyboard, so the paging and arrow keys act on it without a click: the pane shown, or the editor on entering a split
- **And** giving it the keyboard moves neither the caret nor the reading position (7.5)

### 7.32 Hiding a sidebar section gives the keyboard back to the document
- **Given** the outline or the annotations list is shown, and the keyboard is in it (its list, its filter box, its × button)
- **When** the user hides it by any means
- **Then** the document has the keyboard, never the sidebar's divider: Page Down pages the document
- **And** hiding it with its toolbar button does the same wherever the keyboard was
- **And** hiding it by shortcut while the keyboard is elsewhere (the document, the find field) leaves the keyboard there

### 7.33 A new window, and a reload, leave the keyboard in the document
- **Given** the application is started with a file, with none, or on a restored session of several windows and tabs, or a further window opens (a file opened into its own window, New Window, Move Tab to New Window)
- **When** the window appears
- **Then** its document has the keyboard, in the pane its view mode shows (the editor in a split), so Page Down works before the first click; never a toolbar button
- **And** this neither scrolls the document nor brings a window to the front, and a control the user takes afterwards keeps the keyboard
- **And when** the user reloads the document explicitly in a split
- **Then** the keyboard stays with the pane last worked in, the editor or the preview

### 7.34 Typing after leaving Preview goes in where the reader is
- **Given** a document scrolled in Preview, and nothing selected in the editor
- **When** the user changes to Edit or Side by Side, and the editor's caret would be out of view there
- **Then** the caret is on the line put at the top of the editor, so typing and Page Down act on what is shown
- **And** a caret that is in view does not move, nor does any caret when the user came from the editor and did not scroll in Preview
- **And** that line stays at the top of the editor however soon after the change the user types

## 8. Single-instance lifecycle

> One process, many windows. Launching the app repeatedly must not spawn
> duplicate processes — each process pays the full WebKit footprint.

### 8.1 Second launch reuses the running process
- **Given** the application is already running with a document open
- **When** the application is launched again with a path to a different Markdown file
- **Then** that file opens in a new window belonging to the existing process, and no second application process is created

### 8.2 Re-opening an already-open file focuses it
- **Given** a document is already open in some tab of some window (active or in the background)
- **When** the application is launched again with that same file's path from a source that carries a desktop activation token (a file manager, "Open With", `gtk-launch`, `gio open`, or equivalent)
- **Then** the window containing that tab is focused and that tab becomes the active one, rather than a duplicate window opening
- **And given** the second launch instead comes from a bare shell command with no activation token (e.g. `scribobulate path` typed directly into a terminal)
- **Then** the window-manager's focus-stealing prevention may legitimately substitute a taskbar/demands-attention flash for an actual raise-and-focus — this is desktop-level behavior common to virtually every application, not an app bug, and is not something `gtk_window_present()` can or should override (researcher-verified, GTK4Rs/AP-54); verify this rubric via a tokened launch method, not a bare terminal command
- **And given** macOS, where the launch can bring the running copy forward, **then** its window comes to the front for a bare shell command as well

### 8.2a A launch arriving during startup is never a second startup
- **Given** the process has been launched once and is still starting up — session restore reads each tab's document one at a time, so for the whole of that interval no window exists yet
- **When** a second launch arrives (bare, or carrying file arguments) and is handed to the running instance
- **Then** it is treated as a re-activation, not as a cold start: the session is restored once and crash recovery offers once, however many launches land inside that interval
- **And** the second launch does what a re-activation always does — a blank document, or its named files as tabs
- **And given** a bare launch and a launch carrying files made in the same instant, and the file launch became the primary process, so the bare one arrives as a re-activation
- **Then** the bare launch still gets what it asked for: the saved session is restored once (a document the file launch already opened is not given a second tab), alongside the file launch's own files, within a few seconds of the file launch's start; a bare launch arriving after that is an ordinary re-activation, a blank document
- **And** "is this the cold start?" is claimed **synchronously**, by one claim every entry point takes, rather than derived from observable state; a predicate over state the authorised work will itself change is true for as long as the work is pending, which is precisely the interval in question
- **Rationale, so it is not re-derived as an optimisation:** a duplicate restore gives every document two tabs, each with its own baseline, file monitor and swapfile, so saving in one raises an external-change decision in the other. It is reachable exactly when restore is slow — large session, slow storage — and a slow start looks like nothing happening, which is what prompts the second launch

### 8.2b One invocation naming a file twice opens it once
- **Given** a single launch or `open` invocation whose arguments name the same document more than once — two spellings of one path, or overlapping globs a shell expanded without deduplicating
- **When** it is handled
- **Then** exactly one tab backs that document, and the duplicate names are absorbed rather than opened
- **And** the comparison is the same one that decides whether a file is already open, so two spellings are one file here exactly as they are there
- **Rationale:** deduplicating against already-open tabs answers a different question and leaves this one open. Two tabs on one document each carry their own baseline, file monitor and swap file, so saving in one raises an external-change decision in the other

### 8.2c Following a slow link twice opens its document once
- **Given** a link to a document that is not open, whose file is slow to read
- **When** the user follows the link again before the document appears
- **Then** the document opens in one tab, which is shown

### 8.3 Independent window lifecycle
- **Given** multiple document windows are open in the one process
- **When** the user closes one window
- **Then** the remaining windows stay open and the process keeps running; closing the last window exits the process at once, however long it has been open and whichever way the window was closed, Quit included

### 8.4 Footprint does not scale per process
- **Given** several documents opened as several windows in the single process
- **When** GPU and system memory are measured
- **Then** the engine is shared (footprint grows modestly per window, not by a full new ~WebKit-process baseline per document)

### 8.5 `--new-instance` forces a separate process
- **Given** the application is already running
- **When** it is launched again with `--new-instance` (or `-n`)
- **Then** a brand-new, independent process starts (it does not activate or hand its arguments to the running instance), so a development build can run alongside the everyday one; any file path given still opens in the new process
- **And** it leaves the saved windows to the copy that was already running, however long either runs: started without a file it opens an empty window, it brings back none of that copy's windows or unsaved work, and its own windows do not come back later
- **And given** a separate copy started while no other was running, so that it brought the saved windows back itself
- **When** the everyday copy is started beside it, with or without a file
- **Then** the everyday copy brings the saved windows back too, and from then on only its windows are remembered, whichever copy ends first and however it ends
- **And** unsaved work in either copy is never lost: after a crash of either or both, it comes back at the next start with no other copy running, each edit once

### 8.7 A force-killed instance never wedges the next launch
- **Given** the application was terminated without running its shutdown path — force-quit, `kill -9`, or a crash — so any rendezvous state it left behind (a lock, a socket, a registration) was never cleaned up
- **When** the application is launched again
- **Then** it starts normally and becomes the new primary, taking over and discarding the abandoned state rather than refusing to launch, hanging, or silently starting a second process that later rubrics in this section would then fail on
- **And given** the running instance holds the primary role but is not yet, or no longer, able to answer a handoff (mid-startup, or shutting down)
- **Then** a launch that cannot complete the handoff still opens the user's document — an independent process is the correct fallback, because failing to open a file is a worse outcome than a duplicate one
- **And given** the running instance is frozen
- **When** a file is opened with a second launch
- **Then** the file opens in a process of its own once the running instance has not answered for about 25 seconds, and that process neither restores nor saves over the windows of the frozen instance, which works as before if it runs again and does not open the file a second time
- **And** at whatever point it froze, that wait is one, not one for each step of the handoff; and a running instance that later launches cannot reach at all keeps its saved windows in the same way
- **And** an instance that is only shutting down is never taken for a frozen one: a launch made meanwhile takes its place: without a file it brings the saved windows back, with one it opens that file, once; no launch is reported as handed over unless the running instance took it
- *(This rubric exists because a hand-rolled rendezvous can strand state in a way GIO's D-Bus registration cannot: a bus name vanishes with its process, whereas a lock file and socket outlive theirs. It is numbered 8.7 rather than 8.6 because `tests/MANUAL-TEST.md` already uses 8.6 for the per-window memory-reclamation gate.)*

### 8.7a Launched again right after a crash, it brings everything back
- **Given** a copy that crashed or was killed a moment ago, with unsaved text, whether or not other sessions are open
- **When** the application is launched again, at once or later
- **Then** the session's windows and the unsaved text come back, after waiting up to a minute for the system to end the old copy
- **And** a running copy, a frozen one included, is never taken for one that is ending, and a name another copy holds is never taken from it

---

### 8.8 A command-line switch is never opened as a document

- **Given** the application is launched from a terminal with an argument that begins with a dash — whether one it understands, one it does not, or one belonging to the toolkit
- **When** that launch happens, with or without an instance of the application already running
- **Then** the argument is answered as a switch in the process that was launched: `--help` prints usage, `--version` prints the version, and an unrecognised switch is refused with a non-zero exit
- **And** it is never handed to a running instance as a file to open, on any platform — a switch and a filename are not interchangeable, and the answer does not depend on whether something was already running
- **And** every platform gives the same answer to the same argument
- **And** a document whose name genuinely begins with a dash can still be opened, by ending option parsing with a bare `--` first

### 8.9 A named instance reuses only itself
- **Given** a named instance is running
- **When** the application is launched again with the same instance name and a document
- **Then** the document opens in the running named instance, and no new process starts
- **And** a launch with a different name, or with no name, neither reaches nor is reached by it: each starts or reuses its own process

### 8.10 Instance names are checked before anything starts
- **Given** a launch whose instance name is not 3 to 32 of ASCII letters, digits, spaces, hyphens and underscores, does not start with a letter or digit, or ends with a space — or, on Windows, is a device's name such as `con` or `nul`
- **When** it starts
- **Then** it prints why the name is refused, exits with a failure status, and opens no window
- **And** the name is never repaired into another one, and the launch never falls back to the default instance

### 8.11 Capitals aside, every name is its own instance
- **Given** launches with instance names that differ in capitals only (`Work`, `WORK`, `work`)
- **When** they start
- **Then** they select the same instance: one application ID, one folder, one process
- **And** names that differ in anything else are different instances, each with its own of both, including `Vet notes`, `vet_notes` and `vet-notes`
- **And** the folder, the application ID and the program name are spelled from the name with letters lower-cased, a space as `_s`, a hyphen as `_h`, an underscore as `__`, and a `_` ahead of a leading digit, on every platform; a name of letters and digits that starts with a letter is therefore spelled lower-cased and nothing more (`--instance Work` keeps its state in `instances/work`)
- **And** the case as typed is kept only where the name is shown (8.16)

### 8.12 Each named instance keeps its own state
- **Given** two named instances, or a named instance and the default one, with no XDG directory redirected
- **When** each is used and closed
- **Then** each restores only its own windows and documents, and crash recovery offers each only its own unsaved work
- **And** all of them keep that state under the one state home, one folder per instance, readable only by the user
- **And** the settings file (`config.toml`) and the reading-theme definitions (`themes.toml`) are shared by all of them, while what a session remembers (the chosen reading theme, toolbar and split layout, windows and zoom) is each instance's own

### 8.13 The default instance never touches the named instances' state
- **Given** one or more named instances with state under `<state home>/scribobulate/instances/`
- **When** the default instance saves its session, prunes its crash-recovery files, rotates its log, prunes its crash reports, or starts with no saved session
- **Then** nothing under `instances/` is read, changed or deleted
- **And** no named instance touches the default instance's files or another named instance's folder

### 8.14 The XDG directories still choose where things live
- **Given** a named instance launched with `XDG_STATE_HOME` and/or `XDG_CONFIG_HOME` pointing elsewhere
- **When** it runs
- **Then** its state lives under that state home and its settings come from that config home, exactly as for the default instance

### 8.15 A launch without a name is unchanged
- **Given** an existing installation with a saved session
- **When** it is launched without `--instance`
- **Then** it restores that session from where it always was, and reuses or is reused exactly as before (8.1, 8.5)

### 8.16 A named instance says which one it is
- **Given** a named instance
- **When** any of its windows is shown
- **Then** the window title ends with the application name followed by ` | ` and the instance name in the case it was typed with when the instance started (e.g. `--instance Work` gives "notes.md — Scribobulate | Work")
- **And** a later launch that reaches the instance with a different spelling does not change its titles
- **And** a window of the default instance keeps today's title, with no ` | <name>` suffix (e.g. "notes.md — Scribobulate")

### 8.17 A named instance has its own desktop launcher
- **Given** an instance launcher installed for a name (Linux)
- **When** it is started from the desktop, and started again with a document
- **Then** both reach the same named instance, its windows group under that launcher rather than under the default Scribobulate entry, and opening a Markdown file from the file manager still uses the default instance

### 8.18 A file pattern is never taken for a file name
- **Given** a launch naming a file pattern (`*`, `?` or `[...]`) that names no existing file — on Linux and macOS because the pattern matched nothing (bash passes it through), on Windows because its shells never expand
- **When** the app starts, or a running instance receives the launch
- **Then** the pattern opens every file it matches, sorted, in one window; a pattern that matches nothing opens no tab, and the window the launch opens or brings forward says `No files match <pattern>` — a launch naming only such patterns opens the window a launch naming nothing would, and a long notice wraps, and one too long for the window even so shortens with "…" while the status bar keeps it whole; a file that exists under a name with those characters still opens as itself, and a missing name without them is still a new document

### 8.19 A file asked for while the application is in front opens at once
- **Given** Scribobulate is the application in front, and idle
- **When** another program or a script asks the system to open a document in it
- **Then** the document appears without waiting for any input, focus change or timer

### 8.20 A file opened while the application is quitting stays open
- **Given** the user has quit, and a question about unsaved changes is still open
- **When** another launch opens a file in a new window, and the user then answers every question with Save or Discard
- **Then** that window stays open, and the next start brings back the windows open when that copy ends

### 8.20a Quitting again does not lose a window opened since
- **Given** the user has quit, a question about unsaved changes or its Save As chooser is still open, and another launch has opened a file in a new window
- **When** the user quits again before answering
- **Then** the second quit does nothing: the new window stays open, as in 8.20, and closes at a quit made after the first has finished

### 8.20b A window being closed takes no document
- **Given** a window is being closed: a question about its unsaved changes, or the Save As chooser that question led to, is still open, or it waits for an export to stop
- **When** a document arrives that would go into it: another launch opens a file, or File ▸ Open, a link followed in that window, a tab dragged from another window or a recovered document would add it there
- **Then** it does not go there, not even into an untouched empty tab. An opened file or link gets a window of its own, a dragged tab is not taken, and a recovered document goes to another window or waits for the next start. A close that is called off leaves the window taking documents as before

### 8.21 Whether a session is open can be told
- **Given** the everyday session or a named one
- **When** any process that owns it is alive, a frozen one included, and a separate copy (8.5) that borrowed it included
- **Then** it is found to be open, and once the last such process has ended, however it ended, it is found closed
- **And** a launch that only hands its documents to a running copy owns nothing
- **And** finding out creates and changes nothing, and no launch is refused by it or waits for it, but for one: a launch that is to own the session, or to borrow it, waits before it reads anything until no other process holds it as its own, for at most 2 seconds

### 8.22 A running copy can take another name
- **Given** a running copy of one session
- **When** it claims another session's name and then keeps it
- **Then** launches for the new name reach it from the moment it is claimed, with their documents and the right to come to the front, and launches made for the old name after it is kept no longer do
- **And** on Linux and Windows a launch already sent to the old name is still delivered; on macOS one not yet answered starts a copy of its own under the old name
- **And** a name another process holds is refused with nothing changed, and a claim abandoned leaves nothing behind
- **And** it can move again, to a third name or back to one it had

### 8.23 What is taken for a stored session
- **Given** a place where a named session would be stored
- **When** the application asks whether that session exists, or lists the stored ones
- **Then** a place holding nothing but the marks of who has it open is no session
- **And** where that cannot be told, it is taken for a session, and one whose openness cannot be told is taken to be open

### 8.24 The taskbar follows a session to its new name
- **Given** a running session on Linux, with any number of windows
- **When** it takes another name, saved as another session or renamed
- **Then** the taskbar counts its windows to the new name, under that session's launcher where it has one, at once and without a restart
- **And** so it does the windows opened afterwards, and after each further change of name

## 9. Menu bar, toolbar, and actions

### 9.1 File ▸ New Document opens a tab in the current window
- **Given** the application is running with a document open
- **When** the user selects File ▸ New Document or presses its shortcut
- **Then** a new tab opens in the current window — pre-populated with the **welcome/starter template content** (a starting point, not literally empty; the same content a no-argument launch or View ▸ New Window shows), and counted as an untouched "blank" tab (reusable in place per 1.5, and a "blank welcome" tab for 9.10's purposes) until the user edits it — without closing the existing window or any of its other tabs (opening a brand-new *window* instead is View ▸ New Window — §15)

### 9.2 File > Open lets the user pick a Markdown file
- **Given** the application is running
- **When** the user selects File > Open or presses Ctrl+O and confirms a file in the dialog
- **Then** that file's rendered content appears in the current window

### 9.3 Edit > Copy tracks selection state across all surfaces
- **Given** a rendered document with no text selected
- **When** the user opens the Edit menu or right-clicks for the context menu
- **Then** the Copy item is grayed out in both menus simultaneously
- **And given** a text selection is active
- **When** the user opens either menu
- **Then** Copy is enabled in both — the main menu and the context menu cannot show different enabled states from each other

### 9.5 Toolbar icon buttons mirror action enabled state
- **Given** a window with no text selected
- **When** the user looks at the toolbar
- **Then** the Copy button is visually disabled (greyed out)
- **And given** a text selection becomes active
- **When** the toolbar is visible
- **Then** the Copy button becomes enabled — matching the Edit menu Copy item exactly

### 9.4 Code block inner padding is uniform
- **Given** a fenced code block containing text and at least one blank line
- **When** it is rendered
- **Then** it has visually equal padding on all four sides (top, bottom, left, right) and the background color is unbroken across the blank line — not split into separate segments
- **And** the block's background is visibly distinct from the document/page background (it reads as a panel, not flush with the page) under both light and dark desktop themes

### 9.6 Save availability follows the view mode
- **Given** the window is in preview mode
- **When** the user looks at the Save control (toolbar button and File menu item)
- **Then** Save is disabled (greyed out), because there is nothing to save in a read-only view
- **And given** the window is in edit or split mode
- **When** the user looks at Save
- **Then** Save is enabled

### 9.7 View-mode selection is consistent across surfaces
- **Given** the window is in any view mode
- **When** the user looks at the three view toggle buttons in the toolbar and the View menu
- **Then** exactly one mode (preview, edit, or split) is shown active in both places, and they always agree
- **And when** the user changes the mode from either surface
- **Then** the other surface updates to match — the toolbar and menu cannot show different active modes

### 9.8 Copy Full Path copies the document's absolute path
- **Given** a document opened from a file
- **When** the user invokes File > Copy Full Path (or the toolbar button)
- **Then** the clipboard contains the document's absolute path including the filename

### 9.9 Copy Full Path is available when a file is open
- **Given** a document opened from a file
- **When** the user looks at the Copy Full Path control
- **Then** it is enabled in both the File menu and the toolbar

### 9.10 Copy Full Path is unavailable on a blank window
- **Given** a blank welcome window (File > New or a no-argument launch, with no file open)
- **When** the user looks at the Copy Full Path control
- **Then** it is disabled in both the File menu and the toolbar, because there is no path to copy

### 9.11 Cut and Delete follow the view mode and the editor selection
- **Given** the window is in preview mode (read-only)
- **When** the user looks at the Cut and Delete controls (toolbar, Edit menu, and context menu)
- **Then** both are disabled in every surface, because preview cannot be edited
- **And given** the window is in edit or split mode with text selected in the editor
- **When** the user looks at the Cut and Delete controls
- **Then** both are enabled in every surface, and invoking them removes the selection (Cut also places it on the clipboard)
- **And given** edit or split mode with no editor selection
- **When** the user looks at the controls
- **Then** both are disabled again

### 9.12 File ▸ Reload reverts to the on-disk version
- **Given** a document open from a file
- **When** the user invokes File ▸ Reload (or the toolbar button)
- **Then** the buffer and preview are replaced with the current on-disk content; if there were unsaved edits, the user is asked to confirm discarding them first
- **And given** a blank window with no file open
- **When** the user looks at Reload
- **Then** it is disabled
- **And given** the file cannot be read when File ▸ Reload is invoked (permissions changed, transient I/O, the path is now a directory)
- **Then** an error dialog is shown naming the failure — Reload never fails silently (QA round-1 M2); this is specific to the explicit Reload gesture, not the monitor-driven auto-reload paths, which stay silent on a read failure since no user is awaiting that specific gesture there

### 9.13 Auto-Reload toggle gates live reload
- **Given** Auto-Reload is on (default), shown checked in the File menu and pressed in the toolbar
- **When** the file changes on disk
- **Then** the live-reload behaviour (silent reload or conflict prompt) occurs
- **And given** the user turns Auto-Reload off
- **When** the file changes on disk
- **Then** nothing happens until the user turns Auto-Reload back on, at which point the latest on-disk state is reconciled (caught up)

### 9.14 Edit menu mirrors the editor's Insert Emoji and Change Case
- **Given** the window is in edit or split mode
- **When** the user opens the Edit menu
- **Then** it offers Insert Emoji (opening the emoji chooser at the cursor) and a Change Case submenu (UPPER / lower / Title / tOGGLE) acting on the selection — matching the editor's own context menu
- **And given** preview mode (no editor)
- **When** the user opens the Edit menu
- **Then** those items are disabled (and Change Case also requires a selection), and the Change Case row itself is greyed with them — in the Edit menu and in the document context menu — rather than drawn enabled over four greyed items

### 9.15 Copy is enabled by a selection inside a table cell
- **Given** the preview (or split preview) showing a table, with text selected inside one table cell
- **When** the user looks at the Copy controls (Edit menu, toolbar, and context menu)
- **Then** Copy is enabled in every surface and copies the selected cell text — a table-cell selection enables Copy exactly as a buffer-text selection does
- **And given** the selection is then cleared
- **When** the user looks at Copy
- **Then** it is disabled again in every surface

### 9.16 Undo and Redo follow the editor's undo stack in every view mode
- **Given** any view mode after the user has made at least one edit
- **When** the user invokes Undo (Edit menu, toolbar, context menu, or Ctrl+Z)
- **Then** the last edit is reverted, and Redo becomes enabled in every surface; invoking Redo (or its shortcut) re-applies it
- **And given** there is nothing left to undo (or to redo)
- **When** the user looks at Undo (or Redo)
- **Then** it is disabled in every surface — Undo and Redo enable only when the editor has a corresponding stack entry
- **And given** preview mode after creating a CriticMarkup annotation (which mutates the document from preview — §17.5)
- **When** the user invokes Undo
- **Then** it is enabled and reverts the annotation, and the preview updates to drop its highlight and margin marker (Undo/Redo are no longer gated on the editor being visible, precisely so a preview-made annotation can be undone where it was made)
- **And given** a freshly opened or reloaded document with no edits since
- **When** the user looks at Undo
- **Then** it is disabled: loading/reloading a file is not an undoable edit (Undo can never revert the buffer to the previous document or to empty)
- **And given** the user has undone an edit and then Redone it
- **When** they make any further discrete edit — a **format** command (Bold, Italic, a heading, a list), a smart-newline list/quote continuation, or an annotation — and then press Undo exactly once
- **Then** only that further edit is reverted; the redone edit survives. The two are independent undo steps and are never merged into one group, whichever routine made the second edit (`GtkTextBuffer`'s built-in undo leaves no barrier after a `redo()`, so a discrete edit must flush one itself before it records — see the undo-group seam below)
- **And** this holds by construction rather than by each routine remembering to do it: every routine that edits the buffer as a discrete undo step goes through one guard (`window::undo::UndoGroup`) that flushes the barrier and opens the action, and the raw `begin_user_action`/`end_user_action` calls are banned (`clippy.toml`), so a newly-added edit routine cannot re-introduce the merge
- **And given** the editor is on screen and the edit being undone or redone lies outside its viewport, above or below
- **When** the user invokes Undo or Redo, from any surface
- **Then** the editor scrolls so the caret, which the undo or redo places on the changed text, is on screen, and the user sees what was reverted or re-applied; a change already on screen does not move the view, and a change far into a document still being laid out is reached rather than abandoned part-way
- **And given** the split view, whichever pane the reader last scrolled or clicked
- **When** the user invokes Undo or Redo on a change outside the editor's viewport
- **Then** the editor still scrolls to the change and the preview follows it there; the side-by-side scroll sync never holds the editor at the preview's position, which would leave the change out of sight
- **And given** the preview-only view, and the edit being undone or redone lies outside the preview's viewport
- **When** the user invokes Undo or Redo, from any surface
- **Then** the preview scrolls to the reverted or re-applied text, so the user sees what changed; a change already on screen does not move the view

### 9.16a Undo and Redo in Preview show the change, however soon
- **Given** a long document with an edit far from its top
- **When** the reader switches to Preview and invokes Undo or Redo at once, before the preview has appeared
- **Then** the preview opens showing the change

### 9.18 Help > About opens the About dialog
- **Given** a document window
- **When** the user selects Help ▸ About
- **Then** a modal About dialog opens showing the application name, version, description, copyright, and a **Scribobulate on GitHub** link to the project's source repository, which opens in the system browser
- **And** the description names no platform — the same copy ships on every platform, so a platform list there would go stale as platforms are added (it once read "Linux-first … also compatible with macOS" while a Windows build shipped)
- **And** the About page names the licence — "See the Apache License, Version 2.0 for details", the licence name a link to its text — set through the dialog's `license-type`. There is no License button or page: GTK4's `GtkAboutDialog` shows its License page only for a custom licence text (`gtkaboutdialog.c`, `update_license_button_visibility`), and the known type's link is the whole affordance
- **And** the System tab shows the GTK runtime version and the versions of the gtk4, sourceview5, and pulldown-cmark crates
- **And** the Credits tab carries two attribution sections: the bundled open-source components — the syntect/two-face grammars, every Rust crate statically linked into the program, and on macOS and Windows the bundled GTK runtime, each of whose licences requires its notice to travel with a binary distribution — naming **where on this platform** the notices are installed (the full-notices file's path, and the runtime's per-library notice directory), because a reader cannot open a file the dialog only calls "in the distribution"; and the AI assistance the project was developed with. The first is a licence obligation and the second is a voluntary acknowledgement — no regulation compels it, and the difference is worth knowing before either is edited away
- **And** every credit entry renders as plain text, never as a clickable `mailto:` link — GTK routes an `<…>` fragment in a credit or author line through its mail-address parser whatever scheme it carries (GTK4Rs/AP-50)

### 9.17 The View menu toggles the toolbar and status bar, and remembers the choice
- **Given** a document window
- **When** the user toggles **View ▸ Toolbar** (or **View ▸ Status Bar**) off
- **Then** the toolbar (or footer status bar) is hidden, and the View-menu checkbox reflects the new state; toggling it on restores it
- **And given** the toolbar is hidden
- **When** the user looks for a way to bring it back
- **Then** the always-visible menu bar's View menu still offers the Toolbar toggle — hiding the toolbar never strands the user
- **And given** the user has hidden the toolbar (or status bar), then closes and relaunches the application
- **When** the window reopens
- **Then** the toolbar (or status bar) is still hidden — the visibility is persisted in the session (TDD 7.2) and restored
- **And** the two differ in SCOPE, deliberately: the **toolbar** is one app-wide preference — hiding it in any window hides it in every open window at once, a new window opens without it, and one value is persisted — while the **status bar** stays per window, each window keeping and persisting its own answer. A window is ephemeral, so a toolbar layout scoped to one never feels saved; the status bar is a per-workspace choice that a second window may reasonably disagree with

### 9.19 Copy Document copies the whole document, not the selection
- **Given** a document is open, in any view mode
- **When** the user invokes Edit ▸ Copy Document (menu, toolbar, or its accelerator)
- **Then** the document's full Markdown source is placed on the clipboard, regardless of any current selection or which view mode is active — distinct from Copy, which only copies a selection

### 9.20 Go To Line jumps the editor caret to a chosen line
- **Given** edit or split mode, with the editor pane focused
- **When** the user invokes View ▸ Go To Line… (menu, toolbar, or its shortcut where the platform's keymap gives it one) and enters a line number
- **Then** a small dialog prompts for a line number, pre-filled with the caret's current line; confirming moves the caret to the start of that line and scrolls it into view, clamping an out-of-range number to the first/last line
- **And** the glow of 9.41 plays once around that whole line: every row it wraps to, across the full width of the text, also when the line is short or empty
- **And given** pure-preview mode (no editor pane), or edit/split mode with focus outside the editor (e.g. the preview pane or the find bar, or a menu or popover opened from there)
- **Then** the command is disabled (menu item, toolbar button, and accelerator all inert) — there is no editor caret to place in preview mode, and no unambiguous "the editor" target without editor focus in split mode
- **And** a menu opened from the editor (the View menu itself) is not leaving the editor, so it still offers the command

### 9.33 Ctrl+Home and Ctrl+End reach the ends of a document however large it is
- **Given** edit or split mode with the editor pane focused, and a document large enough that GTK has not finished laying out every line — a freshly opened or reloaded one of tens of thousands of lines
- **When** the user presses Ctrl+End (or Ctrl+Home)
- **Then** the caret goes to the very end (or start) of the document **and the viewport follows it all the way there**, on the FIRST press — not part of the way, and without needing the key pressed again; on a document GTK has already laid out this is immediate, and on one it has not, it happens as soon as the layout is ready rather than never
- **And given** the user moves the caret elsewhere in the meantime (a click, Go To Line, Find, the opposite key)
- **Then** the pending jump is abandoned rather than dragging the reader to a place they have stopped asking for
- **And given** the read-only preview pane rather than the editor
- **Then** the same keys behave the same way — read-only does not exempt a pane from carrying GTK's buffer-ends bindings
- **And given** the focus sits on a **table cell** in the preview (the reader clicked into one, or tabbed to it) rather than on the pane itself
- **Then** these keys — and the rest of the document-navigation set: Home, End, ←, →, ↑, ↓, PageUp, PageDown, and their Ctrl forms — still move the *document*, exactly as they do with the pane focused; a cell is part of the document the reader is navigating, not a place navigation stops working (GTK4Rs/AP-264)
- **And** a **selection-extending** key (any Shift form) still acts on the cell's own text, which is the only selection a table cell can hold, so keyboard selection inside a cell is not taken away to buy the above

### 9.34 Every far navigation arrives, however large the document
- **Given** a freshly opened or reloaded document of tens of thousands of lines, which GTK has not finished laying out
- **When** the user navigates to somewhere well outside the current viewport — View ▸ Go To Line, a Find hit, or an outline-sidebar entry
- **Then** the viewport arrives at that target; if GTK cannot compute the destination yet the navigation completes as soon as it can, rather than stopping wherever the layout happened to have reached
- **And given** the caret has moved on before the layout is ready
- **Then** the deferred arrival is abandoned, so a navigation the reader has already replaced never takes effect late

### 9.21 The footer shows the editor caret's line and column
- **Given** edit or split mode
- **When** the caret moves in the editor (typing, arrow keys, a click, Go To Line, Find, …), or the user switches to a different tab
- **Then** the footer status bar's right-hand side shows "Ln L, Col C" (both 1-based, C accounting for tab expansion) for the ACTIVE tab's editor caret — regardless of which pane currently has literal focus, so in split mode scrolling or clicking in the preview pane never changes it
- **And given** pure-preview mode (no editor pane)
- **Then** the indicator is hidden entirely, not shown stale or blank-but-present
- **And given** the user switches tabs
- **Then** the indicator immediately reflects the newly-active tab's own mode and caret position, never the tab just left
- **And given** the window has been forced wider than its monitor — by the chrome's own content-derived minimum width, or by a session restored from a larger screen — **then** the "Ln L, Col C" indicator — and likewise the bottom-right conflict/reload/info toast's action buttons — stay within the visible monitor rather than off its right edge; on a display wide enough to hold the toolbar they show at their normal right-hand placement, unchanged (`window::chrome_fit::overflow_inset`, applied at each show/update point).

### 9.22 View ▸ Toolbar hides individual toolbar sections, remembers them, and never orphans a separator
- **Given** a document window with the toolbar shown
- **When** the user opens **View ▸ Toolbar** (now a submenu)
- **Then** it lists **Show** (the whole-toolbar toggle) first, a separator, then seven section checkboxes — **File, Edit, Format, Annotate, View, Split, Zoom** — each ticked to reflect that section's current visibility
- **And when** the user unticks one section (e.g. Zoom)
- **Then** exactly that section's buttons **and its leading separator** disappear together, the remaining sections keep their canonical left-to-right order, and no doubled or orphaned separator ever appears — a re-shown section returns to its original slot, never the end
- **And when** the user makes any of these changes with more than one window open
- **Then** every other open window's toolbar changes with it, immediately — the layout is one app-wide preference, not a per-window one, so a new window opens with exactly the bar the reader last configured
- **And when** the user unticks the **last still-visible** section (so hiding it would leave the bar empty)
- **Then** the whole bar hides instead (as if **Show** were unticked) — that section's tick is **left checked**, not cleared — so the app never shows a confusing empty ~2px strip, and re-ticking **Show** brings the bar back showing exactly that one section (a lossless round-trip); no empty-bar state is reachable interactively
- **And when** the user unticks **Show** (hides the whole bar)
- **Then** all seven section checkboxes become **disabled/greyed but keep their ticks**, and re-ticking Show restores the exact per-section configuration that was in effect before — nothing dropped, nothing extra shown
- **And given** any section (or the whole bar) is hidden
- **Then** that section's *commands* stay live — its accelerators still work (a hidden Zoom section still zooms on Ctrl++), and every toolbar button's own enabled/greyed state is exactly what view mode / editor focus / the zoom ladder dictate, unchanged by any show/hide (visibility is orthogonal to command sensitivity)
- **And given** sections have been hidden so the toolbar is narrower
- **Then** the window can be dragged narrower than before (its content-derived minimum width drops to hug the reduced toolbar)
- **And given** the user hides some sections (and/or the whole bar), then closes and relaunches the application
- **When** the window reopens
- **Then** the same sections are hidden and the same checkboxes ticked — per-section visibility is app-wide and persisted in the session (TDD 7.2), exactly like the whole-bar toggle, which moves with it: the two cannot be scoped apart, because the last-section rule above reinterprets a section hide as a whole-bar hide, and a per-window whole-bar toggle would apply that reinterpretation in one window while leaving the rest showing the empty strip it exists to prevent
- **And given** a session saved by an earlier version, which recorded the toolbar per window
- **When** the application reopens
- **Then** the toolbar the reader was last looking at is restored — the most recently focused window's — rather than an arbitrary window's or a default
- **And given** a fresh profile with no saved session (or a session file predating the per-section feature)
- **When** a window opens
- **Then** the toolbar shows **File, Edit, and View** and hides **Format, Annotate, Split, and Zoom** (those four `View ▸ Toolbar` checkboxes start unticked) — a deliberately short default toolbar the user extends by ticking the sections their workflow needs; formatting stays fully available meanwhile via the Format menu and its accelerators even with the Format section hidden

### 9.38 The toolbar wraps onto more rows rather than stopping the window from getting narrower
- **Given** a window whose toolbar is wider than the width the reader wants to drag it to — because several sections are shown, because the display itself is narrow (a remote session, a portrait client), or both
- **When** the reader drags the window narrower, or it opens on a display narrower than the toolbar's one-row width
- **Then** the window **keeps getting narrower**: the toolbar packs as many buttons as fit onto its top row and moves only the overflow down onto a second, third or fourth row. There is no width at which the window refuses to shrink because the toolbar wants one long row — that refusal was a hard lock, not an inconvenience, because GTK takes `MAX(content_derived_minimum, size_request)` and a one-row toolbar put the whole sum of its buttons into the first term
- **And** every wrapped row starts **flush at the left edge**, level with the row above it — no row is indented, padded, or drifts toward the right, whatever mixture of button widths the rows happen to hold. (A shared column grid across rows, which is what `GtkFlowBox` fits, produces exactly that drift and is why the toolbar is not one)
- **And** a button is **never squeezed, clipped, or shrunk** to make it fit — it keeps its natural size and moves whole to the next row
- **And** a control **shorter than its row is centred in it**, not left riding at the row's top edge. This is the wrap box's own job rather than the caller's: a child is allocated exactly its natural height, so there is no slack for a `valign` to work in and asking for one is a silent no-op. Every row was uniform-height buttons until the find bar's "Search in selection" check box joined one, whose label then sat visibly above the option toggles beside it
- **And** closely related controls **never split across a row boundary**: Undo/Redo, Back/Forward, the Preview/Edit/Split mode group, Split Swap/Orientation and Zoom in/reset/out each move as one unit. Everything else wraps per button — **including the Format commands**, which are individually wrappable like any other section — so one wide group going down does not drag small groups that still fit down with it
- **And** the window's content-derived minimum width is the widest **single** such unit, not the sum of the visible ones — so hiding sections (9.22) still lowers it, but showing them all no longer raises it past a screen
- **And** no toolbar control's width may be decided by something unbounded — a document's file name, or a theme name out of a user-supplied theme file. Both are capped and ellipsised, because the toolbar's minimum is the widest item it holds, so an uncapped label would make the window's floor a property of whatever document or theme happened to be open
- **And, the claim all of the above exists to support:** with **every** section shown, both sidebars open and headings long enough to stretch anything that stretches, the **window's own minimum width is exactly `MIN_WINDOW_WIDTH`** — no piece of chrome sets the floor. The toolbar is merely the largest contributor; the sidebars, the find bar and the status bar must stay under it too, or a narrow display stops fitting for a reason the toolbar tests would never catch
- **And** a new window with no saved place opens wide enough for the toolbar's default sections (File, Edit, View) to sit on one row with an untitled document — 1435 px, with a margin over the toolbar's one-row width on the Linux default theme, which varies with the fonts installed — no wider than the widest monitor — as a starting size only: the reader can still drag it narrower, and the toolbar then wraps as above
- **And** the toolbar takes its extra rows' height from the panes below it, which is the accepted trade: on a narrow window the reader gets a reachable toolbar and a shorter document view, rather than an unreachable toolbar and no way back
- **And** every button on a wrapped row is still reachable by **keyboard** and still reports itself to assistive technology (16.7) — wrapping changes where a control is drawn, never whether it can be reached
- **And** rows are broken where the bar comes out shortest, so widening the window never makes a bar taller
- **And** the persistent prompts (conflict, crash recovery, lost file) are whole and answerable at that width, in larger text too: their text and buttons wrap rather than run off the window's left edge, and beside an open sidebar they cover part of it rather than shrink to a column a word wide
- **And** the same holds of the notices about updates and exports (25.32, 32.4, 32.14), which are placed as the prompts are
- **And** a prompt's or such a notice's buttons are to the right of its text where the text stands on one line and the icon, the text and every button fit that line in the space there is. In every other case, a text of more than one line (broken or wrapped) or too little space, they are beneath it. Whether the text is of one line is judged by its normal widest line, not by what the buttons would leave it, and is judged again when the text, its size or the width changes
- **And** the **find bar** is held to the same rule as the toolbar: both its rows wrap, and both its text fields are width-capped where they are built — an uncapped field's natural width would become its row's minimum and therefore the window's, which on macOS is not merely ugly (a window is not grown to meet a risen minimum there, so the controls past the edge are silently not drawn)
- *(`MIN_WINDOW_WIDTH` is a sanity backstop only. Raising it back toward a chrome-fitting width re-breaks every clause above and does so invisibly, because the explicit floor wins the `MAX` before a second row can ever appear.)*

### 9.23 The menus are keyboard-navigable via mnemonics and access keys
> **Platform scope: the Alt+letter clause below is Linux and Windows only.** It
> describes a menu bar drawn *inside* the window, which is what those desktops
> expect (9.35). macOS has no mnemonic mechanism at all — its menus are native,
> Option+letter types an alternate character rather than addressing a menu, and
> the toolkit strips the `_` markers when it builds the native items, so there is
> nothing underlined to press. The keyboard route to the menus there is the
> system's own (Ctrl+F2, "Move focus to the menu bar"), which the application
> neither provides nor can break. This is a carve-out for the *menu bar* only:
> every clause below about the **context menus'** access keys holds on all three
> platforms, because those are drawn by the application (9.24).
- **Given** the application window is focused, on a platform whose menus are in the window
- **When** the user presses Alt+F, Alt+E, Alt+R, Alt+V, or Alt+H
- **Then** the File, Edit, Format, View, or Help menu opens respectively, with the access letter shown underlined while Alt is held
- **And when** a menu (or one of its submenus) is open and the user presses a row's underlined letter with no modifier
- **Then** that item activates — e.g. Edit then `t` is Cut, View then `o` is Outline and `e` is Edit mode — and because each access letter is unique within its open popover, no keystroke is ambiguous (a collision would merely cycle focus, never activate)
- **And** the underscore mnemonic marker never leaks into a surface that shares the command label but does not interpret it: a toolbar button's tooltip reads "Save", not "_Save"

### 9.24 The document context menu shares the menu bar's access keys, with Change Case as a submenu
- **Given** edit or split mode with a text selection, and the editor's right-click context menu open
- **When** the user presses a row's underlined letter
- **Then** the command activates using the SAME access letter as the Edit menu (Cut = `t`, Copy = `c`, Undo = `u`, …), so the key learned in one surface works in the other
- **And** Change Case is a submenu, not a flat list: pressing `g` (or clicking the row) slides to a sub-page whose four variants carry the menu bar's own Change Case letters (UPPER `u` / lower `l` / Title `t` / tOGGLE `c`); pressing one transforms the selection and dismisses the menu
- **And** each fresh right-click reopens on the main page, so `t` is always Cut there, never Title on the submenu
- **And** a disabled row ignores its access key

### 9.25 In split mode, Copy and Select All follow the focused pane
- **Given** side-by-side (split) mode, with the editor and preview panes both visible
- **When** the user focuses the PREVIEW pane and selects text there
- **Then** Copy (Edit menu, context menu, toolbar, Ctrl+C) is enabled and copies the PREVIEW selection, and Select All (Ctrl+A, Edit menu, context menu) selects all of the PREVIEW
- **And when** the user instead focuses the EDITOR pane and selects text there
- **Then** the same commands act on the EDITOR
- **And when** the focused pane has no selection — even if the OTHER pane still visibly shows one
- **Then** Copy is disabled: enablement and target track the pane that holds focus, not a fixed pane (the editor). Focus stolen by a transient surface (the context-menu/menu-bar popover, the find bar) does not change which pane is considered focused
- **And** in preview-only or edit-only mode there is a single visible view, so these commands act on it exactly as before — the focused-pane distinction applies only to split mode

### 9.26 Activating a nested-submenu item leaves no other menu open
- **Given** the menu bar with a nested submenu open — Format ▸ Heading ▸ (Heading 1–6), Edit ▸ Change Case ▸ (UPPER / lower / Title / tOGGLE), Edit ▸ Annotate ▸ (Comment / Add / Replace / Delete), View ▸ Toolbar ▸ (Show or a section), View ▸ Documents ▸ (a tab), or any other
- **When** the user activates one of its items
- **Then** that item's action fires (the heading tier is applied, the case is changed, the bar is hidden, or the tab is switched) **and** the entire menu chain closes — no other top-level menu (in particular the adjacent Edit menu) is left popped open afterward
- **And given** a plain, non-nested top-level item (e.g. View ▸ Zoom In, File ▸ Save)
- **When** the user activates it
- **Then** its action fires and the menu closes cleanly, exactly as for the nested case — the two paths are indistinguishable to the user, no stray menu in either

### 9.27 Copy tracks a selection from a preview-only window's first render
- **Given** a window freshly opened in preview-only mode — shown from its first render, with no prior view-mode or tab change — and text selected in the body OR inside a table cell (a selection island)
- **When** the user opens the Edit menu, right-clicks for the context menu, or looks at the toolbar
- **Then** Copy is enabled in every surface and copies that selection — selection tracking is live from the first render, not only after a later mode or tab switch
- **And given** the same fresh preview-only window with nothing selected
- **When** the user checks any Copy surface
- **Then** Copy is greyed out

---

### 9.28 Ctrl+A in a text entry selects the entry's text, not the document
- **Given** the find bar is open and its entry holds keyboard focus, with an existing selection in the document
- **When** the reader presses Ctrl+A
- **Then** the **find entry's own text** is selected, and the document's selection is unchanged
- **And** the same holds for the Find & Replace **replace** entry, and for the annotation comment card's entry — every text entry in the window, not a hand-picked list of surfaces
- A window `GAction` accelerator dispatches at capture phase, root→target, *before* a focused widget's own bubble-phase keybinding — so an un-stood-down `win.select-all` beats every entry in the window and selects the document instead. The standdown is keyed on the focused widget's **type** (`gtk::Text`, the delegate every `GtkEntry`/`GtkSearchEntry` focuses into), so a new entry added anywhere is covered without anyone remembering to tag it

### 9.29 Standing the action down is what gives the entry its own select-all
- **Given** focus is in any text entry
- **Then** `win.select-all` is **disabled** — and Ctrl+A still works *in the entry*, because a failed shortcut activation lets propagation continue to the focused widget's own binding
- The entry does not merely stop losing the key; it **gains** a select-all it never had. A fix that withheld the accelerator without disabling the action would leave the entry inert

### 9.30 The widened standdown does not touch the panes
- **Given** the editor or preview pane holds keyboard focus, with no entry involved
- **When** the reader presses Ctrl+A
- **Then** the whole document selects, exactly as before
- `GtkTextView` is a different GObject type from `gtk::Text`, so the type-keyed predicate leaves document-wide select-all correct in the panes for free — this is the case the widening must not regress

### 9.31 Every command icon drawn without a glyph fallback resolves on every platform
- **Given** Scribobulate is running on any supported desktop, under whatever icon
  theme that host happens to ship
- **When** the user looks at the menu bar, the toolbar, or a context menu
- **Then** every command that is drawn as an icon alone shows a real glyph — never
  the broken-image placeholder
- **And** this holds with no install step having populated a filesystem icon theme:
  a name the host theme lacks resolves from the binary's own bundle instead
- Only the Format commands may fall back, and they fall back to a *letter* (B, I,
  •, 1., …), not to a placeholder — every other icon is load-bearing
- The host theme still wins where it has the name, so a KDE or GNOME desktop keeps
  its own idiomatic art; the bundle only fills gaps

### 9.32 Copy Link Location copies the link the reader pointed at, or the one under the editor caret
- **Given** the user **right-clicks a link** — a rendered link in the preview pane (including a link that is a whole table cell), or a Markdown link in the editor source — in any view mode
- **When** they choose Copy Link Location from that context menu
- **Then** the clipboard holds **that** link's destination: the one under the pointer, not merely some link in the document
- **And given** edit or split mode with the editor caret anywhere inside a Markdown link — `[caption](url)` or an image `![alt](url)`, from the opening bracket through the closing parenthesis
- **When** the user invokes the command from a surface that has no pointer — the Edit menu, the Edit toolbar section, or a context menu opened away from any link
- **Then** the clipboard holds the caret's link destination **only** — not the caption, not the surrounding markup, and not any `"title"` that follows the URL; a destination containing a balanced parenthesis pair (`…/Ruby_(gem)`) is copied whole
- **And** when both are true, the right-clicked link wins: the reader singled it out
- **And given** no link is pointed at and the caret is in ordinary prose, in a bare `[bracketed]` span, or in a reference link (`[text][ref]`), which carries no inline destination
- **When** the user looks at the command
- **Then** it is disabled in every surface simultaneously — menu bar, toolbar, and both context menus — and it re-enables the moment the caret moves back into a link, or an edit puts a link under a caret that never moved
- **And given** preview-only mode, which has no editor pane and so no caret
- **Then** the command is disabled in the menu bar and toolbar (like every other editor-only Edit command, 9.11) yet **enabled in the preview's context menu whenever that right-click landed on a link** — reading a link's target is not an editing operation
- **And** a right-clicked target lasts exactly as long as its menu: once the context menu closes, the command reverts to what the caret alone allows, so no surface stays enabled for a link nobody is pointing at

### 9.35 The menus appear where the desktop keeps menus, and only once
- **Given** the application is running on macOS
- **When** the user looks for the menus
- **Then** they are in the **system menu bar** at the top of the screen — File, Edit, Format, View and Help, following the standard application menu that carries About, Hide and Quit
- **And** there is **no second menu row inside the window**: the window's own first row is the toolbar, and no File/Edit/Format/View/Help strip is drawn below the title bar
- **And** the system menu bar shows **the application's own menus**, never a toolkit placeholder — an Edit menu holding only the generic Undo/Cut/Copy/Paste entries, or a Window menu the application never defined, means the real model was never handed over
- **And given** the window has been put into the operating system's own full-screen mode
- **When** the user moves the pointer to the top of the screen to reach the menus, and clicks a menu once
- **Then** that menu opens on the **first** click — the reveal that the pointer triggers *is* the menu bar, so nothing is drawn over the menus and no click is spent on something else
- **And** no other control is activated by that click, and in particular the window is not closed by it
- **And given** more than one document window is open
- **When** the user brings a different window to the front and opens View ▸ Documents
- **Then** the list names **that** window's tabs, and Format ▸'s Link/Image items read Insert or Edit according to **that** window's selection — the menus follow the active window rather than showing whichever window was built last
- **And** each item's enabled state follows the active window too: a command unavailable in that window is greyed there and available in the other
- **And given** any other platform, whose desktops keep menus inside the window
- **Then** the menu bar is the window's first row exactly as before, and the system menu bar is not used

### 9.36 Keyboard shortcuts use the platform's own command modifier
- **Given** the application is running on macOS
- **When** the user presses the shortcut for any command — Save, Open, Copy, Find, Undo, New Document
- **Then** it is the **Command** key that invokes it: Cmd+S saves, Cmd+O opens, Cmd+F finds
- **And** the same combination with Control instead does nothing — the shortcut moved, it was not merely duplicated
- **And** every surface that *shows* a shortcut agrees with the key that works: the menu item's hint, the toolbar tooltip, the context-menu hint and the Keyboard Shortcuts window all read ⌘, never ⌃
- **And given** a shortcut the operating system itself reserves — Cmd+H hides an application, Cmd+Option+H hides the others
- **Then** the system keeps it: pressing Cmd+H hides Scribobulate rather than opening Find & Replace
- **And** the command that would have claimed it is still reachable from the keyboard under a different combination, and every surface shows that combination — a command may be moved by this rule, never silently left with a shortcut that does nothing
- **And given** any other platform
- **Then** the shortcuts are unchanged — Ctrl+S saves, and every surface reads "Ctrl"
- **And** on no platform do two different commands share one keystroke

### 9.37 Paste is on every Edit surface
- **Given** any document
- **When** the user looks at the Edit menu, the toolbar's Edit section and the editor's right-click context menu
- **Then** each offers **Paste** beside Cut and Copy, and the three always agree on whether it is enabled
- **And** Paste is disabled in preview-only mode, which has no editor to paste into, and enabled whenever the editor is visible (edit or split), whatever the clipboard holds
- **When** the user invokes Paste from any of those surfaces
- **Then** the clipboard's content is inserted at the editor caret, replacing any editor selection — the same result as Ctrl+V, formatted content included (29.1)

### 9.39 A right-click menu opens wherever the reader right-clicks
- **Given** the preview, the editor or a tab
- **When** the reader right-clicks anywhere on screen, including where the full menu fits neither above nor below the pointer
- **Then** the context menu opens (scrolling if it cannot be shown whole) and stays open

### 9.40 Right-clicking the toolbar offers the View ▸ Toolbar choices
- **Given** a window with the toolbar shown
- **When** the reader right-clicks anywhere on the toolbar, a button included
- **Then** a menu opens offering exactly what View ▸ Toolbar offers, in the same order and grouping — **Show**, a separator, then every toolbar section — each ticked to match the toolbar as it is, with the same underlined letters as the menu bar
- **And when** the reader ticks or unticks an entry, by clicking it or pressing its letter
- **Then** the toolbar changes exactly as the same choice in View ▸ Toolbar changes it — in every open window, remembered across a relaunch, and with the same rule that unticking the last visible section hides the whole bar while keeping that section's tick — and View ▸ Toolbar shows the new ticks
- **And** the menu stays open so several sections can be changed in one visit, and closes on Escape, on a click outside it, or when the bar it belongs to is hidden
- **And given** a toolbar section is ever added or removed
- **Then** View ▸ Toolbar and this menu change together; neither can offer a section the other does not

### 9.41 Focus Here moves the reader to the same text in the other pane
- **Given** a selection in the preview (in its text or inside a table cell), or in the editor
- **When** the reader looks at the Edit menu or that pane's right-click menu
- **Then** the right-click menu offers, beneath Select All, the one that leads away from the pane it opened on — **Focus Here in Editor** in the preview, **Focus Here in Preview** in the editor — enabled only while that pane holds a selection
- **And** the Edit menu offers one **Focus Here** item beneath Select All, with the shortcut **Ctrl+J** (Cmd+J on macOS), whose label always names the pane it would lead to now — **in Editor** or **in Preview** — and the toolbar's Edit section a **Focus Here** button beside Select All that does the same; they lead away from the pane holding the selection, or, with a selection in both panes, away from the pane the reader was last working in
- **When** the reader invokes it
- **Then** the other pane selects the same text — the words the reader selected, not the Markdown around them, inside the same table cell when they are in a table — scrolls it into view and takes the keyboard
- **And** the place is as near the middle of that pane as the document allows; in Side by Side it is also in view in the pane the reader came from, as near the middle of both as can be, and another scroll sync leaves it there
- **And** where no scroll position shows the place in both panes, it is centred in the pane it went to and the other pane follows as it does for any scroll
- **And** in Preview mode Focus Here in Editor switches to Edit, and in Edit mode Focus Here in Preview switches to Preview
- **And** a brief golden glow, about a second and a half, blooms and fades once around the selected text so the eye finds it; it does not play when the desktop asks for no animation, and the selection alone marks the place

### 9.42 Closing the document's right-click menu leaves the reader where they were
- **Given** the reader right-clicked the preview or the editor (a table cell included)
- **When** the menu closes, by Escape, a click outside it, or a command that does not itself move the keyboard elsewhere
- **Then** the keyboard is back in the pane, or the table cell, the menu was opened on, so the next key goes there and the editor's formatting pop-up stays up over a selection that is still there
- **And** a partial selection in the pane, including in a table cell, is kept as it was
- **But** a command that takes the keyboard somewhere else (Focus Here, Annotate's card, the emoji chooser) keeps it there

### 9.43 A click right after a menu closes is not lost
- **Given** a menu or pop-up has just closed
- **When** the reader clicks, however soon, whether or not the mouse has moved
- **Then** the click acts on what is visibly under the mouse

### 9.44 A menu-bar command gives the keyboard back
- **Given** the keyboard is in the editor, or anywhere else outside the menu bar, on a platform whose menu bar is in the window
- **When** the user chooses a menu-bar command, by mouse or by access key, that does not itself move the keyboard
- **Then** the keyboard is back where it was once the menu has closed: the next letter types there, and Space presses no menu-bar or toolbar control
- **And** where the command hid that place (View ▸ Preview, another tab), the document now on screen has the keyboard
- **And** a command that moves the keyboard (Find, Annotate ▸ Comment) leaves it where the command put it
- **And** F10, which moves the keyboard to the menu bar without opening a menu, leaves it there

### 9.45 Another program's clipboard cannot crash the application
- **Given** another program owns the clipboard and answers wrongly, or with nothing, when asked what it holds
- **When** the application looks at the clipboard
- **Then** it carries on, with nothing offered to paste

### 9.46 A press on a tooltip acts on what it covers
- **Given** a tooltip is showing
- **When** the reader presses on it
- **Then** the press acts on what the tooltip covers and the application carries on

### 9.47 An insert form writes to the document it was opened over
- **Given** the form of Insert Link, Insert Image, Insert Table or Go To Line is open
- **When** another tab comes to the front, such as for a file opened from outside, and the user then confirms the form
- **Then** it acts on the document it was opened over, and that document is shown

### 9.48 An insert form keeps its place when its document is reloaded
- **Given** the form of Insert Link, Insert Image or Insert Table is open over a document without unsaved changes
- **When** the document reloads because another process changed it, and the user then confirms the form
- **Then** the text goes where the selection or caret was in the text around it, wherever that text is now
- **And** if that text is gone, it goes in at the caret, and nothing in the document is replaced

## 10. Markdown formatting commands

> The Format menu, its toolbar section, and the caret overlay all drive one
> parameterised `win.format` action that wraps the editor selection (or caret) in
> Markdown markup. The command set is Bold, Italic, Heading 1–6, Strikethrough,
> Highlight (`==mark==`), Code Span, Superscript, Subscript, Code Block, Quote,
> Bulleted List, Numbered List, Task List, Increase Indent, Decrease Indent, and Horizontal Bar.
> Lists and blockquotes additionally auto-continue on Enter, a lone code fence auto-closes
> (10.13–10.14), and Tab / Shift+Tab nest and un-nest list items (10.21).

### 9.49 A shortcut pressed in a macOS file panel stays out of the document
- **Given** a document with an edit and a selection on macOS, and a save, open or export panel on screen
- **When** the user presses an editing shortcut while the panel has the keyboard, also after a sheet of the panel's own was dismissed
- **Then** the document's text and undo history do not change
- **And** ⌘Z, ⇧⌘Z, ⌘X, ⌘C, ⌘V and ⌘A act on the panel's text field, and every other command of the application does nothing, except Quit, whatever shortcut the keymap gives it, and Hide
- **And** after such a sheet closes the panel has the keyboard: typing goes into its name field, and Escape closes it
- **And** once the panel closes, the shortcuts are the document's again

### 9.50 A right-click menu takes the first click on it
- **Given** the preview, the editor, a tab or the toolbar
- **When** the reader right-clicks it, moves onto the menu at any speed, the right button still down or already up, and clicks an entry
- **Then** the entry acts on that first click, wherever on the entry it lands

### 10.1 An inline command wraps the selection
- **Given** edit or split mode with text selected in the editor
- **When** the user invokes Bold, Italic, Strikethrough, Highlight, Code Span, Superscript, or Subscript (menu, toolbar, overlay, or accelerator)
- **Then** the selection is wrapped in the corresponding Markdown markup (`**`, `*`, `~~`, `==…==`, `` ` ``, `^…^`, `~…~`) and stays selected

### 10.2 Re-applying an inline command toggles it off
- **Given** a selection that is already wrapped in a command's markup (the markers inside or immediately outside the selection)
- **When** the user invokes that same command
- **Then** the markup is removed rather than doubled

### 10.3 An inline command with no selection brackets the caret
- **Given** the caret is in the editor with no selection
- **When** the user invokes an inline command
- **Then** an empty pair of markers is inserted with the caret placed between them

### 10.4 Heading applies a tier to the spanned line(s)
- **Given** the caret on a line, or a selection spanning one or more lines
- **When** the user picks Heading 1–6 (the Format ▸ Heading submenu, the toolbar `(Hn)` menu, the overlay, or their shortcuts)
- **Then** each spanned line is prefixed with that many `#` followed by a space, replacing any existing heading prefix; picking the same tier again removes the heading

### 10.5 Block commands prefix, fence, or insert
- **Given** a selection (or caret) in the editor
- **When** the user invokes Quote, Code Block, Bulleted List, Numbered List, Task List, or Horizontal Bar
- **Then** Quote prefixes each spanned line with `> `, Code Block fences the spanned lines with ```` ``` ```` lines, Bulleted List prefixes each spanned line with `- `, Numbered List prefixes each spanned line with a `1. `, `2. `, `3. `… number sequence (renumbered from 1), Task List prefixes each spanned line with a GFM task marker, and Horizontal Bar inserts a `---` rule on its own line
- **And** Quote, Code Block, Bulleted List, Numbered List, and Task List toggle **off** when re-applied to already-formatted text (accepting any bullet marker `- `/`* `/`+ ` or ordered delimiter `.`/`)` across a mixed run; Task List additionally requires a checkbox `[ ]`/`[x]`/`[X]` after the bullet, so a bare bullet is **not** treated as a task item)
- **And** applying one list kind to lines that are already a list of **another** kind converts them in place, for every pairing of bulleted, numbered and task: the old marker is replaced, never kept beside the new one (`- a` + Task List → `- [ ] a`, not `- [ ] - a`; `- [x] a` + Bulleted List → `- a`; `- a` + Numbered List → `1. a`); a block un-listed by toggle-off loses every list marker it carries, whatever its kind
- **And** the preview renders the Bulleted/Numbered result as a real list, and the Task List result as real (read-only) checkboxes
- **And** every block command — these, Heading (10.4) and Increase / Decrease Indent (10.21) — keeps the document's line endings: on a CRLF document each line it rewrites or adds ends in CRLF, no blank line appears — in the saved file or in the editor, whose line count (Ctrl+End, Down, Go To Line) stays the file's — and a mixed document keeps each line's own ending
- **And** neither the caret nor an end of a selection ever rests inside a line ending, whatever put it there (a command, Undo, a jump): what is typed after a command's selection goes on that line, in front of its ending

### 10.6 Format commands require editor focus
- **Given** preview mode, or any state where the editor pane does not hold keyboard focus
- **When** the user looks at the Format menu, the toolbar Format buttons, and the heading control
- **Then** the Format commands are disabled; they enable only while the editor has focus
- **And when** the user clicks a Format toolbar button or opens the heading menu
- **Then** doing so does not itself disable the commands (focus is not stolen from the editor)
- **And when** in edit/split the user opens the find bar and navigates to a match while keyboard focus is in the find field
- **Then** the Format commands — and the caret overlay, when the reader has a selection — stay **enabled**: the find bar is a sticky transient surface, like the Format toolbar, so it does not disable the focus-gated commands
- **And when** the user switches to preview via the **View menu** (keyboard focus stays in the menubar the whole time)
- **Then** the Format commands still disable — disabling in preview is gated on the view mode, not only on focus, so the menu-driven switch greys every Format surface together (menu, toolbar, overlay, heading control), consistent with the toolbar
- **And when** a menu-bar command (View ▸ Swap Panes, say) has left the keyboard focus on the menu bar, and the user then switches to another tab and back to one in Split or Edit mode
- **Then** the Format commands are enabled again without a click into the editor: the menu bar is a sticky surface, so the editor's last focus still stands, and a round trip through a tab that shows no editor must not lose it

### 10.7 Accelerators apply the markup
- **Given** edit or split mode with editor focus
- **When** the user presses a Format command's shortcut (e.g. Bold's or Strikethrough's)
- **Then** the corresponding markup is applied, matching the hints shown in the Format menu

### 10.8 The caret overlay appears on selection
- **Given** edit or split mode
- **When** the user selects a non-empty range of text
- **Then** a small formatting overlay with the same commands appears centered above the selection with a downward arrow
- **And** it appears for the first selection made after a mouse-wheel scroll too, not only from the second one on
- **And when** the user applies a command from the overlay
- **Then** the selection is preserved so commands can be chained, and the overlay dismisses on Escape, on scrolling, when the selection clears, or when the editor loses focus

### 10.9 The heading control shows a placeholder caption
- **Given** the toolbar (or overlay) heading control at rest
- **When** the user looks at it
- **Then** it reads `(Hn)` with no tier selected, and its menu lists H1–H6; picking a level applies it and the caption returns to `(Hn)`

### 10.10 Superscript and subscript render raised and lowered
- **Given** a document containing `E=mc^2^` and `H~2~O`
- **When** it is rendered in the preview
- **Then** the `2` after `^…^` appears **raised and smaller** (superscript) and the `2` in `~…~` appears **lowered and smaller** (subscript), with the `^`/`~` markers removed
- **And** recognition is **tight** in the Pandoc sense — a marker opens a run only when its partner arrives before any whitespace — so `2^10` (never closed), `1~2` and `a^b c^d` (a space inside) stay **literal**

### 10.10a Strikethrough renders struck, and one tilde never becomes two
- **Given** a document containing `~~struck~~`
- **When** it is rendered in the preview
- **Then** it appears **struck through** with the `~~` markers removed, and its content may contain spaces (`~~several words gone~~`) — unlike the tight `^`/`~` runs of 10.10
- **And** a single `~` is subscript while a double `~~` is strikethrough, and the two do not interfere: a multi-tilde line `H~2~O and CO~2~` renders **both** subscripts and no strike

### 10.10b A tight fence spans the inline markup it wraps
- **Given** a `~~` or `==` fence that *wraps other inline markup* — `~~a **bold** b~~`, `==a *em* b==`, a fence around a link, or one spanning a soft line break
- **When** it is rendered in the preview
- **Then** the whole run is struck (or highlighted) **including the nested markup**, which keeps its own formatting, and the `~~`/`==` markers are removed — the fence is recognised across the inline markup it wraps, not only within one unbroken run
- **And** the same run copies back as its original source with both delimiters intact, exports struck, and reads without markers in the outline; annotating any part of it wraps the **whole** fence rather than landing `{==…==}` between its halves
- **And** this holds when the fence wraps the markup with **nothing else in the paragraph** — `~~[label](url)~~`, `~~**bold**~~` — which is the shape that puts each delimiter alone in its own parser event, in a *different* chunk from the content it delimits; a delimiter is required to land in a real chunk, never to share one with its content
- **And** a fence that *interleaves* with the markup rather than nesting inside or around it (`~~a **b~~ c**`, whose closing `~~` sits inside a `**` that opened inside the fence) stays **literal** — it describes no tree, so it is refused rather than rendered as a guess; likewise a `~~`/`==` that would have to span a **block** boundary (two table cells, two paragraphs) or that is really the content of a code span

### 10.11 Insert Link / Image / Table prompt for fields and splice once
- **Given** the editor pane is focused, with an optional selection
- **When** the user invokes Insert Link, Insert Image, or Insert Table (Format menu — below a separator, after the inline commands — / toolbar / caret overlay / each command's shortcut)
- **Then** a small modal dialog appears prompting for the fields (Link: text + URL; Image: alt + URL + title; Table: columns + rows + first cell), with the selection pre-filled into the caption / alt / first-cell field
- **And** confirming inserts the corresponding Markdown — `[text](url)`, `![alt](url "title")`, or a GFM table skeleton — as a **single undoable edit** (one Ctrl+Z reverts the whole insertion), and the preview renders it as a real link / image / table — **whatever the fields hold**: a URL or title containing spaces, parentheses, quotes, backslashes or `<`/`>` is written in a form Markdown reads back as exactly that value (a destination that cannot stand bare goes in `<…>`; a typed value is never percent-encoded), so an inserted image is never literal text
- **And** Cancel or Escape closes the dialog leaving the document unchanged

### 10.11a The insert dialog focuses the field still to be filled
- **Given** the Insert Link or Insert Image dialog is opening
- **When** its caption / alt text is already settled — by a selection, or because existing markup is being edited
- **Then** the URL field has keyboard focus, so typing goes straight into it without a Tab
- **And** with no selection every field is empty and the first field (Text / Alt text) has focus
- **And** Insert Table always focuses its first field, because its pre-filled Columns / Rows are defaults the user may well want to change

### 10.11b Browse fills a link or image URL with a local file
- **Given** the Insert Link or Insert Image dialog
- **When** the user chooses **Browse…** (Alt+R; ⌘R on macOS, where Option+letter types a character) and picks a file
- **Then** the chosen file **replaces** whatever the URL field held — as a path relative to the document's folder when the file lives under it, else the absolute path
- **And** the chooser starts in the loaded document's folder (the default folder when no document is loaded); Image filters to image files, Link offers any file

### 10.11c Section fills a link URL with a heading of the same document
- **Given** the Insert Link dialog
- **When** the user chooses **Section** (Alt+S; ⌘S on macOS), beside Browse…
- **Then** it lists the document's own headings the way the outline sidebar does — the same tree, nesting and filter box, with no heading pre-selected — read from the text being edited, unsaved changes included
- **And** choosing a heading (a click, or Enter in the filter box for the first match) **replaces** whatever the URL field held with a link to that heading that the preview follows and GitHub resolves, a repeated title included
- **And** a heading the document has named with an HTML anchor (2.17b) gets a link by that name, and an anchor with no heading of its own gets a row of its own, labelled with its name, in document order; a name that would land somewhere else is not offered. The filter box matches what a row shows, so a heading is found by its title and not by its anchor's name
- **And** a document with no headings says so

### 10.11d Insert over an existing link or image edits it
- **Given** the selection is **exactly** one existing link (for Insert Link) or one existing image (for Insert Image)
- **When** that command is invoked
- **Then** the dialog opens as "Edit Link" / "Edit Image" with every field pre-filled from the selected markup, and confirming **replaces** the selection with the updated markup (not a re-wrap)
- **And** a mismatched selection (image markup under Insert Link, or a link under Insert Image) is treated as a normal insert with the raw selection as the caption / alt

### 10.11e Insert reads as Edit while an existing link or image is selected
- **Given** exactly one existing link or image is selected, in edit or split mode
- **When** the user looks at the command's surfaces
- **Then** the Format menu item, the toolbar button tooltip and the caret-overlay button tooltip all read "Edit Link" / "Edit Image"
- **And** they revert to "Insert …" when the selection clears or formatting is unavailable (preview mode / editor unfocused), and the app-level Format menu follows whichever window is focused

### 10.12 The caret overlay works in a tab moved to another window
- **Given** a tab in an editor-visible mode (Edit or Split) has been moved to a new window (View ▸ Move Tab to New Window or a cross-window drag)
- **When** the user selects text in that tab's editor in the new window
- **Then** the caret formatting overlay appears over the selection in that window — exactly as it would have before the move

### 10.13 Lists and blockquotes auto-continue on Enter
- **Given** the caret on a list-item or blockquote line in the editor (a bulleted `- `/`* `/`+ ` item, an ordered `1. `/`1) ` item, a task item, bulleted or numbered (`- [ ] `, `1. [x] `), a `>` blockquote — including a list nested in a quote like `> 1. x` or `> - [ ] x` — at or past the marker), the line holding content after its marker
- **When** the user presses Enter (Return, keypad or ISO Enter, with no modifiers — Shift/Ctrl+Enter is a plain line break)
- **Then** a new line begins carrying the same continuation: the blockquote prefix repeated verbatim, the same bullet, the number incremented by one (same `.`/`)` delimiter), or a **fresh unchecked** task box after the item's own bullet or next number (continuing a `- [x] ` item still starts unchecked) — with leading indentation preserved and the caret placed after the new marker
- **And** on a list item, spaces left at the end of the line the caret leaves are removed (not on a bare quote line, where two trailing spaces are a line break)
- **And** the Enter is a **single** undoable edit — one Ctrl+Z removes the whole inserted `\n<marker>`, and redo mirrors it

### 10.14 A lone *opening* code fence auto-closes on Enter
- **Given** the caret at or past a line that is a lone opening code fence — leading indentation, a run of three or more backticks, and nothing else (no language/info string) — where the document above is **not** already inside an open fenced block
- **When** the user presses Enter
- **Then** a matching closing fence (same indentation and backtick run) is placed on the line below, and the caret lands on the empty middle line between the two fences
- **And** it is a **single** undoable edit (one Ctrl+Z removes the whole auto-closed fence)
- **And** a fence carrying a language (e.g. ```` ```rust ````) is left alone — a normal newline
- **And** a lone fence that is the **closing** delimiter of an already-open block (the document above is inside a fenced block) does **not** auto-close — a normal newline, so it never stacks a spurious second fence

### 10.15 A different inline emphasis nests over existing markup without destroying it
- **Given** a selection whose text is already wrapped in one inline emphasis marker (e.g. `**bold**` or `~~struck~~`)
- **When** the user applies a *different* inline command whose marker shares the same delimiter character but a different length (Italic `*` over `**bold**`, or Subscript `~` over `~~struck~~`)
- **Then** the new emphasis **nests** around the existing markup (`**bold**` → `***bold***`, `~~struck~~` → `~~~struck~~~`) — the existing markers are preserved, never collapsed to a shorter run or stripped (a single `*` must not turn `**bold**` into `*bold*`, which would silently drop the bold)
- **And** re-applying the *same* command to a genuinely wrapped run still toggles it off (10.2 unchanged): a single-character marker toggles off only on an **odd** same-character run (`*x*`, `***x***`), never on the **even** run that is the other marker (`**`, `~~`)

### 10.16 Highlight renders as a translucent wash
- **Given** a document containing `==marked==` text
- **When** it is shown in the preview (split or preview-only render it; edit-only shows the source)
- **Then** the marked span is drawn with a **translucent background wash** behind its characters, the `==` markers removed, and the body text stays legible on top — rendered immediately, in every mode that shows the preview
- **And** the wrap / toggle-off / empty-caret behaviour and the copy-to-source round-trip (`==text==`) are the shared inline-command contracts (10.1–10.3) and the copy contract (§2.8), not restated here

### 10.17 The highlight colour is sourced per reading theme
- **Given** a document with `==marked==` text shown in the preview
- **When** the active reading theme changes
- **Then** the wash colour comes entirely from that theme's `mark_bg` key — never a literal — resolving to pale yellow (System), warm tan-rose (Sepia), muted green (Bedtime), radioactive toxic-green (Synthwave), amber phosphor (Terminal), and deep lemon, a shaded gold (Candy)
- **And** where a theme also states `mark_fg`, the marked text takes that ink on both the body and the in-cell path; where it does not, the marked text keeps the body foreground and only its background changes
- **And** switching the reading theme at runtime recolours every marked span, in every open window, without a restart

### 10.18 Highlight holds inside containers, including table cells
- **Given** `==marked==` text inside a list item, a blockquote, and a table cell
- **When** the document is rendered
- **Then** each marked span shows the wash exactly as it does at top level
- **And** the table-cell case (drawn as Pango markup, since a cell is a `GtkLabel` outside the buffer) takes its colour from the **same** `mark_bg` key as the body-text path — one key, no second literal, no drift

### 10.19 Highlight recognition is tight-flanked
- **Given** text containing `==` runs
- **When** it is parsed for highlighting
- **Then** a fence is recognised only when non-whitespace immediately follows the opening `==` and precedes the closing `==` (interior spaces allowed, e.g. `==a marked phrase==`)
- **And** ordinary prose where `==`/`=` are operators or spaced (`a == b`, `x -= 1`, `y == 2`, `== spaced ==`) renders literally, with no wash

### 10.20 A block command applied inside a blockquote works inside the quote
- **Given** the caret (or a selection) on a blockquoted line in the editor — `> Heading`, `> item`, including a nested `> > note` or a tight `>>note`
- **When** the user invokes Heading 1–6, Bulleted List, Numbered List, Task List, or Code Block
- **Then** the marker is placed **inside** the quote and the quote survives — `> ### Heading`, `> - item`, `> 1. item`, `> - [ ] item`, and a code block fenced as `> ``` ` / content / `> ``` ` — with the line's exact `>` nesting and spacing preserved; the preview renders a real heading / list / code block *within* the blockquote
- **And** the same command re-applied toggles it **off** again, leaving the quote intact (`> ## Title` + Heading 2 → `> Title`; `> - item` + Bulleted List → `> item`), and picking a different heading tier re-tiers in place rather than stacking a second prefix
- **And** Quote itself is unaffected: it still prefixes each spanned line with `> `, adding a nesting level where a line is already quoted, and removing exactly one level when toggled off
- **And** a selection spanning quoted and unquoted lines formats each line in place — the unquoted lines gain no quote marker and the quoted ones keep theirs
- **And** a list marker is *not* treated as a container: Heading on `- item` still yields `## - item`

### 10.21 Indent and Decrease Indent nest and un-nest list items
- **Given** the caret on a list item, or a selection touching list items, in the editor — bulleted, numbered or task, at any depth, inside a blockquote or not
- **When** the user invokes Increase Indent or Decrease Indent from the Format menu, the toolbar, the caret overlay or its accelerator, or presses Tab or Shift+Tab
- **Then** Increase Indent nests each item under the item above it at the same level, so the preview shows it one level deeper, and Decrease Indent lifts it to its parent's level, so the preview shows it one level shallower
- **And** each item keeps its kind and its marker: a bullet keeps its character, a task keeps its box and its tick; a numbered item takes the number that continues the list it joins, or starts it at 1, and both the list it left and the one it joined are renumbered (10.29)
- **And** existing nesting is preserved at every tier: an item carries everything nested under it, however many levels deep, and every descendant moves by the same amount, so the branch keeps its own structure and the items around it keep their levels
- **And** the caret and the selection stay on the same characters, and each use is one undo step
- **And** Increase Indent keeps the selection's shape: every selected item goes exactly one level deeper, selected siblings stay siblings, and no level is skipped. If any selected item cannot nest (it is the first item of its list), nothing moves
- **And** Decrease Indent lifts each selected item on its own: an item at the margin is left as it is while the others are lifted. While every selected item can still move out, the selection keeps its shape; once its outermost items reach the margin they stay there while the deeper ones keep moving out, so repeated presses bring the whole selection to the margin
- **And** lines in the selection that are not list items are never changed
- **And** Tab and Shift+Tab act only on a list item: anywhere else they do what they did before, and they never leave a stray tab inside a list item

### 10.22 Changing a list's kind keeps its nesting
- **Given** list items at more than one level of nesting
- **When** the user invokes Bulleted List, Numbered List or Task List on them
- **Then** every item keeps its level: only its marker changes, and the preview shows the same tree with the new kind
- **And** an item's children stay under it even when the new marker is wider or narrower than the old, whether or not the selection reaches them
- **And** a numbered conversion counts each nested list from 1, apart from the list it sits in
- **And** toggling a nested item off removes its marker but keeps its indentation

### 10.23 A list item's marker is read whole
- **Given** a list item whose marker is more than one bullet or number, or a number followed by a task box (e.g. `- 1. a`, `1. - a`, `1. [ ] a`)
- **When** the user invokes Bulleted List, Numbered List or Task List on it
- **Then** the whole run is one marker, replaced or removed whole, never partly left behind as text (`1. [ ] a` + Task List → `a`, not `- [ ] [ ] a`; `1. - a` + Bulleted List → `- a`, not `- - a`)
- **And** the run's first marker says whether the item is bulleted or numbered, and a box after it makes it a task

### 10.24 Task List keeps a numbered list's numbers
- **Given** a numbered list
- **When** the user invokes Task List on it
- **Then** each item becomes a task and keeps its number (e.g. `1. a` → `1. [ ] a`), so the list's order survives

### 10.25 Enter before a typed list marker starts the item without it
- **Given** the caret inside a list item's text, just before a list marker the reader typed there (any run of bullets, numbers and a task box, after optional spaces)
- **When** the user presses Enter (10.13)
- **Then** the new item starts with its own marker only; the typed one is dropped rather than stacked after it (e.g. `- a ⁁- b` gives `- a` / `- b`, never `- - b`)
- **And** a task box the typed marker carried is kept as written, tick included, so the new item is a task

### 10.26 Enter on an empty list item or quote line ends it
- **Given** the caret on a list-item or blockquote line holding nothing but its marker(s) and whitespace
- **When** the user presses Enter (as in 10.13)
- **Then** the marker is removed from the line and **no** new line is added — the list or quote ends there
- **And** it is a **single** undoable edit: one Ctrl+Z restores the marker, and redo mirrors it

### 10.27 A newline the user did not type is never continued
- **Given** text holding a newline that arrives other than by the user pressing Enter — a paste (Ctrl+V or middle-click PRIMARY), a drag-and-drop, an undo/redo replay, or any programmatic edit — on or into list-item or blockquote lines
- **When** it lands in the editor
- **Then** none of 10.13, 10.25 or 10.26 acts on it: no marker is added and no line is ended, and the text lands **complete**, every word and line of a pasted block arriving, the last included, whether or not the copied region carried syntax highlighting and whether or not the destination line is itself a list item
- **And** the text lands verbatim, except for the item numbers 10.32 puts in sequence
- **Rationale** a same-app paste arrives as several insertions, one of which is a bare newline, so "the inserted text is a newline" is not a test for "the user pressed Enter" (GTK4Rs/AP-73)

### 10.28 Horizontal Bar never deletes selected text
- **Given** text selected in the editor, on one line or across several
- **When** the user invokes Horizontal Bar (menu, toolbar, overlay, or shortcut)
- **Then** the selected text stays exactly as it was, still selected, and the `---` rule is inserted on its own line below the last line the selection spans (with the blank line 10.5 requires above it)

### 10.29 A numbered list stays in sequence when an item joins or leaves it
- **Given** a numbered list in the editor, at any depth of nesting, inside a blockquote or not, tight or loose, whatever its numbers were, and however its items are indented: by spaces or tabs, exactly to the text above them or further, as far as the preview still reads them as items
- **When** the user adds an item with Enter, ends one with Enter on an empty item, or moves items in or out with Increase or Decrease Indent (or Tab and Shift+Tab)
- **Then** every list that gained or lost an item counts up by one from the number it started at, the items above the edit included
- **And** nothing but numbers changes: each item keeps its delimiter, its task box and its text. When a number gains or loses a digit, everything nested under that item moves with its text as far as it must, so the preview shows the same tree; tabs around it may become as many spaces where they would otherwise be read differently. Where the numbers could not be changed without changing that tree, the edit is made as it was asked for and none of them changes
- **And** a list ends where the preview ends it (another delimiter, a bullet, a heading, a paragraph, a code block), what stands above it notwithstanding, and a list nested under an item is counted apart from it. A list the edit neither added to nor took from keeps its numbers
- **And** the caret and the selection stay on their characters, and the edit and its renumbering are **one** undo step, which redo mirrors
- **And** there is no pause to notice, in a very large document or in a list of thousands of items, whether for the edit, its undo or its redo
- **And** the page comes to rest on the lines it showed, moved only as far as it takes to show the caret, and every other place held in the text stays on its characters: the passage a search is confined to, the current match, a paste still on its way

### 10.30 Deleting items closes the gap they leave
- **Given** a numbered list as in 10.29
- **When** the user deletes one or more whole items: by Backspace or Delete, a character or a selection at a time, by Cut or the Delete command, or by typing over a selection that spans items
- **Then** the list they left is renumbered as in 10.29, and when its first item went, the next takes that item's number
- **And** when an edit of 10.29 to 10.32 removes what parted two numbered lists, so that the preview shows one, that one counts on from the first list's number, at any depth and inside a quotation. Lists that stay apart (their delimiters differ, say) keep their numbers
- **And** an item, or the text that parted two lists, taken apart a character at a time is gone when its line is, not before
- **And** text typed over a selection, the deletion and the renumbering are one undo step, whether a key or an input method gave the text. The exception is an input method that shows text while it is being composed: the selection goes when composing begins, as a step of its own, and nothing is renumbered. Which input does so depends on the platform's input method: a dead key does on Linux; on macOS and Windows it does not, so there it follows the rule

### 10.31 A number is only ever changed by an item coming or going
- **Given** a numbered list in the editor
- **When** the user types, edits a number by hand, edits or replaces text within one line, undoes or redoes, drags text within the editor or into it, or the document changes other than by the user's own edit (a live reload, an open, any programmatic change)
- **Then** no number changes but the one the user edited; it stays until the next edit of 10.29, 10.30 or 10.32 in that list
- **And** a drag is not among the edits that renumber: dragged text goes where the system puts it, and an item in it keeps its number until the next such edit
- **And** a list that an edit parts in two keeps its numbers in both parts. Only when an item of it goes in the same edit are they renumbered, each part from the list's first number
- **And** text that only looks like an item is never renumbered: a line of a code block or of an HTML block or comment, blank lines in it or not, a number that only continues a paragraph, or an escaped marker (`1\. text`), which is the way to write numbers out of order. Such a line above an edited list, in it or below it does not keep the list from being counted. Enter on an escaped marker starts a plain line; on any other of these it writes the next number, and no other changes

### 10.32 Numbered items pasted into a numbered list take their place in it
- **Given** text holding whole lines, numbered items among them
- **When** the user puts it among the items of a numbered list, by Paste or a middle click, from this application or another
- **Then** the list is numbered in sequence as in 10.29, the arriving items included, at every level of nesting, and it keeps its first number, even when they land above its first item
- **And** a paste and its renumbering are one undo step
- **And** the page shows the caret after a Paste that changes numbers, however much was pasted and however many changed. A middle click leaves the page where it is
- **And** any other text lands as it is: text put inside a line, text with no numbered item, and a numbered list with no list there to join

### 9.51 Choosing from a submenu opens no other menu
- **Given** a menu-bar menu with a submenu, on a platform whose menu bar is in the window
- **When** the user clicks an item of the submenu, wherever on the item the pointer is
- **Then** every menu closes, and no other menu of the bar opens in their place
- **And** moving the pointer from an open menu along the bar still opens the menu it reaches

---

## 11. Find & replace

> A bottom find bar searches whatever the user is looking at — the editor buffer in
> edit mode, the rendered preview in pure-preview mode, and in split mode whichever
> of the two panes the user was last working in; replace is available where the
> buffer being searched is editable.

### 11.1 Opening find and find-replace
- **Given** a document window
- **When** the user invokes Find or Find & Replace (Edit menu or shortcut)
- **Then** a find bar slides in at the bottom of the window with the search field focused; Find & Replace additionally reveals the replace row
- **And given** the field already holds the previous term — a reopen
- **Then** the term is selected, so the next keystroke replaces it rather than extending it
- **And** the selection is in place **before** the field takes focus, never after: `GtkText` arms its cursor-blink tick on a focus-in that finds no selection and has no path that disarms it when one appears, so the other order leaves the toolkit blinking a caret over a selection and logging `unexpected blinking selection` about itself. Both orders settle to the same selection, so only an observation taken at the instant of focus-in can tell them apart

### 11.2 Incremental search highlights matches with a count
- **Given** the find bar is open
- **When** the user types a search term
- **Then** all matches in the active view (the editor in edit mode, the **preview** in pure-preview mode, the last-focused pane in split mode — 11.19) are highlighted and a count is shown ("N of M", or "No matches"); clearing the field hides the count

### 11.3 Navigating matches wraps around
- **Given** a search term with multiple matches in the active view (editor or preview)
- **When** the user presses Enter or clicks Next (or Shift+Enter / Prev)
- **Then** the next (or previous) match becomes the current one, highlighted differently from the rest, and scrolls into view, wrapping past the last match to the first (and before the first to the last) — find-**next** must genuinely advance, not land on the current match again
- **And given** a document large enough that the editor is still counting when the first Next is pressed (the counter shows "…" rather than a number)
- **When** the user steps through several matches without waiting for that count to settle
- **Then** the position reported for each step is the match actually landed on — or, where it genuinely cannot yet be known, none at all — never a "1" standing in for "not known yet"; so when the count does settle, the counter names the match that is highlighted as current rather than the first one

### 11.6 Find works on the preview pane
- **Given** pure-preview mode (the editor is not visible)
- **When** the user opens find and searches
- **Then** matches in the rendered preview are highlighted and Next/Prev navigate and scroll the preview to each match (the search targets the preview's text, not the hidden editor buffer)

### 11.4 Replace acts only where the buffer is editable
- **Given** the find bar with the replace row in edit mode, or in split mode with the editor the pane being searched
- **When** the user invokes Replace or Replace All
- **Then** Replace changes the current match (and advances) and Replace All changes every match in the editor
- **And given** preview mode, or split mode with the preview the pane being searched (11.19)
- **When** the user looks at the replace controls
- **Then** they are disabled (with an explanatory tooltip), because the preview is read-only

### 11.5 The find bar survives mode switches and closes cleanly
- **Given** the find bar is open
- **When** the user switches view mode
- **Then** the bar stays open (it is not part of the swappable content area)
- **And** the preview find-match highlights **survive every boundary that rebuilds the preview buffer** — view-mode switch, runtime theme switch, and external reload — re-applied for the active tab rather than left bare until the next match is cycled (Document Rendering CAM row 8; GTK4Rs/AP-47)
- **And** a match position is never carried from one pane's occurrence list into the other's: the editor's list and the preview's unified body+cell list are numbered independently, so after a mode switch the counter and the next Next/Prev either resume in the list the visible pane actually owns or start from the top — never at a number that was a position in the *other* list
- **And when** the user presses Escape or the close button
- **Then** the bar hides, match highlighting clears (both body text and inside table cells) in every pane, and focus returns to the pane that was being searched, the editor or the preview, and never to a toolbar button that the next Enter would press
- **And Escape does this from ANYWHERE in the window, not only while the focus is inside the bar.** The usual way to be holding the bar open is to have typed a query and pressed Enter, which puts the caret back in the document — so the case where the reader most wants Escape is the case where the bar does not have focus. It is honoured on the way back UP from whatever is focused, never on the way down: every other Escape in the application — a popover or menu, the annotation card, the emoji overlay, the prompt dialog, the annotations sidebar — answers first and keeps it. Closing the find bar instead of the popover the reader is looking at is a worse defect than the one this clause exists to close, and it would present as the popover refusing to close
- **And** with the bar shut this costs Escape nothing: the handler declines unless the bar is actually revealed
- **And given** pure-preview mode scrolled to an arbitrary reading position (including within a tall table)
- **When** the user closes the find bar
- **Then** the reading position does not move at all — closing find never reloads or re-scrolls the preview

### 11.12 Find Next resumes in the list it is counting
- **Given** an active preview search with a current match
- **When** the hit list is rebuilt beneath it — the live-preview re-render or a fold splice, both of which change the render generation the list is keyed on
- **Then** Find Next advances to the match **after the one the reader is looking at**, and the "N of M" readout describes the list actually in force
- **And given** the match the reader was on has been edited away entirely
- **Then** Find Next lands on the first match **after where it was**, rather than at the start of the list
- **Rationale** the cursor used to be a bare ordinal into a collection the code already detects the re-derivation of — the weakest reference there is, and one that fails while every visible thing reads correct: "4 of 9" stays on screen and Find Next resumes at the fourth hit of a different list, skipping or repeating with nothing to warn on. Clamping it converts an out-of-range panic into a confidently wrong answer; re-finding by the POSITION the cursor landed on is what makes the readout and the thing it counts the same object

### 11.7 Find scrolls to a match inside a table cell
- **Given** pure-preview mode showing a **tall** table (taller than the viewport) whose cells contain the search term, with the find bar open
- **When** the user navigates (Next/Prev) onto a cell match, then onto a further cell match in the **same** table
- **Then** the preview scrolls so each matched **cell's own row** is brought into view — not merely the table's top — so consecutive in-cell matches each move the viewport rather than appearing "stuck" at the first table's top (the cell→table two-step `scroll_to_cell_offset`/`cell_row_y_h`, GTK4Rs/AP-91)

### 11.9 Find matches every piece of text the reader can see, links included
- **Given** pure-preview mode showing a document whose link text appears in each context it can — a body paragraph, a heading, a list item, a blockquote, a table cell **alongside other text**, and a table cell that is **nothing but the link**
- **When** the user searches for a word that occurs in every one of those link captions
- **Then** the count includes them all and Next/Prev navigates to each in turn, highlighting it — a link's caption is text on the page, so which widget happens to render it (buffer text, a cell label, or the caption inside a table cell's link button) can never decide whether find sees it (ScrAP-250)

### 11.8 Find never acts on a pane the user cannot see
- **Given** pure-preview mode, and a preview view the application cannot resolve (a widget-tree change has broken the lookup)
- **When** the user searches, or presses Next/Prev
- **Then** nothing is highlighted, scrolled or counted, and the failure is logged — the hidden editor is never searched as a fallback, because acting on an invisible buffer is worse than not acting
- **And** the match counter shows no matches rather than the hidden editor's count, which would be a confidently wrong number in place of a missing one

### 11.10 Find reaches a match inside a collapsed disclosure
- **Given** a document with a collapsed disclosure whose body contains the search term
- **When** the user searches for that term
- **Then** the disclosure containing the match expands, and the match is scrolled to and highlighted like any other — a match is never reported at a location the user cannot see
- **And** the page ends with the match at its top edge however long the opened document takes to measure, a match in a table with its own row there; a reader who scrolls meanwhile keeps the place they scrolled to
- **And** the match **counter counts it before it is reached**: what a document contains is not what the viewport shows, and reporting "No matches" for text plainly in the document is the failure 11.8 already names as worse than not acting
- **And** the count is the **same closed as open**: it includes exactly the text that opening the disclosure shows, literal text sharing a line with the disclosure's tags and the labels of nested disclosures among it, and nothing the page never shows, such as an image's alternative text
- **And** stepping in either direction visits every match in reading order, the summary's own before the body's and every one in the body, whether the disclosure was open or closed when the step reached it
- **And** a match inside a disclosure nested in another collapsed disclosure is reached by the same single step — expanding the outer block reveals only the inner block's summary, so one gesture opens as many levels as stand in the way

### 11.11 Find results never survive the document being reloaded underneath them
- **Given** the find bar open on the preview with a live match count, and the document is **reloaded from disk in the background** (an external change the file monitor picks up) with content that **drifts** — text inserted above the matches, matches removed entirely
- **When** the reload lands
- **Then** the count and the highlights describe the **new** content: a term the new content no longer has counts zero, and every highlight sits on text that actually matches, with the user needing no close-and-reopen of the find bar to get an honest answer
- **And** this holds identically for a match **inside a table cell** and one in body text — the two are carried by different mechanisms (a buffer offset against the preview buffer, a reference to the cell's own label widget), and stale state fails them in opposite directions, the body highlight landing on the wrong text while the cell highlight lands on a destroyed widget and shows nothing at all, so a fix proven on one proves nothing about the other
- **And** the cached hit list keys on the **view instance** as well as the render generation and the query: a preview-mode reload swaps in a brand-new preview view whose generation restarts, so a generation alone collides with the outgoing view's and serves its hits

### 11.13 Match options apply to whichever pane is being searched
- **Given** a document containing `note`, `Note` and `notebook`, in edit mode and again in pure-preview mode
- **When** the reader enables **match case** and searches `Note`
- **Then** only the capitalised occurrences are counted and navigated, in both panes, with the same count
- **And when** the reader enables **whole word** and searches `note`
- **Then** `notebook` is not a match, in both panes
- **And** the options survive switching view mode, and are restored per tab on a tab switch alongside the query (§15.12)
- **And** the options are reached only from the find bar: the Edit menu carries none of them, because they mean nothing while the bar is closed

### 11.14 A regular expression means the same thing in both panes
- **Given** the regular-expression option enabled
- **When** the reader searches a pattern using a character class, an anchor and a quantifier
- **Then** the editor and the preview report matches under the **same** engine — GRegex — so a pattern accepted in one pane is accepted in the other, and neither pane silently reinterprets it
- **And** a match is still found inside a table cell and inside a collapsed disclosure, which are searched by their own paths rather than by the buffer
- **And** an ANCHORED pattern is expected to count differently in the two panes, because `^`/`$` anchor per source line in the editor and per rendered element in the preview — a table cell is its own anchoring context there. That is a difference of what is being searched, not of how, and it is the one case where §11.13's cross-pane agreement does not apply
- **And** the agreement is *measured* rather than argued: both engines are run over one fixture and their counts compared, because neither implementation can evidence a claim about the pair
- **Rationale** four properties of GtkSourceView's own regular-expression handling decide the preview matcher's design and none is stated in its documentation — how whole word wraps a pattern (`\b(?:…)\b`, not a bare `\b…\b`, or `cat|dog` would differ), which characters bound a word, whether `^` is per line, and what a zero-width pattern does. The last one diverged and the editor decided it: a zero-length match is not a match, because it has nothing to highlight and nowhere to scroll to, so counting one promises a position the reader can never be taken to

### 11.15 A malformed regular expression says so
- **Given** the regular-expression option enabled
- **When** the reader types a pattern that does not compile
- **Then** the readout says the pattern is invalid rather than "No matches", nothing is highlighted, and Next/Prev do nothing
- **And** completing the pattern into a valid one recovers without closing and reopening the bar
- **Rationale** "No matches" for a malformed pattern is the confidently-wrong answer §11.8 already refuses for the scanning case: it reports on the document when what actually happened is that nobody was able to ask. It is also the state a reader occupies for most of the time they spend typing a pattern, so it has to read as "keep going" rather than as an answer

### 11.16 Search in selection confines the search, in either pane
- **Given** edit mode with a selection spanning part of the document, containing some but not all occurrences of a term
- **When** the reader enables **in selection**
- **Then** the count, the highlights and Next/Prev describe only the occurrences inside the selection, and wrapping wraps within it
- **And when** the reader invokes Replace All
- **Then** only the occurrences inside the selection are replaced — not because Replace All is scoped, but because the search it acts on is — and the scope still covers the same passage afterwards even though the replacements changed its length
- **And given** pure-preview mode with a selection made in the rendered preview
- **When** the reader enables **in selection**
- **Then** the same confinement holds there: body matches, table-cell matches and matches inside a collapsed disclosure are each counted only when they fall inside the selected passage
- **And when** the preview is re-rendered beneath the scope — a live-preview re-render, a fold splice, a theme switch or an external reload
- **Then** the scope is not silently reinterpreted against the new render: the toggle turns itself off and the search covers the whole pane, because a reference that cannot be resolved obliges a re-derivation rather than a confident wrong answer
- **And** that happens at the re-render itself, with no search interaction — a scope released only when the reader next touches the search is not stale but *inconsistent*, and the release then looks to them like the search losing its place on a keystroke. A fold splice is the case that makes the distinction visible, because a `GtkTextTag` range moves with an insertion of its own accord while a held offset does not: the highlight goes on looking correct while the bound behind it no longer resolves
- **And when** the search moves to the other pane — a view-mode switch making the editor the target while a preview passage is held, or the reverse
- **Then** the passage is released and the toggle unticks, whether the find bar was open for the switch or is opened after it, because a range in a rendering of the document is not a position in its source and neither means anything in the other pane. The count in that case was always truthful; it is the CONTROL that must not go on claiming a confinement nothing applies
- **And given** no selection, and none already captured
- **When** the reader looks at the in-selection control
- **Then** it is insensitive with an explanatory description — and a captured scope keeps it sensitive after the selection that made it is gone, or the reader is stuck inside it
- **Rationale** `GtkSourceSearchContext` has no bounded region: `occurrences-count` counts the whole buffer, `replace_all` replaces in it, and its `highlight` property lights it, so this cannot be a property and has to be a bound the application enforces on stepping, counting, replacing **and painting** alike — the editor turns the engine's highlight off while a passage is in force and paints the enumerated in-scope matches itself, in the engine's own `search-match` colour so the reader sees the same matches rather than a different kind of match. A confined count beside an unconfined highlight is worse than either being wrong alone: the two contradict, and the number is the half that reads as broken. The two panes hold the bound differently because they index different spaces (CAM § Document-Reference rows 15–16)

### 11.17 Replace acts on the match the reader is looking at
- **Given** a match highlighted as the current match
- **When** the reader invokes Replace
- **Then** *that* match is replaced and the next one becomes current — never the next match after the caret, which is the same match only while the caret happens to sit on it (ScrAP-27)
- **And given** there is no current match, and the reader's own selection is not exactly a match either
- **When** the reader invokes Replace
- **Then** nothing is replaced and the search steps to a match instead, so the reader is shown what will change before it changes
- **And** with the regular-expression option enabled, a backreference in the replacement expands against the match it replaced
- **And** Replace All reports the number of replacements it made **in the footer**, rather than the number of matches left — which after a Replace All is normally zero and would read as nothing having happened. It is the footer rather than the find bar's readout because the replacements fire the buffer's own change signal, the search engine re-scans, and its notification repaints that readout within about 60 ms: a message there survives one frame, and an in-process assertion taken before the re-search cannot tell that from a message that stays
- **Rationale** a replacement naming a group the pattern does not have is accepted by GRegex and expands to NOTHING, deleting the match rather than erroring, so "no error" cannot be read as "the reader got what they asked for". A genuinely malformed replacement — a trailing lone backslash — is rejected, and that is the case the error path exists for

### 11.18 Each field offers that tab's own recent entries
- **Given** the reader has committed several distinct search terms and replacement texts in one tab
- **When** they open the drop-down beside either field
- **Then** the entries appear most-recent-first, without duplicates, capped at the stated limit, and choosing one fills the field — and, for a search term, searches for it immediately
- **And** a term typed but never committed — no Enter, no Next, no Replace — does not enter the history, because the find field searches as you type and a history fed from that is the reader's last query once per keystroke
- **And** a drop-down with nothing to offer is unavailable, rather than opening an empty menu
- **And given** a second tab
- **When** its drop-downs are opened
- **Then** they show that tab's own history, never the first tab's
- **And given** the session is saved and the application restarted
- **When** the restored tab's drop-downs are opened
- **Then** its own history is still there, in the same order — while the find bar itself restores closed and no search is in force, because a restore must not put the reader into a search they did not just ask for
- **And** a persisted history that is malformed — over long, holding a duplicate or an empty entry — is repaired on load rather than failing the session, which would cost every window and tab to protect a convenience

### 11.19 In split mode, Find searches the pane the user is working in
- **Given** split mode, with the user last working in one of the two panes (clicked into it, or moved the keyboard focus to it)
- **When** they open find and search, and step through the matches with Next/Prev
- **Then** the search, the count, the highlights and every step act on THAT pane — the preview when they were in the preview, the editor when they were in the editor — and each step scrolls that pane so the match it lands on is in view; the other pane follows through the ordinary split scroll sync
- **And** opening the find bar, typing in it, or using its buttons does not change which pane is searched: focus taken by the bar, a menu or a popover is not "working in" a pane (the same rule Copy follows, 9.25)
- **And when** the user moves to the other pane while the bar is open
- **Then** the search moves with them at once: the count and highlights describe the new pane, the pane they left keeps no find highlight, and the replace row is available only while the editor is the pane searched
- **Rationale** searching the editor while the user reads the preview gave a count and highlights for a pane they were not looking at, and stepping appeared to do nothing: the editor's scroll to each match was undone by the split scroll sync, which follows the pane the user is working in

### 11.20 A selection within one line becomes the search term
- **Given** text selected within one line in the pane Find searches — the editor, the preview, or a preview table cell
- **When** the user opens Find or Find & Replace
- **Then** the field opens holding that text and searches for it at once; with regular expressions on, the text is escaped so it finds itself
- **And** a selection across lines leaves the field as it was, since that is what *in selection* confines the search to (11.16)

### 11.21 Find Next and Find Previous work from the document
- **Given** a search showing in the find bar, with the keyboard focus in the document rather than the bar
- **When** the reader invokes Find Next or Find Previous (Edit menu or shortcut)
- **Then** the search steps to the next or previous match exactly as the bar's own buttons do, in the pane 11.19 names
- **And when** the find bar is closed, or open with nothing typed in it
- **Then** the command opens the find bar with its field focused, as Find does: there is nothing to step to yet

### 11.22 Replace All with nothing to replace is harmless
- **Given** the replace row in use on the editor, with a search that matches nothing — including straight after a Replace All that replaced every match
- **When** the reader invokes Replace All
- **Then** the document is unchanged, the application keeps running, and the footer reports "0 replacements made", the same notice 11.17 uses for any count, so the reader learns there was nothing to replace rather than seeing nothing happen

### 11.23 Show me points out the current match
- **Given** a search whose count names a current match ("3 of 9"), in either the Find or the Find & Replace bar
- **When** the reader presses **Show me**, beneath the Previous and Next buttons
- **Then** the pane being searched (11.19) scrolls to that match, wherever the reader has since scrolled or clicked, and plays the same brief glow around it that Focus Here does (9.41); a match in a table cell glows around its cell
- **And** the search stays on the same match, and no Back/Forward entry is added: the reader is being shown where they already are
- **And when** there is no current match (nothing typed, nothing found, a pattern that does not compile, or matches counted but none stepped to yet)
- **Then** the button is unavailable
- **Rationale** a highlight is hard to find by eye in a full page of text

### 11.24 Find never touches the reader's selection
- **Given** the find bar, in the editor or the preview
- **When** the reader opens or closes it, types a search, changes a match option, steps to a match, presses Show me, or replaces text outside the selection, including when a step opens a collapsed disclosure to reach its match
- **Then** whatever they had selected in the document stays selected, nothing becomes selected that they did not select, and the caret does not move; a selection inside a preview table cell is the exception, lost when the find field takes the keyboard
- **And** *Search in selection* is therefore available exactly while the reader has a selection, or has already confined the search to one
- **And** the current match is shown by a highlight of its own, which stays visible inside the selection: the selection is drawn see-through while the bar is open
- **And** the see-through selection looks the same in a table, header included, as in the text around it, whether it runs across the table or lies inside one cell: whatever it covers keeps its own colours and fills under the same tint
- **And** that highlight is the reading theme's colour in both panes, and the selected text stays readable while the selection is see-through, in dark themes too
- **And when** the reader edits the text while a match is current
- **Then** the highlight follows that match, or goes if it no longer matches, and the count names its new position
- **Rationale** the selection says what the reader wants to act on. Marking matches with it replaced the passage they meant to search, and turned *Search in selection* on and off as they stepped

### 11.25 Stepping acts on the term as typed
- **Given** the reader has just changed the search term
- **When** they step, replace, or replace all, however soon after the last letter
- **Then** it acts on the term now in the field, and the match it lands on stays the current one

### 11.26 Windows line endings change nothing about a search
- **Given** two documents with the same text, one with LF line endings and one with CRLF, and any regular expression that does not name the carriage return, by `\r` or by any other spelling of it
- **When** the reader searches each, in the whole document or in a selection
- **Then** both show the same count, light the same matches and step through the same ones, lookarounds and line breaks in the pattern included
- **And** Replace and Replace All leave the same text in both, with the lines of the CRLF document still ending in CRLF, a line break that the replacement puts in among them however it is spelt; Replace All makes as many replacements as the count shown, and one Undo takes it back
- **And given** a document with both kinds of line ending
- **Then** every line not replaced keeps its own
- **And given** a search that itself names the carriage return, and not as an optional one as in `\r?\n`
- **Then** it means it: replacing `\r` with nothing turns the line endings into LF

### 11.27 Every match counted is replaced
- **Given** an open search with a count of matches
- **When** the reader presses Replace All, in the whole document or in a selection, or Replace
- **Then** every match counted is replaced (Replace: the one current), each by what the replacement makes of it, also where a match depends on the text after it or on what the replacement before it changed
- **And** one Undo takes Replace All back, and what follows the document (the title, the footer, the outline) is brought up to date once for the operation and once for its Undo or Redo, not once per match
- **And given** a regular expression
- **Then** an escape in the replacement, such as `\n`, means the same whether or not the replacement refers to a group, and a malformed replacement changes nothing and says the pattern is invalid
- **And given** a literal search
- **Then** the replacement is inserted exactly as typed

### 11.28 A search for a single byte is refused
- **Given** the regular-expression option
- **When** the query holds `\C`, which matches one byte of a character
- **Then** it is treated as a malformed pattern (11.15) in either pane, and the application stays responsive
- **And** an escaped backslash followed by `C`, `\C` quoted between `\Q` and `\E`, and a literal search for `\C` are searched as ever

## 12. Document outline

> A collapsible sidebar lists the document's headings and navigates to them.

### 12.1 The outline lists every heading with its level and text, in order
- **Given** a document with nested headings (e.g. H1 ▸ H2 ▸ H3)
- **When** the outline is shown
- **Then** it lists every heading, in document order, indented/nested by level, with the heading's plain text

### 12.2 An empty or heading-less document shows a placeholder, not an error
- **Given** an empty document, or one with no headings
- **When** the outline is shown
- **Then** the panel shows a muted "No headings" placeholder and the application does not error

### 12.3 Inline formatting is stripped from the outline text
- **Given** a heading whose text contains inline markup (`**bold**`, `` `code` ``, a link)
- **When** the outline is shown
- **Then** the entry shows the plain heading text, without the Markdown markers

### 12.4 Activating an entry navigates to that heading
- **Given** the outline is shown in preview or split mode
- **When** the user activates an outline entry
- **Then** the preview scrolls so that heading is at the top of the view
- **And** for a heading on the page's first line the page goes to its very top, so that the space above it, part of its band, shows; the same for a link to it, Back to it, and a match in its first row
- **And given** pure-edit mode
- **When** the user activates an entry
- **Then** the editor caret moves to that heading in the source

### 12.5 Single click and keyboard both navigate
- **Given** the outline has focus or is clicked
- **When** the user single-clicks an entry, or moves the selection with the arrow keys
- **Then** navigation happens immediately (no double-click required)
- **And** a single click on the entry the outline already marks navigates to it again, so the reader can get back to a section after scrolling away from it; a click on its disclosure chevron only folds it (12.6)

### 12.6 Subtrees collapse and expand via a visible chevron
- **Given** an outline entry that has nested sub-headings
- **When** the outline is shown
- **Then** the entry shows a **visible** disclosure chevron, and clicking it folds/unfolds the subtree without navigating

### 12.7 The outline toggles on and off
- **Given** a document window
- **When** the user toggles the outline (View ▸ Outline, the toolbar button, or F9)
- **Then** the sidebar hides and the content reclaims the width; toggling again restores it

### 12.8 Navigating a long document never blanks the preview
- **Given** a long document containing blockquotes, horizontal rules, code blocks, and/or tables, shown in **preview OR split** mode
- **When** the user rapidly clicks outline entries to jump around (incl. far top↔bottom jumps and fast window/splitter resizes)
- **Then** the preview always stays rendered — it never goes blank, never spams "snapshot … without a current allocation", and shows no spurious horizontal scrollbar (regression guard for the child-anchor reflow blank, GTK4Rs/AP-23)
- **And** this holds even when a table or rule is nested inside a **list item or blockquote**: an indented anchored child is bounded to `content − 1 − inset`, where `inset` is the horizontal margin its enclosing block steals (list = left-only `depth·list_step`; blockquote = both sides `2·(bar+gap)`), so it never extends past the viewport and never summons the Automatic h-scrollbar (GTK4Rs/AP-139)
- *(Met for blockquotes/rules/code blocks — buffer text + `snapshot_layer` chrome — and for tables, which use the custom measure-stable `ScribTableWidget` bounded to `content − 1` (the `SPACE_FOR_CURSOR` reservation), minus the enclosing block's indent inset for a nested table/rule. No content type embeds a churning anchored widget.)*

### 12.9 Outline navigation in split mode drives the preview
- **Given** split (side-by-side) mode
- **When** the user activates an outline entry
- **Then** the preview scrolls to that heading and the editor follows it — the preview is the scroll driver for the jump, rather than the editor's position overriding it

### 12.10 Scroll and outline position survive a view-mode switch
- **Given** the user has moved into a document — scrolled down in preview, or the caret placed in a lower section in edit/split — with the outline reflecting the current section
- **When** the user switches view mode (preview, edit, or split)
- **Then** the document stays at approximately the same position and the outline highlights the section at that position by the new mode's rule — the top-of-viewport section in preview, the caret's section in edit and split (12.12, 12.14, 12.16) — and neither resets to the top (complements §7.4)

### 12.12 Outline scroll-spy highlights the current section while scrolling (preview)
- **Given** the window is in **preview** mode with a document containing at least two headings
- **When** the user scrolls the preview so that section N occupies the top of the viewport
- **Then** the outline highlights the row for section N
- **And** in **split** mode the outline instead follows the editor **caret** — scrolling either pane without moving the caret does not change the highlight (12.14, 7.5)
- **And** activating a different outline entry while the document is stationary navigates correctly and persists the selection as the user-activated heading

### 12.13 Outline scroll-spy does not interfere with user-activated navigation (preview)
- **Given** the window is in **preview** mode and the user clicks an outline entry (section A) to navigate
- **When** the user then manually scrolls the preview to section B without clicking the outline
- **Then** the outline highlights section B (the preview scroll-spy overrides the visual selection)
- **And** switching modes and back highlights the section at the restored position by the same rule (12.10, 12.16) — section B here — not section A merely because it was the last entry clicked

### 12.14 Outline tracks the caret's section in edit-only mode
- **Given** the window is in edit-only mode with a document containing at least two headings
- **When** the user moves the caret into a different section
- **Then** the outline highlights the row for the heading the caret sits in — the working position — tracked live as the caret moves
- **And** a pure scroll of the editor that does not move the caret does not change the highlight: edit and split mode are **caret-driven**, not viewport-driven (only **preview** mode scroll-spies the top-of-viewport section, since it has no caret) — see 7.5

### 12.15 Outline highlight-tracking survives a cross-window tab move
- **Given** a tab has been dragged (or moved via View ▸ Move Tab to New Window) from one window into another
- **When** the user continues working in that tab after the move — scrolling its preview (in preview mode), or moving the caret (in edit/split mode)
- **Then** the outline sidebar's highlighted section keeps tracking the current position — the top-of-viewport section in preview, the caret's heading in edit/split — exactly as it would have if the tab had never moved; the tracking is never left dead against the old window's orphaned scroller

### 12.16 The outline highlights the right section immediately, without a nudge
- **Given** a document positioned at a lower section N (not the first) — scrolled there in preview mode, or with the caret in section N in edit/split mode
- **When** that view is shown with its position preserved but no further scroll or caret move occurs — on entering the mode, switching to the tab, changing the theme, or after moving the tab to another window
- **Then** the outline immediately highlights the row for section N — the top-of-viewport section in preview, the caret's section in edit/split — and the user does not have to nudge the scroll or move the caret first to correct a highlight left stale at the top (guards against the outline spy going stale after a re-home)

### 12.17 Expand all and Collapse all fold the whole outline at once
- **Given** a document with nested headings (three or more levels deep) shown in the outline
- **When** the user clicks the **Collapse all** button in the outline header
- **Then** only the top-level (root) headings remain visible, each collapsed, and they stay collapsed (no automatic re-expansion)
- **And even when** the outline was **scrolled to the bottom** before collapsing (so the list view was showing deep leaf rows), the result is still the root rows at the top — never a stale far-end leaf row stranded alone with no expander (GTK4Rs/AP-143)
- **And** every nested node is collapsed too — not merely hidden: expanding a single root afterward reveals its direct children *in a collapsed state* (the user descends one level at a time), rather than the whole subtree springing open at once
- **And when** the user clicks **Expand all**
- **Then** every heading is revealed, down to the deepest level
- **And** on a heading-less document (the "No headings" placeholder) both buttons do nothing and never error

### 12.18 The outline scroll-spy follows expand and collapse
- **Given** a document positioned at a lower section (a deep heading at the top of the preview viewport, or the caret in it in edit/split) so the outline highlights that deep heading
- **When** the user collapses so the highlighted heading is no longer visible (Collapse all, or collapsing one of its ancestor nodes)
- **Then** the highlight **rises to the nearest still-visible ancestor** heading — it is never left stale on a now-hidden row — and the document does **not** scroll or move the caret
- **And when** the user re-expands toward that heading (Expand all, or expanding an ancestor node one level at a time)
- **Then** the highlight **descends back toward the exact heading**, reaching it once it is fully visible again — following the visible frontier, still without scrolling the document
- **And** these expand/collapse-driven highlight moves are purely visual: expanding or collapsing a node must **never** scroll the preview or move the caret. Only a genuine outline click / keyboard-select on a *different* heading navigates (GTK4Rs/AP-112)

### 12.19 Closing a tab mid-navigation aborts the pending scroll gracefully
- **Given** a preview tab with a navigation scroll still in flight (from an outline click, find-in-preview, or a cross-document fragment link)
- **When** the tab or window is closed or dismissed before that scroll has settled
- **Then** the pending scroll aborts gracefully and the tab closes successfully
- **And** a scroll requested on a tab that stays open still lands on its target, including a freshly opened fragment link

### 12.20 The outline rebuilds as the document's headings change
- **Given** the outline is shown for a document
- **When** the document's headings change — one typed, retitled, re-levelled, or deleted in the editor; an undo or redo of such an edit; an external reload that changes them
- **Then** the outline reflects the new headings without the user switching view mode, switching tab, or reloading first — and a selected heading that still exists keeps its selection (POLICY Derived-view CAM row 1, columns A/B)

### 12.21 Tab switch scrolls the outline list to its selected row
- **Given** two tabs with enough headings that the outline list scrolls, tab A positioned so the outline highlights a far section (top-of-viewport in preview, or the caret's heading in edit/split), and the shared outline scroller left showing a different part of the list (e.g. after visiting a shorter-outline tab, or parked at the top)
- **When** the user switches to tab A
- **Then** the outline still highlights the correct section for tab A (12.16) **and** that selected row is scrolled into view in the outline list — the highlight is never left correct-but-off-screen under a stale scroller position from the previous tab
- **And** this reveal runs only after the scroll-spy has settled the selection for the newly active tab (not on every document `value-changed`), so a user who scrolled the outline by hand while reading is not fought mid-scroll
- **And** the reveal does not re-fire outline navigation (spy guards stay quiet — GTK4Rs/AP-112)

### 12.24 Collapsed outline sections stay collapsed across tabs and edits

- **Given** a document whose outline has nested headings, with some sections collapsed and others left open
- **When** the reader switches to another tab and back, switches view mode, or edits the document
- **Then** the outline comes back folded the way they left it — the sections they collapsed are still collapsed, and the ones they left open are still open
- **And** each document remembers its own folding: collapsing a section in one tab never folds anything in another, even though both share the one outline panel
- **And** a heading nobody has touched is shown expanded, so a newly typed heading appears open rather than hidden (12.17's fully-open default still governs anything unremembered)
- **And** inserting, deleting or reordering *other* headings does not disturb what is folded
- **And** renaming a heading re-expands that heading and anything nested under it, which is the accepted cost of never collapsing the wrong section by mistake
- **And** none of this survives a restart — a reopened document starts fully expanded, because the folding describes a document that may since have changed

### 12.25 An outline row navigates to the heading it is showing
- **Given** a document open in an editor-visible mode, and an edit made above a heading the outline lists
- **When** the reader activates that heading's outline row — **including inside the 300 ms window before the outline is rebuilt**
- **Then** the caret and viewport arrive at **that heading**, not at the byte offset it occupied before the edit
- **And given** the row's activation records a Back/Forward entry
- **Then** the entry names the heading the reader activated, so a later return arrives where they were — a recorded place outlives the render that produced it, and a wrong one cannot be noticed later
- **And** the scroll-spy's own selection state never suppresses a navigation the reader asked for
- **And given** the heading has been renamed or deleted since the row was built
- **Then** the activation navigates nowhere rather than to the heading that has moved into its place
- **Rationale** the row used to bake a source offset at build time and to fetch its Back/Forward slug through a positional index into a list the outline re-derives. Both are stale for the length of the debounce, and the second **launders a stale index into a durable record**: the slug resolves perfectly, to the wrong heading. The row now carries the heading's own title path — the same durable name the collapsed-section state is keyed on (12.24) — the editor's offset is re-derived from the live document at the click, and the recorded slug is found by TITLE rather than by any index. The row's build-time index survives for one job only, the preview scroll, because the preview's own heading list is of that same build

### 12.11 The outline panel has a labelled header
- **Given** the outline sidebar is shown
- **Then** a fixed caption reading "Outline" sits at the top of the panel and does not scroll with the heading list
- **And** the header carries a close (×) button that hides the sidebar (sharing the same `win.outline` toggle as the toolbar button / View menu / F9)
- **And** it carries a search button that opens and closes the outline's filter (12.26), pressed for as long as the filter is open; the annotations pane's header carries the same button for its own filter (20.24)

### 12.23 Fast wheel-scrolling the outline never jumps the list
- **Given** a document with enough headings that the outline list scrolls over many screens (this file is the reference case), positioned somewhere below the top
- **When** the reader scrolls the outline list upward with the mouse wheel **quickly** — fast enough to deliver more than one scroll event per displayed frame
- **Then** the list travels smoothly upward by the same distance per click as a slow scroll, and never jumps — in particular it never snaps back to the end of the list, at any point in the gesture
- **And** the same holds for the annotations list, which is the same kind of pane
- **And** slow scrolling, scrolling downward, dragging the scrollbar, and clicking a row to navigate are all unchanged

### 12.22 The outline includes headings inside collapsed disclosures
- **Given** a document with headings inside a collapsed disclosure block
- **When** the outline is shown
- **Then** those headings are listed in order like any others, and activating one expands its disclosure and navigates to it — the outline models the document, not the viewport

### 12.26 The outline can be narrowed to headings matching typed words
- **Given** a document with many headings, shown in the outline
- **When** the reader opens the outline's filter from the search button in its header and types one or more words
- **Then** the outline shows only headings that contain every typed word, in any order, ignoring case, with partial words counting
- **And** the matching text is highlighted in each shown heading
- **And** each match stays under its section path: ancestors that do not match are shown dimmed, and a match's own sub-headings are hidden unless they match too
- **And** the filter bar shows how many headings match out of the total, beside the filter box, while the outline's own heading stays "Outline"
- **And** when nothing matches, the outline says so instead of going blank

### 12.27 Clearing the outline filter restores the outline as it was
- **Given** an outline with some sections collapsed by the reader, and a filter applied
- **When** the reader clears the filter, with the clear-text icon or Escape, or closes the filter from the search button
- **Then** every heading returns, folded exactly as it was before filtering
- **And** closing the filter always clears it, so no rows are ever hidden while the filter is out of sight
- **And** Expand all and Collapse all are unavailable while the filter is applied, and available again once it is cleared

### 12.28 Navigating from a filtered outline keeps the filter
- **Given** a filtered outline
- **When** the reader activates a shown heading, by click or keyboard, or presses Enter in the filter box
- **Then** the document navigates to that heading, or to the first match for Enter, exactly as from an unfiltered outline (12.4, 12.5)
- **And** the filter stays applied so the reader can try another match

### 12.29 The outline filter follows the document
- **Given** a filtered outline
- **When** the document's headings change, or the reader switches to another tab and back
- **Then** the filter is re-applied to the current headings, and each document keeps its own filter text
- **And** the outline's current-section highlight falls on the nearest shown heading when its own section is filtered out

### 12.30 A heading gone to from the outline stays highlighted until the reader moves
- **Given** the outline has the keyboard or the pointer, in any view mode
- **When** the user presses Down or Up, once or several times without waiting, or clicks a heading
- **Then** each press moves the highlight by exactly one shown row, and it stays there: the scroll it starts never moves it back, including to a heading too near the end of the document to reach the top of the pane, and to one inside a disclosure that going there opens
- **And** it stays until the reader moves: in preview mode by scrolling the page, in edit and split mode by moving the caret (12.12, 12.14), and in any mode by going somewhere with a command, editing or reloading the document, or changing the view mode
- **And** from then on the highlight follows the reader again (12.12, 12.14)

## 13. Preview zoom

> Zoom In / Zoom Out / Reset Zoom scale the preview text on a discrete ladder
> (50 → 75 → 100 → 125 → 150 → 175 → 200 → 250 → 300%). Zoom is **window-scoped**
> (an accessibility accommodation; it does not vary as the user switches tabs in
> one window). Implemented via **two halves that must stay in lock-step**: a CSS
> `font-size: {zoom}em` rule scoped to a per-window class
> (`.scrib-win-<id> textview.scrib-preview`, so a process-global provider cannot
> collide across windows — GTK4Rs/AP-77) plus explicit pixel-margin scaling
> in `setup_tags` and `preview.rs` (both must scale; neither alone is sufficient).

### 13.1 Zoom In enlarges preview text proportionally
- **Given** the window is in preview or split mode
- **When** the user invokes Zoom In (Ctrl++, Ctrl+=, the View menu item, or the toolbar button)
- **Then** the preview text grows to the next step on the zoom ladder; body text, heading sizes, and paragraph spacing all scale together

### 13.2 Zoom Out shrinks preview text proportionally
- **Given** the window is in preview or split mode
- **When** the user invokes Zoom Out (Ctrl+-, View menu, or toolbar button)
- **Then** the preview text shrinks to the next smaller step on the zoom ladder

### 13.3 Reset Zoom returns to 100%
- **Given** the window is in preview or split mode at a non-default zoom level
- **When** the user invokes Reset Zoom (Ctrl+0, View menu, or toolbar button)
- **Then** the zoom level returns to 1.0 (100%) — body text at the base font size

### 13.4 Zoom controls are bounded and disabled at limits
- **Given** the zoom level is at its minimum (50%) or maximum (300%)
- **When** the user looks at the Zoom Out or Zoom In control respectively
- **Then** that control is disabled — stepping past the ladder boundary is not possible
- **And** Reset Zoom is disabled when the zoom level is already 1.0 (no-op reset)

### 13.5 Zoom controls are disabled in pure-edit mode
- **Given** the window is in edit mode (no preview visible)
- **When** the user looks at the Zoom In, Zoom Out, and Reset Zoom controls (View menu or toolbar)
- **Then** all three are disabled — zoom applies to the preview, which is not visible

### 13.6 Zoom level persists across sessions
- **Given** the user sets the zoom level to a non-default value and closes the application
- **When** the application is relaunched
- **Then** the preview opens at the zoom level from the previous session

### 13.7 Reading position is preserved across zoom changes
- **Given** the user has scrolled partway through a document in preview or split mode
- **When** the user changes the zoom level
- **Then** the viewport stays approximately at the same relative position in the document rather than jumping to the top
- **And** this holds for **repeated, rapid** zoom steps (and a zoom taken immediately after a scroll), not only a single well-spaced step — successive zooms do not accumulate an upward drift toward the top

### 13.7a Nothing else flashes up during a zoom or a theme change
- **Given** a document in Preview or Side by Side, scrolled partway down
- **When** the user changes the zoom level or the theme
- **Then** the page changes where it stands: no other part of the document is shown on the way, not even for a moment

### 13.8 Zoom is isolated per window (multi-window)
- **Given** two or more windows are open in the same process, each showing a preview
- **When** the user zooms one window (or opens a new window)
- **Then** only that window's preview changes size; every other window keeps its own zoom level — text *and* geometry (headings, spacing, table cells) — with no shift, collapse, or garble in any other window, and opening a later window never resets an earlier window's zoom (GTK4Rs/AP-77)

### 13.9 A tab moved between windows adopts the destination window's zoom
- **Given** a preview- or split-mode tab in a window at one zoom level (e.g. 100%) and a destination window at a different zoom level (e.g. 300%)
- **When** the tab is moved into the destination window (cross-window drag or View ▸ Move Tab to New Window)
- **Then** the moved preview re-renders fully at the destination window's zoom — **both** the font and the pixel geometry (heading scale, spacing, and especially table-cell layout) scale together, with no residual garble from the source zoom — and the source window is otherwise unaffected (GTK4Rs/AP-77)

### 13.10 The editor stays responsive after switching out of a zoomed preview
- **Given** the user changed the zoom level while in preview mode
- **When** they switch to edit (or split) mode
- **Then** the editor pane is immediately navigable — the mouse wheel, PageUp/PageDown, and the caret all scroll it normally (the reading position carries over and the scroll range is never left frozen/collapsed)

### 13.11 Images scale with the zoom level
- **Given** a document containing an image — a Markdown `![](…)`, or a raw-HTML `<picture>`/`<img>` (2.23) — rendered in preview or split mode
- **When** the user changes the zoom level
- **Then** the image's on-screen size scales with the zoom factor, alongside the text around it (at 200% it is twice its 100% size), with its aspect ratio preserved at every step on the ladder
- **And** this holds for an image that was **already too wide for the pane at 100%** — the case the report came from. Its fit to the column is decided at 100% and that fitted size is what scales, so zooming in enlarges it past the column and the preview scrolls horizontally to reach the rest. An image already at the pane's width is exactly the one a reader most needs the zoom control to act on, so leaving it fixed would answer the complaint in name only
- **And** at 100% and below, nothing changes: every image still fits the pane per 2.21 and no horizontal scrollbar appears in the default view
- **And** the pane keeps drawing throughout — stepping the whole ladder and resizing the window at maximum zoom never leaves the preview blank or empty (the anchored-child width churn of GTK4Rs/AP-23, which an over-wide image is the shape of)
- **And** a **vector** source (SVG) held on disk is re-rasterised at the scaled size rather than upscaled from its natural-size raster, so text drawn inside the image stays sharp at every zoom step — the reader's remedy for small diagram text is the zoom control, and it has to work on the diagram, not only on the prose around it. A **remote** vector image keeps its natural-size decode and softens as it grows: the remote cache is keyed by URL and holds decoded textures, so re-rendering per zoom step would turn each step into a fresh network fetch, which is a worse defect than a soft image on a path the reader has to opt into
- **And** zooming in never makes an image disappear or shrink. Where the scaled size would cost more to rasterise than `limits::MAX_VECTOR_RASTER_PIXELS` allows, the image is still **drawn at the size zoom asked for** and only its raster is bounded — so it goes soft rather than small, and the reader who zoomed in is never answered with less than they had. (Distinct from §14's `MAX_IMAGE_PIXELS`, which refuses a hostile *input* outright; this one bounds an allocation the application chooses on the reader's behalf.)
- **And** the broken-image placeholder (2.5) scales on the same terms, so a document of blocked images does not stop responding to zoom

### 13.12 The zoom ladder is reachable from the mouse wheel
- **Given** the window is in preview or split mode
- **When** the reader holds the platform's own command modifier — **Ctrl** on Linux and Windows, **⌘** on macOS (9.36) — and turns the wheel over the **preview** pane
- **Then** wheeling up steps one rung *in* and wheeling down steps one rung *out*, one rung per wheel click, and the pane does **not** scroll while that modifier is held
- **And** it is the same command as every other zoom surface, so it stops at the ladder's ends (13.4), is inert in pure-edit mode (13.5), and keeps the reading position (13.7) — a wheel zoom is an extra input to Zoom In / Zoom Out, never a second implementation of them
- **And** a touchpad steps once per wheel-notch of *travel* rather than once per event, so one flick does not run the ladder end to end; travel that reverses inside a rung cancels instead of stepping twice
- **And** with the modifier released, the wheel scrolls that pane exactly as before
- **And** over the **editor** pane in split mode the gesture does nothing — zoom scales the preview, so that is where it is offered

---

## 14. Show Unsafe Images

### 14.1 Remote images are blocked by default
- **Given** a document containing a remote image (e.g. `![badge](https://example.com/badge.png)`)
- **When** the document is rendered and "Show Unsafe Images" is **off** (the default)
- **Then** a broken-image placeholder icon (`image-missing`) is shown where the image would be, and the alt text is **not** shown

### 14.2 Remote images load when the toggle is on
- **Given** a document containing a remote http/https image URL
- **When** "Show Unsafe Images" is toggled **on** (View menu checkbox or toolbar button)
- **Then** the image is fetched from the network and displayed inline in the preview
- **And** this holds on **every supported platform**, and on a host with no desktop VFS layer installed at all — the fetch is the application's own HTTP client, never a URI handed to GIO, whose `http`/`https` support is a separate Linux-desktop daemon (GTK4Rs/AP-292)
- **And** a fetch that does not produce an image — no network, a non-success status, or a response past the remote-image size limit — leaves the "Could not load image" placeholder **and** records the reason at `warn` naming the URL, so the failure is diagnosable from the log rather than only from a tooltip

### 14.3 Out-of-folder local images are blocked by default
- **Given** a document containing an image whose local path resolves outside the document's folder (absolute path or `..` traversal)
- **When** rendered with "Show Unsafe Images" **off**
- **Then** a broken-image placeholder icon is shown (the containment gate is enforced — TDD §2.7)

### 14.4 Out-of-folder local images load when the toggle is on
- **Given** a document referencing a local image outside the document folder
- **When** "Show Unsafe Images" is **on**
- **Then** the image is loaded from its absolute path and displayed inline — except a path on a network share, which the toggle never admits (2.7)

### 14.5 Toggling off immediately shows broken-image placeholders
- **Given** "Show Unsafe Images" is on and the preview shows remote or out-of-folder images
- **When** the user toggles the setting off
- **Then** the preview re-renders immediately and all unsafe images are replaced with the broken-image placeholder icon

### 14.6 The toggle state persists across restarts
- **Given** the user sets "Show Unsafe Images" to on (or off)
- **When** the application is closed and reopened
- **Then** the toggle restores to the last saved state

### 14.7 The toggle appears in the View menu and toolbar
- **Given** the application is open
- **Then** "Show Unsafe Images" appears as a checkable item in the View menu
- **And** the toolbar carries a toggle button (`image-x-generic-symbolic`) for the same action
- **And** both surfaces reflect the same state — checking one checks the other

### 14.8 Non-http/https schemes are always refused
- **Given** a document containing an image with a `file://`, `smb://`, or other non-web scheme
- **When** rendered with "Show Unsafe Images" **on**
- **Then** the image is still refused (broken-image placeholder shown) — only http and https are admitted by the unsafe flag

### 14.9 An image that cannot be shown always leaves a placeholder with a reason
- **Given** an image that cannot be displayed — blocked by policy, its path/URL unresolvable (**not found** at render time), or a resolved file/URL that fails to decode as an image
- **When** the document is rendered (including after toggling "Show Unsafe Images")
- **Then** a broken-image placeholder icon (`image-missing`) is shown in its place — the render **never** silently degrades to the bare alt string
- **And** the placeholder's tooltip states the reason and the offending `src`: "Blocked image (enable Show Unsafe Images to load): …", "Network share images are never loaded: …" (2.7), "Image not found: …", or "Could not load image: …"
- **And** in particular, toggling "Show Unsafe Images" on an image whose file is absent at that instant replaces the "blocked" placeholder with a "not found" placeholder (icon retained) — it does **not** remove the icon and leave only alt text, which read as the toggle having done nothing
- **And** "blocked" is reserved for a reference the toggle could actually admit — a remote URL, or a local path that **exists** and escapes the document folder. A path that is *contained* (or would be) but has **no file behind it at render time** reads as **not found**, with the gate on or off: it is unresolvable, not refused, and the "enable Show Unsafe Images" wording would otherwise invite the reader to lift a safety gate that was never what stopped them. This is what a document and its images arriving together — a checkout, a sync, a generator — looks like when the image loses the race by a frame (the render is a snapshot; the reason it gives must still be true)

### 14.10 Toggle re-renders live editor content in split mode
- **Given** the application is in split (side-by-side) mode and the user has typed a new unsafe image into the editor
- **When** the "Show Unsafe Images" toggle is changed
- **Then** the preview re-renders from the **current editor buffer contents**, not from any stored snapshot — the newly-typed image either loads or shows a placeholder depending on the new toggle state

### 14.11 A document that is slow to open takes the unsafe-images setting of the one it was opened from
- **Given** a document opened by a link or by File ▸ Open, whose file is slow to read
- **When** the user switches to another tab before it opens
- **Then** it opens with the unsafe-images setting of the document it was opened from, not of the one now in front

### 14.12 A slow remote image is given up within seconds
- **Given** a remote image being shown, from a server that is unreachable, stops answering, or sends without ever finishing
- **When** it is fetched
- **Then** the attempt is over within a few seconds, whatever the server went on sending, and the "Could not load image" placeholder stands in its place
- **And** the limit is for each image; the window goes on answering meanwhile (14.13)

### 14.13 A remote image is fetched while the window goes on answering
- **Given** a document with remote images, "Show Unsafe Images" on, and a server that is slow or never answers
- **When** the document is rendered
- **Then** the page is shown at once, with a placeholder where each image not yet fetched will be, and the window goes on answering input
- **And** the placeholder's tooltip and accessible name read "Loading image: …" with the `src`; once the image is known not to be had they read "Could not load image: …" and the picture icon becomes the broken-image one
- **And** an image that arrives takes its placeholder's place without the document being rendered again, so a selection stays as it was
- **And** images are fetched one at a time; one address is requested once, however many images or documents show it
- **And** a server that could not be reached or stopped answering does not hold up the images of others: its remaining images are asked for after theirs
- **And** an image arriving after its document was rendered again, closed, or shown with the setting turned off is not put in; one whose turn had not come and that no document waits for any more is never requested; what arrives for nobody is dropped without being decoded
- **And** a window closed meanwhile is gone at once, not when the fetch ends
- **Limitation** the image is decoded on the main thread, as a local one is, so a very large one can still hold the window for the time that takes

### 14.14 A remote image that arrives does not move the text being read
- **Given** a remote image still to arrive, and a reader further down the page
- **When** the image arrives and makes the page above them longer
- **Then** the text they are reading stays where it was, in every frame painted; in Side by Side this holds for both panes
- **And** while the reader is scrolling, or a jump is under way, the image waits until the page is at rest, so neither is cut short
- **And** an image arriving in a background tab goes in when that tab is shown, with the reader's place kept
- **And** an image whose line is at or below the top of the page goes in at once (in Side by Side, once the panes are at rest): what stands under it moves down

### 14.15 An image on the page is not fetched again because the page is rendered again
- **Given** a document showing remote images too large to be kept in memory together, or one too large by itself
- **When** the document is rendered again with them still in it: an edit in Side by Side, a zoom, a section folded elsewhere
- **Then** nothing is requested, no placeholder is shown, and the page does not change height on their account
- **And** once no page shows an image, nothing beyond the ordinary image cache keeps it in memory

---

## 15. Tabbed documents

> A window holds one or more tabs, each an independent document.
> §7 covers cross-window drag; this section covers tab lifecycle, per-tab vs.
> per-window scoping, and multi-tab session persistence.

### 15.1 New Document opens a tab in the current window
- Same rubric as 9.1 (a new blank tab opens in the current window and becomes active, without closing the existing window or any of its other tabs) — see 9.1.

### 15.2 Close Tab closes only the active tab
- **Given** a window with two or more tabs
- **When** the user selects File ▸ Close Tab or presses Ctrl+W
- **Then** only the active tab closes, the window stays open showing the next tab, and the other tabs are unaffected
- **And given** a window with exactly one tab
- **When** the user closes that tab
- **Then** the window itself closes (parity with §7.4's window-close prompt)
- **And given** one of the application's dialogs in front of the window
- **When** the Close Tab command reaches the window behind it, as from macOS's menu bar
- **Then** the dialog closes, a question it asked being answered as cancelled, and no tab or window closes
- **And** where the desktop gives the shortcut to the dialog alone, no tab or window closes either

### 15.3 View ▸ New Window opens a separate window
- **Given** the application is running with one or more windows open
- **When** the user selects View ▸ New Window or presses its shortcut
- **Then** a brand-new window opens with one new blank tab, and every existing window is left untouched

### 15.4 View ▸ Move Tab to New Window detaches the active tab
- **Given** a window with two or more tabs
- **When** the user selects View ▸ Move Tab to New Window (or presses its shortcut)
- **Then** the active tab (its content, undo history, and view mode) moves into a brand-new window
- **And given** a window has only ONE tab
- **Then** the command is disabled entirely (menu item, toolbar button, and accelerator all inert) — moving a window's only tab would just leave an identical, empty-of-purpose window behind (see 7.7 for the still-reachable drag/desktop-drop paths, which are unaffected)

### 15.5 Previous Tab / Next Tab cycle within the window
- **Given** a window with two or more tabs — including when the active tab is the window's initial tab, not yet manually switched to
- **When** the user selects View ▸ Next Tab / Previous Tab, or presses their shortcuts
- **Then** the active tab advances or retreats by one, wrapping around at either end, without affecting any other window

### 15.6 Tabs can be reordered within a window
- **Given** a window with two or more tabs
- **When** the user drags a tab sideways within its own window's tab strip
- **Then** the tab's position in the strip changes accordingly, with no effect on its content or active state

### 15.7 Window title names the active document and counts the others; the tab strip is always visible
- **Given** a window with exactly one tab
- **Then** the window title shows that tab's filename (or "Scribobulate" if untitled) with no parenthetical count, and the tab strip is nonetheless visible (rewritten — a hidden strip is the only grab handle a tab drag has, native reorder and the custom drag source alike, so hiding it at one tab made that tab permanently undraggable; no longer conditioned on tab count or how many other windows are open)
- **And given** a window with two or more tabs
- **Then** the window title shows the **active** tab's filename followed by a count of the window's *other* tabs — "notes.md (+2 documents) — Scribobulate", singular at exactly one other ("notes.md (+1 document) — Scribobulate") — the tab strip is visible, and each tab's own label shows its filename plus a "•" marker while it has unsaved changes
- **And given** the active tab is untitled (no backing file) while the window holds others
- **Then** the app name takes the filename's place and still carries the count ("Scribobulate (+2 documents)"), exactly as a lone untitled tab reads a bare "Scribobulate"
- **And when** the user switches tabs, with no other change to the window
- **Then** the title re-aims at the newly active document and keeps the same count — the title tracks *which* document is on screen, not merely how many there are
- **And** hovering a tab shows a tooltip with the backing file's full absolute path, or "Unsaved" for a tab that has never been saved to a path (updated the moment a Save As adopts a path)

### 15.8 View mode is restored per tab
- **Given** two tabs in the same window, one in Preview and the other in Split
- **When** the user switches from one tab to the other
- **Then** the view mode shown changes to match the newly active tab's own stored mode, not the previously active tab's; the split arrangement (pane order and orientation) stays the same across the switch, because it belongs to the application, not the tab (15.8a)

### 15.8a New tabs, moved tabs and other windows follow the app-wide split arrangement
- **Given** Swap Panes and Vertical Split are turned on in one window
- **When** a new tab is opened in that window (File ▸ New Document, or any other new-tab path), a new window is opened, or the user looks at a tab already open in a different window
- **Then** each of them shows the same swapped, vertical arrangement rather than the default; a tab moved between windows keeps it, and no two windows can disagree

### 15.9 Zoom is scoped per window and applies to every tab
- **Given** a window with two or more tabs
- **When** the user changes the zoom level
- **Then** every tab's preview in that window rescales (both the live one and any in the background), and every other window's zoom level is unaffected

### 15.10 Session restore rebuilds every window and every tab
- **Given** two or more windows were open at quit, each with two or more tabs in a mix of view modes and zoom levels, with Swap Panes and Vertical Split turned on
- **When** the application is relaunched
- **Then** every window reopens with the same size and zoom level; every tab reopens with its own path (or blank, if untitled) and view mode; the split arrangement is restored once, for the whole application; and each window's previously active tab is the one shown

Rubrics 15.10a–15.10f cover restoring each window's **window place** (PRODUCT.md vocabulary).

### 15.10a Restored windows return to their place
- **Given** an X11 desktop where, at quit, the application's windows are spread across different virtual desktops, activities and monitors
- **When** the application is relaunched and restores the session
- **Then** each window opens on its own virtual desktop, in its own activities, on its own monitor at the same position on that monitor, and does not appear somewhere else first and then jump
- **And** a window that was on all desktops, or on several or all activities, is restored to exactly that
- **And** each window state it had (kept above or below, shaded, without titlebar and frame) is restored with it

### 15.10b Restored windows keep their size, maximized and full screen
- **Given** windows of different sizes, some maximized and some full screen, open at quit, on any platform
- **When** the application is relaunched and restores the session
- **Then** each window reopens at the size it had, a maximized window reopens maximized, a full screen window reopens full screen on the same monitor, and leaving maximized or full screen brings back the size it had before
- **And** a window's size does not drift across repeated quit-and-relaunch cycles

### 15.10c The place recorded is where the window was at quit
- **Given** a window whose place changed after it was opened: moved to another virtual desktop, activity or monitor, resized, or a window state turned on or off
- **When** the application quits and is relaunched
- **Then** the window comes back where it was at quit, not where it was first opened

### 15.10d A place that no longer exists degrades one part at a time
- **Given** a saved session where a window's virtual desktop, activity or monitor no longer exists (the desktop was removed, the activity deleted, the monitor disconnected)
- **When** the session is restored
- **Then** that part of the place falls back to where a new window would go, every part that still exists is applied as usual, and the restore otherwise proceeds normally
- **And** a window whose monitor is now smaller than it was opens with its title bar on that monitor, never off-screen
- **And** a full screen window whose monitor is gone opens full screen on the monitor a new window would use
- **And** a window whose monitor is gone opens at its saved size, but no wider than the widest and no taller than the tallest monitor still attached

### 15.10e Only session restore uses the place
- **Given** the application is running
- **When** a new window is opened by any path other than session restore
- **Then** it opens where the window manager places new windows, exactly as before

### 15.10f Off X11, only size, maximized and full screen are restored
- **Given** a desktop other than X11 (macOS, Windows, Wayland), or a session saved on one and restored on another
- **When** the session is saved and restored
- **Then** size, maximized and full screen are restored as on X11; the window otherwise opens where the desktop places new windows, the X11-only parts of a saved place are ignored without error, and every other part of the restore (15.10) is unaffected

### 15.10g A document first saved while quitting comes back with its file
- **Given** an untitled document with text, and the user quits
- **When** they choose Save and give it a name
- **Then** the next start opens that file in the tab's place, not a blank tab

### 15.11 Closing a window with several dirty tabs prompts sequentially
- **Given** a window with three tabs, two of them dirty
- **When** the user closes the window (or quits the application)
- **Then** a Save/Discard/Cancel prompt appears for the first dirty tab, then — once resolved — for the second, and choosing Cancel at any point aborts the whole close, leaving all three tabs exactly as they were

### 15.12 Find query and match position are preserved per tab
- **Given** the user has searched for a term in one tab
- **When** they switch to a different tab and back
- **Then** the find bar shows the same query and match state it had when they left that tab, not the other tab's query
- **And** switching tabs while a find query is active in the tab being left — to a tab with a different (including empty) query of its own — never crashes or aborts the process, regardless of how many times it's repeated (a `RefCell` double-borrow that produced a non-catchable process abort — GTK4Rs/AP-61)
- **And** the tab's **match options** (§11.13) come back with its query — both the search's own behaviour and every control that shows it, the find-bar toggles and the Edit-menu ticks alike, because a mirror that lags is the `show-unsafe-images` defect in a second place
- **And given** the session is saved and the application restarted
- **Then** each restored tab has its own options back, while the find bar restores **closed** and no search is in force — a committed query survives as history, but restoring a search the reader did not just ask for is a different thing from restoring how they read

### 15.13 A background tab's own file changes are tracked correctly
- **Given** a window with two tabs, each backed by a different file on disk, with the second tab inactive (in the background)
- **When** the second tab's *own* backing file changes on disk
- **Then** the conflict/reload handling (§3, §5) is evaluated against the second tab's own path, source, and dirty state — not the currently active tab's — and any resulting toast or reload applies to the second tab, not the one on screen

### 15.14 Per-tab toggles and path-dependent commands follow the active tab
- **Given** two tabs in the same window with different "Show Unsafe Images" settings, and only one of them backed by a file
- **When** the user switches between them
- **Then** the Show Unsafe Images toggle immediately reflects the newly active tab's own setting, and Copy Full Path / Reload immediately enable or disable to match whether the newly active tab has a backing file

### 15.15 One invocation opens at most one new window, all its files as tabs
- **Given** the application is launched (or handed a request via D-Bus) with two or more Markdown file paths at once — whether from a shell glob or explicit separate arguments
- **When** it starts processing them
- **Then** every file that isn't already open elsewhere lands as a tab of a single new window (or the current blank window/tab, per 1.5/1.6) — that one invocation never opens more than one new window
- **And given** one or more of the specified files is already open in a tab of some other, already-open window
- **When** the same invocation processes them
- **Then** that file is skipped from the new window — its existing tab is focused instead (15.16) — while every other, not-already-open file still lands together in the one new window

### 15.16 An already-open file is focused, wherever it is
- **Given** a file is already open in some tab of some window, whether or not that tab is the active one
- **When** the same file is opened again (via the interface, the command line, or a D-Bus-forwarded launch)
- **Then** the window containing that tab is focused and that tab becomes active, rather than opening a duplicate

### 15.17 Moving or closing a tab leaves the source window showing a surviving tab
- **Given** a window with two or more tabs — **including the specific case where the active tab is the very first tab the window was opened with and the user has not switched away from it and back**
- **When** the user moves that active tab to a new window (View ▸ Move Tab to New Window or dragging it out) or closes it (Ctrl+W / the tab's ×) while other tabs remain
- **Then** the source window switches to a remaining tab and shows that tab's document content **and** its outline — never a blank content pane with the moved/closed tab's outline still displayed (a "phantom tab")

### 15.18 The Documents list (View menu and toolbar combo) is a live, per-window list of that window's tabs
- **Given** a window with several open tabs — and possibly other windows open, each with their own tabs
- **When** the user opens View ▸ Documents
- **Then** it lists exactly THAT window's open tabs, in tab-strip order (each item switches to its tab when chosen; an unsaved tab reads "Untitled"; a filename's underscores are shown, not swallowed), with the currently-active tab marked
- **And** the list stays correct as the tab set changes — opening a file, New Document, closing a tab, moving/popping a tab between windows, reordering, and renaming via Save As all update it — while every other window's Documents shows only ITS OWN tabs, never this window's
- **And** the toolbar's **Documents combo box** is a *second surface of this same list*, not a parallel one: it presents the same items in the same order, marks the same active tab, and is driven by the same single action — so opening it, choosing from it, or watching it update is indistinguishable from the menu, and the two can never disagree
- **And** the combo's button **label shows the active document's filename** (ellipsized if long; "Untitled" for an unsaved tab), tracking every tab switch, close, move, and Save-As rename — a switch made from the strip or the menu retargets the combo label with no separate action, because the label reflects the one active tab rather than mirroring a surface

---

### 15.19 The tab context menu's per-tab commands act on the tab you right-clicked
- **Given** two open tabs, both backed by real files, tab A active and tab B in the background
- **When** the reader right-clicks tab B and chooses **Reload**
- **Then** tab B becomes the active tab **and** tab B's content reloads from disk, while tab A's content is unchanged
- **And When** the reader right-clicks tab B and chooses **Copy Full Path**
- **Then** tab B becomes active **and** the clipboard holds **tab B's** path, not tab A's
- **And When**, with tab B dirty, the reader right-clicks it and chooses **Save**
- **Then** tab B becomes active **and** tab B's content is written to disk, while tab A is untouched; choosing **Save As** on tab B likewise focuses it first, so the chooser's suggested name/location and the write both concern tab B
- These commands are window-scoped actions that always target the *active* tab, so the menu must focus the clicked tab **before** driving them. Without this, a right-click on a background tab silently acts on a different document — and Reload/Save prompt on a dirty buffer, so focusing first is also what lets the reader see the document the prompt is about

### 15.20 The tab context menu's sensitivity reflects the clicked tab, not the active one
- **Given** a right-clicked tab with no backing file (untitled), while the *currently active* tab does have one
- **Then** both Copy Full Path and Reload appear **insensitive** in that menu
- **And given** a right-clicked tab that is clean with its backing file present, while the *currently active* tab is dirty
- **Then** Save appears **insensitive** in that menu (Save As stays sensitive regardless — it carries no dirty/backing gate on any surface)
- The gate is derived from the clicked tab's own `has_path()` / dirty state, never from the action's `is_enabled()` — that would report the **active** tab's state on a menu opened over a different tab. (Contrast the Move-to-New-Window item, which *correctly* reads `is_enabled()`, because its precondition — more than one tab — is genuinely window-scoped and identical for every tab. The distinction is per-tab vs window-scoped, not a house style.)

### 15.21 Tabs present as tabs, and the active one stands out
- **Given** a window with two or more tabs, under any desktop GTK theme, light or dark
- **Then** each inactive tab presents visually as a distinct tab handle — a bounded surface, set apart from the strip it sits on and from its neighbours — rather than a bare label floating on the strip
- **And** the active tab is distinguishable from the inactive tabs at a glance, by appearance alone and without reading any label
- The *means* — fills, borders, edge treatments, which surface is lighter than which — are deliberately left unspecified. Theming is fluid and derived from the desktop theme, so naming a mechanism here would make this rubric fail on every legitimate restyle. What must hold is the distinction, in both theme variants.

### 15.22 A tab whose backing file was deleted or truncated is badged and guarded like a dirty tab
- **Given** an open, saved document whose buffer is clean (no unsaved edits)
- **When** its backing file is deleted on disk (a genuine external deletion, not the app's own crash-safe self-rename on save), or emptied (3.5)
- **Then** its tab carries a leading **yellow ⚠** warning marker — the complement to the ⟳ reload badge (15.13) — shown whether the tab is active or in the background, and combinable with the dirty "•"; and the notice "File deleted on disk — save to restore it" or "File was truncated — save to restore it" appears (§3.4, §3.5)
- **And** Save is enabled, and saving over a truncated file writes at once — the blank file is not treated as an external change the save must warn about (5.2)
- **And** the ⚠ clears when a Save or Save As writes the document, a Reload reads the file back, or the file reappears with exactly the content last loaded or saved (3.6) — the tab returning to its plain label, and the "save to restore it" notice withdrawn at the same moment rather than left to lapse
- **And** closing that tab (its ×, Ctrl+W, Close Other Tabs) or its window prompts **Save / Discard / Cancel** first, exactly as an unsaved tab does — because the buffer holds the document's only remaining copy and closing without a Save would lose it — even though the buffer is byte-for-byte "clean" against a baseline whose file is gone; choosing Save re-creates the file and lets the close proceed

### 15.23 Cmd+M minimizes the window on macOS
- **Given** the application is running on macOS, with any window in front
- **When** the user presses Cmd+M
- **Then** that window is minimized to the Dock, as in any Mac application, its tabs and unsaved edits untouched, and every other window stays where it was
- **And** the Keyboard Shortcuts window lists Minimize with ⌘M
- **And** no menu on any platform has a Minimize item: a Mac application does not offer it from its own menus, and on Linux and Windows the window frame's own button is where it lives, so Minimize has no shortcut there either

### 15.24 Switching tabs gives the keyboard to the document
- **Given** a window with two or more tabs, and the keyboard focus anywhere in that window (the document, the find field, a sidebar, a toolbar control) or nowhere
- **When** the user switches to another tab by any means, whether or not that tab has been shown before
- **Then** the document shown has the keyboard focus, so the arrow and paging keys work on it without a click
- **And** in a split, it goes to the pane the user last worked in

## 16. Keyboard-shortcuts help & status surfaces

> These rubrics cover the discoverability surfaces: the keyboard-shortcuts
> window, the accelerator-bearing tooltips, and
> the status-bar reload announcement. The persistent unsaved-changes indicator is
> §4.4; the transient *visual* reload toast is §5.4 — 16.3 is the complementary
> *status-bar* half of that same event.

### 16.1 A keyboard-shortcuts window is discoverable
- **Given** any open window
- **When** the user presses its shortcut, or chooses Help ▸ Keyboard Shortcuts
- **Then** a keyboard-shortcuts window opens, listing the application's shortcuts

### 16.2 The shortcuts window is accurate and complete
- **Given** the keyboard-shortcuts window is open
- **When** the user reads it
- **Then** every command that has a keyboard shortcut is listed, grouped by area and paged in this order (File, Edit, Annotate, Format, Blocks, Headings, Insert, View, Navigate, Zoom, Windows & Tabs), so File and Edit are on the first page, each showing its command name and every platform-correct key combination that triggers it, the one its menu shows first — and a shortcut shown there really triggers that command
- **And** a pointer gesture the reader performs **under a held key** is listed in its area too — Ctrl+wheel zoom (13.12) — showing the modifier as a keycap and naming the motion in words, because GTK's accelerator vocabulary has none for a wheel. A gesture with **no** key in it stays out (the Back/Forward thumb buttons, 23.6): the key is what makes it this window's business
- **And** the whole window, including the control that switches between its pages, fits on a laptop-sized screen, with no part of it off the bottom of the screen
- **And** on macOS its keycaps write the modifiers as the menu bar does, ⌃ ⌥ ⇧ ⌘ in that order (Control, Option, Shift, Command), never as the words Ctrl, Alt or Shift

### 16.3 A clean auto-reload is announced in the status bar
- **Given** the editor has no unsaved edits and auto-reload is enabled
- **When** the file is changed on disk by another process and reloads
- **Then** in addition to the transient visual toast (§5.4), a brief "File reloaded" message appears in the status bar and clears itself after a few seconds, leaving the persistent status (§4.4) intact underneath

### 16.4 Toolbar controls have tooltips that include the shortcut
- **Given** a toolbar button for a command that has a keyboard shortcut
- **When** the user hovers the pointer over it
- **Then** a tooltip appears showing the command's name and, in parentheses, its shortcut (e.g. "Open (Ctrl+O)"); a command with no shortcut shows just its name

### 16.5 Status messages are announced to assistive technology
- **Given** a screen reader is active
- **When** the status bar text changes (unsaved-changes, "File reloaded")
- **Then** the change is announced politely (the status region carries an accessible "status" role) without stealing keyboard focus

### 16.7 Every control assistive technology can reach has a name
- **Given** a screen reader is active, and a window's toolbar, find bar, sidebars and tab strip
- **When** the user moves focus through the controls
- **Then** every icon-only button, dropdown and label-less text field announces a name describing the command it runs — not silence, and not the file path or availability note that a tooltip may separately carry
- **And** the same holds for a control in a transient **dialog** — the Go To Line / Insert Link / Insert Image / Insert Table prompt fields — which a window-scoped audit does not reach; a field sitting beside a visible `GtkLabel` still announces its own name rather than relying on the reader to associate the two
- **And** a control whose visible label shows a *value* rather than its purpose (the reading-theme and open-documents dropdowns, which display the active theme and document) announces its purpose, so the name does not change as the value does
- **And** a shortcut is announced as a shortcut rather than as part of the control's name

### 16.8 A timed status notice clears from the window that showed it
- **Given** a transient status-bar notice is up in a window (a "File reloaded"/"File saved" announcement, a "Document copied" confirmation, or a link-navigation error — a lost file is not one of them, since it stays reported while it lasts, 16.16), and it clears itself after a few seconds
- **When** the tab that raised it is dragged to another window, or closed, before the notice's time is up
- **Then** the notice still clears from the window it appeared in, leaving that window's persistent status (§4.4) intact underneath — it is never left on screen permanently, and it never appears in the window the tab moved to

### 16.9 A menu item's shortcut hint is the key that command is bound to
*(Drafted for a review finding that measurement refuted, and aimed at what survived. The finding was that two View-menu items set no `accel` attribute and therefore showed no key. They showed the right key: GTK derives the hint from the registered accelerator when the model declares none, MEASURED on two release binaries driven identically (GTK 4.6.9/X11) and read off the live macOS system menu bar by the `mac` seat through the Accessibility API. The attribute was then removed everywhere, since it could only restate the binding or silently contradict it — a third binary proved an attribute WINS over the binding. The reachable defect is therefore a command whose accelerator is never registered, which is the one state that yields a hintless item.)*
- **Given** a command that has a keyboard shortcut and a menu-bar item
- **When** the user opens the menu containing it
- **Then** that item shows the command's shortcut beside its label, in the platform's own spelling (Cmd on macOS, Ctrl elsewhere), and the key shown is the key that command is actually bound to — agreeing with the shortcuts window (§16.2) and the toolbar tooltip (§16.4), the other two discoverability surfaces
- **And** a command that has no shortcut shows no hint, so a blank is information rather than an omission

### 16.10 Messages on the left, indicators on the right
- **Given** a window with the status bar shown
- **Then** messages — the status line, notices, a hovered link's target, export progress — sit at the left, and each indicator is a separate item grouped at the right edge in the order word count, zoom, line and column, line endings
- **And** a long message is shortened with an ellipsis and never displaces or hides an indicator
- **And** hiding the status bar (9.17) hides them all

### 16.11 The status bar counts the document's words
- **Given** a document in any view mode
- **When** the user types, the document reloads, or the user switches tabs
- **Then** the right side shows the word count of the document's readable text, updated promptly — Markdown syntax, link and image addresses, image descriptions and annotation comments are not words, while the text an annotation highlights is — and its tooltip gives the character count
- **And given** text is selected in either pane, a table cell included
- **Then** it shows "N of M words" for the selection, the words of any table within it included
- **And given** several windows are opened at once, **Then** each one counts its own document — no window is left waiting on a count that never arrives
- **And** a word is what a reader takes for one: `don't` and `well-known` are one word each, while an underscore separates words as a space does (`snake_case` is two); double-clicking in a table cell selects by the same rule, which is also body text's

### 16.12 The status bar shows the zoom level
- **Given** a preview is visible
- **Then** the zoom level shows as a percentage and follows every zoom change — menu, keys and wheel (13.12)
- **When** the user clicks it
- **Then** the zoom resets to 100% exactly as View ▸ Reset Zoom does
- **And given** Edit mode, **Then** it is hidden

### 16.13 The status bar shows the document's line endings
- **Given** a document
- **Then** the status bar shows `LF`, `CRLF` or `Mixed`, following edits, reloads and tab switches
- **And** a new document shows `LF` on every platform: the indicator describes the document, not the computer, and a new document's line breaks are line feeds wherever it is saved
- **And** it rides the same count as the word count (16.11), so it appears in every window on the same terms

### 16.14 A link's target shows in the status bar while hovered
- **Given** the pointer rests over a link in the preview — in body text or in a table cell, whether the link is the cell's whole content or sits beside other text (2.9)
- **Then** its URL shows in the message area, and clears the moment the pointer leaves the link, leaving the underlying status intact
- **And** moving from one link to another replaces the target rather than stacking a second

### 16.15 Quiet commands are acknowledged
- **When** Copy Document, Copy Link Location or Rename succeeds
- **Then** a brief message — "Document copied", "Link location copied", "Renamed to <name>" — appears in the status bar and clears itself after a few seconds

### 16.16 A lost file stays reported while it is lost
- **Given** the active document's file is deleted or emptied on disk
- **Then** the status bar says so for as long as that remains true — not for a few seconds — and stops the moment the file returns or the document is saved
- **And** switching tabs shows each tab's own state, and a passing message still up from another tab gives way to it at once
- **And given** live reload could not watch a document's file, **Then** the status bar says live reload is off for it, wherever the application can tell

### 16.17 Status-bar indicators have accessible names
- **Given** a screen reader is active
- **When** focus or review reaches an indicator
- **Then** it announces what the indicator is along with its value ("Word count, 1,234 words", "Zoom 110%, reset to 100%")
- **And** indicators do not announce every change — only the message area is a live status region (16.5)

### 16.18 The status bar names the active document by its path
- **Given** a window whose active document has a file
- **Then** the left of the status bar shows the file's whole path, the home folder written `~`, whenever no passing message covers it; a standing condition (16.16, "Unsaved changes") follows the path rather than replacing it, and a passing message (a hovered link, a confirmation) replaces it only while it shows
- **And** it follows the active document: a tab switch, Save As and a rename each show the new path
- **And given** a document that has never been saved, **Then** no path shows
- **And given** a path longer than the configured length (default 100 characters; 0 never shortens), **Then** its middle gives way to `...`: it keeps the first folder below the root (for a path in the home folder, the `~` itself) and as many trailing names as fit, never fewer than two folders and the file name — e.g. `~/.../Rust/Scribobulate/sdd/TDD.md`
- **And given** a path that is still too long that way, or has too few folders to leave any out, **Then** the longest folder name loses its start to `...` until the path fits, and the file name is cut that way only when no folder can give more
- **And** the window title keeps naming the document by its file name alone (15.7): window lists and task switchers have little room

### 16.19 Clicking the path copies it
- **Given** the status bar showing the active document's path
- **Then** the pointer over it is a hand, and over a passing message, or a status bar with no path, it is not
- **When** the user clicks it
- **Then** the clipboard holds the file's whole absolute path — never the `~` form or the shortened one — and "Path copied" acknowledges it (16.15)
- **And given** a passing message covering the path, **Then** a click there copies nothing

### 16.6 Online Markdown reference is reachable from Help
- **Given** any open window
- **When** the user chooses Help ▸ Markdown Reference
- **Then** the system default browser opens a Markdown syntax reference (the CommonMark reference the app's renderer follows), and the application keeps running normally

## 17. Annotation & review (CriticMarkup)

### 17.1 A highlighted claim renders with a highlight, not its markup
- **Given** a document containing `{==the earth is flat==}{>>citation needed<<}`
- **When** it is shown in the preview
- **Then** the words "the earth is flat" appear with a coloured highlight background, and neither the `{==…==}`/`{>>…<<}` delimiters nor the comment text appear in the rendered text

### 17.2 Suggested-edit markup renders without braces
- **Given** a document containing `{++inserted++}`, `{--deleted--}`, and `{~~old~>new~~}`
- **When** it is shown in the preview
- **Then** the visible text reads "inserted", "deleted", and "oldnew" respectively, with no CriticMarkup delimiters shown, each marked as the change it proposes (17.71)

### 17.3 A comment is reachable from a margin marker
- **Given** a rendered document with a highlighted claim that carries a comment
- **When** the user clicks the marker in the preview's right margin beside that line
- **Then** a popover opens showing the claim and its comment text
- **And** when the preview is wider than its pane and scrolled sideways, the marker stays at the pane's right edge and a click on it still opens it
- **And** a click on the highlighted claim itself opens no card: the marker is the way to the comment, so the highlighted text stays ordinary preview text to click and select

### 17.4 Several annotations on one line share one marker with a count
- **Given** a single visual line carrying two or more commented annotations
- **When** the preview is shown
- **Then** that line has exactly one margin marker displaying the count (e.g. "2"), and clicking it lists every annotation on the line, each with its own comment

### 17.5 A reader can annotate a selected claim, saved into the file
- **Given** the document is shown in the preview and the reader selects a claim
- **When** they choose Comment (in the Annotate pop-up, or Annotate elsewhere), type a comment, and Save
- **Then** the selected text becomes highlighted with a margin marker, and the underlying Markdown file gains `{==<claim>==}{>>comment<<}` around exactly the selected span (the buffer is marked unsaved until saved to disk)
- **And** the Annotate pop-up appears for the first selection made after a mouse-wheel scroll too, not only from the second one on, and a scroll that moves the text dismisses it

### 17.6 A selection spanning blocks becomes a point comment
- **Given** the reader's preview selection crosses a blank-line block boundary
- **When** they annotate it
- **Then** instead of a highlight, a point comment `{>>comment<<}` is inserted at the end of the selection, and its marker appears on that line

### 17.7 An existing comment can be edited in place
- **Given** an annotation's popover is open with Edit Note available
- **When** the user edits the comment text and saves
- **Then** the comment body in the file is replaced with the new text and nothing else in the document changes
- **And** the card stays open, showing the saved comment and every control it now offers, without being closed and reopened

### 17.8 An annotation can be removed
- **Given** an annotation's popover is open with Remove available
- **When** the user removes it
- **Then** a highlight+comment leaves the claim text in place but strips its CriticMarkup; a point comment is deleted entirely — and the marker disappears on re-render

### 17.9 Annotations persist across reload and reopen
- **Given** a file that was annotated and saved
- **When** the file is reloaded or reopened
- **Then** every annotation is shown again exactly as stored, because it lives in the file as CriticMarkup — no separate sidecar

### 17.10 Copying annotated text yields clean prose
- **Given** a rendered document containing annotations
- **When** the user selects across annotated text and copies
- **Then** the clipboard holds the clean Markdown prose (the highlighted words, not the `{==…==}{>>…<<}` markup)

### 17.11 Split-mode scroll sync stays aligned with annotations present
- **Given** a split view of an annotated document
- **When** the user scrolls either pane
- **Then** the other pane tracks to the corresponding position without drift introduced by the removed CriticMarkup (an un-annotated document syncs exactly as before)

### 17.12 Malformed or block-crossing CriticMarkup is shown literally, never lost
- **Given** a document with an unclosed CriticMarkup construct, or one whose close crosses a blank line (an empty line, or one holding only spaces, tabs or a block quote's `>` markers, in either line ending)
- **When** it is shown in the preview
- **Then** the text is rendered literally (delimiters visible) rather than being swallowed or treated as an annotation
- **And** annotating a selection that crosses such a line, from the editor or the preview, writes a comment at the selection's end rather than a highlight that would then show literally

### 17.13 Annotating over an existing annotation extends it, never nests
- **Given** a document with an existing highlight annotation
- **When** the reader selects text that overlaps that annotation (a part of it, or extending past it) and annotates it
- **Then** the existing highlight is replaced by a SINGLE highlight spanning the union of the old span and the selection, carrying the new comment — never a nested or overlapping pair of annotations, and the on-disk CriticMarkup stays well-formed

### 17.14 Several annotations can be created in one sitting
- **Given** the reader has just created one annotation in the preview (which live-refreshes the view)
- **When** they select different text and annotate again
- **Then** the second annotation is created normally — the Annotate pop-up appears on the new selection and the annotation is added, repeatably, without reopening or reloading the document
- **And** the second annotation's highlight lands over the SAME words in the immediate live (in-place) refresh as it does after a full reload — it must not drift by the byte length of the earlier annotation's stripped CriticMarkup delimiters. The live highlight range is measured in cleaned space (the typed `CleanedByteOffset`), so an earlier annotation's delimiters cannot shift it; measuring in original space would.

### 17.15 A comment marker signals that it is clickable
- **Given** the preview shows a comment marker in the right margin
- **When** the pointer hovers over that marker
- **Then** the cursor changes to a pointer (hand) — the same affordance a link shows — making it discoverable that the marker can be clicked

### 17.16 Changing or clearing the selection dismisses the annotate overlay
- **Given** the annotate overlay is showing for a selection — either its "Annotate" button or its open comment entry
- **When** the reader changes the selection to different text, or clears it (clicks elsewhere)
- **Then** the overlay (including an open comment entry the reader has not changed) is dismissed; if a new selection was made, a fresh overlay appears for it, and if the selection cleared, nothing remains
- **But** a comment entry holding a draft stays open (17.70)

### 17.17 The comment entry is wide enough for its hint and a real comment
- **Given** the reader opens the comment entry from the annotate overlay
- **When** the entry appears
- **Then** it is wide enough that the "Add a comment…" placeholder is fully visible (not truncated) and there is room to type a real comment beside the Save control

### 17.18 Annotating across inline formatting keeps the constructs whole
- **Given** a preview selection that spans inline formatting — inline code, bold/italic, a link, or one of the app's own tight constructs (`==highlight==`, `~~strikethrough~~`, `^sup^`, `~sub~`) — possibly across several wrapped lines
- **When** the reader annotates it
- **Then** the highlight covers the whole selection contiguously and every inline construct still renders intact (the `{==…==}` never splits a `` ` ``, `**`, `*`, `[]()`, `==`, `~~`, `^` or `~` delimiter: it wraps WHOLE each construct the selection runs out of, and each code span or tight construct it touches at all, while a selection lying wholly inside bold, italic or a link's text stays inside it), producing well-formed CriticMarkup
- **And** the amber wash covers **exactly the annotated claim** — no more — even where the rendered text is shorter than its source because the app stripped a construct's markers (`==mark==` → `mark`): annotating a plain word on such a line washes only that word, and annotating the construct washes only its content. This holds identically in body text and in a table cell (one shared mapper, not two)

### 17.19 A single plain word in a rich paragraph annotates only that word
- **Given** a preview paragraph that also holds soft-wrapped lines, inline code, and bold, and is followed by more content (a second paragraph or a code block)
- **When** the reader selects a single plain word inside it and annotates
- **Then** only that word is highlighted — the annotation never runs to the end of the paragraph or spills into the following block

### 17.20 Typing a comment keeps focus in the entry
- **Given** the reader has opened the comment entry from the annotate overlay and it holds keyboard focus
- **When** the reader types the comment, including the very first character
- **Then** every character lands in the entry and focus stays there — no menu (or other widget) steals focus mid-typing

### 17.21 Committing an annotation leaves the UI consistent
- **Given** the reader commits an annotation action from a popover button — Save a new comment, Save an edited comment, or Remove
- **When** the preview re-renders to reflect the change
- **Then** the marker/highlight updates cleanly, the widget tree stays consistent (no active-state corruption), and the app remains responsive for the next action

### 17.22 An annotation over inline code (or any span with its own background) stays visible
- **Given** the reader annotates a claim that is, or overlaps, inline `code` (which draws its own background) — or any styled span that fills its background
- **When** the highlight is applied and rendered
- **Then** the amber highlight remains clearly visible over that span (it is never painted over / hidden by the span's own background) and its margin marker appears

### 17.23 Annotate is a first-class command reachable from several surfaces, gated on a selection
- **Given** a document open in the editor or preview
- **When** the user consults the ways to annotate — the keyboard shortcut, the Edit menu's Annotate ▸ Comment item, the Comment button in the toolbar's Annotate section (17.80), and the right-click context menu's Annotate ▸ Comment item
- **Then** all four drive the one `win.annotate` command and are enabled exactly when the active pane has a non-empty selection (disabled otherwise), never diverging from one another
- **And** the Annotate submenu row, in the Edit menu and the context menu alike, is greyed exactly when its items are
- **And** with nothing selected the keyboard shortcut does nothing at all — in either pane, and with a table cell focused — rather than reaching the pane's own meaning for the same keystroke (selecting the whole document). The same holds for every shortcut the application binds whose command is unavailable

### 17.24 The editor pane can annotate its own selection into the source
- **Given** the editor pane (edit or split mode) with a span of source text selected
- **When** the user invokes Annotate, types a comment, and Saves
- **Then** an in-surface comment card appears at the selection, and on Save the selected span is wrapped as `{==…==}{>>comment<<}` (or a point comment for a blank-line-crossing selection) directly in the source buffer, marking it unsaved — the same normal Save path as any edit

### 17.25 The comment card is placed at the selection at any scroll offset
- **Given** a selection anywhere in a scrolled view (near the top, middle, or bottom of the viewport), in either pane
- **When** the comment card is raised
- **Then** it appears centered on the selection and adjacent to it (just above, or below when there is no room above) — never pinned to a corner or drifting away from the selection on repeated use
- **And** when the view is scrolled while the card is open, the card stays open and moves with the text it belongs to, re-placed by the same rule; scrolling does not close it
- **And** while that text is scrolled out of view the card is out of sight too — still open, its draft kept — and it returns with the text

### 17.26 Adding or removing an annotation does not disturb the reading position
- **Given** the preview is scrolled to a position partway through a document
- **When** an annotation is added or removed
- **Then** the highlight and margin marker update in place while the preview stays exactly where it was — the pane does not jump, scroll, or visibly repaint the whole document

### 17.27 Reloading after an unsaved annotation change reverts cleanly to the on-disk state
- **Given** a document (in any view mode, including split) whose annotations have been changed in memory — one added, edited, or removed — but not saved to disk
- **When** the user reloads the document from disk (the toolbar Reload button or File ▸ Reload)
- **Then** the document reloads cleanly and its highlights and margin markers revert to exactly the on-disk state — showing whatever annotations the saved file holds (which may be some, or none) and none of the discarded in-memory ones (a clean reload; not crashing is implied)

### 17.28 Annotating a table-cell selection creates CriticMarkup in the source
- **Given** a document open in preview (or split) containing a table with selectable cell text
- **When** the user selects text inside a table cell
- **Then** the Annotate create pop-up appears over the cell selection on its own AND the `win.annotate` command is enabled on every surface — full parity with a body-text selection (§17.5, §17.23) — even though a cell selection is a selection island that fires no buffer signal (it is tracked via the primary clipboard's `changed`, GTK4Rs/AP-28)
- **And when** the user invokes Annotate, types a comment, and Saves
- **Then** the selected cell text is wrapped as `{==…==}{>>comment<<}` in the source (inline constructs kept whole as in 17.18), the title shows unsaved, and the cell re-renders with an amber highlight over the claim **immediately, without any view-mode switch**, in every view mode (preview / edit / split) — the same undoable source splice as a body annotation. (The in-place tag refresh cannot repaint a cell highlight, which is Pango markup on the cell `GtkLabel` rather than a buffer tag, so a cell annotation forces a full re-render; a body annotation still refreshes in place.)

### 17.29 A cell annotation is undoable from preview-only and survives save→reload
- **Given** a cell annotation just created from preview-only mode
- **When** the user undoes (Ctrl+Z), then redoes, then saves and reloads
- **Then** Undo removes the CriticMarkup and the cell highlight; Redo restores both; after Save→Reload the annotation reappears from the file exactly as stored

### 17.30 A cell annotation's margin marker sits beside the correct row
- **Given** a multi-row table with an annotated claim in a row that is not the top row
- **When** the preview shows the table (preview-only or split)
- **Then** the right-margin comment-marker chip is vertically aligned with the annotated cell's row — not pinned to the table's top edge (cell-marker pairing)

### 17.31 A cell marker opens its comment popover, and the create overlay dismisses with the cell selection
- **Given** a table containing an annotated cell (a margin marker chip) and, optionally, a live cell-text selection showing the Annotate create pop-up
- **When** the user clicks the cell's margin marker chip
- **Then** that marker's comment popover opens (claim + comment + Edit Note/Remove) — never the create card — and any showing create pop-up is dismissed rather than left stacked over the same table
- **And when** the user clears the cell selection (clicks an empty area of the preview, which does not itself clear a `GtkLabel`'s sticky selection)
- **Then** the create pop-up dismisses and the cell selection clears — the overlay accounts for cell-selection state (driven off the primary-clipboard `changed`), not only buffer-selection changes which never fire for a cell selection

### 17.32 A cell annotation's margin marker renders immediately and stably
- **Given** a table taller than the viewport with an annotation in a lower cell row, in preview-only or split
- **When** the document loads, and when the view is scrolled (wheel / keyboard / scrollbar) or clicked — with no mouse motion afterward
- **Then** the marker chip is drawn beside its cell row from the first paint (no mouse-move required), stays drawn and tracks the row across the scroll, and does not flicker on click
- **Because** the cell's scroll-invariant buffer-Y is measured once (when the anchored cell is allocated) and cached on the marker, not re-read from live geometry every snapshot — a per-frame read returns `None` mid-scroll and dropped the chip until a motion event re-snapshotted (Document Rendering CAM row 1: immediate + stable; GTK4Rs/AP-22 / GTK4Rs/AP-91)

### 17.33 An editor-pane annotation never splits an inline construct
- **Given** the editor pane with a selection that starts or ends *inside* an inline construct — e.g. `bol` within `**bold**`, part of a `` `code span` ``, the text of a `[link](url)`, **or any of the tight constructs this app tokenises itself: `==highlight==`, `~~strikethrough~~`, `^superscript^`, `~subscript~`**
- **When** the user invokes Annotate, types a comment, and Saves
- **Then** the CriticMarkup never lands between a delimiter and its partner — for **every** construct kind, whichever parser owns it: a selection running out of a construct wraps the WHOLE construct (`{==**bold** b==}{>>…<<}`); a code span or tight construct is wrapped whole on any touch, since code is read verbatim and a tight construct's delimiters collide with CriticMarkup's (`{===mark==…==}`, never inside the `==` pair); and a selection lying wholly inside bold, italic or a link's text stays inside it (`**{==bol==}{>>…<<}d**`), since it splits nothing there; a selection touching no construct stays character-precise (prose where `==`/`^`/`~` are literal, like `a == b` or `2^10`, is never widened), one already covering a construct exactly is not widened, and a selection running from inside one construct into another swallows both
- **Because** the editor buffer is raw source with no source map to balance against, so the raw byte span is balanced by `sourcemap::balance_source_span` — the editor-side sibling of the preview's `wrap_span` — before wrapping; the preview path already balanced via `wrap_span`. The balanced span is also what the blank-line/point-comment test runs on, since widening can cross a block boundary

---

### 17.34 Marker navigation lands on its target, and never fails silently
- **Given** a document whose next annotation is below the fold
- **When** the reader activates `win.next-annotation` (or clicks a marker chip)
- **Then** the document scrolls to that annotation and its comment popover opens — **and** the document is left scrolled to it even in the degenerate case where the popover cannot open. The give-up is visible, never a silent no-op: a reader who pressed a key must see that something happened

### 17.35 An expired navigation does not throw a late popover
- **Given** a marker navigation whose wall-clock budget has already elapsed
- **When** the target's chip is painted anyway
- **Then** no popover opens — an expired navigation must not surprise the reader with a popover pointed at a rect they have since scrolled away from

### 17.36 A deferred validation scroll cannot undo a completed navigation
- **Given** a marker popover that has just opened after a scroll
- **When** a deferred validation scroll re-targets the vadjustment
- **Then** the view holds the **post-scroll** position (the annotation), never the pre-scroll one. There is one animation slot per `GtkAdjustment` and `set_value` beats an in-flight animation, so a guard saving the wrong value silently reverts the navigation while every other assertion still passes

### 17.37 Every bounded wait in the navigation path is wall-clock, not frame-counted
- **Given** any bounded wait in the annotation navigation path
- **Then** its bound is a wall-clock duration, never a frame count — the behaviour must not depend on the display's refresh rate, which the app does not control

### 17.38 A selection keystroke in the comment card never eats the typed comment
- **Given** the annotation comment card is open with text typed into it (either surface)
- **When** the reader presses any selection keystroke (Ctrl+A, Shift+Home, Shift+End, Shift+Arrow)
- **Then** the card stays open, the typed comment survives, and the selection applies to the **card's entry** — not to the document

### 17.39 The card dismisses on a genuinely different selection, and on Escape
- **Given** the comment card is open
- **When** the reader selects different, non-empty text in the document
- **Then** the card dismisses — the anchor it was raised over is superseded — unless it holds a draft (17.70)
- **And When** the reader presses Escape instead
- **Then** the card dismisses and focus returns to the pane
- **And When** the reader commits the comment instead, with Enter or Save
- **Then** the card dismisses and focus returns to the pane the annotation was started from, as Escape does — never to a control elsewhere in the window, so the reader's next Enter cannot close the tab
- **But** a selection that merely becomes *empty* never dismisses it: that is the app's own clipboard bookkeeping, not the reader choosing something else

### 17.40 Both annotation cards show what they are about to destroy
- **Given** a document containing `the earth is {==flat==}{>>citation needed<<}`, with `flat` selected in **either** pane
- **When** the Annotate card is raised
- **Then** the comment entry is pre-filled with `citation needed`, the caret rests at the **end** with nothing selected, and typing **appends** rather than replaces
- **And** this holds identically on the editor and preview surfaces — the symmetry is the point; each pane resolves the selection differently but the reader must not be able to tell

### 17.41 Committing a merge unedited destroys nothing
- **Given** a selection spanning `{==alpha==}{>>note A<<} middle {==omega==}{>>note B<<}`
- **When** the Annotate card is raised
- **Then** the entry shows `note A | note B` — every intersecting comment, ` | `-joined, in source order
- **And When** it is committed without editing
- **Then** the single merged annotation carries `note A | note B`: both comments survive, and the joined text re-extracts as ONE comment with the ` | ` intact
- **And** this holds for every comment the merge would replace, a standalone comment lying inside the merged span included (e.g. `{==x==}{>>c<<} {>>p<<} more`, selected from `x` to the end, shows and keeps `c | p`)

### 17.42 A card that merges nothing offers nothing
- **Given** a selection over unannotated text, or one that crosses a blank line, or whose merge would cross one or swallow a suggested edit (each becomes a point comment)
- **When** the Annotate card is raised
- **Then** the comment entry is empty — the pre-population never invents a comment where none is at risk

### 17.43 Enter commits on every annotation comment field
- **Given** any annotation comment field — the editor Create card, the preview Create card, or the marker-chip Edit Note popover
- **When** the reader presses Enter
- **Then** the comment is committed, identically to clicking Save. All three surfaces route through one shared field so the two commit paths cannot diverge — a test that only clicks Save passes while Enter is inert

### 17.44 A multi-block annotation over an existing annotation lands cleanly, never silently
- **Given** a document `First para.\n\nThe earth is {==flat==}{>>cite<<} today.` with a preview (or editor) selection that spans **more than one block** AND whose end falls **part-way through** the existing `{==flat==}` highlight
- **When** the reader commits a comment
- **Then** a cross-block selection resolves to a point comment (D5), and its anchor is snapped **outside** the overlapped construct: the new `{>>…<<}` attaches immediately after the whole `{==flat==}{>>cite<<}`, as its own standalone comment
- **And** the source now extracts as **two** distinct, well-formed annotations — the existing highlight+comment intact, plus the new point comment — so the commit is never a silent no-op and never corrupts the construct (splicing at the raw D5 anchor would nest `{>>…<<}` inside `{==…==}`, and the scanner would swallow the comment into the claim text)
- **And** the cross-block path deliberately does **not** extend or pre-populate from the overlapped annotation (that is the intra-block highlight path's contract only — §17.13, §17.42)

### 17.45 An annotation card acts on its own annotation after the document moves
- **Given** an open annotation card for `{==beta==}{>>note<<}` in `alpha {==beta==}{>>note<<} gamma`
- **And given** the document then changes underneath it — the reader types earlier in the document, an undo lands, or the split-mode live re-render re-scans the source — so every byte offset the card captured when it was built now addresses different text
- **When** the reader clicks **Remove** (or commits an **Edit Note**) on that still-open card
- **Then** the mutation applies to **its own** annotation at its current position, leaving every other character of the document untouched — because the card re-locates its construct by the text it captured, never by the offsets alone
- **And** where the document contains several identical annotations, the one nearest the card's original position is chosen, so a shifted document resolves to the same annotation rather than a different copy of it

### 17.46 An annotation card whose annotation is gone does nothing at all
- **Given** an open annotation card whose construct has since been deleted from the document — by hand, by an undo, or by a reload
- **When** the reader clicks **Remove** or commits an **Edit Note**
- **Then** the document is left **exactly** as it was: no text is removed, no markup is spliced, and the application does not terminate
- **And** this holds when the document is now *shorter* than the offsets the card captured, which is the case that previously aborted the process rather than failing (a panic in a GTK signal handler takes unsaved work with it)

### 17.47 An open annotation card follows the document it annotates
- **Given** an open annotation card pointing at its margin chip
- **When** the reader scrolls the preview while it is open
- **Then** the card moves with its chip, staying beside the line it is about — it never stays where it was and ends up pointing at unrelated text
- **And** the same holds when the document is rendered again under the card without any scrolling (the file changing on disk, the side-by-side view following an edit, a fold): the card stays open, keeps any comment being edited in it, and moves beside its own annotation's chip, even when another annotation now comes before it

### 17.48 An annotation card released by the viewport comes back with its chip
- **Given** an open annotation card
- **When** the reader scrolls until its chip leaves the viewport
- **Then** the card disappears rather than sitting pinned over unrelated text
- **And when** the reader scrolls back so the chip is visible again, the same card reappears beside it, still showing the same annotation — scrolling past an annotation and back is not a dismissal

### 17.48a An annotation card whose chip is on no monitor stays hidden
- **Given** a window wider than its screen, or partly off it, with an annotation chip in the part beyond every monitor's edge
- **When** that annotation's card is opened (by Next/Previous Annotation or the annotations list, since the chip itself cannot be clicked there)
- **Then** the card is not shown and no GTK assertion is logged, rather than appearing with nothing to anchor it
- **And** the card is still open, not dismissed — the same state 17.48 leaves a card whose chip scrolled off the viewport
- **And** a chip on the screen is unaffected: its card opens beside it exactly as before

### 17.49 Clicking outside an annotation card dismisses it
- **Given** an open annotation card
- **When** the reader clicks anywhere outside it — on the document, the toolbar, the editor pane, or the sidebar
- **Then** the card dismisses, and the click still reaches whatever it was aimed at
- **And** clicking the card's own Edit Note, Edit Suggestion, Remove, Save or Cancel controls activates that control instead, never dismissing the card out from under the click
- **And** clicking a margin chip while a card is open leaves the reader with the card for that chip, rather than dismissing and losing an in-progress edit
- **But** a card whose Edit Note holds a changed comment stays open (17.70)

### 17.50 Activating another annotation moves the card to it
- **Given** an open annotation card, and a second annotation elsewhere in the document
- **When** the reader activates that second annotation — from the annotations viewer, or with the next-annotation command — so the preview scrolls to it
- **Then** the card shows the second annotation **beside its own chip**, at the position the document ended up at, never at the place the first chip occupied or where the second chip sat before the scroll

### 17.51 An annotation card whose annotation vanishes stops pointing at anything
- **Given** an open annotation card
- **When** the annotation it is showing disappears from the document — removed, undone, or dropped by a reload
- **Then** the card goes away rather than re-anchoring itself to whatever annotation now occupies that place in the document

### 17.52 An annotation card can be closed from its own corner
- **Given** an open annotation card
- **When** the reader clicks the **×** in its top-right corner
- **Then** the card closes, exactly as Escape or a click outside it would
- **And** opening a card still puts the keyboard on its first action (Edit Note; on a suggested edit, Edit Suggestion, or Accept edit for a deletion), never on the × — so a reader who opens a card and presses Space acts on the annotation rather than dismissing it

### 17.53 Cancel abandons the edit, not the annotation
- **Given** an annotation card whose Edit Note has been activated, with the comment part-rewritten
- **When** the reader clicks **Cancel**
- **Then** the card returns to its read state — claim, stored comment, Edit Note and Remove — and stays open on the same annotation; the reader does not lose their place over an edit they backed out of
- **And** the document is unchanged, and pressing Edit Note again offers the **stored** comment, not the abandoned draft

### 17.54 The annotation walk advances, and it goes back
- **Given** a document holding several comment-bearing annotations
- **When** the reader invokes **Next Annotation** repeatedly (its shortcut, or Edit ▸ Next Annotation)
- **Then** each invocation moves on to the next annotation in document order and opens its comment — never re-opening the one already showing — wrapping from the last back to the first
- **And when** they invoke **Previous Annotation** (its shortcut, or Edit ▸ Previous Annotation)
- **Then** the walk goes the other way, wrapping from the first back to the last, so overshooting an annotation costs one keypress rather than a lap of the whole document
- **And** the walk is measured from where the reader *is*: clicking or navigating into the document between presses resumes the walk from there, rather than from wherever it last was
- **And** both are ordinary commands — one action each, an Edit-menu item each, and both listed in the Keyboard Shortcuts help window

### 17.55 The walk reaches annotations in every view mode
- **Given** a document with annotations, in preview, split, or pure-edit mode
- **When** the reader walks to an annotation
- **Then** preview and split scroll to it and open its comment card (split additionally placing the editor caret on it), and pure-edit moves the editor caret to the annotation's source position — each mode presenting it exactly as it presents an activated annotations-viewer row, because there is one navigator and not one per surface
- **And** in pure edit the caret lands on the right character past multi-byte text (as §20.14 requires of the viewer)
- **And** in a document with no annotations at all, Next Annotation and Previous Annotation are both disabled (greyed out in the Edit menu, their shortcuts inert), and they become enabled as soon as the document gains one — whether by annotating, editing the source, undo/redo, reload, or switching to a tab that has one

### 17.56 A comment is typed into a wrapping field, and stays one line
- **Given** any annotation comment field — the editor Create card, the preview Create card, or the card's Edit Note or Edit Suggestion
- **When** the reader types a comment longer than the field is wide
- **Then** the text wraps onto the next row and the caret stays in view; the field is a fixed few rows tall and scrolls beyond that, so it never grows the card while the reader types
- **And** Enter commits (17.43) and never inserts a line break, except while an input method is composing, where Enter confirms the composition as usual
- **And** a line break that arrives by paste is committed as a single space, because the comment is stored inline in the document and a line break there would end a table row or split a list item
- **And** the Create cards show their "Add a comment…" hint (17.17) over the empty field only
- **And** the field takes the desktop's colours, light or dark, so its hint and the typed text are both legible on either
- **And** Select All and Undo/Redo act on the field while it has focus, never on the document — including when the document has undo history of its own, where an Undo that reached the document would revert the reader's last edit, possibly a whole annotation

### 17.57 Edit Note replaces the comment in place
- **Given** an open annotation card showing a comment
- **When** the reader clicks **Edit Note**
- **Then** the comment text is replaced, in the same place, by the comment field pre-filled with it, with Save and Cancel beneath; the comment is never shown twice, as fixed text and as a field below it
- **And** the caret rests at the end of the comment with nothing selected
- **And** the card does not change size or close as the page switches, however long the comment
- **And** the field shows the comment from its start on every opening; a comment longer than the field opens scrolled to the caret

### 17.58 A new comment can be abandoned with the pointer, not only with Escape
- **Given** the comment entry opened to add a new annotation, from either the preview or the editor
- **When** the reader clicks the **×** beside its Save button
- **Then** the entry closes, nothing is written to the document, and the focus returns to the pane the annotation was started from — exactly as Escape does
- **And** the × is never in the Tab order, so clicking it cannot move the focus off the field first

### 17.59 Annotating never changes what the file means to other tools
- **Given** a document holding a block that other Markdown tools read verbatim — front matter (2.27), a fenced or indented code block, or an HTML block such as an authored `<details>`
- **When** the reader annotates a selection that falls inside it or ends on it, from the preview or the editor
- **Then** the block is left byte-for-byte as it was, and the comment is kept on a line of its own just after the block, inside whatever quote or list holds it; its marker appears in the preview beside the block, not beside the text above it, and the page otherwise renders as before
- **And** nothing in the file is replaced: the comment is only ever inserted, never written over a blank line or the end of a block, and removing it returns the file to what it was
- **And** a highlight that touches math (`$…$`, `$$…$$`) covers the whole formula rather than splitting it
- **And** a new annotation never starts or ends inside another mark's delimiters, inside a comment, or part-way through a suggested edit (`{++…++}`, `{--…--}`, `{~~…~>…~~}`): an end that falls inside a mark moves out of it — back to the mark's start when the selection took none of its text, forward to its end when it took some — so no delimiter is ever split and the mark keeps every byte. A selection reaching into an existing highlight's own text extends that highlight (17.18's merge). One that would then enclose a whole suggested edit or point comment is written as a comment at its end, since a highlight around a mark would show the mark as literal text
- **And** a selection lying wholly inside an existing comment — from the editor, where comment text is visible — is refused: no card opens, nothing is written, and the status bar says a comment's text can't be annotated
- **And** a selection that would merge with an existing highlight across a blank line is written as a comment at its end, and merges nothing
- **And** annotations everywhere else — headings, lists, quotes, footnotes, inline formatting — are unchanged
- **Rationale** Scribobulate strips annotations before it reads the Markdown, so none of this shows in its own preview; every other tool — GitHub, a static-site generator, another editor — reads the markup as text. Inside a paragraph that is harmless. Ahead of an opening fence, after a closing one, inside front matter or directly after an HTML block it changes the document's structure: the code becomes a paragraph and the rest of the file becomes code, or the metadata becomes text

### 17.60 A long annotation keeps its controls on the card
- **Given** an annotation whose annotated text or comment is too long to fit in its pane — or several such annotations on one line, which share one card — in a window of any height
- **When** its card opens
- **Then** the whole card is inside its pane, and each annotation's Edit Note / Remove (or Save / Cancel while editing) sits directly under its own text, visible and clickable without scrolling past that text
- **And** the long text scrolls inside the card rather than growing it; where several annotations share the card and still do not fit, their rows scroll together so every one stays reachable — the card never runs past the pane's edge and never closes itself because of its size
- **And** a short annotation's card fits its content: no blank band sits between the text and its Edit Note / Remove or below them, and an annotation with no note shows no empty note line

### 17.61 CriticMarkup written as code shows as code
- **Given** a document that writes CriticMarkup inside code — inline code such as `` `{>>…<<}` `` or "between the `` `{>>` `` and `` `<<}` `` markers", or a fenced or indented code block showing a sample annotation
- **When** it is shown in the preview
- **Then** the code reads exactly as written, with no margin marker and no annotation in the annotations list
- **And** a real annotation on the same line, one wrapping a whole code span, or a comment on its own line after a code block (17.59), still renders and lists as an annotation
- **And** a backtick inside a comment's text belongs to that comment and is never code: the comment ends at its own `<<}`, the prose after it stays prose, and removing it removes only the annotation, however many comments in the paragraph hold one

### 17.62 Every card stays with its window
- **Given** any card is showing — the Annotate pop-up over a preview selection, the editor's formatting bar, or an annotation's comment card
- **When** the window is minimized, moved to another virtual desktop or activity, or covered by another application's window
- **Then** no part of the card is left on screen outside its window: it goes, and comes back, with the window, and another application's window covers it as it covers the window

### 17.63 One selection per document
- **Given** text is selected in a table cell or in body text, with its Annotate pop-up showing
- **When** the reader clicks anywhere else in the document — another cell, a header cell, the same cell, body text, or empty page space
- **Then** the old highlight and its Annotate pop-up go away, exactly as a click elsewhere in body text clears a body selection
- **And** when the click lands outside the old cell, no text cursor is left blinking in it

### 17.64 Every card points at what it is about
- **Given** any card is showing — the Annotate pop-up over a preview selection, the editor's formatting bar, or an annotation's comment card
- **Then** a small pointer on the card's edge points at what it is about: at the middle of the selection for the Annotate pop-up and the formatting bar, at the margin chip for a comment card
- **And** when the card has no room on its usual side and opens on the other, the pointer moves to the edge that now faces the selection or chip
- **And** the pointer stays on the straight part of the edge, clear of the rounded corners, however close to the pane's edge the selection is
- **And** a card that is wider than its pane and wraps onto a second row holds every row inside it, with the pointer still on its edge

### 17.65 The cards over the preview are one colour
- **Given** a reading theme that colours the page (Pixel Quest, Sepia, …)
- **When** the reader selects preview text and the Annotate pop-up shows, then clicks Comment and the comment entry opens
- **Then** both cards are the same colour, the desktop's, as are the formatting bar and a comment card: the reading theme colours the document, not the cards floating over it (18.7)

### 17.66 The wheel over an annotation's text reaches the card's list
- **Given** a comment card whose rows overflow it, so the rows scroll, and the pointer over one row's annotated text or comment
- **When** the reader turns the mouse wheel, or scrolls with a touchpad
- **Then** text that can still scroll the way the wheel turns scrolls, and text at that end — or short enough to have nothing to scroll — moves the list of rows instead, by the same step the list takes with the pointer between rows
- **And** turning back scrolls that text again before the list; a touchpad gesture that has started moving the list keeps moving it until the gesture ends, even as another row's text slides under the pointer
- **And** where the toolkit already hands the wheel from inner text to the list itself (GTK 4.20.1 and later, so the macOS and Windows builds), its own behaviour is what the reader gets

### 17.67 A highlight with no comment is an annotation with an empty comment
- **Given** a document containing a bare `{==the sky is green==}` — CriticMarkup's highlight on its own, with no `{>>…<<}` after it — beside a highlight that carries a comment
- **When** it is shown in the preview
- **Then** the words appear with the same coloured highlight as 17.1 and the `{==…==}` delimiters do not, exactly as for a commented claim
- **And** the bare highlight has a margin marker like a commented one, and its card shows the claim and no comment text
- **And** the annotations viewer lists it as a row with the claim and an empty comment, beside the commented annotations (20.2), and activating the row opens that card (20.4)
- **And** Edit on that card, typing a comment and saving, writes `{>>comment<<}` straight after the `==}` and nothing else — the highlight is then an ordinary commented one; Remove strips the delimiters and keeps the words (17.8)
- **And** the export (25.13) draws the claim highlighted and lists it in the annotations summary by its claim alone, with no comment aside, no margin note and no empty paragraph

### 17.68 A comment above a paragraph has its marker beside that paragraph
- **Given** a comment written on a line of its own, after a blank line and directly above the paragraph it introduces (`First.` blank line `{>>about the next<<}` newline `Second.`)
- **When** the document is shown in the preview
- **Then** the comment's margin marker sits beside the first line of `Second.`, not beside `First.`
- **And** a comment the app wrote after a block (17.59) keeps its marker beside that block, as does one followed by a blank line, one in the middle of a paragraph, and one with text on its own line (`{>>c<<}Second.`), whose marker was already beside that text

### 17.69 A card and a row quote a claim as the page shows it
- **Given** a highlighted claim containing Markdown — `{==**bold** and [a link](https://example.com) and `code`==}{>>note<<}`, or `==marked==`, `^sup^`, `~sub~` or `~~struck~~` text
- **When** its margin card is opened, its row is read in the annotations viewer, or it is exported
- **Then** each quotes `bold and a link and code` — the words the reader sees, with no asterisks, brackets, URL, backticks or tight-construct delimiters — and all three quote it identically
- **And** the viewer's filter (20.24) matches and highlights within that same text

### 17.70 A changed comment closes only when the reader says so
- **Given** an annotation card with its comment field open — a new annotation from the preview or the editor, or an Edit Note or Edit Suggestion on an existing one — and the reader has changed the text from what the card opened with (empty for a new one, the stored comment for an Edit)
- **When** focus moves elsewhere, the reader clicks outside the card, or selects different text in the document
- **Then** the card stays open with the changed text, and closes only on Escape while the card has focus, the corner ×, Cancel, or a commit with Enter or Save (a committed Edit Note or Edit Suggestion then shows what was saved, 17.7)
- **And** a card whose text is unchanged closes on those events as before (17.16, 17.39, 17.49)

### 17.71 A suggested edit is an annotation with a margin marker
- **Given** a document containing a suggested edit — a replacement `{~~old~>new~~}` (either side possibly empty), an addition `{++text++}` or a deletion `{--text--}` — with or without a note `{>>note<<}` right after it
- **When** it is shown in the preview
- **Then** the page reads as the change it proposes: an addition's text in the theme's addition colours; a deletion's text struck through in the theme's deletion colours; a replacement's old text struck through in the deletion colours, then its new text in the addition colours — none of them under the annotation highlight's wash — and its line carries a margin marker that counts it like any other annotation (17.4)
- **And** the same holds inside a table cell

### 17.72 A suggested edit's card shows the change and offers to accept it
- **Given** the margin card of a suggested edit is open
- **When** the reader reads it
- **Then** it spells the change out — a replacement as "Replace:" with the old text in quotes and struck through, then "With:" with the new text in quotes and in italics; an addition as "Added:" with its text in quotes and in italics; a deletion as "Removed:" with its text in quotes and struck through — followed by the note if there is one; it offers Accept edit and Reject edit (never "Remove", which reads as removing the text) — and Edit Suggestion for an addition or a replacement (17.78) — on one row, with Edit Note, which writes or edits the note like any comment (17.7, 17.67), on the row beneath
- **And** however long the replaced text is, "With:" and the new text stay in view without scrolling the card

### 17.73 Accepting a suggested edit applies it
- **Given** a suggested edit's card is open
- **When** the reader chooses Accept edit
- **Then** the whole construct, with its note, is replaced in the file by what the edit leaves — a replacement's new text, an addition's text, nothing for a deletion — so the annotation and its marker are gone and the page reads the result in the ordinary text colour; nothing else in the document changes, and Undo restores the construct

### 17.74 Rejecting a suggested edit discards it
- **Given** a suggested edit's card is open
- **When** the reader chooses Reject edit
- **Then** the whole construct, with its note, is replaced in the file by what was there before it — a replacement's old text, nothing for an addition, a deletion's text — so the annotation and its marker are gone and the page reads the result in the ordinary text colour; nothing else in the document changes, and Undo restores the construct

### 17.75 An annotation with a comment offers Add Follow-up
- **Given** an annotation card is open
- **When** the reader reads an annotation in it
- **Then** each annotation that carries a comment — a highlight with one, a point comment, a suggested edit with a note — offers Add Follow-up; a bare highlight or a suggested edit with no note does not, since Edit Note writes its first comment
- **And** once Edit Note saves that first comment, the card left open (17.7) offers Add Follow-up without being reopened

### 17.76 Add Follow-up writes a point comment straight after the annotation it answers
- **Given** an annotation card offering Add Follow-up
- **When** the reader chooses it, types a follow-up and saves
- **Then** the card turns into a new-comment form quoting the comment being answered; on Save the file gains the follow-up as a point comment directly after that annotation and its comment (after an earlier follow-up only when that is the one being answered), the margin marker counts one more, and the card comes back listing the follow-up directly beneath the annotation it answers; one Undo removes it
- **And** Cancel, or a Save with nothing typed, writes nothing and brings the card back as it was; Escape or the corner × closes the card and writes nothing; a typed follow-up keeps the card up against an outside click, as any typed comment does (17.70)

### 17.77 Copying a suggested edit copies it as accepted
- **Given** a selection on the page that covers suggested edits, or a whole-document copy
- **When** the reader copies it
- **Then** the clipboard holds the text as it would read once every covered edit were accepted: added and new text in, deleted and old text out

### 17.78 Edit Suggestion rewrites what a suggested edit adds
- **Given** the card of a suggested addition `{++text++}` or replacement `{~~old~>new~~}` is open
- **When** the reader chooses Edit Suggestion
- **Then** the added text becomes a field in the card's place holding it as written in the file — formatting marks included — and selected whole, so typing replaces it, with Save and Cancel beneath; on Save the file's added text (`text`, or `new`) is replaced by what was typed and nothing else changes — the old side, the note and the rest of the document are untouched — the page shows the new text, and the card stays open on the edited suggestion; one Undo restores it
- **And** what was typed is never altered to fit: text holding the construct's own closer (`++}` for an addition, `~~}` for a replacement), which CriticMarkup has no way to escape, is refused — Save writes nothing, the card stays open on the field with the text exactly as typed, and a message under it says the closer would end the suggestion early, until the reader changes the text or cancels; the message wraps within the card's width, which does not change
- **And** a line break is written as a space, as in every comment field (17.56); a replacement saved empty proposes nothing (`{~~old~>~~}`), while an addition saved empty writes nothing
- **And** Cancel writes nothing and brings the card back as it was; a deletion and a highlight offer no Edit Suggestion

### 17.79 A selection can become a suggested addition, replacement or deletion
- **Given** a selection in the preview or the editor
- **When** the reader looks at the pop-up over a preview selection, or at Annotate in the Edit menu or the right-click menu
- **Then** the pop-up is titled "Annotate" and offers Comment, Add, Replace and Delete, each with its toolbar icon (17.80) beside its name; each item's shortcut is shown beside it in both menus; the Edit menu's and the right-click menu's Annotate is a submenu of the same four, each enabled exactly when Comment is (17.23)
- **And when** the reader chooses Delete, the selection is wrapped `{--selection--}` at once, with no card; when they choose Replace, a card opens holding the selection as written in the file, selected whole so typing replaces it, and on Save it becomes `{~~selection~>typed~~}`; when they choose Add, an empty card opens, and on Save `{++typed++}` is written straight after the selection — each a suggested edit as in 17.71, with Undo removing it in one step
- **And** a selection keeps every inline construct whole exactly as a highlight does (17.18): one running out of bold, italic or a link, or touching a code span, takes all of it, while one lying wholly inside bold, italic or a link's text stays inside it — an addition lands straight after the selected words, within the bold run, and a replacement or deletion covers only them; typed text holding the new suggestion's own closer (`++}` for an addition, `~~}` for a replacement) is refused exactly as Edit Suggestion refuses it (17.78) — Save writes nothing, the card stays open with the text as typed, and a message under the field, wrapped within the card's width, says the closer would end the suggestion early — while a line break is written as a space (17.56); an addition with nothing typed writes nothing
- **But** a selection across blocks, into a code block, front matter, an HTML block or math, or touching an existing annotation, writes nothing, and the status bar says a suggested edit cannot go there — CriticMarkup does not nest

### 17.80 The toolbar has an Annotate section
- **Given** View ▸ Toolbar ▸ Annotate ticked (it starts unticked, 9.22)
- **When** the reader looks at the toolbar
- **Then** an Annotate section between Format and View holds four icon buttons, named in their tooltips **Comment, Add, Replace, Delete**, each with its shortcut (17.79) — the same four commands, in the same order, as Edit ▸ Annotate (17.79); it is the only toolbar section with Comment, the Format section has none (the editor's formatting pop-up keeps its own Comment button, with the same icon)
- **And** the icons are the app's own: Comment is the Annotations viewer's speech bubble holding a plus, and Add, Replace and Delete are lines of text with a plus, two opposed arrows and a cross in the corner; each draws in the theme's foreground colour on a light and a dark desktop alike
- **And** each button is greyed exactly when its menu item is, and a click acts on the selection the reader made, as the menu item does: clicking does not take focus from the pane, so the selection survives the click

### 17.81 The Annotate pop-up opens only for a selection the reader makes
- **Given** Preview, with the find bar open on a query that matches
- **When** Find, Enter or Find Next moves to a match in the preview
- **Then** the Annotate pop-up does not open over the match, and one already open over the reader's selection stays, as the selection does (11.24)
- **And** a pop-up the reader closed stays closed when opening the find bar, or a step that opens a closed section, puts their selection back
- **And** a selection the reader then makes still raises the pop-up as in 17.79

### 17.82 A pop-up over the document is not drawn under an open menu
- **Given** a pop-up up over the document — the Annotate pop-up over a preview selection (17.79), the editor's formatting pop-up, or a comment card being written
- **When** the reader opens a menu of the same window: the right-click menu, or a menu of the menu bar
- **Then** the pop-up is not drawn while the menu is open, so no part of it shows behind or beside the menu
- **And** when the menu closes, the pop-up is drawn again exactly as it was — its selection, its typed text and its place unchanged — unless the menu's command itself closed it; a comment card whose text scrolled out of view meanwhile stays concealed (17.25)
- **And** a menu opened from inside the pop-up (the formatting pop-up's heading menu) leaves it drawn

### 17.83 Escape dismisses the Annotate pop-up in the preview
- **Given** the Annotate pop-up open over a selection in the preview, in prose or in a table cell
- **When** the reader presses Escape with the keyboard in the document or on the pop-up
- **Then** the pop-up closes, the selection stays, and the keyboard is in the document
- **And** that press does nothing else: an open find bar stays until the next one

## 18. Preview reading themes

The preview pane's purpose is reading. A *reading theme* restyles everything the
preview draws — colour, typography, and decoration spacing — from data, leaving the
rest of the app on the desktop GTK theme. `System` reproduces the desktop-derived
appearance that predates the feature; `Sepia` is the book-like reading theme.

### 18.1 A reading theme can be chosen
- **Given** the app as installed with its shipped themes
- **When** the user opens the theme chooser (menu or toolbar)
- **Then** at least "System" and "Sepia" are offered, with the active one indicated — and both surfaces always show the same choice
- **And** a theme's **name and picker symbol are its own**: a theme that states no symbol is offered by name alone on *both* surfaces, never wearing the base theme's glyph on one of them
- **And** the toolbar button shows the active theme as its menu item does, picker symbol and name; a name too long for the button is shortened without losing the symbol
- **And** on Windows the picker symbol is drawn without variation selectors, and a theme's `symbol_windows` replaces its `symbol` there (System shows `💻`, Pixel Quest `🎮`); on Linux and macOS every theme shows its `symbol` exactly as written

### 18.2 System renders exactly as it did before themes existed
- **Given** a fresh profile where no theme has ever been chosen
- **When** a document is displayed
- **Then** page, body text, headings, links, code, blockquote bar and highlights are identical to the pre-theming rendering — System is the regression bar, not a new look

### 18.3 Selecting a theme re-styles the preview live
- **Given** an open document rendered under System
- **When** the user selects Sepia
- **Then** the preview repaints book-like — an off-white yellowish page, a serif body face, and body text in black or a soft brown — in the same window, without re-reading the file from disk and without losing the reading position
- **And given** the window has other tabs open, including one the user has never activated
- **When** the user switches to any of them afterwards
- **Then** that tab shows the newly selected theme in full — page, ink and typeface together — never the new page under the previous theme's ink, and without needing a second theme change to correct it

### 18.4 The theme reaches everything the preview draws
- **Given** a document containing a blockquote, inline code, a fenced code block, a link, a table, an image, a horizontal rule, and an annotation
- **When** it is rendered under Sepia
- **Then** no element is left on desktop-theme colours — no white slab, blue bar, or grey island on the sepia page

### 18.5 Highlights stay visible under every theme
- **Given** a document with an annotation highlight and find matches
- **When** it is rendered under each installed theme
- **Then** both remain clearly visible against that theme's page — no near-invisible pale wash on a cream page
- **And** the text of every find match is readable on its highlight, whatever colour that text has elsewhere, on a light and a dark desktop alike; a match in a selection stays visible and readable too
- **And** a find match stands out from whatever it is drawn on, not only from the page: a heading's band, a table's header, a quote, code, a disclosure's summary, a mark, an annotation

### 18.6 A highlight looks the same in a table cell as in prose
- **Given** an annotated or found term appearing both in body prose and inside a table cell
- **When** it is rendered under any theme
- **Then** the cell's highlight is the same colour as the body's, as see-through as the body's, and with the same text colour on it — the two rendering paths differ, the look does not
- **And** a find match inside a selection looks the same in both, whether the selection covers the page or only the cell's own text

### 18.7 The theme applies to the preview only
- **Given** Sepia is selected
- **When** the window is displayed
- **Then** the toolbar, tab strip, outline sidebar and editor keep the desktop theme — theming the rest of the app is the window manager's job

### 18.8 Body text is legible in every theme
- **Given** every installed theme
- **When** body text is rendered on its page
- **Then** the contrast clears a legibility floor, so a later "warm it up a bit" tweak cannot quietly degrade readability
- **And** the floor reaches **every ink a theme states**, not a hand-picked few — the link, the mark, the table header, the list markers, the rule, the quote bar and the annotation chip as well as the body and the headings — each measured on the surface it is actually read on, with the theme's own translucent washes composited first
- **And** each ink answers to the floor its ROLE takes: 4.5:1 where a reader parses words, WCAG's 3:1 non-text floor where the ink is a drawn mark
- **And** a heading's ink is measured against **every appearance its band can take** — both endpoints of a gradient, not just the first — and skipped with a named reason where a sprite outranks the fill, because no ratio describes reading text on arbitrary pixels
- **And** a pairing that is deliberately below its floor is **named**, with its reason, and a named exception that is no longer below its floor is a failure: a licence standing over nothing is inherited silently by the next theme to state that key

### 18.9 Theme and zoom compose
- **Given** a document under Sepia
- **When** the user zooms in and out
- **Then** body and headings scale together, the heading hierarchy keeps its relative proportions, and the theme's colours and typeface are unaffected at any zoom level

### 18.10 A theme's spacing lands where it says
- **Given** a theme that sets the list indent and blockquote bar metrics, and a document with a nested list inside a blockquote
- **When** it is rendered
- **Then** markers and text appear at the positions that theme specifies, and each marker stays aligned with its own text at every nesting depth — verified by resolved on-screen position, never by the theme value having been read

### 18.11 A malformed or hostile theme file never breaks the app
- **Given** a theme file with invalid syntax, out-of-range spacing, or values containing stylesheet punctuation
- **When** the app starts
- **Then** it starts normally and renders legibly on a fallback theme — no crash, no broken layout, and no styling escaping the surface it was meant for
- **And** a key a user file states with a value its key refuses (a `background` that is no colour, say) costs that key alone: a theme the app ships keeps its own value for it, never the desktop's — Sepia's dark ink must not land on a dark desktop's page

### 18.12 The chosen theme persists
- **Given** Sepia is selected
- **When** the app is quit and reopened
- **Then** Sepia is still the active theme

### 18.13 A user-supplied theme is honoured
- **Given** the user places their own theme file in their configuration directory
- **When** the app starts
- **Then** their theme appears in the chooser and renders — the app's internal configuration-directory redirect must not silently swallow it

### 18.14 A new theme needs no code change
- **Given** a new theme added to the theme data file, and nothing else
- **When** the app starts
- **Then** it appears in the chooser and renders correctly — the engine holds no per-theme knowledge

### 18.15 A theme can colour the list marker without recolouring its text
- **Given** a theme that sets a distinct list-marker colour, and a document with bulleted, numbered, and task-list items
- **When** it is rendered under that theme
- **Then** the bullet dot, the ordered numeral, and the task checkbox all take the theme's marker colour, while each item's text keeps the body foreground — the marker glyph is themed, the content is not; a theme with no marker key leaves markers on the body foreground exactly as before

### 18.16 In-cell selection follows the reading theme, matching the body
- **Given** a table cell with selected text and a body selection, under a reading theme (not System)
- **When** they are rendered
- **Then** the cell's selection highlight is the theme's selection colour — the same colour as the body's selection — not the desktop default; and under System, where the body selection stays the desktop default, the cell selection matches it (both fall back together, never one themed and the other not)

### 18.17 Selected text stays the theme's, and stays legible
- **Given** any reading theme that states its own page, the find bar closed (11.24 is the see-through selection while it is open), and a selection covering body text, a heading, and text inside a table cell
- **When** it is rendered
- **Then** the selected text is drawn in a colour the THEME owns — never the desktop's selected-text ink — and its contrast against that theme's selection fill clears the same legibility floor as body text (18.8), on both the body and the in-cell path
- **And** a theme may state that ink outright (`selection_fg`); omitted, it is derived from the page and its own ink, so a theme that states only a fill still cannot strand its selected text
- **And** under System, where no page is stated, both paths keep the desktop's own selection colours together, exactly as before themes existed (18.2)
- **And** a link is selected text like any other, under every theme including System: the selected part of a link — in body text or inside a table cell — is drawn in the same ink as the selected text beside it, while any unselected part of it keeps the link colour
- **And** text selected inside a table cell is drawn in the same ink as selected body text, under every theme including System — a desktop theme that inks a label's selection differently over the same fill (GTK 4.6's Adwaita: white on its pale fill, where the body's selected text stays dark) does not leave a cell's selection low-contrast
- **And** a selection that spans a whole table (e.g. Select All in the preview) draws the text and links of the table's cells, header included, as selected text, as it does the paragraphs around the table

### 18.18 A table cell and the export sinks render themed emphasis identically to the body
- **Given** a document with bold, superscript, or subscript both in body prose and inside a table cell, under a theme setting `bold_weight` and `supsub_scale`
- **When** it is rendered, and separately exported to PDF and HTML
- **Then** the table cell matches the body exactly, and the PDF's Pango markup carries the same weight/size/rise the body tag applied

- **And** the TABLE HEADER takes the same `bold_weight`, and the same `heading_font` where the theme states one, on all three surfaces — it is bold text like any other, and hardcoding a weight per surface (`font-weight: bold`, a browser default, a Pango `<b>`) means three different numbers for one key
### 18.19 A theme can restyle the annotation chip by colour or by sprite
- **Given** a theme setting `annotation_chip_bg`/`annotation_chip_fg`, or a `annotation_chip_sprite` file (theme-relative, validated the same way every sprite key is — no absolute path, no traversal, symlink-contained, allowlisted extension, size-capped)
- **When** a document with a CriticMarkup comment is rendered
- **Then** the gutter chip shows the theme's colours, or the sprite in place of the flat fill — with the overflow-count numeral still legible on top
- **And** under System, where no chip key is set, the chip stays the exact hardcoded amber/white it always was (18.2)
- **And** the HTML export's claim-back-link takes the same colours (or the sprite, embedded so the artefact stays self-contained); the PDF export's comment note takes the same colours — a sprite has no expression in the PDF's inline Pango markup, which is a stated scope limit, not a silent gap

### 18.20 A broken image is never left on desktop colours
- **Given** a document referencing a missing or refused image, under a non-System reading theme
- **When** it is rendered
- **Then** the placeholder's fill and border resolve from the theme, closing the one construct 18.4 currently misses

### 18.21 A theme can give headings per-level colour and face
- **Given** a theme setting distinct colours and/or faces for h1–h5
- **When** a document with headings at every level is rendered
- **Then** each level shows its own colour/face; a link inside a heading still wins over it (existing priority); and a level the theme leaves unset falls back to the theme's single `heading_color`/`heading_font`, unchanged from today

### 18.22 A theme can decorate a heading with a rule and control the space above it
- **Given** a theme setting a heading overline and/or underline rule, and `heading_space_above`
- **When** headings are rendered
- **Then** the rule(s) appear on the stated side and the stated space above is honoured — closing the asymmetry where only space-*below* existed before

### 18.23 A theme can style strikethrough and link underline independently of colour
- **Given** a theme setting `strikethrough_color`, and a link-underline style (`none`/`double`/`wavy`) with its own colour
- **When** struck-through text and a link are rendered
- **Then** both apply without perturbing bold, italic, or mark, which stay themed exactly as today

### 18.24 A theme can replace list markers with a glyph string, or a sprite
- **Given** a theme setting bullet/ordered/task glyphs (sanitised, length-clamped), or bullet/ordered/task sprite files (theme-relative, validated the same way every sprite key is — no absolute path, no traversal, symlink-contained, allowlisted extension, size-capped)
- **When** a document with all three list kinds is rendered, and separately exported to HTML and PDF
- **Then** the gutter draws the glyph, or the sprite, in place of the dot/numeral/checkbox
- **And** the same glyph reaches the HTML export HTML-escaped, and the PDF export Pango-escaped; a sprite reaches the HTML export embedded (the artefact stays self-contained) and the PDF export drawn as an image — one key, three renderings (TDD §25's completeness rule)
- **And** where a sprite marker applies, the item's own text run carries **no** marker prefix — a picture *instead of* the bullet, never both
- **And** a marker whose sprite **cannot be produced** — admitted but undecodable — falls back to the theme's glyph, and then to the drawn dot/numeral/checkbox. It never leaves the marker absent, which for a task item would leave an invisible checkbox behind a hit-box that is still clickable

- **And** an item whose FIRST block is not a paragraph — a fenced code block, a nested list — still carries its marker in every medium, glyph or picture alike; the drawn gutter marks every item whatever it contains, and the page must agree
### 18.41 Every decoration degrades when its sprite cannot be produced
- **Given** a theme naming a sprite for any decoration — heading band, blockquote bar, horizontal rule, annotation chip, or any list marker — whose file is admitted but cannot be decoded
- **When** the document is rendered, and separately exported to HTML and PDF
- **Then** each falls back to what it would have been without the sprite: the band to its gradient then its fill, the bar and the chip to their flat colours, the rule to a plain separator, a marker to its glyph and then to the drawn primitive
- **And** the fallback is never a *partial* render and never a gap — `sdd/THEMING.md` § Untrusted input's inert-by-default rule
- **And** the failure is logged, because an absent decoration is otherwise indistinguishable from a theme that named none (ScrAP-324)

### 18.25 A theme can band a heading, with a fill or a sprite
- **Given** a theme setting a heading band (fill, and optionally radius/gradient within the closed decoration vocabulary), or a sprite image as the band's fill (theme-relative, validated the same way every sprite key is)
- **When** a heading — including one that soft-wraps — is rendered, and separately exported to HTML and PDF
- **Then** the band spans the stated extent and survives soft-wrap as one continuous band, whichever fill it carries
- **And** the band appears in both export sinks, the PDF resolving at System-light per 25.9, a sprite embedded in the HTML sink and drawn as an image in the PDF sink
- **And** a **sprite alone bands the level**: `heading_band_sprite_hN` with no `heading_band_color_hN` beside it paints the band, reserves the heading's inset, and does so identically on all three surfaces — a sprite outranks the fill and does not depend on one
- **And** a `heading_band_gradient_to_color` with no fill beneath it is **ignored and logged**: a gradient is a second stop and needs a first one, so the key renders nothing, and a key that renders nothing says so

### 18.26 A theme can vary a bullet's colour, glyph and sprite by nesting depth
- **Given** a theme setting a bullet colour/glyph/sprite for depth 1, and distinct overrides for depth 2 and depth 3-and-deeper (each optional, unset falling back to the shallower depth)
- **When** a document with a bullet list nested three-or-more levels deep is rendered, and separately exported to HTML and PDF
- **Then** each depth paints with its own resolved colour/glyph/sprite in the gutter
- **And** it reaches the HTML export via a depth-scoped `::marker` selector, and the PDF export via a themed colour on the marker text — closing a pre-existing gap where the PDF sink coloured no marker at all, of any kind, at any depth

### 18.27 A theme can colour task checkboxes independently of bullets and numerals
- **Given** a theme setting a task-marker colour distinct from `list_marker_color`
- **When** a document with a checked and an unchecked task item is rendered, and separately exported to HTML and PDF
- **Then** both checkbox states take the stated colour while bullets and ordered numerals in the same document keep `list_marker_color`'s colour
- **And** omitted, task markers fall back to `list_marker_color` exactly as today (TDD 18.2)

### 18.28 A theme can tile a sprite behind the blockquote bar
- **Given** a theme setting a sprite image for the blockquote accent bar (theme-relative, validated the same way every sprite key is)
- **When** a blockquoted document is rendered, and separately exported to HTML and PDF
- **Then** the bar fills with the sprite tiled at its natural size in place of the flat `blockquote_bar_color` colour
- **And** the tile grid is anchored to the **document**, not to the viewport: scrolling a quote taller than the pane moves the pattern with the quoted text by the same number of pixels, and the grid does not re-phase at the moment the quote's top leaves the pane. (A viewport-anchored grid leaves the tiles nailed to the screen while the text slides underneath — the defect the flat bar could never show, since a flat fill carries no phase)
- **And** the tile is not sliced along the bar's left edge: the grid's horizontal anchor is the bar's own left edge, so a decoration that does not begin on a tile boundary still shows whole tiles across the bar's width
- **And** omitted, the bar stays the flat themed colour exactly as today

### 18.29 A theme can give a blockquote its own background and ink
- **Given** a theme setting `blockquote_bg` and/or `blockquote_fg`, independent of the accent bar's own colour
- **When** a blockquoted document is rendered, and separately exported to HTML and PDF
- **Then** quoted text paints on the stated background in the stated ink, alongside the existing bar
- **And** the background is ONE continuous panel over the whole quote — every block it contains (paragraphs, a nested list, a fenced code block), in every medium — never a separate fill per block with page colour showing between them
- **And** the ink re-inks the quote's PROSE ONLY: a link, **a heading** and **a `==mark==`** inside the quote each keep their own colour — and where the theme states no colour for one of them, "its own colour" is the resolved BODY ink, never the quote's
- **And** omitted, quoted text stays plain body text on the page background exactly as today (TDD 18.2) — and the heading and mark tags set no foreground at all, so a theme stating no quote ink leaves them byte-identical

### 18.30 A theme can colour table header text independently of heading_color
- **Given** a theme setting `table_head_fg`
- **When** a table is rendered, and separately exported to HTML and PDF
- **Then** the header row's text takes the stated colour instead of `heading_color`
- **And** omitted, the header text falls back to `heading_color` exactly as today — **and this parity now genuinely holds in the PDF too**: before this rubric the PDF sink read no header colour at all (every cell painted in body ink), so "falls back to heading_color" was true of the preview and HTML but not the artefact until this landed

### 18.31 A theme can tile a sprite across the horizontal rule
- **Given** a theme setting a sprite image for the horizontal rule (theme-relative, validated the same way every sprite key is)
- **When** a document containing a `---` rule is rendered, and separately exported to HTML and PDF
- **Then** the rule fills with the sprite tiled at its natural size in place of the flat `rule_color`
- **And** omitted, the rule stays the flat themed colour exactly as today

### 18.32 A heading key can be stated once for every level, or narrowed to one
- **Given** a theme stating a bare heading key and the same key narrowed to a level (`heading_color` plus `heading_color_h2`)
- **When** a document with headings at every level is rendered, and separately exported to HTML and PDF
- **Then** the narrowed level takes its own value and every other level takes the bare one, on all three surfaces
- **And** a level the theme leaves unset takes the bare key; a key stated in neither form takes its own default; and h6 still renders as h5 throughout, as it always has

### 18.33 An unrecognised theme key is reported, never silently swallowed
- **Given** a `themes.toml` carrying a key this build does not recognise — a misspelling, or a key from a later version
- **When** themes are loaded
- **Then** every recognised key in that theme still applies, and one `warn` record naming the theme id and the offending key is logged
- **And** the rendering is unchanged: an unknown key is inert, exactly like an unset one

### 18.34 A theme's own bare key outranks the system theme's narrowed one
- **Given** `[themes.system]` stating a narrowed key (`heading_color_h1`) while the selected theme states only the bare `heading_color`
- **When** an h1 is rendered
- **Then** it takes the selected theme's bare value — source order decides between two themes, narrowing decides only within one
- **And** with the selected theme silent on both forms, that h1 takes `[themes.system]`'s narrowed value

### 18.35 The key vocabulary has one spelling, and a retired one is not it
- **Given** a theme written against a pre-rename spelling (`sprite_rule`, `heading_colors`, `link`, `strikethrough_rgba`, an array-valued `heading_scale`)
- **When** themes are loaded
- **Then** each such key is reported by 18.33's unknown-key path and applies nothing — a retired spelling is never quietly honoured, so a theme file that looks like it works cannot be one that does not

### 18.46 A theme key that can never apply says so
- **Given** a themes file stating a key that is shadowed at **every** level it could reach — the bare `heading_space_above` in a user's `[themes.system]`, over a built-in that states `heading_space_above_h1` through `_h5`
- **When** themes are loaded
- **Then** one `warn` record names the theme id, the key, and the narrower spellings that beat it — and the key still applies nothing, exactly as the resolution order says it should
- **And** a bare key that still wins at *any* level, a key beaten only by a *different* theme, and a key some surface reads bare regardless of levelling (`heading_color`, `heading_font`, `list_marker_color`) are each reported by nothing
- **And** the shipped `data/themes.toml` states no such key
- **Rationale** the third refusal class, and the one that was silent: the key is spelled right, is the right type, and parses — so 18.33's unknown-key path and 18.35's wrong-type path both pass it through. Without a record, a key that never applies is indistinguishable from one that applied and did nothing

### 18.44 A declared key reaches a surface, or says why it does not
- **Given** the registry of keys a themes file may speak
- **When** any one of them is stated at a value nothing ships
- **Then** the output of **every surface that key claims** changes — the preview's CSS, tag set or drawn decoration; the HTML artefact; the laid-out page
- **And** a key that reaches a surface it does not claim is equally a failure: the exception is stale and must be wired or restated
- **And** every excluded surface carries a **reason**, because an unexplained exclusion is indistinguishable from a key somebody forgot to wire
- **Rationale** a key declared and never read is worse than an unknown one: an unknown key warns (18.33), while a declared-but-inert key is accepted, documented, and silent

### 18.42 A themed inline style is one span, whichever surface builds it
- **Given** a theme stating `mark_fg`, a strike colour, a bold weight, a superscript rise, a link colour or an annotation wash
- **When** the same construct is rendered in a table cell (which the preview styles with Pango markup, not a tag) and exported to PDF (which lays every run out through Pango)
- **Then** both carry the **same span** — the two are one builder reading one theme, not two copies reading two sources
- **And** every span's opening and closing tag come from **one** call, because a strike's plain form closes `</s>` and its themed form closes `</span>`, and a mismatched pair fails `pango_parse_markup` and renders the whole run empty with no warning (ScrAP-163)

### 18.43 A translucent theme colour stays translucent in every artefact
- **Given** a theme stating a colour with alpha — `blockquote_bg = "#0a183080"`, or either of the two shipped translucent defaults
- **When** the document is rendered, exported to HTML and exported to PDF
- **Then** all three show a **wash**: the preview composites it, the HTML sheet carries eight-digit hex, and the page composites it onto the paper
- **And** a colour with no alpha is unchanged on every surface, in its six-digit spelling — so a theme that states none is byte-identical to before this held (TDD 18.2)

### 18.40 The themes file is found by a stated search path, first match wins
- **Given** a host that may carry a themes file in the user's configuration directory, in the per-user data directory, or in any system data directory
- **When** themes are loaded
- **Then** the candidates are tried in that order — user override, per-user install, then each `$XDG_DATA_DIRS` entry in the order the platform lists them — and the **first one that exists wins whole**
- **And** a later candidate is **not merged over** an earlier one, so a system install cannot add keys to a user's own themes file
- **And** every system data directory is a candidate: the list is iterated, never hard-coded to `/usr/share` (on KDE its first entry is `/usr/share/plasma`)
- **And** the directory a theme's sprite references resolve against is **the found file's own parent**, not the first candidate tried and never the working directory
- **And** on a host where no candidate exists, the compiled-in themes stand alone

### 18.36 A sprite reference is admitted by what it IS, not only by how big it is
- **Given** a themes file on disk whose sprite reference names a FIFO, or a symlink to a file whose real extension is not on the allowlist, or a path that leaves the theme's own directory in any spelling
- **When** themes are loaded
- **Then** each is refused and logged, and the decoration is absent — a size test alone would admit the FIFO (whose reported length is zero) and then block the main thread on the read forever
- **And** an ordinary contained reference beside the same file still resolves, so the refusals are about the hazard and not about the directory

### 18.37 A sprite is bounded by its decoded size, not only by its file size
- **Given** a sprite file inside the byte cap whose header declares more pixels than the decoded-raster cap (a decompression bomb: a 20000×20000 PNG is under 512 KiB)
- **When** any surface asks for that sprite — the preview's texture, the pre-resampled marker, or the PDF sink's image surface
- **Then** it is refused before being decoded, and one `warn` naming the sprite and its declared dimensions is logged
- **And** the decoration degrades to absent, the same answer every other refusal in this vocabulary gives

### 18.38 A sprite that cannot be produced says so
- **Given** a sprite file that passes every admission check but cannot be decoded — truncated, corrupt, or a `.png` that is not one
- **When** it is asked for through either decode path
- **Then** a `warn` naming the reference is logged on **both**, and neither path silently answers "absent"
- **Rationale** an inert-by-default decoration makes "the theme stated no sprite" and "the reference resolved but would not decode" produce identical pixels; the log record is the only observable that distinguishes them (ScrAP-324)

### 18.39 A sprite's admission is re-established when it is read, not only when it is resolved
- **Given** a sprite that passed resolution and has since grown past the byte cap, or ceased to be a regular file
- **When** it is read — at first paint, at a theme swap, or at an export
- **Then** it is refused on the open handle and logged, and the read is bounded by the cap rather than predicting it
- **Rationale** resolution runs once at load and the read happens many times afterwards; between them the guarantee is a path and nothing else

### 18.45 A themed rule reaches the widget, not only the stylesheet
- **Given** a reading theme that states a `link_color` (and, where it states them, `link_underline` / `link_underline_color`)
- **When** a table cell whose ENTIRE content is a link is rendered
- **Then** its link is drawn in the theme's link ink and carries the theme's underline, exactly as the body link and a link beside other text in the next cell do
- **And** the check is made against what is drawn, never the generated rule text: a selector naming a node no widget carries generates, formats and asserts identically to one that matches, so rule-text assertions are blind to the whole failure (a blanket rename of the theme vocabulary spelled GTK's own `link` class as this project's `link_color` key, and 1279 tests stayed green)
- **Rationale** a stylesheet is an instruction, not an effect; a test of the instruction is a test of the same defect one layer up

### 18.47 Two decorations that overlap composite in one stated order
- **Given** a document that nests one drawn decoration inside another — a heading band, a code-block card or a list marker inside a blockquote; a marker on the row a band or a card covers; a code block's copy button inside its own card
- **When** the preview paints
- **Then** the CONTAINED decoration lands ON the containing one: the quote panel is the ground for everything a quote holds, the accent bar and the gutter markers run over the band and the card they cross, and the copy button is drawn over its card
- **And** that order is stated ONCE, as data the paint iterates, so changing it is an edit to a value a reviewer reads rather than a rearrangement of statements in a draw callback
- **And** two decorations whose drawn columns cannot intersect are ordered by nothing and are recorded as such rather than left unmentioned — the right-margin annotation chip against anything in the content column, and a quoted list's markers against the accent bar they are deliberately placed clear of
- **Rationale** the pairs are derived from the vectors the paint draws from, not enumerated by hand: a pair overlaps only if the two constructs nest in Markdown AND their rectangles intersect in x. Both halves are measurable — the nestings against the renderer's own products, the columns against the arithmetic the painters share — so the list is auditable rather than remembered, which is what a decoration added later needs

### 18.48 A theme can band a disclosure's summary line
- **Given** a theme setting `disclosure_band_color` (optionally with `disclosure_band_gradient_to_color` or `disclosure_band_radius`), or a `disclosure_band_sprite` as the band's fill
- **When** a document containing a `<details>` is rendered — collapsed and expanded, at top level and nested inside a blockquote or a list item
- **Then** the band sits behind the whole summary line, spanning the same width a banded heading spans rather than only the width of the label's text, and survives soft-wrap as one continuous band
- **And** a **sprite alone bands the line**: `disclosure_band_sprite` with no `disclosure_band_color` beside it paints the band, exactly as a heading's sprite does without a fill
- **And** a `disclosure_band_gradient_to_color` with no fill beneath it is **ignored and logged** — a gradient is a second stop and needs a first one, and a key that renders nothing says so

### 18.49 A theme can re-colour a disclosure's summary text
- **Given** a theme setting `disclosure_fg`
- **When** a document containing a `<details>` is rendered
- **Then** the summary line's own text takes that colour, and no other line does
- **And** a summary inside a blockquote takes this colour rather than the quote's, while a collapsed block's body preview keeps `disclosure_preview_fg` where a theme states one — the narrower statement wins

### 18.50 A disclosure's band and its summary colour are set independently
- **Given** a theme setting only one of `disclosure_band_color` and `disclosure_fg`
- **When** a document containing a `<details>` is rendered
- **Then** the stated one applies and the unstated one leaves its surface exactly as it was — a theme may band without re-colouring, and re-colour without banding

### 18.51 A disclosure's band and summary colour reach an exported document
- **Given** a theme setting a disclosure band and summary colour
- **When** a document containing a `<details>` is exported to HTML and to PDF
- **Then** both artefacts show the band behind each summary line and the summary text in its themed colour
- **And** the band's corner rounding reaches neither artefact, as no drawn corner rounding does

### 18.52 A themed page keeps its colours when the window loses focus
- **Given** a reading theme that states its own page colours (any theme but System)
- **When** the reader activates another window, so this one is drawn as unfocused
- **Then** the rendered document is unchanged — every part of it, including the parts drawn as widgets rather than as buffer text: a table's cells and header cells, a link in either cell shape, and a disclosure's indicator
- **And** only the window's own chrome follows the desktop's unfocused styling, because that is the desktop's to decide
- **And** under System, which states no colours of its own, the whole page follows the desktop together — the cells never dim while the prose does, or the reverse
- **Rationale** the widget-borne parts take their ink by INHERITANCE from the page, and a desktop theme states an unfocused ink on the node each of them actually draws with (`label:backdrop`), which an inherited value loses to regardless of which provider it came from — so a page that looks right focused can re-ink half of itself the moment focus leaves, and the half it re-inks is the half no stylesheet assertion can see

### 18.53 A themed page inks its disclosure indicator, stating it or inheriting the page's
- **Given** a reading theme that states a page of its own — whether or not it says anything about the disclosure fold
- **When** a document containing a `<details>` is rendered
- **Then** the indicator is drawn in a colour the theme owns: the one it states for the marker, or the page's own text colour where it states none
- **And** under System, which states no page, the indicator keeps the desktop's chevron in the desktop's colour, exactly as it did before any of these keys existed
- **Rationale** the fallback is the rule the drawn list markers already follow — a marker's ink is the body's until the theme says otherwise — so the two kinds of marker cannot disagree; and an indicator left on the desktop's colour is not merely off-palette, it is the one part of a themed page that changes when the window loses focus (18.52)

### 18.54 A theme can put a curated SCENE on a heading's band
- **Given** a theme setting `heading_band_scene` for a level, with or without a `heading_band_color` beneath it
- **When** a document with headings at that level is rendered, at several window widths and zooms
- **Then** the scene is drawn ONCE, fitted to the band's height with its width following the source's aspect, and anchored to the band's RIGHT edge — never tiled, never stretched
- **And** it composites OVER the band's fill or gradient rather than replacing it, which is what separates it from `heading_band_sprite`; a theme may state both
- **And** a scene alone is a band, exactly as a sprite alone is
- **And** it is clipped to the band, including its rounded corners
- **And** the same picture reaches the HTML artefact; the PDF sink draws the band's fill only, because a paginated band is several abutting rects with no single right edge to anchor one scene to
- **And** a theme may instead PIN that scene to one of the band's four corners (`heading_band_scene_anchor`, per level, `top-left` · `top-right` · `bottom-left` · `bottom-right`), which also changes how it is SIZED: a pinned scene is drawn at its own size scaled by the page's zoom, where a fitted one takes the band's height
- **And** the anchor and the fit are alternatives rather than a pair — an unstated anchor is the fitted rendering above, so a theme written before this key renders identically (18.2), and there is no `right` corner and no separate size key
- **And** a pinned scene that is larger than its band overflows the edges its anchor does NOT hold and is clipped there, rather than being re-anchored or shrunk
- **And** an unrecognised corner leaves the scene fitted rather than failing the theme (18.11)
- **And** the same corner reaches the HTML artefact, at the same size rule — the picture's own, with no fit attached
- **And** the header cell's twin key (`table_head_scene_anchor`, 18.57) pins its scene to a corner of the CELL on every surface the cell's scene reaches, the PDF page included
- **Rationale** a cluster is not scenery. Scenery is whatever size its band makes it, which is why a fit is right for it; a strewn cluster — Candy's sparkles — is drawn at a chosen spread, and fitting it would rescale that spread per heading level, so the same tile would read as two different pictures on h1 and h2

### 18.55 A theme can mark a heading with an icon after its text
- **Given** a theme setting `heading_marker_sprite` for a level (optionally with `heading_marker_size`)
- **When** a document with headings at that level is rendered, including a heading long enough to soft-wrap
- **Then** the marker sits immediately after the heading's final glyph — on the LAST display row of a wrapped heading, not the first
- **And** its box takes its HEIGHT from `heading_marker_size` and its width from the sprite's aspect, so a non-square marker is not stretched
- **And** it aligns with the heading's capitals: box bottom on the text baseline
- **And** it scales with the page's zoom
- **And** copied source is unaffected — the marker contributes no characters to copied Markdown, and the source map raises no drift
- **And** the same marker reaches the HTML artefact and the PDF page

### 18.56 A theme can put a curated SCENE in a quote panel
- **Given** a theme setting `blockquote_scene`, with a `blockquote_bg` beneath it
- **When** quotations of differing lengths are rendered, and the view is scrolled
- **Then** the scene is drawn ONCE at a fixed size in the panel's BOTTOM-RIGHT corner, so a longer quotation reveals more of it rather than magnifying it
- **And** it composites over the panel's fill rather than replacing it, and is clipped to the panel
- **And** it scales with the page's zoom
- **And** it does NOT nest: a quotation inside a quotation shows its parent's panel and one scene, not two
- **And** it stays fixed to the quotation as the view scrolls — never anchored to the viewport's edge
- **And** the same picture reaches the HTML artefact; the PDF sink draws the panel's fill only, for the reason 18.54 gives

### 18.57 A theme can dress a table's HEADER ROW the way it dresses a heading band
- **Given** a theme setting any of `table_head_sprite`, `table_head_scene` or `table_head_gradient_to_color` (the last needing `table_head_bg` beneath it, as every gradient key does)
- **When** a document containing a table is rendered
- **Then** each header CELL carries that decoration in its own box — one band per column heading, never one spanning the row, so the gaps between columns stay page-coloured and the three renderings share one extent (the HTML sink's unit is the `<th>` and can express no other)
- **And** the precedence is the heading band's, because it is the same resolved shape: a sprite outranks the gradient and the flat `table_head_bg`, a scene composites OVER whichever of those painted, and a sprite that cannot be decoded falls to the next rung rather than erasing the header
- **And** a tiled sprite tiles at its natural size from each cell's own origin
- **And** a scene is drawn once per header cell, fitted to the cell's height and anchored to its RIGHT edge, clipped to it — so a narrow column clips it from the left rather than shrinking it
- **And** the header text, its ink (`table_head_fg`) and the cell borders all draw ON TOP of it
- **And** the same decoration reaches both artefacts: the HTML sink's `th` rule and the PDF sink's header cells — the scene included, which no other scene key manages, because the page draws a table cell as one box where it draws a band line by line
- **And** a theme that states none of the three keys renders a header byte-identical to before they existed: the flat fill, carried by the cells' own generated CSS (TDD 18.2)

### 18.58 A theme's decoded assets do not outlive it
- **Given** a reading theme that names decoded assets (sprites) is selected, and a document that uses those decorations is on screen
- **When** the reader selects a different theme that does not name those assets
- **Then** the previous theme's decoded rasters are no longer held: switching away is what frees them, without restarting the app
- **And** selecting the first theme again still draws them: they reload on the first paint that needs them
- **And** the switch itself does not freeze the window (TDD 1.7)
- *(Limitation, stated rather than promised: compiled-in PNG bytes stay in the binary — that is the built-in-theme-with-nothing-on-disk promise, a few kilobytes the OS can page out — and system fonts a theme names stay in Pango/fontconfig. This rubric frees decoded rasters, which is the cost that scales with a user-supplied sprite.)*

### 18.59 A theme can TILE a picture across a quote panel
- **Given** a theme naming `blockquote_bg_sprite`, and a document with a quotation long enough to span several lines
- **When** it is read on screen, and separately exported to HTML and to PDF
- **Then** the panel behind the quote is that picture tiled at its natural size on all three surfaces, replacing `blockquote_bg` rather than sitting on top of it — a transparent tile must not let the flat colour bleed through
- **And** stating the sprite ALONE still produces a panel: the fill is not a precondition for it, the same way a heading band's sprite alone makes a band
- **And** a theme stating neither key still draws no panel at all, exactly as before the keys existed (TDD 18.2)
- **And** a sprite that cannot be decoded falls back to `blockquote_bg` where the theme states one and to no panel where it does not — never to a gap
- **And** the tile does not nest: a quote inside a quote sits on the outer level's grid rather than starting a second one (TDD 2.11b)
- **And** the pattern is CONTINUOUS down the quote on every surface — a decoration the medium draws line by line (the PDF page) anchors its grid to the page rather than to each line's own rect, so a diagonal or large-featured tile is not cut at every line boundary

### 18.60 A themed picture is the same size on the page as on the screen
- **Given** any theme key whose value is a picture — a tiled wash, a corner-anchored scene, a rule tile — and the same document shown on screen and exported to PDF
- **When** the printed page is held beside the preview at 100% zoom
- **Then** the picture is the same size on both, because a theme's dimensions are design-time **pixels** and the page is measured in **points**, so every picture crossing into the sink is converted exactly once
- **And** the sink reserves room in points too: a comparison that decides how much space a tile needs never puts a raw pixel height against a converted metric, because the larger of two incommensurable numbers is not the taller one
- **And** the *fitted* rendering needs no conversion and must not be given one — it divides a point-space height by the source's pixel height, so its units already cancel; the corner rendering keeps the source's own size and does need it. The two arms of that decision are in different unit regimes on purpose
- **Rationale:** an unconverted picture prints at 4/3 its size, uniformly across every decoration, so the page looks internally consistent and deliberate and nothing on it can be compared against anything else on it. Only the page against the screen shows it — and a bar tile sized to a width metric is clipped a quarter of the way down its right edge, silently

### 18.61 An inline-code chip takes the colour of the surface it sits on
- **Given** a theme that draws a surface behind text — a heading band at any level, a blockquote panel, a table header's fill — and a document with inline `code` on each of them
- **When** it is rendered, and separately exported to HTML and to PDF
- **Then** each run's chip is derived from **that surface** and not from the page: a banded level's from its own band and ink, a quoted run's from the panel, a header cell's from the header's fill — on all three surfaces, in all three renderings
- **And** the run's ink is left alone, so a heading, a quote or a header keeps the colour it chose for itself — and the resulting pair clears the 4.5:1 text floor wherever the surface's own ink does, which means the chip is tinted AWAY from the ink on a surface already sitting at that floor
- **And** a surface whose colour is unknown — a level banded with a tile and no fill stated — takes **no chip at all** rather than the page's, exactly as an absent band draws nothing rather than something transparent
- **And** a table CELL's inline code wears the same chip prose does (it wore none at all), and body prose, an unbanded heading and a quote the theme does not fill all keep the page's
- **Rationale:** a chip derived from the page carries the page's assumption that nothing else is drawn there. Measured: Pixel Quest's h2 band put cream heading ink on a pale page chip at ~1.3:1 — one unreadable word inside a legible heading, on a theme whose every other pairing had been tuned (ScrAP-356)

### 18.62 A code block's card sits on the surface it is quoted in, rather than replacing it
- **Given** a theme that fills a blockquote panel, and a document with a fenced code block inside a quote at any depth
- **When** it is rendered
- **Then** the card is inset by that depth's quote indent on **both** sides, so the panel — and any decoration drawn on it — still frames the block on every side instead of ending wherever the quote holds code
- **And** the gap between the card's edge and the code inside it is the same inner padding a top-level block has, at every depth and every zoom, which means the quoted block's own margin out-prioritises the quote's rather than being lost to it
- **And** the card keeps its colour: unlike a chip, a card does not take the surface's — it is drawn on a backdrop the syntax palette is tuned for, and a card that changed colour with what is behind it would put third-party token colours on an untested fill
- **Rationale:** the card is **self-drawn** (GTK4Rs/AP-21), so no tag tells it how far the text it covers was pushed in; drawn at the page's content column it is exactly the quote panel's own rectangle and erases it. The distinction the two decorations draw is the useful one: **a chip modulates its surface, a card occludes it** — so a chip owes the surface its colour (18.61) and a card owes it its geometry

### 18.63 A theme can put its own tick inside the checked task box
- **Given** a theme setting `list_task_tick_glyph`, and a document with checked and unchecked task items, at top level and nested
- **When** it is rendered, and separately exported to HTML and PDF
- **Then** the preview draws its usual task box for both states, in the task marker's ink and with its hover border, and the checked box holds the glyph in place of the checkmark, centred on the glyph's ink and scaled to fit the box at every zoom
- **And** the HTML export draws both boxes itself instead of an `<input type="checkbox">`, with the glyph HTML-escaped inside the checked one, and the PDF export draws both boxes as pictures in the gutter instead of the `☐`/`☑` characters
- **And** in the HTML export a ticked box and an empty one stand at one height beside their text, whatever the glyph
- **And** a task state whose own `list_task_glyph`/`list_task_checked_glyph` or sprite is stated keeps replacing that state's box outright; the tick applies only inside a drawn box
- **And** a glyph with no ink (a space) falls back to the default checkmark, so the checked state is never an empty box
- **And** omitted, every surface draws exactly what it drew before (TDD 18.2)
- **Rationale:** a tick changes what the box holds, not the box, so it is a key of its own rather than another `list_task_checked_glyph`: that key replaces the box, which loses the box's ink, its hover border and its likeness to the unchecked state


### 18.64 A theme sets each suggested-edit colour, and an unset fill is absent
- **Given** a reading theme
- **When** it defines an addition or deletion fill, or leaves either out
- **Then** a defined fill is drawn behind that kind's text and an undefined one draws nothing behind it; the inks come from the theme, and on every built-in theme — and on the System page, light or dark — both are legible on what they are drawn on, the page or a table's header fill, in the preview and in both exports
- **And** an ink the header's fill would hide is lightened or darkened in the header alone, keeping its hue, and a removal's strike line that would be lost there takes the ink's colour

### 18.65 A link can be read wherever it sits
- **Given** a link on a surface a theme fills with its own colour — a heading's band, a quote's panel, a table's header
- **When** it is rendered or exported under any installed theme
- **Then** it is readable on that surface and still underlined: it keeps the theme's link colour where that reads there, and takes the colour of the text around it where it does not

### 18.66 A list marker on a band can be read
- **Given** a list item that begins with a heading or a collapsible section, under a theme that draws a band behind it
- **When** it is rendered in the preview
- **Then** a bullet, number or task box the band is drawn behind has the colour of the band's own text; a marker beside the band, and one the theme draws as a picture or a colour emoji, looks as it does elsewhere

## 19. Local document-link navigation

### 19.1 A relative link to a Markdown sibling opens as a new tab
- **Given** a rendered document containing a relative link to another `.md`/`.markdown` file that resolves within the current document's folder
- **When** the reader clicks it
- **Then** the target opens as a new tab in the CURRENT window — never an external handler — reusing an already-open tab for that file instead of duplicating it (the same dedup as File ▸ Open, comparing canonicalized paths so two spellings of one file are one tab)

### 19.2 Containment is enforced by default
- **Given** "Load Unsafe Linked Documents" is OFF (the default) for the tab containing the link
- **When** a clicked link resolves to a target OUTSIDE that document's folder (an absolute path elsewhere, a `..` traversal, or a symlink under the folder pointing outside)
- **Then** navigation is refused and a visible status-bar notice explains why — never a silent no-op, which is the failure that makes a click look broken rather than blocked

### 19.3 The toggle lifts containment for the current tab's own links only
- **Given** "Load Unsafe Linked Documents" is turned ON for a tab
- **When** a link in THAT tab's document resolves outside its folder
- **Then** navigation is permitted (the target still canonicalizes to a real file) — except a target on a network share, which the toggle never admits (2.7)
- **And** the tab landed on has its OWN toggle at its default (OFF) — turning the toggle on in one tab never grants navigation permission to whatever the linked document links to next; permission re-roots at every hop and cannot ratchet across the filesystem

### 19.4 The toggle is per-tab and does not persist
- **Given** the reader turns "Load Unsafe Linked Documents" on for one tab
- **When** a different tab, a different window, or a new application launch is observed
- **Then** the toggle is off — the permission was granted for that one document, in that one session, and is never silently reinstated. It is deliberately NOT in the session schema, unlike every other chrome toggle: a security consent that outlives the session that granted it is a materially weaker consent than the per-document model justifies

### 19.5 The toggle survives a tab move but never leaks into a new window's default
- **Given** a tab with the toggle ON is moved to a new window (Move Tab to New Window, or a cross-window drag)
- **When** the destination window is observed
- **Then** its File-menu checkbox and toolbar button report ON — the moved tab's true value, never the new window's construction-time OFF default. A per-window action mirroring per-tab state must seed from the arriving tab; a menu that misreports a security toggle is worse than one that is merely inconvenient

### 19.6 Non-Markdown local targets are refused, never launched externally
- **Given** a clicked local link resolves to an existing file that is not `.md`/`.markdown`
- **When** the click is processed
- **Then** navigation is refused with a visible "Not a Markdown document" notice — it is NEVER handed to the external URI launcher, regardless of the containment toggle's state. Falling through to the launcher here would be the same `file://` leak the scheme gate exists to prevent, reached through a different door

### 19.7 An explicit `file://` link is always refused
- **Given** a document contains an explicit `file://` (or any other non-`http`/`https`/`mailto`) scheme link
- **When** it is clicked
- **Then** it is refused with a visible notice — the external-launch scheme gate is unchanged and unaffected by the containment toggle. The two gates answer different questions: one governs launching a URI externally, the other governs navigating inside the app

### 19.7a A local path containing a colon is treated as a path, not mistaken for a scheme
- **Given** a link whose path contains a colon — a colon in the filename (`report:draft.md`) or a Windows drive letter — with no `://` and not a `mailto:`
- **When** the scheme gate classifies it
- **Then** it is treated as the schemeless local reference it is — resolved through the containment gate (§19.2) like any sibling — and is **not** refused as a "disallowed scheme"; the colon-before-the-first-slash is not a URL scheme (a genuine `file://`/`smb://` is still refused by §19.7; GEP-46)
- **Verification**: unit-tested cross-platform by `links::scheme_of` / `is_allowed_url` (string literals, no file). There is deliberately **no on-disk fixture** — a colon-named file is invalid on Windows (NTFS reads `:` as an alternate-data-stream separator) and would break `git clone` for everyone, and unlike the equivalent `resolve_image` temp-file test a committed file cannot be platform-gated with `#[cfg(unix)]`; see GEP-29

### 19.8 A missing target is a visible error, distinguished from a refusal
- **Given** a clicked local link resolves to a path that does not exist
- **When** the click is processed
- **Then** a visible "Link target not found" notice appears — distinguished from a containment refusal, which names the folder-boundary reason instead. The reader must be able to tell "this file is missing" from "this file is out of bounds"

### 19.9 A leading `~` expands before the containment gate, never around it
- **Given** a link or image path beginning `~/` (a bare `~`, or `~/` followed by a path)
- **When** it is resolved
- **Then** the `~` expands to the user's home directory FIRST, on the raw href, before the relative/absolute decision — so the expanded path is an absolute path outside the document's folder and is **Refused** unless the tab's toggle is on (never **Missing**, which is the silent wrong answer of reporting that an existing file does not exist; and never admitted past the gate, which would make the tilde a containment bypass)
- **And** a `~/` path that names no file at all is reported **Missing**, toggle on or off: existence is settled before containment, by design, so **Refused** is the verdict for an existing file outside the folder
- **And** a `~` anywhere but position 0 stays a literal path component (`./~/x.md` names a real subdirectory), and `~user/…` is deliberately unsupported
- **And** the image path reaches the same verdict as the link path — both resolve through one shared helper, so the two content types cannot drift apart about what a path means

### 19.10 A cross-document link fragment scrolls the target to the matching heading

- **Given** a relative link with a trailing `#fragment` (e.g. `TECH.md#module-map`) whose fragment slug matches one of the target document's own headings
- **When** the reader clicks it and the target opens as a new tab
- **Then** the new tab is not just opened — it is scrolled so that heading sits at the top, exactly as if the reader had clicked that heading in the target document's own outline sidebar
- **And** the lookup consults the **target tab's own** `heading_map`, the same map a same-document `#anchor` click reads — never a separately-parsed copy of the target's headings, which could silently disagree with the renderer about what a heading slugs to

### 19.11 The same fragment scrolls an already-open target tab, not just focuses it

- **Given** the target document is ALREADY open in some tab (this window or another)
- **When** a fragment link to it is clicked
- **Then** that tab is focused (19.1's existing dedup) AND scrolled to the matching heading — focusing alone, leaving the reader wherever that tab happened to be scrolled, is not sufficient

### 19.12 A fragment that matches no heading in the target still opens it, silently

- **Given** a link's fragment slug matches none of the target document's headings
- **When** it is clicked
- **Then** the target still opens (or is focused) normally, scrolled nowhere in particular, and no error notice appears — the same silent outcome a same-document `#anchor` click already has when its slug matches nothing. Deliberate: one failure shape gets one treatment, and a visible notice here would make the cross-document case louder than the identical same-document case for no reason the reader could infer

### 19.13 A link with no fragment is unaffected

- **Given** a relative link with no trailing `#fragment`
- **When** it is clicked
- **Then** navigation behaves exactly as before this feature existed — the target opens/focuses and nothing scrolls it

## 20. Annotations viewer

> A collapsible sidebar section, beneath the outline, lists the document's
> annotations (CriticMarkup comments) and navigates to them.

### 20.1 The viewer lists every annotation, in document order
- **Given** a document containing point comments and highlights, commented or bare, scattered through it
- **When** the annotations viewer is shown
- **Then** it lists one row per annotation in document order, each showing the comment text with the annotated claim as dimmed secondary text (point comments show comment only; a bare highlight shows the claim under an empty comment, 17.67)

### 20.2 Every CriticMarkup annotation is listed, a bare highlight included
- **Given** a document containing a bare `{==highlight==}` (no comment) and suggested edits (`{~~a~>b~~}`, `{++ins++}`, `{--del--}`) alongside commented annotations
- **When** the viewer is shown
- **Then** every one has a row — highlights (commented or bare, 17.67), point comments and suggested edits — and the list membership matches exactly the set of chips the preview draws (one shared predicate, no drift)
- **And** a suggested edit's row quotes its change with what goes struck through and what comes in italics — a replacement's old text, an arrow, then its new text; an addition's text; a deletion's text — with its note as the comment

### 20.3 An empty or annotation-less document shows a placeholder, not an error
- **Given** a document with no annotations
- **When** the viewer is shown
- **Then** it shows a muted "No annotations" placeholder and the application does not error

### 20.4 Activating an entry navigates to that annotation and reveals it
- **Given** the viewer is shown in preview mode
- **When** the user activates an annotation entry (a single click, or an arrow/PgUp/PgDown key)
- **Then** the document scrolls to that annotation and its comment card opens exactly as if its margin chip had been clicked
- **And given** pure-edit mode, activating an entry moves the editor caret to the annotation's source position and opens **no** card
- **And given** split mode, activating an entry scrolls the preview to the annotation — the preview is the scroll driver (mirroring outline 12.9) — opens its card, **and** moves the editor caret onto that annotation, so the reviewer can begin editing it there, with the editor scroll-following the preview into the same region

### 20.5 Single click and keyboard both navigate — and the keyboard keeps the list
- **Given** the viewer has focus or is clicked
- **When** the user single-clicks an entry, or moves the selection with up/down/PgUp/PgDown
- **Then** navigation happens immediately (no double-click required)
- **And** the keyboard focus **stays in the list** across the navigation, so the next arrow press moves to the next row: browsing the list is a sequence of presses, not one press per trip through the Tab order. (The comment card the navigation opens therefore does *not* take focus — unlike a card opened by clicking its margin chip or by the Next/Previous Annotation commands, where the reader has asked to act on that one annotation and the card's own Escape/Edit/Remove must be reachable.)

### 20.7 An annotation inside a table cell is navigable
- **Given** a comment-bearing annotation anchored to text inside a table cell, off-screen
- **When** the user activates its viewer row (preview/split)
- **Then** the document scrolls the table into view and the annotation's card opens over the correct cell, holding the post-scroll position (the navigation is not silently reverted)

### 20.8 The viewer toggles on and off from every surface, as one command
- **Given** a document window
- **When** the user toggles the annotations viewer (View ▸ Annotations, the toolbar view button, or the in-pane ×)
- **Then** the pane hides/shows, and all surfaces reflect one consistent checked/sensitivity state — they are a single action, not independent toggles

### 20.9 Outline and annotations toggle independently; an empty sidebar disappears
- **Given** the outline and annotations panes
- **When** each is toggled on or off
- **Then** they stack (bold headers, and — since 20.21 — a draggable divider between them) when both are shown, either fills the sidebar alone when it's the only one shown, and the **whole sidebar is hidden** — content reclaims the full width — only when both are hidden

### 20.10 The viewer does not scroll-spy, and claims nothing it was not told
- **Given** the annotations viewer is shown with a selected row
- **When** the user scrolls the document or moves the caret without activating a viewer entry
- **Then** the viewer's selection does **not** change — it reflects only what the user last activated (annotations are notes, not sections that own a region)
- **And given** a list shown for the first time in a window, with nothing yet activated
- **Then** **no** row is selected: the highlight means "the annotation you last went to", so before the reader goes anywhere there is nothing to show

### 20.11 The list rebuilds as the document changes
- **Given** the viewer is shown
- **When** the document changes — live editing (after debounce), a view-mode switch, an external reload, or a theme re-render
- **Then** the list reflects the current annotations, reading the live editor buffer in edit/split and the stored source in preview, preserving the selection where the annotation still exists

### 20.12 Navigating via the viewer never blanks the preview
- **Given** a long document with tables, code blocks, blockquotes, and rules, shown in preview or split
- **When** the user rapidly navigates to viewer entries (including far top↔bottom jumps and fast resizes)
- **Then** the preview stays rendered — never blank, no "snapshot … without a current allocation" spam, no spurious horizontal scrollbar

### 20.13 Viewer visibility survives a restart
- **Given** the annotations viewer toggled to a given state (shown or hidden) in a window
- **When** the app is closed and relaunched restoring that session
- **Then** the pane returns in the same state — persisted per-window alongside outline visibility, defaulting to its initial state for sessions predating the field

### 20.14 The edit-mode caret lands on the right character past multi-byte text
- **Given** an edit-mode document with multi-byte UTF-8 (e.g. emoji, accented text) *before* a comment-bearing annotation
- **When** the user activates that annotation's viewer row
- **Then** the caret lands exactly at the annotation's source position — the byte offset is converted to a character offset, so it is not displaced by the width of the preceding multi-byte runs

### 20.15 Editing annotations in the editor updates the list live
- **Given** the viewer is shown in edit or split mode
- **When** the user types a new `{>>comment<<}`, edits a comment's text, or deletes an annotation in the editor
- **Then** after the debounce the list gains, updates, or drops that row accordingly, and a still-present selected annotation keeps its selection despite surrounding edits shifting spans

### 20.16 Rapid navigations leave the document coherent, not desynced
- **Given** a long document whose annotations are scattered far apart, shown in preview or split
- **When** the user navigates to several entries in quick succession (selecting them by click or key) — before each navigation's scroll has settled — including far up-and-down jumps
- **Then** the document ends at the **last** selected annotation, with the selection and the scroll position agreeing — never parked at an earlier target while a different row is selected. Each new navigation supersedes any still-running scroll from a previous one, rather than the two fighting over the viewport (a superseded scroll must not keep pulling the view back to its stale target)

### 20.17 Creating, editing, or removing an annotation updates the list immediately, in every mode
- **Given** the annotations viewer is shown, in **any** view mode — including **preview-only**
- **When** the user adds an annotation, edits its comment, or removes it through the preview's own annotate affordances (the selection pop-up and the margin card's Edit/Remove)
- **Then** the list gains, updates, or drops that row **at once**, in the mode the change was made in — the user never has to switch mode, switch tab, or reload to see the list agree with the document, and the surrounding rows keep their order and selection (POLICY Derived-view CAM row 3, column A)

### 20.23 An annotation is written against the text the reader selected
- **Given** the create-annotation card open — in the preview or in the editor — over a selection the reader made
- **When** anything rebuilds the document or the preview's offset maps while the card is open: a fold toggle, an external reload, a theme or zoom re-render, an undo, a Replace All
- **And** the reader then commits the comment
- **Then** the annotation lands on **the text they selected**, or on nothing at all if that text is gone; it never lands on a different range
- **And** the comments the card offered back as the ones a commit would merge are the comments that commit actually merges — one reference, resolved the same way at both ends
- **Rationale** the captured offsets used to index the preview **buffer** and were resolved at Save against the render's source map, which every render and splice reinstalls wholesale (Document-Reference CAM row 8). The card is open across an unbounded number of main-loop turns — the reader is typing — which makes it the longest-held reference in the application, and its failure **writes into the document** rather than merely mis-positioning a view (ScrAP-187 is the same defect on the Remove/Edit path). The selection is therefore crossed into source space and anchored to its own text at the moment the card is raised, and resolved once, at the point the mutation is applied

### 20.18 Tab switch scrolls the annotations list to its selected row
- **Given** two tabs whose annotations lists are long enough to scroll, tab A with a selected annotation row that is not the first, and the shared annotations scroller left showing a different part of the list (e.g. after visiting a shorter list, or parked at the top)
- **When** the user switches to tab A
- **Then** the still-present selection is restored (20.11) **and** that selected row is scrolled into view — the highlight is never left correct-but-off-screen under a stale scroller position from the previous tab
- **And** restoring the selection still does not re-navigate (20.11); the list scroll is visual-only

### 20.19 Showing a sidebar pane hands the keyboard to its list
- **Given** the outline or annotations pane is hidden
- **When** the user shows it (View ▸ Annotations / F8, View ▸ Outline / F9, or the toolbar button)
- **Then** the keyboard focus moves into that pane's list, so the arrow keys drive it at once — a reader who asked for a pane in order to use it is given it, rather than having to Tab past the tab strip and the pane's own × to reach it
- **And** merely *reconciling* visibility — a tab switch, a session restore, the pane already being shown — never moves the focus; only the toggle does
- **And** hiding a pane does not move the focus either

### 20.20 Escape leaves the list without leaving the reader stranded
- **Given** the annotations list holds the keyboard focus, having opened an annotation's comment card
- **When** the user presses Escape
- **Then** the card is dismissed and the focus returns to the document pane (the editor in pure-edit mode, the preview otherwise), so Escape means the same thing here as it does in the card itself (§17.39)

### 20.21 The reader decides how the sidebar's height is shared
- **Given** both sidebar sections are shown, stacked outline-over-annotations
- **When** the user drags the divider between them
- **Then** the two sections take the shares the drag gives them, each still scrolling its own list; the divider **cannot take either section away** — it stops at a section's minimum height, so a section leaves the screen only by its own `win.outline` / `win.annotations` toggle and the toggle's state never disagrees with what is displayed (20.9)
- **And** hiding one section and showing it again returns to the divider position the reader chose, rather than resetting the split
- **And** with only one section shown there is no divider at all — that section fills the sidebar (20.9), and a window-height change is shared between the two rather than taken entirely from one
- **And** the state persists across app restarts — each window remembers its own divider position, restored with that window's session; it is stored as a *fraction* of the sidebar's height, so a window restored at a different height keeps the reader's ratio rather than a stale pixel count. A session predating the field, or one whose value is out of range, restores to the even split rather than to a jammed divider
- **And** only a divider the reader set is remembered: shrinking the window until a section reaches its minimum height moves the divider but does not overwrite the remembered split, and growing the window again brings the remembered ratio back

### 20.22 The annotations viewer's heading counts the annotations
- **Given** a document with annotations
- **Then** the viewer's heading reads "Annotations (N)" and follows adds, edits, removals, undo, reloads and tab switches
- **And given** a document with none, **Then** it reads "Annotations"
- **And given** a filter is applied (20.24), **Then** the heading still reads "Annotations (N)", counting every annotation; how many the filter shows is counted in the filter bar instead

### 20.24 The annotations list can be narrowed to comments matching typed words
- **Given** a document with many annotations, shown in the annotations viewer
- **When** the reader opens the viewer's filter from the search button in its header and types one or more words
- **Then** the viewer shows only annotations whose comment or quoted text contains every typed word, in any order, ignoring case, with partial words counting
- **And** the matching text is highlighted, the filter bar shows how many match out of the total, and an empty result is stated rather than left blank
- **And** navigating from a shown annotation keeps the filter, and clearing it restores the full list
- **And** adding, editing or removing annotations re-applies the filter to the updated list

### 20.25 A sidebar filter is reachable and dismissable from the keyboard
- **Given** either sidebar pane, shown or hidden
- **When** the reader presses that pane's filter shortcut
- **Then** the pane is shown if it was hidden, its filter opens, and the keyboard focus is in the filter box
- **And** from the box, Down moves into the list at its first match and goes there, as an arrow key in the list does; typing while the list is focused opens the filter with what was typed; Escape clears a non-empty filter and, on an empty one, closes the filter and returns the keyboard to where the filter took it from: to the document pane (editor or preview) when the filter shortcut was pressed there, so the reader's next keystrokes go to the document and not back into the filter; otherwise to the list, at the row the list highlights (or the list itself when nothing is highlighted) — without navigating or scrolling away from it
- **And** the search buttons and filter boxes have accessible names, the buttons' tooltips name their shortcuts, and the match count is announced to assistive technology

## 21. Crash forensics

> These rubrics cover what the application leaves behind when it dies. They exist
> because five recorded SIGSEGVs on the operator's machine left *nothing* that named
> the fault or the activity leading to it: no core dump (apport ignores an unpackaged
> binary), no symbols, and a log whose last line was hours stale. The deliverable is
> a report that answers "what was it doing" — the breadcrumb ring — not a backtrace.
> The reading here is diagnostic, not user-facing: nothing in §21 changes what the
> application does (21.11).

### 21.1 Every run leaves a persistent, self-identifying log
- **Given** the application launched by any means — desktop icon, terminal, file association
- **When** the process starts
- **Then** a log file in the user's state directory receives, as its first records, the application version, the build identity, the GTK runtime version, the active renderer, the process id and the start time — regardless of `RUST_LOG`
- **And** the records that reach stderr today keep reaching it, unchanged

### 21.2 The persistent log is bounded and keeps the recent past
- **Given** many runs, or one run that logs heavily
- **When** the state directory is inspected
- **Then** the log occupies a bounded amount of disk — capped size, a small fixed number of files retained — and it is always the *oldest* records that are discarded, never the current run's

### 21.3 Lifecycle events are recorded without turning on any switch
- **Given** a default launch, with no `RUST_LOG` set
- **When** a document is opened, saved, reloaded or closed; a tab or window closes; an external file change arrives; a file chooser opens
- **Then** each of those is recorded — with the path or tab it concerns — in both the persistent log and the in-memory breadcrumb ring, while stderr stays as quiet as it is today

### 21.4 A crash writes a report naming the fault
- **Given** the application dies of a native crash — on unix a fatal signal: segmentation fault, bus error, illegal instruction, abort, **or the breakpoint trap a GLib *fatal* log message dies of** (`g_error`, and any level promoted to fatal by a `G_DEBUG=fatal-*` flag or by `g_log_set_always_fatal`: GLib breakpoints rather than aborting on unix, so this death is a `SIGTRAP` and is no less a crash for it — `g_assert_not_reached()` is the lone abort; from GLib 2.87 on Linux it breakpoints only under a debugger and otherwise aborts, so there the same death is a `SIGABRT`); on Windows an exception nothing handled, on any thread and in any module (access violation, illegal instruction, breakpoint, stack overflow and the like), or `abort()`, which is how a GLib fatal message dies there (GLib breakpoints only under a debugger)
- **When** the state directory is inspected afterwards
- **Then** a crash report file exists whose first lines name the signal or exception code, the faulting address, the faulting instruction pointer with the module and offset it falls in, and 21.1's build identity
- **And** the process still terminates as it would have without the handler — on unix from that same signal, on Windows with the same exit code and still delivered to Windows Error Reporting; the handler reports and hands the fault on, it never swallows the fault or changes the exit status
- **And** an exception something goes on to handle writes no report
- **And** the one exception to "the same exit code" is a stack overflow on a Windows thread with no stack guarantee beyond the system's own (as GLib's workers are): after the overflow, Windows' own unhandled-exception path runs in the little stack left and can fault again, ending the process with an access violation (`0xc0000005`) instead of `0xc00000fd`, with or without the handler. Either code is the same death; the report, written before Windows' path runs, still names the stack overflow
- **And** a death no handler can run for (Windows `__fastfail`, how Rust's own abort ends a process) is named in the code as uncaught, not claimed covered; a panic ending that way has already written 21.7's report

### 21.5 A crash report says what the application was doing
- **Given** a crash report was written
- **When** it is read
- **Then** it contains the most recent recorded events in order, with timestamps — including any GTK/glib diagnostics the benign-noise filter demotes, since a demoted transient is still forensic context

### 21.6 A truncated report is still useful
- **Given** the crash handler itself faults while writing the report
- **When** the partial file is read
- **Then** the fixed header is already on disk: identity and fault first, breadcrumbs next, and the backtrace and module map last — so what survives is what matters most

### 21.7 A panic writes the same report and still unwinds
- **Given** a Rust panic
- **Then** a report of the same shape is written, naming the panic message and its source location, **and** the panic still unwinds normally — `Drop` runs, and the message reaches stderr exactly as it does today

### 21.8 A crash report is self-resolving without symbols
- **Given** the shipped binary is stripped, and the distribution's GTK carries no debug symbols
- **When** an investigator reads a report
- **Then** it records the load address of every module a recorded frame falls in, so a frame resolves to *module + offset* by arithmetic alone — no core dump, no symbol server

### 21.9 The next launch notices an unread report
- **Given** a crash report was written
- **When** the application is next launched
- **Then** it says so exactly once, naming the file — and a subsequent launch does not repeat it
- **And given** the machine's clock has since moved *backwards* (an NTP correction, a local-time RTC, a restored snapshot), so the new report's name sorts below one already announced
- **When** the application is launched
- **Then** it is still announced — "already announced" is a set the application remembers, never an inference from ordering

### 21.10 A report is safe to hand over
- **Given** any crash report
- **When** its contents are reviewed before sending
- **Then** it carries event names, file paths and application state — never document text, buffer excerpts or clipboard contents

### 21.11 The forensic machinery changes nothing else
- **Given** all of the above in place
- **When** the application runs normally
- **Then** no second glib log sink is registered, panics still unwind rather than abort, hot-path trace instrumentation stays off unless explicitly requested, and neither startup time nor any user-visible behaviour changes

### 21.12 A crash report is readable only by the user who ran the application
- **Given** a crash report on disk, however it came to exist — written by the panic hook, by the fatal-signal handler, or rewritten by one over the other's file
- **When** its permissions are inspected on a multi-user machine
- **Then** it is owner-only, because it carries breadcrumbs, file paths and session diagnostics
- **And** this holds for the *second* writer as well as the first: creating the file is what sets its mode, so a report that already exists must not keep whatever an earlier writer's umask gave it
- **But** on Windows, a copy with administrator rights the user's other programs lack changes no existing folder's permissions: it uses a state folder only if that is private already, and otherwise does without one and says so in its window

### 21.13 A flood of identical GTK/glib diagnostics does not bury a test run
- **Given** either GTK test harness (the libtest lib target or `gtk_suite.rs`'s main-thread runner) is running, with its collapsing glib log writer installed
- **When** the same `(level, domain, message)` is logged a very large number of times in a row (e.g. a non-terminating widget-dispose loop)
- **Then** the output is bounded — the first occurrence, printed exactly as GLib's own default writer would print it, followed by a small, fixed number of milestone lines ("previous message repeated N times") at powers of ten, and one closing summary with the run's true final count once a different record breaks it — never the raw, unbounded repeat count
- **And** a non-identical message is never folded into that run — it starts, and is shown as, its own first occurrence
- **And** the per-case wall-clock cap (`gtk_suite.rs`) remains the mechanism that ends a genuinely hung case; this rubric is about the VOLUME a flood produces before or during that cap, not a substitute for it

### 21.14 A flood of identical GTK/glib diagnostics does not fill the log or crowd out the breadcrumb ring
- **Given** the application's own `logging::forward` bridge, running normally
- **When** the same `(level, domain, message)` is logged a very large number of times in a row
- **Then** the persistent log and the crash-forensics breadcrumb ring receive the same bounded shape as 21.13 — the first occurrence, bounded milestone summaries, and one closing summary — rather than one record per repeat
- **And** a demoted benign-GTK-startup transient (21.5) is demoted and forensically recorded the same way whether it is the first occurrence or a later milestone/closing summary of the same message, since a summary line still names the original message text
- **And** a level `RUST_LOG` would not display at all contributes nothing to a milestone or closing summary — collapsing never manufactures visible output for a level nothing asked to see
- **And** two different messages interleaved never collapse into one another's run, and neither run's count is ever attributed to the other

### 21.15 Text from the network cannot fill the log or misstate it
- **Given** something to log about a request over the network: the address asked, what the server sent, or what a library says of either
- **When** it is logged
- **Then** the log holds a short excerpt on the line it belongs to, with control characters, line breaks and characters that reorder text shown as codes

### 21.16 The log and the crash reports follow the state folder
- **Given** a running copy whose state folder changes
- **When** it moves its diagnostics to the new folder
- **Then** later records go to a log there, and a panic or a fatal fault afterwards writes its report there
- **And** a crash during the move still writes a whole report, in one folder or the other
- **And** when a log cannot be opened in the new folder, the old one goes on being written, the failure is logged, and reports stay where they were

---

## 22. Crash recovery (swap files)

An unclean exit — a SIGSEGV, an OOM kill, a power loss — must no longer discard
every unsaved edit. The mechanism is a periodic full-content **swap file** per
document whose buffer is at risk, governed by one rule that the rubrics below are mostly
restatements of: *a swap file exists for a document if and only if closing it would
prompt to save* — it is dirty, or its file was deleted or truncated (15.22), so the
buffer holds the only copy.

### 22.1 Unsaved edits survive an unclean exit
- **Given** a document with unsaved edits open in a tab
- **When** the application dies uncleanly and restarts
- **Then** the tab comes back with the pre-crash buffer content and still marked as having unsaved changes — the user's file on disk is untouched
- **And** the outline and the annotations list show the recovered text, never the file on disk

### 22.2 Discarding unsaved work discards its recovery data with it
- **Given** a dirty tab whose content has been snapshotted
- **When** the user closes it and chooses to discard the unsaved changes
- **Then** the recovery data for that document is gone immediately, so a later launch never resurrects work the user explicitly threw away
- **And** because every dirty tab leaves by this route or by being saved, a cleanly quit session leaves nothing to recover at all

### 22.2a A close that is called off protects the discarded tab again
- **Given** a window with two unsaved documents, both snapshotted, being closed
- **When** the user chooses Discard for one and then Cancel for the other
- **Then** both documents are still open and unsaved, and both come back after a crash, with no further typing needed

### 22.3 Saving removes the document's recovery data
- **Given** a dirty document that has been snapshotted
- **When** the user saves it, including under a new name
- **Then** no recovery data remains for that document

### 22.4 Editing back to the saved content removes the recovery data
- **Given** a dirty document that has been snapshotted
- **When** the user undoes or edits until the buffer matches what is on disk
- **Then** no recovery data remains — the same outcome as saving, reached without any path being taught about undo

### 22.5 Never-saved documents are recovered too
- **Given** an untitled buffer with typed content and no file path
- **When** the application dies uncleanly and restarts
- **Then** its content returns in a tab identified as a recovered untitled document, carrying no path — so a later save cannot silently write it somewhere

### 22.5a A recovered document takes the place of the blank tab the start opened
- **Given** an unclean exit left unsaved work, and no saved session to come back to
- **When** the application starts with no file named
- **Then** the window holds the recovered documents only, without a blank Untitled tab beside them
- **And** a blank tab the user has already typed in, or one that came back with a saved session, stays

### 22.6 A document the session did not restore is still recovered
- **Given** an unclean exit that landed between the snapshot and the session record, so the restored layout does not contain the document
- **When** the application restarts
- **Then** the document is still recovered into a tab, because what is recovered is decided from the recovery data itself and never from the session record

### 22.7 A file changed on disk since the crash does not apply silently
- **Given** a recoverable document whose file on disk has changed since the crash
- **When** the application restarts
- **Then** the content is still recovered, and the user is shown the same external-change conflict prompt an ordinary outside edit raises (§5) rather than a second prompt built for this case
- **And** that prompt is on screen first: the recovery notice (22.8) waits behind it and returns once the conflict is answered, never covering it
- **And** a Save made before the user has reloaded asks before overwriting the file, as 5.2 does — the recovered work was made against the file as it was before the crash, so the newer file is never overwritten unasked
- **And** a recovered tab that is not the one in front is marked as changed on disk and shows the prompt when the user reaches it, as any background change does (15.13)
- **And** a file deleted since the crash is reported as deleted (3.4), never as changed, and no reload of it is offered
- **And** that holds for a file that was empty, while a document opened by a name that never had a file is not reported as deleted

### 22.8 Recovery is visible, and an empty recovery is silent
- **Given** an unclean exit that left recoverable documents
- **When** the application restarts
- **Then** each recovered tab shows a dismissible notice naming when the recovered changes were captured, and the window's status bar reports how many of its documents were recovered
- **And** a recovered document whose file was deleted shows one notice at a time: the deletion prompt first (3.7), then the recovery notice once that is dismissed
- **And** a recovered tab that is not in front shows its unsaved marker in the tab strip at once, not only when it is selected
- **And** a window that recovered nothing shows neither — never "Recovered 0 documents"

### 22.9 Recovery is applied first and reversible second
- **Given** a recovered tab showing its notice — the content is already restored, the user was not asked first
- **When** the user chooses to discard the recovery
- **Then** the tab reloads from disk, becoming clean and showing the on-disk content, and no recovery data remains for it
- **And** if its file no longer exists, the tab closes instead, without a question; a window's only tab leaves a blank one in its place

### 22.9a Discarding the recovery of a never-saved document discards its text
- **Given** a recovered untitled document showing its notice
- **When** the user chooses to discard the recovery
- **Then** the recovered text is gone, the tab is untitled still, showing the page it was opened on without unsaved changes, and no recovery data remains for it

### 22.10 A foreign file in the recovery location is left strictly alone
- **Given** an unrelated file sitting where recovery data is kept
- **When** the application starts and scans
- **Then** the file is ignored and logged, never parsed as recovery data and never deleted
- **And** the same holds for recovery data of ours that is too damaged to read: it is kept, because it may be the only surviving copy of the user's work

### 22.11 Recovery data identifies its own document without help
- **Given** one document's recovery data alone, with no session record available
- **When** it is read
- **Then** it states which file it belongs to, whether that document was untitled, and when it was captured
- **And** this holds even for a path containing a newline or a line resembling the format's own delimiter, which must round-trip byte-identically rather than truncating the recovered document

### 22.12 Typing is never interrupted, and leaving the pane commits at once
- **Given** a document being edited
- **When** the user types continuously
- **Then** the interface never stalls waiting for recovery data to be written, and a snapshot still happens at a bounded maximum interval rather than being starved indefinitely by the continuous typing
- **And** when the user's attention leaves the editor instead — switching view mode, opening a menu, moving to another window or another application — the snapshot is taken immediately rather than waiting out the pause timer

### 22.13 Recovery data is private to the user
- **Given** any document, including one the user has made readable only by themselves
- **When** its content is snapshotted
- **Then** the snapshot is readable only by its owner, from the moment it is created
- **And** on a platform whose privacy mechanism is not POSIX mode bits, the containing directory carries it instead (as §21.12 already requires of crash reports)

### 22.14 A second running instance's recovery data is not taken
- **Given** two instances running, each with dirty documents
- **When** one of them starts up and scans for recoverable documents
- **Then** it leaves alone anything a confirmed live instance owns
- **And** an instance left open while another one was updated is as live as any other: it goes on with its documents and unsaved changes, and the updated copy opens none of them as recovered
- **And** where liveness cannot be confirmed, it recovers rather than skipping — a duplicated tab is recoverable, silently abandoned work is not

### 22.15 A failed snapshot is reported on both surfaces
- **Given** recovery data cannot be written (out of space, quota exhausted, no file descriptors)
- **When** a snapshot is attempted
- **Then** the affected tab shows a notice and the window's status bar reports it, saying the safety net is off — not that the document failed to save, which is untrue and alarming
- **And** it reports the transition, not every retry: a persistent failure does not emit a notice every few seconds, and the notice clears on the first success

### 22.16 Two windows on the same file recover independently
- **Given** the same file open in two windows with different unsaved edits
- **When** the application dies uncleanly and restarts
- **Then** both sets of edits are recoverable — neither overwrote the other's recovery data
- **And** they are recovered into *separate* tabs: two unsaved buffers for one path are two documents, so the second must never be applied over the first (22.17's correlation by path stops at the first tab it claims)
- **And** this holds on a bare relaunch whose restored session already carries one of the two in a tab, whichever order the recovery data is found in: the restored one comes back in that tab, the other in a tab of its own, and neither is left unreachable

### 22.17 Reopening the crashed document by name recovers into that tab, not a second one
- **Given** an unclean exit left unsaved work in a document
- **When** the user restarts by **opening that file again** — an Explorer double-click, a command-line argument, a desktop-file association, `xdg-open` — rather than by a bare relaunch
- **Then** the work is recovered into the tab that file opened, and the window holds **one** tab for it, not a clean one beside a recovered one the user has to tell apart
- **And** this holds however the two paths are spelled — a relative argument, a symlink, `..`, or a different letter case where the filesystem is case-insensitive — because the same "is this the same file?" rule governs here as governs re-opening an already-open document (8.2/15.16)
- **And** an untitled recovery is never correlated this way: it names no file, so it always comes back in a tab of its own

### 22.18 A document whose file was deleted or truncated is protected even with no unsaved edits
- **Given** an open document with no unsaved edits whose file has been deleted (3.4) or truncated (3.5), so the buffer holds its only copy
- **When** the application dies uncleanly and restarts
- **Then** the content comes back marked unsaved, as any unsaved work does (22.1), and the file on disk is left as it was
- **And** the recovery data goes away as soon as the file is restored — by a Save, a Reload, or the file reappearing with the content last loaded (3.6)

### 22.19 Recovery data that matches the file is not recovered, and does not outlive the launch
- **Given** recovery data whose content is exactly what the file on disk now holds — for example a 22.18 snapshot whose file came back unchanged before the next launch
- **When** the application starts
- **Then** nothing is recovered for it: no tab is opened for it, no notice or recovered count mentions it, and its recovery data is removed
- **And** recovery data that leaves its tab with no unsaved changes once applied is removed and goes unannounced the same way, so no later launch can restore that content over a file that has since changed

### 22.20 Two running instances never share one document's recovery data
- **Given** two instances running against one state directory that each restored the same saved session, so both hold a tab with the same document id
- **When** both have unsaved edits in that tab and write their recovery data
- **Then** each has a recovery file of its own, and after both are force-killed a relaunch recovers both edits
- **And** the instance that writes second finds the first's file at the name it would use, owned by a running instance, and takes a fresh document id for that tab rather than replace it; a file whose owner is not running, or is this instance's own, is replaced as ever
- **And** where liveness cannot be confirmed (22.14) the file is replaced, as there — the duplicated-tab outcome is the lesser loss

### 22.21 The system closing the application loses nothing that was typed
- **Given** documents with changes that have not been saved, however recently they were typed
- **When** the system closes the application by itself: the user signs out, the computer shuts down or restarts, or an installer closes it
- **Then** all of the documents come back at the next start as they were at that moment, still marked as having unsaved changes
- **And** only their recovery data is written: no file of the user's is saved without their consent
- **And** the application does not hold up the sign-out with a question
- **And** an update that was about to be installed is not installed

## 23. Back / Forward navigation history

The browser gesture, applied to documents: a per-window history of *which
document was being read*, walked with the same keys and mouse buttons a web
browser uses. One rule underlies every rubric below: **a history entry is
created by an act of navigation, and traversing history is not one of them.**

### 23.1 Back returns to the document that was being read before
- **Given** a window in which the reader has moved from one document to another — by clicking a tab, by the Next / Previous Tab shortcuts, by picking one from View ▸ Documents, by following a link, or by opening a file
- **When** the reader invokes Back
- **Then** the document that was active *before* that move becomes active again, and the window is otherwise unchanged — no document is reloaded, re-rendered from disk, or has its own scroll position disturbed by the traversal

### 23.2 Forward returns to where Back was invoked from
- **Given** the reader has gone Back at least once and has not navigated since
- **When** the reader invokes Forward
- **Then** the document Back left is active again — Back and Forward are exact inverses over an unchanged history

### 23.3 Traversal does not itself become history
- **Given** any history
- **When** the reader goes Back and Forward repeatedly
- **Then** no new entries accumulate: the reachable set of documents is the same after ten traversals as after none. A history mechanism that recorded its own traversals would make Back stop being an escape route — the failure this rubric exists to prevent

### 23.4 A new navigation discards the forward trail
- **Given** the reader has gone Back one or more times, so a forward trail exists
- **When** they then navigate somewhere new instead of going Forward
- **Then** the forward trail is discarded and Forward is unavailable — browser semantics; the trail described a future the reader has now declined

### 23.5 Both commands are available on every surface, and greyed out when they lead nowhere
- **Given** a window
- **When** the View menu and the toolbar's view section are inspected
- **Then** Back and Forward appear in both, each driven by the one action that also carries the keyboard and mouse bindings, and each insensitive exactly when there is nothing in that direction — at the oldest entry Back is greyed out rather than wrapping around to the newest (deliberately unlike Previous Tab, which cycles: a history has ends, a ring does not)
- **And** their sensitivity is correct immediately after every event that can change it — a navigation, a traversal, a tab closing, a tab moving to another window — never only after some later unrelated interaction

### 23.6 The browser's own inputs work
- **Given** a window with history in both directions
- **When** the reader presses Alt+Left / Alt+Right (Cmd+[ / Cmd+] on macOS — see below), or the dedicated Back / Forward keys a keyboard may carry (`XF86Back` / `XF86Forward`), or the two thumb buttons a mouse may carry (which GDK reports as buttons 8 and 9 on X11 and Wayland, and as 4 and 5 on Windows and macOS)
- **Then** each drives the same navigation as the menu item — one action, several inputs, no per-input behaviour
- **And** the keyboard bindings appear in the Keyboard Shortcuts window; the mouse buttons deliberately do not, that window describing keys
- **And** after a thumb button, the pointer works as it does after any other click: the cursor over a link is the link cursor, and the first click on a link follows it. On X11, GTK keeps a pointer grab after a thumb-button release, so the app releases it. Doing so does not change the keyboard focus, any selection in the editor or preview, or a selection in a table cell
- **And** on macOS, Back/Forward's keyboard binding is Cmd+[ / Cmd+] — Safari and Finder's own spelling — rather than Alt+Left/Right: measured **on Quartz**, that keystroke was never actually reachable for Back/Forward from a focused editor to begin with there (`GtkSourceView`'s own `move-words` word-transposition binding wins the same key first — TDD §4.13; the opposite is measured on Win32 and X11, where this accelerator wins and `move-words` never fires, so the ordering is a property of the backend and not of the toolkit — ScrAP-311), but every native macOS text field still binds Option+Left/Option+Right to word navigation, and Back/Forward has no more business contesting that key than `move-words` does. `XF86Back`/`XF86Forward` and the two thumb buttons are unaffected — the same input on every platform

### 23.7 History is per window and never crosses between them
- **Given** two windows, each with its own history
- **When** Back is invoked in one
- **Then** only that window's active document changes; the other window's history and active document are untouched, and no traversal ever activates a document living in a different window

### 23.8 A document that leaves the window leaves its history
- **Given** history entries for a document that is then closed, or moved to another window
- **When** the reader walks the history afterwards
- **Then** it behaves as though that document had never been visited: no traversal activates it, no traversal is a visible no-op standing in for it, and Back becomes insensitive rather than appearing to be available while having nowhere to go
- **And** landing on a neighbouring document *because* one was closed is not itself a navigation — closing a tab must not push the tab it exposes onto the history

### 23.9 Internal page switches the reader did not ask for are not navigations
- **Given** an operation that switches tabs on the reader's behalf in order to show them something about each — Save All prompting for each untitled document, Close Other Tabs prompting per unsaved document, session restore selecting the tab that was active last launch, startup crash recovery revealing a recovered document
- **When** the operation finishes
- **Then** the history is as it was before it started (save for anything the reader genuinely navigated to), and Back does not replay the tour

### 23.10 History is a session-local, bounded convenience
- **Given** any amount of navigation
- **When** the window is closed and a later launch restores the session
- **Then** the restored window starts with no history — Back and Forward are insensitive, and the restored active document is the only thing in it
- **And** within a session the history is bounded (oldest entries are dropped past a fixed depth), so a long reading session cannot grow it without limit

### 23.11 Following a link to a section of the same document is a navigation
- **Given** a document that links to its own headings — a table of contents, a cross-reference, or the outline sidebar listing them
- **When** the reader follows one of those links, or activates an outline row, while that document is already the active one
- **Then** the preview scrolls to that heading **and** a history entry is recorded: Back becomes available even though the active document never changed, and the tab strip's selection never moves
- **And** the same holds for the *arrival* of a cross-document fragment link (§19.10): the target document is recorded with the heading it was opened at, so Forward re-lands on the heading rather than on wherever that tab happened to be sitting
- **And** the viewport movements that are **not** navigations record nothing — the split-pane scroll sync, and the reading-position restores of the [Reading-Position Preservation CAM](CAM.md#reading-position-preservation-cam--events-that-perturb-a-text-pane-viewport). An outline activation is a navigation in every view; 23.15 covers the editor-only view. Find's jumps to a match are navigations (23.16)

### 23.12 Back returns to where the link was followed from
- **Given** the reader followed such a link
- **When** they invoke Back
- **Then** the viewport returns to the position they were reading at **when they clicked** — not to the top of the document, and not to wherever the entry was originally created for — and Forward returns to the heading. The active document is not changed, reloaded or re-rendered by either press
- **And** that holds when the position they clicked from *was* the top of the document, which is where a reader following a table of contents at the head of the file always is: Back scrolls back up to it, rather than treating "already at the top" as nothing to restore and leaving the reader on the section they asked to leave (GEP-53)
- **And** for a document the *link itself opened*, the position Back returns it to is its **top** — the reader arrived there and never chose a position in it, so it must not be thrown to the document's end or left sitting on the section it opened at (GTK4Rs/AP-263)
- **And** re-following the link for the section the reader is already in moves the viewport but adds no entry, so Back never needs two presses to leave a place reached once

### 23.13 Sections and documents are one history, in the order they happened
- **Given** a reader who has moved both between documents and between sections within them
- **When** they walk Back
- **Then** the two kinds of navigation interleave in the order they occurred: a step that crosses a document boundary switches tabs, a step within one document does not, and neither kind is skipped or reordered because of the other
- **And** the bound of 23.10 counts both, so a long walk through one document's own sections cannot grow the history without limit

### 23.14 A section the document no longer has is not a stop
- **Given** history entries naming headings, and the document is then reloaded or edited so some of those headings no longer exist
- **When** the reader traverses
- **Then** an entry whose heading is gone falls back to naming *just that document*: the traversal still activates it and leaves its viewport exactly where the reader left it — the same silent outcome §19.12 gives a link whose fragment matches nothing, never a jump to the top, which would destroy a reading position the reader never offered up
- **And** an entry that falls back to the document the reader is *already* on is not a stop at all — the traversal continues to the next place, and Back reports itself insensitive rather than remaining available with nothing perceptible behind it
- **And** the commands' sensitivity always agrees with what a traversal will actually do: Back is never reported available on the strength of an entry that has already gone stale, whichever way the document was rebuilt — an in-place re-render or a wholesale one (23.5)

### 23.15 Back and Forward work in the editor-only view
- **Given** the editor-only view
- **When** the reader activates an outline row
- **Then** the caret moves to that heading, a history entry is recorded, and Back becomes available
- **And** Back returns the editor to where the reader was when they clicked: the same text at the top of the editor, and the caret where it was; Forward returns to the heading. Neither press edits the document, adds an undo step, or records history of its own (23.3)
- **And** that holds when the reader clicked from the top of the document: Back scrolls back up to it (GEP-53)
- **And** activating the heading the caret is already on adds no entry
- **And** an entry is honoured in whichever view is showing when it is traversed: a heading entry lands on that heading; a position recorded in the editor opens the preview at the same place in the document, and a position recorded in the preview opens the editor at it — the carry-over a view switch already makes
- **And** a heading the document no longer has is handled as in 23.14 in every view, judged in the editor-only view against the document's own text

### 23.16 Each jump to a search match is a navigation
- **Given** the reader is searching with Find or Find & Replace, in any view
- **When** they move to a match with Find Next, Find Previous, Enter or Shift+Enter in the find field, or a replace that moves on to the next match
- **Then** a history entry is recorded for that match, and Back returns to the previous match, or, from the first match, to where they were reading before the search
- **And** Forward returns to the match Back left
- **And** when Back or Forward lands on a match the find field still finds there, that match becomes Find's current one, marked as a step would mark it, so the next Find Next goes to the match after it and Find Previous to the one before; when the search has changed or the match is gone, Find carries on from where it was, and neither case records history (23.3)
- **And** a jump that lands on the match the reader is already on adds no entry
- **And** each match is its own entry wherever it sits: two matches in one table are two entries, and Back or Forward onto a match in a table scrolls to that match's cell, not to the table's top; where the reader was before the search is where they were however they got there — the wheel, the scrollbar or the page and arrow keys — and to the row they were reading when that was inside a table
- **And** in the side-by-side view, a reader who was reading the editor (the pane they last scrolled or clicked in) returns to the editor's line at the top and its caret, as in the editor-only view, with the preview following
- **And** typing in the find field, which only highlights the matches, records nothing, and neither does Replace All
- **And** a match's entry is a position in the document, so an edit between the jump and the Back press can shift where it lands by the edited amount, as a reading position does (Document-Reference CAM row 6)

## 24. Renaming an open document

Changing the *name* of the file a tab is reading, in place. The category is not
"rename" but **a document's identity changing while the document is open** — the
same category as the first save of an untitled buffer and as Save As — and the
rule underlying every rubric below is that **a path change is not a content
change**: it must not touch the buffer, the baseline, the dirty flag, the undo
stack, the reading position or the rendered preview, and must not re-read the
file.

Scope is deliberately narrow: the filename only, within the document's own
directory. Moving a document to another directory is a different command with a
different answer (it would invalidate the relative-resource base that resolves
images and local links) and is not this feature.

### 24.1 A clean, titled document can be renamed in place
- **Given** a saved document with no unsaved changes
- **When** the reader chooses Rename and supplies a new filename
- **Then** the file on disk carries the new name **in the same directory**, the old name is gone, and the bytes are unchanged

### 24.2 The rename is not an edit
- **Given** a document that has just been renamed
- **Then** the document stays clean, and the buffer, the reading position, the undo history and the rendered preview are all exactly as they were — no re-read of the file occurs, and no re-render is triggered
- **And** no crash-recovery snapshot is created or orphaned by the rename. A clean document has no snapshot, so this is a no-op *by position in the lifecycle* rather than by exemption — recorded because it is the kind of premise a later change silently invalidates, and it ends the moment rename is permitted on a dirty document

### 24.3 Every surface that names the document follows
- **Given** a renamed document
- **Then** the window title, the tab label, the tab tooltip, the View ▸ Documents menu item and the toolbar Documents combo all show the new name — immediately, and without the reader taking any other action

### 24.4 Live reload follows the file
- **Given** a renamed document
- **When** something else writes to the **new** path
- **Then** the change is picked up exactly as it was before the rename
- **And** re-creating a file at the **old** path changes nothing about this document — it is not reloaded from it, and its tab is not badged on account of it

### 24.5 A rename does not look like a deletion
- **Given** a clean document being renamed
- **Then** no "File deleted on disk" notice appears, the tab gets no ⚠ deleted-backing badge, and Save does not become enabled — the rename removes the old name from the directory, and none of that may surface as though the reader's file had been lost

### 24.6 Rename is unavailable when it cannot be correct
- **Given** a document that is untitled, or has unsaved changes, or whose backing file is known to be gone, or has a write in flight
- **Then** the Rename command is insensitive — in every view mode and on every surface at once, so no surface offers a rename the others refuse

### 24.7 An existing file is never overwritten
- **Given** a directory already containing a file of the chosen name
- **When** the reader confirms the rename
- **Then** the rename is refused, the reason is reported, and **both** files are untouched — the document keeps its old name and the other file keeps its contents

### 24.8 A vanished source is reported, not papered over
- **Given** the document's file has been deleted since the command was enabled
- **When** the rename is attempted
- **Then** it is refused and reported, the document is marked as having lost its backing file, and Save becomes available so the reader can re-create it — the same state the file monitor's own deletion handling produces, reached by the same code

### 24.9 A name that cannot be a filename is refused before anything happens
- **Given** the rename dialog
- **When** the reader types a name that is empty, `.`, `..`, contains a path separator, or is otherwise not a legal filename on this platform
- **Then** the confirm control is insensitive and the reason is visible in the dialog — the refusal happens *before* the filesystem is touched, never as an error afterwards

### 24.10 Changing only the letter case is a rename, not a collision
- **Given** a document named `notes.md`
- **When** the reader renames it to `Notes.md`
- **Then** the rename succeeds and the file carries the new capitalisation — on a case-insensitive filesystem exactly as on a case-sensitive one, the destination being the source rather than a different file

### 24.11 Renaming from the tab strip acts on the tab that was right-clicked
- **Given** a window with several tabs
- **When** the reader right-clicks a tab that is **not** active and chooses Rename
- **Then** that tab's document is the one renamed, and the reader is shown it — never whichever document happened to be active

### 24.12 The rename cannot be aimed at the wrong document
- **Given** the rename dialog is open for one document
- **When** the reader switches tabs, or another operation on that document completes, while the dialog is open
- **Then** the rename still applies to the document it was invoked for — the subject is resolved once, when the reader acts, and carried across the dialog and the filesystem call rather than re-asked afterwards

### 24.13 The new name is a name the directory actually holds
- **Given** a completed rename on a filesystem that stores a spelling other than the one it was given
- **Then** the tab, the title and the re-attached file monitor all use the **stored** spelling — not the requested one, which names no directory entry
- **And** where the directory does hold the requested spelling it is used unchanged; another name for the same file, such as a hard link beside it, is not a spelling correction
- **And** a rename that succeeded is never reported as failed because this follow-up read failed

### 24.14 A document stranded by a crash mid-rename comes back
- **Given** a case-only rename, which is two steps, interrupted between them — the document is under neither its old name nor its new one
- **When** the old path is next opened
- **Then** the document is found with its content intact, rather than reported missing with an offer to create a blank one over it
- **And** the rename is not replayed, and nothing is moved when the document is present, when more than one candidate matches, or for a file that is not this app's own debris
- **And** the recovery is silent — the reader is left in exactly the pre-rename state, so there is nothing to announce, accept or discard (ratified; the reasoning is ANTI-PATTERNS #272)

## 25. Exporting a document

Producing a presentation artefact — **HTML** to share, **PDF** to record — from the
document the reader has open. The category is a **second consumer of the same
document**, not a second renderer: an export is a function of the document *source*
and the same normalised event stream the preview is built from, never of the preview
widget. That is what makes it hold on a tab that was never rendered, in any view
mode, on an unsaved buffer, with no display.

Two constraints underlie every rubric below. **What leaves the application is opened
by software this project neither controls nor sandboxes**, so every containment
decision the preview makes is inherited and never relaxed — an export widens what is
*rendered elsewhere*, never what is *trusted*. And **one pipeline feeds both sinks**,
so a rubric that names one construct names it for HTML and PDF alike; where the two
genuinely differ, the rubric says so.

Rubrics 25.16 – 25.24 are the PDF sink (phase 2). They are authored here rather than
at phase 2's start so they describe what the sink must do rather than what it ended
up doing.

### 25.1 An exported HTML file exists and opens
- **Given** a document open in any view mode
- **When** the reader chooses File ▸ Export ▸ HTML and confirms a destination
- **Then** one self-contained HTML file is written at that destination, and it opens in a browser showing the document as the preview shows it

### 25.2 A never-rendered tab exports identically
- **Given** a deferred tab that has never built a preview — restored but not activated, or a window in edit-only mode
- **When** the reader exports it
- **Then** the output is identical to the same document exported after it has been rendered — the export never depends on what the reader did beforehand, and never builds a preview in order to succeed

### 25.3 Every construct exports as the preview shows it
- **Given** a document exercising every construct in the Document Rendering CAM's construct list, in each of its contexts — top level, table cell, block quote, ordered / unordered / task-list item, and nested lists
- **Then** each appears in the export with the content and structure the preview gives it — none silently omitted, none doubled
- **And** a construct that renders through more than one widget shape in the preview (a table cell is a link button when its whole content is a link and a label otherwise) exports the same either way — the shapes are indistinguishable to a reader, so they must be indistinguishable in the artefact
- **And** a **list item's content stays one paragraph**: an item holding several inline runs — text, inline code, a link, a soft break — is one block, not one block per run. A *tight* item's content reaches the exporter as bare inline events with no paragraph around it, unlike a loose item's, so the two arrive differently and must leave identically. **The fixture must give an item two or more inline runs**: with a single run the broken and correct paths produce the same output, which is why this went unnoticed until a real document was exported
- **And** a list **mixing** task items with plain ones exports **every plain item's marker** — a bullet or number, exactly as the preview draws it in the gutter. Deciding "does this LIST contain a task" and "does this ITEM need its own marker suppressed" are different questions; answering the second with the first strips the marker from every item once any one of them is a task, and that failure has **no on-screen symptom** — the preview is unaffected because it draws markers per item — so only comparing an exported file against the preview catches it
- **And** a section that begins a task item keeps its body inside it, whatever its summary holds: emphasis or a link that opens in the summary and closes after it leaves its words, and ends nothing around it

### 25.3c All of a list item begins at one edge
- **Given** a bulleted, numbered or task item, at any depth and in a quote, whose text wraps to a second line and which holds more than its first line: another paragraph, a code block, a quote or a list of its own
- **When** it is exported to HTML or to PDF
- **Then** its first line, the wrapped one and everything below them begin at one left edge, and the item's bullet, number or box stands to the left of that edge, as in the preview
- **And** items of different kinds in one list share that edge; no marker is written over the text, and none stands in the page's margin of a PDF

### 25.3d A task's box in a PDF is text, ticked or not
- **Given** a document with ticked and unticked tasks, nested, in a quote and in a collapsible section, under a theme that states no box or tick of its own, on a computer with any set of fonts
- **When** it is exported to PDF
- **Then** each box is drawn in the colour of the text beside it, or the theme's colour for task markers, never as a coloured picture, and a ticked box and an empty one have the same size and stand at the same height
- **And** selecting a task and copying it gives `☑` or `☐`, a space and the task's text

### 25.3e A theme's own list marker stands clear of the text on an exported page
- **Given** a theme that draws its own characters for bullets or numbers, and a document with such lists, nested and in a quote
- **When** it is exported to HTML
- **Then** every such character stands clear of the item's first letter by about the gap it has in the preview

### 25.4 Raw HTML is dropped exactly as the preview drops it
- **Given** a document containing `<script>`, `<iframe>` and `<div>`, and a `<picture>` / `<source>` / `<img>` group
- **When** it is exported
- **Then** the export contains no `<script>`, `<iframe>` or `<div>` — neither executable nor escaped into visible text, since escaping would put text on the page the preview never showed
- **And** the `<picture>` group yields exactly one image, its `src` having passed the same containment gate the preview applies
- **And** the permitted element set is read from the single place the preview's scanner reads it from; a second copy of that set on the export path is a defect, not an implementation detail

### 25.4a A link's destination reaches the artefact only if the artefact's reader may follow it
- **Given** a document whose links cover every combination of scheme (`https`, `mailto`, relative, `javascript`, `data`, `file`) and fragment (absent, present, present-but-commented-out as in `javascript:alert(1)//#x`)
- **When** it is exported
- **Then** only an allowed external scheme or a genuinely relative reference keeps its destination; every other link is emitted as its text alone, keeping the reader's words and dropping the destination
- **And** the decision is made by one predicate that every serialising sink asks, never by a disjunction whose second limb was written for a different question — a fragment-extractor documents a schemeless precondition it does not enforce, and reading `Some` from it as permission is what admitted `javascript:` into an artefact
- **And** the relative limb is a **positive allowlist** — the destination must look like a relative reference — never "relative" inferred from "our scheme parser did not recognise this". An inference there inherits every disagreement between our parser and the reader's: ours implements RFC 3986 §3.1, the reader's strips leading control characters and spaces and removes every tab, line feed and carriage return anywhere in the URL *before* parsing a scheme, so a destination we reject as malformed is one the reader repairs and runs
- **And** a protocol-relative destination (`//host/path`) is refused: it is not a relative reference, it inherits the artefact's scheme, and from a locally-opened export that is a filesystem fetch — on Windows, a UNC path reaching a remote share
- **And** the fix for a disagreement of this kind is never a list of the characters that were measured; the class is *two parsers disagree*, and a blacklist closes the payloads someone happened to try
- **And** the guard test is parameterised over scheme × fragment-presence, because one that fixes either axis passes on the vulnerable implementation

### 25.5 The export is of the buffer, not the file
- **Given** a document with unsaved changes, or an untitled buffer never written to disk
- **Then** the Export command is enabled, and the artefact carries the buffer's current text — not the bytes on disk, and not nothing

### 25.6 Cancelling the destination chooser is a clean no-op
- **Given** the destination chooser open
- **When** the reader cancels it
- **Then** no file is created or modified anywhere, and no notice is raised

### 25.7 A failed write reports and leaves nothing behind
- **Given** a destination in a read-only directory, or a filesystem with no space
- **When** the export is attempted
- **Then** the failure is reported to the reader, and no partial, empty or temporary file is left at or beside the destination
- **And** on Windows a destination whose filename is a Windows device name (`nul.pdf`, `com9.html`, the names 1.4a lists) is refused from its name before anything is staged, by either sink: the notice reads "Export failed —" and names the device, and nothing is left in the folder. Unscreened, the PDF sink staged its temp on the device itself — the temp's name begins with the device's — and its publish failed as a bare "Incorrect function."

### 25.8 The export survives its host going away
- **Given** an export write in flight
- **When** the tab is closed, the document is reloaded, or the window is closed
- **Then** the artefact is written completely and correctly to the destination the reader chose, nothing is lost or corrupted, and no tab is resurrected by the completion
- **And** the outcome notice is reported against the status stack the export was started from, never one re-resolved when the write lands

### 25.9 The export is themed, never literal
- **Given** any installed reading theme
- **When** a document is exported to HTML
- **Then** every colour, typeface and decoration metric in the artefact resolves through the theme engine from the **active reading theme** — a literal styling value anywhere in either sink is a defect
- **And** the PDF resolves through the same engine against the **System theme's light resolution** by default, paper having no dark mode; "default to System-light" is a resolution request, not a licence for a literal
- **And** the PDF sink expresses **every** key the other two surfaces express, not four of five: a heading's ink and face as well as its scale, weight, band and rule; the mark ink; both code fills; and the three metrics — list step, list-item gap, and the gap between a quote's bar and its text — which were `INDENT_PT`, `BLOCK_GAP_PT` and "whatever the bar's own width happened to be"
- **And** a design-time **pixel** metric reaches the page converted to **points**, never read as a point count

- **And** a design-time PIXEL metric is converted to points before it reaches the page, EVERY key without exception: the unit error is coherent per key, so a sink that converts some and not others looks correct from whichever key a reader checks
- **And** an embedded sprite's payload appears in the artefact ONCE per distinct image, however many constructs use it — a payload emitted per USE is linear in the document's length and turns one 512 KiB image into hundreds of megabytes of HTML
### 25.10 The default filename cannot destroy the source
- **Given** a document named `notes.md`
- **When** the destination chooser opens for either target
- **Then** the name it proposes is `notes.html` or `notes.pdf` — the document's **stem** plus the target extension, never the document's filename
- **And** this is asserted on every platform rather than assumed, because a chooser that appends the filter's extension only to a name carrying no suffix returns `notes.md` unchanged and the export writes over the reader's source

### 25.11 The name proposed is validated; the name returned is not
- **Given** any open document
- **Then** the name the chooser is seeded with satisfies the application's own filename rules, checked before the dialog opens
- **And** the name the chooser returns is taken as given — once the chooser is open, naming the file is the reader's responsibility and the platform's, and gating the return would reject a name the platform has already accepted and rewritten

### 25.12 Images travel with the export
- **Given** a document with a local image admitted by the containment gate
- **When** it is exported to HTML
- **Then** the image's bytes are embedded, so the artefact still renders correctly after being moved, renamed or sent to someone else
- **And** the **PDF carries the image as a real image object**, decoded and drawn onto the page — not a text placeholder describing it. Checkable from outside the application: `pdfimages -list` on the artefact lists it. Contained to the column and the page and never upscaled, the preview's `max-width: 100%` rule in a page's units
- **And** an image whose bytes cannot be decoded falls back to a **visible note** rather than a silent gap, in both sinks — a reader must be able to tell an image was expected
- **And** a remote image is referenced by URL and **not fetched at export time**, unless *that document's* Show Unsafe Images gate is on, in which case it is embedded — enabling that option is the reader ratifying those images
- **And** the gate is read per document; it is never taken from a global preference and never inferred from another tab
- **And** a PDF exported from a document with remote images and the gate off has gaps where those images are, and this is stated to the reader rather than left to be discovered

### 25.13 Annotations appear in the export
- **Given** a document carrying CriticMarkup annotations
- **Then** the export shows each claim highlighted and its comment beside it — a note in HTML, a margin note in PDF, matching what the preview shows
- **And** the highlight covers exactly the annotated characters, even where the rendered text is shorter than its source because construct markers were stripped
- **And** the comment appears **once per annotation**, however many pieces the highlight is drawn in. A claim that spans inline markup — `{==a **bold** word==}` — is split at every construct boundary, and in HTML the anchor the comment links back to is written on exactly one of those pieces: N copies of a comment is a different document, and N elements sharing one `id` is invalid and makes the back-link ambiguous
- **And** a bare highlight (17.67) is exported highlighted and listed by its claim alone: it has no comment, so it gets no note and no empty paragraph in the summary
- **And** inline code inside a claim is highlighted with the text around it, and a comment follows the whole claim, including a claim that ends in inline code
- **And** a comment with no claim is exported with no highlight, where 25.30 puts it, and the HTML summary lists it by its comment alone, with no empty quote

### 25.14 An export announces itself, either way
- **Given** a completed export
- **Then** a notice and the status bar both report the outcome — on success *and* on failure — because a silent export is indistinguishable from a broken one and the file it wrote is somewhere the reader was not watching
- **And** the notice of a success stays, with an offer to open the file (25.32); the notice of a failure passes by itself and offers nothing to open, and a cancelled export raises none
- **And** the notice of a failure, an import's included, shows its whole sentence on as many lines as it needs, in the narrowest window too and in larger text, stays long enough to read it, and never sets how narrow the window can be (9.38)

### 25.15 An export does not move the footprint
- **Given** a release build with a representative document open
- **When** the document is exported
- **Then** the VRAM and RSS figures §6 gates are unchanged — an export is a new rendering path and therefore a significant change by §6's own definition

### 25.16 A page break never splits a line of text
- **Given** a document long enough to paginate
- **When** it is exported to PDF
- **Then** no line of text is divided across a page boundary — a line falls wholly on one page or wholly on the next
- **And** no content is dropped at a page boundary: a block taller than a page — a table row whose cell wraps to more lines than a page holds — continues onto the following pages rather than running off the foot of one (25.17)

### 25.17 A table too wide for the page wraps, then scales — never clips
- **Given** a table wider than the printable width of the page
- **When** the document is exported to PDF
- **Then** the table is contained within the printable width — **never clipped at the margin, never reflowed into a different table**
- **And** *reflowed into a different table* means a change to the table's **structure**: a column dropped, merged, split, reordered, or degraded into prose or a list. **The column count is the invariant.** Wrapping a cell's text onto more lines *inside its own column* is not a reflow — the table a reader sees has the same columns in the same order, and every cell is still in the cell it belongs to
- **And** the two remedies apply **in that order**: a table that cannot fit at its natural widths has its columns narrowed and its cells wrapped; **only** a table that still overflows once every column is at its own minimum content width (its longest unbreakable word) is uniformly scaled. Wrapping is preferred because it costs a reader nothing, where scaling costs legibility — so a table that could have wrapped must never be found scaled
- **And** a row that fits on a page is one indivisible fragment, so 25.16's page-break rule holds for tables: a break falls **between** rows and never through one, however many lines a row's tallest cell wraps to
- **And** a row **taller than a page** is cut across pages **only at a line boundary of every cell**, never through a line, and loses nothing: every word of every cell appears in the PDF exactly once. Each piece's cell borders close at the page edge; between pieces on the same page no border is drawn, so the row still reads as one box. The header row is not repeated on the continuation page
- *(Ordering ratified by the operator 2026-08-20, replacing the unauthored "bound on how far scaling may go": the bound is no longer needed as a number, because scaling is now the last resort rather than the first response, and the regime that reaches it is one no wrapping could have saved. Automated in `export::pdftable`'s unit tests and `export::pdf`'s layout tests; driven end-to-end per MANUAL-TEST 25.17.)*

### 25.18 Text round-trips out of the PDF byte-exact
- **Given** an exported PDF containing ASCII, precomposed and combining accents, em and en dashes, curly quotes, ellipses, CJK, arrows, typographic symbols and box drawing
- **Then** every one of those categories extracts **byte-exact, per line, over the whole line**, on every platform — no platform carve-out and no caveat in the predicate
- **And** decomposed sequences survive uncomposed; `U+0065 U+0301` does not silently become `U+00E9`
- *(Method constraints are not predicates: extract with `pdftotext -enc UTF-8 -raw` — **`-raw`, not `-layout`**, because 25.18b forbids asserting against a layout-reconstructing extractor and `-layout` IS one, so the two clauses contradict each other if this says `-layout`. Decode the output as CESU-8 before concluding anything about characters, never gate on font metadata, and record which extractor build produced the measurement. A seat may have only a layout-reconstructing build available — Xpdf 4.00 ships inside Git for Windows — in which case `-raw` is not a preference but the only admissible mode on that box.)*

### 25.18a An extraction result is never evidence about appearance
- **Given** any assertion about text extracted from an exported PDF
- **Then** it is paired with a check of the **rendered page**, and a round-trip failure is never reported as a rendering defect
- **And** the two genuinely disagree for colour glyphs, so an extraction-only suite would condemn a surface that is correct

### 25.18b The emoji limit is asserted per platform, as measured behaviour
- **Given** an exported PDF containing an emoji **above the BMP**
- **Then** each platform's measured behaviour is asserted as that platform's contract — its purpose is to catch a **change**, not to demand a fix for behaviour this project cannot reach
- **And** the emoji is astral rather than BMP, because a BMP emoji round-trips cleanly on Windows and a rubric written against one passes while the limit it documents goes unmeasured
- **And** the assertion is not made against a layout-reconstructing extractor's output, which is a reader-side weakness this project accepts explicitly

### 25.19 Emoji in an exported PDF survive a reader's clipboard
- **Given** an exported PDF opened in a mainstream reader
- **When** the reader selects a line containing emoji and copies it
- **Then** the pasted text is correct — this is the acceptance criterion the emoji question was closed on, and a different path from command-line extraction
- **And** monochrome emoji are never substituted for colour ones to obtain it: they are drawn differently rather than desaturated, so the substitution changes what the reader sees

### 25.20 A PDF export's success is asserted from what it drew
- **Given** a completed PDF export
- **Then** success is concluded from the operation's return value **and** the count of pages drawn against pages expected
- **And** never from `is_finished()` or `status()`, which are inverted in both directions — success never reports finished, and finished means aborted

### 25.25 A named font reaches the PDF as that named face
- **Given** `[themes.system]` states a multi-word `font_family` and a multi-word `heading_font`, both installed on the host
- **When** the document is exported to PDF
- **Then** the artefact's embedded fonts are those faces by NAME, body and heading alike
- **And** the check asserts the face Pango RESOLVED, never the requested string, the laid-out width, or "not the default font": the theme holds a CSS font stack in which a multi-word family is quoted, Pango's own list parser rejects quotes and falls through to the stack's generic terminator, so a totally broken sink lands on plain `serif` — a real face, a different width, and exactly what a reader would expect a serif theme to look like
- **And** the fixture goes through `sanitize_font_family` and asserts the value came back QUOTED, since a bare generic (`monospace`) is left unquoted and so passes on the broken sink
- **Rationale** the de-quoting seam existed for the preview's tag sink and was `pub(super)` inside `tags/`; the PDF sink could not reach it and handed Pango the CSS spelling verbatim. The debt was closed on the strength of the seam existing, which is a claim about the seam and not about its callers

### 25.21 A cancelled or failed export leaves the destination untouched
- **Given** a destination that already holds a PDF
- **When** an export over it is cancelled part-way, or fails part-way
- **Then** the destination is **byte-identical** to what it was before the export began
- **And** the assertion is against the previous file's bytes, because the partial an export leaves behind is itself a structurally valid, cleanly-extracting PDF that no integrity check can distinguish from a complete one
- **And** the check seeds a real previous PDF and drives a real cancel part-way through a real render, and records structurally why it is green, so a mutation sweep cannot delete it as vacuous

### 25.22 Export cost asserts its shape, not a duration
- **Given** documents of increasing length at a fixed content weight
- **Then** per-page cost does not grow with document length
- **And** the assertion is never a wall-clock number, which a slower machine or a denser page would fail while the contract held — the same page count is some forty times apart in cost between dense and sparse content

### 25.23 A long export reports progress, and a close during it cancels it
- **Given** a document long enough that the export crosses the responsiveness threshold
- **Then** an indicator appears in the **status bar** — not a dialog — reading "Exporting page P of N…" with a progress bar in the message area, driven by pages completed and triggered by **elapsed time**, never by a page count
- **And** the window stays responsive enough to repaint the indicator
- **And** while it runs Export is unavailable, and closing the exported document's tab or the window cancels the export first, which stops after the current page and leaves the destination as 25.21 requires
- **And** closing any other tab closes it at once, and the export goes on to the end, also after the exported document has moved to another window, where closing it still cancels the export
- **And** a close that waited for the export is made on the tab wherever it is by then, and a window it leaves with no tab closes

> **There is deliberately no way for the reader to cancel an export directly.** A status-bar
> Cancel button was built, tested on all three platforms and then withdrawn: flat and
> borderless in a status bar, it did not read as a button, and the operator could not click
> it by hand. The command behind it was sound — cancellation stopped cleanly and left the
> destination byte-identical — so what failed was the affordance, not the mechanism.
> Reinstating direct cancellation is a UI question first: what does the reader click, and
> how do they know they can? Until that is answered, the close path above is the only
> cancellation, and it is the one this rubric gates.

### 25.24 A destination another process holds open fails by name
- **Given** an export destination that another process holds open — the ordinary case being a PDF still open in a viewer
- **When** the export is published on Windows
- **Then** it reports a **named** failure telling the reader to close the file, never a generic write error, since the remedy is the reader's and a generic message describes neither the cause nor it
- **And** the same export on Linux and macOS succeeds — the check targets **local disk**, the stricter case, a network destination succeeding where local NTFS does not

### 25.27 A very long line of text exports whole
- **Given** a paragraph, heading, list item, quote, table cell or code line of several hundred thousand characters on one line
- **When** the document is exported to PDF
- **Then** every word of it is in the file, once and in order, wrapped to the page's width and carried over as many pages as it needs, with nothing to show where it was divided for measuring
- **And** if a line still cannot be fitted to the page, the export fails with a message saying so and leaves the destination as it was, rather than delivering a file with text missing
- **And** that message is given for no other failure: an export that fails for another reason says so, in GTK's own words where GTK gave any

### 25.28 A document nested too deeply is refused by name
- **Given** a document whose quotes, lists or disclosures nest far past anything a person would write
- **When** it is exported to HTML or PDF
- **Then** the export fails with a message saying the document is nested too deeply, the destination is left as it was, and the application stays alive
- **And** the status bar still counts the document's words, though words nested that far inside a single raw-HTML block may go uncounted

### 25.26 An export shows suggested edits as the page does
- **Given** a document with suggested edits
- **When** it is exported to HTML or PDF
- **Then** each reads as it does on the page: in the theme's addition and deletion colours, the removed text struck through, with its note beside it as any annotation's

### 25.29 A right-to-left line stands where the preview puts it
- **Given** a paragraph, heading or code block whose line reads from the right, including a line with no direction of its own that takes it from the lines before
- **When** the document is exported to PDF
- **Then** the line stands at the right of its column, as in the preview, and a marker at the end of a heading stands after its words, which is to their left

### 25.30 A comment with no claim is exported where it was written
- **Given** a document with a comment that highlights nothing, anywhere the document can hold one
- **When** it is exported to HTML or PDF
- **Then** a comment written on a line of its own is a block of its own at that place, and no part of the heading, list item, quote, table or paragraph beside it
- **And** it is inside the quote, list item or collapsible section it was written in, and outside those it was not; between two items of a list, the list stops for it and counts on after it
- **And** a comment written directly above a paragraph, with no blank line between, opens that paragraph, which it introduces (17.68)
- **And** a comment written among other content on a line stays at that point of it: before or after a line break as it was written, inside or beside bold text, a link or inline code, and in the table cell or heading it was in
- **And** comments written one after another keep their order, and each stays a comment of its own
- **And** where the page has no text at that point — an image's description, raw HTML the page leaves out, front matter — the comment stands beside the construct, or where it would have been

### 25.31 No comment is missing from an exported page
- **Given** a document carrying comments, whether on a highlight, on a suggested edit or on nothing
- **When** it is exported to HTML or PDF
- **Then** every comment listed for the document is in the body of the page exactly once, whatever it is about or beside, including one whose highlight covers nothing the page shows as text

### 25.32 A finished export offers to open its file
- **Given** an export that wrote its file
- **When** its notice appears in the window the export was started from
- **Then** it names the file, offers to open it or be dismissed, and stays until one is chosen or the window's next export starts, whatever tab is in front
- **And** when exports overlap, the offer is the one started last, whichever finishes first: an older one that finishes later is announced in passing and leaves that offer up
- **And** opening hands exactly the file that was written, whatever characters its name holds, to the system's default application for it, and closes the notice
- **And** nothing opens unless the reader asks, and the document gains nothing by it: a link in a document still cannot open a file
- **And** the notice blocks nothing and leaves the keyboard where it was; its buttons can be reached from the keyboard and are named for a screen reader
- **And** it is whole and every button usable in the narrowest window (9.38), however long the file's name and in a larger font: its text and its buttons take more lines, and it never sets how narrow the window can be
- **And** its buttons are beside its text or beneath it by the rule of 9.38: beside a short file name where there is room, beneath a name too long for one line

### 25.33 A file that cannot be opened says why
- **Given** a finished export's offer
- **When** the reader takes it and the file has gone, or the system reports that no application is set up for it or that it could not be opened
- **Then** a notice names the file and the reason and stays until dismissed, and the status bar says so too
- **And** where the system answers the reader itself, its answer stands alone: for a type no application is set for, macOS and Windows put up a dialog of their own and report success to the application, which then says nothing. Only on Linux does the application's own notice say that none is set up

### 25.34 An export's notice has its turn in the corner
- **Given** a finished export's offer, or the notice that its file could not be opened
- **When** another notice wants the same corner, whichever came first
- **Then** one about a document is shown alone, and the export's appears when that one goes
- **And** one about updates stands aside for the export's, and is there when the export's has gone (32.5)

### 25.35 A badly nested section costs an export none of its words
- **Given** a document whose collapsible sections do not nest with what is around them: begun in a list item, a quote or another section and ended outside it, or the other way about; never ended; or ended without being begun
- **When** it is exported to HTML or PDF, or a selection of it is copied as rich text
- **Then** every word the preview shows for it is there once, in the preview's order, in the list item or quote it was written in as far as that reaches
- **And** a section that its list item or quote ends before its own closing tag does, ends there, and what follows stands after it
- **And** a list or quote that a section's closing tag falls inside goes on after the section, a numbered list counting on
- **And** a second label in a section, or one with no section, is ordinary text

### 25.36 A comment looks the same wherever an export puts it
- **Given** a document with comments, on a highlight, on a suggested edit or on nothing, under any theme
- **When** it is exported to HTML or PDF
- **Then** every comment beside or below the text has the one size, weight and typeface, whatever its line is set in: a heading of any level, a table's header, a section's label, or bold, slanted, struck, raised, highlighted or linked text
- **And** none of that text's own lines or fill is drawn on it, and the text goes on after it as it was
- **And** one written in a heading's line is still in the heading

## 26. Self-contained macOS bundle

> The `.dmg` exists to satisfy build-pipeline step 9's stated intent: *an artefact a
> non-developer can install with no toolchain*. A bundle that resolves its libraries out
> of `/opt/homebrew` fails that intent outright rather than narrowly — the recipient has
> no Homebrew, so it does not launch at all.
>
> **These rubrics gate the OBSERVATION, not the file list.** Each one asserts what the
> running bundle can do from inside itself, never that some directory was staged. The
> distinction is load-bearing and was measured: GtkSourceView's language specs and style
> schemes are not on disk in the Homebrew prefix at all — they are a GResource compiled
> into `libgtksourceview-5.0.dylib` — so a staging checklist would have passed a bundle
> whose data came from somewhere else entirely, and would stay silent if that GResource
> were ever stripped.
>
> **A pass is only evidence if the check can fail.** The development machine has Homebrew
> GTK installed, so a bundle that still links it launches there perfectly. 26.3 exists to
> keep 26.2 honest.

### 26.1 The bundle resolves no library outside itself
- **Given** a `Scribobulate.app` produced by `bundle.sh`
- **When** every Mach-O in the bundle is walked transitively with `otool -L`
- **Then** every load path resolves inside the bundle or under `/usr/lib` or `/System/Library`, and none under `/opt/homebrew` or `/usr/local`: an `@rpath/<name>` names a library staged in `Frameworks/`, and an `@loader_path/…` or `@executable_path/…` path resolves to a file that exists inside the bundle — a prefix that reads as internal is not proof of an internal target
- **And** each staged library's own install **ID** is rewritten too, not only its dependents' load commands — an absolute ID works by accident and breaks the moment anything re-resolves it
- **And** no `LC_RPATH` in the bundle points outside it, so a librsvg placed beside the `.app` is not loaded: dyld tries a library's own rpaths before the executable's, and a Homebrew rpath carried into the bundle once made the SVG loader bind such a sibling instead of the staged, floor-checked copy (`packaging/macos/rpath.sh`)
- **And** the check fails closed: a tool that fails or answers nothing about a file fails the bundle, never reads as a bundle with nothing in it
- **And** it runs at the end of every `bundle.sh` build, not only by hand

### 26.2 The bundle launches with the Homebrew prefix unreachable
- **Given** the built bundle, on a machine that does have Homebrew GTK installed
- **When** it is launched under a sandbox denying `file-read*` on `/opt/homebrew` and `/usr/local`
- **Then** it starts and presents a window, rather than dying in `dyld`

### 26.3 The negative control is proven able to fail
- **Given** a bundle that still links Homebrew paths
- **When** it is launched under that same sandbox
- **Then** it fails in `dyld` naming the blocked library
- **And** the check is rejected as vacuous if it cannot be made to fail this way — a control that passes both a good and a bad subject measures nothing, which is what `DYLD_*` path scoping would have done here, since absolute load commands never consult it

### 26.4 The resources that fail late and silently are found
- **Given** the bundle running with the Homebrew prefix unreachable
- **When** the icon set, a file dialog, and an image-bearing document are exercised
- **Then** no icon falls back to the broken-image placeholder, no missing-GSettings-schema abort occurs, and images render
- **And** each of these is asserted as an outcome, because all three fail as a degraded window rather than as a link error, and so are invisible to 26.1 and 26.2

### 26.5 The editor's own syntax data resolves from inside the bundle
- **Given** the bundle running with the Homebrew prefix unreachable
- **When** a Markdown document is opened in the editor pane
- **Then** `LanguageManager` resolves `markdown` and `StyleSchemeManager` resolves one of the schemes the application names
- **And** neither is allowed to fail by returning `None`, which is legal, silent, and leaves the **edit pane on the light scheme while the rest of the application follows dark** — a defect a user reports as a theming bug rather than as a missing file

### 26.6 The bundled runtime is attributed
- **Given** a bundle carrying a GTK runtime it redistributes
- **When** the staged licence texts are checked against the libraries actually bundled
- **Then** every bundled library has a licence text present and non-empty, and the covered set is **derived** from what is bundled rather than hand-listed
- **And** each row declares a string that must occur in the staged text, since an SPDX identifier is a declaration about a licence and not evidence about the bytes shipped

### 26.7 The packaging gate rejects a bad artefact
- **Given** the packaging step
- **When** it produces a `.dmg` that is zero-byte, carries no GTK runtime, or disagrees with `Cargo.toml` on the version
- **Then** the step fails
- **And** that is established by mutation — each gate is shown failing on a subject known to be bad, never inferred from a green run

### 26.8 An installed launch finds the bundle's own data, not the machine's

- **Given** the application is installed by the macOS developer install, whose command on the user's PATH is a link into the installed app rather than a copy of the program
- **When** it is started by typing `scribobulate` rather than by opening the app directly
- **Then** it uses the same bundled supporting data that opening the app directly would — its icons, its settings schemas, its syntax definitions and its image loaders
- **And** the run reports no image or icon failures, and an image that genuinely cannot be decoded is reported as an error rather than silently rendered as nothing
- **And** a copy of the program running outside any installed app is unaffected, keeping whatever supporting data the developer's own machine provides

### 26.9 Every install route delivers the same payload, attribution included
- **Given** any of the three Linux install routes — the `.deb`, the `.rpm`, or the from-source install into `~/.local`
- **When** the install completes
- **Then** every file the payload defines is present: the binary, the desktop entry, the application icon, the reading-themes file, the sprites those themes name, **both** manual pages (`scribobulate.1` and `scribobulate.5`), and `THIRD-PARTY-LICENSES.md` — stated as a list rather than a count, because a count is the one fact about a payload guaranteed to be wrong by the next addition, and this one already was
- **And** `THIRD-PARTY-LICENSES.md` is not optional documentation — the syntax-highlighting grammars are statically linked into the binary under licences that require their notices to accompany a binary distribution, so an install lacking it is a licence violation rather than a cosmetic gap
- **And** the rpm marks that file as a licence, so `--excludedocs` cannot drop it, and carries the application's own licence text marked the same way, as the `.deb` states it in its `copyright` file
- **And** the routes cannot diverge on *what* an install consists of: the payload is defined once and every route reads that definition
- **And** the from-source route pins the desktop entry's `Exec`/`TryExec` to the absolute binary path, because its bin directory is frequently absent from the launcher's `PATH`
- **And** installing does not widen permissions on directories it did not create — a user-private directory under the install prefix keeps the mode the user gave it
- **And given** the macOS route — `packaging/macos/install.sh`, backed by the `.app` that `bundle.sh` produces
- **Then** both manual pages are present inside the bundle at `Contents/Resources/man/man{1,5}/scribobulate.{1,5}.gz`, and are reachable **by name** from a man directory the platform actually searches
- **And** that directory is established by **measurement** (`manpath`) rather than by carrying the Linux XDG location across: macOS searches no per-user man directory at all, so `~/.local/share/man` would be a directory nothing reads and an install into it is indistinguishable from a successful one until someone runs `man`
- **And** the pages are staged by the same shared helper every other route uses, so the substitutions, the date policy and the compression cannot drift per platform
- **And** the bundle holds the only copy — what the install places is a link into it, as it already is for the executable — so the `.dmg` route carries the pages too, present and readable by path even though a bundle is not on MANPATH
- **And** uninstalling removes them **including when the bundle was deleted first**: the links dangle at that point, and a guard that tests for existence rather than for a link reports success while leaving them behind

---

### 26.10 An install leaves exactly one Scribobulate, and says so when it cannot
- **Given** a machine that may already carry a Scribobulate — a copy installed from the `.dmg`, a distro package, or residue from another platform's install route
- **When** the developer install runs
- **Then** it never silently produces a second copy that competes with the first
- **And** on macOS it refuses before building, naming what it found and how to remove it, because two bundles sharing one identifier let the Dock and the terminal launch different copies with nothing to signal the divergence
- **And** on Linux it warns and proceeds, because a distro package alongside a user-local build is an ordinary supported arrangement
- **And** it reports what it found and never deletes a copy another route installed
- **And** what it puts on PATH is the artefact it just built, never one it merely found
- **And** nothing it installs resolves into the build directory, so emptying that directory cannot silently break the install
- **And** a dangling link is reported as a hazard rather than treated as absent

### 26.11 An installed Scribobulate is filed under every menu its audience looks in
- **Given** a Linux desktop whose application menu is built from the installed desktop entries
- **When** the menu is rebuilt after an install
- **Then** Scribobulate is reachable from Office and from Development, as well as from Utilities — the two halves of its audience look in different places, and Utilities alone files a Markdown editor among the calculators and archive managers
- **And** appearing in more than one menu is the intent rather than a defect, so the desktop-entry validator's advisory hint about declaring several main categories must not be resolved by collapsing the list back to one
- **And** an unrecognised category is caught before an install rather than after: a misspelling there is an error nowhere else in the toolchain — the menu builder ignores what it does not know, every other gate stays green, and the only symptom is a menu that is silently absent
- **And given** Windows or macOS, **then** there is no counterpart to assert and none is missing: neither platform exposes a category taxonomy an installer can set, so the desktop entry is the only surface in the project that carries one. macOS's nearest key is single-valued and feeds only App Store listing metadata — measured against a registered bundle, Finder, Launchpad and Spotlight neither group nor filter by it — and Windows' nearest analogue is a Start Menu folder name, which is a plain directory the shell assigns no meaning to

### 26.12 No program in a bundle handed on needs a newer macOS than it promises
- **Given** a macOS bundle whose `Info.plist` files promise a minimum macOS
- **When** it is checked before a disk image is made of it
- **Then** it is refused if any program file in it needs a newer macOS than the lower of those promises, naming each file and the macOS it needs, and no image is made: Homebrew installs packages built for the macOS it runs on, so a bundle made on a newer Mac starts there and may not start on the oldest one promised
- **And** it is refused as well if a program's version, in any architecture it holds, or the promise cannot be read
- **And** a bundle built from source to stay on its own Mac is only marked with a note, unless a file needs a newer macOS than that Mac runs

---

## 27. Animated images

### 27.1 An animated image plays by itself
- **Given** an animated WebP, GIF or APNG in view, with View ▸ Play Animations on and the system's "reduce animations" setting off
- **When** the document is rendered
- **Then** it plays with its own frame timing and number of loops, and every frame matches a reference renderer's
- **And** once its loops are finished it stays on its last frame and uses no more CPU

### 27.2 Frames with very short delays play at a sane speed
- **Given** an animation whose frames declare a delay under 20 ms
- **When** it plays
- **Then** each of those frames is shown for 50 ms
- **And** that duration can be changed in the configuration file

### 27.3 An animation nobody can see costs nothing
- **Given** a playing animation
- **When** it is scrolled out of view, inside a collapsed `<details>` block, on a background tab, in a hidden preview pane, or in a minimized or hidden window
- **Then** it uses no CPU at all and holds no more memory than its file
- **And** when it comes back into view it plays again from its first frame

### 27.4 A large or fast animation never slows the window down
- **Given** an animation whose frames take longer to decode than their display time
- **When** it plays
- **Then** scrolling, typing and other windows stay responsive
- **And** late frames are skipped rather than shown late

### 27.5 View ▸ Play Animations pauses and resumes every animation
- **Given** one or more windows showing animations
- **When** the reader switches View ▸ Play Animations off
- **Then** every animation in every window freezes on its current frame, and switching it on again resumes them
- **And** a document IMAGE shows the paused badge (27.8) while frozen; a themed sprite does not — the badge belongs to the picture, and a decoration is not a picture the reader can point at. Stated because the unqualified version of this clause quantified over "every animation" and so described behaviour the sprite driver deliberately does not have
- **And** the item sits beside Show Unsafe Images, every window's menu shows the same state, it is not on the toolbar, and it has no keyboard shortcut

### 27.6 Play Animations is on by default and remembered
- **Given** a first launch, or the reader's last choice
- **When** the application starts
- **Then** Play Animations is on for a first launch, and otherwise is whatever the reader last chose

### 27.7 The system's "reduce animations" setting wins
- **Given** the system's "reduce animations" setting is on
- **When** a document with animations is shown
- **Then** no animation plays, whatever Play Animations says; a document image shows its first frame with the paused badge (27.8), and a themed sprite freezes on the frame it was showing and carries no badge — the same split 27.5 draws, and for the same reason
- **And** once the setting is switched off — while the application runs, or before its next launch — animations follow the reader's Play Animations choice again, and the system setting never changes that choice
- **Per platform, because "the system's setting" is not one thing and the evidence differs**:
  - **Linux**: GTK's own `gtk-enable-animations`, which the desktop sets. Verified.
  - **Windows**: `gtk-enable-animations` is hardcoded `TRUE` by the GTK backend, so the OS preference is read directly (`SPI_GETCLIENTAREAANIMATION` — see 27.10). Operator-paced: it needs the reader to toggle Windows' own Animation effects, so it is a manual check rather than an automated one.
  - **macOS**: **UNVERIFIED, and deliberately so.** The source exists (`NSWorkspace.accessibilityDisplayShouldReduceMotion`) but wiring it needs Objective-C runtime FFI no seat can currently compile or verify, so the platform façade answers "no opinion" there and this rubric's behaviour does not yet hold on macOS. Tracked in `sdd/PLAN.accessibility.md`. Stated here rather than only in the plan, because a rubric that asserts unconditionally is read as verified everywhere

### 27.8 A paused document IMAGE carries a pause badge
- **Given** a paused animated image in the document
- **When** it is shown
- **Then** a small pause symbol sits in its bottom corner
- **And** still images and playing animations never show it, an image under 48 pixels on a side does not show it, and clicking it does nothing
- **And** the badge belongs to the document's own pictures and to nothing else: a themed sprite — a heading band, a quote bar, a list marker, a rule tile — is a decoration rather than a picture the reader can point at, and carries no badge at any size. 27.5 and 27.7 draw the same line, and a sprite freezing unbadged is the contract, not a gap in it
- **Rationale, because the unqualified version misled three citations:** this rubric read "a paused animation", which quantifies over every animation in the application and so promised a badge the sprite driver deliberately does not draw

### 27.9 Animated theme sprites play
- **Given** a reading theme with an animated sprite
- **When** the sprite is shown
- **Then** it plays under the same rules as any animation: only while visible, and subject to Play Animations and "reduce animations"

### 27.10 The reduced-motion platform seam answers for the host, or abstains
- **Given** the cross-platform reduced-motion façade (`src/platform`)
- **When** it is asked whether the OS is requesting reduced motion
- **Then** it answers "yes", "no", or **"no opinion"** — and "no opinion" resolves to *not reduced*, never to a guess, matching GTK's own default for `gtk-enable-animations` where no setting object exists
- **And** a platform with a real source must not abstain: on Windows the answer is always an opinion, read live so a setting changed while the application runs takes effect without a restart
- **And** a platform with no source (Linux, and macOS until 27.7's deferral is closed) abstains rather than inventing an answer, so adding the seam changed no behaviour on either

## 28. Keymaps

### 28.1 Shortcuts follow the platform's own conventions
- **Given** the application on Linux, Windows or macOS, with no keymap of the reader's own
- **When** the reader uses any command's keyboard shortcut
- **Then** it is that platform's customary shortcut for the command, wherever the platform has a custom, and the keystrokes the operating system reserves for itself are left to it
- **And** every surface that shows a shortcut (menu hint, toolbar tooltip, context-menu hint, Keyboard Shortcuts window) shows the one that works
- **And** no two commands share a keystroke

### 28.2 A reader can rebind a command
- **Given** the reader's own keymap file names a command with a different shortcut
- **When** the application starts
- **Then** that shortcut invokes the command, and the shortcut it had before no longer does
- **And** every surface that shows the command's shortcut shows the reader's
- **And** every command the file does not name keeps its usual shortcut

### 28.3 A reader writes shortcuts the way people say them
- **Given** the reader writes a shortcut in their keymap with the modifier and key names printed on a keyboard or used in documentation (Ctrl, Shift, Alt or Option, Cmd, a letter, an arrow or function key)
- **When** the application starts
- **Then** that is the shortcut the command answers to, with no other notation to learn

### 28.4 A reader can remove a shortcut
- **Given** the reader's keymap gives a command no shortcut
- **When** the application starts
- **Then** the command has no keyboard shortcut and no surface shows one, while the menu and toolbar still offer it

### 28.5 A mistake in the reader's keymap costs only that line
- **Given** the reader's keymap has an entry that cannot be used: a command that does not exist, a keystroke that cannot be read, or one keystroke given to two commands in the same file
- **When** the application starts
- **Then** it starts normally, every other entry applies, and the reader is told once which entry was not applied and why
- **And** a keymap file that cannot be read at all leaves every command on its usual shortcut, and the reader is told so

### 28.6 The reader can find their keymap
- **Given** the Keyboard Shortcuts window is open
- **When** the reader looks for how to change a shortcut
- **Then** the window names the keymap file's location on this computer

---

## 29. Formatted content on the clipboard

### 29.1 Pasting structured content converts it to Markdown
- **Given** the clipboard declares HTML with structure Markdown can express (headings, emphasis, links, lists, tables, quotes, code)
- **When** the reader pastes into the editor outside code
- **Then** the Markdown equivalent is inserted at the caret as one undo step, separated from surrounding text so it parses as intended

### 29.2 Pasting a spreadsheet table of any shape
- **Given** the clipboard holds a table range copied from a spreadsheet, of any number of rows and columns, including a single column
- **When** the reader pastes
- **Then** a Markdown table appears with the spreadsheet's first row as its header and every cell's text in its own column

### 29.3 A cell's contents never break the table
- **Given** a pasted table whose cells contain pipes, line breaks, empty values or merged ranges
- **When** the paste is converted
- **Then** every row has the same number of columns and each cell's text stays in the column it came from

### 29.4 Converted web text never becomes Markdown or review markup by accident
- **Given** pasted HTML whose text contains Markdown or annotation syntax characters
- **When** it is converted and inserted
- **Then** the document renders that text literally, and no annotation is created

### 29.5 Plain-text paste is untouched
- **Given** a clipboard that declares only plain text, whatever the text looks like (including tab-separated columns or Markdown syntax), or the caret is inside code: a block, fenced or indented, or inline
- **When** the reader pastes
- **Then** the text is inserted exactly as it is today, including between Scribobulate's own buffers

### 29.6 Content copied from this application pastes back unchanged
- **Given** text copied from this application
- **When** it is pasted into this application
- **Then** exactly the copied Markdown source is inserted

### 29.7 Unsafe or oversized clipboard content
- **Given** clipboard HTML that is oversized, deeply nested, malformed, or carries scripts or unsafe link and image destinations
- **When** the reader pastes
- **Then** the application stays responsive, runs and fetches nothing, no unsafe destination reaches the document, and an oversized payload falls back to the plain text offered beside it, with a status notice that says so, or that nothing was pasted where there was none

### 29.8 Relative links and images survive a paste
- **Given** pasted HTML whose links and images use relative destinations
- **When** it is converted
- **Then** the destinations are kept as written

### 29.9 Copying to other applications carries structure
- **Given** a selection in the editor or the preview, including a whole table
- **When** the reader copies it and pastes into an application that reads HTML (a chat client, a spreadsheet, a mail client)
- **Then** headings, emphasis, links, lists, quotes, code and tables arrive as formatted content, each table cell in its own spreadsheet cell
- **And** pasting the same copy into a plain-text application yields the Markdown source, as today

### 29.10 A table copies over one spreadsheet column, row for row
- **Given** a table of any shape, including a single column of about a hundred rows, copied from the document
- **When** it is pasted into a spreadsheet at a chosen cell
- **Then** it fills only its own columns from that cell down, one spreadsheet row per table row in order (the header row first, an empty cell overwriting with empty), leaving neighbouring columns as they were
- **And** a cell containing a line break stays within its one row

### 29.11 Copied HTML carries what the reader sees
- **Given** a selection containing annotations, task items or images
- **When** it is copied as HTML
- **Then** annotations contribute their claimed text only, task items begin with ☐ or ☑ so that every application shows their state, images keep their destination as written

### 29.12 A table survives a round trip
- **Given** a table copied from the document and pasted into a spreadsheet
- **When** it is copied back from the spreadsheet and pasted into the editor
- **Then** the resulting table has the same cells as the original

---

## 30. Importing a document

### 30.1 An HTML file becomes a new Markdown document
- **Given** an HTML file whose content Markdown can express (headings, emphasis, links, lists, tables, quotes, code, images)
- **When** the reader imports it with File ▸ Import ▸ HTML
- **Then** its Markdown equivalent opens as a new document in front, and neither the HTML file nor any open document is changed

### 30.2 An imported document is unsaved work
- **Given** a document just imported
- **When** the reader closes it, or the application stops unexpectedly, before it is saved
- **Then** it is protected as any unsaved document is: closing asks first, and a crash does not lose it

### 30.3 The first save proposes the original's name and folder
- **Given** an imported document that was never saved
- **When** the reader saves it
- **Then** the dialog proposes the HTML file's name with the Markdown extension, in the HTML file's folder unless another folder was chosen in a dialog since

### 30.4 Links and images are kept as written
- **Given** an HTML file that refers to images and other files
- **When** it is imported
- **Then** every safe destination is kept as the page wrote it, nothing is downloaded or copied, and relative ones work once the document is saved beside the HTML file

### 30.5 An import that cannot be done says why
- **Given** a file or an address that cannot be read or reached, is not text of a kind that can be imported, is incomplete, is too large or complex, or holds nothing Markdown can show
- **When** the reader imports it
- **Then** a notice gives the reason, no document is opened, and the application stays responsive throughout; a site whose security certificate is refused (expired, self-signed, issued for another name) is said to be that, not one that could not be reached
- **And** however an import ended, the next can begin

### 30.6 Text arrives in the characters its author wrote
- **Given** an HTML file in any encoding a browser understands, declared by the page or not
- **When** it is imported
- **Then** its text reads as it does in a browser

### 30.7 A web address becomes a new Markdown document
- **Given** the web address of a page or of a Markdown file
- **When** the reader imports it with File ▸ Import ▸ From URL
- **Then** it opens as a new document in front, unsaved like any imported one: a page as its Markdown equivalent, Markdown as it was written but for its relative links

### 30.8 What is imported from an address links where it did
- **Given** a web page or a Markdown file whose links and images are relative to it, whether written as Markdown or as HTML
- **When** it is imported from its address
- **Then** each becomes a whole address, so it still leads to the same place, and a link to a place within the page still does that; an example in a code block is left as written

### 30.9 An address is checked as it is typed
- **Given** the address prompt
- **When** what is typed cannot be a web address
- **Then** it cannot be confirmed and the reason is shown; an address typed without `https://` is accepted, as in a browser

### 30.10 Only the address asked for is contacted
- **Given** an import from a web address
- **When** it runs
- **Then** nothing is contacted but that address and wherever its site forwards it, within a limited size and a limited time, however slowly the site sends, and the page's images are subject to the same consent as any document's

## 31. Spell checking

**Spelling underline**:
the error underline the checker draws under a word it does not recognise.
**Ignore scope**: *Globally* (every instance) or *this instance* (the running
one; the default instance is a scope of its own). **Checker settings**: whether
spell checking is on, the language in use, and the words ignored in scope.

### 31.1 A misspelled word in prose is underlined
- **Given** spell checking is on and a dictionary is in use
- **When** the editor shows prose containing a word the dictionary does not recognise
- **Then** that word carries a spelling underline, and correctly spelled words do not
- **And** a contraction or a hyphenated compound is judged as one word (e.g. `don't`, `well-known`), never as its fragments

### 31.2 Code, addresses and markup are never checked
- **Given** spell checking is on
- **When** a word sits in inline code, a code block, a link or image destination, a bare web address, or an HTML attribute value
- **Then** it never carries a spelling underline, whatever it spells
- **And** a link's visible text is prose and is checked
- **And** a word that holds a digit, is too long to be a real word, or is in a script written without spaces between words (Chinese, Japanese, Thai) is never underlined either, whatever dictionary is in use

### 31.3 Only the editor is checked
- **Given** spell checking is on
- **When** a document is shown in the preview, alone or beside the editor
- **Then** the preview never shows a spelling underline
- **And** spelling is marked only where it can be corrected

### 31.4 Changing the checker settings refreshes what is on screen at once
- **Given** one or more windows with documents open, in any view mode
- **When** the reader turns spell checking on or off, chooses a language, or ignores a word
- **Then** the editor on screen in each window reflects the new settings at once: turned on or a new language, it is checked afresh; turned off, every spelling underline disappears; a word ignored, its underlines disappear
- **And** none of these waits for the reader to type, switch tabs or reload
- **And** every window's menus show the same state

### 31.5 A tab not on screen catches up when it is shown
- **Given** a tab that was not on screen when the checker settings changed
- **When** the reader brings it on screen, by clicking its tab or by any other route
- **Then** before it is shown it is brought in line with the current settings: checked afresh, cleared, or its ignored words un-underlined
- **And** a tab whose settings are already current is not checked again

### 31.6 Enabled is remembered per instance and starts off
- **Given** a first launch, or the reader's last choice in this instance
- **When** the application starts
- **Then** spell checking is off on a first launch, and otherwise is whatever the reader last chose in this instance, however the application ended after that and whichever of its running copies closed last
- **And** another instance keeps its own choice

### 31.7 Spelling underlines always match the text on screen
- **Given** spell checking is on
- **When** the editor's text changes or a document comes on screen by any route — typing, a formatting command, undo or redo, a task checkbox, a reload from disk, opening a file, switching tabs, moving a tab to another window, restoring a session
- **Then** once typing pauses, the on-screen editor's underlines match its current text
- **And** none is stale, and none waits for a toggle or a tab switch to correct itself

### 31.8 Checking waits for a pause in typing, then includes every changed word
- **Given** spell checking is on
- **When** the reader pauses typing
- **Then** every word the edit touched is checked, including the one the caret is in
- **And** no word is underlined or cleared while the reader is still typing

### 31.9 Only what changed is checked again
- **Given** spell checking is on and the document has been checked
- **When** the reader edits it
- **Then** only the words the edit touched are checked again, plus any text whose kind the edit changed (e.g. prose that an opened code fence turned into code)
- **And** text that did not change keeps its underlines without being checked again

### 31.10 An edit inside a word or a block re-checks what it produced
- **Given** spell checking is on
- **When** text is inserted, pasted, cut or deleted in the middle of a word or a block, including by undo or redo
- **Then** the whole word that results on each side of the edit is checked, e.g. a cut that joins two fragments into one word, or a paste that splits one word into two
- **And** a deletion is treated as a change at the point where it happened, so the word left around that point is checked
- **And** pasted text that changes what kind of text follows it (e.g. opening a code fence, or closing one) re-classifies that text

### 31.11 Checking never touches the document or the view
- **Given** a document open in the editor
- **When** spell checking marks or clears underlines anywhere in it
- **Then** the document is not marked changed
- **And** no undo step is added
- **And** the editor's scroll position does not move, including while a restored session is still settling the window's reading position

### 31.12 Right-clicking a misspelled word offers corrections
- **Given** spell checking is on and a word carries a spelling underline
- **When** the reader right-clicks that word
- **Then** the context menu opens with up to five suggested corrections at its top, separated from the rest
- **And** a word longer than the configured suggestion limit gets no corrections, but can still be ignored

### 31.13 A correction replaces exactly the clicked word, as one undo step
- **Given** a context menu opened on a misspelled word
- **When** the reader chooses a correction
- **Then** that word, the one under the pointer, is replaced, whether or not the caret was in it
- **And** nothing else in the document changes, and an existing selection elsewhere is kept
- **And** a single undo restores the original word and nothing more

### 31.14 A correction never lands on changed text
- **Given** a context menu opened on a misspelled word
- **When** the document changes under the open menu so that the word is no longer where it was, or no longer the same word
- **Then** choosing a correction does not alter the document

### 31.15 Nowhere to correct, nothing offered
- **Given** spell checking is on
- **When** the reader right-clicks somewhere that is not a misspelled word — a correctly spelled word, whitespace, past the end of a line, the line-number gutter, code
- **Then** the context menu shows no corrections section at all

### 31.16 Ignoring a word, globally
- **Given** a misspelled word
- **When** the reader chooses Spell Checker ▸ Ignore Word ▸ Globally
- **Then** that word stops being underlined, in this and every other instance (one already running shows it when one of its windows next comes to the front)
- **And** it stays ignored after a restart

### 31.17 Ignoring a word, in this instance only
- **Given** a misspelled word
- **When** the reader chooses Spell Checker ▸ Ignore Word ▸ *this instance* (named after the running instance, or Default instance)
- **Then** that word stops being underlined in this instance
- **And** it stays ignored after a restart
- **And** any other instance still underlines it

### 31.18 Ignore Word acts on a word that is actually flagged
- **Given** spell checking is on
- **When** the reader opens Edit ▸ Spell Checker
- **Then** Ignore Word is available only while the selection covers exactly one underlined word, or, with nothing selected, the caret is in or touching one, and it acts on that word
- **And** from the context menu it acts on the right-clicked word, and is available only on an underlined one

### 31.19 The language follows the system, unless the reader picks one
- **Given** the dictionaries available to the application
- **When** the reader opens Spell Checker ▸ Language
- **Then** it lists every available language plus Automatic, which names the language it resolved from the system
- **And** the reader's choice is used for checking and is remembered per instance

### 31.20 No dictionary means no checking, never the wrong language
- **Given** Language is Automatic and no available dictionary matches the system language
- **When** spell checking is on
- **Then** nothing is underlined, and the menu says why
- **And** choosing a language from the list makes checking work
- **And** a document is never graded with another language's dictionary

### 31.21 A reader can add a language themselves
- **Given** a Hunspell dictionary for any language, whatever its licence
- **When** the reader places it in the documented dictionaries folder
- **Then** its language appears in Spell Checker ▸ Language and checks like a delivered one
- **And** a dictionary that cannot be read is left out and named in the log, and every other language is unaffected

### 31.22 Spell checking lives on the Edit menu and the context menu only
- **Given** any window
- **When** the reader looks for the spell checker's commands
- **Then** Edit ▸ Spell Checker and the editor's context menu offer the same items, in the same order and state
- **And** none is on the toolbar
- **And** every item has an access letter, while letters last in a long list of languages
- **And** none has a keyboard shortcut by default, though the reader can bind one to Enabled

### 31.23 Spell checking costs nothing while off
- **Given** spell checking is off
- **When** the application runs
- **Then** no dictionary is held in memory and no spell-checking work runs
- **And** turning it off releases the dictionary in use and stops any check in progress

### 31.24 Checking a large document never stalls the window
- **Given** a large document
- **When** the reader turns spell checking on, or edits it
- **Then** the window stays responsive while the check completes

---

## 32. Updates, installing and removing

**Automatic checks**: whether the application asks by itself, once a day and again within the hour
after a check that failed, if a newer version has been released. **Update information**: the small file, signed by the project,
that each release carries to say which version it is.

### 32.1 Nothing is sent without consent
- **Given** a reader who has not agreed to automatic checks
- **When** the application starts and runs
- **Then** it makes no network request about updates

### 32.2 The reader is asked once
- **Given** a reader who has never been asked about automatic checks
- **When** they launch the application for the second time, whether bare or with files. A launch, here, is the first session to open while none was.
- **Then** a notice in one session, the one whose window was last in front, asks whether to check automatically, saying who would be asked and how often, failed checks included, and nothing asks on the first launch
- **And** once it has been answered in any session, that answer holds in every session, and none asks it
- **And** once it has been on screen it is not asked again after every session has closed, whether it was answered, ignored or answered on the Help menu first; unanswered, automatic checks stay off
- **And** if its session ends while it is unanswered, another open session shows it
- **And** the status bar says the question only once it is on screen, and never over a message already up, such as the count of recovered documents (22.8)

### 32.3 Consent can be changed at any time
- **Given** a reader who has answered the question either way
- **When** they change Check for Updates Automatically on the Help menu
- **Then** the new choice applies at once, in every window of every session, and is kept after a restart
- **And** a choice that could not be saved at that moment is saved later, and no automatic check is made meanwhile on an answer that can no longer be read

### 32.4 A newer release is announced once, quietly
- **Given** a reader who agreed to automatic checks, and a release newer than theirs
- **When** a check completes
- **Then** one notice, however many sessions are open, in the session whose window was last in front, names the new version and offers its release notes, without taking the keyboard or interrupting typing
- **And** if that session ends while the notice is unanswered, another open session shows it, unless automatic checks have been turned off meanwhile
- **And** a notice of a failed update is not replaced by it: it follows once that one is gone
- **And** it, the first-time question and the notice of a failed check are whole and usable in the narrowest window, as an export's notice is (25.32), with their buttons beside or beneath the text by the rule of 9.38
- **And** it is not otherwise repeated for that version while any session is open
- **And** once a later version is announced, the notice of an older one is taken down
- **And** one still waiting to be shown does not appear once the reader has seen or answered that version, has turned automatic checks off, or has been told that there is nothing newer

### 32.5 What the reader is doing comes before updates
- **Given** a notice about updates
- **When** a prompt or notice about a document, or about a file just exported, is in the same corner, whichever came first
- **Then** the other is shown alone, and the one about updates is on screen once it goes
- **And** standing aside answers nothing: the first-time question returns with its answers, and until it has been on screen it has not been put (32.2)
- **And** a notice in a minimised or hidden window has not been on screen: it counts once its window is the one in use

### 32.6 A skipped version stays skipped
- **Given** a reader who chose to skip a version, in any session
- **When** later automatic checks find that same version
- **Then** no notice appears, and a still newer version is announced as usual
- **And** skipping an older version does not bring back a newer one skipped before

### 32.7 A check the reader asked for always answers
- **Given** any update setting, and a version skipped or not
- **When** the reader chooses Check for Updates
- **Then** they are told that a version is available, that they have the latest, or that the check failed and why
- **And** a release that carries no update information counts as no newer version known, not as a failure
- **And** however a check ended, one that broke off without an answer included, the next can begin
- **And** an answer that comes while an update is under way leaves the notice of that update up

### 32.8 An automatic check that fails says so quietly
- **Given** a computer that is offline or cannot reach the release
- **When** an automatic check fails
- **Then** the status bar of the window in front reports the failure for a moment and nothing else appears, or does so once a notice of a failed update is gone, the keyboard stays where it was, the application is not delayed, the reason is logged, and it is tried again later
- **And** the report covers no other status message, nor a lost file's (16.16); where one stays up throughout, the log alone holds the failure
- **And** a release that carries no update information is no failure (32.7), and a check whose consent was withdrawn meanwhile reports nothing

### 32.9 Only the project's own update information is believed
- **Given** update information that is altered, incomplete, not signed by the project, about another program or none, or offered over an unencrypted connection
- **When** the application receives it
- **Then** no version is offered from it
- **And** a copy built without the project's key believes nothing, so it neither asks the question nor checks by itself, and says so when the reader asks it to check

### 32.10 An update never goes backwards
- **Given** genuine update information for the running version
- **When** it is checked
- **Then** no update is offered, and it counts as the latest
- **And given** genuine information for a version older than the running one, or than any the application was told of before, in this run or an earlier one, **Then** the check has failed: nothing is offered from it, and nothing says that the reader has the latest version
- **But given** a copy built from source, which may be ahead of every release, **Then** its own version does not make a check fail: the reader who asks is told that nothing newer has been announced, and an automatic check says nothing
- **And given** a session still running a newer version than the one a check found, **Then** it says that nothing newer has been announced, and not that the reader has the latest version
- **And** only what the project signed counts as told of before: neither a version found installed on disk, nor one a rehearsal named, which leaves nothing behind that a published copy would go by, its time of asking included

### 32.11 Each copy is told how it is updated
- **Given** a newer version
- **When** the notice about it appears
- **Then** a published copy is offered the update where it can make it (32.19) and is otherwise sent to the release's page, and a copy built from source is told to update the source and install again, by a route that works on its platform: the install script on Linux and macOS, the Windows packaging guide on Windows
- **And** only the installers the project's own repository packages are published copies: one a fork packages counts as built from source, although it carries the project's keys
- **And** a packaging run fails, on every platform, when a copy in its installers is marked as the other kind, and a copy built for the tests is never marked as published
- **And** a copy built to rehearse an update, which asks only its own machine, says so wherever it says its version, and is never accepted as a published one

### 32.12 Only the project's own installer is downloaded
- **Given** genuine update information for a newer version
- **When** the reader chooses Update and Restart
- **Then** what is downloaded is that version's installer for this kind of computer, from the project's own release, over an encrypted connection throughout
- **And** information that names no usable installer for this computer still announces the version, without offering the update

### 32.13 Nothing is run but what the project signed
- **Given** a downloaded installer that is altered, cut short, too long, or exchanged after it was downloaded
- **When** it is about to be used
- **Then** it is not started, nothing of it is kept, the installed version is unchanged, and the reader is told why
- **And** a download is out of other users' reach while it exists, and one left behind by an earlier run is never used, only removed

### 32.14 An update can be followed, and cancelled
- **Given** an update the reader has chosen
- **When** it downloads, is checked and gets ready, for however long that takes
- **Then** a notice says how far it is and offers to cancel it, until the sessions begin to close, and the reader goes on working
- **And** when the window that holds the notice closes, another window of that session shows it
- **And** each new line it says is placed afresh by the rule of 9.38, with the same Cancel button: beside a short line, beneath one of more
- **And** the notice is in the session where the update was chosen, which alone can cancel it
- **And** cancelling brings the offer back, so that the version can be chosen again, and leaves nothing of the update behind, or only for the moment an installer takes to end
- **And** that session is as before the moment Cancel is pressed, what was given up for the update unsaved again, whether or not the Manager answers

### 32.15 Updating loses no work
- **Given** open sessions and windows, some with unsaved documents
- **When** the update is ready to replace the application, and not before
- **Then** each unsaved document is asked about as on any quit, and no window of any session closes until every question in every session is answered
- **And** such a question, which comes up by itself, takes an Enter for Cancel, so that one meant for the document neither saves nor closes; on an ordinary close or quit Enter still saves
- **And** once every question is answered nothing more is asked: what was discarded is discarded, even if its file goes meanwhile, and whatever else has come to be unsaved since, such as a document whose file another program has deleted, is kept and offered when its session returns, as at a sign-out; where it cannot be kept, the update is called off
- **And** refusing any question cancels the update and leaves every window and every unsaved change as it was, those given up a moment earlier included
- **And** a system that is ending the application calls the update off, and nothing given up for the update is lost by it
- **But** a session that has already closed for the update has given up for good what was discarded in it, even if the update is then called off
- **And** however the update is called off, even after every question was answered, text that is still unsaved is asked about again by any later close or quit, and nothing of the update holds one up
- **And** a PDF being exported is finished first
- **And** after the update the windows of every session return as they were

### 32.16 An update already installed is not installed again
- **Given** several running sessions or copies that announced the same version, and that version or a later one since installed, from one of them or in any other way
- **When** the reader chooses Update and Restart in another copy
- **Then** nothing is installed again, that copy's windows and documents stay as they are, and it says that the version is used the next time it starts
- **And** a check in such a copy says the same and offers no update

### 32.17 A failed update leaves a working application
- **Given** an update that fails, is refused or is interrupted at any point
- **When** it does so before the application has closed
- **Then** every session stays open, or is started again if it had closed for the update, one its reader quit excepted, any question about closing is taken back, and the reader is told why, in the session where the update was chosen, and offered the release's page
- **And** however far it came, a working version starts the next time, and no partial download is used
- **And** the one exception is Windows with another copy open: cut off in the moment its files are exchanged, the application may need its installer run again, which repairs it

### 32.18 A failure after the application closed is told at the next start
- **Given** an update that failed after the application had closed for it
- **When** the installer starts the application again
- **Then** a notice says that it was not updated and why, in plain words, and offers the release's page, whether the launch opens windows of its own or joins a copy already running
- **And** every session that was open before comes back, the previous version's included
- **And** where the installer is gone or does not answer at that moment, so that nobody else can, the session manager starts every session again, and the one where the update was chosen says so
- **And** nothing else about that start differs: what the installer said is never opened as a document or shown as it was given

### 32.19 A copy that cannot replace itself links to the release page
- **Given** a Linux package, a copy on Windows or macOS that is not where the project's installer puts it, one on macOS that the user cannot replace, or a separate copy beside the one that keeps the saved windows
- **When** a newer version is found
- **Then** the notice links to the release's page and does not offer Update and Restart

### 32.20 A copy installed for all users needs one confirmation
- **Given** a copy on Windows that was installed for all users
- **When** the reader chooses Update and Restart
- **Then** the only thing asked of them besides their unsaved documents is Windows' own prompt for approval, once, before anything closes
- **And** refusing it leaves the application open and unchanged, and it says that approval was not given
- **And** the new version runs with the user's own rights

### 32.21 Two copies do not update at once
- **Given** two sessions, or two running copies of the same installation
- **When** the reader chooses Update and Restart in both
- **Then** there is one installation, and the other says that another update is in progress, or that the version is installed already (32.16)
- **And** on Windows an installation for one user and one for all users that share a folder do not change it at the same time either: the later installer changes nothing

### 32.22 On macOS a new version that cannot start gives way to the previous one
- **Given** an update on macOS whose new version ends before it has a window and has either heard from its session manager or stopped waiting for one
- **When** the application restarts
- **Then** the previous version, the original itself and not a copy, is back in its place and starts, every session that was open returns unless the new version's session manager had already begun to open them, and it says that the update failed
- **And** neither that start nor a later one is held up by a question from macOS about reopening windows

### 32.23 A release that copies could not follow is refused before it is published
- **Given** a release that installed copies could not be told about or led to: it carries no key of the project, its tag is not its version, or its update information would be refused by its own copies or by those of the release before
- **When** the release is prepared or packaged
- **Then** it is refused, with the reason
- **And** a fork, whose copies need no key, is told apart by what GitHub says of it and not by its name alone, so that the project under a new name is refused rather than taken for a fork

### 32.24 The project signs only for installers its own packaging made
- **Given** a published release on which any installer is not the one the packaging run for that release made, whatever the checksums beside it say
- **When** its update information is about to be signed
- **Then** nothing is signed, and the installer is named

### 32.25 An announced release keeps its installers
- **Given** a release that already carries its update information
- **When** its packaging is run again
- **Then** its installers stay as they are, and the run fails and says how they can be replaced

### 32.26 No server keeps an update waiting
- **Given** a server that stops answering, or sends so slowly that it would never finish
- **When** the application checks for an update, or downloads one
- **Then** the check has failed within a limited time, whatever the server went on sending
- **And** a download goes on for as long as it makes reasonable progress, within a generous limit, and is given up as a failed update once it does not

### 32.27 A request about updates does not say who asks
- **Given** a check for an update, or the download of one
- **When** the request is sent
- **Then** it names the application, and neither its version nor anything else about this copy, the computer or the reader

### 32.28 The previous version is kept until the new one has shown itself
- **Given** an update that keeps the previous version to go back to, and a new version that has not opened a window yet
- **When** time passes, or another copy is started
- **Then** the previous version is still there for as long as the update watches the new one, a day at most
- **And** after a restart of the computer it is still there until a copy of the application has opened a window, or the system clears its temporary files

### 32.29 What the application leaves running does not stand in an installer's way
- **Given** a Scribobulate that has just closed, whether the user or the installer closed it, and any program of its own that ends later than its windows do
- **When** it is updated, installed over or uninstalled, with questions asked or without
- **Then** the installer waits for those programs, for a limited time, and finishes: the new version is there whole, or nothing of the application is left

### 32.30 An installer waits for and closes only the application it is changing
- **Given** other programs that run from elsewhere, another installation of Scribobulate or a program of the same name among them
- **When** Scribobulate is updated, installed over or uninstalled
- **Then** they go on running, and the installer does not wait for them

### 32.31 Installing over an open copy loses no work
- **Given** Scribobulate open with changes that have not been saved
- **When** another version is installed over it, with questions asked or without
- **Then** those changes are still open, or come back at the next start
- **And** an installation that cannot be done says so, and leaves the installed version working

### 32.32 An installation that fails leaves the version that was there
- **Given** an installed version of Scribobulate on Windows
- **When** installing another over it fails part way or is cancelled, by an update or by hand
- **Then** every file of the installed version is as it was, nothing of the other is left, and it starts
- **And** a file of the user's own in the same folders is left as it is, also when it was saved meanwhile
- **And** one in a folder of the user's own there stays through every installation and update, whatever it is called
- **And** what could not be put back, a file, a shortcut or a file association, is named in a list in the installation, and the reader is told where that is and to install Scribobulate again
- **And** what an installation cut off part way kept for this is gone after the next installation, and after an uninstall

### 32.33 Every session agrees before any closes
- **Given** several open sessions, some with unsaved documents
- **When** the reader updates from any of them and the installer is ready
- **Then** the sessions ask about their unsaved documents one at a time, the one where the update was chosen first and each next one once the one before has agreed, so that no two questions cover each other
- **And** the question asked is in front of every other session's window and has the keyboard; on macOS, a reader who has gone on to another program keeps the keyboard there
- **And** none closes until all have agreed, however long a reader takes over a question, within the time the installer waits for an answer
- **And** after one refuses, those not yet asked are asked nothing
- **And** meanwhile the session where the update was chosen says that answers are awaited in the open sessions, and offers to cancel
- **And** while an open session has yet to be heard from, before anything is downloaded, that notice says instead that it waits for another session, not for an answer, and offers to cancel
- **And** a session that has agreed takes no input in any of its windows, each of which says why, until the update goes ahead or is called off: the title bar's close does nothing, and a dialog still open is closed, a file dialog too, with word that nothing was saved or opened; where the update was chosen, cancelling stays usable by pointer and keyboard, also in a window opened over the others meanwhile
- **And** a window already answered with Discard does not close by its title bar while the update can still give its text back
- **And** a quit in a session that is being asked or has agreed first makes unsaved again what was given up for the update, then asks as any quit does, and no session closes while it asks; where that is cancelled, or leaves the session open, the update is called off; where the update was chosen, quitting calls it off
- **And** refusing in any one, or cancelling or quitting where the update was chosen, leaves every other session open and nothing installed
- **And** so does a session that does not answer, one that cannot be asked, one that crashes or is killed while asked, and one that does not close in time
- **And** the notice then says which: a session that crashed or was killed while asked did not answer, and only one that runs and cannot be reached has to be closed and opened again
- **But** a session other than that one, quit by its reader meanwhile, is simply closed, and the update goes on for the others
- **And** a separate copy is asked nothing and holds nothing up
- **And** on macOS, a session that is open at the moment the application would be replaced ends the update, and nothing is replaced

### 32.34 An update brings back every session that was open
- **Given** several open sessions
- **When** the update is installed, or is called off or fails after they began to close
- **Then** exactly the sessions that were open return with their windows, each once, under the names their readers gave them, one its reader quit excepted
- **But** one quit in the very moment the sessions close comes back all the same, and so does one that was quit later, where the Manager was lost while they closed and another starts within the hour
- **And** the one where the update was chosen is in front with the keyboard, and the others open behind it, unless the reader has gone on to another program
- **And** a list of them that is more than an hour old starts nothing
- **But** an update by a copy that runs as administrator starts nothing when it is installed, and starts no ordinary session again when it is called off (33.22, 33.24)
- **But** where the new version's Manager cannot run, only the one where the update was chosen returns by itself; the others open when their reader opens them, or with the next Manager within the hour

---

## 33. Sessions

### 33.1 Sessions stay out of the way
- **Given** someone who has never used the Sessions menu
- **When** they start, use and close the application
- **Then** nothing asks about sessions, and their windows, titles and files are as they were without the feature

### 33.2 New gives a blank everyday session
- **Given** the everyday session, with any documents open
- **When** the user chooses Sessions ▸ New
- **Then** it asks about unsaved changes as closing does, and ends with one blank window
- **And** cancelling leaves every window and document as it was
- **And** a window opened while it asks stays open, and the blank window keeps the zoom and the chrome
- **And** a quit or an update that begins to ask gives New up, and New does nothing while an update asks

### 33.3 New in a named session clears nothing
- **Given** a named session, whether or not the everyday session is open
- **When** the user chooses Sessions ▸ New
- **Then** the everyday session comes forward with the windows it has or remembers, and the named session stays as it is

### 33.4 Save As turns the running copy into the named session
- **Given** any running session, with or without unsaved changes
- **When** the user saves it under a name no session has
- **Then** the same windows stay open with their text, unsaved changes and undo history, and their titles show the new name
- **And** launches for the new name reach this copy, launches for its old name do not, and it can be saved under another name again

### 33.5 Save As never replaces an open session
- **Given** a session with the chosen name is open in another process, even one that is not responding
- **When** the user saves under that name
- **Then** an error says that session is open, and neither session changes

### 33.6 Replacing a closed session is confirmed
- **Given** a closed session with the chosen name
- **When** the user saves under that name
- **Then** they are asked first, and told if that session holds recoverable unsaved work
- **And** declining changes nothing

### 33.7 A failed Save As changes nothing
- **Given** the new session cannot be written, for whatever reason
- **When** the user saves under its name
- **Then** an error says why, and the running copy is still the session it was, with its unsaved work still protected

### 33.8 The old session keeps the right things
- **Given** a session that is saved under a new name
- **When** the old one is next opened
- **Then** the everyday session opens blank, and a named one opens the windows it had at that moment
- **And** neither offers unsaved work that went to the new session
- **But** if the application dies in the moment between the new session being whole and the everyday one being cleared, the everyday session opens the windows it last saved, and still none of the unsaved work that had gone to the new one

### 33.9 A crash after Save As belongs to the new session
- **Given** a copy that was saved under a new name
- **When** it crashes with unsaved work
- **Then** the new session offers that work and reports the crash, and the old one does neither

### 33.10 The Manager's window lists the sessions
- **Given** any number of named sessions, however they were created
- **When** the user chooses Sessions ▸ Manage
- **Then** the Manager's window lists the everyday session and each named one by its name as typed, says which are open, and stays right as they open and close; choosing it again brings that window forward
- **And** opening a session starts it, or brings it forward if it is already open

### 33.11 The Manager adds, renames and deletes sessions
- **Given** the Manager's window
- **When** the user adds, renames or deletes a session
- **Then** the change is there at once and is kept, and a name already in use or not allowed is refused with the reason
- **And** deleting asks first, mentions any recoverable unsaved work, and never touches the documents themselves
- **And** renaming an open session changes it where it runs, with its windows, unsaved changes and undo history, and leaves no session of the old name
- **And** the everyday session can be neither renamed nor deleted

### 33.11a Deleting an open session closes it first
- **Given** a session that is open
- **When** the user deletes it in the Manager and confirms
- **Then** it closes, asking about unsaved documents as Quit does, with the question in front, and only then is it deleted
- **And** if the user cancels, or the session does not answer, it stays as it was, open and undeleted, and the Manager says so
- **And** a session in which a separate copy works is neither asked nor closed, and the Manager says why

### 33.11b The Manager closes a session
- **Given** the Manager's window, and an open session selected in it, the everyday one included
- **When** the user chooses Close Session
- **Then** that session quits as its own Quit has it: it asks about unsaved documents, with the question in front, and opens later with the windows it had
- **And** the other sessions and the Manager's window stay open, and the list shows the session closed
- **And** if the user cancels, stops waiting, or the session does not answer, it stays open as it was, and the Manager says so
- **And** Close Session cannot be chosen for a session that is not open, nor while another change is under way

### 33.12 The menu opens a session directly
- **Given** at least one session besides the running one
- **When** the user opens Sessions ▸ Open
- **Then** the sessions are listed, and choosing one starts it or brings it forward
- **And** choosing one again while it is starting starts no second copy

### 33.15 Existing ways of starting it still work
- **Given** any command, launcher, script or file association that started the application before the Manager existed
- **When** it is used
- **Then** it does what it did: the same session, the same documents, the same switches answered

### 33.16 A file goes to the everyday session, wherever it is opened from
- **Given** any sessions running, started in any order
- **When** a document is opened from the desktop's file manager without naming a session
- **Then** it opens in the everyday session, started if need be, and that window comes to the front
- **And** one opened by starting the application with `--instance NAME`, from the file manager or anywhere else, opens in that session
- **And** on macOS, where the system hands a document to the copy that has run longest, a separate copy started without a name (`-n`) in that place keeps it
- **And** if the everyday session cannot be started, it opens once, in the session that was handed it

### 33.17 An editor starts with its launch's surroundings
- **Given** a launch from a terminal or launcher with its own environment and current folder
- **When** it starts a session
- **Then** the session has that environment and folder, and the Manager started with it keeps neither its terminal nor its files open

### 33.17a Closing the terminal closes nothing
- **Given** a session started from a terminal on Linux or macOS, with text typed a moment ago
- **When** that terminal is closed
- **Then** the session and the Manager stay, no text is lost, and the session goes on as before
- **And** ending the session in the terminal itself, as with Ctrl+C, still ends it

### 33.18 Losing the Manager closes nothing
- **Given** open sessions, some with unsaved documents
- **When** the Manager crashes or is ended, or none can be started within 30 seconds of a launch
- **Then** every session stays open with nothing asked, and can be edited, saved and quit as before
- **And** what needs the Manager is unavailable in it until it is started again: Check for Updates, the choice of automatic checks, the commands of the Sessions menu, and the news and questions about updates that were on screen
- **And** the choice of automatic checks still shows as the reader last made it, also where no Manager ever came, and with no tick box at all where it is not known
- **And** the status bar of each of its windows says so briefly, as soon as the Manager's end is seen or the 30 seconds are over, and covers no standing report of a lost file
- **And** an update that was under way in a session still open is off: the reader can go on typing at once, and text given up for the update is unsaved text again
- **And** a check or an update the reader waited for is answered, by a notice that it failed
- **And** a session without a Manager starts and joins no other, and while it is open a Manager that a later launch started installs no update
- **And** another account of the same computer cannot keep a Manager from starting, by taking first the place where the two programs meet
- **And** a Manager that only does not answer is neither waited for nor replaced, for as long as its connection holds what editors tell it, and a copy started with `--new-instance` depends on none
- **But** a session so stuck that for about a minute it takes none of the progress of a download loses its connection, and goes on without a Manager as above
- **And** the Manager ends no session of its own accord: after an upgrade it serves until the last session closes, and an installer's request that it leave is heeded only while no session is open and no update is under way

### 33.19 The Manager is not noticed
- **Given** any session open
- **When** the user looks at the taskbar, Dock or application switcher
- **Then** the Manager appears there only while its window is open, and it ends when the last session closes
- **And** a session whose lock cannot be read counts as open

### 33.19a No session takes the Manager with it
- **Given** several open sessions
- **When** any of them ends, however it ends, the one that started the Manager included
- **Then** the Manager goes on, and so do the other sessions
- **And** where the system is told to end everything a launch started, as stopping a systemd scope does, a Manager started by an editor of that launch ends with it, and the next launch starts another
- **And** on Windows, where the sessions share a session bus that the first of them started, they go on when that ends too, with it or by itself: each can be edited, saved and quit as before
- **And** such a session is never opened a second time meanwhile: a launch for it, which cannot reach it, opens its file in a copy of its own that neither restores nor saves the session, and a session that was not open starts as usual

### 33.22 A copy run as administrator installs an update and starts nothing
- **Given** a copy on Windows whose editor and session manager both run as administrator, with a newer version found
- **When** the reader chooses Update and Close, which the notice offers with word that the application closes and has to be opened again once the installer says that it is done
- **Then** every session asks and agrees as for any update, the last step says that every session closes, the new version is installed, and nothing is started
- **And** the installer says in a message how it ended, its failure too
- **And** opened within the hour, every session that was open comes back with the rights of that start, the one where the update was chosen included

### 33.23 An ordinary program cannot start an update that would install as administrator
- **Given** a session manager that runs as administrator
- **When** an editor that does not, or a program posing as one, asks for the update
- **Then** nothing is downloaded or installed
- **And** an ordinary editor's notice of a newer version leads to its release page
- **And** news nobody asked for goes to a session that runs as administrator, where one is open, before any other
- **But** a session manager that does not run as administrator treats every editor alike

### 33.24 Calling such an update off brings nothing back as administrator
- **Given** an update by a session manager that runs as administrator
- **When** it is called off, or its installer does not go on, after sessions have closed
- **Then** only the sessions that ran as administrator are started again
- **And** where one stays closed, the reader is told that the sessions that closed have to be opened again

### 33.25 The list names every other session
- **Given** named sessions on disk, or a named session running
- **When** the user opens Sessions ▸ Open
- **Then** it lists every session but the one running, the everyday one first and each named one by its name as typed, one still open for the first time included
- **And** a start that was refused or crashed before anything was saved is not listed
- **And** the submenu is greyed while there is none to list

### 33.26 Quitting while New is asking asks again
- **Given** New asking about unsaved changes in the everyday session, some already answered with Discard
- **When** the user quits, or the system ends the application
- **Then** New is given up, nothing it was told to discard is lost, and the quit asks about it as it would have

### 33.27 A copy that depends on no Manager offers no session commands
- **Given** a copy started with `--new-instance`, or one whose session another copy holds
- **When** its Sessions menu is opened
- **Then** its commands are greyed

### 33.28 A session that cannot be reached is said
- **Given** a session chosen from the Sessions menu
- **When** it cannot be started, or is running and does not come forward when asked
- **Then** the status bar of the window where it was chosen says so for a while, by the session's name, with no dialog
- **And** no other copy is started beside one that is running

### 33.36 A Manager that runs as administrator changes no session
- **Given** a session manager on Windows that runs as administrator, with rights the user's other programs lack (not so with User Account Control off)
- **When** its window is opened
- **Then** it lists the sessions and brings open ones forward, and says why it starts, adds, renames, deletes and closes none
- **And** a change that a crash cut short is left for a Manager that does not

### 33.37 A change that is cut short loses nothing
- **Given** a session being renamed or deleted
- **When** the session manager or the session ends partway, or the session does not answer in time
- **Then** the session is found whole under its old name or its new one, never under both and never in part, and a delete that had not begun leaves it as it was
- **And** a session that was not answering does not rename itself once the Manager has said that it was not renamed

### 33.38 A session opened meanwhile is never deleted or replaced
- **Given** a closed session the user has chosen to rename or delete
- **When** it is opened, or a session takes the new name, before that is done
- **Then** the Manager says that nothing was changed and why, and both sessions are as they were
- **And** a session holding more unsaved work than the question mentioned is not deleted
- **And** a session started while its rename or delete is being done opens as it is afterwards, and one that could not wait for that (8.21) neither replaces what has changed since with its own windows nor brings back a session that is gone

### 33.39 The Manager's window holds nothing up
- **Given** the Manager's window open
- **When** it cannot be shown, is closed, or the last session closes while it is open
- **Then** open sessions and updates go on as without it, and a window that cannot be shown is said in the status bar of the one where it was asked for
- **And** the Manager stays while its window is open, and ends when that is closed and no session is open

### 33.40 What the user asks to see comes to the front
- **Given** the Manager's window or a session's windows open anywhere: behind other windows, minimised, or on another desktop
- **When** the user chooses Sessions ▸ Manage, or opens that session from the Manager or from Sessions ▸ Open
- **Then** the Manager's window, or the window of that session that last had the focus, is in front, on screen and has the keyboard
- **And** a session that was not open does the same with the window that was in front when it closed, once it has started
- **But** where the user has gone on to work in another application meanwhile, nothing takes the keyboard from it

### 33.41 Closing the Manager's window closes no session
- **Given** the Manager's window with any session selected
- **When** the user presses Done, Escape or the window's own close button
- **Then** only that window closes, and every session stays as it was
- **And** no control in it is called just "Close": the one that ends a session says so, and stands with the others that act on the selected session, apart from Done
