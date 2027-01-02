# Plan: In-app help

> **Status**: Drafting. Nothing is built; the first piece of work is the host interface, the read-only mode and freeing the outline from document windows. Blocked on the [Preferences plan](PLAN.preferences.md), which is implemented first, and on the operator's approval; the layout is proposed in [Design](#design). Read [Design](#design), [Recommendation](#recommendation), [Architecture](#architecture) and [Proposed TDD Rubrics](#proposed-tdd-rubrics).
>
> **Date/Time**: 2027-01-01 21:10

## Problem

Scribobulate does not explain itself. Help ▸ Keyboard Shortcuts lists the keys and Help ▸
Markdown Reference opens a website about Markdown. Nothing in the application says what an
annotation is, how Side by Side works, where unsaved work goes after a crash, or what a
session is. The README covers some of it but is written for someone deciding whether to
install.

The help should be written in Markdown, with pictures, and shown by Scribobulate's own
preview: the application is a Markdown viewer, so its help is also its best demonstration.

### Root cause

The preview can only be fully used inside a document tab. `preview::render` does build a
preview without one, but several of its actions look up the tab they are in and do nothing
when there is none: following a link to another document or website, and opening a collapsed
section. A help window built on it today would display pages whose links are dead.

## Possible approaches

### ✅ 1. A help window inside the application, using the preview through a small interface

The window has a sidebar, with the topics above and the page's outline below, beside one
preview. The preview stops calling the tab code
directly for what depends on where it is shown, and asks its *host* instead. A tab is one
host and the help window is another.

**Why it wins**: it is the real preview, so themes, tables, highlighted code and animated
pictures all work, and every later improvement reaches the help by itself. The interface is
small and useful in its own right.

### ❌ 2. Move the preview into its own crate

Measured with a text scan of `src/`: leaving out the window, tab and application layers,
the preview depends on **52 of the 75 top-level modules, roughly 60% of the code**, including
themes, images, folding, annotations, configuration and the session. Twelve of those modules
also call back up into the layers a crate would have to leave behind. So this would be a move
of most of the application, not an extraction. Many of the preview's tests also open real
document windows, and would have to be rewritten or left behind.

It buys nothing here, because the help window is in the same program. It would be needed if
*another* program had to show Markdown, such as the session manager. Approach 1 removes the
first of the upward calls, so it is not wasted if that day comes.

### ❌ 3. Open each help page as an ordinary document tab

Almost free, but the page could be edited, would be restored with the session, would offer
annotation and Save, and would mix with the reader's own documents.

### ❌ 4. Publish the help as a website and open the browser

Needs the network, and describes the newest version rather than the one installed. It also
does not show our own preview.

## Recommendation

Approach 1, with these decisions inside it.

**The pages are ordinary Markdown in `data/help/`**, with pictures in
`data/help/images/`, so they also read well on GitHub. One file lists the topics and their
order.

**They are installed as files, beside the dictionaries**, and found through the same search
of the data directories (`datapaths`). Building them into the program was the alternative,
and would guarantee that page and program match. It was rejected because pictures would need
a second way past the check that keeps a document's images inside its own folder, and that
check is a security boundary not worth complicating. With files, the help's folder is simply
the document's folder and the existing checks apply unchanged. The reader's configuration
directory is left out of the search, so an old copy there cannot replace the help.

**A page never spells out a shortcut.** It names the command, `{key:win.save}`, and the
application puts in the key in force: right on each platform, and right for a reader who has
changed it. A command with no key reads "no shortcut".

**Tests keep the pages true.** They fail when a page names a command or a menu path that does
not exist, links to a missing page or heading, shows a missing picture, or is not in the
topic list. They cannot tell whether the prose is right; that stays with the change that
alters the behaviour, and with the release check.

**F1 opens the help, and Keyboard Shortcuts moves to F12.** F12 is free on all three
platforms. `Ctrl+?` (`Cmd+?` on macOS) keeps working for Keyboard Shortcuts as well, but
cannot be its only key: macOS keeps `Cmd+?` for its own Help search, so the menu there could
not show it.

**Pictures are taken on macOS**, where most readers are expected to be. The Mac seat takes
them with a script, `scripts/gen-help-images.sh`, so that they can be retaken alike: fixed
window size and theme, the repository's own sample documents, and settings and session
folders of its own, so nothing of the operator's shows. They are stored as WebP in the
repository. Retaking them is a step before a release, not part of every build. A picture
avoids showing a shortcut or the menu bar where it can, since those differ on Linux and
Windows and a picture cannot be corrected as the text is.

