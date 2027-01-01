# Change log

Newest first. Each release lists what a user can see — new, changed, fixed, and
anything platform-specific — and leaves out what a user cannot (refactors, test and
register work). The release notes on GitHub copy the section for that version and add
Known issues, Requirements and the signing disclosure.

## v1.4.0 — 2027-01-02

Keep the windows and documents of one job apart from another's with sessions, and let
Scribobulate tell you when there is a new version. Signing out or shutting down no longer
loses unsaved text. If you run Scribobulate as administrator on Windows, please update: this
release closes a security hole there.

### New

- **Sessions**: a session is a set of windows and documents that you keep and come back to.
  The new **Sessions** menu starts a blank one, opens another beside it, and saves the
  windows you have under a name. If you never use it, nothing changes for you.
- **Sessions ▸ Manage** lists your sessions in a window of its own, shows which are open, and
  opens, closes, adds, renames and deletes them. Deleting a session never touches your
  documents.
- **News of new versions**: on its second start, Scribobulate asks once whether it may look
  for a new version every day. Nothing is sent before you agree, and **Help ▸ Check for
  Updates** looks at any time. Version 1.3.4 cannot do this, so download 1.4.0 by hand.
- **Update and Restart**, on Windows and macOS, downloads and checks the new version, asks
  about unsaved documents, installs it and brings your windows back. If the update fails, you
  keep the version you had. On Linux the notice leads to the download page.
- **Numbered lists count themselves**: add, delete, paste, indent or outdent an item and the
  rest of the list follows, in one undo step. A number you type yourself stays until then.
- **Open an exported file** straight from the notice that says it is finished.

### Changed

- **Remote images** load while you read. The page shows at once, each picture appears when it
  arrives, and the text you are reading stays where it is. A slow server used to freeze the
  window.
- **Pictures in Side by Side**: scrolling the editor past a tall picture moves the preview
  through it instead of jumping over it.
- **Names given with `--instance`** may now hold spaces, hyphens and underscores and start
  with a digit. They need at least three characters: a shorter one, accepted before, is
  refused.
- **A small second program**, `scrib-manager`, runs while Scribobulate is open. It looks after
  sessions and updates, and ends by itself after the last session closes.

### Fixed

- **Signing out, restarting or shutting down** keeps everything you typed, up to the last
  moment, without holding the computer up. It is back, still unsaved, at the next start.
- **Side by Side** stays aligned inside long paragraphs, code blocks and tables, and after a
  reload.
- **Down and Up in the outline** move one heading at each press in Side by Side. Every other
  press used to jump back.
- **Focus Here** shows the place in both panes of Side by Side, near the middle.
- **After a long paste**, the editor scrolls to the end of what you pasted.
- **Find and Replace** work in documents with Windows line endings, and Replace All replaces
  every match it counted. One Undo takes it all back.
- **Selected text in a table** keeps its highlights, notes and link colours while the find bar
  is open, as the text around the table does.
- **Exports to HTML and PDF** keep every comment, where you wrote it, and every word around a
  collapsible section that is badly nested.
- **A collapsible section's title that is never closed, or given twice,** keeps its words in
  the preview, in exports and in copied text.
- **The window that was in front** when you quit is in front again at the next start.
- **A file opened while its window is closing** gets a window of its own instead of closing
  with it.
- **A document you saved while closing** no longer says "Unsaved changes" if its window stays
  open after all.
- **Closing a menu while the app is busy** no longer crashes it.
- **Choosing from View ▸ Toolbar or Edit ▸ Annotate** no longer leaves another menu open.
- **Prompts and notices** are whole and usable in a narrow window, and a long one stays long
  enough to read.
- **Importing from a site with a bad security certificate** says so, instead of saying that
  the site could not be reached.

### Linux and macOS

- **Closing the terminal you started the app from** no longer closes the app with it, which
  lost the last seconds of typing.

### Linux

- **Starting again right after a crash** brings back your windows and unsaved text. It could
  take half a minute and then show an empty window.
- **Windows open where you left them** on X11 with GTK 4.20 or later, not in the top left corner.

### macOS

- **The first click in a right-click menu** always counts. It sometimes closed the menu and
  did nothing.
- **A file opened from Finder** goes to your everyday session, not to whichever session has
  run longest, and its window comes to the front, also when the app was not running.
- **A file opened with `open -n`** while the app runs is no longer lost.
- **After a crash**, macOS no longer holds up the next start by asking whether to reopen
  windows. Scribobulate brings them back itself.

### Windows

