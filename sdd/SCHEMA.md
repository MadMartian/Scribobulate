# Schema Reference

Exact shapes of the contracts Scribobulate exposes or consumes. TECH.md describes
which components exist and where the boundaries fall; this document describes the
precise structure of what crosses them.

## GAction interface

Every command reachable from more than one surface — menu bar, context menu,
toolbar, keyboard accelerator, or the `org.gtk.Actions` D-Bus interface GIO
exports for a `GtkApplication` — is a single `gio::SimpleAction`. The action name
and its parameter/state types are the contract; the surfaces are interchangeable
views onto it. Because GIO exports these over D-Bus, this table is also the
external automation surface: tests and tooling drive the application by
activating these names rather than by synthesising input events.

Actions are registered in two scopes. **Application-scoped** (`app.`) actions are
registered once on the `Application` and are valid whether or not a window is
open. **Window-scoped** (`win.`) actions are registered per window; each open
window has its own instance, and a stateful `win.` action's state is that
window's state, not a global.

A **stateless** action carries out a command on `activate`. A **stateful** action
additionally holds a value: boolean-stateful actions back a checkbox or toggle,
and string-stateful actions back a radio group where the state names the selected
member. For a stateful action the work is driven by `change-state`, not
`activate`.

### Application-scoped actions (`app.`)

