# Known Issues

**`Platform`** is one of **`Windows`** · **`Mac`** · **`Linux`** · **`Any`** — the platforms an
entry is known to affect, not where it was found. `Any` means reproduced on, or inherent to,
every platform; a named one means the others were checked and do not exhibit it. Before
narrowing an entry to a single platform, have that platform's peer seat fail to reproduce it
(POLICY § Manual integration testing) — behaviour found on one platform is not
platform-specific until someone else looks.

**`Scope`** is one of **`Test`** · **`Production`** · **`Project`** · **`Upstream`**.
`Test` affects only the suite or the pipeline; `Production` affects what a user runs;
`Project` is both. **`Upstream` means the defect is in a third-party library and we cannot
FIX it** — a workaround may exist, but the repair is not ours to make, so an `Upstream`
entry is not work waiting to be scheduled here. It is orthogonal to severity: an `Upstream`
entry can still be the worst thing in the register.

**An `Upstream` entry carries its evidence in its body.** Calling a defect upstream is the
claim that excuses us from fixing it, so it must be checkable by the next reader, not taken
on trust:
- **A link to the upstream ticket** (bug, issue, advisory or merge request), with its state
  and the date that state was checked. Name the ticket's own words that match our symptom,
  and say how the link was made — by a debugger trace into the library, by the library's own
  reproducer, or by symptom only.
- **Evidence that the defect is the library's**: a reproduction outside this application,
  a trace into the library's code, or the ticket's own reproducer.
- **When no ticket exists**, say so, with the date and where it was searched, and file one
  — or record why it was not filed. An entry with neither a link nor that statement is not
  `Upstream` yet.

**Read an entry sceptically before building on it.** Across the five batches that emptied
this register down from eighteen entries, **four** recorded root causes were measured and
found WRONG, and three entries turned out not to be defects at all — one whose stated worry
was structurally impossible while a different, real defect sat underneath it, reachable only
because the reproduction was built anyway. An entry is a report plus somebody's best
inference at the time, and the inference ages worse than the symptom. Reproduce first; fix
the thing you measured, not the thing that was written down.

**Two tables, and the split is the point.** The first lists **open** debt — things someone
is expected to fix — carrying a severity you triage on. The second lists **closed** entries:
problems investigated to a finding of *no reachable fix*, kept precisely so nobody spends a
session rediscovering a settled dead end. A closed entry is **not** a fixed one; a fixed
issue is deleted outright, because this file is a snapshot of what is currently broken and
not a changelog. Closed entries carry a `CLSD-dd` number that is never reused or renumbered,
and they hold no severity, because they are not queued work.

**One defect can be filed twice.** A missing reading position, seen from two ends, was
carried here as two unrelated entries and was nearly fixed twice before anyone noticed they
were one thing. Before opening work on an entry, scan the others for the same mechanism
described from a different vantage point.