- **Security, for anyone who runs Scribobulate as administrator**: another program on your
  account could use such a copy to gain administrator rights. Please update. If you start
  Scribobulate the ordinary way, as nearly everyone does, you are not affected, and nor are
  macOS and Linux. A copy run as administrator may now go without crash recovery and saved
  sessions, where the folder that holds them is open to other programs. It tells you so in
  its window.
- **Starting again right after a crash** brings back your windows and unsaved text. It could
  open an empty window while Windows was still ending the old copy.
- **With several copies open**, they no longer all close at once, without asking about unsaved
  text, when the first one ends.
- **BMP images** are shown.
- **The installer** puts the old version back if it fails or is cancelled. While Scribobulate
  is open, it asks you to close it before installing or uninstalling.

## v1.3.4 — 2026-12-26

A patch release. On macOS, shortcuts pressed in a save or open panel no longer change the
document behind it. Text you discard stays discarded, and a PDF export is no longer lost when
you close another tab.

### Changed

- **Go To Line** shows you the line: a golden glow blooms and fades once around the whole of
  it, as Focus Here does around a selection. It does not play when your desktop asks for no
  animation.

### Fixed

- **Closing other tabs while a PDF is exporting** no longer drops the export without a word.
  Those tabs close at once and the PDF is written.
- **Changes you discarded** could still be saved if you closed the tab while a save was
  checking the file or asking about overwriting it, or while a PDF was exporting. The same
  held when closing a window, where the discarded text could also be offered as recovered at
  the next start.
- **"Discard recovery" on a document whose file was deleted** closes the tab instead of
  showing an error, and the message says that the file was deleted, not that it changed.
- **Clicking or typing just after a zoom or after resizing the window** no longer moves the
  page away from what you were reading.
- **Going to the first heading**, from the outline, a link, Back or Find, shows the whole of
  its coloured band. The space above it also stays when the theme changes while another tab is
  in front.
- **Page Down straight after Ctrl+Home**, or Page Up after Ctrl+End, moves one page from there
  instead of landing somewhere else.
- **Switching tabs quickly in Side by Side** no longer stops the editor and the preview of the
  tab you left from following each other.
- **Clicking the section the outline already marks** goes to it again.
- **Page Down or an arrow key just after resizing or zooming** moves as far as it should, and
  Undo pressed just after switching to Preview shows the change.
- **A scroll made just before switching tabs** reaches the other pane in Side by Side.
- **PDF export**: right-to-left text sits at the right, moving or closing tabs during an export
  no longer cancels it or leaves an empty window, and a failed export says why.
- **A recovered document whose file is gone** shows one notice at a time, and the deletion of an
  empty file is reported too.
- **Very long bold or italic passages** are coloured in the editor, and markup running out of a
  section's title no longer cuts the section short on export.
- **A small document made to exhaust memory**, with thousands of collapsible sections inside
  one another, now opens in a normal amount of it.
- **HTML and PDF export of a document nested more than 64 levels deep** is refused with a
  message. Very deep nesting used to close the app.
- **Documents made to freeze the app**: a task holding thousands of collapsible sections opens
  sooner, and a very long code block that begins with right-to-left text exports in pieces of a
  safe size, as does a paragraph of many thousands of lines.

### macOS

- **After closing Go to Folder or the "Replace?" question** in a save or open panel, the panel
  takes typing again.
- **Launching while another copy is frozen or out of reach** leaves that copy's saved session
  alone, and no longer waits without end.
- **Shortcuts in a save, open or export panel** act on the name you are typing. Cmd+Z there
  used to undo the last edit in your document, and Cmd+X and Cmd+V did nothing.
- **The first reload after scrolling with a trackpad** no longer moves the page by half a point.

### Windows

- **Text you discard after a crash** is no longer kept, and so not offered again at the next
  start, when its file was deleted and it was the window's only tab.

## v1.3.3 — 2026-12-25

A patch release, and an important one: closing an unsaved tab with its × while another tab was
in front, and choosing Save, lost that tab's changes. Every earlier version does this, so
please update. The page also stays where you are reading while documents reload, and long
paragraphs export to PDF whole.

### Fixed

- **Closing an unsaved tab and choosing Save** saves that tab. If another tab was in front,
  that one was saved instead and your changes were lost.
- **Reload could discard another tab's unsaved changes** when a file opened from outside came
  to the front while the app was asking. Reload, Insert Link, Image and Table and Go To Line
  now act on the document you started them from.
- **Text typed while a window or tab is being saved and closed** is asked about instead of
  lost, and Save All no longer writes changes you discarded while it was running.
- **After a crash before any session was saved**, your recovered document no longer comes back
  beside an empty Untitled tab.
- **Choosing Discard for one document and then Cancel** no longer leaves that document without
  crash recovery, and "Discard recovery" works for a document that was never saved.