| Action | Parameter | State | Description |
|--------|-----------|-------|-------------|
| `app.new` | — | — | Open a new empty document window. |
| `app.open` | — | — | Present the file chooser and open the chosen file. |
| `app.quit` | — | — | Quit the application, prompting for unsaved documents. |
| `app.session-save-as` | — | — | Ask for a name and become the session of that name (TDD 33.4). Disabled in a separate copy (`--new-instance`), and once a copy goes on without a session manager. |
| `app.session-manage` | — | — | Have the session manager show its window, or bring it forward (TDD 33.10). Disabled as `app.session-save-as` is. |
| `app.play-animations` | — | `b` | Whether animated images play (TDD 27.5). |
| `app.spell-check` | — | `b` | Whether spell checking is on (TDD §31). Never disabled: with no dictionary to use, the Language menu says why nothing is marked. |
| `app.spell-language` | `s` | `s` | The language checked, a dictionary's tag (`en_GB`), or `""` for the system's. Radio group backing Spell Checker ▸ Language. |
| `app.check-for-updates` | — | — | Ask now whether a newer version is out, and answer whatever comes back (TDD 32.7). |
| `app.update-failed` | `s` | — | Say that an update failed, in one of the words of [`--update-failed`](#a-failed-update---update-failed). Asked for by a launch that joined this copy; in no menu (TDD 32.18). |
| `app.automatic-updates` | — | `b` | Whether the application checks by itself, once a day and again within the hour after a check that failed (TDD 32.3). Disabled in a build with no public key. |
| `app.about` | — | — | Show the About dialog. |
| `app.markdown-help` | — | — | Show the bundled Markdown reference. |
| `app.preview-theme` | `s` | `s` | The active reading theme, identified by theme id. Radio group backing the theme menu. |
| `app.pick-preview-theme` | `s` | — | Select the reading theme named by the target; delegates to `app.preview-theme`'s state. |
| `app.split-swap` | — | `b` | Whether the split panes are swapped, for every tab of every window. |
| `app.split-orientation` | — | `b` | Whether the split is stacked vertically, for every tab of every window. |
| `app.show-toolbar` | — | `b` | Whether the toolbar is shown, in every window. |
| `app.show-tbtn-<id>` | — | `b` | Whether one toolbar section is shown, in every window. Seven actions, `<id>` ∈ `file`, `edit`, `format`, `annotate`, `view`, `split`, `zoom`. Each is *enabled* only while `app.show-toolbar` is on, and unticking the last still-shown section turns `app.show-toolbar` off rather than changing its own state, so no empty bar is reachable. |

### Window-scoped actions (`win.`)

| Action | Parameter | State | Description |
|--------|-----------|-------|-------------|
| `win.save` | — | — | Write the document to its current path. |
| `win.save-all` | — | — | Write every tab in this window that needs saving (dirty, or clean over a deleted backing file). Untitled tabs get Save As one at a time. |
| `win.save-as` | — | — | Choose a new path and write the document there. |
| `win.rename` | — | — | Change the filename of the document's backing file, within its own directory (never a move). Enabled only for a titled, clean document whose file is present; an in-flight write is refused by the write gate at apply time rather than by the enabled state. |
| `win.reload` | — | — | Discard in-memory changes and re-read the file from disk. |
| `win.auto-reload` | — | `b` | Whether external file changes are picked up automatically. |
| `win.copy-path` | — | — | Copy the document's filesystem path to the clipboard. |
| `win.copy-document` | — | — | Copy the whole document source to the clipboard. |
| `win.export` | `s` | — | Write the document to a presentation format at a chosen path. Targets below. Enabled whenever the tab holds a document, **including untitled and unsaved ones** — an export reads the buffer, never the disk file. |
| `win.copy-link-location` | — | — | Copy a link's destination URL: the link a context menu was opened on, else the Markdown link (or image) under the editor caret. Enabled while a right-clicked link is armed, or the editor is visible with a link under the caret. |
| `win.undo` | — | — | Undo the last editor-buffer change. |
| `win.redo` | — | — | Redo the last undone editor-buffer change. |
| `win.cut` | — | — | Cut the editor selection. |
| `win.copy` | — | — | Copy the selection. |
| `win.paste` | — | — | Paste the clipboard into the editor at the caret, replacing the selection. Enabled while an editor pane is visible; the clipboard is not consulted to decide that (TDD 9.37). |
| `win.delete` | — | — | Delete the editor selection without copying it. |
| `win.select-all` | — | — | Select the whole buffer. |
| `win.focus-in-editor` | — | — | Select the preview selection's text in the editor, scroll to it and focus it, switching Preview to Edit (TDD 9.41). Enabled while the preview is on screen and holds a selection. |
| `win.focus-in-preview` | — | — | Select the editor selection's text in the preview, scroll to it and focus it, switching Edit to Preview (TDD 9.41). Enabled while the editor is on screen and holds a selection. |
| `win.focus-here` | — | — | Ctrl+J; Edit ▸ Focus Here (relabelled "in Editor" / "in Preview" for where it leads) and the Edit toolbar's Focus Here button: runs whichever of the two above is enabled; when both are, the one leading away from the pane that last held focus (TDD 9.41). |
| `win.change-case` | `s` | — | Recase the editor selection. Targets below. |
| `win.spell-ignore-global` | — | — | Ignore the underlined word in every instance: the one a context menu was opened on, else the one the selection covers or the caret is in or touching. Enabled only while there is one. |
| `win.spell-ignore-instance` | — | — | The same, in this instance only. |
| `win.spell-ignore-available` | — | — | No effect. Enabled exactly when the two above are, so the Ignore Word submenu row greys with them. |
| `win.insert-emoji` | — | — | Open the platform emoji chooser at the caret. |
| `win.go-to-line` | — | — | Prompt for a line number and move the caret there. |
| `win.format` | `s` | — | Apply a Markdown formatting command. Targets below. |
| `win.find` | — | — | Reveal the find bar. |
| `win.find-replace` | — | — | Reveal the find bar with the replace row expanded. |
| `win.find-match-case` | — | `b` | Whether the find query is case-sensitive. Per ACTIVE TAB: the value lives on the tab and this action mirrors whichever tab is active, so activating it addresses the tab in front of the reader. |
| `win.find-whole-word` | — | `b` | Whether a find match must be bounded by non-word characters. Per active tab, as above. |
| `win.find-regex` | — | `b` | Whether the find query is a regular expression (GRegex) rather than a literal. Per active tab, as above. |
| `win.pick-find-history` | `s` | — | Fill a find-bar field from that tab's history. The target is the chosen entry VERBATIM, prefixed by one character naming the field (`f` find, `r` replace) — a fixed-position marker rather than a separator, because an entry is arbitrary text and no separator is safe in it. A find entry is also searched for immediately; a replacement is not. |
| `win.find-in-selection` | — | `b` | Whether the search is confined to a captured passage. Per active tab; **disabled** when there is no selection to capture and none already captured, which is the only find control whose availability depends on the document rather than on the query. Setting it true captures the current selection in whichever pane is visible; setting it false releases it. It can also untick ITSELF, when a re-render leaves the captured passage unresolvable. |
| `win.find-show-match` | — | — | Scroll to the find bar's current match and flash it. **Disabled** unless the bar's readout names a current match. |
| `win.annotate` | — | — | Attach a CriticMarkup comment to the selection. |
| `win.suggest` | `s`: `add`, `replace` or `delete` | — | Turn the selection into a suggested addition, replacement or deletion (TDD 17.79). Enabled exactly when `win.annotate` is. |
| `win.next-annotation` | — | — | Go to the next annotation in the document, wrapping at the end. |
| `win.prev-annotation` | — | — | Go to the previous annotation in the document, wrapping at the start. |
| `win.view-mode` | `s` | `s` | The window's view mode. Radio group; targets below. |
| `win.split-swap` | — | `b` | Mirrors `app.split-swap`, and forwards a change to it; disabled outside split mode. |
| `win.split-orientation` | — | `b` | Mirrors `app.split-orientation`, and forwards a change to it; disabled outside split mode. |
| `win.outline` | — | `b` | Whether the outline sidebar section is shown. |
| `win.annotations` | — | `b` | Whether the annotations sidebar section is shown. |
| `win.outline-expand-all` | — | — | Expand every outline node. |
| `win.outline-collapse-all` | — | — | Collapse the outline to its root headings. |
| `win.filter-outline` | — | — | Show the Outline pane if hidden, open its filter and focus the box; from inside an open box, close it. |
| `win.filter-annotations` | — | — | The same for the Annotations pane. |
| `win.show-statusbar` | — | `b` | Whether the status bar is shown. |
| `win.show-unsafe-images` | — | `b` | Whether images outside the document's directory are rendered. Per tab. |
| `win.allow-outside-links` | — | `b` | Whether links outside the document's directory may be opened. |
| `win.zoom-in` | — | — | Increase the preview zoom one step. |
| `win.zoom-out` | — | — | Decrease the preview zoom one step. |
| `win.zoom-reset` | — | — | Return the preview zoom to its default. |
| `win.new-window` | — | — | Open a new window on the same session. |
| `win.close-tab` | — | — | Close the active tab, prompting if it is dirty. |
| `win.next-tab` | — | — | Activate the next tab. |
| `win.previous-tab` | — | — | Activate the previous tab. |
| `win.nav-back` | — | — | Return to the place visited before the current one in this window's Back/Forward history. A *place* is a document and, when the reader arrived by following a link to a section of it, the position within that document — so this may switch tabs, or may only scroll the tab already active. Enabled only while there is an earlier entry — at the oldest it is insensitive rather than wrapping. Also carried by Alt+Left, `XF86Back`, and mouse button 8. |
| `win.nav-forward` | — | — | Return to the place a Back left, in this window's history — the exact inverse of `win.nav-back`, and likewise a document, a position within one, or both. Enabled only while a forward trail exists; any new navigation discards it. Also carried by Alt+Right, `XF86Forward`, and mouse button 9. |
| `win.select-tab` | `s` | `s` | The active tab, identified by tab id. Radio group backing the View ▸ Documents menu and the toolbar's Documents combo (one action, two surfaces). |
| `win.move-tab-new-window` | — | — | Detach the active tab into a new window. |
| `win.show-help-overlay` | — | — | Show the shortcuts window. Provided by GTK, not registered by this application. |

### Parameterised action targets

**`win.format`** — the target selects a `FormatCmd`. Unrecognised targets are
rejected and the action does nothing.

| Target | Effect |
|--------|--------|
| `bold` | Wrap the selection in `**`. |
| `italic` | Wrap the selection in `*`. |
| `strike` | Wrap the selection in `~~`. |
| `highlight` | Wrap the selection in `==` (mark). |
| `code-span` | Wrap the selection in a backtick code span. |
| `sup` | Wrap the selection in `^`. |
| `sub` | Wrap the selection in `~`. |
| `code-block` | Convert the selected lines to a fenced code block. |
| `quote` | Prefix the selected lines with `>`. |
| `bulleted-list` | Convert the selected lines to a bulleted list. |
| `numbered-list` | Convert the selected lines to a numbered list. |
| `task-list` | Convert the selected lines to a task list. |
| `hr` | Insert a horizontal rule. |
| `h1`–`h6` | Set the selected lines' heading level. Only levels 1 through 6 parse. |

**`win.view-mode`** — the target and the state share this value set.

| Target | Meaning |
|--------|---------|
| `edit` | Source pane only. |
| `preview` | Rendered preview only. |
| `split` | Both panes, side by side or stacked per `win.split-orientation`. |

**`win.change-case`** — recases the editor selection.

| Target | Effect |
|--------|--------|
| `upper` | UPPER CASE. |
| `lower` | lower case. |
| `title` | Title Case. |
| `toggle` | Invert each character's case. |

**`win.export`** — writes the document to a presentation format. Both targets go
through one pipeline and differ only in their final sink.

| Target | Effect |
|--------|--------|
| `html` | One self-contained HTML file: local images embedded as data URIs, styling from the active reading theme, heading anchors preserved. The sharing format. |
| `pdf` | A paginated PDF, resolved against the System theme's light resolution. The record format. |

**`win.select-tab`** and **`app.preview-theme`** take a free-form string: a tab id
and a reading-theme id respectively. Neither has a fixed value set — the valid
values are whatever tabs are open, and whichever themes resolve on the current
search path.

## Annotation storage format (CriticMarkup)

Annotations are stored inline in the Markdown document itself, as CriticMarkup,
rather than in a sidecar file. The document remains valid Markdown, and
annotations survive editing in any other tool.

| Form | Syntax | Meaning |
|------|--------|---------|
| Highlight with comment | `{==highlighted span==}{>>comment<<}` | A comment attached to a span of text. |
| Point comment | `{>>comment<<}` | A comment with no highlighted span. Also the fallback when a selection crosses block boundaries. |

Three further CriticMarkup kinds are **recognised but rendered inert** — parsed so
they are not mistaken for body text, but carrying no editorial behaviour:

| Form | Syntax |
|------|--------|
| Insertion | `{++inserted++}` |
| Deletion | `{--deleted--}` |
| Substitution | `{~~old~>new~~}` |

## HTML clipboard flavour

What a copy offers beside its Markdown text, and what a paste reads where another
application offers it. The module is `src/htmlclip.rs`.

| Platform | Clipboard type | Encoding |
|----------|----------------|----------|
| Linux, macOS | `text/html` (`public.html`) | UTF-8 |
| Windows | `HTML Format` | UTF-8 behind the CF_HTML offset header |

A paste also reads UTF-16 where a byte-order mark says so.

| In the copied HTML | Meaning |
|--------------------|---------|
| `<meta http-equiv="content-type" content="text/html; charset=utf-8">` | Always first. Without it some readers assume a legacy encoding. |
| `<meta name="generator" content="Scribobulate">` | Always second, written exactly so. A paste that finds it inserts the text flavour instead, so a copy from here comes back as its own source. |
| `☐ ` or `☑ ` | The start of a task item. A control would be dropped by most readers. |
| `<br style="mso-data-placement:same-cell">` | A line break within a table cell. Without the style a spreadsheet starts a new row there. |

Cell text is written as the document has it. A cell beginning `=`, `+`, `-` or `@` is not
neutralised: whether a spreadsheet evaluates it as a formula is the receiving application's
concern, not this flavour's.

## Crash-recovery swap file (`*.swap`)

A **swap file** is a periodic full-content snapshot of a dirty buffer, written to
`swap/` in the state directory (`$XDG_STATE_HOME/scribobulate/`, or its `instances/<name>/` for
a named instance) so an unclean exit does not discard unsaved work.
It crosses a boundary in time rather than between components — one process writes it, a
later one reads it — which is why its shape is pinned here rather than left to the code.

Filename: `<sanitized-stem>-<doc_id>.swap`. **The stem is cosmetic and is never parsed**;
`doc_id` is the identity and the header is authoritative.

```
+++scribobulate-swap 1          <- opening fence: magic + format version
doc_id = "3f2ac91b4d5e6f708192a3b4c5d6e7f8"
path = "/home/u/Documents/notes.md"
untitled = false
baseline_digest = "ae25375ee0bc0092275a5f0e9b031b5b-39"
on_disk = true
written_at = 1785634894
owner_pid = 4075958
app_version = "0.1.0"
+++                             <- closing fence, alone on its line
<the buffer's bytes, verbatim, to EOF>
```

| Field | Type | Meaning |
|-------|------|---------|
| `doc_id` | 32 lowercase hex chars | The document's identity for its tab's life — stable across a save, a Save As, a rename on disk, and a move to another window. Validated on read, because it is interpolated into a filename. |
| `path` | string, optional | The twin's absolute path. Absent for an untitled buffer **and** for a path not representable as text — which is why `untitled` is carried separately rather than inferred. |
| `untitled` | bool | Whether the document was never saved. Explicit, so a header that lost its `path` cannot silently become an untitled recovery. |
| `baseline_digest` | `<32 hex>-<len>` | FNV-1a 128 of the twin's content as of the last load or save, plus its byte length. Change detection, not integrity — it decides whether the file moved under the snapshot. |
| `on_disk` | bool, optional | Whether a file had been seen at `path`. The digest cannot say, since an empty file and a name never written digest alike. Absent for an untitled buffer and from earlier builds, where a non-empty baseline stands in for it. |
| `written_at` | int | Unix epoch seconds; drives the recovery notice's wording. |
| `owner_pid` | int | The writing process, for the liveness guard. |
| `app_version` | string | Which build wrote it. |

Three properties of the format are load-bearing rather than stylistic:

- **The first line identifies the file.** A file whose first line is not the magic is not
  ours: ignored, logged, and **never deleted** — the state directory is a shared place.
  A file that *is* ours but whose header will not parse is likewise kept, because it may
  be the only surviving copy of the user's work.
- **The terminator search is bounded** (first ~8 KiB / 64 lines). Past that the file is
  malformed. Content *after* the terminator is therefore unconstrained — the body may
  contain `+++`, `---`, or a whole nested frontmatter block.
- **No header value may serialise to a bare `+++` line.** Line breaks are escaped out of
  every externally-derived string before serialisation, and the result is verified before
  the file is written. This is not something the TOML serialiser provides — see ScrAP-233.

**A snapshot is written to `<name>.swap.tmp`, co-located, and renamed into place only
after a complete successful write.** Co-location is a correctness requirement: `rename(2)`
is atomic only within one filesystem. The temp carries `0600` from `open(2)` and the
rename carries that mode to the destination.

An orphaned `.swap.tmp` is therefore, by definition, a write that never completed — there
is nothing in it worth keeping and no way to distinguish a truncated one from a whole one
— so the startup scan **deletes it outright**. It matches the full `.swap.tmp` suffix
precisely: a stray `.tmp` belonging to anything else in this shared directory is left
alone, as is a foreign `.swap`, as is a *damaged* `.swap` of ours (which may be the only
surviving copy of the user's work).

The scan's one other deletion is a readable `.swap` of ours, not owned by a live
instance, whose body is byte-for-byte the content of the file its `path` names: it holds
nothing to recover, and kept, it would be recovered again on every launch (TDD 22.19).

A body containing a NUL byte is refused as malformed, as the document readers refuse a
NUL (TDD 1.4a): the file is kept, not recovered and not deleted.

A future version bump is readable-by-refusal: a file whose version this build does not
understand is left untouched for the build that does.

## Spelling dictionaries

A dictionary is a Hunspell pair, `<tag>.aff` and `<tag>.dic`, in one folder. `<tag>` is a
two- or three-letter language code, with a region after `_` or `-` where there is one:
`cy`, `en_GB`, `pt-BR`. A `.dic` with no `.aff` beside it is not a dictionary. Both files
are read in the encoding the `.aff` names on its `SET` line, Windows-1252 where it names
none. Refused: a file many times the size of any real dictionary, a `.dic` that lists
one word more than a thousand times, and an `.aff` with a conversion (`ICONV`, `OCONV`)
or a `BREAK` list longer than in any published dictionary, or the same `BREAK` row twice.
A dictionary that takes seconds over a word is not used again until checking is next turned
on.

Every folder below is read. Where two hold the same language, the earlier one supplies it.

| Order | Folder |
|-------|--------|
| 1 | `${XDG_CONFIG_HOME:-~/.config}/scribobulate/dictionaries/`; on Windows `%APPDATA%\scribobulate\dictionaries\` (the reader's own) |
| 2 | `${XDG_DATA_HOME:-~/.local/share}/scribobulate/dictionaries/` |
| 3 | each `$XDG_DATA_DIRS` entry → `…/scribobulate/dictionaries/` (those delivered) |
| 4 | Linux only: `/usr/share/hunspell/`, `/usr/share/myspell/dicts/` |

They are looked for at startup, and again whenever spell checking is turned on or off or
the language is changed.

**Automatic** (`app.spell-language` = `""`) takes the first name GLib gives for the system's
language and uses the dictionary with that tag; else its language alone (`fr` for `fr_CA`);
else the language's own country (`de_DE` for `de_AT`); else none. Another region's
dictionary is never substituted: with only `en_GB` present, `en_ZA` gets none.

## Ignored words (`ignored-words.toml`)

| Scope | File | Read by |
|-------|------|---------|
| Globally | `${XDG_CONFIG_HOME:-~/.config}/scribobulate/ignored-words.toml` (`%APPDATA%` on Windows) | every instance |
| This instance | `ignored-words.toml` in the instance's state directory, beside its `session.toml` | that instance |

A TOML table: each key is a dictionary's tag, each value a list of words ignored while
checking with it.

```toml
en_GB = ["Scribobulate", "pango"]
```

- A word matches as written. One written wholly in small letters also matches the word
  with a capital first letter and in capitals (`pango`, `Pango`, `PANGO`).
- Words are stored with a straight apostrophe, each accented letter as one character, and
  no soft hyphens. They match however the document writes them.
- Both files are read when spell checking is turned on or its language changes. The global
  one is read again when a window comes to the front and the file has changed since, so a
  word another running instance ignored takes effect as the reader returns to this one.
- A word is added to what the file holds at that moment. A file that does not parse is
  left as it is: the word is then ignored until the application quits, and a notice says so.

## Window place in the session file (`[windows.place]`)

`session.toml` (in `$XDG_STATE_HOME/scribobulate/`, or `$XDG_STATE_HOME/scribobulate/instances/<name>/`
for a named instance, `<name>` spelled as its key, TDD 8.11) is otherwise described by its own
types in `src/session/schema.rs`. A relative `XDG_STATE_HOME` is ignored. Each `[[windows]]` entry carries one `[windows.place]`
table, the window's **window place** (PRODUCT.md vocabulary), written by session save and
read only by session restore. Every key is optional; an absent key means "not recorded"
and that part of the place is left to the window manager.

| Key | Type | Meaning |
|-----|------|---------|
| `width`, `height` | int, logical px | The window's default size: the size it returns to on leaving maximized or full screen. Not its allocation. `0` = unknown. Restored no larger than `monitor`, or, when that monitor is gone, than the largest width and height any listed monitor has. |
| `maximized`, `fullscreen` | bool | Window states, restored on every platform. |
| `monitor` | string | The monitor's connector name (e.g. `HDMI-0`). Picks the full-screen monitor everywhere, and the position's monitor on X11. |
| `x`, `y` | int, logical px | X11: the frame's top-left **relative to `monitor`'s origin**. Never root coordinates, which move whenever the monitor layout does. Applied only when `monitor` still exists. |
| `desktop` | uint | X11: the one virtual desktop (0-based). Out-of-range is ignored by the window manager. |
| `all_desktops` | bool | X11: on every desktop. X11 cannot express "several desktops but not all", so a place is one desktop or all. |
| `activities` | array of string | X11/KDE: activity UUIDs. Empty = not recorded; the nil UUID `00000000-0000-0000-0000-000000000000` = every activity. UUIDs that no longer exist are dropped on restore; if none remain, the window opens on the current activity. |
| `shaded`, `above`, `below` | bool | X11: shaded, kept above, kept below. |
| `no_border` | bool | X11: shown without titlebar and frame. Captured as "the window manager gave it no frame" — all-zero `_NET_FRAME_EXTENTS`, or none at all from a window manager that lists `_NET_FRAME_EXTENTS` in `_NET_SUPPORTED` — excluding maximized and full screen. |

A `[windows.place]` table that does not read as this shape (a key of the wrong type)
costs that window every part of its place except `width` / `height`, logged at `warn`;
it never costs the session its other windows and tabs.

A session file written before this table existed carries `width` / `height` at the
`[[windows]]` level instead; reading it moves them into `place` (`session/migrate.rs`).
A window that has a `[windows.place]` table keeps the place's size, whatever stray
top-level `width` / `height` it also carries. A top-level value that is not an integer
size is skipped for that window and logged at `warn`.

A `sidebar_split` under `[windows.chrome]` that is not a number (a string, a boolean, a
table) is read as the even split, `0.5`, logged at `warn`: it costs that window its
remembered divider, never the session. A number of any magnitude is accepted as read and
made harmless where it is used (TDD 20.21).

## The update record (`updates.toml`)

What is remembered about updates (TDD §32), one record for every session, in the everyday
session's state folder. The session manager alone writes it (`manager/src/record.rs`),
replacing it whole; an editor reads `automatic` from it, to show the choice while no Manager has
told it. The keys are at the top level. A record whose content does not read is
logged and starts again, which also withdraws consent. Where the record, or the session file
it would be taken over from, is there but cannot be read, the Manager writes nothing by
itself: only an answer of the reader's (automatic checks on or off, a skipped version) writes,
and the record is then that Manager's. The Manager reads the record again before each change
and before deciding that a check is due, since on Windows a user signed in twice has two
Managers and one record. Where it cannot be read then, no scheduled check is made and only
an answer of the reader's changes anything. A record that could not be written is written
again at the next change, at each join and before the Manager ends.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `automatic` | boolean | `false` | Whether automatic checks are on. |
| `asked` | boolean | `false` | Whether the first-time question has been on screen, or answered on the Help menu. |
| `launched` | boolean | `false` | Whether a version that can ask was launched before. |
| `last_check` | integer | absent | When a check last had an answer, in seconds since 1970. A failed check does not count, nor a rehearsal build's. |
| `skipped` | string | absent | The version the reader chose to skip. It and any older one are not announced. It is only ever raised. A rehearsal build writes none. |
| `newest` | string | absent | The newest version that update information the project signed was ever about; a rehearsal build writes none. Information about an older one is a failed check (TDD 32.10). A value that is no version is disregarded. |

**`[updates]` in a session file** is the same keys as copies before the session manager kept
them, each for its own session. The first Manager that finds no record takes over the
everyday session file's table, and no other session's. An editor uses nothing in it. It
keeps the table as it read it when it saves while `updates.toml` does not exist, and leaves
it out once it does.

## Update manifest (`scribobulate-update.toml`)

The signed file each release carries beside its installers, fetched from
`https://github.com/MadMartian/Scribobulate/releases/latest/download/scribobulate-update.toml`
over HTTPS alone, at most 64 KiB. Written by `cargo xtask sign-update-manifest`, which takes
the installers' digests from the packaging run that made them; one source
file, `updater/src/manifest.rs`, defines the format for both. A release without one answers
404, which means no newer version is known. It carries no expiry date: whoever controls the
release's files without the key could withhold news of a newer version, but not have a false
one installed, and a date would have to be renewed by signing at intervals.

The first line is a TOML comment, `# signature: ` and then an Ed25519 signature in 128
hexadecimal digits. It covers **every byte after that line's newline**, and is checked before
any of them is parsed, against each public key in `updater/src/keys.rs`; one match is enough.

| Key | Type | Required | Meaning |
|---|---|---|---|
| `format` | integer | yes | `1`. Any other value is refused as a newer format. |
| `product` | string | yes | `Scribobulate`, exactly. Anything else, or none, is refused as another program's. |
| `version` | string | yes | The release's version, `MAJOR.MINOR.PATCH`, digits only. |
| `[[installer]]` | table array | no | One per installer on the release. A copy that updates itself uses the one entry with the exact name it expects (`updater/src/kinds.rs`), and none if there are two. |
| `installer.name` | string | yes | The file's name on the release. Compared, never used: the application makes the name in its download address and on its disk itself. |
| `installer.size` | integer | yes | Its size in bytes. A download of any other size is refused, and so is one over 256 MiB. |
| `installer.sha256` | string | yes | Its SHA-256, in lower-case hexadecimal. |

An unknown key is ignored, so a later release may add one without raising `format`. The
release page's address is made from `version`, never read from the file.

The installer comes from `…/releases/download/v<version>/<name>`, over HTTPS alone.

## Downloaded installers (`updates/`)

A folder in the everyday session's state folder, with one folder in it for each update while
that runs: `updates/<32 hexadecimal digits>/`, named at random and private to the user.

| File | Meaning |
|---|---|
| `lock` | Empty, and held locked by the session manager that made the folder for as long as it uses it. |
| *the installer* | Under the name it has on the release. |

The folder goes with its update, or some seconds later where its installer still has it open,
except that one whose installer is running stays until a later start. An editor's start, and each new update, removes every such folder nobody holds locked, and
leaves anything else in `updates/` alone.

## The sessions to start again (`restart.toml`)

Written into the everyday session's state folder by the session manager before it tells any
editor to close for an update (`manager/src/restart.rs`): every session that is open, the one
where the update was chosen included, each once and at most 64. There is no file when there
is none. It is private to the user and replaced whole. A list that cannot be written calls
the update off before anything closes. Every calling off removes it, before any session is
started again. It stays when the Manager dies while sessions close. The next Manager elected there reads it, removes it, and only then starts
each listed session that is not open, behind the window in front (on macOS by
`SCRIB_OPEN_BEHIND` in its environment, which the editor removes at its start); one whose lock is held at that moment and then let go
is started too, for as long as an editor has to close. One it cannot remove starts nothing.
On macOS the installer reads the list before it starts the new version, and writes it back
if it then returns to the previous one, whose Manager starts the sessions; its helper is
given `XDG_STATE_HOME` and `HOME` and nothing else of the environment.

| Key | Type | Meaning |
|---|---|---|
| `at` | integer | When it was written, in seconds since 1970. A list more than an hour from the reader's clock is removed and ignored. |
| `everyday` | boolean | Whether the everyday session is one of them. |
| `sessions` | array of strings | The named sessions' names, as their readers typed them. One that no session may be called is left out. |

## A failed update (`--update-failed`)

`--update-failed=<word>` is how an installer, starting the application again, says that it did
not update it. It is not in `--help`.

| Word | Meaning |
|---|---|
| `in-use` | Files it had to replace were in use. |
| `approval` | Approval was not given. |
| `runtime` | A component the new version needs could not be installed. |
| `failed` | Anything else. Any other word, no word, and the switch given twice also mean this. |

## The session's name (`name` in the session file)

A named session's file starts with its name as typed, so that whoever lists the sessions
on disk can show it (`sessions::store`). It is the only key read without knowing the rest of
the file. An older version ignores it, and a file without it is listed under the name its
folder spells. No name starts with a hyphen, or `--instance --help` would open a session
called "--help" (the rules: TDD 8.10, 8.11).

| Key | Type | Meaning |
|---|---|---|
| `name` | string, top level | Absent for the everyday session. Taken only when it is a valid name whose key is the folder's; otherwise the folder's spelling is shown. |

## A session being replaced (`save-as.*`)

Entries of a named session's folder, there while a running copy is saved under that name
(TDD 33.4–33.9). The names say how far that got, and are all that is read of them. Whoever next
holds the session's lock and finds one, after a crash, finishes or undoes it before it reads
anything else.

| Entry | Holds | When found |
|---|---|---|
| `save-as.part` | Some of what the closed session had: the rest is still in place | All of it is put back |
| `save-as.undo` | All the closed session had. What is beside it is the new one's, not whole yet | What is beside it is removed, and all of it is put back |
| `save-as.done`, with `save-as.whole` | The same, no longer wanted: the new session is whole | It is removed, then `save-as.whole` |
| `save-as.done`, without it | The same, still wanted: the new session was whole, and taken back | As for `save-as.undo` |
| `save-as.whole` | Nothing: a file. Made just before `save-as.done` is, and removed first of all when the new session is taken back | Alone, it is removed |

The logs, crash reports, `open.lock` and `lent.lock` stay where they are, and so do the
snapshots of a copy that still runs. `lent.returned` does not: nobody holds the loan by then.
Listing the sessions counts what is in `save-as.part` and `save-as.undo` as the session's, and
what is in `save-as.done` only while there is no `save-as.whole`. A version that does not know
these entries leaves them as they are.

## Open-session lock (`open.lock`)

An empty file in a session's state directory, exclusively locked for as long as a process
owns the session, and released by the system however that process ends (TDD 8.21). Only the
lock counts. A separate copy that borrowed the session holds `lent.lock` instead, which
counts the same. An editor that starts waits up to 2 seconds for `open.lock` to be let go
before it reads the session; the Manager holds it while it changes a closed one. The folder and the file are the user's alone. A claim of another session's
name that is abandoned removes the file, and the folder if that leaves it empty and is no link, so a taker
makes and opens them again while they are going, and checks after locking that the file is still the one at that path. A folder holding nothing but
`open.lock` or `lent.lock`, logs (`scribobulate.log` and its rotation) and crash reports
(`crash-*`) is not yet a session.

## Session loan files (`lent.lock`, `lent.returned`)

Two empty files beside `session.toml`, there after a separate copy (`--new-instance`) has
run with no other copy running (TDD 8.5). Neither is deleted when a copy quits;
both are harmless when left behind.

| File | Meaning |
|------|---------|
| `lent.lock` | Exclusively locked, for as long as it runs, by the separate copy that restored the session. Only the lock counts, never that the file exists. |
| `lent.returned` | Made by the first ordinary launch that finds `lent.lock` locked: the session is its own again, and the separate copy no longer saves it. Removed when a separate copy next takes the lock. |

## Session manager messages and log

The Manager listens on a socket (Windows: a named pipe) of the user's own, one for each
state folder. On Linux and macOS a lock on `manager.lock` in that state folder elects it
(Windows: on `manager-<session>-<tag>.lock` there, one for each logon session, which nobody
can delete while it is held). Every message is one line of fixed words, versions,
numbers, a session's name and the token below, at most 256 bytes with its newline; no free
text crosses but a name its rules bound. Messages may be added, and one that exists keeps
its meaning: after an upgrade under open sessions an older Manager serves newer editors. A request is one line each way: `scrib 1 look` asks it to look at
the sessions again, and `ok 1` says it will. A line it does not know gets no answer. Windows
also: the event `Local\com.extollit.scribobulate.session-manager.leave`, set, asks every
Manager of the logon session with no session open and no update under way to end, for
Setup, which speaks no pipe.

**Where it is met.** The usual socket is `scribobulate-<uid>/manager-<tag>.sock` under
`XDG_RUNTIME_DIR`, else `TMPDIR`, else `/tmp`; `<tag>` is eight hex digits of the state
folder's path. Where that folder is not private to the user, the path is 100 bytes or more,
or the socket cannot be bound, the Manager listens at `/tmp/scrib-mgr-XXXXXX/manager-<tag>.sock`
instead, in a folder it makes (mode `0700`, the `X`s chosen by the system). The elected Manager
writes its socket's path, the bytes alone, into `manager.lock`; a launch connects there, or to
the usual socket if the file is empty. An empty file is accepted only for the usual socket:
a Manager elsewhere that cannot write its path gives up. The Manager binds the socket again
within a second of its being removed, elsewhere if it must, and records that; a record that no
longer names its socket it writes again. A folder it made
is removed when it ends, or else by the next Manager, which removes only a recorded one that
is directly in `/tmp`, named as above and private to the user, holding its own socket's name.

On Windows the pipe is `\\.\pipe\com.extollit.scribobulate.session-manager-<session>-<tag>-<uuid>`,
where `<session>` is the logon session's number and `<uuid>` is new and random at each start.
With the pipe made, the Manager writes that name, UTF-8 and nothing else, whole into
`manager-<session>-<tag>.pipe` in the state folder. A launch reads it, and opens no name
that does not begin as this address's do. A Manager that cannot write it as it is elected gives
up. While nobody calls, it looks at the file every second and writes it again if it is missing or
names another pipe. The file stays when the Manager ends.

An editor keeps its connection instead. It opens it with a join line, the Manager answers
`ok 1`, and lines then go both ways until either side ends. A line that is not understood
is dropped. Neither side waits to write: a line there is no room for ends the connection.
At most 64 editors are connected at once. A `<version>` is `MAJOR.MINOR.PATCH`, a `<n>` is
decimal with no sign or leading zero, and each message has that one spelling. Every line
but `ok 1` begins `scrib 1 `.

| An editor says | |
|---|---|
| `join everyday`, `join session <name>`, `join separate` | The first line: which session it is, by the name as its reader gave it (the rest of the line, blanks included), or that it is a separate copy |
| `front` | A window of it came to the front |
| `check`, `automatic on`, `automatic off`, `question-seen` | Check now; automatic checks on or off; the first-time question was on screen |
| `skip <version>`, `dismiss <version>` | Skip this version; the news of it was put away |
| `update <version>`, `cancel` | Install the version the Manager found, and no other; stop it. Only a session's editor may ask, and only the one that asked may stop it. Having said `cancel` it is as before at once, and until `go-on` it answers `close` with `not-closing`; where `close` is read already, it says `not-closing` after `cancel` |
| `asking` | It has `ask-unsaved` or `ask-to-delete` and is putting its questions. Said again when its reader's quit begins to ask before `close` has come, which takes back a `ready` |
| `quitting` | Its reader quits it. Not said for an end the update or the system asked for, nor one with a failing exit code. An editor gone without it during the questions is taken to have crashed |
| `manage`, `manage <token>` | Show the window for the sessions, or bring it forward. The token is the desktop's leave to come to the front: 1 to 200 printable ASCII characters without a blank, used for nothing else. A session's editor only |
| `not-renamed <why>` | It keeps its name after `rename`: `name-taken`, `busy`, `late` or `went-wrong` |
| `shared` | The answer to `ask-to-delete` where a separate copy works in the session: nobody is asked, and it does not close |
| `ready`, `not-closing` | It can close, or will not. `not-closing` also follows a reader's quit that was cancelled, or left the session open, in a session asked or agreed. Having said it, a session answers `close` with `not-closing` until `go-on` |

| The Manager says | |
|---|---|
| `automatic unasked`, `automatic on`, `automatic off` | The standing answer about automatic checks |
| `notice <notice>` | A notice to show, below |
| `failed-quietly <reason>` | A check nobody asked for failed |
| `ask-unsaved`, `close`, `go-on` | Ask about unsaved documents and close nothing; close; go on as before, the update or the delete called off |
| `ask-to-delete` | As `ask-unsaved`, of a session to be deleted once it is closed |
| `window shown`, `window unavailable` | The answer to `manage`, which an editor gives 10 seconds |
| `rename <before> <name>` | Become the session of that name, the rest of the line, unless one has it or the moment `<before>` has passed: milliseconds of the system's monotonic clock, which both programs read |
| `withdraw <version>` | Take this version's news down: it was skipped, or now shows in another session. The editor that skipped is told too, and by that a separate copy knows it was heard |

A `<notice>` is `question`, `available <version>`, `updatable <version> <size>`,
`updatable-to-close <version> <size>`, `downloading <version> <received> <size>`, `checking <version>`, `preparing <version>`,
`awaiting <version>`, `asking-all <version>`, `leaving <version>`, `leaving-to-close <version>`, `installed <version>`, `not-updated <version or unknown> <reason>`,
`check-failed <reason>`, `up-to-date <version>` or `none-known <version or unknown>`; sizes
are in bytes. The version of the last two is the newest release's: the Manager may be another
version than the editor, which compares it with its own, as it does `available`. A `<reason>` is
`went-wrong`, `no-key`, `unreachable`, `certificate`, `damaged`, `out-of-date`, `unsigned`,
`not-ours`, `newer-format`, `other-product`, `github-error <code>`, `no-installer`,
`not-saved`, `not-read`, `not-what-was-signed`, `download-error <code>`,
`download-unreachable`, `download-certificate`, `connection-lost`, `cut-short`, `cancelled`,
`another-update`, `in-use`, `approval`, `runtime`, `installer-failed`, `refused`,
`no-answer`, `not-connected`, `did-not-close`, `managing` or `reopen`. The Manager's log has the details.

**One update**, one at a time. `updatable` stands for `available` where the Manager can
replace this installation. After `update` the Manager tells that editor alone `awaiting`, while an open session has yet to join, then `downloading`,
`checking` and `preparing`, a `downloading` further along at most once a second. With the installer ready it tells that editor `asking-all` and
says `ask-unsaved` to one session's editor at a time, that one first and each next one once
the one before has said `ready`, one that joins meanwhile last; from each asking, `asking`
is due within 10 seconds, and `ready` or `not-closing` whenever the reader has answered. An editor that has said `ready` takes no
input until the update is over. When every asked editor is ready and connected, the
Manager writes `restart.toml`, tells the one that asked `leaving <version>` and says `close`
to all; each acts on `close` only after reading what is queued behind it, asks nothing more,
writes its recovery copies and ends, saying `not-closing` instead if a copy cannot be written.
The list also names each session that has closed for an earlier update and is yet to be
started. When
every session's lock is free, within 30 seconds, the Manager starts the installer's last
step and ends. It calls the update off with `go-on` to all, and to the one that asked
`not-updated` (`updatable` again, where that one's reader chose it), for: a `not-closing`; no
`asking` in time; an editor gone without `quitting`, or with its session's lock still held;
the one that asked quitting; a session open and not connected; a session that does not end
in time; a list that cannot be written; the installer ending. Every session that had closed,
or closes afterwards for this update, is then started again, one its reader quit excepted.
A Manager that dies while sessions close leaves the list for the next one. An `update` for a version this Manager has not found is answered
as a `check`. A separate copy is asked nothing.

**Renaming and deleting an open session** (TDD 33.11, 33.11a). An editor that has renamed
itself says nothing: it joins again under its new name, and the Manager reads from the disk
which name the session has. A `not-renamed late` changes nothing: it may answer an
earlier `rename`, and the Manager's own limit ends the wait. To delete one the Manager says
`ask-to-delete` to its editor alone, and `close` once it is `ready`, with the answers and times
of an update; `shared` ends it at once, and `go-on` calls it off. `update` is answered
`not-updated <version> managing` meanwhile, and nothing is renamed or deleted while an update is
under way. A program that knows none of this drops the line, and the change is given up after
the time allowed.

**A Manager that runs as administrator** (Windows alone, TDD 33.22–33.24). Which editor is
elevated is read from its connection; no line says it. `updatable-to-close` stands for
`updatable` to an elevated editor, `available` to any other, whose `update` is answered
`available` and begins nothing; `leaving-to-close` stands for `leaving`. The installer starts
nothing, and `restart.toml` stays for a later start. Calling the update off starts again only the
sessions whose editors were all elevated, and where another is closed or may still close,
`not-updated <version> reopen` stands for the cause.

The Manager says `automatic …` to every editor when it joins and when the
answer changes. A check is answered to each editor that asked, with `available`, `up-to-date`,
`none-known` or `check-failed`; an editor gives it 30 seconds. A check nobody asked for
starts only while an editor that is not a separate copy is joined. An editor offers its
reader no choice it cannot say, and keeps none; a separate copy joins to
say a `skip` and leaves once it is told `withdraw`. `withdraw` is also said of an older
version when a later one becomes the news. Ending, the Manager first takes what editors have
written. The proxy and certificate variables of the launch that started the Manager decide
them for every session, which is accepted.

**An editor goes on without its Manager.** One that holds its session tries for one for 30
seconds, starting one. The 30 seconds run from its first try, and anew when a connection
that had lasted is lost before the Manager said anything. If none can be joined, or once a connection
on which the Manager has said something ends, the editor makes no further connection:
what needs the Manager is unavailable in it until it is started again, and an update under way there
is off as by `go-on` (TDD 33.18). A separate copy started with `--new-instance` depends on none, and
neither does one that has not had its session's lock. The Manager does not end while a
session's editor is connected.

`session-manager.log`, in the everyday session's state folder, is private to the user and
bounded; the one rotated file beside it is `session-manager.log.1`, and only a Manager rotates it. Each run that writes
starts with `=== run start ===` and a header line, `scribobulate session manager <version>,
pid <n>` for a Manager, or `scrib-manager <version>, pid <n>, not the Manager` for a program
that gave up with something to say. Every other line is `<time> <LEVEL> <target>: <message>`,
the target of the Manager's own being `scribobulate::manager`. The messages are
`session <key>: open`, `session <key>: ended` (the everyday session is `(everyday)`),
`session <key>: editor joined`, `session <key>: editor gone` (`a separate copy: …` for one),
`ending: <why>`, `updates: automatic checks on` or `off`, `updates: check found <finding>`,
`the window: GTK started`, `session <key>: add`, `rename` or `delete`, each followed by `: done` or
`: not done: <why>`, `updates: check failed: <why>`, `updates: <version> skipped`, and warnings: of a session or folder that cannot be asked about, and of what
the shared code warns.

`scrib-manager` takes two switches: `--detach`, first, with which it leaves whoever started
it before anything else, and `--state-home <dir>`, which stands for `XDG_STATE_HOME` where
that cannot be inherited.

## Reading-theme file (`themes.toml`)

A reading theme is data, not code: adding one is a TOML block. Themes are read
from `themes.toml` files found on the search path below.

### Search path

First match wins. A user file is merged over a built-in **per theme id and per
key**, so a user may override a single key of a shipped theme, override an
application default via the `[themes.system]` block, or define an entirely new
theme.

| Order | Path |
|-------|------|
| 1 | `${XDG_CONFIG_HOME:-~/.config}/scribobulate/themes.toml` (user override) |
| 2 | `${XDG_DATA_HOME:-~/.local/share}/scribobulate/themes.toml` (per-user install) |
| 3 | each `$XDG_DATA_DIRS` entry → `…/scribobulate/themes.toml` (system install) |

**On Windows** row 1's base is `%APPDATA%` (Roaming) rather than `~/.config` —
`XDG_CONFIG_HOME` is still honoured first if set, and only the fallback differs. Rows 2 and 3 come
from GLib's own data-dir resolution and are already platform-aware. Assuming the XDG spelling here
is not a hypothetical: it once made user theme overrides unreachable on Windows outright, because
the base directory could never be resolved there.

### Key resolution

Each key resolves by the first source that supplies it. A key that varies by
heading level or by list depth is consulted in its **specific** form before its
bare form *within each source*, so a theme's own bare key still outranks
`[themes.system]`'s specific one:

| Order | Source |
|-------|--------|
| 1 | the selected theme's specific key (`heading_color_h2`, `list_marker_color_3`) |
| 2 | the selected theme's bare key (`heading_color`, `list_marker_color`) |
| 3 | `[themes.system]`'s specific key |
| 4 | `[themes.system]`'s bare key |
| 5 | the key's own default — a fixed value, a value derived from the base colours, or a probe of the desktop GTK theme |

A theme therefore states only what makes it distinctive and derives the rest.

One consequence is worth stating, because it is the same rule read from the other
end: a user file merges over a built-in **per key** (see the search path above), so
displacing a built-in's `heading_color_h1` takes a `heading_color_h1` of your own.
A bare `heading_color` does not displace it, exactly as it does not displace
`[themes.system]`'s bare key.

The desktop probe (source 5's colour half) reads these base Adwaita named colours via
`StyleContext::lookup_color`: `theme_bg_color`, `theme_fg_color`, `theme_base_color`,
`theme_text_color`, `theme_selected_bg_color`, `theme_selected_fg_color`, `borders`.
The libadwaita-only names (`view_bg_color`, `accent_bg_color`, `card_bg_color`) are
used only as fallback-chain entries where the active theme defines them.

**An unrecognised key is ignored and logged at `warn`**, naming the theme id and the
key. A themes file is hand-written, so a misspelling is the ordinary failure mode;
silence would make a key that never applies indistinguishable from one that applied
and did nothing.

**A key that is SHADOWED at every level is logged at `warn` too**, naming the theme
id, the key, and the narrower spellings that beat it. The rule above is what creates
the condition: a bare key loses to a narrower one within its own source, so a theme
that states `heading_space_above` and also states `heading_space_above_h1`…`_h5` has
a bare key that can reach no level. That is the ordinary shape of the mistake, because
the two halves live in different files — a user file states the bare key while the
built-in it merges over states every narrowed one — and neither half is wrong on its
own. **The resolution above is unchanged: the key is still ignored, not repaired.**
Same rationale as the unrecognised key, applied one refusal class further along.

The report is narrow on purpose. It fires only where the key can apply **nowhere**: a
bare key that loses at h1–h3 and wins at h4–h5 is a default doing its job and earns
nothing, a key that loses only to *another theme* still applies whenever that theme is
not selected, and a bare key some surface reads directly — `heading_color` and
`heading_font` reach the table header, `list_marker_color` the task marker — is never
reported however completely a theme narrows it. A warning that fires on a key which
does apply would teach its reader to ignore the whole class.

### How a `*_sprite` key resolves

A sprite key names an image, and **where that image comes from is decided by which
file states the key** — not by the key and not by the theme:

| The key is stated in… | It names… |
|---|---|
| a `themes.toml` **on disk** (any search-path row) | a file **relative to that file's own directory**, admitted only if it passes every check in `crate::sprite::resolve`: no absolute path, no `..`/root/prefix component, canonicalised and contained (a symlink cannot point out), an allowlisted extension (`png`/`webp`/`jpg`), and under the size cap |
| the **compiled-in** `data/themes.toml` (a built-in theme) | an image **compiled into the binary** (`include_bytes!`, `src/sprite.rs`'s embedded table). No file, no install step, no search path — and no validation, because the bytes are this project's own and were fixed at build time |

The split exists because a built-in theme is compiled in precisely so it renders on
a host with nothing on disk; a shipped decoration that needed an installed asset
would be present on a packaged host and absent on every fresh install, developer
build and macOS bundle, **silently**, since an unresolved sprite is inert by design.

Two consequences worth stating, both load-bearing:

- A built-in theme **cannot** name an image that is not in the embedded table — a
  reference the table does not carry is refused and logged, exactly like a user
  theme naming a missing file. A theme file on disk, conversely, cannot reach the
  embedded table; it may only name files beside itself.
- The installed copy of `themes.toml` is itself read as a themes file on disk, so a
  packaging omission of `data/sprites/` costs a log line and nothing else: the
  refused override leaves the compiled-in sprite standing.

**When each check holds, and the one that does not hold twice.** Resolution runs once,
at `theme::load()`; the bytes are read much later — at first paint, at every theme swap
and at every export. Three of the checks are re-established on the **open file handle**
at each read (`crate::sprite`'s `open_checked`): it is still a regular file, it is still
under the byte cap, and the cap now *bounds* the read rather than predicting it. Two are
not, and a theme author should know which:

- **Containment is proved once.** Re-proving it against an open handle needs
  `openat2(RESOLVE_BENEATH)`, which is Linux-only, and this is a portable application.
  A directory component replaced by a symlink after the theme loaded is therefore
  followed at read time — and those bytes reach a self-contained HTML export.
- **A path replaced by a FIFO after the theme loaded** blocks at `open(2)`, before there
  is a handle to interrogate.

Both require write access to the theme's own directory, which is the user's own
configuration directory; a party that holds it can simply edit `themes.toml`. The
residual is stated rather than closed.

**A sprite is admitted by its decoded size as well as its file size.** The byte cap
bounds the compressed file and says nothing about the raster it expands to — a
20000×20000 PNG fits inside it and decodes to about 1.2 GB. A sprite whose header
declares more than `crate::sprite::MAX_SPRITE_PIXELS` is refused and logged, without
being decoded. Like every other refusal in this vocabulary it degrades to "this
decoration is absent".

### Key naming

A key's suffix states its type, so a theme author can tell what a key takes without
consulting the tables below.

| Suffix | Type | Meaning |
|--------|------|---------|
| `_color` | colour | Every colour-valued key, except the pair spelling below. |
| `_bg` / `_fg` | colour | A text surface's fill and its ink — `mark_bg`/`mark_fg`, `selection_bg`/`selection_fg`. A surface with no ink key of its own keeps a lone `_bg`. The page's own pair is spelled `background`/`foreground`. |
| `_sprite` | sprite path | An image drawn or tiled in place of a flat value. Its value is a path, resolved as above — never an icon name and never an absolute path. |
| `_glyph` | string | A character drawn in place of a marker the engine would otherwise draw. |
| `_h1` … `_h5` | (the key's own type) | Narrows the key to one heading level. |
| `_2`, `_3` | (the key's own type) | Narrows the key to one list-nesting depth. |

Colours are strings parsed as `RGBA`: `#RRGGBB`, `#RRGGBBAA`, `#RRGGBB_AA`, or a CSS
colour name. The underscored form is a `#RRGGBB` plus a hex alpha byte and is what the
Default column below quotes (`#fff59d_88`, `#FFD133_61`); it exists because the two
application paths consume alpha differently — the `GtkTextTag` path takes an `RGBA`
whole, while a table cell is a `GtkLabel` outside the buffer and needs the alpha as a
separate Pango attribute (`background="#FFD133" bgalpha="38%"`), so the underscore is
where the engine splits it. `#RRGGBBAA` is handed straight to GDK and resolves to the
same colour; only the spelling differs.

**No key takes an array.** Anything that varies by heading level or list depth is
stated as a suffixed key, one value each.

**A sprite outranks its flat sibling.** Where a decoration has both a `_sprite` and
a colour (or a `_glyph`), a theme that states both gets the sprite and the other
value is ignored — not composited under it, and not used to tint it. Every renderer
states that with an explicit branch rather than leaving it to paint order: filling
first and tiling over looks identical for an opaque sprite and lets the flat colour
bleed through a transparent one, which is a defect that appears only for the sprites
nobody tested.

**Metrics are design-time pixels at zoom 1.0**, typed `i32` and scaled on apply, so
a value cannot carry punctuation into a generated CSS rule. "On apply" means *through a
widget or Pango property*; the metrics carried by **generated CSS** — the four
`table_cell_*` / `table_border_width` keys — are applied at their design-time value and
do not follow zoom, because the theme's CSS provider is app-wide and zoom's is
per-window (THEMING § Pixel metrics and zoom states why that boundary is load-bearing). **The PDF sink converts
them to points** at the CSS reference ratio (72 pt / 96 px) rather than reading a pixel
count as a point count — one geometry, expressed in each medium's own unit. Out-of-range values are
clamped rather than rejected, and so is an unrecognised *line style*: a
`heading_underline = "zigzag"` falls back to that key's default rather than failing
the theme.

### Heading keys are per level

Every key in the Headings table below may be stated in either form:

| Form | Applies to |
|------|------------|
| `heading_color` | every level |
| `heading_color_h1` … `heading_color_h5` | that level only, overriding the bare form |

**There are five levels, not six**: h1 · h2 · h3 · h4 · h5-and-deeper. The renderer
maps h6 onto the h5 tag before a tag is ever chosen — on every surface, preview and
outline alike — so no theme can differentiate them and no key spells `_h6`. Where a
key's default varies by level, the table gives it as five values in order.

The **table header is not a heading level**: it reads `table_head_fg`, which falls
back to the bare `heading_color` and never to a per-level key.

### `[themes.<id>]` keys

Every key is optional; omitting one means "derive or inherit it".

#### Base

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `name` | `string` | the theme id | Display name in the theme chooser. |
| `symbol` | `string` | — | Decorative symbol shown left of the name in the picker. On Windows, variation selectors (U+FE00–U+FE0F) are dropped before it is drawn. |
| `symbol_windows` | `string` | `symbol` | Replaces `symbol` on Windows only, for a glyph Windows' emoji font lacks (Windows 10 has no Emoji 13+). Never inherited, like `symbol`. |
| `background` | colour | derived | Page background. One of the three base colours every derived colour follows from. |
| `foreground` | colour | derived | Body text colour. |
| `accent_color` | colour | derived | Accent colour. |
| `font_family` | `string` | derived | Body font stack. Sanitised, and always terminated with a generic family. |
| `syntect_theme` | `string` | by page luminance | Syntax-highlighting theme for code blocks. `InspiredGitHub` on a light page, `base16-ocean.dark` on a dark one — the *page's* luminance, not the desktop's. |

#### Headings

Each key here also takes an `_h1` … `_h5` form (see above).

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `heading_color` | colour | body foreground | Heading ink. A link inside a heading still takes the link colour. |
| `heading_font` | `string` | `font_family` | Heading font stack. Same sanitisation as `font_family`. |
| `heading_scale` | `f64` | 2.2 · 1.8 · 1.48 · 1.2 · 1.0 | Size relative to the body. Clamped `0.25`–`8.0`. |
| `heading_weight` | `i32` | `700` | Clamped `100`–`1000`. |
| `heading_overline` | `"none"` \| `"single"` | `"none"` | A rule ABOVE the heading text, drawn in the heading's own ink. `"double"`/`"wavy"` are accepted and clamped to a single line (Pango's overline has no other value). ⚠️ There is deliberately **no** overline colour key at any level: GTK 4.6 double-frees a text run carrying both a coloured overline and a coloured underline, and a link inside a heading is such a run (`src/theme/model.rs`, `HeadingRule`). |
| `heading_underline` | `"none"` \| `"single"` \| `"double"` \| `"wavy"` | `"none"` | A rule BELOW the heading text — the decoration line under the glyph run, not a column-width divider. |
| `heading_underline_color` | colour | heading ink | The below-rule's colour. Omitted, the line follows the heading's own foreground. |
| `heading_band_color` | colour | — | The band drawn behind a heading's text. Absent ⇒ that level carries no band. The band spans the **content column**, and survives soft-wrap as one continuous band. |
| `heading_band_gradient_to_color` | colour | — | A second stop: the band becomes a vertical gradient from its own fill down to this colour. Ignored where the level states no fill. |
| `heading_band_sprite` | sprite path | — | A sprite **tiled at its natural size** across the band, in place of its fill. Outranks the fill and the gradient. |
| `heading_band_scene` | sprite path | — | A single curated image drawn **once**, fitted to the band's height with its width from the source's aspect, anchored to the band's **right** edge and clipped to it. Composites **over** the fill/gradient rather than replacing it — the opposite of `heading_band_sprite` beside it, and a theme may state both. A scene alone is a band. ⚠️ Not on the PDF page: a paginated band is several abutting rects with no single right edge to anchor one scene to. |
| `heading_band_scene_anchor` | `top-left` \| `top-right` \| `bottom-left` \| `bottom-right` | — | WHERE the level's `heading_band_scene` hangs — **and how it is sized**, which is one decision rather than two: pinned to a corner the scene is drawn at its **own size** (scaled by zoom), where unstated it keeps the fitted right-edge rendering the row above describes. A corner gives a picture no second dimension to be fitted to, so an anchor and a fit are alternatives, not a pair; that is why there is no fifth `right` value and no separate size key. Overflow runs off the edge the anchor is *not* on and is clipped. Ignored where the level states no scene. ⚠️ Not on the PDF page — it moves a picture that sink does not draw. |
| `heading_band_radius` | `i32` | `0` | Corner radius of the band. Clamped `0`–`400`. ⚠️ **Not drawn on the page**, for the reason `table_cell_radius` gives. |
| `heading_band_padding` | `i32` | `12` | Space between the band's edge and the heading text inside it, each side. Clamped `0`–`400`. ⚠️ Non-zero by default, unlike every other decoration key: padding is part of drawing a band correctly rather than a flourish. Applied **only to a level that carries a band**, so a theme that bands nothing is untouched by it whatever its value. |
| `heading_marker_sprite` | sprite path | — | An icon drawn immediately **after** the heading's text — on the **last** display row of a heading that soft-wraps. Placed by Pango as a shape rather than at a computed x. |
| `heading_marker_size` | `i32` | `22 · 17 · 14 · 12 · 11` | The marker's box **height** in design px at zoom 1.0; the width follows the sprite's aspect, so a non-square marker is not stretched. Defaults are the cap height of the shipped `heading_scale` ladder, which is what puts the box bottom on the baseline and its top at cap height. Art for this key must be **bottom-flush and full-height** — padding at the bottom lifts the icon off the baseline, padding at the top makes it read small. Clamped `0`–`400`. Ignored where the level states no marker. |
| `heading_space_above` | `i32` | `0` (every level) | Space above the heading line. Clamped `0`–`400`. |
| `heading_space_below` | `i32` | 4 · 4 · 2 · 2 · 2 | Space below the heading line. Clamped `0`–`400`. |

#### Body and inline text

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `bold_weight` | `i32` | `700` | Clamped `100`–`1000`. |
| `supsub_scale` | `f64` | `0.72` | Superscript/subscript size. Clamped `0.25`–`8.0`. |
| `superscript_rise` | `i32` | `4` | Clamped `-64`–`64`. |
| `subscript_rise` | `i32` | `-2` | Clamped `-64`–`64`. |
| `strikethrough_color` | colour | the struck text's ink | The colour of the line through `~~text~~`. Omitted, it follows the struck text's own foreground. Reaches the body tag, the table-cell span and both export sinks alike. |
| `mark_bg` | colour | `#fff59d_88` | Background band behind `==marked==` text. |
| `mark_fg` | colour | body foreground | Ink for `==marked==` text. Omitted, marked text keeps the body foreground and only its background changes — how a highlighter behaves on paper, and right for any `mark_bg` that is a translucent wash. State it when the band is opaque enough to need its own ink. Reaches the body tag and the table-cell span alike. |
| `code_inline_bg` | colour | derived | Inline code-span background — **the PAGE's**, and only the page's. Every other surface the preview draws behind text (a heading band per level, a quote panel, a table header's fill) derives its own chip from that surface, tinted 8% toward the ink that surface carries, because a colour chosen against the page says nothing about a band drawn over it (TDD 18.61, ScrAP-356). A surface whose colour is unknown — a level banded with a tile and no fill stated — carries no chip at all. |
| `code_block_bg` | colour | derived | Fenced code-block background. |

#### Links

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `link_color` | colour | derived | Link ink, on the page and on any surface it reads at 3:1 or better on. On a heading's band, a quote's panel or a table's header where it does not, a link takes that surface's own ink. |
| `link_underline` | `"none"` \| `"single"` \| `"double"` \| `"wavy"` | `"single"` | A link's underline style. Defaults to the single line the app has always drawn, not to `"none"`. |
| `link_underline_color` | colour | the link colour | The link underline's colour, stated independently of the link's ink. Omitted, the line follows the ink. |

#### Lists

The three bullet keys marked ⓷ also take `_2` and `_3` forms — the bullet at nesting
depth 2, and at depth 3 **and deeper**. Each falls back to the next *shallower*
tier, not to the bare key, so stating only the `_2` form reaches every depth from 2
down. Bullets alone are tiered: a nested numeral is still a numeral and a nested
task box is still a box, where a bullet dot's whole job is to say which level you
are on.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `list_marker_color` ⓷ | colour | widget foreground | Bullet, numeral and task-checkbox ink. Marker only; item text keeps the body foreground. ⚠️ The bare key colours all three marker kinds; its `_2`/`_3` forms are **bullet only**. |
| `list_task_marker_color` | colour | `list_marker_color` | The **task checkbox's** colour, both states. One key rather than one per state: a checked and an unchecked box are the same control in two positions, and the glyph is what carries the state. |
| `list_bullet_glyph` ⓷ | `string` | — | A glyph drawn in place of the bullet dot. Trimmed; refused (falling back to the drawn marker) if empty, over 8 characters, or carrying a control character — over-long is refused rather than cut, since a cut can split a grapheme cluster. |
| `list_ordered_glyph` | `string` | — | A glyph drawn in place of the ordered numeral. ⚠️ This DISCARDS the ordinal — deliberate, and inert unless a theme asks for it. |
| `list_task_glyph` | `string` | — | A glyph drawn in place of the unchecked task box. |
| `list_task_checked_glyph` | `string` | — | A glyph drawn in place of the checked task box. Resolves independently of the unchecked one, so a theme may state either alone. |
| `list_task_tick_glyph` | `string` | — | A glyph drawn INSIDE the checked task box in place of its checkmark; the box stays drawn. Yields to a state's own `list_task_*_glyph` or sprite, which replace the box. Setting it makes the HTML export draw both task boxes itself and the PDF export draw both as pictures (TDD 18.63). |
| `list_bullet_sprite` ⓷ | sprite path | — | A sprite drawn in place of the bullet dot. |
| `list_ordered_sprite` | sprite path | — | A sprite drawn in place of the ordered numeral. |
| `list_task_sprite` | sprite path | — | A sprite drawn in place of the unchecked task box. |
| `list_task_checked_sprite` | sprite path | — | A sprite drawn in place of the checked task box. |
| `list_step` | `i32` | `28` | Indent added per nesting depth. Clamped `20`–`64`. |
| `list_item_gap` | `i32` | `8` | Space between items. Clamped `0`–`400`. |

#### Blockquote

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `blockquote_bar_color` | colour | derived | The quote's accent bar. |
| `blockquote_bar_sprite` | sprite path | — | A sprite **tiled at its natural size** down the accent bar, in place of the flat colour. ⚠️ The tile is clipped to the bar, so a theme using one wants `blockquote_bar_width` at the tile's own width — a 24px tile in a 4px bar is a 4px slice of a tile. |
| `blockquote_bg_sprite` | sprite path | — | A sprite **tiled at its natural size** across the quote panel, in place of `blockquote_bg`. **Outranks the fill**, which is not painted underneath it — a transparent tile would let it bleed through. ⚠️ **Stated alone it still makes a panel**: the fill is not a precondition, exactly as `heading_band_sprite` alone makes a band. Does **not** nest, matching the fill: the grid is laid once from the outermost level (TDD 2.11b). Tiles at natural size, so it does not scale with zoom. On the PDF page the grid is anchored to the PAGE rather than to each line's rect, so a quote drawn line by line carries one continuous pattern. |
| `blockquote_scene` | sprite path | — | A single curated image drawn **once** at a fixed size in the quote panel's **bottom-right** corner, over `blockquote_bg` and clipped to the panel. Scales with zoom. A longer quotation therefore reveals *more* of the scene rather than magnifying it — a panel's height is the quote's length, so fitting to it would balloon the picture. Does **not** nest, matching the fill. ⚠️ Not on the PDF page, for the reason `heading_band_scene` gives. |
| `blockquote_bar_width` | `i32` | `3` | Clamped `0`–`400`. With `blockquote_text_gap` it is also the **per-level step**: a nested quote indents, and draws its own bar, `blockquote_bar_width + blockquote_text_gap` further in per depth, to a cap of 6 levels. |
| `blockquote_text_gap` | `i32` | `10` | Bar → quoted text. Clamped `0`–`400`. |
| `blockquote_bg` | colour | — | A panel behind quoted text. Absent unless stated: a quote sits on the page background, as it always has. Independent of `blockquote_bar_color` — an accent bar and a panel are two decisions, and a themed bar seeds no panel. ⚠️ **Does not nest.** A quote inside a quote inherits its parent's fill rather than painting a second panel over it, so depth is carried by the bars alone (TDD 2.11b). A translucent value is therefore composited once however deep the nesting goes. |
| `blockquote_fg` | colour | body foreground | The ink quoted **body** text takes on that panel. Re-inks the quote's prose only: a link, a heading or a `==mark==` inside the quote keeps its own colour, because this rides the lowest-priority ink tag in the preview and the cairo pen (rather than the markup) on the page. |

#### Table

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `table_border_color` | colour | derived | Table border. |
| `table_border_width` | `i32` | `1` | Clamped `0`–`400`. |
| `table_head_bg` | colour | derived | Table header background. |
| `table_head_gradient_to_color` | colour | — | A second stop, making the header row a vertical gradient from `table_head_bg`. **Ignored where that fill is unstated** — a gradient is a second stop and needs a first one. |
| `table_head_sprite` | sprite path | — | A sprite tiled at natural size behind each header CELL, from that cell's own origin. **Outranks the fill and the gradient.** |
| `table_head_scene` | sprite path | — | A single curated image drawn **once per header cell**, fitted to that cell's height with its width from the source's aspect, anchored to the cell's **right** edge and clipped to it. Composites **over** the fill/gradient/tile rather than replacing it, exactly as `heading_band_scene` does. ✅ **Unlike every other scene key, this one DOES reach the PDF page**: that sink draws a table row as one unit at a known height, where it draws a band line by line. |
| `table_head_scene_anchor` | `top-left` \| `top-right` \| `bottom-left` \| `bottom-right` | — | The header cell's twin of `heading_band_scene_anchor`, with the same "the anchor is also the size rule" reading: pinned to a corner of the **cell**, drawn at its own size, clipped to it. Ignored where `table_head_scene` is unstated. ✅ Reaches the PDF page, as the scene it governs does. |
| `table_head_fg` | colour | `heading_color` | The header ROW's text colour. Omitted, the header takes the bare `heading_color` exactly as it always did, and omitting that too leaves it on the body ink. Stating it is what frees `table_head_bg` to be a fill of the theme's own choosing: while the header's ink was the heading's, a header fill had to be picked for legibility against a colour chosen for a different surface. |
| `table_cell_padding_v` | `i32` | `4` | Clamped `0`–`400`. |
| `table_cell_padding_h` | `i32` | `10` | Clamped `0`–`400`. |
| `table_cell_radius` | `i32` | `0` | Corner radius of a **table cell** — and of nothing else. Clamped `0`–`400`. ⚠️ **Not drawn on the page.** The PDF sink lays out and draws line by line, so a wrapped cell is several rects that abut and rounding each would pinch the box at every interior join; the same limit applies to `heading_band_radius` there. A stated scope limit, not a gap — colour, gradient and sprite all reach the page, the corners do not. |

#### Horizontal rule

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `rule_color` | colour | derived | The `---` rule's colour. |
| `rule_sprite` | sprite path | — | A sprite **tiled horizontally at its natural size** across the rule, in place of the flat colour. ⚠️ Unlike every other sprite key, this one changes which WIDGET the rule is: a flat rule is a stock `GtkSeparator` filled by generated CSS, and a GTK CSS `url()` cannot name a sprite compiled into the binary, so a tiled rule is a widget that paints the texture itself. The rule's height becomes the tile's own; `rule_space` still sets the gap around it. |
| `rule_space` | `i32` | `4` | Space above and below the rule. Clamped `0`–`400`. |
| `rule_thickness` | `i32` | `1` | The FLAT rule's weight, in design pixels at zoom 1.0. Read by all three surfaces — the preview separator's generated CSS, the HTML sink's `hr`, and the PDF sink's stroke — so one key states the weight everywhere. Ignored by a **sprite-tiled** rule, which takes its tile's own height (`rule_sprite` states the weight implicitly). The default converts to exactly the `0.75 pt` the PDF sink used to hard-code, so a theme stating nothing is byte-identical. Clamped `0`–`400`. |

#### Disclosure (`<details>`)

The indicator is a **two-state control and takes one colour key for both**, the same
shape and the same reason as `list_task_marker_color`: a collapsed and an expanded
arrow are one control in two positions, and the glyph is what carries the state. The
two glyph/sprite keys resolve **independently**, so a theme may restyle one state and
leave the other on its stock icon.

⚠️ **The five INDICATOR keys reach the PREVIEW only.** A PDF has no disclosure to draw
a marker for — the body is laid out flat under a bold label — and an exported HTML
`<details>` is drawn by the reader's own browser. A stated scope limit, as
`annotation_chip_sprite`'s is. The **summary line's own band and ink** below are not
in that limit and reach all three surfaces: an exported `<details>` has a real
`<summary>` element to fill, and the PDF's bold label line takes the same fill a
banded heading does.

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `disclosure_marker_color` | colour | `foreground`, else the widget's | The indicator's ink, **both states**. Unset, it takes the theme's own `foreground`. A theme that states no page of its own — System — states no marker ink either, and the indicator keeps the desktop's chevron in the desktop's colour (TDD 18.53). Tints a stock icon and inks a glyph alike; a sprite indicator ignores it, per the sprite-outranks-flat rule. |
| `disclosure_glyph` | `string` | — | A glyph drawn in place of the **collapsed** indicator. |
| `disclosure_expanded_glyph` | `string` | — | A glyph drawn in place of the **expanded** indicator. Resolves independently of the collapsed one. |
| `disclosure_sprite` | sprite path | — | A sprite drawn in place of the collapsed indicator. |
| `disclosure_expanded_sprite` | sprite path | — | A sprite drawn in place of the expanded indicator. |
| `disclosure_marker_size` | `i32` | `16` | The indicator's box. Adwaita's disclosure metric is a 16×16 minimum, which is what the control drew at before this key existed. Clamped `0`–`400`. |
| `disclosure_preview_fg` | colour | body foreground | The ink a **collapsed** summary's body-opening preview takes — a short fragment of the body's opening text, ending in an ellipsis, that hints at what the fold hides (TDD 2.26). Unset, the preview text keeps the body foreground like any other line. An **expanded** block shows its body directly and carries no preview. The preview is real buffer text on the summary line, inside the same copy node the block's `</details>` widens to cover its whole source — so it is never present in a copy of the block, whatever colour it is drawn in. |
| `disclosure_band_color` | colour | — | A band drawn behind a disclosure's whole **summary line**. Absent ⇒ the summary sits on the page, as it always has. The band spans the **content column** — the same extent a heading band and a code-block card use, not the text column — and survives soft-wrap as one continuous band. Independent of `disclosure_fg` in both directions. |
| `disclosure_band_gradient_to_color` | colour | — | A second stop: the band becomes a vertical gradient from its own fill down to this colour. Ignored (and logged) where no fill is stated. |
| `disclosure_band_sprite` | sprite path | — | A sprite **tiled at its natural size** across the band, in place of its fill. Outranks the fill and the gradient; a sprite alone is a band. |
| `disclosure_band_radius` | `i32` | `0` | Corner radius of the band. Clamped `0`–`400`. ⚠️ **Not drawn on the page**, for the reason `table_cell_radius` gives. |
| `disclosure_fg` | colour | body foreground | The ink a disclosure's **summary line** takes — the label and, on a collapsed block, the body preview beside it. Omitted, the summary is ordinary body text. A **tag** rather than part of the band, and the split is the same one `blockquote_bg`/`blockquote_fg` makes: ink is a priority question where a fill is an extent one. Two orderings are live — a summary inside a blockquote takes this ink rather than `blockquote_fg`, and `disclosure_preview_fg` (narrower still) wins on the preview fragment. ⚠️ A `<summary>`'s text arrives inside raw HTML as ONE PLAIN RUN on every surface, so it carries no link, heading or `==mark==` of its own to keep a colour; the ink is sited at the bottom of the ink stack so that stays a renderer question rather than a theming one. |

#### Selection

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `selection_bg` | colour | derived | Selection background. |
| `selection_fg` | colour | derived | Ink for *selected* text. Omitted, it derives from `selection_bg` plus the page and its ink — whichever of the two reads better on the fill — so a theme cannot strand its own selected text by accident. State it when the derived answer is legible but wrong: contrast is not taste. |

#### Annotations and find

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `annotation_hl_color` | colour | `#FFD133_61` | Annotation highlight overlay. |
| `annotation_chip_bg` | colour | hardcoded amber | CriticMarkup comment gutter chip's fill. Omitted, the chip stays the exact hardcoded amber/white it always was (TDD 18.2). |
| `annotation_chip_fg` | colour | hardcoded white | Ink for the chip's overflow-count numeral. |
| `addition_fg` | colour | `#1a7f37` | Ink for what a suggested edit would add — an addition's text and a replacement's new side. Walked to the legibility floor against what it is drawn on (its fill over the page, or the page), so the conventional green reads on a dark page too; a stated ink that already clears the floor is untouched. Reaches the body tag, the table-cell span and both export sinks. |
| `addition_bg` | colour | — (absent) | Fill behind what a suggested edit would add. Omitted, there is no fill at all — not the annotation highlight's wash. |
| `deletion_fg` | colour | `#c8102e` | Ink for what a suggested edit would remove — a deletion's text and a replacement's old side, drawn struck through (the line takes `strikethrough_color` where set). Walked like `addition_fg`. |
| `deletion_bg` | colour | — (absent) | Fill behind what a suggested edit would remove. Omitted, there is no fill at all. |
| `annotation_chip_sprite` | sprite path | — | A sprite drawn in place of the flat chip fill. No expression in the PDF's inline Pango markup — a stated scope limit (TDD 18.19). |
| `find_hl_all_color` | colour | `#f6d32d` | Highlight for all find matches. The text on it takes the page's ink where that reads at 4.5:1, else black or white; there is no key for it. |
| `find_hl_current_color` | colour | `#ff7800` | Highlight for the current find match, its text in black or white, whichever reads better. Like `find_hl_all_color` and `annotation_hl_color` this is an **overlay wash with no surface to inherit from**, so it resolves to a stated literal rather than to a derivation of the desktop probe — the column said "derived" and the code never was. |

## Keymap file (`keymap.toml`)

Which keystrokes invoke which command (TDD §28). Three keymaps ship compiled into the
binary, `data/keymaps/linux.toml`, `windows.toml` and `macos.toml`; the build uses the
one for its own platform. A reader's own `keymap.toml` is merged over it at startup.

### Location

| Platform | Path |
|----------|------|
| Linux, macOS | `${XDG_CONFIG_HOME:-~/.config}/scribobulate/keymap.toml` |
| Windows | `%APPDATA%\scribobulate\keymap.toml` (`XDG_CONFIG_HOME` first, if set) |

The same base directory as `themes.toml`'s row 1. The file is read once, at startup;
a change takes effect once every window has closed and the application starts again.
The Keyboard Shortcuts window shows the path on the reader's machine.

### Shape

A TOML table. Each key is a command name in quotes (it contains dots); each value is
a list of zero, one or two keystroke strings.

| Value | Meaning |
|-------|---------|
| `["Ctrl+S"]` | The command's only shortcut |
| `["Ctrl+W", "Ctrl+F4"]` | The first is shown on every surface; the second also works |
| `[]` | The command has no shortcut |
| *(command absent)* | The command keeps the shipped keymap's shortcuts |

```toml
"win.find-replace" = ["Ctrl+Shift+F"]   # Find & Replace
"win.save-all"     = []                 # Save All: no shortcut
```

**Command names** are the detailed action names: `app.<name>` or `win.<name>`, and
`win.<name>::<target>` for a parameterised command (`win.format::bold`,
`win.view-mode::split`, `win.suggest::add`, `win.format::h1` … `h6`). Every shipped
file names every command it binds; a command with no shortcut on one platform has an
explicit `[]` line there. A reader's file may also bind a command no shipped file binds
(`"win.reload" = ["Ctrl+R"]`).

### Keystroke spelling

`Modifier+…+Key`. Modifier names and the readable key names in the tables below are
case-insensitive; an X keysym name is written as X spells it, or all in lower case.

| Modifier | Means |
|----------|-------|
| `Ctrl` (`Control`) | Control |
| `Shift` | Shift |
| `Alt` (`Option`) | Alt; Option on macOS |
| `Cmd` (`Command`) | Command on macOS; the Super (Windows) key elsewhere |
| `Super` | The Super (Windows) key |

| Key | Written |
|-----|---------|
| A letter or digit | itself: `S`, `7` (an upper-case letter does not imply Shift) |
| Punctuation | the character typed: `+`, `*`, `_`, `\`, `'`, `?`, `` ` ``, `[` |
| Function keys | `F1` … `F35` |
| Named keys | `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `Page Up` (`PageUp`, `PgUp`), `Page Down` (`PageDown`, `PgDn`), `Insert`, `Delete` (`Del`), `Backspace`, `Space` |
| Keypad | `Num0` … `Num9`, `Num*`, `Num+`, `Num-`, `Num/`, `Num.`, `NumEnter` |
| Dedicated keys | `Back`, `Forward` |
| Anything else | its X keysym name (`equal`, `XF86Back`) |

A shifted punctuation character is written as the character (`Ctrl+*`), never as
Shift plus the key beneath it: `Shift` on a punctuation or digit key is refused,
because GTK matches the character typed (GTK4Rs/AP-51).

Keys a widget answers itself are not keymap commands and are not checked against the
keymap: Escape, Enter, Tab and the arrows, the editor's own editing keys, Option+Left/Right
word movement on macOS, and the find field's own Ctrl+G. A reader's binding on one of
those either never fires or is answered by the widget first.

### Limits and refusals

| Condition | Result |
|-----------|--------|
| File over 64 KiB, not a regular file, or not UTF-8 | The whole file is ignored; every command keeps its shipped shortcut |
| Not TOML | As above |
| A leading byte-order mark | Dropped |
| Unknown command name, a value that is not a list of strings, more than two keystrokes | That line is ignored |
| A keystroke longer than 40 characters, an unknown modifier or key | That line is ignored |
| A key with no modifier but Shift, other than `F1`–`F35`, `Back`, `Forward` | That line is ignored (it would take over typing) |
| `Shift` on a punctuation or digit key, or a control character in the text | That line is ignored |
| `Escape`, `Enter`, `Tab` with any modifiers | That line is ignored (the widgets' own keys) |
| One keystroke on two commands in the reader's file | None of those lines is applied; each command keeps its shipped shortcuts |
| A reader's keystroke that a shipped command holds | The reader's command gets it; the other command loses it |

Everything ignored or moved is logged (at most 20 problem lines) and summed up in one
status-bar notice in the window in front once the launch's windows are built (with
several restored, the last one built, unless the desktop has focused another), which
quotes nothing from the file. A log line writes a keystroke as this file does on this
platform (`Ctrl+S`, `Cmd+Shift+J`, `Ctrl+Page Down`), never as a GTK accelerator, and a
command by its menu label with its name beside it (`Save ("win.save")`); a keystroke
that could not be read is quoted as written. Text the log quotes from the file is cut to
60 characters, and it and the file's path have control, line-separator and
bidirectional-override characters escaped.

### Across machines, versions and layouts

- **Keys the desktop takes** (Super chords on Linux, Cmd+Tab, Alt+F4) are accepted and
  never fire; the app keeps no desktop's reserved list.
- **A command renamed or removed** in a later version turns its old line into an
  unknown-command line. There is no alias table.
- **One file synced across platforms** reads the same everywhere: `Cmd` means Super on
  Linux and Windows, where the desktop usually takes it. There are no per-platform
  sections.
- **Non-Latin layouts.** A Ctrl-letter shortcut fires on the physical Latin key when a
  Latin layout is installed beside Russian or Greek (X11, Windows), and not when the
  non-Latin layout is the only one. On macOS a Control-letter shortcut misses under a
  Russian input source; a Command shortcut on the menu bar still fires.
- **AltGr characters.** `Ctrl+\` fires as Ctrl+AltGr+ß on a German layout on X11 and
  Windows; on macOS a German `\` is Option+Shift+7 and `Cmd+\` cannot match, which is why
  Side by Side ships `Ctrl+7` / `Cmd+7` as its alternate. `Ctrl+*` and `Ctrl+_` fire on
  German as typed.
