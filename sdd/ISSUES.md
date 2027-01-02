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
| [B](#b-every-native-file-chooser-invocation-grows-rss-on-macos) | Mac | Upstream | macOS only: every native file-chooser invocation (Open, Save, Export) grows RSS by ~1.1 MB and does not give it back. Roughly four fifths is AppKit's own price for presenting an `NSSavePanel` — reproduced with no GTK in the process — with about a fifth GTK-attributable. Caching the panel upstream would recover ~95% | Medium |
| [E](#e-on-windows-the-editors-scrollbar-slider-sometimes-goes-missing-after-an-edit) | Windows | Upstream | After an edit the editor's scrollbar slider is sometimes not drawn until the next scroll (2 of 40 Enters); a GTK defect fixed upstream in 4.25.1, not yet in a stable release | Low |
| [F](#f-every-svg-is-decoded-by-librsvg-which-has-a-published-use-after-free) | Linux | Upstream | A crafted SVG can corrupt memory: Linux decodes SVG through the distribution's librsvg, which may lack the fix for a published use-after-free (CVE-2026-96889, fixed in 2.63.2; current Ubuntu and Debian releases carry it as a backport), and refuses any SVG that may use XInclude before librsvg sees it until the librsvg it loads carries the fix. Windows and the macOS bundle carry 2.63.2, and their builds fail below it | Medium |
| [I](#i-closing-a-full-screen-window-logs-a-frame-clock-critical-on-macos) | Mac | Upstream | Closing a full-screen window (Exit or ⌘W) logs `Gdk-CRITICAL gdk_surface_request_layout: assertion 'frame_clock' failed` once: AppKit's exit-full-screen transition resizes the already-destroyed surface, and GDK's resize handler does not check for that; no visible effect | Low |
| [J](#j-a-dictionary-made-to-be-slow-can-still-hang-the-app-while-it-checks-a-word) | Any | Upstream | A spelling dictionary built to make the checker explore every way of splitting a word can freeze the window for a minute or more on one word, each time checking starts; no published dictionary does this at the word length the app checks | Low |
| [O](#o-on-windows-an-update-made-as-administrator-leaves-a-copy-only-an-administrator-can-uninstall) | Windows | Production | A copy installed without administrator rights, once updated while it runs as administrator, asks for an administrator's approval to be uninstalled from then on | Low |
| [C](#c-a-suggested-edit-in-a-heading-or-a-quote-can-hardly-be-read-in-two-themes) | Any | Production | A suggested edit in a heading or a quote can hardly be read in two themes | Low |
| [P](#p-system-theme-a-highlight-shows-faintly-through-selected-prose-and-not-in-a-table-cell) | Any | Production | System theme: a highlight shows faintly through selected prose, and not in a table cell | Low |
| [Q](#q-open--g-with-the-app-not-running-brings-it-to-the-front) | Mac | Production | `open -g` with the app not running brings it to the front | Low |

## Monitored issues

Fix landed; confirm by observation. Read every entry below every session, body included,
and record each qualifying observation in its tally.

| ID | Platform | Scope | Issue | Severity |
|----|----------|-------|-------|----------|
| [A](#a-after-a-live-reload-the-preview-can-show-only-the-documents-last-line) | Any | Production | After a live reload in preview mode the preview could show only the document's last line, the rest blank, until a resize or mode switch; the cause is found and fixed | Medium |
| [G](#g-split-mode-live-reload-tests-sometimes-find-the-editor-short-of-where-they-parked-it-on-windows-ci) | Windows, Mac | Test | Two split-mode live-reload tests in `window::outline_reload_tests` intermittently fail on Windows CI because the editor is not where the test parked it (top line 0, or 70 where >100 is required) | Low |
| [H](#h-on-windows-the-session-managers-window-once-opened-behind-the-document) | Windows | Production | Once, Sessions ▸ Manage opened the session manager's window behind the document instead of in front; cause unknown | Low |
| [K](#k-the-gtk-suite-on-ci-intermittently-dies-on-a-finalized-object-ref) | Mac, Linux | Test | The GTK suite on CI intermittently dies on `object_ref: assertion '!object_already_finalized'`: GTK's icon cache lets a loader thread finalize an icon the main thread is looking up (upstream GNOME/gtk#8286) | Medium |
| [L](#l-going-from-preview-to-edit-and-back-can-return-to-another-place) | Any | Production | Switching from Preview to Edit and back could return to a different section on a busy machine; a cause that fits is fixed | Low |
| [M](#m-a-test-that-hands-activation-back-to-a-window-timed-out-twice-on-linux) | Linux | Test | One GTK test that gives a window its activation back timed out twice, in local coverage runs only; cause unknown | Low |
| [N](#n-a-menu-that-goes-away-can-leave-every-window-deaf-to-clicks-on-linux) | Linux | Upstream | A menu that closes while it is still opening, or whose window is closed under it, leaves every window of the process ignoring clicks while hover effects still work. GTK before 4.10.3 (GNOME/gtk#5730, closed); worked around. What closed the menu in the reported freeze is unknown | High |
| [V](#v-the-right-click-menus-annotate-raised-no-comment-card-in-one-test-run) | Any | Project | In one test run, Annotate in the preview's right-click menu left no comment card on the page. | Low |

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
| [CLSD-09](#clsd-09-a-long-paragraph-whose-lines-each-carry-their-own-formatting-takes-seconds-to-draw) | Any | Upstream | One paragraph of many differently formatted pieces draws in time that grows with the square of its length: 2 000 lines, each with bold and code, take 4 s; 5 000 take 17.5 s |
| [CLSD-10](#clsd-10-a-source-line-of-several-hundred-thousand-characters-shows-as-one-unwrapped-line-in-the-editor) | Any | Upstream | In the editor, one physical line longer than about 366 000 characters is drawn as one unwrapped line; the preview wraps it |
| [CLSD-11](#clsd-11-one-very-long-line-of-links-turns-the-editors-colours-off) | Any | Upstream | GtkSourceView stops highlighting a document when one line takes it over two seconds, for example 200 KB of links on one line; the text is unaffected |
| [CLSD-12](#clsd-12-wheel-turns-made-while-the-app-is-busy-are-partly-lost-on-macos) | Mac | Upstream | macOS merges waiting wheel events into one, and GTK counts it as one turn |
| [CLSD-13](#clsd-13-gtksourceview-puts-in-the-wrong-text-when-regular-expression-matches-touch) | Any | Upstream | GtkSourceView's own Replace and Replace All go wrong when regular-expression matches touch; the app makes every replacement itself |
| [CLSD-14](#clsd-14-enter-is-slow-in-a-crafted-list-above-thousands-of-unindented-lines) | Any | Upstream | With thousands of list markers on one line above thousands of unindented lines, every parse, so every Enter, takes about 2 s: `pulldown-cmark` walks every open list for each of those lines |
| [CLSD-15](#clsd-15-a-list-indented-with-tabs-can-very-rarely-stay-unnumbered) | Any | Production | In a deeply nested list indented with tabs that holds code blocks, about 1 random edit in 10 million leaves the numbers as they were |
| [CLSD-16](#clsd-16-on-macos-a-freshly-copied-app-can-start-without-the-file-it-was-given) | Mac | Upstream | Opening a file with an application bundle just copied to disk now and then shows the welcome page instead: macOS starts the app and never tells it about the file |
| [CLSD-17](#clsd-17-the-macos-update-helper-does-not-check-whose-application-it-installs) | Mac | Production | The macOS update helper checks that the application it installs is undamaged, not that it is ours, so another program of the same user could have it install something else; the build has no signer to require |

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
source character-precisely (each cell carries its own `sourcemap`, formatting preserved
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

## A. After a live reload the preview can show only the document's last line

**Severity**: Medium (reads as the document having been emptied; nothing is lost).

**Symptom** (2026-12-21, operator, Linux X11/KDE, 1.3.0): a document short enough to fit the pane, open in Preview,
dropped to its last line with the rest blank when it was rewritten on disk; four times in one evening. A resize or a
switch to Split brought the page back.

**Cause** (measured 2026-12-24): a live reload builds a new preview, and the restore wrote the scroll position while
that preview was mapped but still 0 px high. GTK then draws from a late line, and on a page that fits nothing moves it
back. It needs a reading place below the first line: click the last heading in the outline, then change the file by
rename. 10 of 10 on GTK 4.22.5 and 9 of 10 on 4.6.9.

**Fix**: "Show nothing but the reader's place while a document reloads" (2026-12-24): 0 of 40. Inferred, not known:
that the operator's four sightings began with a reading place below the first line.

**Trigger**: the operator's daily use, or a hand-test pass that runs MANUAL-TEST 3.2h, on a build carrying the fix.

**Counts**: one line per sighting, or per release used daily without one. With `RUST_LOG` admitting
`scribobulate::window::reload=debug` a reload logs the restored line and, a second later, the adjustment.

**Fixed when**: two releases carrying the fix are used daily without a sighting. **Review by**: 2027-03-31.

**Falsified when**: one reload on such a build shows only the last line.

**Tally**:
- none yet.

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

## E. On Windows the editor's scrollbar slider sometimes goes missing after an edit

**Severity**: Low (the slider alone, occasionally, and the next scroll brings it back).

**Observed** (2026-10-01, Windows, GTK 4.22.4 gvsbuild, release build, edit-only mode,
`sdd/POLICY.md`, scripted Enter-then-scroll drive): after an Enter, the editor's overlay
scrollbar draws its trough but not its slider. 2 of 40 Enters with the repair below in
place, 7 of 40 without it; 0 of 40 with no edit. Scrolling brings it back, as does a resize.
`Trying to snapshot GtkGizmo … without a current allocation` is logged with or without the
repair, and macOS logs it too with the scrollbar still drawn, so the warning does not
discriminate.

**Cause**: GTK, fixed upstream in a development release only — GtkTextView changes its scroll
range from inside paint, which leaves the scrollbar a frame behind.
- Upstream bug: [GNOME/gtk#6057](https://gitlab.gnome.org/GNOME/gtk/-/issues/6057),
  "GtkTextView causes queue_allocate during snapshot", closed 2026-11-19 (checked 2026-12-20).
  Its reproducer is a bare `GtkTextView` in a `GtkScrolledWindow`: typing lines makes the
  scrollbars glitch and logs `Trying to snapshot GtkGizmo … without a current allocation`, the
  warning this editor logs, traced to `gtk_range_adjustment_changed` calling
  `gtk_widget_set_alloc_needed` during snapshot. The link is by symptom and code path: our
  Windows case has not been traced to that call in a debugger, and the warning alone does not
  discriminate (see Observed).
- Fix: [!6334](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/6334), "Fix GtkTextView
  causing queue_allocate during snapshot", listed in the NEWS of GTK **4.25.1**, a development
  release. The newest stable, 4.24.2, does not list it, and Windows delivers 4.24.1.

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
- Accept it until a stable GTK carries the fix for gtk#6057, then take that GTK on Windows and
  measure again, with and without the hide/show repair.
- Not an option: non-overlay scrollbars for the editor, as the preview has. Tried 2026-10-23 and
  rejected: the hide/show repair above leaves a classic scrollbar drawn but unclickable
  (no thumb drag, no trough click; Linux and Windows), and without the repair GTK 4.6
  stops drawing its slider after about 11 Enters.

**Not reproduced since**: a fresh Windows harness counted 0 of 40 on 2026-10-23, and 0 of 80
on 2026-12-20 (GTK 4.24.1), the second with a check that the detector can see a missing slider.

## F. Every SVG is decoded by librsvg, which has a published use-after-free

**Severity**: Medium (lowered from High by the operator, 2026-12-20: current Ubuntu and Debian
releases are patched or not affected, per their vendors, so it takes an unpatched librsvg and an
SVG the interim screen misses. The harm is unchanged: memory corruption, a crash the realistic
worst case, code execution not ruled out).

**Report**: GHSA-wq5f-xc86-pv6w / CVE-2026-96889, fixed in librsvg **2.63.2**. Windows loads
2.63.2 (gvsbuild 2026.10.0) and the screen stands down there. Linux loads the distribution's: Ubuntu 22.04's 2.52.5 is "Not affected" per
Ubuntu's tracker (a vendor assessment we have not measured). Per their vendors' trackers
(2026-12-20) Ubuntu 24.04 and 26.04 and Debian 12 and 13 have fixed it by backport, under version
numbers still below 2.63.2; the package versions are in ScrSEC-1.
macOS from its bundle loads 2.63.2.

**Open because**: the screen decides by version number, which cannot show a backport, so it stays
up on those patched releases and refuses the few honest SVGs it cannot tell from hostile ones; and
a Linux without its distribution's update is still exposed wherever the screen misses a route. The interim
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

**Fixed when**: 170 consecutive qualifying passes. **Review by**: 2027-01-31.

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
- run 47765096504 (`docs/spell-check-plan-lint`): pass
- run 47768445286 (`fix/issue-batch-1`): pass
- run 47769468229 (`master`): pass
- run 47773749821 (`fix/issue-batch-1`): pass
- run 47774965459 (`bug/annotate-inside-construct`): pass
- run 47779512630 (`master`): pass
- run 47785617720 (`fix/issue-batch-1`): pass
- run 47792118714 (`fix/issue-batch-1`): pass
- run 47823000558 (`fix/issue-batch-2`): pass
- run 47835855334 (`fix/issue-batch-2`): pass
- run 47847164842 (`fix/edit-note-gap`, attempt 2): pass
- run 47866144055 (`fix/mac-issues`): pass
- run 47879852532 (`docs/debrief-batch`): pass (Windows only; macOS never acquired a runner)
- run 47881850953 (`refactor/source-map`, macOS attempt 3): pass
- run 47908253789 (`docs/issue-ad`): pass (the run failed on the reference lint)
- run 47922758028 (`docs/issue-ad-register`): pass
- run 47930592259 (`master`): pass
- run 47991511725 (`fix/icon-cache-race`): pass
- run 47996893262 (`master`): pass
- run 48408404993 (`release/1.1.1`): pass
- run 48416095273 (`release/1.1.1, packaging`): pass
- run 49629636900 (`feature/html-clipboard`): pass
- run 49865859045 (`feature/html-clipboard`): pass
- run 49907525960 (`master`): pass
- run 49907755892 (`fix/pre-push-recheck`): pass
- run 49919249659 (`refactor/html-crate`): pass
- run 49922656868 (`master`): pass
- run 49927065994 (`refactor/html-crate`): pass
- run 49949817513 (`master`, macOS attempt 2): pass
- run 49955344407 (`feature/import-html`): pass
- run 49967578479 (`merge/imports-and-menu-grab`, macOS attempt 2): pass
- run 49977183162 (`master`): pass
- run 50109534336 (`release/1.2.0`): pass
- run 50131351816 (`bug/long-paragraph`): pass (the run failed on Linux)
- run 50144697806 (`bug/long-paragraph`): pass
- run 50161533065 (`bug/long-paragraph`, attempt 3): pass
- run 50173553174 (`release/1.2.0`, packaging, attempt 3): pass
- run 50176849840 (`master`): pass
- run 50177005185 (`docs/tdd-6.15`): pass
- run 50183080817 (`docs/tdd-6.15`): pass
- run 50194905832 (`docs/tdd-6.15`): pass
- run 50215308466 (`bug/reload-long-paragraph`): pass
- run 50220516469 (`release/1.2.0`, packaging, macOS attempt 2): pass
- run 50284773519 (`docs/retire-html-clipboard`): pass
- run 50291246606 (`v1.2.0`, packaging): pass
- run 50297970788 (`master`): pass
- run 50298125132 (`chore/bump-1.2.1`, macOS attempt 4): pass
- run 50328014586 (`master`): pass
- run 50566251332 (`feature/find-show-me`): pass
- run 50573729361 (`feature/find-show-me`): pass
- run 50580592419 (`master`): pass
- run 50586021243 (`feature/spell-check`): pass
- run 50589915529 (`master`): pass
- run 50592052684 (`perf/unsaved-check`): pass
- run 50594268229 (`fix/click-after-menu-close`): pass
- run 50596137639 (`fix/menu-bar-focus`): pass
- run 50597225707 (`fix/click-after-menu-close`): pass
- run 50600457684 (`master`): pass
- run 50600990120 (`fix/menu-bar-focus`): pass
- run 50603901797 (`fix/icon-cache-crash`): pass
- run 50664555016 (`fix/issue-batch-3`): pass (the run failed on another test, on Windows and macOS)
- run 50668851401 (`fix/issue-batch-3`): pass
- run 50673245298 (`master`): pass
- run 50735490991 (`docs/close-slow-paragraph`): pass
- run 50740438571 (`master`): pass
- run 50746508444 (`master`): pass
- run 50885791710 (`release/1.3.0`): pass
- run 50893536006 (`release/1.3.0`, packaging): pass
- run 50929994869 (`bug/release-1.3.0-fixes`): pass
- run 50946377048 (`bug/release-1.3.0-fixes`, macOS attempt 2): pass
- run 50958420272 (`release/1.3.0`, macOS attempt 2): pass
- run 50969093417 (`release/1.3.0`, packaging): pass
- run 50987617017 (`release/1.3.0`, packaging): pass
- run 50996644630 (`v1.3.0` release, macOS attempt 2): pass
- run 51010115818 (`master`): pass
- run 51011407224 (`chore/bump-1.3.1`): pass
- run 51020188283 (`master`): pass (Windows only; macOS never acquired a runner)
- run 51035670282 (`bug/issue-batch-4`, macOS attempt 4): pass
- run 51176532959 (`bug/issue-batch-5`): pass (Windows only; macOS never acquired a runner; the run failed on another test)
- run 51191297519 (`bug/issue-batch-5`): pass (Windows on CI; macOS run by the Mac seat on its own machine)
- run 51200920132 (`master`): pass
- run 51213120788 (`release/1.3.1`): pass (Windows only; macOS never acquired a runner)
- run 51220979406 (`release/1.3.1`): pass
- run 51260489914 (`bug/release-1.3.1-fixes`): pass (the macOS job failed on another test)
- run 51269662856 (`bug/release-1.3.1-fixes`): pass (Windows only; macOS never acquired a runner)
- run 51277284934 (`bug/release-1.3.1-fixes`, macOS attempt 2): pass
- run 51291866237 (`bug/release-1.3.1-fixes`, macOS attempt 2): pass
- run 51299944443 (`master`): pass
- run 51308118554 (`v1.3.1` release): pass
- run 51316289510 (`chore/bump-1.3.2`): pass
- run 51332782550 (`master`): pass (Windows only; macOS never acquired a runner)
- run 51433532137 (`bug/issue-batch-6`, packaging): pass (Windows only; macOS never acquired a runner; the run failed on other tests)
- run 51442058632 (`bug/issue-batch-6`, packaging, macOS attempt 3): pass
- run 51462352003 (`bug/issue-batch-6`): pass
- run 51469784035 (`master`): pass
- run 51484741464 (`release/1.3.2`, packaging, macOS attempt 3): pass
- run 51514872335 (`release/1.3.2`, packaging): pass (the Linux job failed on the coverage file list)
- run 51521897858 (`release/1.3.2`, packaging, macOS attempt 2): pass
- run 51542529381 (`release/1.3.2`, packaging): pass (Windows only; macOS never acquired a runner)
- run 51551048489 (`release/1.3.2`, packaging): pass
- run 51559793944 (`v1.3.2` release): pass
- run 51569438169 (`master`): pass (Windows; macOS never acquired a runner)
- run 51571786806 (`chore/bump-1.3.3`): pass
- run 51610695183 (`bug/issue-batch-7`): pass (Windows; the job failed on two other tests, macOS never acquired a runner)
- run 51626212203 (`bug/issue-batch-7`, macOS attempt 2): pass (the macOS job failed on another test)
- run 51650545508 (`bug/issue-batch-7`): pass (all three jobs failed on other tests)
- run 51686560082 (`bug/issue-batch-7`): pass (Windows, macOS; both jobs failed on other tests)
- run 51712845252 (`bug/issue-batch-7`): pass (all three jobs green)
- run 51842716486 (`bug/issue-batch-7`): pass (all three jobs green)
- run 51858080806 (`release/1.3.3`, packaging): pass (all three jobs green)
- run 51865086562 (`v1.3.3` release, macOS attempt 1): pass (the macOS job failed on another test)
- run 51865086562 (`v1.3.3` release, macOS attempt 2): pass
- run 51877253364 (`chore/bump-1.3.4`): pass (all three jobs failed on the documentation check only)
- run 51883953186 (`chore/bump-1.3.4`): pass (all three jobs green)
- run 51895750217 (`bug/issue-batch-8`): pass (all three jobs failed on other tests)
- run 51903798998 (`bug/issue-batch-8`): pass (all three jobs green; the first Linux attempt hung)
- run 52192272957 (`feature/auto-update`): pass
- run 52225077589 (`fix/export-comment-placement`): pass
- run 52245944375 (`feature/open-exported`, packaging): pass (Linux and Windows green; no macOS runner)
- run 52255552919 (`integration/1.4.0`, packaging): pass (Linux and Windows green; no macOS runner for the tests)
- run 52282252083 (`ci/update-restart`, packaging): pass (Linux and Windows green; no macOS runner for the tests)
- run 52293382400 (`ci/update-restart`, packaging): pass (all three platforms green)
- run 52318390550 (`ci/update-restart`, packaging): pass (Linux green; Windows red on another test, which is being fixed; no macOS runner)
- run 52425694691 (`land/1.4.0-b`, packaging, macOS attempt 2): pass (the macOS job failed on another test)
- run 52490310659 (`bug/issue-batch-9`, macOS attempt 3): pass (all three platforms green)
- run 52587549248 (`feature/sessions-stage1`): pass (all three platforms green)
- run 52613305783 (`bug/issue-batch-9b`): pass (Linux and Windows green; macOS red on another test)
- run 52627328051 (`bug/issue-batch-9b`): pass (all three platforms green)
- run 52647330269 (`bug/issue-batch-9c`): pass (Linux and Windows green; macOS red before the tests)
- run 52659423532 (`bug/issue-batch-9c`): pass (all three platforms green)
- run 52774746866 (`bug/issue-batch-10`, packaging, macOS attempt 2): pass (all three platforms green)
- run 52714806649 (`feature/sessions-split`, packaging): pass (all three platforms green)
- run 52876347589 (`bug/issue-batch-11`, packaging): pass (all three platforms green)
- run 52904878101 (`feature/sessions-updates`, packaging): pass (all three platforms green)
- run 52967436035 (`feature/sessions`, packaging): pass (macOS green; Linux red on the coverage file list only; Windows red before the GTK suite)
- run 52980575376 (`feature/sessions`, packaging): pass (all three platforms green)
- run 53014703598 (`bug/issue-batch-12`, packaging): pass (Linux and Windows green; no macOS runner for the tests, which passed on the macOS seat)
- run 53068036722 (`feature/session-manager-close`): pass (all three platforms green)
- run 53098490381 (`chore/release-prep`, packaging): pass (all three platforms green)
- run 53181882076 (`release/1.4.0`, packaging, macOS attempt 2): pass (all three platforms green)
- run 53185309745 (`rehearsal/9.0.0`, packaging, macOS attempt 2): pass (all three platforms green)
- run 53188117212 (`rehearsal/9.0.1`, packaging): pass (all three platforms green)
- run 53224326635 (`release/1.4.0`, packaging): pass (all three platforms green)
- run 53248876363 (`v1.4.0` release): pass (all three platforms green)
- run 53261286228 (`chore/post-1.4.0`): pass (all three platforms green)
- run 53268502876 (`bug/theme-button-emoji`): pass (all three platforms green)

## H. On Windows, the session manager's window once opened behind the document

**Severity**: Low (seen once; choosing Manage again brings the window forward).

With the everyday session on a second virtual desktop, the first Sessions ▸ Manage opened the
Manager's window, and the document stayed in front of it for the 15 s it was watched (Windows 10
19045, GTK 4.24.1, 2026-12-31). The machine was idle and no log said anything.

**Not reproduced since**: 48 first openings in the same setup, 35 in others, 227 reopenings.

**Ruled out by test**: a Manager that answers up to 2 s late, after the key is released, or after
the mouse has moved.

**Not known**: the cause. Whether Windows refused the request, or it was never made, could not be
told: `gtkbase/src/platform/win32/foreground.rs` logged a refusal at debug level, which the
Manager's log does not keep. It now logs it at info level.

**Trigger**: any report, or any run of MANUAL-TEST 33.z7 on Windows, in which the Manager's window
opens behind another. Look in the Manager's log for "Windows kept the window in the background".

**Tally**: none yet.

## I. Closing a full-screen window logs a frame-clock critical on macOS

**Severity**: Low (one critical per window closed; nothing visible, the session saves
correctly).

**Observed** (2026-10-27, `mac` seat). macOS, Quartz, GTK 4.22.4 and again on 4.24.1.
Closing a full-screen window logs `Gdk-CRITICAL gdk_surface_request_layout: assertion
'frame_clock' failed`: at File ▸ Exit (2 of 2 on 4.24.1) and on ⌘W with no quit (1 of 1).
With no full-screen window, 0 of 2. Linux (GTK 4.6.9) 0 of 3; Windows (GTK 4.22.4) none.
Again on 2026-12-20, macOS 27.3, GTK 4.24.1: 3 of 3 closes, and 4 of 4 runs of a standalone C
reproducer (no app code).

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

**Upstream evidence** (checked 2026-12-20, GNOME GitLab API, by reading the source): GTK
main's `-[GdkMacosWindow windowDidResize:]` (`gdk/macos/GdkMacosWindow.c`) still checks only
`GDK_IS_MACOS_TOPLEVEL_SURFACE`, and `windowDidMove:` has no destroyed check either. No
ticket or merge request matches; the nearest,
[gtk!8493](https://gitlab.gnome.org/GNOME/gtk/-/merge_requests/8493) ("macos: fix crash when
unfullscreening windows", merged), guards only the toolbar update. Filed 2026-12-20 as
[gtk#8643](https://gitlab.gnome.org/GNOME/gtk/-/work_items/8643), with a standalone C
reproducer.

**Related sighting** (2026-12-05, macOS, during TDD 15.10f, which uses maximized and full-screen windows): after a cancelled File ▸ Open the panel lingered, the first ⌘Q did nothing, and a second ⌘Q quit with a GDK frame-clock assertion. Not reproduced (2026-12-07, `mac` seat, GTK 4.24.1: 5 tries with a plain window, 3 in full screen; the panel left and the first ⌘Q quit every time). Read as this entry's assertion until it recurs.

**Fix**: upstream, a destroyed-surface guard in `windowDidResize:`. An app-side workaround
(leaving full screen before closing) would add AppKit's exit animation to every close of a
full-screen window, a visible cost for a log line; it has not been tried.

## J. A dictionary made to be slow can still hang the app while it checks a word

**Platform**: Any. **Scope**: Upstream (`spellbook` 0.4.2). **Severity**: Low (the reader must
install the hostile file; at the 40 characters the application checks, none of the 83
published dictionaries that load takes over 300 ms).

**Observed** (2026-12-19, release build, QA harness calling `spellbook` outside the
application): with compound parts that can be cut many ways, `Dictionary::check` takes time
exponential in the word's length. `COMPOUNDFLAG A`, `COMPOUNDMIN 1` with the words `a`, `aa`
and `aaa` takes 0.57 s on 26 `a`s and a `q`, and over 40 s at the 40 characters the
application checks. `SIMPLIFIEDTRIPLE`, `COMPOUNDMIN 2` with `aa` and `baa` takes 10 s, and
so do 16 different `BREAK` rows (`^a`, `^aa`, …). `suggest` is slow in the same ways: over
60 s on a word of 8 characters. Published Norwegian and Hungarian dictionaries take 11 s on
words of about 100 characters, which is why the application stops at 40.

**In place**: `spell/dictionary.rs` refuses the other shapes found (a repeated `BREAK`
row, long conversions, one word repeated), and stops asking a dictionary that took more than
two seconds to check a word or ten to correct one; only the log says so. That ends the
freeze after the first such word, not during it. The rest cannot be refused: Hungarian uses
`COMPOUNDMIN 1`, and Brazilian Portuguese has 64 `BREAK` rows.

**Upstream**: [spellbook #22](https://github.com/helix-editor/spellbook/issues/22), filed by us on 2026-12-19 and open then: "Some `.aff` rules make `check` and `suggest` overflow the stack, run exponentially or panic".
It also carries the crashes `spell/dictionary.rs` works around, and offers a pull request.

**A fix is offered upstream** (checked 2026-12-30; nothing merged, and 0.4.2 is what we build). On 2026-12-29
`soezyxstt` [answered the ticket](https://github.com/helix-editor/spellbook/issues/22#issuecomment-8194988949) with a
[branch](https://github.com/helix-editor/spellbook/compare/master...soezyxstt:spellbook:fix-pathological-aff-rules),
said to fix all four reported cases with no step limit, and two more: a stack overflow through `CHECKCOMPOUNDPATTERN`
replacements, and exponential `COMPOUNDRULE` checks. It does not mention many `BREAK` rows, which our report left out.

**Do not take a `spellbook` release newer than 0.4.2 without that fix**, or without refusing `CHECKCOMPOUNDPATTERN` rows
that have a replacement. 0.4.2 ignores those replacements, and the branch's own example does not overflow there (run
2026-12-30); upstream's `master` applies them, and `spell/dictionary.rs` does not screen for them.

**TODO: test-drive `soezyxstt`'s branch** (asked for by the operator). Gate 1 comes first; nothing of the branch is built
or run until its first two checks pass.

1. **Is it genuine, safe, and what it claims to be?**
   - Genuine: the branch is in the account that answered the ticket and sits directly on upstream's `master`. Note its
     newest commit and test only that; if the branch moves, start this gate again. On 2026-12-30 it was three unsigned
     commits, the newest "docs: Add compound and suggester fixes to CHANGELOG", touching `CHANGELOG.md`, `src/aff.rs`,
     `src/checker.rs` and `src/suggester.rs`.
   - Safe: read every changed line. No new dependency, build script, macro, `unsafe`, or file, network or process
     access; no new panic, unbounded recursion or unbounded memory (it now remembers results for each remainder).
   - As claimed: trace each claimed fix to the code that makes it, and say which claims the code does not bear out.
2. **Does it work?** In a scratch crate, never in this tree's `Cargo.toml`, against 0.4.2 and upstream's `master`, in a
   release build and with a time limit on each case:
   - The four cases of the ticket, the two the branch adds, and every slow shape under **Observed**, many `BREAK` rows
     and `suggest` included, with none of the rewriting `spell/dictionary.rs` does.
   - Time against word length, to the library's own limit, to show the growth is no longer exponential; peak memory too.
   - The same answers as `master` from `check` and `suggest` on the published dictionaries, over correct, misspelled and
     compound words, with every difference explained; and no slower on ordinary words.
   - Upstream's own tests, and the stack needed on a 1 MiB thread (Windows' main thread).

Report the figures to the operator, with which of our cut-offs and rewriting the branch would make needless. A reply on the
ticket is the operator's to post.

**Next step**: the test-drive; then, once a release carries a fix, take it and remove what it makes needless here.

## K. The GTK suite on CI intermittently dies on a finalized-object ref

**Severity**: Medium (test-only in practice; each sighting costs a re-run of the gate).

**Symptom**: nine sightings, 2026-11-11 to 2026-12-20 (eight macOS GTK 4.24.x, one Linux GTK
4.6.9 coverage pass), each in an unrelated test: `GLib-GObject-CRITICAL object_ref: assertion
'!object_already_finalized' failed`, then the child dies (signal 11, or 6 on Linux); green on
re-run; never reproduced locally in about 2.5 hours of looping.

**Cause** (upstream GTK, GNOME/gtk#8286, open, code identical 4.6.9 through main): the icon
theme's cache is a weak hash whose entries leave only when the paintable finalizes, and its
100-slot LRU drops an evicted icon's last reference on whichever thread pushed the newcomer.
A `GtkImage`'s preload pushes from an icon-loader worker, so an evicted icon can finalize
there while the main thread looks up the same key, refs an object at count 0 and reads NULL
in `real_choose_icon`. The fifth sighting's macOS crash report shows exactly this: main in
`gtk_icon_theme_lookup_icon` ← `gtk_image_css_changed` ← `gtk_window_show`, a loader thread
in `gtk_icon_paintable_finalize` ← `g_object_unref` ← `icon_ensure_paintable__locked`. The
suite widens the window by destroying a window and building an identical one, whose
lookups use the old window's keys. Reproduced on Linux GTK 4.6.9 with GTK's debug symbols:
a loader thread held at `gtk_icon_paintable_finalize` (reached from
`icon_cache_mark_used_if_cached`), then a main-thread lookup of that key gives the same
critical and the same SIGSEGV in `icon_cache_lookup`.

**A fix that failed** (test side, 2026-12-07): clearing the cache between cases. It recurred
in four cases over three runs, the last 50592052684, with the same two stacks. All four build
more than one window, and one window's lookups and loads already fill the ring.

**Candidate fix** (2026-12-20, reworked 2026-12-23): the app's own `src/iconhold.rs`, which the
suite installs. Every icon gets one more reference, and the main thread returns it once it is the
last, so no loader thread can finalize one. It replaced a suite-only copy that held icons for a
whole case. Measured in the app on Linux GTK 4.6.9 over 200 window cycles with icon-theme
changes: icons finalized off the main thread went from 95 to 0, with as many left alive at the end.

**Trigger**: any pipeline run on CI completes.

**Counts**: runs on a commit carrying the fix whose macOS `execute` job ran the GTK suite to
completion.

**Fixed when**: 40 consecutive qualifying passes (it hit about one run in 14 before).
**Review by**: 2027-02-28.

**Falsified when**: a GTK suite child dies on `object_already_finalized`, or a crash report
shows `gtk_icon_paintable_finalize` on a loader thread, in a case or in the app.

**Tally** (restarted 2026-12-23 with the rework; the suite-only copy had passed every qualifying
run since 50603901797):
- run 51433532137 (`bug/issue-batch-6`, packaging): pass (Linux only; macOS never acquired a runner; the run failed on the fix's own tests, which were wrong for newer GTK)
- run 51442058632 (`bug/issue-batch-6`, packaging, macOS attempt 3): pass
- run 51462352003 (`bug/issue-batch-6`): pass
- run 51469784035 (`master`): pass
- run 51484741464 (`release/1.3.2`, packaging, macOS attempt 3): pass
- run 51514872335 (`release/1.3.2`, packaging): pass (the Linux job failed on the coverage file list)
- run 51521897858 (`release/1.3.2`, packaging, macOS attempt 2): pass
- run 51551048489 (`release/1.3.2`, packaging): pass
- run 51559793944 (`v1.3.2` release): pass
- run 51569438169 (`master`): pass (Linux; macOS never acquired a runner)
- run 51571786806 (`chore/bump-1.3.3`): pass
- run 51610695183 (`bug/issue-batch-7`): pass (Linux; the job failed on another test, macOS never acquired a runner)
- run 51626212203 (`bug/issue-batch-7`, macOS attempt 2): pass (the macOS job failed on another test)
- run 51650545508 (`bug/issue-batch-7`): pass (all three jobs failed on other tests)
- run 51686560082 (`bug/issue-batch-7`): pass (macOS; the Linux job ran out of time in the GTK suite, without the message)
- run 51712845252 (`bug/issue-batch-7`): pass (all three jobs green)
- run 51842716486 (`bug/issue-batch-7`): pass (all three jobs green)
- run 51858080806 (`release/1.3.3`, packaging): pass (all three jobs green)
- run 51865086562 (`v1.3.3` release, macOS attempt 1): undecided (a child died with signal 11 on a different message, in this fix's own test: the other fault, below)
- run 51865086562 (`v1.3.3` release, macOS attempt 2): pass
- run 51877253364 (`chore/bump-1.3.4`): pass (all three jobs failed on the documentation check only)
- run 51883953186 (`chore/bump-1.3.4`): pass (all three jobs green)
- run 51895750217 (`bug/issue-batch-8`): pass (all three jobs failed on other tests)
- run 51903798998 (`bug/issue-batch-8`): pass (all three jobs green; the first Linux attempt hung)
- run 52192272957 (`feature/auto-update`): pass
- run 52225077589 (`fix/export-comment-placement`): pass
- run 52245944375 (`feature/open-exported`, packaging): pass (Linux and Windows green; no macOS runner)
- run 52255552919 (`integration/1.4.0`, packaging): pass (Linux and Windows green; no macOS runner for the tests)
- run 52282252083 (`ci/update-restart`, packaging): pass (Linux and Windows green; no macOS runner for the tests)
- run 52293382400 (`ci/update-restart`, packaging): pass (all three platforms green)
- run 52318390550 (`ci/update-restart`, packaging): pass (Linux green; Windows red on another test, which is being fixed; no macOS runner)
- run 52391571825 (`land/1.4.0`, packaging): pass (Linux green; Windows red on other tests; no macOS runner)
- run 52402562739 (`land/1.4.0`, packaging): pass (Linux green; Windows red on other tests; no macOS runner)
- run 52411603250 (`land/1.4.0`, packaging): pass (Linux and Windows green; macOS red before the GTK suite)
- run 52425694691 (`land/1.4.0-b`, packaging, macOS attempt 2): pass (the macOS job failed on another test)
- run 52490310659 (`bug/issue-batch-9`, macOS attempt 3): pass (all three platforms green)
- run 52587549248 (`feature/sessions-stage1`): pass (all three platforms green)
- run 52613305783 (`bug/issue-batch-9b`): pass (Linux and Windows green; macOS red on another test)
- run 52627328051 (`bug/issue-batch-9b`): pass (all three platforms green)
- run 52647330269 (`bug/issue-batch-9c`): pass (Linux and Windows green; macOS red before the tests)
- run 52659423532 (`bug/issue-batch-9c`): pass (all three platforms green)
- run 52774746866 (`bug/issue-batch-10`, packaging, macOS attempt 2): pass (all three platforms green)
- run 52677769606 (`feature/sessions-split`): pass (Linux and macOS green; Windows red before the GTK suite)
- run 52714806649 (`feature/sessions-split`, packaging): pass (all three platforms green)
- run 52876347589 (`bug/issue-batch-11`, packaging): pass (all three platforms green)
- run 52904878101 (`feature/sessions-updates`, packaging): pass (all three platforms green)
- run 52967436035 (`feature/sessions`, packaging): pass (macOS green; Linux red on the coverage file list only; Windows red before the GTK suite)
- run 52980575376 (`feature/sessions`, packaging): pass (all three platforms green)
- run 53014703598 (`bug/issue-batch-12`, packaging): pass (Linux and Windows green; no macOS runner for the tests, which passed on the macOS seat)
- run 53068036722 (`feature/session-manager-close`): pass (all three platforms green)
- run 53098490381 (`chore/release-prep`, packaging): pass (all three platforms green)
- run 53181882076 (`release/1.4.0`, packaging, macOS attempt 2): pass (all three platforms green)
- run 53185309745 (`rehearsal/9.0.0`, packaging, macOS attempt 2): pass (all three platforms green)
- run 53188117212 (`rehearsal/9.0.1`, packaging): pass (all three platforms green)
- run 53224326635 (`release/1.4.0`, packaging): pass (all three platforms green)
- run 53248876363 (`v1.4.0` release): pass (all three platforms green)
- run 53261286228 (`chore/post-1.4.0`): pass (all three platforms green)
- run 53268502876 (`bug/theme-button-emoji`): pass (all three platforms green)

**The message alone does not identify this**: GTK 4.24 can print the same one (4.22.5 does not) when several
threads load SVG icons before the first widget exists (GTK4Rs/AP-429). That is another fault (seen in a test of ours,
now fixed there); the thread stacks tell them apart.

## M. A test that hands activation back to a window timed out twice on Linux

**Severity**: Low (a test; seen twice).

`activation_re_derives_copy_after_a_selection_lost_while_inactive` (`src/window/actions.rs`) waited
30 s in vain for its window to be active again after `present` (leg B of the coverage gate, local,
2026-12-31). The other 4,430 tests of that run passed, and the test's own group passed 10 of 10 straight
after, without the coverage build.

**Not known**: the cause. The branch it was seen on changes nothing that test runs.

**Trigger**: any run of the GTK suite on Linux. Fixed or explained, or 20 runs without it: delete.

**Tally**:
- 2026-12-31, local coverage run: failed (the sighting)
- 2026-12-31, run 53068036722: passed
- 2027-01-01, run 53098490381: passed
- 2027-01-01, runs 53181882076, 53185309745, 53188117212 and 53224326635: passed
- 2027-01-01, local coverage run on the release branch: failed, the same wait; the other 4,441 tests passed, and the test alone
  passed 12 of 12 afterwards without the coverage build
- 2027-01-02, runs 53248876363, 53261286228 and 53268502876: passed

## N. A menu that goes away can leave every window deaf to clicks on Linux

**Severity**: High (the whole process stops taking clicks and keys until it is killed;
unsaved edits are then at the mercy of the crash-recovery snapshot).

**Symptom**: reported 2026-12-14 on the delivered 1.1.1. After the reader went from the Edit
menu to the File menu, possibly by way of a submenu, every window of that process ignored
every click. Hover effects kept working and the process was idle, not hung.

**Cause**: GTK's input grab, left with a menu that is no longer on screen. MEASURED in the
frozen process with a debugger: one grab, held by the File menu, which was neither visible
nor mapped. GTK before 4.10.3 takes the grab as the last step of showing a popover and gives
it up when the popover is hidden, so two routes strand it:

1. **The menu is closed while it is still opening.** This matches the frozen process.
   Reproduced outside this application in a plain GTK 4.6.9 program, and in this one, by
   forcing the close at that moment.
2. **The window is closed with its menu open.** Reproduced in this application on GTK 4.6.9
   with no forcing: the remaining window stops answering.

**Upstream**: [GNOME/gtk#5730](https://gitlab.gnome.org/GNOME/gtk/-/issues/5730), "Force-closing
a modal window with a popover open makes the main window unresponsive", closed 2023-04-07
(state checked 2026-12-14). It reports route 2. Its fix, "gtkpopover: Move GTK grabs to
map/unmap", first appears in the 4.10.3 and 4.11.2 sources and also removes the step route 1
depends on. Linux only because the Windows and macOS builds carry a later GTK; that is read
from the sources, not tried on those machines.

**Unknown**: what closed the File menu while it was opening. 142 Edit → submenu → File
switches in this application and 144 in a plain GTK program, at varied speeds, never did it.

**Candidate fix**: `src/grabrelease.rs` (2026-12-14) releases the grab on both routes, and for
route 1 logs `popover closed while it was opening`, naming the menu and what held the
keyboard focus.

**Trigger**: the start of a session on a machine where a build carrying the fix is in daily
use on GTK before 4.10.3. Search that machine's `scribobulate.log` for the message above, and
ask the operator whether any window stopped taking clicks.

**Counts**: one line per calendar week of daily use. Each logged occurrence also gets a line
with its full text and what the reader was doing: it is the only evidence of the real trigger.

**Fixed when**: eight consecutive weeks of use without a freeze, **or** three logged
occurrences after each of which the windows went on taking clicks.
**Review by**: 2027-02-28. A freeze has been seen once, so there is no rate to size this from.

**Falsified when**: a window on a build carrying the fix stops taking clicks while hover
effects still work. Read the grab holder with a debugger before killing the process.

**Tally**:
- no full week yet. 1.2.1, which carries the fix, has been in use on the operator's machine (GTK
  4.6.9) since 2026-12-18. On 2026-12-20 the operator tried several times to bring the freeze on
  and could not; nothing logged. Not recorded which running copy was tried: a 1.1.1 without the
  fix was open beside it.
- 2026-12-27, operator's machine: **two occurrences**, 00:17:12.651Z and 00:17:12.816Z on 2026-12-28 UTC, each
  `popover closed while it was opening: GtkPopoverMenu on GtkPopoverMenuBarItem (child 0), keyboard focus on
  GtkModelButton; releasing any input grab it kept`. The same process took input afterwards: an Export as PDF
  chooser opened 4.5 s later, was accepted, and the export finished. So the first menu (File, by its position) was
  probably being opened for that export; the operator has not been asked. The installed build was 1.3.4.

## L. Going from Preview to Edit and back can return to another place

**Severity**: Low (rare; nothing is lost).

**Symptom**: switching from Preview to Edit and back returned to another section in 5 of 8 runs on a heavily loaded
Linux machine (2026-12-23), and in 0 of 176 controlled runs.

**Candidate fix**: "Let the reader scroll the editor while a long document is still being laid out" (2026-12-24). A
scroll made in the editor while it was still being measured was undone, and Preview then opened at the old place: 9
of 9 before, 0 of 6 after, on a 2.6 MB document. Inferred, not known: that the original runs scrolled in Edit.

**Trigger**: a hand-test pass that runs the view-mode items (MANUAL-TEST 7.31, 7.5d, 7.5e) on any platform.

**Counts**: one line per platform and pass, with the machine's load if it was busy.

**Fixed when**: the next two releases' passes on all three platforms show no wrong place. **Review by**: 2027-03-31.

**Falsified when**: a round trip on a build carrying the fix lands on another section.

**Tally**:
- none yet.

## O. On Windows, an update made as administrator leaves a copy only an administrator can uninstall

**Severity**: Low (everything but the uninstaller works as before; a user who can approve a Windows prompt only
sees one more).

Measured with its control (1.4.0 before its release, 2027-01-01: the same Setup run without rights leaves the mark
unset, run as administrator sets it): a copy installed for one user without
administrator rights, updated through **Update and Close** by a session manager that runs as administrator. Its
uninstaller then asks for an administrator's approval, and installing again as the ordinary user does not undo that.
Somebody who has no administrator's password cannot uninstall the copy.

**Cause** (read in Inno Setup 6.7.3's source, and stated in its help under "Non Administrative Install Mode"): a Setup that
runs with administrator rights always marks the uninstaller as needing them, also where it installs for one user
(`ufAdminInstalled`, `Setup.Install.pas`). Later installs append to `unins000.dat`, which keeps the mark. No directive or
switch prevents it; `UninstallLogMode=overwrite` would drop the mark at the next ordinary install, but Inno advises
against it, because what earlier versions installed is then forgotten.

**What would fix it**: starting Setup without administrator rights where the copy is installed for one user. The download
is kept where only administrators can write precisely so that no ordinary program can change what an administrator's
Setup runs, so this needs its own look at who may touch the installer in between.

## C. A suggested edit in a heading or a quote can hardly be read in two themes

**Severity**: Low (two themes; the words are in the source and the comment card as written).

Computed 2027-01-02 from the themes' colours; not looked at on screen. The floor is 4.5:1.

| Theme | Surface | Addition | Deletion |
|---|---|---|---|
| Pixel Quest | h1 | 1.84 | 1.58 |
| Pixel Quest | h2 | 1.68 | 1.44 |
| Pixel Quest | h3 | 1.36 | 1.17 |
| Pixel Quest | quote panel | 2.03 | 2.36 |
| Candy | h1 | 4.66 | 2.58 |
| Candy | h2 | 4.64 | 2.57 |

**Cause**: `SuggestionInks::on` (`src/palette/suggestion.rs`) gives a heading and a quote the page's inks. A table's header
has its own. In the preview, headings and quotes are styled by buffer tags, so each needs a tag of its own, as links have there.

## P. System theme: a highlight shows faintly through selected prose, and not in a table cell

**Severity**: Low (cosmetic).

With the find bar closed, a ==highlight== or an annotation stays faintly visible under the solid selection in a paragraph,
and a selected table cell shows none. Seen on Windows and macOS, 2027-01-01, in the System theme alone; the first
1.4.0 candidate was pixel-identical. Themes that state their own page do not show it.

## Q. `open -g` with the app not running brings it to the front

**Severity**: Low (`open -g` asks for a start in the background; the file opens correctly).

Measured on macOS, 2027-01-01: 1.4.0 comes to the front 10 of 10, 1.3.4 1 of 5. **Not known**: the cause. 1.4.0 brings a
file opened from Finder to the front on purpose; whether the two can be told apart there is the first question.

## V. The right-click menu's Annotate raised no comment card in one test run

**Severity**: Low (one test run; a reader would have to choose Annotate again).

**Symptom** (2026-12-29, Linux): `the_context_menu_annotate_raises_the_preview_card` in `src/window/contextmenu.rs` failed
once in a whole library run. It passed in every other whole run, and in some 170 targeted runs of the same code, quiet
and under load.

**Cause**: not found for that failure. Inferred: the test judged after a fixed span of time, which one long turn of a
busy main loop outlasts while the card still waits to be raised; holding the loop for 1.2 s gives the same failure.
Two other orders end without a card (a second focus restore, a selection cleared first), but no route to them was found
in the application's code.

**Fix**: "Keep documents, messages and list numbers right in four rare cases" (2026-12-29): the test waits for the card's
turn and the menu's release, and its failure says "never up", "up without the keyboard" or "up and gone".

**Trigger**: any whole GTK run on Linux, local or CI.

**Counts**: one line per failure, with its text; clean whole runs as a total.

**Fixed when**: 20 whole runs without it. **Review by**: 2027-03-31.

**Falsified when**: it fails with the fix in place. "Up and gone" means that a reader can meet it: fix the application.

**Tally**: 18 clean whole runs.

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

## CLSD-09. A long paragraph whose lines each carry their own formatting takes seconds to draw

**Status**: Closed by the operator (2026-12-20). The cause is GTK's, and the one remedy on our
side costs more than it is worth: it puts the preview's position tracking at risk for a paragraph
of thousands of lines with formatting on nearly every one, which ordinary documents do not have.
The draw completes and loses nothing.

**Platform**: Any. **Scope**: Upstream. Measured on Linux (GTK 4.6.9).

A paragraph is one line of the preview's buffer. The renderer gathers neighbouring pieces that
carry the same tags and inserts each gathered run once, so a plain paragraph of 40 000 lines
renders in 0.27 s. A paragraph whose pieces change formatting on every line still costs one
insertion per piece, and on GTK 4.6.9 each insertion, and each lookup of a position by
character offset, walks the line's segments from its start. Measured, release build, each line
holding `**bold**` and a code span:

| Lines | Time |
|---|---|
| 1 000 | 0.97 s |
| 2 000 | 4.0 s |
| 4 000 | 12.2 s |
| 5 000 | 17.5 s |

The window is unresponsive meanwhile, on opening such a file in the preview and in split view
after each edit. A plain paragraph of 40 000 lines opens in about 8 s on Windows and 3 s on
macOS; on Windows (GTK 4.24.1, measured by when the window's pixels settle) switching to split
view takes about 8 s and each keystroke in split view about 7 s, against about 1.3 s and 1.7 s
for the same text as separate paragraphs. What is left is the toolkit laying out one very long
line.

**Upstream** (checked 2026-12-20): GTK's text tree keeps one line as a linked list of segments and
walks it from the start on every insert, tag and offset lookup. The standalone program below shows
it outside this application. No ticket matches this case (GTK's tracker searched for text view and
buffer slowness, long lines, `apply_tag` and `gtktextbtree`), and none was filed. The nearest,
[gtk#3832](https://gitlab.gnome.org/GNOME/gtk/-/issues/3832), "Modernizing GtkTextView", open since
2021, says the tree "has scalability problems with long lines".

**Reopen if** GTK changes that structure, or a real document meets this.

**Known remedy** (researcher, and repeated here with a standalone program on GTK
4.6.9, 2026-12-20): insert each formatted run on a temporary line of its own, tag it there, then
delete the temporary newlines by joining neighbouring lines in pairs, last pair first, until one
line is left. Text and tags came out identical, in 0.026 s against 1.98 s at 2 000 lines; the
researcher measured 0.05 s against 12.9 s at 5 000. The first layout of the finished line, about
0.9 s at 5 000, stays. The cost is that every offset the renderer records while building would be
shifted by the temporary newlines.

**Ruled out**: inserting the text once and then applying the tags stays quadratic (2.2 to 9.0 s at
5 000 lines), because every tag applied walks the whole line again; `insert_markup` and
`insert_range` apply tags the same way. GTK 4.24.1 and main have the same code.

## CLSD-10. A source line of several hundred thousand characters shows as one unwrapped line in the editor

**Status**: Closed by the operator (2026-12-20). The limit is Pango's. The remedy on our side puts
undo and syntax highlighting in the editor at risk for a single physical line of several hundred
thousand characters, which a Markdown file rarely has. The preview shows the text, and nothing is
lost.

**Platform**: Any. **Scope**: Upstream. Measured on Linux (GTK 4.6.9, GtkSourceView with word wrap); the same Pango
limit was seen on macOS (GTK 4.24.1, Pango 1.58.2).

Pango measures a run of text in 32-bit units of 1/1024 px, so one run wider than about 2.1
million pixels, roughly 366 000 characters of prose, wraps round to nothing, and a wrapped
GtkTextView draws its line as a single overprinted row. The preview cuts any line past a bound
into chunks with an invisible tag (TECH's `renderer/` entry), so a
long paragraph wraps there. The editor does not: a 405 000-character physical line is one 18 px
row in it, while an 81 000-character line wraps (10 296 px). A file written as many short
source lines, the usual shape, is unaffected in the editor.

**Upstream** (checked 2026-12-20): [pango#582](https://gitlab.gnome.org/GNOME/pango/-/issues/582),
"Garbled text rendering a very long line", open since 2020: half a megabyte of JSON on one line
draws garbled in gedit and GNOME Builder, two other GtkSourceView editors. Linked by symptom only;
it has not been traced to the 32-bit limit above.

**Reopen if** Pango lifts the limit, or a real document meets this.

**Known remedy, not tried**: the same tag in the editor's buffer, re-cut on the edited line after each insertion
or deletion when that line is past the bound — about a millisecond per keystroke on such a line,
nothing elsewhere. To settle first: whether the editor's syntax highlighting re-tagging interacts
with it, and that applying it never enters the undo history.

**Not measured, same limit likely**: in the preview, a table cell of several hundred thousand
characters (a label with its own layout) and one code-block line that long. The PDF export had
the limit too and no longer does: it cuts long runs as the preview does (TDD 25.27).

## CLSD-11. One very long line of links turns the editor's colours off

**Symptom**: a document with one line of about 200 KB of links, images or `[name]` loses its highlighting in the
editor, with `Highlighting a single line took too much time` in the log. The text is unaffected.

**Measured** (2026-12-24, Linux, GtkSourceView 5.4.1): the library gives up on a line after two seconds. Each match
on the line is real, so no bound in our highlighting rules helps; the one rule change that did also took the colour
off real images.

**Upstream ticket**: none searched for or filed (2026-12-24). The limit is deliberate, so a ticket would ask for a
faster highlighter.

## CLSD-12. Wheel turns made while the app is busy are partly lost on macOS

**Symptom**: turning a mouse wheel without a stop while a large file (2.7 MB) reloads ends short of the same turns
without a reload. The page never jumps back, and a further turn gets there.

**Measured** (2026-12-26, macOS, GTK 4.24.1): macOS merges waiting wheel events into one carrying their summed
delta. GTK counts any such event as one notch (`fill_scroll_event`). Giving the merged turns back removes the
shortfall. Any stall loses turns, reload or not.

**Why closed**: the event does not say how many turns it holds, so the app cannot tell it from one fast turn.

**Upstream ticket**: none searched for or filed (2026-12-26).

## CLSD-13. GtkSourceView puts in the wrong text when regular-expression matches touch

**Symptom**: none in Scribobulate, which finds the matches and makes every replacement itself. In GtkSourceView, when
one match starts where the last one ends and the pattern looks at the text after a match, Replace and Replace All put
in wrong text or replace nothing. `(ab?)` by `x\1` in `aa` gives `xaxxa`, without an error, where `xaxa` is right; by
`<\1>` it replaces nothing and logs a critical.

**Versions**: run on 5.4.1 (Linux) and 5.22.0 (macOS). By reading only: 5.22.1 has the same source, and main as of
2026-12-28 still replaces the same way.

**Why closed**: the fault is the library's. The app's way round it is `src/window/find/lineends.rs` (TDD 11.26 to
11.28; GTK4Rs/AP-435). Do not go back to the library's replace, even once the ticket is fixed: the app supports
GtkSourceView versions from before any fix.

**Upstream ticket**: [gtksourceview 441](https://gitlab.gnome.org/GNOME/gtksourceview/-/work_items/441) (open,
2026-12-29).

## CLSD-14. Enter is slow in a crafted list above thousands of unindented lines

**Status**: Closed (the cost is the Markdown parser's own, in its newest version)

It takes a document made on purpose; an ordinary long list is unaffected.

**Observed** (2026-12-29, release build on Linux, through the editor): 20,000 markers on one line above 20,000 lines
of unindented text, 100 KB in all, take 1.6 to 1.9 s for one Enter. The renumbering's own cost is no longer part of
it: the same markers above blank or indented lines take under 0.1 s.

**Cause, in the library**: 97% of profile samples are in `scan_containers` of `pulldown-cmark` 0.13.6, the newest
version. For each line that continues a paragraph without indentation, its second loop walks every open container,
so the cost is the depth times the number of lines. With that loop skipped in a scratch copy of the library, one parse
went from 523 ms to 4.4 ms. The preview parses the same text the same way.

**Upstream ticket**: none for this case (2026-12-29, the project's GitHub issues searched for "quadratic", "lazy
continuation" and "scan_containers"). Not filed, by the operator's decision (2026-12-29).

**What walls each exit**: the loop is inside the parser, and skipping it outright was a measurement, not a correct
change, so a fix here would mean keeping a patched copy of the library for a document nobody writes. Every surface
needs the parse, so it cannot be left out either. **Reopen** if a later `pulldown-cmark` changes that loop.

## CLSD-15. A list indented with tabs can very rarely stay unnumbered

**Status**: Closed (no sound fix found; the operator's decision, 2026-12-29)

No text is lost or changed: the edit is made as asked, and only the numbers stay. An edit elsewhere in the list
usually puts them right.

**Observed** (2026-12-29, the renumbering's random test, 30 million random edits): 3 left a list unnumbered, all with
code blocks under items indented with tabs. No edit changed a number that was right, or the preview's structure.

**What walls each exit**: a wider number moves what is under it, and `counted` in `src/format/renumber.rs` has four
ways to do that beside tabs. In these three each would change what the preview shows, so the list is left alone, as
TDD 10.29 asks. Why all four fail there is not established. A fifth way for three edits in 30 million is not worth
its risk to ordinary lists. **Reopen** if one is met in a real document.

## CLSD-16. On macOS a freshly copied app can start without the file it was given

**Status**: Closed by the operator (2026-12-30). macOS loses the document; the app is never told of it.

**Platform**: Mac. **Scope**: Upstream. Measured on macOS 27.3.1, Apple M4 Pro.

`open -n -a Scribobulate.app FILE --args --instance NAME`, with a bundle copied to disk just before,
sometimes opens the welcome page and not the file. The file itself is untouched, and opening it again
works.

**What happens**: macOS announces a start by one Apple event, "open documents" (`odoc`) or "open
application" (`oapp`). In all 8 losses caught with logging the first event was `oapp` without a
document, 64 to 76 ms after the start, and no `odoc` followed, in the new copy or in the everyday one.

| Program | Bundle | Lost |
|---|---|---|
| Scribobulate, with the logging | copied anew each round | 8 of 110 |
| Scribobulate, with the logging, an earlier run | copied anew each round | 0 of about 138 |
| Scribobulate, without it | copied anew each round | 7 of 110 |
| Scribobulate, with the logging | one copy, started repeatedly | 0 of 480 |
| A bare AppKit program | copied anew each round, started twice | 4 of 100 first starts, 4 of 100 second ones |
| The same, `open -a`, in a later run | started just after the copying | 1 of 100 |
| The same | started about 1 minute after it | 2 of 100 |
| The same | started about 10 minutes after it | 0 of 100 |
| The same, opened from Finder with Cmd+O | copied by Finder within the second before | 2 of 50 |

So it happens from Finder too, and still a minute after the copying. Whether it ends is not known: at
1 to 2 losses in 100, a run of 100 often shows none. Nor is it known why the rate differs between runs.

**Perhaps not only after copying** (2027-01-02, macOS seat): two builds, each copied once and then started
repeatedly with `open -n -a APP FILE...`, lost the files in 2 of 28 starts (2.5 and 11.5 minutes after the
copying) and, for 1.4.0, in 1 of 11 (over 15 minutes after). Nothing logged the Apple events, and other
copies with the same bundle identifier came and went meanwhile, so that these are the same fault is inferred.

**Evidence that it is macOS's**: the bare AppKit program has none of our code and no GTK, declares the
same document types, and loses the document the same way: `oapp`, and no document in the 1.5 s it
watched. Its source and log are on the `mac` seat's machine, in `~/ScribobulateLostStart`.

**Upstream ticket**: none found. Nine web searches on 2026-12-30 (Apple Developer Forums, OpenRadar, Stack
Overflow, GitHub, Michael Tsai's blog), read by their summaries. None filed with Apple yet: a report
goes out only after the operator's review.

**Why not fixed**: the event is the same one a start without any file gets, so the app cannot tell the
two apart, and waiting longer gains nothing because no second event comes. Reopen if macOS offers
another way to learn what a start was for.

## CLSD-17. The macOS update helper does not check whose application it installs

**Status**: Closed (accepted by the operator, 2026-12-30, until the application has a Developer ID).

**Platform**: Mac. **Scope**: Production. Read from the code; not tried on a Mac.

The application checks a download's digest, then hands the open file to a helper, which replaces the
application's bundle (`updater/src/platform/mac/update/`). The helper takes that file from whoever
started it and runs `codesign --verify --deep --strict` on the new bundle, which finds damage and not
forgery. A program of the same user can therefore start the helper with a bundle of its own.

**What it is worth to such a program**: normally nothing, since it can replace the application
directly. It could matter only where macOS's protection of installed applications would stop the
program and not the helper.

**Why not fixed**: the build is signed ad-hoc, which names no signer the helper could require. It also
lacks the hardened runtime, so the same program could load its code into the application itself and
have the same standing; closing the helper alone would gain nothing. Both need a Developer ID, which
`packaging/macos/README.md` records as missing. Reopen when it lands: the helper must then require our
team's signature.