- **Insert Link, Image and Table** go where you started them, even if the file changed on disk
  meanwhile. They could overwrite other text.
- **The questions about unsaved changes and before a reload** name the document.
- **After a Save As that failed**, a document still belongs to its own file, and a tab moved
  to another window while it is being saved or renamed shows the right name and state there.
- **A document that opens slowly** no longer takes the unsafe-images setting of another tab.
- **Quitting a second time while the app is still asking** no longer loses windows from the
  next start, and an untitled document you save while quitting comes back with its file.
- **Clicking a slow link twice** opens its document once.
- **Opening a file while the app asks about unsaved changes as you quit** no longer stops that
  copy from remembering its windows. The file stays open.
- **A document that reloads** stays exactly where you were reading, in every view, without
  another part of it showing for a moment. That includes several quick changes in a row.
- **A short document in Preview** could show only its last line, the rest blank, after it
  reloaded.
- **After jumping to a heading, link or search match near the end of a document in Preview**,
  the page no longer creeps down each time another program adds text to the file.
- **Scrolling, paging or using the arrow keys while a document reloads**, or just after,
  takes you exactly as far as it should. It used to be undone, or to lose your place in a long
  document, and the cursor could jump to its end, so that what you typed next went in there.
- **Zooming, changing the theme, resizing the window, dragging the divider or toggling the
  sidebar** keeps you on the text you were reading, near the end of a document too.
- **Typing in Side by Side** no longer makes the preview flash another section each time you
  pause, or leaves it at the end of the document, and scrolling the preview straight after
  typing no longer throws it elsewhere.
- **Typing straight after resizing the window or changing the view** brings the cursor into
  view at once. After leaving Preview, typing and Page Down go on from what is on screen.
- **Changing the view mode** no longer shifts the editor's text by part of a line, and a
  scroll made straight afterwards in a very long document is no longer undone.
- **Collapsible sections you opened or closed** stay that way when the document reloads and
  when you tick a box in the preview.
- **A collapsible section written in a task** shows its title and folds, in the preview and in
  exports.
- **A collapsible section's arrow, and the bullet or number beside it,** are level with its
  title.
- **Bullets, numbers and task boxes** are level with their text in every script. Beside
  Korean, Japanese, Urdu, Burmese or Tibetan they stood a few pixels too high.
- **Going from Preview to Edit or Side by Side** no longer moves a cursor near the bottom of
  the screen to the top with some fonts and languages.
- **The first Page Down after Ctrl+Home**, and the first Page Up after Ctrl+End, move the page
  and not only the cursor.
- **At the very top of a document**, changing the theme, the zoom or the view no longer moves
  the page down a little and cuts off the top of the first heading.
- **The end of a document just opened in Preview** no longer sometimes has extra empty space
  below it.
- **Exporting a very long paragraph to PDF** keeps all of its text. A paragraph, table cell or
  code line of several hundred thousand characters lost everything after its first words,
  with no warning.
- **Exporting a very long code block or paragraph to PDF** no longer freezes the window for
  many seconds.
- **Exported pages and PDFs** line up a list item's later lines and paragraphs with its text,
  and stand ticked and empty boxes level in Candy.
- **An exported HTML page** has a gap between the text and the list markers of the Terminal,
  Pixel Quest and Candy themes.
- **A ticked task's box in a PDF** is a plain ☑ in the colour of the text, the same size as the
  empty box, and is copied with its task. It was a small colour picture that copying lost.
- **Copying part of a task list** keeps every checkbox.
- **Names with underscores**, such as `my_long_name`, are no longer shown as emphasis in the
  editor, and a very long line of them opens in seconds instead of minutes.
- **A frozen copy** keeps its windows and unsaved work when another copy has to stand in for
  it.
- **A copy started with `--new-instance`** no longer replaces the windows and documents that
  your everyday copy brings back, whichever starts or closes first, and unsaved text in
  either survives a crash. While such a copy runs, opening a file the usual way also brings
  back your saved windows.

### Linux

- **Titles and other text** no longer break in the middle of a word that would fit on the next
  line, in any theme and at any zoom (GTK older than 4.7).

### macOS

- **Quit** ends the application at once; it could stay running with no window. Opening it
  again, or opening a file, straight after quitting now works.
- **Exporting a PDF** no longer logs a false error.

### Windows

- **Korean and Thai text in the editor** no longer shows as boxes.

### Linux and macOS

- **A file opened while the running copy is frozen** opens in a copy of its own after about
  25 seconds, instead of being lost or waiting.

## v1.3.2 — 2026-12-24

