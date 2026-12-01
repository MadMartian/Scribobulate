# Plan: Keymap files

## Problem

Every keyboard shortcut is compiled into the binary, so a reader cannot change one, and a
platform's conventions can only be expressed as code.

- **No customisation.** A reader who wants Ctrl+Shift+F for Find & Replace, or who
  collides with a desktop-wide shortcut, has no recourse short of rebuilding.
- **One spelling, rewritten for macOS by code.** Shortcuts are declared once, in Linux
  spelling, and `accel.rs` rewrites them for macOS: it swaps `<Primary>` and `<Meta>`,
  then overrides six keystrokes the platform owns (`MAC_RESERVED`: Cmd+H, Cmd+Option+H,
  Option+Left/Right, Cmd+[ and Cmd+]). Each Mac convention is an exception carved out of
  the Linux table, and the reason each exists lives only in a comment.
- **Windows has no voice of its own.** `accel::Platform` has two values, `Mac` and
  `Other`, so Windows gets Linux's shortcuts verbatim. The conventions Windows readers
  expect (Ctrl+Y redo, F3 find next, and others) cannot be offered without another
  layer of exceptions.
- **Option shortcuts on macOS do not work.** The View-mode shortcuts are Alt+Shift+V /
  Alt+Shift+E, and on a Mac Option composes a character before GTK looks for a shortcut:
  Option+Shift+E types "´" into the editor. The mechanism is traced in GTK's source
  (Technical details below); the `mac` seat saw it through automation on 2026-11-30.

### Where shortcuts live today

| What | Where |
|---|---|
| Declared shortcut per command | `accel` / `accels` on `FILE_CMDS`, `EDIT_CMDS`, `VIEW_CMDS`, `FORMAT_CMDS`, `INLINE_ACCEL_CMDS` (`src/app/commands.rs`), and `HEADING_ACCELS` (`src/app/setup.rs`): about 70 bindings |
| Platform rewrite | `src/accel.rs` (`map`, `for_host`, `MAC_RESERVED`) |
| Binding | `setup::register_accelerators` → `set_accels_for_action` |
| Shown | menu hints (read back from the registration), toolbar tooltips (`tooltip_with_accel`), context-menu hints (`accel_hint`), the Keyboard Shortcuts window (`app/shortcuts.rs`) |
| Guards | `accel::tests::bindings_are_unique_on_every_platform`, `shortcuts::every_inline_accel_cmd_is_displayed`, the menubar hint test; CAM's Command CAM accelerator row |
| Outside the action system | key controllers in the find bar, sidebar filter, edit bar (list indent, newline, dialogs), comment entry, annotation card, reload prompt, context menus, `macwordnav` |

The single-source-of-truth rule this plan keeps is POLICY's: one declaration per
binding, and every surface that binds or shows it reads that declaration.

## Possible approaches

### ✅ 1. Per-platform base keymap files, plus one user overlay

Three shipped files, `data/keymaps/linux.toml`, `windows.toml` and `macos.toml`, compiled
into the gresource bundle. Each binds every command in that platform's own terms:
`macos.toml` says `Cmd+S` for Save and binds Find & Replace to `Cmd+Option+F` outright,
with no swap and no exceptions table. The build selects the file with `cfg(target_os)`.
That is the "autodetect": a binary only ever runs on the OS it was built for.

A reader's `keymap.toml` in the user config directory (`config::user_config_dir()`,
which already resolves to `~/.config/scribobulate/` or `%APPDATA%\scribobulate\` and
must be used instead of GLib's, as the themes file does) is merged over the base **per
command**:
- a command it names takes the user's one or two shortcuts in place of the base's;
- an empty entry unbinds the command;
- a command it does not name keeps the base binding.

The descriptors in `commands.rs` lose their `accel` field. They keep the command's
identity (its action name and target), its label and its icon. The resolved keymap
becomes the one table that `register_accelerators`, `accel_hint`, `tooltip_with_accel`
and `shortcuts::interface_xml` read.

**Pros**: each platform's conventions are data in one place and can be reviewed side by
side. `accel.rs`'s swap and `MAC_RESERVED` retire. Windows gets its own conventions.
User customisation is a small merge over a structure that already exists.
**Cons**: about 70 bindings are written three times, so a new command needs three lines,
and a guard (below) has to stop the files drifting apart. Every display surface has to
move from reading a `&'static str` to reading the resolved table.

