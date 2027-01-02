# Plan: Preferences dialog

> **Status**: Approved by the operator. Nothing is built; the first piece of work is retiring [settings kept per window](#no-setting-belongs-to-a-window). No question is open; it waits for the word to start. It is implemented before the [help plan](PLAN.help.md). Read [Scopes](#scopes), [Settings offered](#settings-offered), [Design](#design), [Architecture](#architecture) and [Proposed TDD Rubrics](#proposed-tdd-rubrics).
>
> **Date/Time**: 2027-01-01 21:11

## Problem

The application's own settings live in `config.toml`, which has no surface in the
application. To widen the page margins or change the code font, a reader has to learn from
the manual page that the file exists, write TOML by hand, and restart. The Windows
package has no manual page at all. A mistake in the file is reported only in the log, and
one value of the wrong kind sets every setting back to its default. A misspelled key is not
reported at all, though the manual page says it is.

Other settings are offered in the menus, but there is no way to say how they should *start*.
A reader who wants every document to open with Auto-Reload off has to turn it off in every
window, every time.

### Root cause

`src/config.rs` reads the file once, into a `OnceLock` that hands out
`&'static Config`. Three things are therefore missing: a way to write the file, a way to
change the value in force, and a way to tell open windows that it changed.

The settings in the menus have no common rule. Each starts from a value fixed in the code or
copied from whatever is in front, and each is saved whether or not the reader ever chose it,
so "not chosen" cannot be told from "chosen".

## Scopes

| Scope | What it is | Settings |
|---|---|---|
| **Preference** | One value for the whole application, in `config.toml`, shared by every session | Everything in the dialog |
| **Session** | One value for every window of a session | Reading theme, Zoom, Play Animations, Spell Checker, and the toolbar and split arrangement as today |
| **Tab** | Belongs to one document's tab and moves with it | Auto-Reload, Show Unsafe Images, Load Unsafe Linked Documents, Keep Line Breaks, Break Lines Within Words |

### Overrideable settings

An **Overrideable Setting** is a preference that a session or a tab can depart from, through the
menu item it already has, or the toolbar control if it has one. This term goes into PRODUCT's
vocabulary when the first one is built. The menu item and the toolbar control are two surfaces of
one action, so they make the same choice and always show the same value. The dialog sets what
applies where no choice has been made.

| Overrideable Setting | Menu | Also changed from |
|---|---|---|
| Reading theme | View | Toolbar |
| Zoom | View | Toolbar, mouse wheel, and the percentage in the status bar |
| Show unsafe images | View | Toolbar |
| Auto-reload, Load unsafe linked documents | File | Toolbar |
| Check spelling | Edit | The editor's context menu |
| Play animations, Keep line breaks, Break lines within words | View | – |

- **No choice means the preference applies**, now and whenever it changes. Applying a new
  preference therefore reaches open tabs and sessions that have made no choice, and no others.
- **Every new or opened tab starts with no choice**, however it was opened: File ▸ New,
  File ▸ Open, a followed link or the command line. Nothing is copied from the tab in front or
  from the document that held the link.
- **Choosing the value the preference already has is no choice.** That is how a reader goes
  back to following the preference, without another control.
- **A choice is remembered** with its session or tab, and is still in force after a restart. That
  includes Load Unsafe Linked Documents, which is forgotten on restart today: the operator has
  retired that rule.

### Unsafe settings

Show Unsafe Images and Load Unsafe Linked Documents are off by default. Turning one on as a
preference turns it on for every document that has made no choice, those opened later included,
so the reader has to do it with care. As soon as either box is ticked in the dialog, a warning
appears under it, before anything is applied, and it stays for as long as the box is ticked:

| Setting | Warning |
|---|---|
| Show unsafe images | Any document you open can then load images from the internet. Websites can tell that you opened it. |
| Load unsafe linked documents | Links in any document can then open files from anywhere on this computer. |

It is a warning and not a question: OK and Apply already ask for a decision. Neither setting
lets a document reach a network share, which stays refused as it is today.

### No setting belongs to a window

A window comes and goes, so a setting kept in one never feels saved, and the reader cannot
predict what the next window will do. The toolbar and the split arrangement were moved to the
session for this reason; the rest follow.

| Setting kept per window today | Becomes | Remembered today |
|---|---|---|
| Auto-Reload | Tab | No |
| Status Bar | Session | Yes |
| Outline and Annotations, shown or hidden | Session | Yes |
| The divider between Outline and Annotations | Session | Yes |
| Zoom | Session, and overrideable | Yes |

A window still has things that are not settings: where it sits, its size, whether it is full
screen, its tabs and its Back and Forward history.

### Where the menu items are

*Preferences…* is the last item of the Edit menu, after a separator.

Nothing else moves. *Load Unsafe Linked Documents* and *Auto-Reload* stay in File and *Show Unsafe
Images* in View; the two unsafe settings are deliberately apart. View gains one section with
two check items, *Keep Line Breaks* and *Break Lines Within Words*.

## Settings offered

| Setting | Key | Control | Default | Overrideable by | Takes effect |
|---|---|---|---|---|---|
| **Page** | | | | | |
| Margins | `view.*_margin` (four keys) | One *margins control*: four numbers in a cross | 20 at the sides, 16 above and below | – | Previews redrawn |
| **Reading** | | | | | |
| Reading theme | `defaults.reading_theme` | List of the themes, each with its emoji, as in the View menu | System | Session | Previews redrawn |
| Zoom | `defaults.zoom` | List of the zoom steps, 50% to 300% | 100% | Session | Previews redrawn |
| Keep line breaks | `defaults.keep_line_breaks` | Check box | Off | Tab | Previews redrawn |
| Break lines within words | `defaults.break_within_words` | Check box | Off | Tab | Previews laid out again |
| Play animations | `defaults.play_animations` | Check box | On | Session | At once |
| **Documents** | | | | | |
| Welcome text in new documents | `documents.welcome_text` | Check box | On | – | The next new document |
| Auto-reload | `defaults.auto_reload` | Check box | On | Tab | At once; turning it on catches up |
| Check spelling | `defaults.spell_check` | Check box | Off | Session | At once |
| Show unsafe images | `defaults.show_unsafe_images` | Check box | Off | Tab | Previews redrawn |
| Load unsafe linked documents | `defaults.load_unsafe_linked_documents` | Check box | Off | Tab | The next click |
| **Code** | | | | | |
| Code font | `code.font` | List of installed fixed-width fonts | `monospace` | – | Previews redrawn |
| Padding around the code | `code.block_padding` | Number | 12 | – | Previews redrawn |
| Light mode colors | `code.light_theme` | List of the bundled highlighting themes | InspiredGitHub | – | Previews redrawn |
| Dark mode colors | `code.dark_theme` | List of the bundled highlighting themes | base16-ocean.dark | – | Previews redrawn |
| **Windows** | | | | | |
| Width × Height of a new window | `window.width`, `window.height` | One setting: two numbers with × between them | 1435 by 720 | – | The next new window |
| Width of the outline | `outline.width` | Number | 240 | – | The next window to open |
| Longest path in the status bar | `window.status_path_max` | Number, 0 for no limit | 100 | – | Status bars rewritten |
| **Limits** | | | | | |
| Largest local image | `images.local_file_limit_mib` | Number | 16 | – | Previews redrawn |
| Longest word offered corrections | `spell_check.suggest_max_chars` | Number, 0 for none | 20 | – | The next right-click |
| Hurried animation delay | `images.short_frame_delay_ms` | Number | 50 | – | Previews redrawn |

Every key in `config.toml` is offered; none is left to the file. Dragging the outline's edge
is not remembered anywhere, so its width matters at every start and not only the first.

What the new ones mean:

- **Zoom**: the size a session starts at. Zoom In and Zoom Out make the session's own choice.
  Reset Zoom, and a click on the percentage in the status bar, go back to the preference, which is
  100% unless the reader has changed it.
- **Keep line breaks**: a single line break in the source shows as a line break, instead of
  the space that CommonMark makes of it. It applies to the preview and to exports alike, so an
  exported file matches the page. A heading's entry in the outline and its `#anchor` still read
  the break as a space, so that links into the document do not depend on a setting.
- **Break lines within words**: a line of the preview fills its full width and breaks wherever
  it ends, in the middle of a word if need be. Off, it breaks between words, and inside one only
  when that word is wider than the pane, as today. The preview only: neither the editor nor an
  export changes.
- **Welcome text**: off, a new document starts empty, whether from File ▸ New, a new window, or
  a start with nothing to restore. There is nothing to override.

### Help on each setting

Each setting explains itself in a tooltip, over its label and its control alike:

| Setting | Tooltip |
|---|---|
| Margins | Space between the edges of the preview and its text, in pixels at 100% zoom. |
| Reading theme | The look of the preview. A session can choose another in the View menu. |
| Zoom | The size of the preview's text and images. A session can choose another in the View menu. |
| Keep line breaks | Show each line break in the source as a line break, instead of joining the lines. Exports do the same. |
| Break lines within words | Fill each line of the preview and break it wherever it ends, even inside a word. |
| Play animations | Play animated pictures. If the system is set to reduce animations, they stay still. |
| Welcome text in new documents | Start each new document with the welcome text, instead of empty. |
| Auto-reload | Show changes that other programs make to an open file. |
| Check spelling | Underline misspelled words in the editor, and offer suggestions for correction. |
| Show unsafe images | Show images from the internet and from outside the document's folder. A website can tell when its image is loaded. |
| Load unsafe linked documents | Let links open documents outside the folder of the document they are in. |
| Code font | The font for code, in the text and in blocks. |
| Padding around the code | Space between the edge of a code block and its code, in pixels at 100% zoom. |
| Light mode colors | Syntax highlighting when the preview has a light page, whether or not the desktop is in light mode. |
| Dark mode colors | Syntax highlighting when the preview has a dark page, whether or not the desktop is in dark mode. |
| Width × Height of a new window | The size of a window that has no earlier size to return to, in pixels. |
| Width of the outline | How wide the outline is when a window opens, in pixels. |
| Longest path in the status bar | Longer paths are shortened in the middle to this many characters. 0 never shortens. |
| Largest local image | Images in files larger than this are not shown. |
| Longest word offered corrections | Longer words get no suggestions, because finding them is slow. 0 turns suggestions off. |
| Hurried animation delay | Some animated pictures ask for frames too fast to see. Each of those frames is shown for this long instead. |

Kept elsewhere, and not offered here:

| Setting | Why |
|---|---|
| Creating or editing reading themes | Far too many keys for a dialog. The [help](PLAN.help.md#topics) recommends editing `themes.toml` by hand, with an agent's assistance |
| Toolbar layout, split arrangement, spelling language, automatic updates | Each has a menu item and one value already. The first three belong to one session and the last to the session manager |

## Design

Illustrations of layout and content, not of exact colours: the real window is drawn in the
desktop's own style.

### ✅ Sections in a list, with OK, Apply and Cancel

![The Preferences window. Page, Reading, Documents, Code, Windows and Limits are listed on the left. Page shows a single setting labelled Margins: four number fields in a cross, top, left, right and bottom, around a small picture of a page, with one reset arrow. A pane along the bottom holds Open Settings File on the left and OK, Apply and Cancel on the right.](plan-preferences-dialog.svg)

![The other five sections, each a short list of rows. Reading and Documents are mostly check boxes, with a note below saying which settings a session or a document can choose for itself. Code, Windows and Limits hold lists and numbers. The sixth picture shows Documents again with Show unsafe images ticked and a warning under it.](plan-preferences-sections.svg)

- **The margins control** is one setting to the reader: one label, one reset. Each field sits
  on the side of the page that it changes, and the picture in the middle is fixed, not a
  preview.
- **The buttons** are in the same order on every platform: OK, Apply, Cancel.
- **Controls are flush with the right edge** of their group, check boxes included. The reset
  arrow is to the left of the control, so that it moves nothing when it comes and goes.
- **The size of a new window** is one setting with one reset, as the margins are. Its two
  fields are the same kind of number field as theirs, with − and +, on a line below the label.
- **The reading theme list** shows each theme's emoji beside its name, in the open list and for
  the current choice alike. Its names come from `Themes::chooser_label`, as the menus' do.
- **Tooltips** hold the [help on each setting](#help-on-each-setting). A screen reader gets the same text
  as the control's description, since a tooltip alone is out of its reach.
- **Check boxes, not switches**: a switch promises to act at once, and nothing here does until
  OK or Apply.
- **A warning** appears under either unsafe setting while it is ticked; see
  [Unsafe settings](#unsafe-settings).
- **Notes under a section** say which of its settings a session or a document can choose for
  itself. Where this session has made its own choice, the note names it, so a reader who changes
  the preference and sees nothing happen knows why.
- *Open Settings File…* hands `config.toml` to the system's editor, through
  `launch::open_file`, to mend a mistake or to copy settings elsewhere. It is disabled while
  there is no file.

### ❌ One scrolling page

All the settings in sight at once. Rejected by the operator in favour of separate sections,
which also leave room for more.

### When something is wrong

![Two windows. In the first, a banner says the settings file has a mistake, on which line and where the file is; every control is disabled, and so are OK and Apply. In the second, a banner says the changes were not applied because the file could not be written; the reader's edits are still in the fields and every button works.](plan-preferences-problems.svg)

## Possible approaches

### ✅ 1. OK, Apply and Cancel

The dialog holds the reader's edits until they choose. **OK** applies them and closes.
**Apply** applies them and stays open, and is disabled while there is nothing to apply.
**Cancel**, Escape and the window's close button all close it and drop what has not been
applied; what was already applied stays.

**Why it wins**: the operator's choice. Nothing changes until the reader says so, several
changes land together with one write and one redraw, and Apply still lets a margin be judged
against the page with the dialog open.

### ❌ 2. Each change applies at once

No buttons, as GNOME does it. Rejected by the operator: there is no moment of decision, and
no way to back out of a change.

### ❌ 3. Write the file and ask for a restart

The smallest change, since the value in force could stay fixed for the life of the process.
Rejected because a restart costs undo history, and asks about unsaved documents, for the sake
of a margin.

### ❌ 4. An "Edit config.toml" menu item only

No dialog to build, but it leaves the reader writing TOML, which is the problem.

## Recommendation

Approach 1, with these decisions inside it.

**The file stays the reader's.** The writer edits the changed keys and leaves comments, order
and unknown keys as they are. That takes `toml_edit`, which is already in `Cargo.lock`
underneath the `toml` crate, so there is nothing new to fetch or audit. Serialising the
whole `Config` was rejected: it would delete comments and pin every default.

**Reset is an edit like any other**: it shows the default, and takes effect with OK or Apply.
It then removes the key, rather than writing the default's value, so a reader who never
chose a value follows the default if a later version changes it.

**A file that does not parse is never written over.** The dialog opens with its controls
disabled, and says which line is at fault and where the file is.

**Changes are saved together or not at all.** If the file cannot be written, nothing is
applied, the dialog stays open with the edits still in it, and it says why. OK does not close
it in that case.

**Every session shares the file.** Before each write, the file is read again and only the
keys the reader edited are changed in what it holds now. If a value changes elsewhere while
the dialog is open, fields the reader has not touched show the new one. A running session takes in another's change when one of its
windows comes to the front, as it already does for globally ignored words
(`window::spelling::follow_other_instances`). Hand edits take effect the same way, which
removes the restart for them too.

**A key that is not recognised is named in the log**, which is what the manual page already
promises. The file is still used, and the key is left in it.

**Every number has limits**, used by the file and the dialog alike. The margins, the padding and
the window and outline sizes have none today, and accept a negative number.

**Existing sessions**: a saved value equal to today's default is read as no choice, and any other
as the reader's own. What each window remembered becomes one value for the session, taken from
the window that was last in front, as was done for the toolbar.

## Architecture

**Changed**

- `src/config.rs` becomes `src/config/mod.rs`. It still owns the shape, the defaults and
  the parsing. **Its responsibility grows**: the value in force can now be replaced, so
  `config()` returns a shared handle (`Arc<Config>`) instead of `&'static Config`, and
  the call sites that hold a reference into it change with it. It remains readable from any
  thread. The limits of every number become constants here, used by both the parser and the
  dialog. It gains the `[defaults]` and `[documents]` sections and reports unrecognised keys,
  by comparing the file with the settings table below. The snapshot of the configuration
  directory, taken before `XDG_CONFIG_HOME` is redirected, does not change.
- `src/app/setup.rs`: registers the action, and `re_render_all_windows` is reused as it
  is for the redraw. It already keeps each tab's mode and reading position.
- `src/session/schema.rs`, `src/session/migrate.rs`: a new session version. Overrideable values
  are saved only when chosen (`Option`, absent for no choice), in `Session` or `TabSession`.
  `ChromeSession` and the window's zoom move up into `Session`.
- `src/winstate/`: the scope table in its header loses the window-scoped row for settings.
  `TabState` holds the tab's own choices, Auto-Reload now among them.
- `src/window/`: the status bar, sidebar and zoom actions become `app.` actions that act on every
  window, as `window::arrangement` does for the split. `window::inherit_from` and the zoom
  handling in `tabs/dnd.rs` are left with nothing to do. `win.auto-reload` mirrors the tab in
  front, as `win.show-unsafe-images` does, and the file monitor asks the tab, not the window.
- `src/window/tabs/lifecycle.rs`, `src/app/openbatch.rs`, `src/window/linknav.rs`: a new tab no
  longer takes Show Unsafe Images from the tab in front or from the document that held the link.
- `src/renderer/`, `src/export/walk.rs`: a soft break becomes a hard one when line breaks are
  kept, decided once where the parser's events enter, so that the page, an export, a collapsed
  section's text and a copy cannot disagree.
- `src/tags.rs`, `src/renderer/wrapchar.rs`, and the table cells in `src/renderer/end.rs` and
  `src/widgets/table/`: the wrap mode takes the tab's choice.
- The callers of `app::commands::WELCOME` ask one function for a new document's text. The test for
  an untouched new document, `winstate::is_blank_welcome`, accepts both that text and an empty
  document, so that opening a file still takes over the blank tab.
- `src/app/menubar.rs`, `src/app/commands.rs`, `data/keymaps/*.toml`: the two new View items, and
  Edit ▸ Preferences… in a last section of its own. Its shortcut is `Ctrl+,` on Linux and Windows
  and `Cmd+,` on macOS, where that is the standard.
- `src/window/statusbar.rs`: an entry point that rewrites the path when its limit changes.
- `src/window/mod.rs`: each window follows the file as it comes to the front.

**New**

- `src/config/store.rs`: the file on disk. Sets or removes a group of keys in the text and
  keeps the rest, writes once through `support::atomic_io::write_atomic` (which follows a symlink, so
  a dotfiles setup survives), and notices that the file has changed. No GTK.
- `src/prefscope.rs`: what an Overrideable Setting is worth here: the tab's or session's choice if
  there is one, otherwise the preference; and whether a new value is a choice at all. No GTK. It
  is the only place that combines the two, so no caller reads a default by itself.
- `src/app/preferences.rs`: the `app.preferences` action, and the one function that
  carries out a set of changes: store, replace the value in force, refresh what shows it.
- `src/app/preferences/rows.rs`: the table of settings offered: key, label, tooltip, warning, group, kind of
  control, limits, which scope can override it, and what has to be refreshed. No GTK. A test holds
  it against `Config`'s fields, so a new setting cannot be forgotten.
- `src/app/preferences/draft.rs`: the reader's edits before they are applied: what differs
  from the values in force, what is being reset, and so whether Apply is enabled. No GTK.
- `src/app/preferences/dialog.rs`: builds the window from the table: the list of sections,
  the section chosen, and the button pane. Not modal, and only one for the application.
- `src/widgets/margins.rs`: the margins control. It takes and gives four numbers and their
  limits, and knows nothing of settings. Each field has a name of its own for assistive
  technology ("Left margin"), and Tab goes top, left, right, bottom.

**How they connect**: dialog → `draft` → on OK or Apply, `app::preferences` →
`config::store` → `config` → refresh. The dialog never touches the file, and the draft is
the only copy of a value, gone when the dialog closes. A change
noticed on disk enters at `config` and takes the same refresh.

**Change accountability**: `app.preferences` joins the
[uncommon commands](CAM.md#uncommon-commands--outside-this-matrix-by-design): a menu item and
a shortcut, no toolbar button; so do the two new View items, without shortcuts. The toggles
with a toolbar button keep their rows in the action matrix. Where one setting is offered in a menu
and elsewhere, both bind the one action by name and the choice is made in that action, as the
multi-surface matrix requires, so neither surface can skip it. The dialog is not one of those
surfaces: it sets the preference, in another scope. Every redraw falls under reading-position
preservation, and keeping line breaks also under the rendering matrix, for which the export is a
surface.

**Documents that change with the code**: the manual page (`packaging/man/scribobulate.5`),
which says the file is read once at startup; TECH's `config.rs` row; SCHEMA's actions and session
file; `MANUAL-TEST.md`. These TDD rubrics state the old rules and are rewritten or removed: 2.20
and 2.2·wrap (the new settings are exceptions to both), 9.13, 9.17, 13.3, 13.8, 13.9, 14.11,
15.9, 15.10, 16.12, 18.12, 19.2 to 19.5, 20.13, 20.21, 27.6 and 31.6.

**Platform checks**: on macOS, whether the item also belongs in, or already appears in, the
application menu, where Mac users look for it, and that `Cmd+,` fires. On Windows, that
`Ctrl+,` fires and that the font list is sensible.

### Order of work

All of it comes before the [help plan](PLAN.help.md), whose pages describe the dialog and the menus
as this plan leaves them.

1. No setting belongs to a window: the session's settings and per-tab Auto-Reload, with the new
   session version. Useful by itself, and everything after it is simpler for it.
2. `config` can be written, replaced and followed. Testable without a window, and already
   useful: hand edits apply without a restart.
3. Overrideable Settings, settable in the file, and the welcome text.
4. Keep Line Breaks and Break Lines Within Words, with their View items.
5. The margins control and the draft.
6. The dialog, menu item and shortcut.

## Proposed TDD Rubrics

### A new or opened document starts from the preferences
- **Given** an Overrideable Setting, and a tab in front that has made its own choice
- **When** a document is created or opened, in any way, a followed link included
- **Then** its tab uses the preference, not the choice made in any other tab

### A menu choice overrides the preference
- **Given** a setting that a tab or a session can override
- **When** the reader chooses another value, from its menu item or its toolbar control
- **Then** it applies to that tab alone, or to every window of that session
- **And** the menu and the toolbar both show it
- **And** a later change of the preference does not alter it

### Without a choice the preference applies
- **Given** a tab or a session that has made no choice of its own
- **When** the preference changes
- **Then** it uses the new value

### Choosing the preference's own value goes back to following it
- **Given** a tab or a session with its own choice
- **When** the reader sets it back to the value the preference has
- **Then** it follows the preference again from then on

### A choice is remembered
- **Given** a tab or a session with its own choice
- **When** the application is closed and its session opened again
- **Then** the choice is still in force

### Permission never passes along a link
- **Given** a tab that has made its own choice of an unsafe setting
- **When** the reader follows a link in it to another document
- **Then** the document opened uses the preference, not that tab's choice

### Turning on an unsafe preference warns the reader
- **Given** the Preferences dialog
- **When** the reader turns on showing unsafe images or loading unsafe linked documents
- **Then** a warning beside that setting says what it lets documents do, before anything is applied
- **And** it is shown whenever the setting is on in the dialog, and goes when it is turned off

### Reset Zoom goes back to the preference
- **Given** a session with its own zoom
- **When** the reader resets the zoom
- **Then** every preview has the zoom set in Preferences, and the session follows that from then on

### No setting differs between windows
- **Given** a session with more than one window
- **When** the reader changes a setting that does not belong to a tab, in any window
- **Then** every window of the session changes with it, and so does the next one to open

### A tab keeps its settings when it changes window
- **Given** a tab with its own choices
- **When** it is moved to another window
- **Then** its choices go with it, and the menus there show them

### Auto-Reload belongs to the document
- **Given** two tabs in one window, with Auto-Reload on in one and off in the other
- **When** both files change on disk
- **Then** only the first is reloaded
- **And** turning it on in the other brings that one up to date

### Line breaks can be kept
- **Given** a document where single line breaks separate lines of text, and Keep Line Breaks on
- **When** it is shown in the preview or exported
- **Then** each of those lines starts on a new line, on the page and in the export alike
- **And** links to its headings work as they do with the setting off

### Lines can break within words
- **Given** Break Lines Within Words on
- **When** the preview lays out text that does not fit on one line
- **Then** lines are filled to the pane's width and may end inside a word
- **And** the editor and exports are unchanged

### New documents can start empty
- **Given** the welcome text turned off in Preferences
- **When** a new document is created, or the application starts with nothing to restore
- **Then** the document is empty
- **And** opening a file while it is untouched takes its place, as with the welcome text

### A session saved by an earlier version keeps its look
- **Given** a session saved by an earlier version, with settings kept in each window
- **When** it is opened
- **Then** each of those settings has the value from the window that was last in front

### A misspelled setting is reported
- **Given** a settings file with an entry the application does not recognise
- **When** the file is read
- **Then** the log names the entry, and every other setting in the file is used

### Preferences are reachable and single
- **Given** any document window
- **When** the reader chooses Preferences…, the last item of the Edit menu, or presses its shortcut
- **Then** the Preferences dialog opens, showing the values in force
- **And** choosing it again, from any window, brings the same dialog forward

### Nothing changes until the reader says so
- **Given** the Preferences dialog with changes not yet applied
- **When** the reader looks at any window, or at another section of the dialog
- **Then** every window is as it was, and the changes are still in the dialog

### Applied preferences take effect everywhere
- **Given** the Preferences dialog with changes in any of its sections, and any number of open windows
- **When** the reader chooses OK or Apply
- **Then** every window shows all of the changes without a restart, except where a session or a tab has made its own choice, and except sizes, which apply to the next window
- **And** every document keeps its view mode, its reading position and its unsaved edits
- **And** OK closes the dialog, while Apply leaves it open

### Cancel drops what was not applied
- **Given** the Preferences dialog with changes, some of which may have been applied
- **When** the reader chooses Cancel, presses Escape or closes the dialog
- **Then** it closes, changes not applied are dropped, and those already applied stay

### Apply is offered only when there is something to apply
- **Given** the Preferences dialog
- **When** every setting shows the value in force
- **Then** Apply is disabled, and it is enabled as soon as one differs

### Margins are set side by side with the page they surround
- **Given** the Page section
- **When** the reader looks at the margins
- **Then** they are one setting, with the top, left, right and bottom values each on its own side of a page
- **And** resetting it resets all four

### A preference is kept
- **Given** the reader has applied a changed setting
- **When** the application is started again, in any session
- **Then** the changed value is in force

### Saving a preference leaves the rest of the settings file alone
- **Given** a settings file holding the reader's own comments, order or unrecognised entries
- **When** the reader applies changes to some settings
- **Then** only those settings differ in the file

### A preference can be reset
- **Given** a setting the reader has changed
- **When** the reader resets it and applies that
- **Then** the default is in force, and the setting follows the application's default from then on

### A settings file that cannot be read is never overwritten
- **Given** a settings file that is not valid
- **When** the reader opens Preferences
- **Then** the dialog says what is wrong and where the file is
- **And** nothing can be changed there until the file is mended

### Preferences that cannot be saved are not applied
- **Given** a settings file that cannot be written
- **When** the reader chooses OK or Apply
- **Then** no window changes, the reader is told why, and the dialog stays open with the changes still in it

### Other sessions take in a changed preference
- **Given** two sessions running
- **When** a setting is applied in one, or the settings file is edited by hand
- **Then** the other uses the new value once one of its windows comes to the front

### The dialog says when a reading theme overrides it
- **Given** a reading theme that chooses its own code colours
- **When** the reader looks at the code colour settings
- **Then** the dialog says that the current theme decides them

### The dialog says when this session has its own choice
- **Given** a session that has chosen its own value for a preference
- **When** the reader looks at that preference
- **Then** the dialog says that this session uses its own

### Every preference explains itself
- **Given** the Preferences dialog
- **When** the reader rests the pointer on a setting
- **Then** a tooltip says briefly what the setting does
- **And** a screen reader offers the same explanation

### A reading theme is listed the same way everywhere
- **Given** a reading theme with an emoji of its own
- **When** the reader looks at the reading theme in Preferences, with its list open or closed
- **Then** the theme is shown with its emoji and name, as the menus list it

### Every preference can be used from the keyboard and by assistive technology
- **Given** the Preferences dialog
- **When** the reader uses only the keyboard, or a screen reader
- **Then** every setting and its reset can be reached, is announced by name and can be changed
- **And** Enter chooses OK and Escape chooses Cancel

## Technical details preserved

- Below GTK 4.7 no text view or tag may use `GTK_WRAP_WORD_CHAR`: a screen reader asking about it
  aborts the application. `GTK_WRAP_CHAR`, which Break Lines Within Words needs, is safe there.
- A heading's outline entry and `#anchor` read both kinds of break as a space already, so turning
  soft breaks into hard ones leaves them as they are.
- The supported floor is GTK 4.6. `GtkFontDialog` needs 4.10 and `GtkFontButton` is
  deprecated from 4.10, so the font control is a plain list filled from Pango's installed
  families, keeping those that report themselves monospace.
- `code.font` may hold a list of families (`JetBrains Mono, monospace`). The dialog writes
  the chosen family followed by `monospace`. A value it did not write is shown as its own
  entry and never simplified.
- An image refused for its size stays a placeholder until the preview is redrawn, so raising
  the limit must redraw, and must not be answered from the image cache.
- `cargo xtask lint-references` already compares the keys in `config.rs` with the manual
  page. It names the file, so moving the module moves the check.
