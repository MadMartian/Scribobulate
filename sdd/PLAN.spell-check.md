# Plan: Spell Checking

**Status: set aside (operator, 2026-12-07); rubrics and architecture await operator review.** See
[Proposed TDD Rubrics](#proposed-tdd-rubrics). The mechanism is chosen and the facts it
rests on were measured on this machine's real GTK 4.6.9 / GtkSourceView 5.4.1,
not inferred (see [Measured findings](#measured-findings)). Per the SDD
plan-kickoff rule, propose TDD rubrics to the operator and get a response
**before** writing implementation code.

## Problem

Scribobulate is a Markdown **prose** editor with no spell checking. Prose is the
dominant content type it is used for, and every comparable editor flags
misspellings inline and offers corrections. The absence is felt in the one pane
where the user actually types — the editor `GtkSourceView`.

The requested feature, as the operator specified it:

1. Spell checking is **toggleable** — enable / disable.
2. **Toggling always refreshes the state.** Turning it on re-checks from scratch;
   turning it off clears. No cached or partial carry-over across a toggle.
3. Correcting a misspelled word is offered from the **context menu**.
4. It is reached from the **Edit menu** and the **editor's context menu**, and
   **not** the toolbar (operator, 2026-12-06). In the Edit menu it is an **Edit ▸ Spell Checker submenu** (operator,
   2026-12-06):

   ```
   Edit ▸ Spell Checker ▸  [ ] Enabled
                           ───────────
                           Ignore Word ▸  Globally
                                          <name> instance   (or "Default instance")
                           Language ▸  ( ) Automatic (<detected>)
                                       ( ) <each available dictionary>
   ```

   **Language** is the locale override: a radio list of every dictionary
   available (delivered or user-supplied), plus an Automatic entry that follows
   the locale.

   **Ignore Word** is sensitive only while the selection, or the caret when
   nothing is selected, is on a word currently flagged as misspelled. See
   [The Spell Checker submenu](#-the-spell-checker-submenu).
5. Every item has a menu access key; Enabled has no default shortcut but can be bound — see
   [Shortcuts](#shortcuts-rebindable-none-by-default).

### Shortcuts: rebindable, none by default

**Operator, 2026-12-06** (supersedes the earlier "menu access key only" ruling,
which predates keymaps). Every item has a menu access key. **Enabled** is a
keymap command (`data/keymaps/`, TDD §28) with **no default binding** on any
platform, so a reader can bind one. No other spell-checker item gets a keymap
entry: each acts on one word, or is a dynamic list.

## Measured findings

Five claims the design depends on. Each was **measured**, because each had been
either hedged in the research answer or was version-specific. Measured headless
under Xvfb on **GTK 4.6.9 / GtkSourceView 5.4.1**, with a throwaway probe that has
since been deleted — the numbers below are the artefact worth keeping, and
[the checks become real tests](#these-five-checks-become-gtktests-not-a-probe) at
implementation time.

### P1 — A foreign `GtkTextTag` SURVIVES GtkSourceView's re-highlighting. ✅

This was the fact flagged as most likely to decide the whole approach. Our own
`underline = Error` tag stayed applied across **all four** paths that re-highlight:

| Path | Tag still applied |
|---|---|
| after `apply_tag` | ✅ |
| after explicit `ensure_highlight` over the region | ✅ |
| **after a real edit on the same line** (the case that matters) | ✅ |
| after `set_highlight_syntax(false)` → `(true)` → re-highlight | ✅ |

Mechanism, researcher-sourced from `gtksourcecontextengine.c`: `highlight_region`
→ `unhighlight_region` iterates `ce->tags` and removes **only tags the engine
itself created**; our tag is not in that set. Engine tags are also deliberately
given *low* priority (`gtk_text_tag_set_priority (new_tag, ce->n_tags)`, commented
"lower than user tags"), so the engine owns fg/bg while we own `underline`, and
the split is stable across re-highlights.

**Consequence: the only reason to pay libspelling's portability tax is gone.**

### P2 — GtkSourceView already marks most skip-regions, but NOT all. ✅ / ⚠️

The markdown language definition populates the `no-spell-check` context class,
readable via `buffer.iter_has_context_class(&iter, "no-spell-check")` (present in
the `sourceview5` 0.10 bindings). Measured coverage:

| Region | Context classes | Correct? |
|---|---|---|
| prose | `[]` | ✅ check it |
| inline code span | `["no-spell-check"]` | ✅ skip |
| fenced code block | `["no-spell-check"]` | ✅ skip |
| link **destination** | `["no-spell-check"]` | ✅ skip |
| image path | `["no-spell-check"]` | ✅ skip |
| link **text** | `[]` | ✅ check it — link text *is* prose |
| **bare/autolink URL** | `[]` | ⚠️ **gap — would be flagged** |
| **HTML attribute value** | `["string"]` | ⚠️ **gap — `string`, not `no-spell-check`** |

This is a much better starting point than assumed — including the subtle
correctness of checking link *text* while skipping link *destinations*. But the
two gaps are real and must be closed, or the first document with a bare URL in it
teaches the user to switch the feature off.

### P3 — GTK's word iteration SPLITS `don't` and `well-known`. ❌ **Refutes the research answer.**

The research answer stated these are kept whole (UAX#29 MidLetter). **Measured
false** on this stack via `GtkTextIter::forward_word_end` / `backward_word_start`:

```
input:  They don't like well-known jargon.
output: ["They", "don", "t", "like", "well", "known", "jargon"]
```

So the API you would actually reach for hands a checker `don` and `t` as separate
words. This is precisely the "worse than no checker" outcome, and it would have
been discovered only after implementation. **The plan must own its own
tokenizer** treating `'` and `-` as word-internal.

The likely mechanism (unconfirmed, referred back to the researcher): Pango's log
attrs distinguish `is_word_boundary` (the UAX#29 predicate) from
`is_word_start`/`is_word_end` (Pango's own coarser word notion), and the
`GtkTextIter` word API is built on the latter. **The documentation's UAX#29 claim
and the behaviour of the function you call are not the same thing.**

### P4 — A whole-buffer re-tag does NOT move the viewport. ✅

Measured on a view configured exactly as the product configures it
(`WrapMode::Word`), scrolled to the middle of an 800-line document:

| | value | upper |
|---|---|---|
| before | 21363.00 | 43326.00 |
| after `apply_tag` over the entire buffer | 21363.00 | 43326.00 |
| after `remove_tag` over the entire buffer | 21363.00 | 43326.00 |

Delta **0.00** on both, both directions. **Consequence: the Reading-Position
Preservation CAM does not gain a row** (see the Obligations section).

**How this measurement was nearly a false PASS**, recorded because the near-miss
is the lesson: the first version of the probe used short filler lines, so
`WrapMode::Word` was **inert** — nothing could re-wrap, and the run "passed"
while testing nothing. The fixture now uses long lines and **asserts the
precondition loudly** (wrapped line height 54 vs single-line 18, a 3× check that
aborts the probe if wrapping is not actually happening). This is the GEP-11
shape: a measurement that fails on an earlier precondition proves nothing about
the thing under test.

### P5 — Tagging does NOT dirty the document. ✅

Checked because the failure would have been silent and severe: if applying tags
marked the buffer modified, then merely *switching spell-check on* would mark
every open document dirty, badge every tab, enable Save, and prompt "unsaved
changes" on close — without the user having typed a character.

| | before | after whole-word `apply_tag` |
|---|---|---|
| `buffer.is_modified()` | false | **false** |
| buffer text identical | — | **true** |

Safe on both counts, and safe for two independent reasons — GTK does not set the
modified flag for a tag-only change, *and* this project's dirty test is
`editor_text() != *saved_baseline` (`TabState::is_dirty`), a pure text comparison
that tags cannot perturb even in principle. Recorded so nobody re-derives it.

### These five checks become `#[gtk::test]`s, not a probe

The probe that produced the numbers above was an `examples/` binary, and it has
been **deleted rather than kept**. Keeping it would have been the worse choice on
both counts that matter:

- **As a build target it rots.** A product tree carrying a scratch example nobody
  runs is maintenance surface with no owner, and its value expires the moment its
  findings are written down — which they now are, with numbers.
- **As a verification mechanism it is weaker than what we already have.** P1, P2
  and P4 are not one-time facts; they are **ongoing invariants that can silently
  regress under us**. If a GtkSourceView update changes `no-spell-check` coverage,
  or starts touching foreign tags, the feature degrades quietly and no example
  anyone has to remember to run will catch it.

So at implementation time these become **headless `#[gtk::test]`s** alongside the
feature. That is strictly better for the cross-platform question too: the ports
get the checks **automatically when they run the suite**, on their own
GTK 4.22 / GtkSourceView 5.x, instead of being asked to remember to run a
throwaway binary before someone deletes it.

Three earn a permanent test (P1 tag survival, P2 the coverage table, P4 the
viewport). P3 becomes the tokenizer's own boundary-table unit test — pure, no
display. P5 needs no ongoing test: it is a property of GTK plus a text comparison,
neither of which can drift.

### ScrAP Finding

`GtkTextIter`'s word API splits `don't` and `well-known` — it is not the UAX#29 boundary predicate (whatever UAX#29 is, smells like a dead reference).  During planning out this feature, this anti-pattern surfaced and poses as a candidate for entry into the register.

**Symptom**: word-level processing built on `GtkTextIter::forward_word_end` / `backward_word_start` returns fragments. Measured on GTK 4.6.9, iterating `They don't like well-known jargon.`:

```
["They", "don", "t", "like", "well", "known", "jargon"]
```

For a spell checker this is fatal in a way that is worse than not shipping: `don` and `t` are both "misspelled", so ordinary correct English prose is underlined everywhere, and the user turns the feature off permanently within a minute of meeting it.

**What was tried / how it was nearly missed**: a sourced research answer stated the opposite — that GTK/Pango word breaks implement UAX#29, under which an apostrophe is `MidLetter` and `don't` is a single word, and that hyphenated compounds are "typically" one word. That is a true statement *about UAX#29*. It is not a true statement about the function you call. The claim was flagged as worth verifying only because a hedge ("typically") appeared in it, and the measurement then refuted the unhedged half too.

**Root cause**: Pango computes several distinct per-character predicates into its log attrs, and two of them are easy to conflate — `is_word_boundary` (the UAX#29 notion) versus `is_word_start` / `is_word_end` (Pango's coarser "a word for editing purposes" notion, which treats punctuation as separating). `GtkTextIter`'s word-movement API is built on the latter, because its job is *caret movement for a text editor* — where stopping at the apostrophe in `don't` is arguably the right editing behaviour — not linguistic segmentation. The API is not broken; it is answering a different question from the one a spell checker asks.

**Resolution**: own the tokenizer for any *linguistic* consumer.

- Treat `'` and `-` as word-internal when they fall **between** letters (so `don't` and `well-known` survive, while a trailing possessive `students'` and an em-dash still break).
- Keep it display-free and unit-test the boundary table directly — `don't`, `well-known`, `rock'n'roll`, `students'`, `state-of-the-art`, an em-dash — rather than through a widget.
- `GtkTextIter`'s word API remains correct for what it is for: caret movement, double-click selection, and word-wise delete.

**Lesson**: two levels. Concretely — **a documented standard name is not an API contract**; "implements UAX#29" describes a specification, and the binding you reach for may expose a different, coarser predicate for its own good reasons. Generally — this is the cheapest possible class of finding to verify (one probe, one line of output, no display needed) and the most expensive to discover after implementation, because by then the tokenizer is load-bearing under a feature. When a claim is about *what a specific function returns for a specific input*, measure it; the cost is minutes and the alternative is a rewrite.


## Obligations — the CAM analysis

The operator's instruction was that this "requires CAM compliance because we're
changing something that affects the edit pane". Working out *which* matrices
apply is the substance of that. Three are in scope, one is out, and each verdict
is recorded with its reasoning, because "that CAM doesn't apply here" is exactly
the move that ships a latent gap.

### 1. Action CAM — Edit action. Applies in full.

| Obligation | How it is satisfied |
|---|---|
| Menu-bar item (Edit menu) | Edit ▸ Spell Checker submenu, from `SPELL_SUBMENU` ([submenu](#-the-spell-checker-submenu)); "Enabled" renders checkable |
| Toolbar section | **None — Granted CAM exception** (operator, 2026-12-06), see [submenu](#-the-spell-checker-submenu) |
| Context menu | The same table, as `contextmenu.rs` already does for `ANNOTATE_SUBMENU`. **See the caveat** |
| Shortcut surfaced everywhere it is mirrored | Enabled: from the resolved keymap, like every keymap command (none bound by default) |
| Single `GAction` source of truth | Stateful boolean `win.spell-check` and plain `win.spell-ignore-word`; every surface binds them by name |
| Consistent enabled/sensitivity | One rule per action in `window/actions.rs`; Ignore Word's follows the selection/caret |

**The context-menu cell has a wrinkle that must not be papered over.** That menu
must carry *two different things*:

- the **toggle** (the `EDIT_CMDS` row — free, it comes with the table); and
- the **suggestions** for the word under the pointer — dynamic, variable in
  number, and not a command in any table.

Only the first is delivered by adding a table row. The second is new machinery in
`contextmenu.rs` and is the bulk of the UI work.

**The "toggleable action" sub-matrix does NOT apply.** CAM.md scopes "toggleable"
to an action that *applies-or-removes a markup* (bold, heading, quote) and
requires reverse-on-reapply, applied-state detection, and empty-selection
behaviour. `win.spell-check` is a **stateful mode toggle** — the
`win.auto-reload` / `win.allow-outside-links` shape. It mutates no document text
and produces no markup to detect. The word "toggle" appearing in both is a
collision of vocabulary, not of obligation. Recorded so nobody hunts for a
reverse-on-reapply test that should not exist.

### 2. Reading-Position Preservation CAM — does NOT apply. Measured, not assumed.

Requirement 2 means enabling the checker tags the **entire buffer** in one pass,
which is the largest possible re-tag — and that matrix exists because the
viewport silently jumps toward the top when `upper` transiently shrinks during
GTK's lazy line-height re-validation.

**P4 measured a delta of exactly 0.00 in both `value` and `upper`**, for both
apply and remove over a whole 800-line wrapped buffer. An underline changes no
metrics, and on 4.6.9 the tag application does not trigger the re-validation that
causes the clamp.

This is a *measured* "does not apply" with a reproducible probe, not an
intuition — which is the standard this matrix demands, since a wrong answer here
ships a viewport jump on an event nobody thought was scroll-perturbing.

**One residual risk this does NOT cover, and the implementation must respect:**
the initial full-buffer pass on a **freshly loaded, cold** view could run
concurrently with session-restore's scroll restore, which *is* a
`notify::upper`-driven progressive restore (ScrAP-115). P4 measured a *warm,
settled* view. The mitigation is ordering, not tagging: **do not start the first
spell pass until the restore has converged.** Verify this specific interaction
during implementation rather than assuming P4 covers it — it does not.

### 3. Derived-view CAM — applies by analogy, and is where the real latent gap lives.

The set of misspelled ranges is a **projection of document content** — recomputed
from the text, holding no truth of its own, able to disagree with what the user
sees without the user being able to tell. That is the Derived-view CAM's
definition almost word for word. It differs from existing rows only in *where* it
is displayed: in the document pane rather than a mirror surface.

That difference does not exempt it. The four event classes map straight on:

| Class | Event | What goes stale |
|---|---|---|
| **A** in-session mutation | typing, a format action, **undo/redo**, task-checkbox toggle | Tags over edited text; undo especially, since it rewrites ranges without a normal edit gesture |
| **B** persistence event | **external reload** (live and prompted), open, new | The buffer is **replaced** — every tag on it is gone and the underlines simply vanish |
| **C** in-place view rebuild | theme switch, zoom, view-mode switch, live-preview re-render | Tags live on the buffer (P1), so they survive a *view* rebuild — but a buffer swap is class B |
| **D** host change | **tab switch**, tab close, cross-window move / pop-out, session restore, deferred background-tab materialise | A tab materialised in the background has never been checked |

**Requirement 2 must not be mistaken for the answer to any of these.** "Toggling
always refreshes" gives the user a manual way to force a re-check — but CAM.md
states plainly that *"it corrects itself on the next tab switch / mode switch /
reload" is a **fail**, not a mitigation*, and "the user toggles it off and on
again" is a worse version of that excuse. Requirement 2 is a **guarantee about
the toggle**, not a licence for the other events to be stale.

So this feature needs **one choke point** — `refresh_spelling(tab)`, in the shape
of `refresh_outline` / `refresh_annotations` — that every event above calls, with
the toggle as merely one caller. A new Derived-view CAM row naming that choke
point is part of the deliverable.

The CAM's one legitimate deferral applies: a **background tab** may carry
unchecked text provided it is checked on activation, via the existing
`materialize_deferred_preview` path. Nothing on screen may be stale.

### 4. Document Rendering CAM — does NOT apply.

It governs "how document **markup** is rendered in the **preview**". A spelling
underline is neither markup (not in the document, does not round-trip through
save/reload, no source syntax) nor preview. Its container-context, copy-fidelity
and undo-atomicity rows are all meaningless for a decoration that is not document
content.

**Operator's ruling, and the sharper form of the reason: the feature applies only
to the editor pane, because that is the pane where a correction can actually be
made.** That is a stronger boundary than "the checker happens to run on the
editor". The preview is read-only, so a misspelling shown there would be a defect
the user cannot act on — the underline would be an accusation with no remedy.
Spell-checking the preview is therefore **out of scope by design, not by
omission**, and a future reader should not "complete" the feature by extending it
there.

**Two of its concerns are imported anyway**, being real here even though the
matrix is not:

- **Theme sourcing** (row 9 / POLICY "no hard-coded styling"): resolved by *not
  setting a colour at all* — see [Styling](#styling-the-underline).
- **Zoom** (row 13): **not applicable — verified, not assumed.** Zoom never
  reaches the editor pane, on two independent counts: `apply_zoom` returns early
  when there is no preview scroller (`// edit mode: nothing to zoom`), and its CSS
  rule is selector-scoped to `textview.scrib-preview`, a class the editor's
  `sourceview::View` does not carry. So there is no zoom level at which the
  editor's type scale changes, and the underline has nothing to track.

  One nuance worth recording so the Reading-Position CAM's row 1 is not misread as
  contradicting this: that row marks the **Editor** column ✓ for zoom, but that is
  about *preserving the editor's scroll* — in split mode the preview's
  post-re-render validation can drag the editor through scroll-sync (which is why
  `rerender_and_restore_scroll` forces the editor as sync driver before the swap).
  It is not a claim that zoom rescales the editor. Both statements are true.

## Approach

### Decision: pure-Rust `spellbook` + vendored Hunspell dictionaries selected by UI locale, driving our own tags and menu.

The options, and why the others lose:

| # | Option | Verdict |
|---|---|---|
| 1 | **`libspelling`** (GNOME/GtkSourceView-5) | ❌ **Unusable.** Floor is gtk4 **≥ 4.8** / gtksourceview **≥ 5.6** even at its oldest release (0.2.1); main needs **≥ 4.15.5** / **≥ 5.10**. Our compile surface is **4.6**. Also **no maintained crates.io binding** — we would own gir/sys — plus a Windows/macOS packaging tax. See [What upgrading to 4.8 would cost](#what-upgrading-to-48-would-cost) |
| 2 | **`gspell`** | ❌ GTK3-era; its GTK4 successor *is* libspelling |
| 3 | **`spellbook` (pure Rust)** | ✅ **Chosen.** 0.4.2, released 2026-06-03, MPL-2.0, used by Helix, reads Hunspell `.aff`/`.dic`, **produces suggestions**. No C dependency for the ports to vendor |
| 3b | `zspell` | ❌ Suggestions behind an `unstable-suggestions` feature; last release 2024-06 |
| 4 | **`enchant`/`hunspell` FFI** | ❌ `hunspell-rs` last released 2022-09; C dependency cost without the integration benefit; an OS dictionary matrix to support |
| 5 | Defer | ❌ Recorded so it is not re-proposed |

### What upgrading to 4.8 would cost

The operator asked what the impact of moving the baseline to GTK 4.8 would be, so
that libspelling 0.2.1 comes into range. Answered with facts rather than
impressions, because it is a reasonable question with an unobvious answer.

**It is not one upgrade, it is two.** libspelling 0.2.1 needs gtk4 ≥ 4.8 **and
gtksourceview ≥ 5.6**. This machine has GtkSourceView **5.4.1**. So the
GtkSourceView floor binds independently of the GTK one, and both would have to
move.

**Neither is available from the distribution.** This machine is Ubuntu **22.04.5
LTS**, and `apt-cache policy` reports the candidate versions as *identical to the
installed ones* — `libgtk-4-1` 4.6.9, `libgtksourceview-5-0` 5.4.1. There is no
newer package to upgrade to. Moving the baseline therefore means leaving the LTS's
packages entirely — a PPA, a Flatpak runtime, or a source build — **not only on
this development machine but on every Linux user's machine**. That converts a
library choice into a distribution-support decision.

**The compile-surface change itself is trivial and is not the cost.** Enabling
gtk4-rs's `v4_8` feature is a one-line `Cargo.toml` edit. What it buys is API; what
it costs is that the binary no longer runs against a 4.6 runtime — which is what
the current LTS ships.

**The dominant cost is unchanged by any version bump: there is no maintained
crates.io binding for libspelling.** We would own the gir/sys generation and its
ongoing maintenance, for a C library, across three platforms — on top of the
macOS/Windows packaging work. That cost is identical at 4.8 and at 4.22, so
upgrading does not reduce it.

**And 0.2.1 is the *old* release.** libspelling's main branch has already moved to
gtk4 ≥ 4.15.5 / gtksourceview ≥ 5.10. Adopting 0.2.1 means adopting a superseded
version of an actively moving library and facing this same question again on the
next bump.

**The decisive point, though, is that P1 removed the reason to want it.** The one
thing libspelling offered that we could not easily do ourselves was cooperating
with the syntax-highlighting engine — and P1 measured that **no cooperation is
needed**: our tag survives every re-highlight path. What remains of libspelling's
value is a dictionary and suggestions, which `spellbook` supplies as a pure-Rust
crate with no portability cost at all.

**Conclusion: the upgrade is expensive, it is a project-wide decision with a blast
radius far beyond this feature (every anti-pattern entry keyed to 4.6 behaviour,
both ports' assumptions, and the supported-distribution story), and it would buy
something we have measured that we do not need.** If the baseline is ever raised,
it should be for reasons of its own — not to enable a spell checker that does not
require it.

**Why the DIY route is cheaper here than it would be for a typical app**, which
is what makes this an easy call rather than a compromise: we already hand-roll
the context menu (a `GtkPopover` of `GtkButton` rows rebuilt per right-click, with
its own `GtkStack` submenu machinery), we already own a `GtkTextTag` set and a
theme engine, and **P3 means we must own word iteration regardless**. An
integrated library would be supplying dictionary + suggestions + iteration; we
only actually want the first two, and P1 removed the one thing it could have
supplied that we can't easily do ourselves.

### Where the enabled flag lives

**Application preference, persisted per instance** in `session.toml` beside
`play_animations` (`src/session/schema.rs`), the precedent for an app-wide
reader choice. It is applied to every window's editor pane and is not
per-document. Being per instance, `--instance Work` keeps its own on/off. The new
key needs a `SCHEMA.md` entry, and an older session file without it restores
**off**.

Because it is app-scoped, **every open window's action state must follow a
change**, in the shape of the existing `re_render_all_windows` fan-out.

### What counts as a word

Two layers, because P2 and P3 each rule out doing it with one:

1. **Skip-regions — derived by `pulldown-cmark` on the worker** (code spans,
   code blocks, link and image destinations, HTML, bare URLs). GtkSourceView's
   `no-spell-check` class was the first choice, but the
   [spike](#spike-where-the-time-goes-measured-2026-12-06) measured that reading
   it for a whole document forces main-thread highlighting (113 ms per MB).
   Link text stays checked.
2. **Tokenization — ours, not GTK's.** P3 rules out `GtkTextIter`'s word API.
   Treat `'` and `-` as word-internal; unit-test the boundary table directly
   (`don't`, `well-known`, `rock'n'roll`, an em-dash, a trailing possessive
   `students'`). This is display-free logic and belongs in a pure module, tested
   without a display.

### Styling the underline

`GtkTextTag` with `underline = PangoUnderline::Error`, and **deliberately no
`underline-rgba`**. This satisfies POLICY's no-hard-coded-styling rule by
*setting no colour at all* rather than by sourcing one: GTK draws the error
underline itself. There is **no standard `GtkSourceStyleScheme` "spelling" style**
to own it, so the style scheme stays responsible for syntax colours only.

Worth noting plainly: this means the underline colour is **not themeable by us**,
by design. That is the correct trade — a literal would violate policy, and
inventing a theme key for something GTK already draws would be a second source of
truth.

### Spike: where the time goes (measured 2026-12-06)

Release builds, this machine, `spellbook` 0.4 with `en_US` and GTK 4.6.9 /
GtkSourceView 5.4.1. The corpus is every `sdd/*.md` file joined together
(1.3 MB, 197k words), plus the same text ×4 (5.1 MB).

| Step | Thread | 1.3 MB | 5.1 MB |
|---|---|---|---|
| Load dictionary | worker | 10 ms, +4.4 MiB resident | — |
| Copy the editor's text out (`buffer.text()`) | **main** | 0.9 ms | 9 ms |
| Tokenize | worker | 11 ms | 64 ms |
| Check every word | worker | 20 ms (0.10 µs/word) | 110 ms |
| Force-highlight the whole buffer (needed before `no-spell-check` can be read) | **main** | **113 ms** | **430 ms** |
| Walk the `no-spell-check` regions once highlighted | main | 3 ms | 8 ms |
| Apply underlines, 1 per 26 words | **main** | 21 ms (7.7k) | 61 ms (31k) |
| Remove every underline | main | 6 ms | 41 ms |
| Suggestions, one typical typo | worker | **10–40 ms** | — |
| Suggestions, one very long token (100+ chars) | worker | up to **750 ms** | — |

What this shows:

1. **Checking is cheap. The two costs that matter are main-thread GTK work, and
   suggestions.**
2. **Reading `no-spell-check` from GtkSourceView is the largest main-thread cost.**
   GtkSourceView only tags the regions it has highlighted, so a whole-document
   read forces highlighting on the main thread. This reverses the
   [What counts as a word](#what-counts-as-a-word) decision: skip-regions come
   from `pulldown-cmark` on the worker instead (already a dependency). That also
   closes P2's two gaps (bare URLs, HTML) and makes the result independent of
   each platform's `markdown.lang`.
3. **Suggestions must not run on the main thread**, and very long tokens need a
   length cap.
4. **Tag application should be a diff** against the underlines already applied,
   so the main thread's cost tracks what changed, not the document's size.

### ✅ Design rules (operator, 2026-12-06)

- **Off means no work.** No dictionary, no job, no tags, no timer, no signal
  handler of its own. The one remaining cost is an "is it on?" check inside the
  existing debounce callback, which runs anyway for the outline. Off is the
  default.
- **On powers everything up.** It loads the dictionary and ignore lists and
  checks every open editor. Off cancels any job in flight, removes every
  underline and drops the dictionary.
- **Checking runs off the main thread on a copy of the text**, so no locks are
  needed. Any edit bumps the tab's generation and cancels the running job; a
  result whose generation is stale is discarded.
- **Only what changed is checked** (operator). While on, the editor's
  `insert-text` / `delete-range` record the changed ranges; the handlers are
  connected on enable and disconnected on disable. At the typing pause the job
  gets the whole text (copying costs about 1 ms per MB), the changed ranges and
  the previous skip map. It re-parses skip-regions for the whole document
  (`pulldown-cmark`, measured at about 7 ms per MB, so an opened code fence
  reclassifies the text after it correctly). It then checks only the words in
  the changed ranges plus any text whose skip status changed. Each changed
  range is widened to whole words on both sides in the new text, so a mid-word
  cut or paste checks the word it produced. A deletion is recorded as an empty
  range at its point. Pending ranges shift with every later edit until the job
  is sent. GtkTextTags move
  with the text, so unchanged text keeps its underlines untouched. A job
  cancelled by a newer edit hands its ranges on to the next one, so none is
  lost.
- **Only the tab on screen is refreshed in every window; other tabs catch up when shown**
  (operator). A settings change (on/off, language, ignore list) bumps an
  instance-wide settings epoch. Each tab records the epoch it was last brought
  in line with, and on being shown compares the two and reconciles if they
  differ. "On screen" means each window's active tab.
- **Ignoring a word needs no check.** Removing the underlines on that word is
  enough.
- **The editor-only view has the debounce.** The 300 ms debounce in
  `window/livepreview.rs` runs in Edit and Split modes alike.

### ✅ The Spell Checker submenu

Edit ▸ Spell Checker holds **Enabled** (`win.spell-check`, stateful boolean),
a separator, **Ignore Word ▸** (Globally / *this instance*) and **Language ▸**
(a radio list: Automatic, then each available dictionary; a stateful string
action). It follows the **Edit ▸ Annotate** precedent: one table
(`SPELL_SUBMENU`, beside `ANNOTATE_SUBMENU` in `src/app/menubar.rs`) that the
menubar and the editor's context menu both build from, so they cannot drift.
The Language list is dynamic, rebuilt in place like View ▸ Documents. The
submenu rows and each item need mnemonics unique within their menu.

**No toolbar presence** (operator, 2026-12-06): the checker is a set-and-forget
preference, and every other command acts on one word, which a toolbar button
cannot point at. This is a Granted CAM exception to record in CAM.md.

**Ignore Word's target and sensitivity.** Its target is the flagged word the
selection exactly covers (surrounding whitespace trimmed); with no selection, the
flagged word the caret is in or touching. Anything else (a selection spanning
more than one word, an unflagged word, a `no-spell-check` region, the checker
off) makes it insensitive. Sensitivity follows the caret and selection, so it
recomputes on `mark-set` and when a spelling pass changes the flagged set: a
handler on a continuously firing signal, which brings CAM.md's matrix for those
handlers into scope. In the context menu it targets the word **under the
pointer**, captured at click time like the corrections.

**It replaces both "Add to Dictionary" and "Ignore All".** Its two scopes are
the real distinction the reader needs ([Ignore lists](#ignore-lists--global-and-per-instance)).

**💡 No caret-word exclusion (proposed).** The earlier plan never underlined the
word the caret was in, to avoid flagging half-typed words. The operator's review
found that this defeats Ignore Word from the caret or a selection. With the
check running only after the 300 ms typing pause, the pause itself is the guard,
so the exclusion is dropped entirely, along with the caret-move trigger it
required.

## Further considerations

Concerns that are neither the mechanism nor a CAM cell, but each of which can
sink the feature or violate a project rule if left to implementation time.

### CAM exception — GRANTED

The **"Correct to *word*" rows cannot satisfy the Action CAM**: its cells demand a
menu-bar item and a toolbar button, and a correction command can have neither — it
is generated per right-click and its label *is* its argument, so there is no stable
command to place on either surface. Those two cells are not inconvenient here,
they are meaningless.

**Approved by the operator at plan time and to be recorded in CAM.md's Granted CAM
exceptions list.** Scope: the dynamic correction rows only. The `win.spell-check`
toggle is an ordinary Edit action and satisfies every cell normally.

### Undo atomicity — now a CAM obligation, not just a note

A correction is a programmatic buffer edit, and this project has already been
bitten here: `undo()`/`redo()` leave **no** undo barrier, so the next programmatic
edit merges into the redone group (GTK4Rs/AP-28). Without a barrier, undoing a
correction can swallow an unrelated preceding edit.

Flush an **empty `begin_user_action` / `end_user_action` pair** before applying the
replacement, then wrap the replacement in its own user action, so it is exactly one
undo step.

**Per the operator's ruling this is a CAM concern, and CAM.md is to be amended
accordingly** — the Action CAMs matrix gained an *"Atomically undoable"* invariant
row, scoped to commands that mutate the document buffer. This closed a real gap in
the matrices rather than only serving this feature: undo atomicity was previously
expressed **only** as Document Rendering CAM row 4, which binds on markup/rendering
features, so every *non-markup* buffer-mutating command — a spelling correction
being exactly one — had no matrix carrying the obligation at all. The two rows are
cross-referenced so they cannot drift.

### What the correction targets — pointer, not caret, and never the selection

The suggestions are computed for the word **under the pointer**, but the
replacement must be applied to *that* word, not to wherever the caret happens to
be, and it must not disturb an existing selection elsewhere in the buffer. Three
specific hazards:

- **Right-click does not necessarily move the insertion point.** Do not assume
  caret == click target; carry the word's offsets from the click through to the
  replacement.
- **Anchor by offsets captured at click time, but re-validate before applying** —
  the popover is non-modal and the debounced re-check can run while it is open.
  Applying stale offsets after a buffer mutation corrupts text.
- **PRIMARY-selection hazards are live here** (GTK4Rs/AP-120, a family this project
  has already hit): a selection change can be perturbed by unrelated machinery.
  Replacing a range while a selection exists elsewhere must not clobber it.

### Dictionary lifecycle — bound to the toggle state (operator decision)

**The dictionary's lifetime tracks the toggle, not first use.** Enabling loads it;
disabling **unloads** it. This was chosen over lazy-on-first-need, and it is the
better rule for a reason worth recording: it makes the resident cost **exactly
predictable from a state the user controls and can see**. Lazy loading would mean
the feature is "off" but the memory is still held, which is the kind of divergence
between visible state and actual cost that is impossible to reason about later.

It also composes cleanly with requirement 2: *toggling always refreshes the state*
becomes literally true at every level — enable ⇒ load dictionary, scan whole
buffer; disable ⇒ clear tags, drop dictionary. There is no cached middle state to
go stale.

- **At startup**, the persisted preference decides: on ⇒ load during
  initialisation; off ⇒ never touched, and a user who leaves it off pays nothing.
- **One process-wide instance**, resolved like `Config` — never per tab or per
  window, or resident memory multiplies by the tab count for zero benefit.
- **Measure against the footprint gate.** A dictionary is a "significant change"
  in the TDD §6 sense; record the RSS delta in both states rather than assuming it
  is small.
- **The unload must actually free.** Dropping the last reference is the point; if
  the dictionary ends up behind a `OnceCell`-style singleton it cannot be unloaded
  and the decision above is silently reversed. Choose the container accordingly.

### Toggle sensitivity — decided by the preference ruling

**The toggle is an application-wide preference** (operator decision), and that
settles the rule that was open:

- **It stays sensitive in preview-only mode.** A preference is something the user
  sets ahead of time; greying it out because no editor happens to be visible right
  now would be treating it as a mode. It has effect the moment an editor is shown,
  which is exactly what a preference should do.
- **It goes insensitive only when no dictionary is available** for the resolved
  locale, with the reason discoverable in a tooltip. An enabled toggle that cannot
  do anything is worse than a disabled one.

Being app-wide also means a change must propagate to **every open window**, in the
shape of the existing `re_render_all_windows` fan-out — one preference, every
window's action state and every visible editor following it immediately. A window
that keeps the old state until it is next touched is the Derived-view CAM's
"self-healing is a fail" case.

### 💡 Accessibility — on hold

**No ruling yet (operator, 2026-12-06).** The operator will rule only after
understanding which disabled readers use this editor, their physical
challenges, and the techniques they use to work productively with it. Until
then the plan makes no accessibility commitment beyond what the app already
does for every menu item.

### Ignore lists — global and per instance

**Operator decision: two persisted lists**, durable user data. A word on either
list is not flagged.

| Scope | Menu label | Location |
|---|---|---|
| Global | Ignore Word ▸ Globally | beside `config.toml` (`config::user_config_dir()`, shared by all instances, Windows-safe per GEP-42) |
| Instance | Ignore Word ▸ `<name>` instance / Default instance | the instance's state folder beside `session.toml` (`session::statedir::state_directory()`, which applies `--instance`) |

The default instance's list is its own, separate from Global.

- **Never `glib::user_config_dir()` or `glib::user_data_dir()`.** The first
  returns the GTK4Rs/AP-3 `XDG_CONFIG_HOME` redirect target; neither knows about
  `--instance`.

**Writing.** Use `atomic_io::write_atomic` (write-temp-then-rename) like every
other persisted file here, so a crash mid-write cannot truncate the list. Note
this brings the self-delete guard interaction into view if the file is ever
watched — it is not today, so do not add a monitor for it.

**Schema.** It crosses the application's boundary and is user-editable in
principle, so it needs a **`SCHEMA.md` entry** giving its exact shape. Keep the
format boring — one entry per line, or a small TOML table — and define the answers
that a register always needs: is matching **case-sensitive**? Is the list
**per-language** (an ignored word in an English document should probably not be
ignored in a French one)? What happens to an entry whose language is no longer
installed? Deciding these in SCHEMA.md now is far cheaper than migrating a file
format later.

**Scope interaction with the toggle.** The list is app-wide, like the preference —
but it must survive the dictionary being unloaded when the feature is switched
off. The ignore list is *user data*; the dictionary is a *resource*. Do not couple
their lifetimes.

### Where each obligation is tested

Worth settling now, because it changes how the code is factored:

- **Pure, no display**: the tokenizer and its boundary table, the skip-region
  supplement (bare URL / HTML attribute), suggestion ranking. These belong in a
  display-free module, unit-tested directly — the same discipline as `format/` and
  `outline.rs`.
- **`#[gtk::test]`, headless**: tag application over ranges, the `no-spell-check`
  filter against a real `GtkSourceBuffer`, the choke point firing on each event
  class, undo-step atomicity.
- **`tests/MANUAL-TEST.md`**: everything with a pointer in it — the context menu's
  suggestion rows, the degenerate click positions, and the toggle's visible
  refresh. Integration tests under `tests/` link only the crate's public API and cannot
  reach crate internals; keep the pure layer reachable from in-crate unit tests
  rather than planning an integration test that cannot be written.

## Deliverables checklist

- [ ] Edit ▸ Spell Checker submenu built from one `SPELL_SUBMENU` table (the
      `ANNOTATE_SUBMENU` precedent) feeding the menubar and the context menu, not
      the toolbar: Enabled, separator, Ignore Word ▸ (Globally / this instance),
      Language ▸ (Automatic + available dictionaries); mnemonics throughout.
- [ ] Record the two Granted CAM exceptions in CAM.md (correction rows; no
      toolbar) and the Action CAM "Atomically undoable" row. **Not yet done**:
      the plan earlier claimed both were, but no commit carries them.
- [ ] Ignore Word's sensitivity follows selection/caret on a flagged word, and
      there is no caret-word exclusion.
- [ ] On/off persisted per instance in `session.toml` (`play_animations`
      precedent, missing key ⇒ off); all open windows follow a change.
- [ ] One `refresh_spelling` choke point called by **every** event class A–D —
      not only by the toggle.
- [ ] Pure tokenizer owning `'` and `-`, unit-tested against a boundary table.
- [ ] Skip-regions: `no-spell-check` context class **plus** the bare-URL and
      HTML-attribute supplement.
- [ ] Dictionary resolved from the **UI locale** (exact tag → base language →
      feature unavailable, toggle insensitive), **unless a configured language
      override names one**. Never grade one language with another's dictionary.
- [ ] A documented place where a user drops in a Hunspell `.aff`/`.dic` pair for
      any language; it is found by the same resolution as delivered ones.
- [ ] `spellbook` + vendored `.aff`/`.dic` for the shipped locale set. **Verify each
      dictionary's own
      licence** — it is not the crate's licence — and measure resident memory
      against the footprint gate.
- [ ] Dynamic suggestion rows **inline at the top** of the context menu (≈3–5,
      the GNOME convention), above the static `EDIT_CMDS` rows, with a separator;
      "no word here" renders no spelling section at all.
- [ ] Degenerate click positions yield no spelling section: past end-of-line, in
      the gutter, on whitespace, inside a `no-spell-check` region.
- [ ] Coordinates: `window_to_buffer_coords(TextWindowType::Widget, x, y)` from
      the capture-phase gesture — **`Widget`**, not `Text`, or the mapping is off
      by the gutter width near the left margin.
- [ ] Ordering guard: the first full pass must not race session-restore's
      progressive scroll restore (see CAM §2's residual risk).
- [ ] `refresh_spelling` hangs off the **existing** 300 ms live-preview debounce
      (same trigger, same gates) — no second timer; inherit its `content_box`
      resolution and its in-timeout mode re-check.
- [ ] Incremental checking: changed ranges plus reclassified text only, on the
      shared `TextAnalysis` slot, cancelled by generation on any edit with its
      ranges carried forward; results applied to the checked ranges only.
- [ ] Settings epoch: on-screen tabs refresh at once, others catch up when shown.
- [ ] Zero work while off: no dictionary, job, tags, timers or own handlers.
- [ ] Empty `begin/end_user_action` barrier before applying a correction
      (GTK4Rs/AP-28); the replacement is exactly one undo step.
- [ ] Dictionary lifetime **bound to the toggle**: enable ⇒ load, disable ⇒ unload
      (and the container must actually permit the drop — not a `OnceCell`).
- [ ] Ignore list persisted per instance in the state folder beside
      `session.toml` (`session::statedir::state_directory()`), written via
      `atomic_io`, with a `SCHEMA.md` entry defining case-sensitivity and
      per-language scope.
- [ ] Dictionaries delivered as **separate files in each platform's package**
      (Linux, macOS bundle, Windows installer), found relative to the install;
      plus, on Linux, the system's Hunspell folders; plus the user
      `dictionaries` folder beside `config.toml`. Only the one in use is loaded.
      Deliver permissively licensed dictionaries only; document the user folder
      in the user manual.
- [ ] Locale resolved via **`glib::language_names()`**, not `LANG`.
- [ ] Preference change fans out to **every open window** immediately.
- [ ] Correction applies to the **pointer's** word by offsets captured at click
      time and re-validated before use; no selection clobbering.
- [ ] One process-wide dictionary instance; RSS delta measured
      against the footprint gate.
- [ ] Toggle sensitivity rule decided and applied uniformly (preview-only mode; no
      dictionary for the locale).
- [ ] Accessibility: on hold pending the operator's research ruling.
- [ ] A Derived-view CAM row naming the choke point. **No** Reading-Position row —
      P4 measured it out.
- [ ] TDD rubrics proposed to the operator **before** implementation (SDD
      plan-kickoff rule), including one for requirement 2 that asserts the
      *refresh*, not merely the flag flip.
- [ ] `tests/MANUAL-TEST.md` checks derived from each applicable CAM cell.
- [ ] P1 / P2 / P4 land as headless `#[gtk::test]`s beside the feature, so the
      ports verify them by running the suite rather than by hand.

## Architecture

The component map for this plan. **Edit it in place**: once you finish the
plan, it is binding, and anything built outside it is a departure to report.
It is grounded in TECH.md's module map and in the existing code. Four existing
pieces are reused rather than copied, and two of them must first be extracted
from where they live now.

### ✅ Spelling shares the word count's pool slot (operator, 2026-12-06)

GIO's shared I/O pool is fully budgeted, and `docio/budget.rs` asserts the
budget at compile time: Document 4, AnimationDecode 2, WordCount 1, plus the
crash-snapshot reserve of 3, is 10 of 10. The `WordCount` consumer becomes
**`TextAnalysis`** (cap 1), and word counts and spelling jobs run through one
single-slot gate. A spelling job is cancellable, so it never holds the slot long
(about 30 ms per MB measured). The word count can wait that long behind one.

Rejected options:
- ❌ **Lowering `Document` from 4 to 3.** That cap was measured, not guessed.
- ❌ **A dedicated GLib thread pool for spelling.** It would isolate spelling
  from document I/O, but it means changing POLICY's "the app starts no threads
  of its own" rule and building result delivery and panic capture by hand, which
  `gio::spawn_blocking` gives for free. **This is the fallback** (operator): if
  sharing the slot makes the status bar or the underlines feel slow, switch to
  it.

### Changed

- **`src/docio/budget.rs`**: the `WordCount` consumer becomes `TextAnalysis`.
  No new cap.
- **`src/window/statusbar.rs`**: its single-slot job gate (`Counter`,
  `RunningLatch`, `submit`/`run`) is **extracted** into `src/textjob.rs`, and
  the word count becomes one client of it. The behaviour is unchanged. Its
  responsibility shrinks.
- **`src/words.rs`**: unchanged rule. It becomes the spelling tokenizer's word
  rule too, so spelling, the word count and double-click selection agree on
  what a word is. Its header gains spelling as a consumer.
- **`src/theme/mod.rs`**: `SearchBases` (user config dir → per-user data dir →
  each system data dir, in order) is **extracted** to `src/datapaths.rs`.
  Themes become one client of it. Responsibility shrinks.
- **`src/window/livepreview.rs`**: the existing 300 ms debounce calls
  `window::spelling::refresh` alongside `refresh_outline`. The gates are
  unchanged: editor-visible modes only, and suppressed while loading.
- **`src/window/contextmenu.rs`**: **its responsibility grows.** It captures
  the word under the pointer at right-click time. It renders suggestion rows at
  the top, filled when the suggestion job returns, and the Spell Checker
  submenu from `SPELL_SUBMENU`, with Ignore Word acting on the captured word.
- **`src/app/menubar.rs`**: gains the `SPELL_SUBMENU` table beside
  `ANNOTATE_SUBMENU`, and Edit ▸ Spell Checker built from it. Language ▸ is a
  single app-wide `GMenu`, rebuilt in place when the set of dictionaries changes.
- **`src/app/appactions.rs`**: `app.spell-check` (stateful boolean) and
  `app.spell-language` (stateful string), shaped like
  `add_play_animations_action`. Being app-wide, they reach every window by
  construction.
- **`src/window/actions.rs`**: `win.spell-ignore-global` and
  `win.spell-ignore-instance`, with sensitivity from one place: the active
  editor's selection or caret on a flagged word.
- **`src/session/schema.rs`** (+ SCHEMA.md): `spell_check` (default false) and
  `spell_language` (absent = Automatic).
- **`src/config.rs`** (+ SCHEMA.md): `spell_check.suggest_max_chars` (default
  40, operator 2026-12-06: configurable).
- **`data/keymaps/*.toml`**, **`src/keymap/`**: an unbound `spell-check`
  command.
- **The choke-point callers**: open, reload, tab switch (the catch-up check), cross-window move,
  session restore, view-mode switch, and background-tab materialisation call
  `window::spelling::refresh`. These sites are in `window/{reload,tabs/…}` and
  `window/mod.rs`; each is a single call.
- **Packaging** (`packaging/linux`, `packaging/macos`, `packaging/windows`):
  install the delivered dictionaries under
  `<data dir>/scribobulate/dictionaries/`, with their licence files in the
  licences folder.
- **CAM.md**: two Granted exceptions (correction rows; no toolbar), the Action
  CAM "Atomically undoable" row, and a Derived-view row naming
  `window::spelling::refresh`.
- **TECH.md**, **`sdd/system-overview.svg`**: the new modules, the Concurrency
  model's third pool consumer re-described as text analysis, and the
  `spellbook` crate.

### New

- **`src/textjob.rs`**: the single-slot, latest-wins gate onto the
  `TextAnalysis` pool consumer. **Interface:** submit an owned job with its tab
  and generation; the result comes back on the main context; a newer
  submission for the same tab and kind supersedes a queued one and sets the
  running one's cancel flag. No GTK types.
- **`src/datapaths.rs`**: `SearchBases`, as extracted. **Interface:** the
  candidate directories for a given leaf, in search order. Pure.
- **`src/spell/`**: display-free; unit-tested without a display.
  - `skip.rs`: the regions never checked (code, link and image destinations,
    HTML, bare URLs), from `pulldown-cmark`. Text in, ranges out.
  - `check.rs`: the job body. It takes the text, the ranges to check (or the
    whole document), the previous skip map, a dictionary handle, the ignore
    lists and a cancel flag. It returns the ranges it checked, the misspelled
    ranges within them (character offsets) and the new skip map. It uses
    `words.rs` and `skip.rs`.
  - `dictionary.rs`: discovery over `datapaths` candidates plus, on Linux, the
    system Hunspell folders; locale resolution (`glib::language_names()`, then
    the override, then base language, then none); loading. It holds the one
    loaded dictionary as an `Arc` in a droppable slot, never a `OnceCell`.
  - `ignore.rs`: the global and instance lists. They are read at enable time,
    written with `atomic_io`, and shared with jobs as immutable `Arc`
    snapshots.
  - `suggest.rs`: suggestions for one word, under the configured length cap.
- **`src/window/spelling.rs`**: the GTK edge, and the only spelling code that
  touches GTK. It owns `refresh(tab)` (the choke point), the per-tab
  generation, changed-range accumulator, skip map and settings epoch, the
  instance-wide settings epoch, the underline tag, applying a result
  (clearing and re-tagging only the checked ranges, chunked across idles when
  large), enable and disable (power up / power down, including connecting and
  disconnecting the edit handlers), and applying a correction (a stale-offset
  check, then one undo step behind an empty user-action barrier).

### Retired

- Nothing is deleted. Earlier designs in this plan are superseded and never
  built: GtkSourceView `no-spell-check` reading, the whole-document check per
  typing pause, and the caret-move trigger.

### How they connect

```
livepreview debounce ─┐
choke-point callers ──┴─▶ window::spelling::refresh(tab)
                            │  off? → return              (the only cost while off)
                            │  copy text, generation += 1
                            ▼
                         textjob ──(TextAnalysis slot)──▶ spell::check
                            ▲                              ├ words.rs
                            │  ranges + generation         ├ spell::skip
                            └──────────────────────────────┘ dictionary / ignore (Arc snapshots)
window::spelling: generation current? → diff → apply tags

contextmenu ─▶ textjob ─▶ spell::suggest ─▶ rows filled in
app.spell-check  ─▶ window::spelling enable/disable on every window
app.spell-language / ignore actions ─▶ spell::{dictionary,ignore} ─▶ refresh every editor
```

Only owned data crosses the pool boundary: a `String` in, `Vec<Range>` out,
plus `Arc`s to immutable data. No GTK object leaves the main thread.

## Proposed TDD Rubrics

To enter TDD.md as **§29 Spell checking** when built. **Spelling underline**:
the error underline the checker draws under a word it does not recognise.
**Ignore scope**: *Globally* (every instance) or *this instance* (the running
one; the default instance is a scope of its own). **Checker settings**: whether
spell checking is on, the language in use, and the words ignored in scope.

### 29.1 A misspelled word in prose is underlined
- **Given** spell checking is on and a dictionary is in use
- **When** the editor shows prose containing a word the dictionary does not recognise
- **Then** that word carries a spelling underline, and correctly spelled words do not
- **And** a contraction or a hyphenated compound is judged as one word (e.g. `don't`, `well-known`), never as its fragments

### 29.2 Code, addresses and markup are never checked
- **Given** spell checking is on
- **When** a word sits in inline code, a code block, a link or image destination, a bare web address, or an HTML attribute value
- **Then** it never carries a spelling underline, whatever it spells
- **And** a link's visible text is prose and is checked

### 29.3 Only the editor is checked
- **Given** spell checking is on
- **When** a document is shown in the preview, alone or beside the editor
- **Then** the preview never shows a spelling underline
- **And** spelling is marked only where it can be corrected

### 29.4 Changing the checker settings refreshes what is on screen at once
- **Given** one or more windows with documents open, in any view mode
- **When** the reader turns spell checking on or off, chooses a language, or ignores a word
- **Then** the editor on screen in each window reflects the new settings at once: turned on or a new language, it is checked afresh; turned off, every spelling underline disappears; a word ignored, its underlines disappear
- **And** none of these waits for the reader to type, switch tabs or reload
- **And** every window's menus show the same state

### 29.5 A tab not on screen catches up when it is shown
- **Given** a tab that was not on screen when the checker settings changed
- **When** the reader brings it on screen, by clicking its tab or by any other route
- **Then** before it is shown it is brought in line with the current settings: checked afresh, cleared, or its ignored words un-underlined
- **And** a tab whose settings are already current is not checked again

### 29.6 Enabled is remembered per instance and starts off
- **Given** a first launch, or the reader's last choice in this instance
- **When** the application starts
- **Then** spell checking is off on a first launch, and otherwise is whatever the reader last chose in this instance
- **And** another instance keeps its own choice

### 29.7 Spelling underlines always match the text on screen
- **Given** spell checking is on
- **When** the editor's text changes or a document comes on screen by any route — typing, a formatting command, undo or redo, a task checkbox, a reload from disk, opening a file, switching tabs, moving a tab to another window, restoring a session
- **Then** once typing pauses, the on-screen editor's underlines match its current text
- **And** none is stale, and none waits for a toggle or a tab switch to correct itself

### 29.8 Checking waits for a pause in typing, then includes every changed word
- **Given** spell checking is on
- **When** the reader pauses typing
- **Then** every word the edit touched is checked, including the one the caret is in
- **And** no word is underlined or cleared while the reader is still typing

### 29.9 Only what changed is checked again
- **Given** spell checking is on and the document has been checked
- **When** the reader edits it
- **Then** only the words the edit touched are checked again, plus any text whose kind the edit changed (e.g. prose that an opened code fence turned into code)
- **And** text that did not change keeps its underlines without being checked again

### 29.10 An edit inside a word or a block re-checks what it produced
- **Given** spell checking is on
- **When** text is inserted, pasted, cut or deleted in the middle of a word or a block, including by undo or redo
- **Then** the whole word that results on each side of the edit is checked, e.g. a cut that joins two fragments into one word, or a paste that splits one word into two
- **And** a deletion is treated as a change at the point where it happened, so the word left around that point is checked
- **And** pasted text that changes what kind of text follows it (e.g. opening a code fence, or closing one) re-classifies that text

### 29.11 Checking never touches the document or the view
- **Given** a document open in the editor
- **When** spell checking marks or clears underlines anywhere in it
- **Then** the document is not marked changed
- **And** no undo step is added
- **And** the editor's scroll position does not move, including while a restored session is still settling the window's reading position

### 29.12 Right-clicking a misspelled word offers corrections
- **Given** spell checking is on and a word carries a spelling underline
- **When** the reader right-clicks that word
- **Then** the context menu opens with up to five suggested corrections at its top, separated from the rest

### 29.13 A correction replaces exactly the clicked word, as one undo step
- **Given** a context menu opened on a misspelled word
- **When** the reader chooses a correction
- **Then** that word, the one under the pointer, is replaced, whether or not the caret was in it
- **And** nothing else in the document changes, and an existing selection elsewhere is kept
- **And** a single undo restores the original word and nothing more

### 29.14 A correction never lands on changed text
- **Given** a context menu opened on a misspelled word
- **When** the document changes under the open menu so that the word is no longer where it was, or no longer the same word
- **Then** choosing a correction does not alter the document

### 29.15 Nowhere to correct, nothing offered
- **Given** spell checking is on
- **When** the reader right-clicks somewhere that is not a misspelled word — a correctly spelled word, whitespace, past the end of a line, the line-number gutter, code
- **Then** the context menu shows no corrections section at all

### 29.16 Ignoring a word, globally
- **Given** a misspelled word
- **When** the reader chooses Spell Checker ▸ Ignore Word ▸ Globally
- **Then** that word stops being underlined, in this and every other instance
- **And** it stays ignored after a restart

### 29.17 Ignoring a word, in this instance only
- **Given** a misspelled word
- **When** the reader chooses Spell Checker ▸ Ignore Word ▸ *this instance* (named after the running instance, or Default instance)
- **Then** that word stops being underlined in this instance
- **And** it stays ignored after a restart
- **And** any other instance still underlines it

### 29.18 Ignore Word acts on a word that is actually flagged
- **Given** spell checking is on
- **When** the reader opens Edit ▸ Spell Checker
- **Then** Ignore Word is available only while the selection covers exactly one underlined word, or, with nothing selected, the caret is in or touching one, and it acts on that word
- **And** from the context menu it acts on the right-clicked word, and is available only on an underlined one

### 29.19 The language follows the system, unless the reader picks one
- **Given** the dictionaries available to the application
- **When** the reader opens Spell Checker ▸ Language
- **Then** it lists every available language plus Automatic, which names the language it resolved from the system
- **And** the reader's choice is used for checking and is remembered per instance

### 29.20 No dictionary means no checking, never the wrong language
- **Given** Language is Automatic and no available dictionary matches the system language
- **When** spell checking is on
- **Then** nothing is underlined, and the menu says why
- **And** choosing a language from the list makes checking work
- **And** a document is never graded with another language's dictionary

### 29.21 A reader can add a language themselves
- **Given** a Hunspell dictionary for any language, whatever its licence
- **When** the reader places it in the documented dictionaries folder
- **Then** its language appears in Spell Checker ▸ Language and checks like a delivered one
- **And** a dictionary that cannot be read is left out and named in the log, and every other language is unaffected

### 29.22 Spell checking lives on the Edit menu and the context menu only
- **Given** any window
- **When** the reader looks for the spell checker's commands
- **Then** Edit ▸ Spell Checker and the editor's context menu offer the same items, in the same order and state
- **And** none is on the toolbar
- **And** every item has an access letter
- **And** none has a keyboard shortcut by default, though the reader can bind one to Enabled

### 29.23 Spell checking costs nothing while off
- **Given** spell checking is off
- **When** the application runs
- **Then** no dictionary is held in memory and no spell-checking work runs
- **And** turning it off releases the dictionary in use and stops any check in progress

### 29.24 Checking a large document never stalls the window
- **Given** a large document
- **When** the reader turns spell checking on, or edits it
- **Then** the window stays responsive while the check completes

## Will this work on Windows and macOS?

Assessed per component rather than as one verdict, because the risk is not evenly
distributed. Both ports build the same tree against **GTK 4.22 / GtkSourceView
5.x** (macOS/Quartz, Windows/MSVC via gvsbuild).

| Component | Portable? | Why |
|---|---|---|
| **`spellbook`** | ✅ **No risk** | Pure Rust, no C dependency, nothing for the ports to vendor. This is the single biggest reason the DIY route beat libspelling |
| **Our tokenizer** | ✅ **No risk** | Pure Rust and display-free. Note this makes P3's refutation *immunising* — if GTK's word iteration differs by platform or locale, we are not using it |
| **`GtkTextTag` + `underline = Error`** | ✅ Core GTK, stable API since 4.0 | |
| **P5 (tagging doesn't dirty)** | ✅ Core GTK semantics | And our `is_dirty()` is a text comparison, which is platform-independent by construction |
| **P1 (foreign tag survives re-highlight)** | 🟡 **Very likely** | The engine code is the same across the 5.x line, and the researcher read **5.10** while I measured **5.4.1** — the two agree. Worth confirming, not worth worrying about |
| **P4 (viewport unmoved)** | 🟡 **Very likely** | Core `GtkTextView` behaviour, but it is exactly the class of thing that has differed by backend before |
| **P2 (`no-spell-check` coverage)** | ⚠️ **Genuinely unverified** | The classification comes from the `markdown.lang` definition shipped *with GtkSourceView*, and the ports run a **different version**. A newer definition could classify bare URLs or HTML differently — in either direction |
| **Dictionary files** | ⚠️ **Design decision, easily got wrong** | See below |
| **Locale resolution** | ⚠️ **Design decision, easily got wrong** | See below |
| **Ignore-list path** | ⚠️ **Design decision, already corrected** | See below |

### The three portability decisions that matter more than the GTK questions

**1. Deliver dictionaries in every package — never depend on the system alone.**
A system dictionary folder exists only on Linux, so relying on it would leave
both ports with no dictionary. Each package carries the delivered set beside the
binary (operator, 2026-12-06: separate files rather than embedded, which keeps
the binary small and keeps any dictionary's licence apart from the app's
Apache-2.0). Linux additionally reads the system's Hunspell folders.

**2. Resolve the locale with `glib::language_names()`, not `LANG`.** Reading the
`LANG` environment variable is the reflex, and it is Linux-shaped: Windows does not
set it, so locale resolution would silently fall through to the `en_US` default
for every Windows user. GLib already abstracts the platform differences —
use it.

**3. The ignore-list path — the instance state folder.**
`session::statedir::state_directory()` already resolves correctly on all three
platforms (GEP-42) and already applies `--instance`.

### What the ports should actually do

**Nothing, until implementation — and then nothing special.** P1, P2 and P4 ship
as headless `#[gtk::test]`s beside the feature, so the ports verify them simply by
running the suite on their own GTK 4.22 / GtkSourceView 5.x. That is deliberate:
asking a port to remember to run a throwaway probe is a check that gets skipped,
and it would have to be re-run on every GtkSourceView bump anyway.

**P2 is the one where a differing result is plausible.** If the coverage table
differs on the newer language definition, the skip-region supplement changes size —
the design does not. When it happens, record the per-version answer in this plan's
table rather than replacing the 5.4.1 row; knowing *which* versions differ is the
useful part.

## Open questions

1. **~~Suggestion count~~** — **decided: up to 5.**
5. **💡 Caret-word exclusion** — proposed: **none**; the typing pause is the guard
   (see [the submenu section](#-the-spell-checker-submenu)).
6. **~~Language override~~** — **decided:** detect from the locale, overridable
   from Edit ▸ Spell Checker ▸ Language, a radio list of the available
   dictionaries plus Automatic.
7. **~~User-supplied dictionaries~~** — **decided:** a user must be able to add a
   Hunspell dictionary for any language, including ones whose licence bars
   delivering it with the app, with easy configuration and good documentation.
8. **~~Delivery of dictionaries~~** — **decided: separate files in each
   installer**, only the dictionary in use loaded; not embedded in the binary
   (supersedes "embedded in the GResource" below).
9. **~~Language choice persistence~~** — **decided: per instance**, in
   `session.toml` beside the on/off flag.
10. **~~Ignore scope~~** — **decided: two lists.** Edit ▸ Spell Checker ▸ Ignore
    Word ▸ **Globally** (every instance, the default included; beside
    `config.toml`) or ▸ **`<name>` instance** (the running instance only; its
    state folder beside `session.toml`). The default instance is a scope of its
    own, labelled **Default instance**, separate from Globally. A word on either
    list in force is not flagged. Supersedes the single Ignore Word command.
12. **~~User-supplied dictionaries~~** — **decided:** a `dictionaries` folder
    beside `config.toml`, shared by every instance.
11. **~~Toolbar~~** — **decided: no spell-checker items on the toolbar**; the
    context menu mirrors the whole Edit ▸ Spell Checker submenu. Needs a Granted
    CAM exception (toolbar cell).
2. **"~~Add to Dictionary~~" / "~~Ignore All~~"** — **decided: in scope, and
   persistent, per instance, beside `session.toml`.** Design recorded under
   [Ignore list](#ignore-list--persistent-per-instance).
   The residual sub-decisions are format-level (case-sensitivity, per-language
   scope) and belong in `SCHEMA.md` at implementation time, not here.
3. **~~Language selection~~** — **decided: the UI locale**, not a hardcoded
   `en_US`. Resolve the dictionary from the locale at startup, with a documented
   fallback chain when no dictionary is installed for it: exact tag (`en_GB`) →
   base language (`en`) → `en_US` → **feature silently unavailable** (the toggle
   goes insensitive rather than the checker underlining everything). Vendoring one
   dictionary while resolving by locale means a `fr_FR` user gets *no* checker
   rather than an English one grading French — the failure has to be absence, not
   nonsense. **This makes "which dictionaries do we ship?" a real packaging
   question** (size vs coverage), so it is called out here rather than buried.
4. **~~Zoom interaction~~** — **resolved: not applicable**, and your reasoning
   holds with a stronger basis than the preview-pane one. Verified two independent
   ways: `apply_zoom` early-returns when there is no preview scroller, and the zoom
   CSS is selector-scoped to `textview.scrib-preview`, which the editor's
   `sourceview::View` does not carry. Zoom cannot change the editor's type scale at
   all, so there is nothing for the underline to track. (The Reading-Position CAM's
   ✓ in row 1's Editor column is about preserving the editor's *scroll* across a
   split-mode re-render, not about rescaling it — not a contradiction.)