### ❌ 2. One base file with per-platform override sections

One `keymap.toml` with a `[bindings]` table and `[macos]` / `[windows]` sections that
override individual commands.

**Pros**: a binding shared by every platform is written once.
**Cons**: it is the current design, the Linux table plus exceptions, moved into a data
file. A reader cannot see a platform's whole keymap in one place, and that is what both
reviewing a platform's conventions and writing a user override need.

### ❌ 3. User overlay only, keep the compiled defaults and `accel.rs`

Add only the user `keymap.toml` merge.

Rejected: it delivers customisation but neither of the platform goals, and it leaves
macOS's conventions as code.

### ❌ 4. GTK's own mechanisms (`GtkShortcutController` from a `.ui` file, or GSettings)

Rejected: GSettings needs a compiled schema installed per platform (a packaging burden on
Windows and macOS for one table). A `GtkShortcutController` bypasses
`set_accels_for_action`, which is where the menu hints come from (`menubar.rs`), so the
menus would stop showing the shortcuts.

## Recommendation

> **Expect to revise this plan.** Keyboard layouts differ by country and by platform, and
> many shortcut claims here can only be settled by testing on real layouts, not on
> paper. When testing an iteration turns up a new obstacle or constraint, changing course
> is expected: update this plan with the new decision and its reason, then continue.
> Sticking to a choice that testing has disproved is the mistake, not the pivot.

**Approach 1.** It is the only option that meets all three goals: customisation, each
platform's own conventions, and a keymap a person can read whole. The three-file
duplication is the price, and it is paid with a guard rather than with structure.

Shape of the work, in order:
1. **Keymap model** (a pure module, unit-tested with no display): parse a keymap file,
   merge a user file over a base, validate, and resolve each command to its keystrokes.
   Files are written in readable spelling (`Ctrl+Shift+S`, `Cmd+S`; see "Decisions"
   below), translated to GTK's accelerator syntax here and nowhere else. The key name
   after the last `+` is checked with `gtk::accelerator_parse`, so no second key-name
   list exists.
2. **Linux base file**, generated once from today's descriptors so that nothing changes
   on Linux. A test asserts the file equals today's table, then the descriptors drop
   `accel`.
3. **macOS base file**, generated from `accel::map(…, Mac)`. It reproduces today's Mac
   bindings exactly, then `accel.rs`'s swap and `MAC_RESERVED` are deleted. The
   exceptions' reasons move into comments beside those lines in `macos.toml`.
4. **Windows base file**, and then the convention changes on all three, from the
   canonical table below. Each platform's changes are their own reviewed change.
5. **Surfaces**: the binding, menu hints, toolbar tooltips, context-menu hints and the
   shortcuts window read the resolved keymap.
6. **User overlay**: load, merge, report problems.
7. **Docs**: SCHEMA (file format and search path), TECH (module map), CAM (the Command
   CAM accelerator row now names the keymap), POLICY (the single-source-of-truth rule
   now names the keymap files), and `tests/MANUAL-TEST.md` (a check per platform that each
   shipped shortcut fires, the owner of the shortcut-rule claims).

8. **QA review, after it lands and before it merges to `master`.** The work moves
   per-platform exceptions, branching and platform-specific code out of the Rust and
   into one abstraction that depends on external keymap files, so the refactor gets a
   full QA round (operator decision, 2026-11-30). The QA agent reviews the keymap model,
   the loader's handling of an untrusted file, and every surface that now reads the
   resolved keymap.

Steps 1–3 and 5 change no behaviour, and the guards prove it. Steps 4 and 6 are the
features.

### Guards that keep three files honest

- **Same commands everywhere.** Each base file binds exactly the set of commands that
  have a shortcut. A command may be left unbound on one platform only if that line says
  so explicitly (for example `"win.foo" = []  # reserved by the OS`).
- **Every command name exists**: no file names an action that is not registered.
- **No collisions**: within each resolved keymap no two commands share a keystroke. This
  is `bindings_are_unique_on_every_platform`, now run over the files.
- **Every surface agrees**: the existing hint, tooltip and shortcuts-window tests read
  the resolved keymap.

### Decisions