**One finding per entry; a deleted entry's ID is free again.** Assign each new entry the
first ID no live entry holds: `A`–`Z`, then `AA`, `AB`, … `AZ`, `BA`, … A fixed entry is
deleted, and its ID is free from then on (the operator's ruling, 2026-11-17): only Git
history remembers what it once named. That is safe only because nothing outside this file
cites an ID. A comment saying "Issue D" that outlives D's fix silently retargets onto the
next finding to take D, which is why `cargo xtask lint-references` refuses such a
citation. Never renumber a live entry, and never group several findings under one ID: an
ID names one finding for as long as that entry lives. Closed entries are the exception
in the other direction: a `CLSD-dd` number stays in the file and is never reused.

| ID | Platform | Scope | Issue | Severity |
|----|----------|-------|-------|----------|
| [A](#a-no-screen-reader-on-windows-or-macos-can-read-the-apps-accessible-names) | Windows, Mac | Production | No screen reader on Windows or macOS can read the app's accessible names: our GTK builds leave GTK's AccessKit accessibility backend off, so neither platform gets a tree to carry them. Linux/AT-SPI reads them | Medium |
| [B](#b-every-native-file-chooser-invocation-grows-rss-on-macos) | Mac | Upstream | macOS only: every native file-chooser invocation (Open, Save, Export) grows RSS by ~1.1 MB and does not give it back. Roughly four fifths is AppKit's own price for presenting an `NSSavePanel` — reproduced with no GTK in the process — with about a fifth GTK-attributable. Caching the panel upstream would recover ~95% | Medium |
| [C](#c-the-annotate-bubble-covers-the-line-above-a-selection-and-takes-a-click-meant-for-it) | Any | Production | The preview's Annotate bubble sits over the line above a selection, so a click there lands on the bubble: the first click of a double- or triple-click opens the comment card, the next press closes it, and the reader gets a single click | Low |
| [E](#e-on-windows-the-editors-scrollbar-slider-sometimes-goes-missing-after-an-edit) | Windows | Upstream | After an edit the editor's scrollbar slider is sometimes not drawn until the next scroll (2 of 40 Enters); a GTK defect still open upstream | Low |
| [F](#f-every-svg-is-decoded-by-librsvg-which-has-a-published-use-after-free) | Linux | Upstream | A crafted SVG can corrupt memory: Linux decodes SVG through the distribution's librsvg, which predates the fix for a published use-after-free (CVE-2026-96889, fixed in 2.63.2), and refuses any SVG that may use XInclude before librsvg sees it until the librsvg it loads carries the fix. Windows and the macOS bundle carry 2.63.2, and their builds fail below it | High |
| [H](#h-a-window-restored-squeezed-keeps-the-squeezed-sidebar-split-if-grown-late) | Any | Production | A window restored squeezed below its sidebar sections' minimum and left a while before being grown keeps the squeezed sidebar split, and quitting then saves it over the one the reader chose | Low |
| [I](#i-closing-a-full-screen-window-logs-a-frame-clock-critical-on-macos) | Mac | Upstream | Closing a full-screen window (Exit or ⌘W) logs `Gdk-CRITICAL gdk_surface_request_layout: assertion 'frame_clock' failed` once: AppKit's exit-full-screen transition resizes the already-destroyed surface, and GDK's resize handler does not check for that; no visible effect | Low |
| [K](#k-the-gtk-suite-on-ci-intermittently-dies-on-a-finalized-object-ref) | Mac, Linux | Test | The GTK suite on CI intermittently dies with `GLib-GObject-CRITICAL object_ref: assertion '!object_already_finalized' failed` then SIGSEGV or SIGABRT — four sightings (three macOS, one Linux), in four unrelated `window::` tests; green on re-run each time; 0 of 43 locally on the same GTK 4.24.1 | Medium |
| [M](#m-on-macos-clicking-a-toolbar-menu-check-items-label-dismisses-the-menu-instead-of-toggling-it) | Mac | Production | On macOS, clicking the label of a check item (Split) in the toolbar's right-click menu dismisses the menu without toggling; clicking the check box itself works. Intermittent | Medium |
| [N](#n-the-editors-syntax-colours-do-not-follow-a-live-macos-appearance-switch) | Mac | Production | The editor's syntax colours do not follow a live macOS light/dark switch: the title bar flips, the editor's colours stay as they were until relaunch | Low |
| [O](#o-back-from-a-search-returns-to-a-tables-top-after-a-scrollbar-drag-with-history-already-recorded) | Any | Production | After earlier Back rounds, a scrollbar drag followed by a search and two Backs returns to the top of the contents table, not to where the drag left the reader | Low |
| [P](#p-the-keymap-notice-goes-to-the-first-window-built-not-the-frontmost-one) | Any | Production | With several windows restored, a keymap problem's notice ("Keymap moved 1 shortcut; see the log.") appears on the first window built, which may sit behind the frontmost, and lasts about 3 seconds, so a reader can miss it | Low |
| [Q](#q-the-keymap-log-names-shortcuts-and-commands-in-gtks-terms) | Any | Production | The keymap's log lines write keys as GTK accelerators (`<Control>s`, `<Shift><Meta>j`) and commands by action id (`win.save`), not as the reader wrote them in `keymap.toml` (`Ctrl+S`) or as menus label them (Save) | Low |
| [R](#r-the-macos-keyboard-shortcuts-window-spells-modifiers-as-words-beside-) | Mac | Production | On macOS the Keyboard Shortcuts window writes Shift, Ctrl and Alt as words next to a ⌘ symbol (`Ctrl + ⌘ + F`), where macOS menus use ⇧, ⌃ and ⌥ and say Option | Low |
| [S](#s-the-previews-source-map-is-named-after-only-its-first-use) | Any | Production | The preview's source map is named "copy map" (`copymap`, `CopyTree`) after its first use, though it now resolves every preview selection to source | Low |
| [T](#t-a-suggestion-card-has-an-empty-gap-above-its-buttons-and-runs-past-a-short-window) | Any | Production | A suggested edit's card has a tall empty gap above its buttons, and a card listing three suggestions is taller than a 752-pt window, so it scrolls | Low |
| [U](#u-the-suggestion-card-widens-while-its-refusal-message-shows) | Any | Production | Saving a suggestion that contains its own closer (`a~~}b`) shows a refusal message, and the card grows wider to fit it; on macOS the message is clipped at the card's edge instead | Low |
| [V](#v-a-cancelled-open-panel-on-macos-lingers-and-swallows-the-first-q) | Mac | Production | After File ▸ Open is cancelled, the native panel can linger, and the next ⌘Q does nothing; the app quits on a second ⌘Q and logs a GDK frame-clock assertion | Low |
| [W](#w-double-clicking-a-word-in-a-preview-table-cell-selects-two-words) | Any | Production | A double-click on a word inside a table cell in the preview selects that word and the next | Low |
| [X](#x-the-replace-and-edit-suggestion-fields-open-with-their-text-unselected) | Any | Production | Opening Replace or Edit Suggestion puts the caret in a field holding the current text without selecting it, so typing adds to the text rather than replacing it (`sat` then typing `lay` gives `satlay`) | Low |
| [Y](#y-the-selection-pop-up-stays-visible-behind-menus) | Any | Production | With text selected, the selection's pop-up stays drawn behind an open context menu or the Edit menu | Low |
| [Z](#z-the-reading-theme-drop-down-shows-a-multicolour-icon) | Any | Production | The reading-theme drop-down ("System") shows a multicolour icon in light and dark, where every other control's icon is a monochrome symbolic glyph (TDD 9.31) | Low |
| [AA](#aa-clicking-highlighted-text-in-the-preview-does-not-open-its-card) | Any | Production | In the preview, clicking an annotation's highlighted text does nothing; only its margin marker opens the card. Possibly by design; no rubric says either way | Low |
| [AB](#ab-the-1435-pt-first-window-is-unmeasured-on-small-macbook-air-screens) | Mac | Production | A new window opens 1435 pt wide. On a 1280- or 1440-pt-wide MacBook Air screen that is the whole screen or more, and a window built at the screen's width can read as zoomed and ignore resizes (seen on 1024-px CI screens) | Low |
| [AC](#ac-the-zoom-toolbar-icons-are-filled-squares) | Windows, Linux | Production | Zoom In, Reset Zoom and Zoom Out draw as filled rounded squares, heavier than the thin line glyphs beside them; they still recolour under a dark desktop, so they are symbolic. The icons come from the host or bundled Adwaita theme | Low |

## Monitored issues

Fix landed; confirm by observation. Read every entry below every session, body included,
and record each qualifying observation in its tally.

| ID | Platform | Scope | Issue | Severity |
|----|----------|-------|-------|----------|
| [D](#d-a-raw-thread-stack-overflow-sometimes-leaves-no-crash-report-on-windows-ci) | Windows | Test | `forensics::exception::tests::a_stack_overflow_on_a_thread_rust_did_not_start_is_reported` intermittently fails on Windows CI: the armed child dies of the overflow (`0xc00000fd`) but writes no crash report; green on a re-run of the failed job | Medium |
| [G](#g-split-mode-live-reload-tests-sometimes-find-the-editor-short-of-where-they-parked-it-on-windows-ci) | Windows, Mac | Test | Two split-mode live-reload tests in `window::outline_reload_tests` intermittently fail on Windows CI because the editor is not where the test parked it (top line 0, or 70 where >100 is required) | Low |
| [J](#j-a-macos-lifecycle-tests-positive-control-sometimes-reads-the-zoomed-window-as-maximized) | Mac | Test | A macOS lifecycle test's positive control (`a_maximized_window_is_saved_maximized_while_a_sibling_is_full_screen`) intermittently finds GDK already reading the zoomed window as maximized — twice on CI on 2026-11-26, once locally on 2026-11-28, once on CI on 2026-11-30; green on re-run | Low |
| [L](#l-the-xinclude-screens-linear-time-test-sometimes-fails-under-coverage) | Linux | Test | The XInclude screen's linear-time test intermittently fails under coverage instrumentation, on CI and locally: 10× the time for 4× the input, read as "grows faster than linear" | Low |

## Closed issues

Intractable: no reachable fix, and the limitation is still real and present.
Do not reopen one without a new constraint. These numbers never change and are never
reused, and run in a series of their own apart from the IDs above.

| ID | Platform | Scope | Issue |
|----|----------|-------|-------|
| [CLSD-01](#clsd-01-tables-are-selection-islands) | Any | Upstream | Tables are selection islands; cells are individually selectable but not part of the continuous buffer |
| [CLSD-02](#clsd-02-a-paragraph-that-mixes-fonts-lays-out-wider-than-the-wrap-width-it-was-given) | Any | Upstream | A paragraph that mixes fonts (any inline-code span) can lay out a few pixels wider than the wrap width it was given, summoning the preview's Automatic horizontal scrollbar and intermittently blanking the pane until a resize |
| [CLSD-04](#clsd-04-in-fullscreen-on-macos-a-click-during-the-transition-animation-is-never-delivered) | Mac | Upstream | In fullscreen, a click issued while the transition animation is still running is never delivered — AppKit blocks input for its own ~250-500ms window, in any Cocoa application. Not ours to fix, and not GTK's |
| [CLSD-05](#clsd-05-syntax-highlighting-depends-on-bincode-13-which-rustsec-marks-unmaintained) | Any | Upstream | Syntax highlighting depends on `bincode` 1.3, which RustSec marks unmaintained (RUSTSEC-2025-0141, informational): `syntect` reads its compiled-in syntax and theme dumps with it and no syntect release is off it. Waived in `deny.toml`; the data is never a user's file |
| [CLSD-06](#clsd-06-on-windows-the-process-outlives-quit-while-the-shell-finishes-a-network-browse) | Windows | Upstream | After a native file dialog has been used, the process outlives Quit by about a second (network-dependent) while Windows tears down a shell thread blocked in network browsing; the app itself has exited |
| [CLSD-07](#clsd-07-typing-over-a-selection-takes-two-undos) | Any | Upstream | Typing over a selection of two or more characters takes two Ctrl+Z to undo: GTK records the deletion and the insertion as separate steps by design |
| [CLSD-08](#clsd-08-after-an-update-on-macos-the-app-waits-on-a-documents-folder-prompt) | Mac | Upstream | After an update, a restored document under ~/Documents raises macOS's folder-access prompt, and the app waits on it until answered |


## CLSD-01. Tables are selection islands

**Status**: Closed (intractable — every exit is walled *within* GTK's selection
machinery, source-verified to a measured verdict below; the one theoretical escape
leaves those bounds only by becoming a different project. Real and unresolved, not
fixed — retained as a documented permanent limitation. Not actionable.)

The preview is a single `GtkTextView` buffer with `GtkTextTag`s for formatting.
All prose, headings, code blocks, **blockquotes**, and inline content participate in
continuous cross-document selection. Tables are embedded as `GtkTextChildAnchor`
islands (a custom `ScribTableWidget` holding `GtkLabel` cells, each
`set_selectable(true)`); a cell's text is selectable on its own, but a drag-select
cannot span from body text into a table cell, nor across cells, in one gesture.

**Continuous cross-cell selection is unavoidable** (researcher-verified, gtk-4-6): an
anchored child occupies a single `U+FFFC` object-replacement char in the buffer, and
the `GtkTextView` selection model treats it as one opaque unit with no path into the
child's text. There is no cross-widget continuous selection in GTK 4.6. (Blockquotes
moved into buffer text precisely to get continuous selection where it *was* possible;
tables can't, because they need 2-D widget layout.) A drag cannot span from body
text into a cell, but selecting text *within* a cell copies that cell's own Markdown
source character-precisely (each cell carries its own `copymap`, formatting preserved
— TDD 2.8f); a buffer selection overlapping the table anchor copies the whole table
source.

**Upstream ticket**: none. GNOME/gtk issues searched 2026-10-23 for selection across
labels, widgets and child anchors; nothing matches. This is GTK's per-widget selection
design rather than a defect, so a ticket would be a feature request. Not filed: a filing publishes under the operator's identity, and no seat holds GNOME GitLab credentials, so it waits on the operator.
The evidence that the wall is GTK's is the source trace and probe below.

### ⛔ Unmitigable within GTK's selection machinery — investigated, probed, closed

**Do not re-open this on a re-read.** Both routes past the anchor were taken to a measured
verdict (researcher + probe, gtk-4.6.9). The obvious designs all look viable on paper and
fail only at runtime, which is why the negative results are recorded here rather than
rediscovered.

**1. Mid-drag promotion — "let the label start the drag, take over when the pointer
escapes the cell" — is impossible, not merely hard.** `GtkLabel`'s lazily-created
selection machinery (`gtk_label_ensure_select_info`, `gtklabel.c:4826`) includes a
`GtkGestureClick` that **claims on press** (`:4313`). A claimed sequence sets `DENIED` on
*every gesture on parent widgets in the propagation chain* (`gtkgesture.c:84-92`), and
**`DENIED` is terminal** (`:1020-1035`). So by the time the pointer escapes, an ancestor
gesture can never claim. Observation was never the problem — capture-phase ancestors *do*
see the motion; **claiming** is.

**2. GTK's own sanctioned escape hatch — "claim early, decide late"** (`gtkgesture.c:94-99`:
a capture-phase ancestor claims on press, then denies to hand the press back, GTK
*emulating* it) — **was probed and fails twice** (Xvfb, double-click on a word, reading
`selection_bounds()`):

| Setup | Selection | |
|---|---|---|
| control — no ancestor gesture | `(0,5)` = `"alpha"` | ✅ word-select works unaided |
| deny on drag-update only (the documented shape) | **`None`** | ⛔ label receives nothing |
| + deny on release (that gap patched) | **`(0,11)` = `"alpha bravo"`** | ⛔ silently wrong |

- The documented shape **has no branch that fires for a click** — a click produces no
  motion (`drag_update = 0`), so a deny placed on drag-update never runs, the sequence
  stays claimed, and the press never reaches the label.
- Patching that doesn't save it: double-click then selects **two words**. The ancestor's
  claim emits `::cancel` on the gestures underneath (`gtkgesture.c:88-89`) →
  `gtk_gesture_click_cancel` (`gtkgestureclick.c:282-288`) → `_gtk_gesture_click_stop`,
  which **zeroes the counter**: `priv->current_button = 0; priv->n_presses = 0;`
  (`:112-113`). **The claim wipes the multi-click state on the way IN, before any
  emulation** — and the emulation replays *one event*, not the counter, so it is
  structurally incapable of rebuilding it. **`gtkgesture.c:94-99`'s "one similar event will
  be emulated" preserves event *coherence*, not gesture *state*** — the docs tell the
  literal truth and still mislead anyone designing this. Corollary: pre-empting a
  **stateless** gesture is recoverable; pre-empting a **stateful** one is not.
  *(The counter wipe is source-verified; the exact accounting for why the result is
  precisely two words rather than two independent single-clicks is unexplained, and
  deliberately not guessed at.)*
- The failure is **plausible-but-wrong**, not empty — it would feed Copy silently. Adopting
  it would break double-click word-select, which works correctly today.

**3. A keyboard-only trigger survives but isn't worth building.** `GtkLabel::move-cursor` is
a public keybinding signal (`:2205`) that fires *before* the default handler clamps, so a
boundary escape is observable — and it pre-empts no gesture. But a table where Shift+Down
crosses cells and **dragging does not** is less coherent than today's honest dead-stop.

*(Related GTK facts established during this investigation, in case they're wanted
elsewhere: `GtkLabel` exposes no cursor position — the public getter normalises
`anchor`/`end` away, `:2118-2120` — and the PRIMARY-clipboard "hole" GTK4Rs/AP-28 once alleged
**does not exist**; see GTK4Rs/AP-28 / GTK4Rs/AP-120.)*

**The limitation is accepted, and the impact is small.** In-cell selection is already
char-precise (TDD 2.8f); a buffer selection over the table anchor already copies the whole
table source. Nothing here is broken — the feature simply cannot be added through GTK's
selection machinery.

**The one theoretical escape, priced honestly and not recommended**: drop
`set_selectable(true)` and have `ScribTableWidget` own selection outright — hit-test via
Pango `xy_to_index`, draw the highlight in a `snapshot()` override. This sidesteps gesture
arbitration entirely (exactly what defeated the routes above) and is *technically*
possible, so this entry says "unmitigable **within GTK's selection machinery**" rather than
"impossible" outright. But it means reimplementing char selection, double-click-word,
triple-click-line, keyboard selection and PRIMARY ownership — all of which GTK provides
free today, as the probe's control demonstrates — to un-break a minor limitation
nobody has asked for. It would be a deliberate project chosen on product grounds, not an
increment, and it should not be started from this entry.

## A. No screen reader on Windows or macOS can read the app's accessible names

**Severity**: Medium (no screen reader on either platform reaches any control; the names
themselves are set correctly, and Linux/AT-SPI reads them).

Reopened 2026-10-24 by the operator from CLSD-03, a number now retired. That entry was
closed as inherent to GTK's Windows and Quartz backends, and the premise was wrong.

**Cause**: our GTK builds leave GTK's AccessKit backend off. AccessKit publishes UI
Automation on Windows and NSAccessibility on macOS:
[gtk#6394](https://gitlab.gnome.org/GNOME/gtk/-/issues/6394) (closed 2024-12-20), added by
[!8036](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/8036), first released in GTK
4.18. At 4.22.4 it is the `accesskit` build option, **default `disabled`** (`meson.options`).
Neither of our GTK sources enables it: Homebrew's `gtk4` formula and gvsbuild's `gtk.py` pass
no `-Daccesskit`. Checked 2026-10-23 by reading those three files; not yet measured with the
option on.

⚠ The `Platform` cell reads `Windows, Mac` rather than one of the four single values the
header defines: the consequence is identical on both and the causes are backend-specific,
so filing it twice would be the header's own "one defect filed twice" trap, and `Any` would
be false — Linux/AT-SPI reads these names correctly.

MEASURED on both seats while ratifying the status bar (2026-09-15), with AccessKit off.
**Windows** (GTK 4.22.4 gvsbuild, Win10 19045): UI Automation returns the toplevel (class
`gdkSurfaceToplevel`) with **zero descendants**, against a positive control of Notepad
returning two. **macOS** (GTK 4.22.4/Quartz): the window exposes 4 chrome elements and its
"entire contents" is **empty**, with the reader validated in the same run (the native menu
bar enumerates, and Save/Save As report their real enabled states).

The consequence for verification: the accessibility rubrics (TDD 16.5, 16.7, 16.17) are
**unrunnable** on Windows and macOS rather than failing. Their names ARE set — `a11y.rs` is
the single choke point and `clippy.toml` bans the bare tooltip setter — and AT-SPI reads them
on Linux, so a run that reports these checks as "not observed" is reporting this gap, not a
defect in the code under test.

**Fix**: build GTK with `-Daccesskit=enabled` on both platforms — a gvsbuild override on
Windows and a GTK built by us instead of Homebrew's bottle on macOS — then rerun the
2026-09-15 reads. Costs to weigh first:
- The backend needs the Rust `accesskit-c` library at GTK build time on both platforms.
- Open crash reports with the backend on:
  [gtk#7653](https://gitlab.gnome.org/GNOME/gtk/-/issues/7653) (Windows) and
  [gtk#8281](https://gitlab.gnome.org/GNOME/gtk/-/issues/8281) (macOS, reopening a window).
  Each needs a check that the app does not hit it before the build delivers.

## B. Every native file chooser invocation grows RSS on macOS

**Severity**: Medium. Monotonic within everything measured at the per-invocation scale, but the
cost is overwhelmingly AppKit's own price for presenting an `NSSavePanel`, and it is not
reachable by any change this project can make.

**Re-measured 2026-08-27 with a control, which sharpened the claim in both directions.** Ten
`File ▸ Open` invocations, CANCELLED every time so no document ever loaded, grew RSS
222,432 → 232,288 KiB — monotonic, never reclaimed, **≈985 KiB per invocation**. The control
is what makes that a cause rather than a coincidence: ten cycles at the same cadence, same
frontmost-and-Escape driving, chooser never opened, moved RSS by **+32 KiB total**. So the
growth is the chooser, not elapsed time and not the driving method.

**And the counter-evidence, recorded because it is the half that would otherwise be
mis-read.** A separately-observed instance sitting at 257 MiB after ~1.5 h of ordinary use
was NOT this issue accumulating: watched across a further window it went 257 → 251.5 →
230.5 MiB — *downward*. "Idle instance at a high RSS" reads as corroboration and is the
opposite. The per-invocation leak is real; something reclaims at a larger scale, and the
shape of that reclamation is unmeasured. Do not describe this entry as unbounded growth.

**Symptom**: opening a `GtkFileChooserNative` and cancelling it grows resident memory on
macOS, per invocation, and the memory never returns. Neither Linux nor Windows reproduces it.

**Status: ATTRIBUTED TO THE PLATFORM, and OWNER-BLOCKED.** Not a GTK defect and not this
project's reference discipline — both call sites were audited and cleared. Roughly 93% is
recoverable upstream by REUSING the panel rather than releasing it; a patch sketch exists,
must be authored twice because the 4.6 and current variants differ, and two naive forms of it
deliver a use-after-free. The upstream filing is gtk#8498 (below).

**Upstream ticket**: [gtk#8498](https://gitlab.gnome.org/GNOME/gtk/-/work_items/8498), "macOS: GtkFileChooserNative is never finalized if hidden while its panel is open", filed by the operator 2026-10-24, open. It reports the GTK-owned share by symptom only, with a self-contained C reproducer run on GTK 4.24.1 / macOS 27.0.1: a native chooser hidden while its panel is up finalizes 0 of 12 times, against 12 of 12 for one never shown. That is the evidence the defect is GTK's. Earlier searches (2026-10-23 and 2026-10-24) found no prior ticket. The AppKit share has no Apple Feedback report.
Related, none confirmed to be this defect: wxWidgets #22173, Qt QTBUG-39205.

**What this project does about it**: nothing, deliberately. There is no application-side fix,
the exposure is one panel per invocation on one platform, and TDD §6's ceiling is not
threatened by it.

**The full investigation is `probes/native-chooser-rss-investigation.md`**, beside the probe
that produced it — measurements with their conditions, the retain-cycle analysis, the patch
sketch and its hazards, and the instrument failures that shaped it. It lives there rather than
here because this entry exists in order to be deleted when the defect is fixed, and the
evidence must outlive it. Do not restate its figures here; several carry caveats that do not
survive summarising, and the transferable lessons already have permanent homes in
`sdd/ANTI-PATTERNS.md`.

## C. The Annotate bubble covers the line above a selection and takes a click meant for it

**Severity**: Low (a click lands on the bubble instead of the text beneath it; nothing is lost).

**Observed** (2026-09-30, Linux, bare Xvfb, GTK 4.6.9): select text in a table cell, so the
preview's **Annotate** bubble appears above the selection. The bubble covers the
text of the cell above. Double-click and drag in that cell, and only one press reaches
it: the double-click becomes a
single click and a drag that should extend by words selects characters. The same drive with
the bubble dismissed first behaves correctly. Probably what spoiled a triple-click the
operator reported. In body text the bubble covers the line above in the same way; not
separately driven there.

**Mechanism** (2026-10-23, Linux, private Xvfb, GTK 4.6.9, debug build with a backtrace
on the bubble's hide): the first click of the double-click is a complete click on the
bubble's **Annotate** button. It opens the comment card (`show_entry` in
`preview/annotate/overlay.rs`) and hides the bubble; the second press then lands on the
cell, takes focus out of the card, and the card's focus-leave closes it. The cell sees one
press, so it acts as a single click. The earlier report that the first press reached the
cell was wrong. Filed `Any` because the bubble's placement is shared code; macOS and
Windows have not been driven.

**Decision** (operator, 2026-10-24): accepted, no remedy scheduled. The reader can dismiss
the bubble by clicking elsewhere first. Not taken: placing the bubble clear of text (in the
margin or below the selection), which changes a placement other features and tests rely on.

## D. A raw-thread stack overflow sometimes leaves no crash report on Windows CI

**Severity**: Medium (the old test guarded the crash reporter on a thread Rust did not start).

The end-to-end test `a_stack_overflow_on_a_thread_rust_did_not_start_is_reported` failed twice
on Windows CI (runs 45792812827 and 45876597815, 2026-11-26), about 2 in 113 runs: the child
died before the filter ran, never reproduced in 1,100 local runs. Windows' own exception
dispatch re-faulting on the exhausted stack is the likeliest cause, which no test can make
deterministic.

**Candidate fix**: commit "Measure the crash filter's stack on a raw thread instead of overflowing one" (on
`fix/test-flakes`, 2026-12-04). The end-to-end test is gone; in its place
`the_report_fits_the_stack_a_raw_thread_has_left_when_it_overflows` measures the report's
real stack use on a raw thread (5,000 bytes against the 8 KiB the reporter claims), and a
deliberately oversized report goes red.

**Trigger**: any pipeline run on CI completes.

**Counts**: runs whose Windows `execute` job ran the forensics tests to completion.

**Fixed when**: 170 consecutive qualifying passes. **Review by**: 2026-12-20.

**Falsified when**: the new test fails, or its measured stack use exceeds 8 KiB.

**Tally**:
- run 47266381854 (`fix/test-flakes`): pass
- run 47287860410 (`fix/test-flakes`): pass
- run 47436042942 (`fix/test-flakes`): pass
- run 47445351108 (`master`): pass
- run 47445581645 (`fix/tab-close-leak`): pass
- run 47450702674 (`fix/toolbar-menu-dismiss`): pass
- run 47456078989 (`master`): pass
- run 47469420307 (`docs/release-1.1.0-notes`): pass
- run 47472537821 (`release/1.1.0`, packaging): pass
- run 47477264628 (`release/1.1.0`, attempt 1): pass
- run 47481903002 (`release/1.1.0`): pass
- run 47487064116 (`fix/memcheck-tuning`): pass
- run 47502046533 (`release/1.1.0`): pass
- run 47507167812 (`release/1.1.0`): pass
- run 47511289239 (`release/1.1.0`): pass
- run 47529582884 (`release/1.1.0`): pass
- run 47537963954 (`release/1.1.0`): pass
- run 47576500862 (`release/1.1.0, attempt 2`): pass
- run 47594412441 (`release/1.1.0`): pass
- run 47597318715 (`v1.1.0`): pass
- run 47600490841 (`merge/1.1.0`): pass
- run 47603439128 (`master`): pass
- run 47682960214 (`docs/release-1.1.0-followups`): pass
- run 47686343856 (`master`): pass
- run 47758269405 (`splash-rekey`): pass

## E. On Windows the editor's scrollbar slider sometimes goes missing after an edit

**Severity**: Low (the slider alone, occasionally, and the next scroll brings it back).

**Observed** (2026-10-01, Windows, GTK 4.22.4 gvsbuild, release build, edit-only mode,
`sdd/POLICY.md`, scripted Enter-then-scroll drive): after an Enter, the editor's overlay
scrollbar draws its trough but not its slider. 2 of 40 Enters with the repair below in
place, 7 of 40 without it; 0 of 40 with no edit. Scrolling brings it back, as does a resize.
`Trying to snapshot GtkGizmo … without a current allocation` is logged with or without the
repair, and macOS logs it too with the scrollbar still drawn, so the warning does not
discriminate.

**Cause**: GTK, still open upstream — GtkTextView changes its scroll range from inside
paint, which leaves the scrollbar a frame behind.
- Upstream bug: [GNOME/gtk#6057](https://gitlab.gnome.org/GNOME/gtk/-/issues/6057),
  "GtkTextView causes queue_allocate during snapshot", open since 2023-08-24 (state checked
  2026-10-23). Its reproducer is a bare `GtkTextView` in a `GtkScrolledWindow`: typing
  lines makes the scrollbars glitch and logs `Trying to snapshot GtkGizmo … without a
  current allocation`, the warning this editor logs, traced to
  `gtk_range_adjustment_changed` calling `gtk_widget_set_alloc_needed` during snapshot.
  The link is by symptom and code path: our Windows case has not been traced to that call
  in a debugger, and the warning alone does not discriminate (see Observed).
- Proposed fixes, all unmerged on 2026-10-23:
  [!5222](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/5222) (range: handle
  `GtkAdjustment::changed` at the next frame),
  [!5547](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/5547) (textview: don't
  validate during snapshot),
  [!6334](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/6334) (draft).

Linux on GTK 4.6 had a worse, separate defect (the scrollbar stayed undrawn until a resize,
24 of 25 Enters), fixed upstream in GTK 4.10 by
[!5564](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/5564) (merged 2023-02-28). The editor now hides and
re-shows its scrollbar after every scroll-range or position change
(`window::splitview::relink_vscrollbar_after_range_changes`), which ended the Linux defect
(0 of 30) and reduced this one. Not seen on macOS (0 of 20).

**Known cost of that repair, accepted**: the hide/show resets GTK's record that the pointer
is over the scrollbar, so with the pointer resting perfectly still on the scrollbar the
scrollbar now fades 1–2 s after each edit (Windows, 13 of 20) where it used to stay shown.
Any pointer motion brings it back. Judged negligible by the operator.

**Mitigation options**:
- Accept it until GTK fixes gtk#6057.
- Not an option: non-overlay scrollbars for the editor, as the preview has. Tried 2026-10-23 and
  rejected: the hide/show repair above leaves a classic scrollbar drawn but unclickable
  (no thumb drag, no trough click; Linux and Windows), and without the repair GTK 4.6
  stops drawing its slider after about 11 Enters. A fresh Windows harness also counted
  0 of 40 on the unchanged overlay scrollbar, so the 2-of-40 figure above has not been
  reproduced since.

## F. Every SVG is decoded by librsvg, which has a published use-after-free

**Severity**: High (a crafted SVG can corrupt memory on Linux wherever the interim screen
misses a route; a crash is the realistic worst case, code execution is not
ruled out).

**Report**: GHSA-wq5f-xc86-pv6w / CVE-2026-96889, fixed in librsvg **2.63.2**. Windows loads
2.63.2 (gvsbuild 2026.10.0) and the screen stands down there. Linux loads the distribution's: Ubuntu 22.04's 2.52.5 is "Not affected" per
Ubuntu's tracker (a vendor assessment we have not measured); other distributions are unassessed.
macOS from its bundle loads 2.63.2.

**Open because**: the librsvg Linux distributions ship is older than 2.63.2 (Ubuntu 26.04:
2.61.3). The interim
workaround — the XInclude screen ahead of every decode — is recorded, with every leak found in it
and what upstream must deliver to retire it, in [CVE.md](CVE.md) as **ScrSEC-1**. Read that entry
before changing the screen. The screen stands down by itself on a Linux whose librsvg reaches the floor; this entry
closes when ScrSEC-1 is marked Closed.

**Not measured**: the screen's premise that librsvg follows no non-`data:` reference without a
base URL (the loader is fed a stream with none) is read from librsvg's design.

## G. Split-mode live-reload tests sometimes find the editor short of where they parked it on Windows CI

**Severity**: Low (test-only; passed on a re-run of the failed job).

`window::outline_reload_tests` failed in split mode on Windows CI (run 38311458383 and once
before; editor top 0 or 70 where about 444 was parked) and three times in full macOS
pipelines (top 441 where 442 was expected). The tests waited for the views to go quiet,
which is not the same as the restore having landed.

**Candidate fix**: commit "Wait for the reload's restore to land instead of for the views
to go quiet, and turn animations off across the GTK suite" (on `fix/test-flakes`,
2026-12-04). Setup waits for the exact parked line; the check waits for a test-only count
of landed restores (`preview::restore_generation`). Windows passed the module 3 of 3.
Unconfirmed suspect in the app itself: the restore's `notify::upper` step can accept an
early clamp, and only the kick-off idle running after it lands the position.

**Trigger**: any pipeline run on CI completes.

**Counts**: runs whose Windows and macOS `execute` jobs both ran the GTK suite to completion.

**Fixed when**: 170 consecutive qualifying passes. **Review by**: 2026-12-20.

**Falsified when**: any `outline_reload_tests` failure, in particular a watchdog waiting on
`restore_generation` (that one also confirms the suspect above).

**Tally**:
- run 47266381854 (`fix/test-flakes`): pass
- run 47287860410 (`fix/test-flakes`): pass
- run 47436042942 (`fix/test-flakes`): pass
- run 47445351108 (`master`): pass
- run 47445581645 (`fix/tab-close-leak`): pass
- run 47450702674 (`fix/toolbar-menu-dismiss`): pass
- run 47456078989 (`master`): pass
- run 47469420307 (`docs/release-1.1.0-notes`): pass
- run 47472537821 (`release/1.1.0`, packaging): pass
- run 47477264628 (`release/1.1.0`, attempt 1): pass
- run 47481903002 (`release/1.1.0`): pass
- run 47487064116 (`fix/memcheck-tuning`): pass
- run 47502046533 (`release/1.1.0`): pass
- run 47507167812 (`release/1.1.0`): pass
- run 47511289239 (`release/1.1.0`): pass
- run 47529582884 (`release/1.1.0`): pass
- run 47576500862 (`release/1.1.0, attempt 2`): pass
- run 47594412441 (`release/1.1.0`): pass
- run 47597318715 (`v1.1.0`): pass
- run 47600490841 (`merge/1.1.0`): pass
- run 47603439128 (`master`): pass
- run 47682960214 (`docs/release-1.1.0-followups`): pass
- run 47686343856 (`master`): pass
- run 47758269405 (`splash-rekey`): pass

## H. A window restored squeezed keeps the squeezed sidebar split if grown late

**Severity**: Low (a layout preference is lost; no document content is affected).

**Observed** (2026-11-26, Linux, operator's X11/KDE session, GTK 4.6.9, v1.0.1 release
pass, MANUAL-TEST 20.21b): set a window's sidebar divider (outline over annotations), shrink
the window until a section stops shrinking, quit, relaunch. The window restores at its
squeezed size. Grown again within about 2 s, the divider returns to the chosen ratio. Left
about 15 s before growing, it keeps the squeezed position (divider at y 588 of 900 instead
of 707), and the next quit writes that fraction (`sidebar_split = 0.633`) over the chosen
one (0.785), so the choice is lost. 3 of 3 runs with the long wait, 0 of 3 with the short
one. The same shrink-and-grow inside one session, with no restart, restores correctly.
Reproduced on Windows (2026-11-26, GTK 4.24.1, twice: squeezed to 0.67, quit saved 0.78,
relaunched and grown to 900 px → divider stayed 0.67 and the next quit saved 0.6708) and on
macOS (same day: quit kept 0.6416, grown after relaunch → about 0.55, saved 0.5495). On both,
the same shrink-and-grow inside one session restores correctly, as on Linux.

**Suspected mechanism** (not measured): only a divider move the reader makes is stored, and
a move that arrives with a sidebar height change is taken for GTK's clamp. After a restore
at the squeezed size, something late — a deferred allocation or the session's own restore
pass settling — moves the divider without a height change in the same turn, so it reads as
the reader's and is stored.

**Mitigation options**:
- Find the late move (log every stored write with its cause on a restored, squeezed window)
  and exclude it the way the clamp is excluded.
- Store the reader's fraction only from the divider's own drag gesture, never from a
  position notify.
- Accept: the case needs a restart at a squeezed size and a wait before growing.

## J. A macOS lifecycle test's positive control sometimes reads the zoomed window as maximized

**Severity**: Low (test-only; passed on a re-run of the failed job).

`a_maximized_window_is_saved_maximized_while_a_sibling_is_full_screen` failed its positive
control five times (three on macOS CI, about 3 in 113 runs, and two local): it raced AppKit's
Space transition.

**Candidate fix**: commit "Prove the macOS zoom correction by driving the misread, not by racing AppKit for it" (on `fix/test-flakes`, 2026-12-04). The decision is
`winplace::geom::zoomed_at_capture`, unit-tested on every platform; the GTK test
`a_maximized_window_is_saved_maximized_when_the_platform_misreports_it` fakes the misreport
through a test-only seam, so no CI test waits on a Space; the real misreport is MANUAL-TEST
15.10m.

**Trigger**: any pipeline run on CI completes.

**Counts**: runs whose macOS `execute` job ran the GTK suite to completion.

**Fixed when**: 115 consecutive qualifying passes. **Review by**: 2026-12-20.

**Falsified when**: either lifecycle test about a zoomed or full-screen window fails.

**Tally**:
- run 47266381854 (`fix/test-flakes`): pass
- run 47287860410 (`fix/test-flakes`): pass
- run 47436042942 (`fix/test-flakes`): pass
- run 47445351108 (`master`): pass
- run 47445581645 (`fix/tab-close-leak`): pass
- run 47450702674 (`fix/toolbar-menu-dismiss`): pass
- run 47456078989 (`master`): pass
- run 47469420307 (`docs/release-1.1.0-notes`): pass
- run 47472537821 (`release/1.1.0`, packaging): pass
- run 47477264628 (`release/1.1.0`, attempt 1): pass
- run 47481903002 (`release/1.1.0`): pass
- run 47487064116 (`fix/memcheck-tuning`): pass
- run 47502046533 (`release/1.1.0`): pass
- run 47507167812 (`release/1.1.0`): pass
- run 47511289239 (`release/1.1.0`): pass
- run 47529582884 (`release/1.1.0`): pass
- run 47576500862 (`release/1.1.0, attempt 2`): pass
- run 47594412441 (`release/1.1.0`): pass
- run 47597318715 (`v1.1.0`): pass
- run 47600490841 (`merge/1.1.0`): pass
- run 47603439128 (`master`): pass
- run 47682960214 (`docs/release-1.1.0-followups`): pass
- run 47686343856 (`master`): pass
- run 47758269405 (`splash-rekey`): pass

## I. Closing a full-screen window logs a frame-clock critical on macOS

**Severity**: Low (one critical per window closed; nothing visible, the session saves
correctly).

**Observed** (2026-10-27, `mac` seat). macOS, Quartz, GTK 4.22.4 and again on 4.24.1.
Closing a full-screen window logs `Gdk-CRITICAL gdk_surface_request_layout: assertion
'frame_clock' failed`: at File ▸ Exit (2 of 2 on 4.24.1) and on ⌘W with no quit (1 of 1).
With no full-screen window, 0 of 2. Linux (GTK 4.6.9) 0 of 3; Windows (GTK 4.22.4) none.

**Cause** (backtrace under `G_DEBUG=fatal-criticals`, 4.24.1). `gtk_window_close` destroys
the surface (`gtk_window_unrealize` → `gdk_surface_destroy`, which drops the frame clock).
AppKit then runs its own exit-full-screen transition on the closing `NSWindow`
(`_NSExitFullScreenTransitionController setupWindowForAfterFullScreenExit`), which sets
the frame; `-[GdkMacosWindow windowDidResize:]` calls `gdk_surface_request_layout` on the
dead surface without checking that it is destroyed. No app frames are on the path besides
the ordinary `close` (`window::lifecycle::quit_all_windows`,
`window::tabs::lifecycle::close_active_tab`); `platform/mac/fullscreen.rs` and
`winplace::macos::watch` are not involved.

**Worse when the surface is already freed.** On macOS CI (GTK 4.24.1) the GTK suite
closed a full-screen window and started the next case at once; the late callback then hit
a finalized surface (`GDK_IS_MACOS_SURFACE (self)` criticals) and once crashed the suite
with SIGSEGV. The suite now leaves full screen before destroying such a window. In the
app the surface outlived the callback in every sample (10 ⌘W cycles under
`MallocScribble=1`, one machine: 0 crashes), so no production crash has been seen, but it
is not ruled out.

**Upstream evidence** (checked 2026-11-23, GNOME GitLab API, by reading the source): GTK
main's `-[GdkMacosWindow windowDidResize:]` (`gdk/macos/GdkMacosWindow.c`) still checks only
`GDK_IS_MACOS_TOPLEVEL_SURFACE`, and `windowDidMove:` has no destroyed check either. No
ticket or merge request matches; the nearest,
[gtk!8493](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/8493) ("macos: fix crash when
unfullscreening windows", merged), guards only the toolbar update. A ticket is drafted for
the operator to file.

**Fix**: upstream, a destroyed-surface guard in `windowDidResize:`. An app-side workaround
(leaving full screen before closing) would add AppKit's exit animation to every close of a
full-screen window, a visible cost for a log line; it has not been tried.

## K. The GTK suite on CI intermittently dies on a finalized-object ref

**Severity**: Medium (test-only, but two of six macOS CI runs on near-identical trees; each
costs a re-run of the gate, and a release gate that goes red one time in three is a
gate nobody trusts).

**Symptom**: on macOS CI, packaging dry run 42970152472 on the merge of
`feature/release-procedure` (2026-11-11), in
`gtk_suite::window::scrollsync::gtk_integration_tests::repeated_view_mode_round_trips_do_not_walk_the_reading_position`:
`(process:42279): GLib-GObject-CRITICAL **: object_ref: assertion '!object_already_finalized' failed`
then `FAILED (killed by signal 11)`. The test immediately before it in the same thread,
`repeated_edit_round_trips_do_not_walk_the_reading_position_either`, logged
`gdk_frame_timings_presented() called on skipped frame` and passed. 798 other tests passed.

**Second sighting** (2026-11-12, push run 43137305088 on the release branch after the
notices fixes): `gtk_suite::window::livepreview::gtk_integration_tests::a_control_whose_identity_the_document_repeats_toggles_neither_block`,
same critical, same signal, 798 others passed; green on re-run. Two unrelated tests, so
the holder is not in either test — it is in what both exercise: a window built, driven
and torn down inside one process that has already done the same for that module's earlier
tests (`gtk_suite` runs each module in a child process of its own, so the history that
matters is the module's, not the suite's). The runner's
GTK is Homebrew 4.24.1, the same version the Mac seat's 0-of-43 was measured on.

**Third sighting** (2026-11-26, push run 45876516033 on `release/1.0.1`, runner GTK 4.24.2):
`gtk_suite::window::find::bartests::a_scoped_replace_all_is_one_undo_step`, same critical,
then `FAILED (killed by signal 11)`; 891 others passed and the failed job passed on re-run.
Its tree's two parents had each passed macOS on their own branches. A third unrelated
`window::` test, so the holder is still in the shared window build-and-teardown.

**First sighting on Linux** (2026-11-26, run 45876597815 attempt 1, the merge of two v1.0.1
fixes onto master, in the coverage pass of the GTK suite, GTK 4.6.9):
`gtk_suite::window::editbar::focusgate::gtk_integration_tests::switching_back_to_a_tab_whose_editor_had_focus_keeps_format_enabled`
logged the same `object_ref: assertion '!object_already_finalized' failed` and was
`killed by signal 6`; 887 others passed, and the failed job passed on re-run. The same test
passed in the plain (non-coverage) pass of that very run. So this is **not macOS-specific**:
two platforms, two GTK lines (4.6.9 and 4.24.x), four unrelated `window::` tests.

**Fourth sighting** (2026-12-01, push run 46554135343 on `feat/find-seed-selection`, a
change touching only the find bar, macOS execute job):
`gtk_suite::window::lifecycle::tests::a_window_maximized_then_unmaximized_is_saved_plain_beside_a_full_screen_sibling`
logged the same critical, then `FAILED (killed by signal 11)`; 929 others passed. A fifth
unrelated `window::` test. The run uploaded no crash report, since the pipeline collected none on
macOS then. It does now: a failed macOS execute job uploads the crash reports written during
the run as the `crash-reports-macos` artifact (kept 30 days), which is where the next
sighting's culprit will be.

**What is known**: the same tree passed macOS in push run 42966560560 minutes earlier and in
42963000129 (the branch head it merged, identical tree) before that, so it is intermittent. A finalized-object
`ref` followed by a segfault is a dangling GObject pointer, not a timing miss: something in the
window-mode round trip (`round_trip(&window, "split")` — the split pane mounted and unmounted
four times) still holds a widget the previous trip finalised. Not reproduced anywhere else; no
report from Linux or Windows CI.

**Tried** (before 2026-12-04): the Mac seat looped the `scrollsync` module ×40 and the
`window::` group ×3 under load with `G_DEBUG=fatal-criticals` and `MallocScribble=1`, then
the whole `gtk_suite` in CI's order three times (about 2.5 hours): 0 criticals, 0 crashes.
Not reproducible locally.

**Detection in place** (2026-12-04; no fix yet, so not Monitored): every `window::` test
now ends with the teardown barrier (`src/window/testkit.rs`), which fails a test that leaves
a window, tab, view or idle alive and names it; and a weekly memory-checker run of the GTK
suite on Linux CI (`.github/workflows/memcheck.yml`) reports any read of freed memory with
its stack.

**Next step**: when it fires next (CI, the barrier, or the memory checker), keep the run's
log and the child's crash report, which name the holder. If it points at a closure or idle
captured across a window teardown, that is an application defect (CAM § handlers on
continuously firing signals) and this entry becomes Production scope.

## L. The XInclude screen's linear-time test sometimes fails under coverage

**Severity**: Low (test-only; passed on re-run and in the plain test pass).

The old guard timed the screen at a quarter of the cap and at the cap and compared the two.
Under coverage instrumentation it failed three times (two CI runs of 113 completed between
2026-11-26 and 2026-12-04, plus one local pipeline run), reading about 11× where it allows
9×. A real quadratic would have failed the plain pass as well, and never did.

**Candidate fix**: commit "Prove the XInclude screen linear by counting the positions it
examines, not by timing it" (2026-12-04). The guard is now
`imagedecode::xinclude::tests::cap_sized_runs_of_declarations_are_screened_in_linear_work`,
which counts examined byte positions instead of timing, so its verdict cannot depend on load.

**Trigger**: any pipeline run on CI completes, on any branch.

**Counts**: only runs whose Linux `execute` job ran the coverage step to completion; cancelled
runs and runs that stopped before coverage do not count.

**Fixed when**: 170 consecutive qualifying passes (three times the 1-in-57 baseline).
**Review by**: 2026-12-20 (about 14 runs a day).

**Falsified when**: the new test fails on code that has not changed the screen's scans.

**Also seen** (run 47477264628 attempt 1, 2026-12-04, Linux coverage pass): the sibling
wall-clock guard `imagedecode::xinclude::tests::many_commas_leading_a_signature_are_bounded_by_the_budget`
overran its wall-clock bound (`src/imagedecode/xinclude/tests.rs`), on a commit that did not touch
the screen; it passed in the plain passes of the same run. Same class as the old guard: a
timed verdict under coverage. The counting guard above passed in the same run. Seen again
in run 47481903002 (`release/1.1.0`, coverage pass, 7 s bound), same pattern.

**Tally**:
- run 47258540657 (`fix/test-flakes`): pass
- run 47266381854 (`fix/test-flakes`): pass
- run 47287860410 (`fix/test-flakes`): pass
- run 47436042942 (`fix/test-flakes`): pass
- run 47445351108 (`master`): pass
- run 47445581645 (`fix/tab-close-leak`): pass
- run 47450702674 (`fix/toolbar-menu-dismiss`): pass
- run 47456078989 (`master`): pass
- run 47469420307 (`docs/release-1.1.0-notes`): pass
- run 47472537821 (`release/1.1.0`, packaging): pass
- run 47477264628 (`release/1.1.0`, attempt 1): pass
- run 47481903002 (`release/1.1.0`): pass (the wall-clock sibling failed; see Also seen)
- run 47487064116 (`fix/memcheck-tuning`): pass
- run 47502046533 (`release/1.1.0`): pass
- run 47507167812 (`release/1.1.0`): pass
- run 47511289239 (`release/1.1.0`): pass
- run 47529582884 (`release/1.1.0`): pass
- run 47537963954 (`release/1.1.0`): pass
- run 47576500862 (`release/1.1.0, attempt 2`): pass
- run 47594412441 (`release/1.1.0`): pass
- run 47597318715 (`v1.1.0`): pass
- run 47600490841 (`merge/1.1.0`): pass
- run 47603439128 (`master`): pass
- run 47682960214 (`docs/release-1.1.0-followups`): pass
- run 47686343856 (`master`): pass
- run 47758269405 (`splash-rekey`): pass

## M. On macOS, clicking a toolbar menu check item's label dismisses the menu instead of toggling it

**Severity**: Medium (the setting can still be toggled by clicking the box; the label, the
larger target, silently fails).

**Observed** (2026-12-04, operator, macOS, GTK 4.24.1, not full screen): right-click the
button toolbar, click the **Split** check item on its label: the menu closes and nothing
toggles. Twice. With the pointer directly over the check box, the click toggles Split on.
Intermittent: the operator reproduced it only once more in later attempts.
Menu built in `src/window/toolbarmenu.rs`.

**Measured** (2026-12-04, `mac` seat, debug build, idle machine, synthetic clicks through
the HID path). The menu is a plain `GtkPopover` of `GtkCheckButton`s, and each button's own
click gesture covers its label, so label and box are one target: 49 of 49 label presses
toggled. Pointer drift of up to 40 pt between press and release still toggled (12 of 12).
A left press arriving **0 ms** after the right-click's release closed the menu without
toggling, 5 of 5, which matches the report: the press reaches the main window before the
popover is mapped, and autohide closes it. From about 8 ms on, 38 of 38 toggled. A human
cannot click that fast on an idle machine, so the likely cause is a delayed map on a busy
main loop. The reporting instance was the installed 1.1.0, running about 27 hours. Unverified.

Not a busy moment: the operator's machine was idle when it happened.

**Ruled out** (2026-12-04, `mac` seat, synthetic clicks, 3 runs each): the menu opening under a
held right button. GTK 4.24.1 treats a press on an autohide popup whose pointer has not
entered it as an outside click: it hides the popup and drops the press before any widget
sees it (`gdk/gdksurface.c`, `check_autohide`; `has_pointer` is set only by an enter, and
GDK-macOS drops crossings during the right button's implicit grab). That matched the report,
but held-open-then-click toggled 6 of 6. Synthetic events may not exercise AppKit's tracking
areas as a real mouse does, so it cannot be reproduced by the seat.

**Evidence wanted**: the operator runs a diagnostic build from branch
`fix/toolbar-menu-dismiss`, launched with
`RUST_LOG=warn,scribobulate::window::contextmenu=debug` and stderr to a file. Each menu close
logs its time since popup, when its surface mapped, and the last press on the menu and on
its window. A swallowed click shows as "no press on the menu; no press on its window".

**Mitigation options** (from the cause above, unproven against this report): open the menu
on the right button's release, not its press; or make the menu non-autohide and close it on
outside presses ourselves (more code, loses the popover's grab).

**Not yet checked**: Linux and Windows.


## N. The editor's syntax colours do not follow a live macOS appearance switch

**Severity**: Low (colours are correct after a relaunch).

**Observed** (2026-11-26, macOS, v1.0.1 release pass, MANUAL-TEST 4.2a): switching macOS
between light and dark while the app runs flips the window's title bar, but the editor's
syntax colours stay those of the appearance it was launched under. Launched under the new
appearance, they are correct. Linux and Windows not yet checked for the same live switch;
Windows' 4.2a pass flipped the app mode and found the colours correct, which suggests the
macOS appearance notification is the path that misses the editor.

**Mitigation options**:
- Find where the editor's style scheme is chosen and make it follow the same appearance
  signal the title bar does.


## O. Back from a search returns to a table's top after a scrollbar drag, with history already recorded

**Severity**: Low (the reader lands somewhere other than where they left off; nothing is lost).

**Observed** (2026-12-05, Linux, private Xvfb, GTK 4.6.9, a v1.1.0 release candidate):
on a copy of `sdd/TDD.md` in Preview where earlier search-and-Back rounds had already
recorded history, drag the scrollbar thumb about 30 px down from the contents table's top
so §2.4 is at the top. Ctrl+F `navigation`, Enter, Find Next, Back, Back: the view goes to
the contents table's top, not §2.4. 3 of 3 attempts, one with a 25 s wait before searching.
Not reproduced from a fresh document (the same drag returned to §2.4, 1 of 1), nor after
far wheel scrolls (150 and 40 clicks). Found during gate 8 re-tests; TDD 23.16 itself
passes on all three platforms.

**Mechanism**: not isolated. The departure position recorded for the search, or the
reading line it is read from, appears stale after a scrollbar drag once history exists.
macOS and Windows have not been driven.

**Decision** (operator, 2026-12-05): deferred past v1.1.0.

## P. The keymap notice goes to the first window built, not the frontmost one

**Severity**: Low (the log still has it).

With several windows restored, a keymap problem's notice ("Keymap moved 1 shortcut; see the log.") appears on the first window built, which may sit behind the frontmost, and lasts about 3 seconds, so a reader can miss it.

**Observed**: Observed (2026-12-05, macOS, v1.1.0 candidates, TDD 28.2a and 28.5): with eight restored windows the notice went to `annotations.md` on one launch and `kb.md` on the other; on the second launch `annotations.md` was frontmost, so the notice sat on a window behind it. Only capturing each window by id caught it. Seen on Mac; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## Q. The keymap log names shortcuts and commands in GTK's terms

**Severity**: Low (wording).

The keymap's log lines write keys as GTK accelerators (`<Control>s`, `<Shift><Meta>j`) and commands by action id (`win.save`), not as the reader wrote them in `keymap.toml` (`Ctrl+S`) or as menus label them (Save).

**Observed**: Observed (2026-12-05, v1.1.0 candidates, TDD 28.2a and 28.5): Linux logged `<Control>s now invokes "win.reload" and no longer "win.save"`; macOS logged `<Meta>s` and spelt a duplicated `Shift+Cmd+J` as `<Shift><Meta>j`. The macOS tester also reported `<` and `>` written as entities in one reading of the log; not reproduced since. Seen on Linux and macOS; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## R. The macOS Keyboard Shortcuts window spells modifiers as words beside ⌘

**Severity**: Low (cosmetic).

On macOS the Keyboard Shortcuts window writes Shift, Ctrl and Alt as words next to a ⌘ symbol (`Ctrl + ⌘ + F`), where macOS menus use ⇧, ⌃ and ⌥ and say Option.

**Observed**: Observed (2026-12-05, macOS, TDD 28.1, 16.2 and 7.30). The menus themselves show the glyphs correctly. Seen on Mac; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## S. The preview's source map is named after only its first use

**Severity**: Low (naming debt; no behaviour).

The map from preview positions back to Markdown source was built for copy-as-Markdown and named
for it (`copymap.rs`, `CopyTree`, the per-cell `CELL_COPYMAP`). Annotations, suggested edits and
Focus Here now resolve preview selections through it too, so the name misleads.

**Decided** (operator, 2026-12-04): rename it to **source map**, after the test-flake work lands,
on its own branch, as one rename commit.

**Blast radius**: ~330 code mentions in ~40 files, plus the module and its tests (a file move);
the `src/copymap.rs` line in `scripts/coverage.scope` (the coverage gate breaks if it is missed);
comments in the `xtask` lint; TECH.md's two rows; prose in eight ANTI-PATTERNS entries;
MANUAL-TEST and one fixture's wording. Nothing user-visible, persisted or platform-specific;
the pipeline alone ratifies it.
## T. A suggestion card has an empty gap above its buttons and runs past a short window

**Severity**: Low (layout).

A suggested edit's card has a tall empty gap above its buttons, and a card listing three suggestions is taller than a 752-pt window, so it scrolls.

**Observed**: Observed (2026-12-05, macOS, v1.1.0 group 1 on `annotations.md`). Seen on macOS; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## U. The suggestion card widens while its refusal message shows

**Severity**: Low (layout).

Saving a suggestion that contains its own closer (`a~~}b`) shows a refusal message, and the card grows wider to fit it; on macOS the message is clipped at the card's edge instead.

**Observed**: Observed (2026-12-05, TDD 17.78): Linux, the card's left edge moved from 504 to 419 px; Windows, 338 to 397 px wide; macOS, the message's right end clipped. Seen on Linux, Windows and macOS; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## V. A cancelled Open panel on macOS lingers and swallows the first ⌘Q

**Severity**: Low (a second ⌘Q works).

After File ▸ Open is cancelled, the native panel can linger, and the next ⌘Q does nothing; the app quits on a second ⌘Q and logs a GDK frame-clock assertion.

**Observed**: Observed once (2026-12-05, macOS, during TDD 15.10f). Not reproduced or traced; the assertion may be issue I's. Seen on macOS; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## W. Double-clicking a word in a preview table cell selects two words

**Severity**: Low.

A double-click on a word inside a table cell in the preview selects that word and the next.

**Observed**: Observed (2026-12-05, macOS, v1.1.0 group 2). Not reproduced or traced. Seen on macOS; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## X. The Replace and Edit Suggestion fields open with their text unselected

**Severity**: Low.

Opening Replace or Edit Suggestion puts the caret in a field holding the current text without selecting it, so typing adds to the text rather than replacing it (`sat` then typing `lay` gives `satlay`).

**Observed**: Observed (2026-12-05, Linux, TDD 17.79). Seen on Linux; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## Y. The selection pop-up stays visible behind menus

**Severity**: Low (cosmetic).

With text selected, the selection's pop-up stays drawn behind an open context menu or the Edit menu.

**Observed**: Observed (2026-12-05, Linux). Seen on Linux; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## Z. The reading-theme drop-down shows a multicolour icon

**Severity**: Low (cosmetic).

The reading-theme drop-down ("System") shows a multicolour icon in light and dark, where every other control's icon is a monochrome symbolic glyph (TDD 9.31).

**Observed**: Observed (2026-12-05, Linux). Seen on Linux; not checked elsewhere.

**Cause** (measured 2026-12-07, Linux, Adwaita light and dark): not an icon. It is the System theme's picker `symbol` (🪟, a colour emoji, from `data/themes.toml`), which `theme_button_label` writes into the toolbar button's label through `Themes::chooser_label`. TDD 18.1 and SCHEMA § `symbol` specify that symbol, so a change is a rubric decision, not a lookup fix.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## AA. Clicking highlighted text in the preview does not open its card

**Severity**: Low.

In the preview, clicking an annotation's highlighted text does nothing; only its margin marker opens the card. Possibly by design; no rubric says either way.

**Observed**: Observed (2026-12-05, Linux). Seen on Linux; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## AB. The 1435-pt first window is unmeasured on small MacBook Air screens

**Severity**: Low (unmeasured).

A new window opens 1435 pt wide. On a 1280- or 1440-pt-wide MacBook Air screen that is the whole screen or more, and a window built at the screen's width can read as zoomed and ignore resizes (seen on 1024-px CI screens).

**Observed**: Measured only on a 1728-pt screen (2026-12-05), where it opens 1435 × 752 and is not zoomed. Seen on macOS; not checked elsewhere.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## AC. The zoom toolbar icons are filled squares

**Severity**: Low (cosmetic).

Zoom In, Reset Zoom and Zoom Out draw as filled rounded squares, heavier than the thin line glyphs beside them; they still recolour under a dark desktop, so they are symbolic. The icons come from the host or bundled Adwaita theme.

**Observed**: Observed (2026-12-05, TDD 9.31) on Windows and on Linux with the host Adwaita. Seen on Windows and Linux; not checked elsewhere.

**Cause** (measured 2026-12-07, Linux): Adwaita's own `zoom-in`, `zoom-original` and `zoom-out` `-symbolic` art (Adwaita 41 and 43 checked; older Adwaita drew magnifiers, Breeze draws line art) is a filled rounded rectangle with the glyph cut out. The names resolve and recolour correctly. Bundling art under the same names does nothing where Adwaita is installed, because the host theme wins (GTK4Rs/AP-102); a fix needs new art under app-owned names, or the stock `list-add`/`list-remove` glyphs for In and Out only.

**Filed** 2026-12-06 from v1.1.0 release testing; not scheduled.

## CLSD-02. A paragraph that mixes fonts lays out wider than the wrap width it was given

**Status**: Closed (no public API at the GTK 4.6 floor makes the layout report a width the
wrap budget respects; the two reachable correctives both cost more than the defect)

**Platform**: Any — the mechanism is Pango's line-extent accounting, not a backend's. Only
Linux/GTK 4.6.9 was measured; font metrics differ per platform, so *which* window widths
exhibit it will differ, not *whether* it can.

A `GtkTextTag` that changes the font FAMILY over a character range — in this project, every
inline-code span — splits the paragraph into separate Pango items at the tag boundary. A space
that lands on a wrap point is granted for free by the break logic (`find_break_extra_width`),
but the routine that collapses that hanging space afterwards (`zero_line_final_space`) is keyed
on the last run's last glyph, which is a different object once the items are split. The space
therefore stays, sitting a few pixels past the wrap width, and `GtkTextLayout` reports the
line's LOGICAL extent — hanging space included — as the layout width. That becomes
`hadjustment.upper`, which exceeds `page_size`, which summons the Automatic horizontal
scrollbar, whose appearance and disappearance re-arms the width↔height-for-width churn that
leaves the preview stuck blank until a manual resize (GTK4Rs/AP-22, GTK4Rs/AP-23).

MEASURED (GTK 4.6.9, gtk4-rs 0.10, X11/Xvfb, `#[gtktest::test]`, this repository's own
`sdd/ANTI-PATTERNS.md` as the corpus): a sweep of 41 window widths (600–1000 step 10) at zoom
1.0 found 2 widths over-wide, by 5px and 7px. Isolation is decisive in both directions —
removing ONLY the tag's `set_family` takes the overflow to zero at every width and zoom tried;
removing ONLY the tag's `set_wrap_mode` changes nothing (wrap mode is a paragraph attribute
taken from the view, so a character-range tag never alters it), and the tag's background does
not participate in width.

Impact is narrow and real: on roughly 5% of window widths for a code-dense document the reader
gets a horizontal scrollbar it cannot use and a pane that intermittently blanks while
scrolling. It is invisible at every other width.

**Upstream ticket**: none for this case. GNOME/pango issues searched 2026-10-23 for
`zero_line_final_space`, trailing and hanging space width. Two closed tickets concern
trailing spaces but not a space left hanging where a font change splits the items:
[pango#646](https://gitlab.gnome.org/GNOME/pango/-/issues/646) and
[pango#243](https://gitlab.gnome.org/GNOME/pango/-/issues/243). Not filed: a filing publishes under the operator's identity, and no seat holds GNOME GitLab credentials, so it waits on the operator.
The evidence that the defect is Pango's is the isolation measurement above and the two
Pango functions named in it.

**What walls each exit** — recorded so the dead ends are not re-explored:

- **Reserve slack in the wrap budget** (extra `right_margin`, CSS padding, or the private
  `gtk_text_layout_set_screen_width`) — REFUTED BY MEASUREMENT, not by argument. Any change to
  the wrap budget moves the breakpoint, so the failure RELOCATES rather than clearing: the same
  41-width sweep failed at exactly 2 widths with 0px, 8px and 16px of extra right margin, only
  at different widths each time. A single-width control cannot see this, and reads as a fix.
- **Derive the slack from the fonts' space advances** — the quantity does not exist. The hang is
  however much of the granted glyph sits past the wrap point plus accumulated shaping error at
  the item seams plus the layout's `ceil`, not a glyph metric: measured hangs of 4px and 6px
  against a body space of 3px and a code space of 8px. Any constant is a guess, and it would
  relocate anyway per the point above.
- **Clamp `hadjustment.upper` down to `page_size` when the excess is below a threshold**, from a
  `size_allocate` override after chaining up. This one WOULD close the invariant without
  relocating, and does not re-arm the churn. Declined: it is a symptom gate, not a wrap fix; the
  threshold can only ever be an observed bound from a width sweep rather than a derived
  quantity; and because the hang is not always pure whitespace it may clip 1–3px off a real
  glyph — trading a rare scrollbar for rare silent truncation of the reader's text.
- **Drop the monospace family on inline code** — removes the trigger completely and is the
  positive control that proves the mechanism. Declined: inline code reading as code is the
  product, so this trades a rare layout defect for a permanent, universal regression in what the
  reader sees.
- **`hscrollbar_policy = Never`** — banned outright and independently of this entry: it makes
  `GtkScrolledWindow` adopt the child's minimum width and ratchet, so the window can no longer
  shrink to fit (GTK4Rs/AP-139).

**Mitigation options**:
- Accept the limitation (chosen). A reader who hits it can resize the window a little; the
  defect is a property of the width, so any nearby width clears it.
- Revisit if the toolkit floor rises — this was checked against GTK 4.12 and the width
  computation is unchanged, so a fix would have to come from Pango's collapse logic rather than
  from GTK.
- Revisit if the clamp above stops being a symptom gate — if a way appears to distinguish a
  hanging space from a clipped glyph, the clamp becomes safe and this reopens.

## CLSD-04. In fullscreen on macOS, a click during the transition animation is never delivered

**Status**: Closed (no repair of ours is reachable). Kept so the
investigation is not run a second time.

**The report**: on the macOS build in fullscreen, clicking a toolbar button did nothing and
a second click was needed; the menu bar behaved the same way, and a toolbar button appeared
to activate on the wasted click.

**All three parts are accounted for, and none is a defect in this project or in GTK.**

- **The wasted toolbar click is AppKit's animation blocking its own input.** Measured as a
  timing sweep from the zoom button's mouse-up to the test click, real input throughout, no
  synthetic pointer placement: 0 ms, 100 ms and 250 ms all fail **silently** — the click
  never reaches GTK at all, invisible even to window-level instrumentation — while 500 ms,
  1 s and 2 s all work. The boundary matches an ordinary `NSWindow` fullscreen transition's
  duration. Every Cocoa application has this; a reader who hits the green button and reaches
  straight for a toolbar command is clicking inside that window.
- **The menu bar needing two clicks is macOS auto-hiding it in fullscreen**: a cold click at
  the top edge is spent on the reveal.
- **The phantom activation was a keyboard focus ring**, which in a screenshot is
  indistinguishable from a button that was just pressed. Confirmed by Escape moving the ring
  with no click involved. Assert on whether an action fires, never on what a screenshot
  looks like.

**A genuine toolkit defect was found on the way and is NOT this.** After a fullscreen
transition has fully settled, placing the pointer with `CGWarpMouseCursorPosition` — which
moves the cursor without posting a motion event — and then clicking makes the first click
skip the picked widget's own controllers entirely, while an ancestor's capture-phase gesture
still sees it and `pick()` resolves correctly. Reproducible with zero application code on
GTK 4.22.4 / macOS 27.0; `probes/macos-fullscreen-first-click.c` holds the measurement. No
mouse or trackpad gesture teleports a cursor, so no user meets it — it is recorded as an
upstream curiosity, not as this entry's subject.

**Dead ends, each closed by measurement, and not to be revisited**: a coordinate-space or
title-bar-origin offset; the macOS behaviour where the click that activates an inactive
window is not delivered; lost or mis-picked input; a stale implicit grab; this project's own
macOS pointer-crossing seam; a disabled action or insensitive widget; and any
ours-versus-upstream asymmetry — both binaries agree once entry and pointer arrival are held
constant. Returning to a fullscreen Space from another application is also clean.

**Linux and Windows have not been checked**, so the `Mac` narrowing is provisional — the
register's rule is that behaviour seen on one platform is not platform-specific until a
peer seat looks.

## CLSD-05. Syntax highlighting depends on `bincode` 1.3, which RustSec marks unmaintained

**Status**: Closed (the fix is syntect's to make, not ours; there is nothing to patch —
the advisory is informational, the crate is finished, and the only bytes it decodes are
compiled into the executable).

`syntect` 5.3.0 — the latest release, 2025-09-27 — deserialises its bundled syntax and
theme dumps with `bincode` 1.3.3 behind its `dump-load` feature, which this application
needs: every syntax set it highlights with (`syntect`'s own and `two-face`'s) is a
prebuilt dump embedded in the binary. RustSec advisory
[RUSTSEC-2025-0141](https://rustsec.org/advisories/RUSTSEC-2025-0141) (2025-12-16) is
*informational: unmaintained* — the bincode team has ceased development and states that
1.3.3 is complete and needs no updates. There is no vulnerability and no patched version.

**Upstream**: [trishume/syntect#623](https://github.com/trishume/syntect/issues/623)
"`bincode` is unmaintained" (open, last activity 2026-04-04, checked 2026-11-10) and
[#606](https://github.com/trishume/syntect/issues/606) "Replacement for bincode as a
dep?" (open). Linked by the advisory's own package name and `cargo tree -i bincode`,
which shows `syntect` as its only dependant. The fix is syntect's: a release whose dump
format uses a maintained codec.

**Exposure**: none from a user's document. The only bytes `bincode` ever decodes here
are the dumps compiled into the executable; a document, image or theme file never
reaches it. The release procedure records this as a waiver (`deny.toml`'s ignore entry
cites this number) so the advisory check stays green on purpose rather than by
suppression.

**Why it's closed**: every exit runs through syntect. Replacing bincode ourselves means
forking syntect or regenerating its dump format with another codec — a maintained copy
of an upstream crate, which is a different project. Dropping `dump-load` means compiling
the syntax definitions at start-up (`yaml-load`), which brings back the `yaml-rust`
advisory the shipped graph was just cleared of and costs seconds per launch. Leaving
syntax highlighting out is not the product. With no vulnerability to patch, waiting on
upstream costs nothing. When a syntect release is off bincode 1, take it and delete this
entry and the `deny.toml` ignore in the same change.

## CLSD-06. On Windows, the process outlives Quit while the shell finishes a network browse

**Status**: Closed (the wait is Windows tearing down a thread the shell owns, after the app
has exited; nothing the app or GTK's native chooser exposes stops it).

Measured on Windows with a release build of the 1.0.0 platform pass, fresh state, debug
log, three runs per shape: Quit (WM_CLOSE or `app.quit`) reaches `ExitProcess` in ≤ 0.2 s
and the process is gone in ≤ 0.25 s, including with 16 heavy documents, a remote image, a
UNC document and the installed 1.0.0 build. After the native file dialog has been used,
one thread survives `ExitProcess`: a shell threadpool thread from the dialog's Network
node, blocked in `NtDeviceIoControlFile ← NetServerEnum ← NPOpenEnum ←
WNetRestoreAllConnectionsW ← fdWNet`. Windows cannot finish terminating the process until
that I/O completes or is cancelled: ~1.1 s on the measuring VM, where `NetServerEnum`
alone takes 16.7 s and fails with 6118. On a network where the cancel is slow, or a mapped
drive's restore is stuck in an SMB connect, the same mechanism plausibly gives the 20–30 s
the 1.0.0 dry run saw (inferred; not reproduced). The session bus name is released
throughout, so a relaunch never reaches the dying process. The only lever, stopping
`IFileDialog` from enumerating the network, is not exposed by GTK's native chooser, and
`FOS_HIDEPINNEDPLACES` would strip the whole navigation pane. Time an exit by waiting on
the process handle: `GetExitCodeProcess` is set at `ExitProcess`, before thread teardown.

## CLSD-07. Typing over a selection takes two undos

**Status**: Closed (GTK's deliberate design; the operator ruled to leave it, 2026-11-17).

**Platform**: Any. It was measured on Linux with GTK 4.6.9, and the code is GTK's own, shared by every
backend.

Select two or more characters in the editor and type one: Ctrl+Z restores the selection's
deletion and the typed character as two steps. A plain `GtkTextView`, and a bare
`GtkSourceView` buffer and view with none of the app's wiring, behave the same: one
`buf.undo()` after the replacement leaves `" world\n"` where `"hello world\n"` was.
`gtk_text_view_commit_text` (gtktextview.c, GTK 4.6.9) ends and reopens the user action
after deleting a selection longer than one character. Its own comment says that is so
there are two undo operations. The event trace is `begin, delete, end, begin, insert,
end`. A one-character selection stays one step.

**Why not fixed**: the only app-side route overrides GTK's design. It would open an undo
group from a capture-phase key controller when a printable key arrives over a selection,
and close it on an idle, holding the group open across a main-loop turn, and it would do
nothing for input-method composition. Reopen only if GTK changes the behaviour, or if a
route appears that also covers composition.

## CLSD-08. After an update on macOS the app waits on a Documents folder prompt

**Status**: Closed (macOS privacy control on an ad-hoc signed app; the operator ruled it
outside the app's control, 2026-12-04).

**Platform**: Mac. Seen installing the v1.1.0 candidate over a running v1.1.0 install.

Launch an updated copy whose saved session holds a document under `~/Documents`: macOS
asks *"“Scribobulate.app” would like to access files in your Documents folder"* [Don't
Allow | Allow] before the file can be read. The read blocks on the main thread until the
prompt is answered, so the window does not respond (a quit times out) until then. The
grant is keyed to the code signature; an ad-hoc signature changes with every build, so
every update asks again.

**Why not fixed**: the prompt is macOS's (TCC), and the app can neither answer nor
pre-empt it. A stable grant needs a stable signing identity — the Developer ID signature
whose absence `packaging/macos/README.md` records. Reopen when that signing lands.