**An agent drafts the pages and the operator reviews them.** They are drafted from TDD and
PRODUCT, and reviewed in Scribobulate with annotations. A page is not finished until the
operator has passed it.

**The help has a preview of its own.** It is a separate instance of the widget, never a
document's preview lent to the help or switched over. Its page, selection, scrolling,
collapsed sections, outline, zoom and Back history are its own, and nothing done in one
preview reaches another. They share only what the whole application shares: the chosen
reading theme, the settings and the cache of decoded pictures.

**Each instance is either interactive or read-only**, fixed when it is built and never
changed afterwards. Every document tab's is interactive, with everything it has today,
whether or not the help is open. The help's is a *read-only preview*:

| | Interactive | Read-only |
|---|---|---|
| Select, copy, a code block's Copy button, links, collapsed sections | Yes | Yes |
| Annotate (the bar over a selection, the menu, the shortcut) | Yes | Absent |
| Comment markers already in the page | Open a card with Edit, Remove, Accept and Follow-up | Open a card to read, with no buttons that change anything |
| Ticking a task | Changes the document | A picture of a box: no hand cursor, no response |
| Right-click menu | The full menu | Copy, Select All and, on a link, Copy Link Location |

What a read-only preview does not offer is **left out, not greyed**: a greyed command suggests
there is a way to enable it, and here there is none. It is also switched off underneath, so
no key or other route reaches it. Markers stay readable because the page that explains
annotations has to show one.

**The help has the same outline as a document**: the same widget, showing the headings of the
page on screen. Clicking one goes there, and the heading being read stays marked as the
page scrolls. The heading tree (`outline_view`) already knows nothing of document windows,
and Insert Link's heading picker uses it too. What marks the current heading does depend on
them, and is freed rather than copied. Topics and outline share the sidebar with a
divider, as Outline and Annotations do in a document window.

**First version**: read, follow links, go back and forward, copy text, and filter the topic
list by words in the pages. Finding text *within* a page is left out, because the find bar
belongs to document tabs. So are the outline's filter and its expand and collapse buttons,
which are tied to document windows and matter little on short pages.

### Topics

| Topic | Covers |
|---|---|
| Getting started | Opening a file, the three views, where things are |
| Reading | Outline, links, collapsed sections, zoom, reading themes, pictures |
| Editing | Format commands, lists, tables, Focus Here |
| Live reload | Files changed by another program, conflicts |
| Annotations | Highlights, comments, suggested edits, the annotations pane, working with an agent |
| Find and replace | Options, history, searching in a selection |
| Tabs, windows and sessions | Moving tabs, what is restored, named sessions |
| Import and export | HTML, web addresses, PDF |
| Spell checking | Languages, ignored words, adding a dictionary |
| Recovering work | What happens after a crash |
| Customising | Preferences, choosing a reading theme, keymap |
| Making a reading theme | Where `themes.toml` goes, a small worked example, and the recommendation to edit or create themes by hand with an agent's assistance |
| Updates and privacy | What is checked, what is sent |