A patch release: switching tabs always puts the keyboard in the document, and a rare crash
on opening a window is fixed.

### Fixed

- **Switching tabs puts the keyboard in the document you switch to**, so Page Down and the
  arrow keys work without a click. It used to stay in the find field or the sidebar if that
  is where you were, and a tab shown for the first time could get no keyboard at all. In a
  split, it goes to the pane you last worked in.
- **Changing the view mode, or hiding the outline or the annotations list,** does the same.
  Going back to Preview by shortcut or toolbar button left Page Down widening the sidebar,
  or doing nothing.
- **A window that has just opened** has the keyboard in its document, so Page Down works
  before the first click. Reloading in a split leaves it in the pane you were working in.
- **Reloading a document in Edit or in a split** keeps your place and caret instead of going to
  the top. After a document reloads on its own, Page Down keeps working without a click.
- **Opening a window** could, very rarely, crash the app when GTK was discarding an unused
  icon at the same moment.
- **A closed collapsible section inside a quote or a list** shows a preview of its hidden
  text, and Find finds matches in it.
- **Find goes to a match inside a closed section every time.** It opened the section and
  counted the match, but the page could stay at the top of the document.
- **Find counts a closed section as it would when open:** text on the same line as the
  section's tags and the titles of sections inside it are included, an image's hidden
  description is not.
- **The preview of a closed section** no longer ends in what looks like four dots.
- **A numbered list starts at the number the document gives it** in the preview, instead of
  always at 1, and one written `1)` keeps its bracket.
- **Lists and quotes inside each other.** Bullets, numbers and checkboxes in a quote inside a
  quote stand beside their own text, and a quote inside a list item has its bar beside the
  quoted text instead of at the page's left edge, in a PDF too.
- **A list item that begins with** a quote, code block, heading, table, picture or another
  list has its bullet or number on the same line instead of alone on the line above. In a
  PDF, a heading or picture that begins an item is now shown as one.
- **A bullet or number beside a heading's or section's coloured band** takes the colour of the
  band's text, so it can be read in Pixel Quest.
- **An exported HTML page** shows a task's text beside its box when the task has subtasks,
  keeps long list numbers clear of a quote's bar and of the page's edge, and shows no bullet
  beside a task's box in a theme with its own bullets.
- **Changing the theme**, or switching the desktop between light and dark, no longer clears
  the highlighted section in the Outline, nor sends documents in other tabs back to the top.
- **The Outline** no longer shows a second highlighted section after a file is reloaded.

### macOS

- **A file opened by another program or a script** while Scribobulate is in front appears at
  once. It could take up to 15 seconds.

### Linux

- The `.rpm` carries Scribobulate's own licence text beside the third-party notices.

### Windows

- **A file opened from Explorer** while Scribobulate is running brings its window to the
  front, also when it was minimized. It used to stay behind Explorer.
- **Starting the app about three seconds after closing it** no longer makes the next file you
  open start a second copy.
- **A file opened while the running copy is frozen** opens in a copy of its own after about
  25 seconds, instead of being lost.

### macOS and Windows

- The installers carry the version of the Creative Commons licence that the Adwaita icons'
  own notice names, Attribution-ShareAlike 3.0 United States.

## v1.3.1 — 2026-12-22

A patch release: a crash fixed on Linux, find matches you can read in every theme, and
collapsible sections that copy, export and show what sits beside them correctly.

### Fixed

- **Linux:** pressing the mouse on a tooltip just as it was closing, then dragging, could
  crash the app. The press now goes to the page beneath the tooltip.
- **Find's matches are readable in every theme.** Text on a match takes a colour that reads
  on it; in the System theme on a dark desktop it was hard to make out. Candy, Terminal,
  Pixel Quest and Bedtime have new match colours, so a match no longer fades into a
  heading, a table's header, a collapsible section's summary line or a selection.
- **Find's matches on marked and annotated text** stand out in Synthwave and Bedtime, whose
  match colours are stronger.
- **Find's matches inside a selection** look the same in a table as in the text around it.
- **Find and collapsible sections.** Next no longer passes over a match in a closed
  section's summary line, Previous no longer passes over all but the first match inside
  one, and opening a section to reach a match keeps your selection.
- **Search in selection** goes unavailable when you untick it with nothing selected. It
  used to stay available, and ticking it again then searched, and replaced in, the whole
  document.
- **Links in Pixel Quest's** headings, quotes and table headers are readable, and in what
  you export.
- **Collapsible sections with no blank line between them** each copy as themselves. Copying
  the second of two closed ones gave nothing.
- **An image or link target right beside a closed section** now shows, and can be linked to.
  It used to vanish until the section was opened. One inside a closed section stays
  hidden, and an image there is no longer fetched from the web until you open it.