- **What a keymap covers.** Every command bound through `set_accels_for_action`, the
  ~70 above. Keys that belong to a widget's own behaviour stay in code: Escape to
  dismiss, Enter to confirm, Tab/Shift+Tab list indent, arrow navigation, menu access
  keys (mnemonics) and GtkSourceView's built-in editing keys. Rebinding Escape is how a
  reader gets stuck.
- **Spelling.** Every keymap file, shipped or the reader's, is written the way people
  write shortcuts: `Ctrl+Shift+S`, `Cmd+S`, `Alt+Left`, `F2`. Modifier names: `Ctrl`,
  `Shift`, `Alt` (`Option` accepted as a synonym), `Cmd`, `Super`. The model translates
  to GTK's syntax: `Cmd` to `<Meta>` on macOS; elsewhere `Cmd` and `Super` both mean the
  Super/Windows key (`<Super>`).
- **A reader's binding that collides** with another command wins; the other command
  loses that keystroke. The conflict is reported once, in the log and as a status bar
  notice on the first window.
- **No live reload.** The file is read at startup, and is not planned to be watched.
  The Keyboard Shortcuts window says where the file lives.
- **Starting from another platform's keymap** (`base = "macos"` in a reader's file) is
  not in the first cut. Nothing in the design prevents adding it.