*Making a reading theme* has to give an agent what it needs: the file's location on each
platform, the shipped themes as examples, a request to start from, and a link to the full
list of keys ([SCHEMA](SCHEMA.md#reading-theme-file-themestoml)) online, since the Windows
package has no manual page. It also says that an edited theme shows after a restart.

The [Preferences plan](PLAN.preferences.md) is implemented before this one (the operator's
decision), so *Customising* describes the dialog from the start, and the pages and pictures show
the menus as that plan leaves them.

## Design

Illustrations of layout and content, not of exact colours: the window is drawn in the
desktop's own style, and the page in the reader's reading theme.

### ✅ A. One sidebar, topics over outline

![The help window. Back and Forward above; a sidebar with the topics and their filter box over the outline of the page; and the page itself, showing a heading, a shortcut, a highlighted claim with its comment marker and a picture.](plan-help-window.svg)

The arrangement of a document window, with Topics where Outline is and Outline where
Annotations is, so there is nothing new to learn.

### 💡 B. Outline on the right

![The same window with the topics in a column on the left and the outline in a column on the right of the page.](plan-help-window-alternative.svg)

Familiar from documentation websites and gives both lists the full height, but takes width
from the page and puts the outline on the other side from where document windows have it.

### The two previews

![Side by side, a document tab and the help window. The document has an Annotate bar over its selection, tasks that can be ticked and the full context menu. The help has neither bar nor working tasks, and a menu of Copy and Select All. Below: each has its own page, selection, scroll position, collapsed sections, outline, zoom and Back history; both share the reading theme, the settings and the picture cache.](plan-help-previews.svg)

## Architecture

**Changed**

- `src/preview/render.rs`, `src/preview/interactions.rs`: ask the host for what depends on
  where the preview is shown: follow a link, open or close a collapsed section. `render`
  takes the host and the mode as arguments, so no caller can forget to choose. Behaviour in
  tabs is unchanged.
- `src/preview/annotate/`, `src/codeview/`: take the mode from one place. A preview without
  an annotation sink already half behaves as read-only (its cards have no buttons, and a
  ticked task is dropped), but only by omission, and a tab's preview is briefly in that state
  while it is being built. The mode makes it a stated choice: read-only never wires the
  annotation bar or the task click, and refuses a sink.
- `src/window/contextmenu.rs`: the read-only menu, built from the same rows, labels and
  access keys as the full one, holding only what applies. The full menu finds its commands
  through the document window, so it cannot be reused by hiding rows alone.
- `src/window/outline_nav.rs`: loses what is not about a document window (see
  `outline_follow.rs` below) and calls it instead. The editor's caret, the live-edit rebuild
  and the saved folding stay. Behaviour in document windows is unchanged.
- `src/window/sidebar.rs`: `SidebarPane`'s filter and close button become optional, so the
  help's two sections have the same look without them.
- `src/window/linknav.rs`, `src/window/foldsplice.rs`: reached through the tab's host.
- `src/app/setup.rs`: `re_render_all_windows` also redraws the help window, so a change
  of theme reaches it.
- `src/app/menubar.rs`, `src/app/commands.rs`, `data/keymaps/*.toml`: Help ▸
  Scribobulate Help as the first item, on F1, and Keyboard Shortcuts on F12.
- `src/datapaths.rs`: a search that leaves out the configuration directory.
- Packaging: `packaging/linux/payload.sh` and `uninstall.sh`,
  `packaging/macos/bundle.sh`, `packaging/windows/stage.ps1`, each beside its
  dictionaries step.

**New**

- `src/preview/host.rs`: the `PreviewHost` interface and the `PreviewMode` of a preview
  (interactive or read-only), and nothing else. There is no way to change the mode of a
  preview that exists.
- `src/window/previewhost.rs`: the tab's implementation, which forwards to the functions
  the preview calls today.
- `src/outline_follow.rs`: keeps an outline list in step with a preview: which heading is at
  the top of the page, which visible row stands for it, and marking that row without
  navigating. It works on a preview and a list and knows no window. It owns the two guards
  that tell its own marking from a reader's click, which each tab holds today.
- `src/help/mod.rs`: the `app.help` action and the one help window.
- `src/help/topics.rs`: the topic list, the key substitution, the filter, and which topic a
  link names. No GTK.
- `src/help/window.rs`: the topic list and the outline beside the preview, Back and Forward,
  and the help's host.
- `data/help/`: the pages, their pictures and the topic list.
- `scripts/gen-help-images.sh`: retakes the pictures. Runs on macOS only.

**How they connect**: `app.help` → `help::window` → `help::topics` for the text →
`preview::render` with the help's host, read-only. The page's outline comes from `outline::extract_headings` and
`outline_view::build_outline_content`, and follows the page through `outline_follow`. A
clicked link comes back to the host. It goes
through `links::resolve_doc_link` with the help folder as the document's folder, so another
page opens in the same window, and a web address goes to the browser through
`links::open_url`. Nothing under `help/` uses tabs, and the preview does not know that
help exists.

**Change accountability**: `app.help` joins the
[uncommon commands](CAM.md#uncommon-commands--outside-this-matrix-by-design): a menu item and
a shortcut, no toolbar button. The help window is one more place that shows the theme.

**Documents that change with the code**: PRODUCT (vocabulary, *read-only preview*
among it, and "How is it used?"), TECH
(module row and the system diagram), POLICY if you want "a change to user-visible behaviour
updates its help page" to be a rule, RELEASE (retaking the pictures), `MANUAL-TEST.md`.

**Platform checks**: a look at the window on macOS and Windows, since it is a new window;
that F1 and F12 fire, on a Mac
keyboard too; and that each installed package finds its pages.

### Order of work

All of it comes after the [Preferences plan](PLAN.preferences.md) is implemented.

1. The host interface, the two modes and `outline_follow`, with document tabs as their only user. No visible
   change, and the existing tests are the proof.
2. The help window, outline included, with two or three pages, installed on all three platforms.
3. The remaining pages, drafted for review a few at a time.
4. The picture script and the pictures, by the Mac seat, once the pages say what to show.

## Proposed TDD Rubrics

### Help opens from the Help menu
- **Given** any document window
- **When** the reader chooses Help ▸ Scribobulate Help, or presses its shortcut
- **Then** a help window opens with a list of topics and the first one showing
- **And** choosing it again, from any window, brings the same window forward

### Help needs no network
- **Given** a computer with no network connection
- **When** the reader opens any help topic
- **Then** its text and pictures are shown

### Help looks like a document
- **Given** a help topic and a reading theme
- **When** the topic is shown, or the reading theme changes while it is
- **Then** it is drawn as the preview would draw the same Markdown in that theme

### Links in help work
- **Given** a help topic with links
- **When** the reader follows one to another topic, or to a section
- **Then** the help window goes there, and Back returns to the place the link was followed from
- **And** a web address opens in the browser

### Help shows the outline of its page
- **Given** a help topic with headings
- **When** it is shown
- **Then** its headings are listed as the outline of a document would list them
- **And** choosing a heading goes to it, opening a collapsed section that hides it, and Back returns
- **And** the heading being read is marked as the page scrolls

### Help names the shortcuts in force
- **Given** a topic that mentions a command's shortcut
- **When** the topic is shown
- **Then** it gives the key that command has on this platform and with this reader's keymap
- **And** a command without a shortcut is not given one

### Keyboard Shortcuts keeps a key the menu can show
- **Given** any platform and its shipped keymap
- **When** the reader opens the Help menu
- **Then** Scribobulate Help and Keyboard Shortcuts each show a key, and each key opens its window

### Help and documents do not affect each other
- **Given** the help window and any document open together
- **When** the reader scrolls, selects, follows links, opens collapsed sections or zooms in one
- **Then** the other stays exactly as it was
- **And** the document can still be annotated and edited in full while the help is open

### A read-only preview cannot change its page
- **Given** a read-only preview, such as the help's
- **When** the reader uses the pointer, the keyboard or the context menu on any part of it
- **Then** the page stays as it was, and nothing offers to annotate, edit, tick or paste

### A read-only preview leaves out what it cannot do
- **Given** a read-only preview
- **When** the reader opens its context menu, by pointer or by keyboard
- **Then** it holds only commands that work there, and none is greyed for being unavailable in this kind of preview

### A read-only preview can still be read and copied
- **Given** a read-only preview
- **When** the reader selects text, copies it, follows a link, opens a collapsed section or opens a comment marker
- **Then** each works as it does in a document, and the comment is shown without any means to change it

### Help stays out of the reader's session
- **Given** the help window open beside documents
- **When** the application quits and starts again
- **Then** the documents come back as they were, and help is neither restored nor asked about
- **And** the help window alone never keeps the application running

### Topics can be narrowed by what they say
- **Given** the help window
- **When** the reader types words in the topic filter
- **Then** only the topics that contain them all are listed

### Missing help is said, not hidden
- **Given** an installation whose help pages are missing
- **When** the reader opens help
- **Then** the window says so and offers the pages for this version online

### Help can be used from the keyboard and by assistive technology
- **Given** the help window
- **When** the reader uses only the keyboard, or a screen reader
- **Then** the topics, the outline, the page and its links can be reached and are announced by name
- **And** the platform's usual keys close the window

## Technical details preserved

- The help window must be a plain `gtk::Window`, not an `ApplicationWindow`. The preview's
  status-bar and selection calls find their window by that type
  (`window::tabs::lifecycle::host_window`), and do nothing when it is not one. Session
  saving and quitting select document windows the same way.
- A window outside the `GtkApplication` gets none of the application's shortcuts, so closing
  and going back need their own. `gtkbase::close_by_the_usual_keys` does this on macOS for
  the session manager's window.
- Following a `#section` link within one page already works without a tab.
- Opening a collapsed section in a tab changes the page in place
  (`window::splice_disclosure_in_place`), which needs a tab. The help's host can redraw the
  page with `preview::re_render` and put the reading position back.
- The application's right-click menu is attached by the document window
  (`window::chrome`), not by `preview::render`. A preview without it falls back to GTK's own
  text menu, which offers Cut, Paste and Delete. That one must not appear, from the
  keyboard's menu key either.
- The commands' shortcuts are `win.` actions of a document window. The help window has none
  of them, so they cannot fire there; the text view's own Copy and Select All keys remain.
- A list selection reports itself both when the reader clicks and when the program marks the
  row, sometimes later than the marking (GTK4Rs/AP-112). That is why marking needs both a
  flag held during the call and a record of the heading it last marked; one alone lets a
  scroll turn into a jump.
- Zoom is a style rule tied to one document window's class (`window::zoom`). The help window
  needs a class and rule of its own; it opens at the zoom of the window it was asked from.
- Page text is read from disk, so it goes through `docio`, off the main thread.
- A program run from the source tree finds no installed pages, so a debug build also looks in
  `data/help/`.