- **Exporting a section that holds an image** keeps it a section, with what is outside it
  left outside.
- **Escape closes the Annotate pop-up** over a selection in Preview, as it does in the
  editor.
- **Switching from Preview to Split** for the first time could take both sides to the top
  of the document. It now keeps your place.
- **The find bar** is a row shorter in a medium-width window.
- **The word count of a selection** in Preview includes the words of a table inside it.
- **A closed section in a list** no longer leaves an empty line after it.
- **Opening or closing a section** keeps the line you clicked where it was in the cases
  that still redraw the page.
- **Opening or closing the last section of a document**, or one followed by another list
  item, no longer redraws the whole page.

## v1.3.0 — 2026-12-22

A feature release: spell checking in the editor, and a Find that shows you where the
match is and leaves your selection alone. Shortcuts are given in their Linux and
Windows form; on macOS, Ctrl becomes Cmd.

### New

- **Spell checking** (Edit ▸ Spell Checker), off until you turn it on. Misspelled prose
  is underlined in the editor, never code, addresses or markup. Right-click an
  underlined word for up to five corrections, each undone in one step, or to ignore the
  word everywhere or in this instance only. Nothing you write leaves your machine.
- **Spelling dictionaries.** American, Australian, British and Canadian English are
  included, and the language follows your system's until you pick one. For any other
  language, add its Hunspell dictionary (`man 5 scribobulate`, or the README's Tips).
- **Show me** in the find bar scrolls back to the current match and flashes it, in the
  editor, the preview and table cells.

### Changed

- **Find leaves your selection alone.** The current match has a highlight of its own in
  the reading theme's colour, so searching, stepping and replacing no longer select text
  or move the caret, and *Search in selection* stays available while you have a
  selection. The match count follows the current match as you edit around it.
- **Bedtime's search matches are brighter**, so they stand out inside a selection too.

### Fixed

- **Typing in documents of several megabytes** no longer slows down with the size of
  the document.
- **A click right after a menu closes** is no longer lost.
- **Closing Find in the preview** returns the keyboard to the page, not to the toolbar's
  New button, where Enter would press it.
- **Back after a scrollbar drag** returns to where the drag left you. It could go to the
  place before the drag.
- **Search in selection** unticks itself when Find is reopened in another view. It used to
  stay ticked while the whole document was searched.
- **Selected text in a table cell** now looks selected over inline code, highlights and
  annotations, as it does in body text, and so does a table's header row.
- **Find's matches in table cells** look as they do in body text in every theme. In some
  themes every one looked like the current match, or the current one was hard to read.
- **Enter right after typing a search term** steps to the new term's match. It used to be
  lost.
- **Linux:** the app could crash when another program took the clipboard and then had
  nothing to offer.
- **The sidebar split you chose is kept** when a window is restored too short to show it.
- **Linux and Windows:** after a command chosen from the menu bar, the keyboard goes back
  to where it was. Typing used to go nowhere until the editor was clicked.

## v1.2.0 — 2026-12-18

A feature release: the clipboard carries formatting both ways, and a web page, an HTML
file or a Markdown file at a web address opens as a new document. Shortcuts are given
in their Linux and Windows form; on macOS, Ctrl becomes Cmd.

### New

- **Copy with formatting.** A copy also offers the text as formatted content, so
  tables, lists, links and emphasis arrive formatted in word processors, spreadsheets
  and mail. Task items copy as ☐ and ☑, and a line break inside a table cell stays in
  that cell in a spreadsheet.
- **Paste formatted content as Markdown.** Pasting from a web page, word processor or
  spreadsheet inserts the equivalent Markdown as one undo step. What is pasted fits
  where it lands: inside a table row, a heading or code it stays plain enough not to
  break them, and code is never turned into live formatting. Plain text, code and
  Scribobulate's own copies paste as before. Nothing is fetched while pasting.
- **Import ▸ HTML…** (File menu) opens an HTML file as a new, unsaved Markdown
  document; Save asks where to put it, so the HTML file is never overwritten.
- **Import ▸ From URL…** opens a web page or a Markdown file from its address as a new,
  unsaved document. Its links and pictures keep pointing where they did. Only that
  address is contacted; pictures follow your usual setting for remote images.

### Changed

- **Line breaks written as `<br>`** show as line breaks in the preview, the exports,
  find and the outline, including inside table cells; in a heading it reads as a space.
- **A backslash before `~`, `^` or `=`** keeps that character as written in the
  preview and the exports.

### Fixed

- **Long paragraphs appear at once.** A paragraph of many thousands of lines with no
  blank line between them used to freeze the window for minutes (40 000 lines: about
  five minutes); it now opens in a few seconds.
- **Very long paragraphs wrap.** A paragraph of several hundred thousand characters used
  to be drawn as one overprinted line with the rest of the preview blank; it now wraps
  like any other.
- **The reading position holds inside a long paragraph.** Reloading, zooming, changing
  the theme or resizing the window while reading deep inside a paragraph that fills many
  screens used to jump back to the paragraph's start; it now keeps the same text at the
  top.
- **Linux:** a menu that closed while it was still opening, or whose window was closed
  beneath it, could leave every window unable to take a click until the app was
  restarted.

## v1.1.1 — 2026-12-09

A patch release: fixes from v1.1.0's release testing, around menus, pop-ups,
annotations and the toolbar. Shortcuts are given in their Linux and Windows form; on
macOS, Ctrl becomes Cmd.

### Fixed

- **Menus leave you where you were.** Closing the document's right-click menu returns
  the keyboard to the pane or table cell it was opened on, and keeps a partial
  selection — a table cell's included — as it was.
- **Pop-ups stay out from under menus.** The Annotate pop-up, the editor's formatting
  pop-up and a comment card being written are no longer drawn beneath an open
  right-click or menu-bar menu, and come back unchanged when it closes.
- **Annotations inside formatting.** A comment or suggested edit on text lying wholly
  inside bold, italic or link text stays inside it; only a construct the selection runs
  out of is taken whole. An addition no longer lands after the closing marks, and a
  replacement or deletion no longer takes text you did not select.
- **Tidier annotation cards.** A short annotation's card ends at its buttons with no
  blank band or empty note line; a suggestion's card fits its text; Replace opens with
  the text selected, so typing replaces it; a refused save's message wraps within the
  card.
- **One click after saving a card.** After you save an edit in an annotation card, the
  first click on the card's buttons works even when the mouse has not moved; it used to
  reach the document behind the card, most often on Windows.
- **Clicking a highlighted claim** in the preview no longer opens its card; the margin
  marker does, so the text stays ordinary text to click and select.
- **Double-click in a table cell** selects the one word, not the word and its neighbour.
- **Theme button** shows the active theme's name alone; the menus keep each theme's
  symbol.
- **Zoom buttons** draw as line-art magnifiers that no desktop icon theme can replace
  with filled squares.
- **Keymap notices** appear in the window in front, and the log writes keys and commands
  the way your keymap file and menus do.

### macOS

- The Keyboard Shortcuts window, tooltips and right-click menu hints write modifiers as
  the menu bar does, ⌃ ⌥ ⇧ ⌘ in that order.

## v1.1.0 — 2026-12-04

A feature release: suggested edits and follow-ups join comments, shortcuts move into
keymap files you can override, and a handful of fixes. Shortcuts are given in their
Linux and Windows form; on macOS, Ctrl becomes Cmd.

### New

- **Suggested edits.** Select text and choose Add, Replace or Delete (Edit ▸ Annotate,
  the right-click menu's Annotate submenu, the selection pop-up, or Ctrl+Shift+A, R
  and D) to propose a change instead of making it. The suggestion is written into the
  Markdown as CriticMarkup, shown on the page as the change it proposes (added text in
  the theme's addition colours, removed text struck through), and listed in the
  annotations sidebar. Its card quotes what it replaces and with what, lets you edit
  the suggested text and its note, and offers **Accept edit** and **Reject**, each one
  undoable step. Text that would end the suggestion early (`~~}` or `++}`) is
  refused with a note rather than altered. Copying from the page gives the text as it would read once the edits
  are accepted, and PDF and HTML export draw the same colours. Every built-in theme has
  its own suggestion colours.
- **Follow-ups.** A comment's card offers **Add Follow-up**, which writes your reply
  straight after it and lists it beneath the comment when the card returns. A comment
  saved with Edit keeps its card open, so the follow-up button is there at once.
- **Annotate toolbar section.** Comment, Add, Replace and Delete, with icons of their
  own, in a toolbar section you turn on from View ▸ Toolbar. It is off by default.
- **Focus Here** (Ctrl+J, the Edit menu, the toolbar, or either pane's right-click
  menu) carries a selection to the same text in the other pane, switching a
  single-pane view first, and marks where it landed with a brief glow that the
  desktop's reduced-motion setting turns off.
- **Your own shortcuts.** Every keyboard shortcut now comes from a keymap file that
  follows its platform's conventions, and you can rebind or remove any of them in your
  own `keymap.toml`, written the way shortcuts are spoken (`Ctrl+Shift+F`). Menus,
  tooltips and the Keyboard Shortcuts window follow your choices; a mistake costs only
  that line and is reported once. Keyboard Shortcuts shows every key a command has and
  where your keymap lives.
- **The document's path in the status bar.** When nothing else is being reported, the
  status bar names the active file by its path (home as `~`, a long path shortened in
  the middle; the `status_path_max` setting picks the length). Click it to copy the
  full path.
- **Full Screen** in the View menu, with a check mark that follows the window however
  it entered or left full screen (F11; Ctrl+Cmd+F on macOS).
- **Find Next and Find Previous** are menu commands with shortcuts of their own (F3 and
  Shift+F3).

### Changed

- **Shortcuts follow platform conventions.** Among the moves: New Document is Ctrl+N
  and New Window Ctrl+Shift+N; Move Tab to New Window is Ctrl+Shift+M; headings are
  Ctrl+1 to Ctrl+6; Insert Link is Ctrl+K and Highlight Ctrl+Shift+H; Comment is Ctrl+/
  and walking the annotations is F7 and Shift+F7; the view modes are Ctrl+E (Edit),
  Ctrl+* (Preview) and Ctrl+\ (Side by Side). Help ▸ Keyboard Shortcuts lists them all.
- **Annotate is a submenu.** Edit ▸ Annotate and the right-click menu's Annotate hold
  Comment, Add, Replace and Delete; the toolbar's Comment button moves from the Format
  section into the new Annotate section.
- **Find starts from your selection.** Text selected within one line, in either pane or
  a table cell, becomes the search term when Find or Find & Replace opens.
- **Find is part of Back and Forward.** Each jump to a search match is recorded, so Back
  returns to the previous match and, from the first, to where you were reading.
- **File dialogs remember their folder.** Open, Save As and Export start in the folder
  you last picked a file from, across restarts, rather than the active document's.
- **A wider first window.** A new window opens wide enough for the default toolbar to
  sit on one row.

### Fixed

- **Lists.** Enter in the middle of a list item no longer stacks a second marker on one
  typed after the caret, and numbered tasks continue as numbered tasks. Bulleted,
  Numbered and Task List treat a numbered task or a stacked run of markers as one
  marker, replacing it whole, and Task List on a numbered list keeps the numbering.
- **Annotations.** Two comments written one after another undo one at a time. A comment
  that keeps no text, written in a table cell, has its margin marker on the cell's row
  instead of above the table.
- **Status bar.** Pasting over a select-all no longer leaves the old selection's count
  standing.
- **Memory.** A closed tab no longer keeps its document and undo history in memory.
- **Horizontal Bar** over a selection keeps the selected text and puts the rule on its own
  line below it.
- **Find** no longer opens the Annotate pop-up over the match it selects on the page.
- **Outline filter.** Escape returns the keyboard to the document you were in.
- **Task List** is drawn as a plain icon; on Linux it showed as a coloured emoji.
- **Shortcuts.** A shortcut whose command isn't available no longer falls through to the
  text box's own meaning: Ctrl+/ with nothing selected no longer selects the whole
  document, and Alt+Left no longer swaps words.
- **Replace All** with nothing to replace no longer closes the app.
- **Go To Line** is unavailable while the find bar has the keyboard, as it is everywhere
  else outside the editor.

### Platform-specific

- **Windows.** Its own keymap: Ctrl+Y redoes beside Ctrl+Shift+Z, and Ctrl+F4 closes a
  tab beside Ctrl+W.
- **Windows.** A window restored in full screen can leave it, and leaves to its own
  size rather than the size of the screen.
- **macOS.** Every window saved in full screen comes back in full screen. In full
  screen, a toolbar click lands on the first try and the window buttons work.
- **macOS.** A new window is no longer merged into another as a native tab, which left
  its toolbar ignoring clicks.
- **macOS.** Cmd+M minimizes the front window, and Cmd+Shift+] and Cmd+Shift+[ switch
  tabs. The view-mode shortcuts no longer use Option chords, which typed a character
  into the editor instead of switching.

## v1.0.1 — 2026-11-26

A patch release: fixes to behaviour 1.0.0 already had, and nothing new.

### Changed

- New windows and tabs open on a warmer welcome page.

### Fixed

- **Annotations.** A comment card whose text you have changed stays open until you
  cancel or save it; clicking elsewhere, moving focus or selecting other text no longer
  throws the draft away. An open card stays open, following its text, while the view
  scrolls, and steps out of sight while its text is off screen. A comment's margin
  marker stays on the pane's edge, and still opens, when the preview is scrolled
  sideways.
- **Export.** Inline code inside an annotated claim is highlighted with the rest of the
  claim, a claim's comment follows the whole claim, and a comment with no claim is kept
  as a margin note instead of being dropped.
- **File patterns on the command line.** A pattern such as `*.md` that no shell expanded
  opens every file it matches, and one that matches nothing says so in the window,
  instead of opening a new document under that literal name.
- **Command-line help.** `scribobulate --help` lists the files and switches the app
  takes, instead of the toolkit's generic help, which named none of them.
- **Editor highlighting.** A link is highlighted as exactly itself, no longer from the
  first bracket earlier on its line (a task checkbox, say).
- **Navigation.** Ctrl+End in the preview reaches the true end of a document that is
  still rendering, and a click during its travel no longer snaps back to the top.
- **Window state.** The sidebar split you set survives shrinking the window until a
  section hits its minimum, and comes back when the window grows again. A recovered tab
  that is not in front shows its unsaved dot at once.
- **Menus.** The Change Case row is greyed with its items, in the Edit menu and the
  document context menu, when they are unavailable.

### Platform-specific

- **Linux (GTK below 4.7, e.g. Ubuntu 22.04).** Preview prose breaks at the spaces
  between words again, rather than mid-word; only a paragraph holding a run too long to
  fit wraps by character.
- **Windows.** `--help` and `--version` print into the terminal they were typed in;
  before, the prompt came back with nothing printed. Redirected output is unchanged.
- **Windows.** Which filenames count as devices (`nul.md`, `con.md`) is asked of
  Windows, so a Windows release that treats them as ordinary files opens them.
- **macOS.** Opening and closing windows no longer keeps each closed window's menu tree
  in memory.
- **Releases.** All four installers are attached to the GitHub release, with a
  `SHA256SUMS.txt` beside them.

## v1.0.0 — 2026-11-14

The first release. There is no previous version to diff against, so this entry is the
product as it stands.

### New

- **Annotate in the file.** Select text in the preview or the editor and press
  Ctrl+Alt+M (or use Edit ▸ Annotate, the toolbar, or the context menu) to attach a
  comment. Comments are saved *in* the Markdown as CriticMarkup
  (`{==claim==}{>>comment<<}`), so they travel with the file and any other tool —
  including an AI agent — can read them. The annotations sidebar lists them; the
  Shift+F8 filter finds one by text.
- **Full-fidelity Markdown preview** — tables, syntax-highlighted code, task lists,
  images (including animated and SVG), front matter, collapsible sections, and the
  CriticMarkup annotation marks above.
- **Edit with a live preview.** Side-by-side or single pane, the preview follows the
  caret, and the outline sidebar jumps to a heading in either. Block commands (headings,
  quotes, lists, task lists, code blocks) keep the document's own line endings.
- **Live reload.** When anything rewrites an open file — an agent, a sync client,
  another editor — the preview updates in place. A change that lands under unsaved
  edits asks whether to reload or keep your work; a clean change reloads with a brief
  notice.
- **Your edits stay yours.** Unsaved edits are snapshotted as you type and offered back
  on the next launch if the application dies — one tab per snapshot, even when the same
  file was open twice.
- **Export** what you are reading as HTML or PDF, with annotations rendered as
  highlighted claims and margin comments; a PDF table row taller than a page continues
  onto the next page.
- **Find and replace** across the document, with match highlighting in the preview;
  Back/Forward history across tabs and heading jumps.
- **Themes** — seven reading themes built in (System, Sepia, Bedtime, Pixel Quest and
  more), plus your own in a small TOML file; the theme travels into the HTML you export.
  Zoom the preview from 50% to 300% with Ctrl+wheel; it is remembered across sessions.
- **Tabs and windows that stay out of the way** — a single instance, many windows,
  session restore of every window's tabs, split and divider positions.
- **Light on your machine** — rendering on the CPU, 0 MiB of GPU memory and about
  80 MiB of RAM for a typical document.
- **Safe by default** — links and images stay inside the document's folder unless you
  opt in per tab; remote images are off until you enable them; files that are not text
  (invalid UTF-8, or containing a NUL byte) are refused rather than opened as an empty,
  saveable document.
- **Familiar desktop app** — native menus, toolbar, keyboard shortcuts, in-app help
  (F1), and `.deb`, `.rpm`, `.dmg` and Windows installer packages with file-type
  registration.

### Platform-specific

- **Linux** — on X11 the window remembers its desktop, activity, monitor and position
  across sessions; `.deb` and `.rpm` packages register the Markdown file type.
- **macOS** — one native menubar follows the active window; dialogs over a full-screen
  window stay on its Space; a second launch forwards its arguments to the running app.
- **Windows** — an installer with file-type registration (`.md` ▸ Scribobulate) and a
  desktop shortcut.