- **No command loses its shortcut.** The 29 commands with no platform convention keep
  one, chosen by us under these rules, on every platform:
  - not on that platform's never-bind list (below);
  - no Alt on Linux or Windows (Alt+letter opens menus), no Option on macOS (Option
    composes characters first);
  - a punctuation shortcut names the character the reader types (`Ctrl+*`, `Ctrl+_`),
    never Shift plus the key under it: GTK's matcher only case-maps letters, so
    Ctrl+Shift+8 or Ctrl+Shift+] never fires, while Ctrl+* does (GTK4Rs/AP-51; Zoom In's
    Ctrl++ and Help's Ctrl+? already work this way). A character that also has a keypad
    key gets the keypad key as its alternate;
  - an exception to these rules (Save All's Alt) is written in the keymap files and
    nowhere else: the code that loads and applies keymaps has no per-command or
    per-platform branches;
  - the same letter on every platform where possible, Ctrl on Linux and Windows and Cmd
    on macOS, so a reader moving between machines finds the same key.
  Commands whose current shortcut already meets the rules keep it (Focus Here Ctrl+J,
  the F8 and Shift+F8/F9 sidebar keys, Strikethrough, Superscript, Subscript, Insert
  Table, and Code Span everywhere but macOS, where Cmd+` switches windows). The rest get
  new ones, proposed in "Our own shortcuts" below.
- **Every line says what it does, in a comment.** Each binding in the shipped files
  ends with a comment naming the command as the menu shows it, so a person reading the
  file sees what a shortcut does without knowing action names. It is for reading only:
  the loader ignores it and nothing checks it. Steps 2–4 write it when they generate the
  files.

  ```toml
  "win.save-all"            = ["Ctrl+Alt+S"]          # Save All
  "win.view-mode::preview"  = ["Ctrl+*", "Ctrl+Num*"] # Preview
  "win.format::hr"          = ["Ctrl+_"]              # Horizontal Bar
  ```
- **The shortcut rules are not checked by an automated test.** An exception is just a
  different line in one platform's file, with its reason in a comment, and nothing in
  code or tests names it. Whether each shipped shortcut actually fires on its platform
  (the punctuation characters, the keypad alternate, Save All's Alt/Option chord) is
  verified by hand from `tests/MANUAL-TEST.md` on each platform. The automated guards
  above stay, as they need no exceptions.
- **Windows Redo is Ctrl+Y only**, not Ctrl+Shift+Z beside it.
- **At most two shortcuts per command.** A keymap entry is one keystroke, two, or
  none. The first is the one every surface shows; the second is an alternate that also
  works (Zoom In's Ctrl+= beside Ctrl++, Back's keyboard Back key beside Alt+Left). A
  third is a mistake in the file, reported like any other (Keymaps 5). Today's
  commands fit: none has more than two.

### Canonical shortcuts per platform

From the researcher's survey (2026-11-30): OS vendor guidance first (GNOME HIG and
KDE `KStandardShortcut`, Microsoft's do-not-reassign list and Win32 UX guide, Apple HIG
and Apple Support), then Typora, iA Writer and VS Code where the OS is silent. Full
table with sources and confidence: [scribobulate-keymap-conventions.md](file:///home/jonathan/Documents/Projects/AI/Research/scribobulate-keymap-conventions.md)
(outside this repository, so the link resolves only on the Linux seat's machine). The base files take these. Brackets mark the alternate; "—"
means no convention exists; those take our own shortcut (Decisions above).

| Command | Linux | Windows | macOS |
|---|---|---|---|
| New Document | Ctrl+N | Ctrl+N | Cmd+N |
| New Window | Ctrl+Shift+N | Ctrl+Shift+N | Cmd+Shift+N |
| Open / Save / Save As | Ctrl+O / Ctrl+S / Ctrl+Shift+S | same | Cmd+O / Cmd+S / Cmd+Shift+S |
| Close Tab | Ctrl+W | Ctrl+F4 [Ctrl+W] | Cmd+W |
| Exit | Ctrl+Q | Ctrl+Q (free, not canonical) | Cmd+Q |
| Rename Document | F2 | F2 | — |
| Next / Previous Tab | Ctrl+Page Down / Up | same | Ctrl+Page Down / Up |
| Undo | Ctrl+Z | Ctrl+Z | Cmd+Z |
| Redo | Ctrl+Shift+Z | Ctrl+Y | Cmd+Shift+Z |
| Copy / Select All | Ctrl+C / Ctrl+A | same | Cmd+C / Cmd+A |
| Copy Document (Markdown) | Ctrl+Shift+C | Ctrl+Shift+C | Cmd+Shift+C |
| Find | Ctrl+F | Ctrl+F | Cmd+F |
| Find & Replace | Ctrl+H | Ctrl+H | Cmd+Option+F |
| Find Next / Previous | Ctrl+G [F3] / Ctrl+Shift+G [Shift+F3] | F3 / Shift+F3 | Cmd+G / Cmd+Shift+G |
| Go To Line | — | Ctrl+G | Ctrl+G |
| Back / Forward | Alt+Left / Right [Back / Forward key] | same | Cmd+[ / Cmd+] [Back / Forward key] |
| Outline sidebar | F9 | F9 | — |
| Zoom In / Out / Reset | Ctrl++ [Ctrl+=] / Ctrl+- / Ctrl+0 | same | Cmd++ [Cmd+=] / Cmd+- / Cmd+0 |
| Keyboard Shortcuts | Ctrl+? | F1 | Cmd+? |
| Bold / Italic | Ctrl+B / Ctrl+I | same | Cmd+B / Cmd+I |
| Heading 1–6 | Ctrl+1 … Ctrl+6 | same | Cmd+1 … Cmd+6 |
| Insert Link | Ctrl+K | Ctrl+K | Cmd+K |
| Increase / Decrease Indent | Ctrl+] / Ctrl+[ | same | Cmd+Ctrl+] / Cmd+Ctrl+[ |
| Indent / Dedent list item | Tab / Shift+Tab | same | same |

No convention on any platform: Save All, Copy Full Path, Move Tab to New Window, the
three view modes, Focus Here, Annotations sidebar, Jump to Heading, Jump to Comment,
Strikethrough, Highlight, Code Span, Code Block, Superscript, Subscript, Quote, the
three list types, Horizontal Rule, Insert Image, Insert Table, Comment, the three
Suggest commands, Next/Previous Annotation.

What changes against today, beyond the macOS spelling:
- **New Document moves from Ctrl+T to Ctrl+N**, and New Window from Ctrl+N to
  Ctrl+Shift+N. Ctrl+T is New Document on no platform (on macOS it is Fonts or New Tab).
  Move Tab to New Window loses Ctrl+Shift+N to New Window.
- **Find Next / Previous become keymap commands.** Today they live only in the find bar.
  On GNOME, Ctrl+G is Find Next, so Go To Line has no Linux shortcut.
- **Insert Link moves from Ctrl+L to Ctrl+K** (Typora and iA Writer agree; GNOME's Ctrl+L
  is Enter Location). **Headings move from Shift+F1–F6 to Ctrl+1–6** (Shift+F1 is
  reserved on Windows).
- **Next / Previous Tab drop Ctrl+Tab** (it moves focus in GTK and GNOME). On macOS they
  are Control+Page Down/Up, not Command.
- **Keyboard Shortcuts is Ctrl+? on Linux, Cmd+? on macOS and F1 on Windows.** GNOME gives F1 to
  Help, a different command.
- **Close Tab on Windows is Ctrl+F4**, with Ctrl+W as the alternate.

### Our own shortcuts (proposed, for review)

For the commands with no convention, from the researcher under the rules in Decisions.
One shortcut each, the same key on all three platforms (Ctrl on Linux and Windows, Cmd
on macOS) unless noted. Unshifted punctuation (`'`, `/`, `\`) and function keys are
used where a letter would collide, and shifted punctuation is named by its character
(`*`, `_`); Shift on a function key is safe, Shift named on a digit or punctuation key
is not.

| Command | Shortcut | Why, and what else uses it |
|---|---|---|
| Edit | Ctrl+E | E for edit. Explorer's search focus; iA Writer (Windows) Library |
| Preview | Ctrl+\* (keypad \* as the alternate) | Named by the character, so Shift+8 on a US keyboard; the keypad key is a separate key and not every keyboard has one. Ctrl+P is Print |
| Side by Side | Ctrl+\ | VS Code's Split Editor, the same job |
| Save All | Ctrl+Alt+S; Cmd+Option+S on macOS | S and Shift+S are taken. An exception to the no-Alt/no-Option rule, held only in the keymap files. Xcode's Save All; works on macOS because Save All is on the menu bar (GTK4Rs/AP-399) |
| Copy Full Path | Shift+F2 | Beside Rename on F2 |
| Move Tab to New Window | Ctrl+Shift+M | M for move. VS Code Problems panel |
| Highlight | Ctrl+Shift+H | Ctrl+H stays Replace. VS Code replace-in-files |
| Code Block | Ctrl+Shift+K | Typora's fence shortcut. VS Code delete line |
| Quote | Ctrl+' | Q quits, and Cmd+Shift+Q logs out on a Mac. The key moves on non-US layouts |
| Bulleted List | Ctrl+Shift+L | L for list. VS Code select all occurrences |
| Numbered List | Ctrl+Shift+O | O for ordered. VS Code Go to Symbol |
| Task List | Ctrl+Shift+E | Y would sit on Windows Redo. VS Code Explorer |
| Horizontal Rule | Ctrl+\_ | Named by the character, so Shift+- on a US keyboard (French has `_` unshifted on the 8 key). Minus is Zoom Out |
| Insert Image | Ctrl+Shift+I | Typora's image shortcut. Browser developer tools |
| Comment | Ctrl+/ | iA Writer and VS Code comment. Shares the key with Ctrl+? (a different keystroke) |
| Suggest Addition | Ctrl+Shift+A | GNOME lists it as Deselect All, which this app does not have |
| Suggest Replacement | Ctrl+Shift+R | Browsers' hard reload |
| Suggest Deletion | Ctrl+Shift+D | Chrome's bookmark all tabs |
| Next Annotation | F7 | Beside Annotations on F8. Word's spelling check |
| Previous Annotation | Shift+F7 | |
| Code Span (macOS) | Ctrl+` | Control, not Cmd: Cmd+` switches windows |
| Outline (macOS) | F9 | As on Linux and Windows |
| Rename Document (macOS) | F2 | As on Linux and Windows; Finder uses Return |

Left unused on purpose: Ctrl+Shift+U (IBus Unicode entry), Ctrl+Shift+V (Paste
Special), Ctrl+Shift+Y (beside Windows Redo), Ctrl+Shift+J (browser console),
Ctrl+Shift+Q / Cmd+Shift+Q (log out).

On macOS the view modes are Cmd+Ctrl+1/2/3 today; this table moves them to Cmd+E /
Cmd+\* / Cmd+\ so all three platforms match. On Windows, Ctrl+Alt is AltGr, and on
some layouts (Polish, for one) AltGr+S types a letter, so Save All's Ctrl+Alt+S is lost
there; a reader on such a layout rebinds it in their keymap.

**Never bind** (each platform's reserved keys, summarised; full lists in the survey):
- *Linux*: any Super chord; Alt as a shortcut modifier (Alt+letter is an access key);
  Alt+Tab, Alt+F4–F8, Alt+Space, F10; Ctrl+Tab where Tab has a job; Ctrl+U (Underline).
- *Windows*: Ctrl+A/C/F/N/O/P/S/V/X/Y/Z and F1 except for the command Microsoft names;
  Shift+F1, Shift+F10, F10; Alt+letter, Alt+Tab, Alt+Esc, Alt+Space, Alt+Enter, Alt+F4,
  Alt+F6; any Windows-key chord.
- *macOS*: Cmd+H, Cmd+Option+H, Cmd+M, Cmd+Option+M, Cmd+Q (Quit only), Cmd+Shift+Q,
  Cmd+Option+Shift+Q, Cmd+Tab, Cmd+`, Cmd+Space, Cmd+Option+Esc, Cmd+Ctrl+F, Ctrl+arrows,
  Cmd+Shift+3/4/5, Cmd+Option+W, Cmd+T, Cmd+U, Cmd+Option+T. **And any Option+Shift
  chord on a letter or digit without Cmd**: Option composes a character first, and
  GTK's matcher then fails it outright (see Technical details). Measured on GTK 4.22.4,
  Cmd+Option+Shift+F does fire, and so does an unshifted Option chord; the keymap's
  own rule (no Option at all) is stricter than GTK requires, for predictability.

## Edge cases

### Reading the reader's file safely

Anyone can write the reader's `keymap.toml`, and nothing in it is trusted.

- **E1. Size.** Read at most 64 KiB, the rest refused with a notice (the shipped files are
  about 4 KiB). Stops a huge or endless file from stalling startup.
- **E2. Not a regular file.** Open only a regular file (after following a symlink). A
  FIFO or device (`/dev/zero`, a named pipe) would block or never end; it is skipped
  with a notice.
- **E3. Encoding.** Must be UTF-8. A leading byte-order mark (old Windows Notepad) is
  dropped, not an error. Anything else that is not UTF-8 means the whole file is unread
  (Keymaps 5's second case).
- **E4. Shape.** Only the expected shape is accepted: command name, then a list of up to
  two strings. Other value types, nested tables and extra fields are that line's
  mistake. The parser's own depth limit stops deep nesting; the 64 KiB cap bounds the
  rest.
- **E5. What gets echoed back.** A notice or log line that quotes the file (a bad
  command name, a bad keystroke) shows at most 60 characters, with control characters,
  newlines and right-to-left overrides escaped, and as plain text, never Pango markup.
  Otherwise a crafted entry could forge log lines, reorder a notice's text, or inject
  markup.
- **E6. Number of notices.** At most one status bar notice in total ("3 keymap entries
  were not applied, see the log"), with the details in the log, capped at 20 lines.
- **E7. Keystroke text.** A keystroke string is at most 40 characters before it reaches
  `gtk::accelerator_parse`, and only the modifier names in Decisions are recognised;
  anything else is that line's mistake.

### What a reader can bind

- **E8. A bare key with no modifier** (`"A"`, `"Space"`) would take over typing in the
  editor. Refused unless it is a function key or a dedicated key (F1–F12, Back,
  Forward).
- **E9. Widget keys** (Escape, Enter, Tab, Shift+Tab, arrows, Ctrl+Tab where Tab has a
  job) are refused, so a reader cannot lock themselves out (Decisions: what a keymap
  covers).
- **E10. Keys the desktop takes** (Super chords on Linux, Cmd+Tab, Alt+F4) are accepted
  and just never fire. The app does not keep each desktop's reserved list, and the
  manual test covers the shipped files only.
- **E11. One keystroke written two ways** (`ctrl+s`, `Control+S`, `Ctrl+=` and
  `Ctrl+equal`) is normalised before the collision check, so it is caught as one key.
  Letters ignore case; Shift is never implied by an upper-case letter.
- **E12. The reader binds one keystroke to two commands in their own file.** None of
  those lines is applied (no order to break the tie), each command keeps its shipped
  shortcuts, and the reader is told.
- **E13. Writing the keypad.** The reader writes the numeric keypad as `Num*`, `Num+`,
  `Num1` and so on. The shipped files use the same names.

### Across machines and versions

- **E14. A command renamed or removed in a later version.** The old line becomes an
  unknown-command mistake (Keymaps 5), and nothing else is lost. No alias table.
- **E15. One file synced across Linux, Windows and Mac** (dotfiles). `Cmd` means Super on
  Linux and Windows, where the desktop usually takes it. No per-platform sections (that
  is the branching ruled out in approach 2); the reader keeps one file per machine.
- **E16. Changing the file needs a restart**, and Scribobulate is one process for all
  its windows, so every window must close. The Keyboard Shortcuts window says so beside
  the file's path.

### Keyboard layouts (source-read by the researcher, 2026-11-30; MANUAL-TEST 28.1a)

- **E17. Non-Latin layouts.** Ctrl+S fires on the physical Latin-S key when a Latin
  layout is configured beside Russian or Greek (X11 XKB groups, Win32 installed
  layouts), and not when Russian or Greek is the only layout. On macOS a Control-letter
  shortcut misses under a Russian input source; a Command shortcut on the menu bar
  still fires (AppKit's ⌘ layer is Latin). Accepted, no change.
- **E18. AltGr characters.** `Ctrl+\` fires as Ctrl+AltGr+ß on a German layout on X11
  and Windows; on macOS German `\` is Option+Shift+7 and Cmd+`\` cannot match. Side by
  Side therefore has `Ctrl+7` / `Cmd+7` as its alternate on all three. `Ctrl+*` and
  `Ctrl+_` fire on German as typed.

## Implementation decisions

- **The shipped files are compiled in with `include_str!`, not the gresource bundle**, so
  the guard tests read all three files from any host without registering resources.
- **Key names resolve through `gdk_keyval_from_name`**, the table
  `gtk_accelerator_parse` uses for the key, because the latter needs an initialised GTK
  and the model is display-free. The output is canonical GTK spelling, so E11's
  comparison is a string comparison.
- **TDD 28.5's "a shortcut another command holds" became "one keystroke given to two
  commands in the same file"**, to agree with Decisions: a reader's binding that takes a
  shipped command's key wins and is reported, it is not refused.
- **A reader may bind a command no shipped file binds** (`"win.reload" = ["Ctrl+R"]`):
  every descriptor's action name is a valid keymap name.
- **Find Next / Find Previous are new `win.find-next` / `win.find-previous` actions**
  (TDD 11.21), Uncommon commands in CAM with Edit menu items. With no query in the bar
  they open it. Insert Emoji's access key moved from `E` to `j` to free a letter.
- **Windows has no Back/Forward key alternate.** GDK-Win32 (4.24.1, measured by the
  `windows` seat) delivers VK_BROWSER_BACK/FORWARD as `VoidSymbol`, so an `XF86Back`
  accelerator can never match there; mouse buttons 8 and 9 still navigate.
- **Accepted edge cases from QA round 1.** A reader who binds several commands that
  ship without a shortcut can push one Keyboard Shortcuts group past its row cap, making
  that window taller (GTK4Rs/AP-348). A FIFO swapped in between the type check and the
  open still blocks the open; closing that needs a Unix-only non-blocking open in a
  platform seam, and the swap needs write access to the reader's own config folder.
- **Version stays 1.1.0** (operator ruling, 2026-11-30), although several keystrokes
  move and POLICY § Version numbers would otherwise make this MAJOR. Carry the ruling
  into `docs/RELEASE.v1.1.0.md` when that release is cut.
- **F1 on Linux is unbound** (GNOME's Help), so the welcome page now points at Help ▸
  Keyboard Shortcuts instead of naming a key.

## Proposed TDD Rubrics

### Keymaps 1. Shortcuts follow the platform's own conventions
- **Given** the application on Linux, Windows or macOS, with no keymap of the reader's own
- **When** the reader uses any command's keyboard shortcut
- **Then** it is that platform's customary shortcut for the command, wherever the
  platform has a custom, and the keystrokes the operating system reserves for itself are
  left to it
- **And** every surface that shows a shortcut (menu hint, toolbar tooltip, context-menu
  hint, Keyboard Shortcuts window) shows the one that works
- **And** no two commands share a keystroke

### Keymaps 2. A reader can rebind a command
- **Given** the reader's own keymap file names a command with a different shortcut
- **When** the application starts
- **Then** that shortcut invokes the command, and the shortcut it had before no longer does
- **And** every surface that shows the command's shortcut shows the reader's
- **And** every command the file does not name keeps its usual shortcut

### Keymaps 3. A reader writes shortcuts the way people say them
- **Given** the reader writes a shortcut in their keymap with the modifier and key names
  printed on a keyboard or used in documentation (Ctrl, Shift, Alt or Option, Cmd, a
  letter, an arrow or function key)
- **When** the application starts
- **Then** that is the shortcut the command answers to, with no other notation to learn

### Keymaps 4. A reader can remove a shortcut
- **Given** the reader's keymap gives a command no shortcut
- **When** the application starts
- **Then** the command has no keyboard shortcut and no surface shows one, while the menu
  and toolbar still offer it

### Keymaps 5. A mistake in the reader's keymap costs only that line
- **Given** the reader's keymap has an entry that cannot be used: a command that does not
  exist, a keystroke that cannot be read, or a shortcut another command holds
- **When** the application starts
- **Then** it starts normally, every other entry applies, and the reader is told once
  which entry was not applied and why
- **And** a keymap file that cannot be read at all leaves every command on its usual
  shortcut, and the reader is told so

### Keymaps 6. The reader can find their keymap
- **Given** the Keyboard Shortcuts window is open
- **When** the reader looks for how to change a shortcut
- **Then** the window names the keymap file's location on this computer

## Technical details preserved

- `<Primary>` is **Control** on GTK4's Quartz backend; Command is `<Meta>`
  (`gtkapplication-quartz.c`, GTK 4.22.4, 204-224; `GNSMenuItem didChangeAccel` maps
  `GDK_META_MASK` to Command). `macos.toml` should spell Command `<Meta>` directly.
- GTK's Quartz backend binds `gtkinternal.*` actions for Cmd+H and Cmd+Option+H as an
  application action group, and they always win over a `win.*` action on the same key.
  `text.undo`, `clipboard.*` and `selection.select-all` are widget-class actions and do
  not win. Measured on 4.22.4; full text in `accel.rs`'s `MAC_RESERVED` doc, which moves
  into `macos.toml` comments.
- GtkSourceView binds Alt+Left/Right to `move-words` (`gtksourceview.c:953`), which fires
  on the editor ahead of a `win.*` action; `macwordnav` pre-empts it on macOS.
- Menu hints come only from `set_accels_for_action`; menu models carry no `accel`
  attribute (`menubar.rs`, TDD 16.9). Keep that: it is what lets a rebind reach the menus
  with no menu code.
- **How GTK matches a shortcut on macOS when Option is held** (GTK 4.22.4 and 4.24.1,
  source read by the researcher): Option sets `GDK_ALT_MASK` and also moves the event to
  keyboard group 1, the Option layer, so the event's keyval is the composed character
  (`gdkmacosdisplay-translate.c` 151–152, 331–335; `gdkmacoskeymap.c` 73–81, 308–315).
  `gdk_key_event_matches` needs that keyval exactly, or for a partial match the same
  hardware key at the same shift level (`gdk/gdkevents.c`, about 1867–1912). Option+Shift
  chords are level 1 against a level-0 letter, so they never match. Unshifted Option
  chords can match partially. The trace also said holding Command does not help, but
  the `mac` seat measured Cmd+Option+Shift+F firing on GTK 4.22.4 while Option+Shift+E
  typed "´" in the same window. The researcher's follow-up explains it: the GTK
  matcher still misses, but Copy Full Path is a menu item, and AppKit matches a menu
  key equivalent from the plain letter plus the modifier mask
  (`gtkapplication-quartz-menu.c` 268–293, `gdkmacoskeymap.c` 736–739). So a
  Cmd+Option chord works on macOS only for a command in the menu bar.
- `gtk_accelerator_parse` reads `<Primary>` as `GDK_CONTROL_MASK` on every backend
  (`gtk/gtkaccelgroup.c` 287–291); Command is `<Meta>`. So "Cmd" in a keymap file is
  `<Meta>` on macOS, and "Ctrl" is `<Control>` everywhere.
- GtkNotebook's own tab switching is bound to Control+Page Down/Up
  (`gtknotebook.c` 1451–1458), and Ctrl+Tab is its focus-out.
- The user config directory must come from `config::user_config_dir()`, never
  `glib::user_config_dir()`: on GTK 4.6 the Compose workaround redirects
  `XDG_CONFIG_HOME`, and GLib caches whichever answer it sees first.
