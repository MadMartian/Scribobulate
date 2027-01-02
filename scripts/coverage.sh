#!/usr/bin/env bash
# Scoped coverage gate — POLICY.md § "Build pipeline" (coverage ratchet) states the rule; THIS SCRIPT
# is the source of truth for the values it turns on, the two floors and the scope. POLICY
# deliberately does not restate any of them: when the number lived in both places it
# drifted, and the floor sat ~2pt below the real figure, silently gating nothing.
#
# ── TWO LEGS OVER ONE SCOPE ───────────────────────────────────────────────────────────
#
# The gate measures the SAME 160 files twice and renders a floor verdict on each:
#
#   LEG A — unit tests only ................ FLOOR
#   LEG B — unit + the GTK integration suite  FLOOR_FULL
#
# **Why two.** With one unit-only number, code that is thoroughly tested by
# `#[gtktest::test]` bodies reads as 0% here, so landing it DROPS the figure — and the
# only lever the drop offers is to lower the floor. That happened twice (both drops are
# recorded below, with their causes), and the second one's own note said the quiet part:
# *"if this keeps happening, the gate is the thing to fix, not the floor."* A gate blind
# to fourteen points of tested code is measuring the wrong thing.
#
# Leg B is what fixes it. Tested GTK-wired code RAISES `FLOOR_FULL` instead of lowering
# anything; UNtested GTK-wired code lowers it, and there is no longer a reading in which
# that looks like ordinary drift. Leg A stays because it is the only leg that can see
# whether a decision core has been extracted at all — POLICY § Build pipeline's scope rule is that
# pure logic belongs in a headless test, and a full-suite figure alone would let every
# decision hide behind a live window.
#
# **THE ONE RULE THAT MAKES THIS A RATCHET AND NOT TWO NUMBERS:** `FLOOR` may only be
# lowered in a change that RAISES `FLOOR_FULL`. Lowering both, or lowering one and
# leaving the other, is the failure this split exists to prevent, and it is visible in
# any diff of this file. Nothing in the script can enforce it — a script cannot see
# history — so it is stated here, where the numbers are, rather than in POLICY where
# a second copy would drift.
#
# Both floors are no-regression RATCHETS, not targets — `--fail-under-lines` exits
# non-zero when scoped line coverage drops below one. Never lower either to make a run
# pass.
#
# FLOOR IS A WHOLE NUMBER, AND IT MOVES ONE WHOLE POINT AT A TIME. It rises only once
# measured coverage RELIABLY reaches the next integer — on every host that runs this
# gate, not on whichever machine happened to measure it. Coverage at 76.8 keeps a floor
# of 76; the floor becomes 77 when the figure reaches 77 with room to spare.
#
# This is the settled answer to a defect this file used to have twice over: a floor
# quoted to the second decimal tracked the TESTER as much as the tree (two hosts of the
# SAME platform measured 0.05pt apart, because a test read the ambient config directory),
# and every fractional re-derivation was itself a chance to copy the wrong column. A whole
# number is wider than any residual host-dependence in the scoped set, so it cannot be
# moved by one. ScrAP-123 carries the lesson.
#
# SUB-POINT MOVEMENT IS NOT A FINDING. Coverage drifting by fractions of a percent —
# between hosts, between runs, or across a change — is measurement noise and the
# ordinary consequence of work. Do not adjust FLOOR for it, do not explain it in a
# commit message, and do not raise it with the operator. The event worth reporting is
# the gate going RED: a whole point lost means real coverage was removed.
#
# READ THE RIGHT COLUMN WHEN YOU RAISE IT. `--summary-only`'s TOTAL row prints
# THREE percentages and the one this gate turns on is the THIRD:
#
#   TOTAL   24951  5609  77.52%   1788  371  79.25%   14634  3441  76.49%
#           └─ regions ─┘         └─ functions ─┘     └───── LINES ─────┘
#
# Region coverage leads the row and runs about a point HIGHER, so reading
# left-to-right sets the floor above what the run can ever reach and the gate
# then fails on correct code — which reads as "your change tanked coverage".
# (The old companion rule — round DOWN by 0.01, because the printed figure is
# rounded — is retired by the whole-number floor: a full point of margin swallows
# the rounding it existed to defend against. Reading the right column still matters,
# because regions run about a point higher, which is exactly one ratchet step.)
#
# THE SCOPE VERDICT IS NOT INTERCHANGEABLE WITH A FLOOR VERDICT, AND COMES FIRST. The set
# of files being measured is recorded in `scripts/coverage.scope` and compared on every
# run, because a change in WHAT IS MEASURED used to arrive disguised as a change in the
# percentage — see that file's header for the mechanism and the three times it happened.
# Only if the scope is unchanged is any floor verdict rendered at all; a ratchet compared
# across two different scopes measures nothing.
#
# **Leg B is scope-checked against the SAME manifest**, which is the whole reason its
# number is comparable to anything. Enabling the feature pulls the test scaffolding
# itself into the measured set (`testpump.rs`, the excursion rig), and coverage OF TEST
# CODE is meaningless — so `IGNORE_TESTONLY` removes exactly those, and then leg B's set
# is asserted to equal the manifest rather than assumed to. A seventh scaffolding file
# added later does not get quietly absorbed into the number; it is named, and the run
# stops.
#
# **What leg B's figure honestly is.** It still counts the `#[gtktest::test]` bodies that
# live INSIDE the 160 production files, and those are ~100% covered by construction, so
# the figure reads about 0.7pt higher than the production-only truth. That is the same
# distortion leg A already carries for `#[cfg(test)]` bodies in the same files, and it is
# harmless to a RATCHET, which compares a tree against itself. Do not read either figure
# as a claim about how much of the product is tested.
#
# Usage:
#   scripts/coverage.sh                 # the gate: both legs, three verdicts
#   scripts/coverage.sh --unit-only     # leg A only — the fast development loop.
#     # Prints PARTIAL and renders NO full-suite verdict. Never what the pipeline runs.
#   scripts/coverage.sh --html          # + HTML report from leg A (extra args pass through)
#   scripts/coverage.sh --update-scope  # rewrite scripts/coverage.scope from leg A,
#     # then carry on to both floor verdicts. Consumed here, not passed to cargo.
set -euo pipefail
cd "$(dirname "$0")/.."

# LOWERED 82 -> 80 by operator decision, and it was the SECOND instance of one cause —
# which is why the remedy below exists rather than a third recorded drop.
#
# Cause: wiring the disclosure fold splice to the live toggle added ~433 lines of
# GTK-wired production code — `preview/splice/install.rs`, `farscroll/settle.rs`,
# `window/foldsplice.rs` — un-gated from `#[cfg(test)]` because they now have a
# production caller. They are exercised by `#[gtktest::test]` bodies behind the
# `gtk-integration-tests` feature, which leg A deliberately does not enable, so they read
# 0% there.
#
# What was MEASURED before choosing this (so nobody re-derives it):
#   82.09  branch tip before the wiring
#   80.65  after it, unit-only — leg A
#   94.84  the SAME tree with `--features gtk-integration-tests`
# That last figure is the point: the code is not untested, and leg A cannot see fourteen
# points of it. The prescribed remedy was applied as far as it honestly goes —
# `keep_survivors`, `offset_below_viewport_top` and `restored_value` were extracted as
# pure cores with unit tests — and recovers a fraction of a point, not 1.4.
#
# RESOLVED by `FLOOR_FULL` and leg B. An earlier note here recorded that switching this
# gate to compile the GTK suite had been raised and DECLINED — correctly, because what
# was proposed was a REPLACEMENT: one full-suite number, floor recalibrated from 80 to
# near 94, and leg A gone. That would have retired the only measurement that can tell
# whether a decision core was ever extracted, and it would have been calibrated inside
# the change whose gate was failing. What landed instead is an ADDITION: leg A keeps its
# floor and its job, leg B answers the fourteen points, and the rule that `FLOOR` may
# only fall when `FLOOR_FULL` rises is what makes the pair a ratchet. The scope objection
# the old note raised was real and is met head-on — leg B is scope-checked against the
# same manifest, and refuses rather than absorbs a difference.
#
# LOWERED 76.76 -> 76.30 by operator decision. Recording it because the rule above says
# never to, and an unexplained drop is indistinguishable from the silent drift that rule
# exists to catch — so this is the deliberate exception, not the failure mode recurring.
#
# Cause: "Re-issue far scrolls once GTK has laid the document out" (2026-08-07) added two
# modules whose tests are real but INVISIBLE to this gate —
# src/farscroll.rs and src/saferizer/scrollpos.rs are GTK machinery (idle sources,
# adjustments, scroll calls) exercised by `#[gtktest::test]` bodies behind the
# `gtk-integration-tests` feature, which this unit-only run deliberately does not enable.
# So they read 0% here while being covered in the integration suite. Their uncovered lines
# alone took the total from >=76.76 to 76.20.
#
# What was measured before choosing this (so nobody re-derives it):
#   76.20  as that change left it
#   76.31  after extracting farscroll's pure decision cores and unit-testing them (15
#          tests, all mutation-verified). Small because test bodies count in the
#          DENOMINATOR too — 58 added lines bought 2 net covered production lines.
#   76.66  measured, farscroll.rs excluded from IGNORE entirely
#   ~76.77 predicted, both modules excluded — would have cleared the old floor untouched
# The exclusion route was offered and not taken; this is the recorded alternative.
#
# RAISED 76.30 -> 76.61 by the Back/Forward within-document navigation work (the feature
# of TDD 23.11-14, the decomposition that followed it, and the two traversal fixes).
# 76.62 printed, rounded down per the rule above. Recorded not because a ratchet step is
# notable, but because the arithmetic is counter-intuitive in BOTH directions and someone
# will otherwise re-derive it — this one change pushed the number down and up repeatedly
# before settling:
#
#   DOWN — it added GTK-wired code this unit-only run cannot reach, exactly the
#     farscroll/scrollpos situation above: ~49 lines across `preview/*` and
#     `winstate/registry.rs` for the feature (-0.26pt on their own), and 13 lines in
#     `src/saferizer/viewport.rs` for the GTK4Rs/AP-263 allocation gate (-0.06pt), a file that
#     reads 0.00% here (37 lines, 37 missed) while being covered in the integration suite.
#     The gate adds no decision core that could offset itself: the whole of its new logic
#     is one predicate over a GTK rectangle.
#
#   UP, more than paying for all of it — the decision cores went into
#     `winstate/navhistory/` WITH the unit tests that exercise them (99%+ across the tree),
#     and test bodies count in the numerator as well as the denominator. The decomposition
#     raised it again: splitting the pure core into place/record/maintain/decide gave the
#     two judgements the GTK half used to take inline (`departure_stamp`, `traversal_to`) a
#     home where they are unit-testable at all — 14 new tests, both files at 100%.
#
# The exclusion route is NOT taken for any of it, for the reason it was declined above: it
# was offered and refused once, and reversing that quietly inside a feature change would
# make the scope drift on a maintainer's convenience rather than on a decision. The honest
# alternative for the GTK4Rs/AP-263 gate specifically — contorting its predicate into a pure
# function over an integer so a unit test could reach it — was rejected as writing code to
# satisfy the metric rather than the reader.
#
# The trap that costs an afternoon: those unit tests count ONLY while they live inside a
# `#[cfg(test)] mod tests` in the file itself. Split them into a sibling `navhistory/
# tests.rs` and cargo-llvm-cov stops reporting the file at all (`sourcemap/tests.rs` is
# likewise absent from the summary) — 132 covered lines silently leave the denominator and
# the gate fails with nothing about the product having changed. Weigh that against the
# file-size soft limit before splitting a test module out; `preview/scroll.rs` and
# `window/outline_nav.rs` both keep theirs inline for this reason.
#
# RAISED 76.61 -> 76.77 by the GTK4Rs/AP-264 anchored-child navigation-key repair. 76.78
# printed, rounded DOWN to 76.77 per the rule above — the printed figure is already
# rounded, so 76.78 fails its own measurement. The arithmetic is the shape the note
# above predicts, in the favourable direction for once: the GTK half (`codeview/navkeys.rs`) lands in an
# already-IGNOREd path and so moves nothing, while the whole of the decision — the
# key->movement table and the focus-site rule — went into `src/keynav.rs` WITH its 14
# unit tests, in scope and at 99.26%. That is the extraction the scope rule asks for
# working as intended, not a windfall.
#
# RAISED 76.77 -> 76.86 by the GEP-54 fatal-handler test-hygiene fix. 76.87 printed,
# rounded DOWN per the rule above. Recorded only because the direction is the opposite of
# what the note two paragraphs up would predict: the change adds no product code at all —
# it is a test-only RAII guard plus its guard test — and `forensics/` is deliberately IN
# scope (see IGNORE below), so the added test bodies land in the numerator with almost
# nothing new in the denominator. A pure-hygiene change moving the ratchet is not an
# anomaly here; it is what "test bodies count too" looks like when the module is gated.
#
# RAISED 76.86 -> 76.96 by the annotations keyboard-navigation change. 76.97 printed,
# rounded DOWN per the rule above. The direction is again test-weighted rather than
# product-weighted: the walk's decision core (`annotations::step_index`) and the caret
# conversion (`saferizer::byte_offset_at_char`) are both pure and both land in scope
# fully covered, while the GTK halves they replaced — the action bodies, the viewer
# widget, the focus moves — are in excluded files. Extracting the choice out of the
# marker layer is exactly the move the scope rule asks for, so the ratchet moving is
# the mechanism working.
#
# RAISED 76.96 -> 77.01 by the GTK4Rs/AP-268 SIGTRAP fix. 77.02 printed, rounded DOWN per
# the rule above. Test-weighted again, and for the GEP-54 reason two notes up:
# `forensics/` is in scope, the product change is two lines (`SIGTRAP` in the const, its
# name in `signal_name`), and everything else is test bodies landing in the numerator.
#
# Recorded also as a live instance of the READ THE RIGHT COLUMN warning at the top of
# this file, because I walked straight into it: the same run prints 77.81% for REGIONS
# and 77.02% for LINES, and a floor set from the leading figure passes review, passes
# reading, and fails every run thereafter. The two columns being ~0.8pt apart is exactly
# wide enough to look like a plausible ratchet step.
#
# The aspiration is still 80%.
#
# 2026-08-15: 77.01 → 77.42, banked by the document-rename work. The gain is where
# the scope rule says it should be — `docio/rename.rs` (the filename rules and the
# rename primitive) and `winstate/decisions.rs` (the enablement predicate) are pure
# decision cores carrying the feature's real judgement, so the GTK half in
# `window/rename.rs` could stay thin. Read from the LINES column, per the warning
# above: the same run printed 78.29% for regions.

# LOWERED AGAIN 76.30 -> 76.00 by operator decision, and this one is a different KIND of
# lowering from the drop above: not a concession to new uncovered code, but a correction to
# a floor that was never reproducible.
#
# Cause: 76.30 was calibrated against ONE MACHINE. The first CI run of this gate on a
# hosted Linux runner measured 76.26% on the same commit that prints 76.31% here, and the
# whole 0.05pt is src/config.rs: `Config::load()` covers four more lines on the calibrating
# developer's box than on a fresh runner, because it reads the ambient config directory and
# takes a different branch depending on whose home directory it finds. The number was
# tracking the tester as much as the tree.
#
# So "never lower the Linux floor to make another platform pass" (POLICY § Build) is not
# what happened here — this IS Linux, twice, disagreeing with itself. A ratchet whose value
# depends on the host is not a ratchet; it is a number that happens to hold where it was
# set. 76.00 is below both readings with room for the same class of environment sensitivity
# elsewhere, and it is a ROUND figure deliberately: a floor derived to the second decimal
# from one host's run is precisely the false precision that produced this.
#
# The underlying environment dependence in src/config.rs is NOT fixed by this and remains
# worth removing — pinning a config dir the way `.cargo/config.toml`'s `[env]` already pins
# XDG_STATE_HOME would make both hosts take the same branch. Do that and the floor can be
# re-derived honestly and raised. Until then, treat any figure in the low 76s as
# host-dependent rather than as headroom.
#
# RAISE IT AGAIN as soon as farscroll.rs or saferizer/scrollpos.rs gains unit-reachable
# logic — the aspiration is still 80%, and this is a lower starting point for the ratchet,
# not a new normal.

# ── AND THEN THE WHOLE PRECISION ARGUMENT WAS RETIRED ─────────────────────────────────
#
# Every note above this line is history: a ledger of fractional raises and two lowerings,
# each correct on its own terms, and collectively the evidence that the ledger was the
# problem. They are kept because they explain what the scope rule does to the number
# (extracting a decision core RAISES it; adding GTK-wired code LOWERS it), which is still
# worth knowing. Their PRECISION is no longer the standard.
#
# THE RULE NOW: FLOOR is a whole number and moves one whole point at a time, per the
# header and POLICY § Build pipeline (coverage ratchet). Sub-point movement is noise, not news.
#
# MEASURED on this tree, this host: 15737 lines, 3620 missed -> 77.00% LINES (regions read
# 77.79%, functions 79.26% — third column, per the header's warning).
#
# WHY 76 AND NOT 77, since 77.00 does technically "reach" 77: it reaches it by exactly
# ZERO margin, on one host, and the one residual host-dependence left after the config-dir
# pin (theme.rs walking the ambient XDG_DATA_DIRS, measured at 3 lines = ~0.02pt) puts a
# hosted runner at ~76.97. A floor of 77 would therefore go red on CI while nothing was
# wrong — the precise failure this whole-number rule exists to end, re-committed one order
# of magnitude up. "Reliably reaches the next integer" means with room to spare, and 0.00
# is not room. 76 it is, and the ~1pt of headroom is the feature, not slack.
#
# RAISE IT TO 77 when coverage clears 77 with margin on the hosts that run this gate.
# The aspiration is still 80%.

# ── 2026-08-16, THE TWO-BRANCH STANDOFF, RESOLVED BY RE-MEASURING ─────────────────────
#
# Everything above this line is TWO ledgers, not one. `master` and `ci` diverged before
# the whole-number rule existed and each kept writing: `master` ratcheted 76.30 -> 76.61
# -> ... -> 77.01 -> 77.42 and shipped a floor of 77.53; `ci` adopted the whole-number
# rule, measured 77.00 on its own tree, and set 76 for headroom. Both notes are kept
# because both are true about the tree that produced them, and NEITHER value survives the
# merge: 77.53 is a precision this file has retired, and 76 was derived from a tree that
# did not yet contain the rename work's decision cores.
#
# The standoff was NOT resolved by picking a side, which is what made it a standoff --
# under `master`'s rule any move to 77 is a forbidden lowering, and under `ci`'s rule
# 77.53 is not a legal value at all. It was resolved by measuring the MERGED tree, which
# is the only tree either rule was ever meant to describe.
#
# MEASURED on the merged tree, this host: 16529 lines, 3702 missed -> 77.60% LINES
# (regions 78.50%, functions 79.74% -- third column, per the header's warning).
#
# WHY 77 AND NOT 76: 77.60 clears 77 by 0.60pt, and the residual host-dependence this
# file has actually measured -- theme.rs walking the ambient XDG_DATA_DIRS, 3 lines,
# ~0.02pt -- is thirty times smaller than that margin. This is the "with room to spare"
# the rule asks for, and it is the case the ci note above declined to claim at 77.00/0.00
# margin. The rename work's pure decision cores (docio/rename.rs, winstate/decisions.rs)
# are where the 0.60 came from, so the raise is the scope rule working, not drift.
#
# WHY THIS IS NOT A LOWERING of master's 77.53: the two numbers are not on the same
# scale. 77.53 was a floor quoted to the second decimal, which POLICY § Build pipeline (coverage ratchet) retired
# precisely because it tracked the host; 77 is the largest whole number the merged
# measurement supports. Nothing that was covered has become uncovered -- 77.60 measured
# now is ABOVE the 77.42 that note banked.
# 2026-08-17: 77.53 → 77.72, banked by the remote-image HTTP fetch (GTK4Rs/AP-292). The run
# PRINTS 77.73 and a floor of 77.73 FAILS it — the printed figure is rounded up from
# something a hair under, so the rule above ("round down") is not a style preference, it
# is the difference between a gate that passes and one that fails on the very run that
# set it. Worth
# recording because the change first pushed the number DOWN, to 77.49, and failed this
# ratchet 2026-08-18 (77.72 -> 77.75): the code-block copy button's placement and the
# one hit test every drawn affordance shares were extracted out of the excluded
# `codeview/` tree into the gated `affordance.rs` and unit-tested there, which is the
# floor-raising direction POLICY's scope rule names. Worth recording WHY the extraction
# happened: the button's GTK wiring landed in the in-scope `preview/interactions.rs`
# (0% covered, like every preview wiring file) and pushed the total 0.08pt UNDER the
# floor. Widening IGNORE to cover those files would have "fixed" it by hiding them;
# moving the decidable half into scope fixed it by testing more code.
# gate: replacing a one-line GIO call with a module the unit run could not reach added
# uncovered lines in both `fetch.rs` and the renderer's loader. What recovered it —
# and then some — was making the fetch testable OFFLINE rather than declaring it
# untestable: the cap became a parameter so a refusal could be driven over a real
# response, and the tests serve their own canned HTTP from a loopback socket. The rule
# to carry: "needs the network" is usually "needs A network", and a loopback server is
# one, so reach for that before writing the exclusion. Read from the LINES column, per
# the warning above: the same run printed 78.63% for regions.
# ratchet 2026-08-18 (77.75 -> 77.78), and DELIBERATELY SHORT OF THE MEASUREMENT (77.81).
# The previous bump set the floor to the exact figure the run produced, which left zero
# headroom -- and the very next change, two lines of GTK signal wiring in an in-scope file,
# failed the gate by 0.01pt while adding no untested logic at all. A gate that fails on
# arithmetic noise is a gate that pressures the next author into widening IGNORE, which is
# precisely the failure ScrAP-294 records. So the ratchet takes the gain and leaves a
# margin: it still only ever moves up, and it still fails a real regression, but it does not
# manufacture one. Do not "tidy" this up to the measured value.
#
# ratchet 2026-08-18b (77.78 -> 77.85), measurement 77.88, same deliberate margin. The
# gain is the DocMonitor seam (GTK4Rs/AP-340) arriving with its own unit tests rather than
# with an IGNORE entry: the seam is thin GIO wiring and would have been excludable on
# the scope rule, which is exactly the reasoning ScrAP-294 warns produces a number that
# measures less code every time it moves.
#
# ratchet 2026-08-19 (77.85 -> 79.50), measurement 79.57, same deliberate margin. The
# gain is the export feature (TDD §25) landing display-free: the model, both sinks and
# the paginator are pure, and the two decision cores that would otherwise have hidden
# behind the `src/window/` exclusion — the default-name guarantee and the PDF promote
# gate — were moved into `src/export/` rather than left there. The largest single jump
# is `export/pdf.rs`, 12.57% -> 94.77%, from testing the Pango layout and the cairo draw
# against a font-map context and an `ImageSurface`: a sink that touches the toolkit is
# still reachable headlessly, and "it needs GTK" is not on its own a reason to exclude
# a file — the question is whether a DISPLAY is needed, and here it is not.
#
# ratchet DOWN 2026-08-20 (79.50 -> 79.00), operator's decision. The line above records a
# measurement of 79.57 behind the 79.50 ratchet; that figure does not reproduce. Measured
# on this canonical platform when the export feature landed (2026-08-19) and at every
# commit since: **79.31%**. So the
# ratchet was set roughly 0.2pt ABOVE what the tree achieves, and step 5 was red on the
# only platform that runs it from the moment the export feature landed — macOS and Windows
# both contract-declare the step not-applicable, so neither seat was a witness to it.
# A ratchet no tree state can satisfy is not a ratchet, it is a permanently red gate, and a
# permanently red gate teaches people to skip the step. Corrected to 79.00, which restores
# the deliberate margin below the real measurement rather than pretending to a number that
# was never met. This is NOT the prohibited move of lowering the Linux floor to make
# another platform pass: it is bringing a mis-set value back to the evidence.
#
# 2026-08-20, 79.40 -> 79.60. The PDF sink's table renderer moved its column-width
# arithmetic into `export/pdftable.rs`, a display-free module the suite can execute, and
# it lands at 99.51% (204 lines, 1 missed) — the extraction-raises-the-floor mechanism
# POLICY's scope rule describes, doing exactly that. Measured total 79.93%; a
# counterfactual with `pdftable.rs`'s lines removed is 79.73%, so the pre-change baseline
# was at or below that and the gain is real rather than a reshuffle. Raised to 79.60 and
# not to 79.93: the margin is what absorbs the ordinary drift of unrelated work, and a
# ratchet pinned to the last measurement is the permanently-red gate the paragraph above
# was written about.
#
# 2026-08-21, 79.60 -> 79.70, AND the correction of a ratchet this log never recorded.
# QA round 1 (F-GATE-007, found by three reviewers independently) established that
# "Stop a lone carriage return from collapsing a document" (2026-08-20) moved FLOOR
# 79.00 -> 79.40 in the SAME commit that added `clipboard` to
# IGNORE below, with no entry here. Re-measured on this machine: the clipboard exclusion
# is worth +0.40pt (79.64% with the file in scope, 80.04% with it out), which is the
# whole of that move. So the floor did not rise against a constant scope — the SCOPE
# narrowed and the number followed it, which is the one thing a ratchet must never be
# allowed to do silently. A floor that climbs by exclusion measures nothing and reports
# progress. The value is not being rolled back (the exclusion is still correct, and its
# rationale below is now argued honestly rather than from an undercount); what is being
# corrected is the RECORD, because the next author reading "79.00 -> 79.40" would
# otherwise credit it to tests that were never written.
#
# The +0.10 to 79.70 is a real gain and is separable from the above: `primarysel.rs`
# extracted the PRIMARY-selection decision out of `clipboard.rs` (QA F-CLIP-001), which
# is the extraction-raises-the-floor mechanism POLICY's scope rule describes. Measured
# total 80.04%; the deliberate margin below the measurement is kept, for the reason the
# 2026-08-20 entry above gives.
#
# 2026-08-22, 79.70 -> 79.75, finding M34: `pdftable.rs`'s single-example cross-check
# against `widgets::table::layout::fit_columns` became a sweep over many shapes/bounds,
# and both files gained an invariant sweep of their own (floor, bound, determinism). No
# code moved between files — this is test-only, on already-scoped, already-covered
# modules — so the gain is small: measured 80.14% before, 80.22% after. Raised by half
# the gain rather than to the new measurement, keeping the deliberate margin the
# 2026-08-20 entry explains.
#
# 2026-08-22, 79.75 -> 79.95, finding L29: `export/pdf.rs` (1917 lines, ~4x the POLICY
# soft limit) became `export/pdf/`, and the split was made along the toolkit boundary
# rather than by line count. Two of the new modules need NO toolkit at all -- `geometry`
# (page arithmetic: where an indented block starts, how wide it really is) and `decide`
# (list markers, heading-scale index, column count, image splitting) -- and both had
# been unreachable from a unit test, because the only route to them was to build a
# document, build a Pango context, and run the whole measurement pass. They now measure
# 100.00% and 93.15% on tests that need no display. This is exactly the
# extraction-raises-the-floor mechanism the scope rule below describes, and the second
# recorded instance of it after `primarysel.rs`. Measured 80.22% before, 80.64% after.
# Raised by half the gain, keeping the margin the 2026-08-20 entry explains.
#
# 2026-08-25, 79.95 -> 80.20, TDD 18.21-18.23 (the Phase 1 decoration keys). No code
# moved between files this time — every gain is test-side, on already-scoped modules:
# `theme/` picked up the per-level heading fold, the line-style vocabulary and their
# clamp/merge/floor cases; `export/html.rs`, `export/markup.rs` and `preview/css.rs`
# each gained sink tests for the new keys, including two that assert the generated Pango
# markup PARSES rather than merely spelling right. Measured 80.97% before (2026-08-25,
# in a clean worktree), 81.46% after. Raised by half the gain, per the 2026-08-20 entry.
# Worth noting for whoever reads this next: the floor was already ~1pt behind the tree
# at 79.95, and this entry does not close that gap — closing it is a deliberate decision
# about how much margin the ratchet should carry, not something a feature commit should
# make on the way past.
#
# 2026-08-26, 80.20 -> 80.30, TDD 18.26 (depth-tiered bullet colour/glyph/sprite, plus the
# PDF marker-ink prerequisite). Test-only again, on already-scoped modules: `theme/`
# picked up the tier map and the shallower-tier fallback cases, `codeview/gutter.rs` the
# per-depth substitution and ink, `export/pdf/decide.rs` the marker ink and the per-depth
# arms, and `export/html.rs` the depth-scoped selectors. Measured 81.45% before
# (2026-08-25, in a clean worktree), 81.67% after. Raised by half the gain, per the
# 2026-08-20 entry above. The ~1pt standing margin the 2026-08-25 entry names is
# unchanged and still deliberate.
#
# 2026-08-26, 80.30 -> 80.33, TDD 18.27/18.28 plus 18.25's band-padding fix. The SMALLEST
# move this log records, and deliberately made rather than skipped: the work added about
# as much code as it did test (three decorations across the theme model, the gutter and
# both sinks), so measured 81.68% before (2026-08-26, clean worktree) and 81.74% after.
# Half the gain is +0.03. Skipping a move because it is small is how a ratchet quietly
# stops tracking; the ~1.4pt standing margin the 2026-08-25 entry names absorbs it either
# way.
#
# 2026-08-27, 80.33 -> 81.45, QA round 1's mitigations (TDD 18.36-18.44, 2.25, 25.9's two
# new clauses) — and the entry that closes the standing margin rather than adding to it.
#
# THREE things, because this entry answers a finding rather than logging a feature:
#
#   1. THE 0.9pt DROP THE LOG NEVER RECORDED. The previous entry claims 81.74% at
#      81.74% on 2026-08-26. MEASURED at the branch tip this round started from, in a
#      clean worktree — the tree was at 80.85%, and the gate stayed green the whole way
#      because the slack absorbed it. The three changes between them (the blockquote
#      panel/header/rule, the theme-registry rewrite, and the theme-engine module split,
#      all 2026-08-26) added
#      about 780 gated lines and their tests did not keep pace. Nothing was wrong with
#      the gate; the gate simply was not tracking, which is exactly what the 2026-08-26
#      entry above warns a small skipped move leads to.
#
#   2. THE MARGIN IS NOW ~0.3pt, DELIBERATELY. 1.4pt of a ~23k-line gated scope is
#      roughly 320 lines that can evaporate with the gate green — larger than most
#      changes it is meant to gate, and `src/theme/` alone is ~2,300 new lines this
#      branch. A gate whose margin exceeds the size of the change it gates is not gating
#      that change. This supersedes the "raise by half the gain" convention for this one
#      move: half-the-gain is a rule for keeping headroom, and the headroom had become
#      the problem. Future entries can go back to it from here.
#
#   3. A CONST-EVALUATED CONSTRUCTOR SCORES ZERO, AND THAT IS AN INSTRUMENT ARTEFACT.
#      `theme/keys.rs` fell from 100% to 74.5% purely because `Reach`'s and `Bound`'s
#      `const fn` constructors are evaluated inside the `keys!` table at COMPILE time, so
#      llvm-cov sees no run-time execution and scores every line of them zero. They are
#      exercised at every build. The answer was to call them from a unit test that also
#      asserts the shape each one builds — a `preview_only` that quietly set `pdf: true`
#      would silently licence a key on a surface it never reaches — which makes the
#      number honest AND adds a guard. Worth knowing before someone reads a similar drop
#      as untested code.
#
# Where the gain came from: `theme/decor.rs` and `pangospan.rs` are new and both 100%;
# `theme/resolve.rs` and `theme/model.rs` are 100%; `theme/keys.rs` 98.4%;
# `export/pdf/ink.rs` 71.9% -> 87.1% and `export/pdf/measure.rs` 95.1% -> 99.2% from the
# sprite-paint and PDF-key tests. `codeview/`'s exclusion needed no narrowing after all:
# `marker_substitute` — the one pure decision function the exclusion was swallowing —
# moved OUT of `codeview/gutter.rs` into `theme/decor.rs` as part of the sprite-seam
# work, which is precisely the extraction POLICY § Build pipeline describes as the mechanism by
# which the floor rises. Measured 81.78% after, at a clean worktree.
#
# RAISED 81.45 -> 82.15 by QA round 1's Medium mitigation batch. 82.16 printed in the
# LINES column, rounded DOWN per the rule at the top — and the rule's own warning was
# earned again here: the first attempt read 82.68 off the REGIONS column, which leads
# the row, and set a floor no run could ever reach. The gain is the extraction rule working
# as designed rather than a windfall — three decision cores came OUT of files this scope
# excludes and landed with their unit tests:
#
#   * `window/find/plan.rs` — the preview find highlight's hit->attribute mapping, which
#     was interleaved with GTK mutation inside `window/find.rs` (excluded), so neither
#     the suite nor this gate could see it. NOTE the path: `window/<name>.rs` is
#     excluded and `window/find/<name>.rs` is NOT, because the IGNORE pattern names its
#     three excluded subdirectories explicitly.
#   * `widgets/mod.rs`'s `tile_texture`/`draw_sprite_into` — one seam replacing three
#     open-coded copies in `codeview/` (excluded).
#   * `cssfrag.rs` — the fragments the preview sheet and the HTML sink genuinely share.
#
# The rest is test bodies in already-scoped modules: `theme/tests/diagnostics.rs`,
# `theme/tests/registry.rs`, `palette/tests.rs` (the palette split its tests out at the
# file-size limit; both halves stay in scope) and the sprite/PDF guards.
#
# `tags/spec.rs` is the last extraction of the batch — the theme->tag decisions came out
# of `tags.rs`, which this scope EXCLUDES, so the ink floor's condition and the band
# inset's per-level gate went from unassertable-without-a-view to five unit tests.
#
# 82.15 -> 82.18 with TDD 25.25's named-face guard. The rise is +0.01 and the other
# 0.02 was the floor being stale, and the two are recorded separately on purpose: this
# figure was measured on the parent commit as well (82.17 Lines, in a clean worktree)
# rather than inferred from "the change looks coverage-neutral", so the ratchet is
# closing a known gap rather than quietly crediting one change with another's ground.
#
# 82.18 -> 82.21 with TDD 18.46's shadowed-key diagnostic. Measured 82.18 Lines on the
# parent commit in a clean worktree and 82.24 after, so the gain is +0.06 and real: the
# predicate (`Key::bare_shadow`) and the sweep over it (`Themes::warn_on_shadowed_keys`)
# are pure decision logic in already-scoped files, plus their guards in
# `theme/tests/diagnostics.rs`. No code moved between files and the scope is untouched,
# so this is not a floor climbing by exclusion. Raised by half the gain rather than to
# the measurement, keeping the deliberate margin the 2026-08-20 entry explains.
#
# 82.21 -> 82.31 with the `snapshot_layer` decomposition (F-GOD-001's deferred half).
# Measured 82.25 Lines on the parent commit in a clean worktree and 82.38 after, so the
# gain is +0.13 and real. Raised by roughly half the gain, per the 2026-08-20 margin.
#
# This is the scope rule working exactly as step 5 describes it, and worth recording
# BECAUSE the arithmetic looks wrong at first glance: the change ADDS seven files under
# `codeview/`, every one of them excluded here, and the number still went up. The reason
# is that nothing was moved INTO the exclusion — the 774-line draw callback was already
# inside it, so its painters cost this gate nothing on the way out. What came out to the
# other side is `src/decorplan.rs` (98% Lines, 22 unit tests): the paint's ordered step
# list, the viewport gates, the heading band's corner-radius clamp and level slot, the
# copy button's reveal rule, and the pending-popover precedence between expiry, the
# scroll landing and the chip painting. None of those could be asserted at all while
# they lived in a draw callback; all of them can now be asserted without a display.
#
# `codeview/`'s exclusion needed no narrowing and got none. The new painters are flat
# files directly under it, so they match the existing `codeview[/\\][a-z_]+` term as
# written — deliberately, since a `codeview/paint/` DIRECTORY would have stopped matching
# and silently pulled seven view-bound files into scope at 0%, which is the trap the
# `tabs/`, `editbar/` and `navhistory/` entries above were each written after hitting.
#
# THAT REASONING IS NOW A MACHINE CHECK rather than an author's care. `scripts/coverage.scope`
# records the measured set, and the SCOPE verdict below fails on any drift in it, by name,
# before this gate says anything about the percentage. Keeping the new painters flat was
# still the right call — but it is no longer the only thing standing between a new
# subdirectory and a silent scope change, which is what the four warnings above were each
# trying and failing to be.
#
# -- 2026-08-30, THE MERGE OF `master` INTO `ci`: ONE RULE OVER TWO LEDGERS ------------
#
# Both tails above this line are kept, because between them they carry the whole
# scope-rule argument. They disagree on FORM, not on direction: `ci` retired
# second-decimal floors and wrote the whole-number rule into POLICY § Build pipeline; `master`
# never saw that rule and went on ratcheting in hundredths, each step deliberately short
# of its own measurement for the same reason the whole-number rule exists -- a floor
# pinned to the last run fails on arithmetic noise.
#
# THE MERGE SETTLES IT ON THE WRITTEN RULE. POLICY § Build pipeline (coverage ratchet) is the only place either
# discipline is stated as a rule, it merged without conflict, and a script that
# contradicts it is the second copy this file's own header warns about. So FLOOR is a
# whole number here.
#
# THIS IS NOT A LOWERING of 82.75, and the test is whether any covered line became
# uncovered: none did. 82.75 and 82 are not on the same scale -- one is a
# hundredth-precision floor the rule retired, the other is the largest whole number the
# merged measurement supports. Note that 82.75 was itself ABOVE every measurement the
# entries above record (the last is 82.38), which is the failure mode the rule names:
# a floor half a point past the tree, held green only by the margin convention it was
# meant to replace.
#
# MEASURED on the merged tree, this host: 24799 lines, 4232 missed -> 82.93% LINES
# (regions 83.34%, functions 84.93% -- third column, per the header's warning). 82.93
# clears 82 by 0.93pt, where it cleared master's 82.75 by 0.18 -- and 0.18pt is inside the
# residual host-dependence this scope still carries (the theme search path reads
# $XDG_DATA_DIRS, which a hosted runner advertises differently from a developer box), so
# the old floor was one runner away from a false red. ScrAP-123 holds the lesson.
#
# THE SCOPE ALSO MOVED, and it is recorded rather than absorbed. `ci` brings two files
# into the measured set -- `src/notices.rs` (84.31%) and `src/testtiming.rs` (83.33%) --
# both test-support modules that belong IN scope on the same footing as `testlog.rs` and
# `testsymlink.rs`, which were already there. Neither was excluded to protect the number:
# both are above the floor they joined. 146 files measured, re-pinned in
# scripts/coverage.scope by `--update-scope` in this same commit.
#
# -- 2026-08-31, THE THEME RESIDUAL IS CLOSED, AND IT WAS MEASURED --------------------
#
# The caveat every note above carries -- "the theme search path reads $XDG_DATA_DIRS,
# which a hosted runner advertises differently from a developer box, ~3 lines, ~0.02pt"
# -- is no longer true of this tree, so the margin arithmetic above no longer has to
# reserve room for it. The directory list became a data seam (`theme::SearchBases` and
# the pure `candidates()` over it): the LOOP that varied with the host now runs in
# deterministic unit tests over temp directories, and `from_env()` is a fixed read whose
# line count no host can move.
#
# MEASURED by the same two-run differential that first exposed the config-dir leak:
# `cargo llvm-cov --lib --json` twice on this tree, XDG_DATA_DIRS=/usr/share (one entry)
# against this box's own seven-entry list. 37990 lines, 21594 covered, and covered-line
# counts IDENTICAL in every file the run measured -- where the config leak showed four
# lines of difference. Note that is the unscoped `--lib` run, not this gate's scoped
# invocation; the differential is the claim, not the percentage.
#
# This buys MARGIN, not a raise: the rule is unchanged and what is retired is a caveat,
# so the next raise is argued against the measurement alone.
#
# ── FLOOR, in three lines, because the ledger explaining it is 500 lines above and the
#    value is what a reader arrives at (F-AP-B-106). The paragraph that used to sit here
#    ended "FLOOR stays 82" directly above `FLOOR=80` — a number contradicting the line
#    under it, left behind when the value moved and the prose did not.
#
#    * 81 is the current value (raised from 80 by operator decision, 2026-11-30, at a
#      measured 81.87%). It gates LEG A: the unit tests alone, which is the only
#      leg that can see whether a decision core was extracted at all.
#    * It may be LOWERED only in a change that RAISES `FLOOR_FULL`. That is the rule
#      making the pair a ratchet rather than two numbers, and no script can enforce it —
#      a script cannot see history.
#    * Whole numbers only, one point at a time, and only once the measurement reaches the
#      next integer with room to spare on every host that runs the gate.
FLOOR=81

# ── LEG B's floor: the same 160 files, measured with the GTK integration suite running.
#
# MEASURED 94.98 on the reference host at the commit that introduced this leg (160 files,
# scope-checked equal to leg A's manifest). 94 leaves a full point, which is what the
# whole-number rule above is for.
#
# **This is the number that must go UP.** Adding GTK-wired production code with tests
# raises it; adding it without tests lowers it and the gate goes red with no reading in
# which that is ordinary drift. `FLOOR` may only be lowered in a change that raises this
# one — see the header.
#
# RAISED 94 -> 95 by operator decision, 2026-11-29: MEASURED 95.55 on the reference host
# (231 files, scope-checked) with the Focus Here change. The margin is now about half a
# point, not a full one.
FLOOR_FULL=95

# How long leg B may take before a wedge is called. The suite is ~2 min uninstrumented
# and ~4 min under llvm-cov on the reference host; this is a WEDGE bound, not a duration
# policy (see `scripts/gtk-run.sh`).
#
# RAISED 1800 -> 2700, 2026-12-24: MEASURED on GitHub's Linux runner, 799 s + 679 s on one
# run, and 933 s for the first half on a slower one, which was killed at 1800 s in the last
# few tests of the second half with nothing failed. The suite ran twice then; it runs once
# now (`leg_b_targets`).
#
# RAISED 2700 -> 4500, 2026-12-31: MEASURED on GitHub's Linux runner, 36, 43, 44 and 40
# minutes on four runs that finished, and a fifth, on a machine some 20% slower, killed at
# 45 minutes in its last test groups with nothing failed.
FULL_BUDGET="${SCRIB_COVERAGE_FULL_BUDGET:-4500}"

# What leg B runs: every target `cargo test` would, but `gtk_suite`. That one is a second
# crate root over the same modules, there for the platforms whose GTK runs only on the main
# thread, so it runs the GTK cases the library's test binary has just run, over the same
# lines. Named one by one because Cargo cannot leave a target out, and derived because a
# list kept here would leave a new target out unseen.
leg_b_targets() {
    local all kept
    all="$("$(dirname "$0")/macos-integration-targets.sh")"
    kept="${all/--test gtk_suite/}"
    if [ "$kept" = "$all" ]; then
        echo "coverage: no \`gtk_suite\` among the test targets to leave out: $all" >&2
        return 1
    fi
    # Not targets of the root package, so not derived: `identity` is `sessions`' bus test,
    # and `resident` the Manager's, without which Cargo builds no `scrib-manager` for
    # `editor_starts_manager` to find (GEP-120).
    echo "--lib --bins --test identity --test resident $kept"
}

# IGNORE — the scope. Excluded: GTK signal-wiring that cannot be exercised
# headlessly (including it would make the number meaningless). Included, always:
# pure decision logic. Every entry below is one half of a deliberate split — the
# GObject/wiring half is excluded, the pure half beside it is gated, which is why
# extracting a decision core out of an excluded file is what raises the floor:
#
#   app/            appactions, menubar, open, openbatch, setup, startfront are GTK-wired →
#                   excluded; mnemonics (access-key logic) and commands (const
#                   descriptor tables) are pure → gated. `openbatch.rs` was carved
#                   out of the already-excluded `setup.rs` and is the same window/tab
#                   construction code under a new name, so it inherits the same
#                   decision — the document READS it now defers are in `docio`, which
#                   is gated and near-fully covered.
#                   `application.rs` is the `GApplication` subclass whose only body is
#                   a `local_command_line` vfunc run by `g_application_run` — a live
#                   GLib runtime, never reached by a unit test — so it is excluded;
#                   the argv decision it calls, `app::shape_argv`, is pure and gated.
#   widgets/table/  mod.rs is GObject glue → excluded; layout.rs (column-fit and
#                   cell-placement arithmetic) → gated.
#   widgets/tab/    mod, imp, bar, ops, view are GObject/façade → excluded;
#                   layout.rs (gutter reservation, hit-testing, reorder index,
#                   scroll reveal, easing) → gated.
#   window/tabs/    switch, lifecycle, actions, dnd, contextmenu, documents, mod —
#                   all tab-lifecycle wiring → excluded via the `window/(tabs/)?` term.
#   window/navhistory/  mod (GAction registration + mouse gestures), traverse (page
#                   switch + scroll calls), record (live view reads) → excluded, on
#                   the same terms as its siblings. **This is a restoration, not a
#                   widening**: the identical code was excluded as the single file
#                   `window/navhistory.rs`, and decomposing it into a directory made
#                   the path stop matching `window/[a-z_]+\.rs` — the same reason
#                   `tabs/` and `editbar/` are spelled out above. The split moved its
#                   decisions the other way, into the GATED `winstate/navhistory/`
#                   (`decide.rs`, `place.rs`, both 100%), which is the floor-raising
#                   direction POLICY's scope rule names.
#   window/editbar/ dialog (a modal GtkWindow + GtkEntry form and the native file
#                   chooser), edit (GtkTextBuffer splices inside one undo group),
#                   focusgate (focus-in/out signal tracking), formatbar and overlay
#                   (widget rows, a GtkMenuButton, a GtkPopover pointed at the caret),
#                   insert (runs the dialog, then splices), newline (a keystroke
#                   handler), relabel (retitles live surfaces) — every one of them is
#                   buffer mutation or widget/signal wiring against a live editor, so
#                   none is decidable from data. **The decisions were moved out
#                   wholesale**: `src/format/` holds the pure half — `continuation.rs`
#                   (what Enter continues), `codeblock`, `heading`, `hr`, `inline`,
#                   `insert`, `list`, `quote`, `text` — each returning a `format::Edit`
#                   that these files only apply. That is the floor-raising direction
#                   POLICY's scope rule names, and it is why this entry is a thin
#                   application layer rather than a hiding place. Spelled out in the
#                   regex for the same reason `tabs/` and `navhistory/` are: the
#                   directory split stopped the path matching `window/[a-z_]+\.rs`.
#   preview/        annotate.rs (selection→source mapping, entry-card placement
#                   math) is pure → gated; annotate/overlay.rs (GtkPopover/GtkOverlay
#                   wiring) → excluded.
#   renderer/       blockspacing.rs is GATED, and it is the shape the scope rule asks
#   blockspacing    for: the paragraph/list/item separator rules were three interleaved
#                   condition chains inside `start_tag`, a ~287-line dispatcher over a
#                   live buffer that this gate cannot see. The decision moved here, the
#                   application stayed there. A wrong answer is a missing or doubled
#                   blank line — the renderer and the source map then disagreeing about how
#                   many characters a block occupies — which is why it is worth reaching
#                   directly rather than through a rendered document.
#   the disclosure  The fold/splice feature arrived as a group of modules and the split
#   feature        between them is the same one, stated here because a reviewer asked
#                   which rule had decided it and the answer was only derivable from the
#                   regex. **Deliberately no count.** It said "Thirteen" and then named
#                   nine, which is the tell the register's own header warns about — a
#                   count is the one fact about a growing list guaranteed to be wrong by
#                   the next addition, and this list has grown twice since (F-AP-B-110).
#                   The enumeration is the claim.
#                   GATED: `fold.rs` (the display-free fold model), `fold/carry.rs`
#                   (pairing its sections across a reload),
#                   `renderer/disclosure.rs` and `renderer/disclosure/preview.rs` (the
#                   pre-scan, its cursor, and the plain-text reduction),
#                   `widgets/disclosure.rs`, and BOTH halves of `preview/splice.rs` /
#                   `preview/splice/install.rs` — the splice carries real arithmetic (the
#                   delete boundary, the survivor merge, the reading-position restore) and
#                   is the one place in the feature where a wrong answer is silent, so it
#                   is gated despite needing a live buffer for some of its bodies. Also
#                   `preview/splice/regionwriter.rs` (the region write's typestate — the
#                   ordering IS the decision), `renderer/rawhtml/lex.rs` (one tag stream
#                   for every walk over a fragment; pure, and the security boundary),
#                   `renderer/blockspacing.rs` (see its own entry above) and
#                   `farscroll/settle.rs` (the quiet-window arithmetic, injected rather
#                   than read from the clock precisely so it is reachable here).
#                   EXCLUDED by the existing `window/[a-z_]+\.rs` and
#                   `codeview/[a-z_]+\.rs` terms, needing no new one:
#                   `window/foldsplice.rs` and `window/foldreveal.rs` resolve a pane and
#                   hand off (which tab, which source, which settings — every branch a
#                   `downcast` or a `state()` lookup against a live window), and
#                   `codeview/disclosurebands.rs` is a Cairo painter, the same shape as
#                   its `codeview/bands.rs` sibling, and `codeview/bandpaint.rs` is a GSK
#                   painter over a live `PaintCtx` whose only decision — the radius clamp
#                   — is in the gated `decorplan`. Note `foldsplice.rs` IS named in the
#                   floor-drop rationale above while sitting outside the measured set:
#                   that is not a contradiction — it is named there as one of the modules
#                   whose arrival added denominator elsewhere, not as a file this gate
#                   reads.
#   forensics/      deliberately NOT excluded, including signal.rs. It reports ~43%
#                   and is nonetheless fully driven: the fatal-signal handler is
#                   exercised end to end by a forked child that dies from the signal
#                   it is handling, and a process killed by a signal never flushes
#                   its coverage counters — so the missing lines are an artefact of
#                   how the test must work, not untested code. Excluding it would
#                   trade a small, explainable dent for a blind spot in the one
#                   module whose failure mode is silence.
#   clipboard.rs    a `GdkContentProvider` GObject subclass plus two signal handlers
#                   (`copy-clipboard`, `cut-clipboard`) and a realize/unrealize
#                   rebalance — GTK wiring end to end. This entry used to argue "no
#                   decision core to extract: its one branch is
#                   `selection_bounds().is_some()`", and that was an UNDERCOUNT (the
#                   file had four branches) which a QA reviewer caught and a live
#                   defect then proved: the PRIMARY release arm needed an ownership
#                   test, which is exactly a decision, and it now lives in
#                   `primarysel.rs` where this gate can see it. The exclusion stands on
#                   what is LEFT, not on the claim that nothing was ever there — and
#                   the general lesson is that "no decision core here" is a claim about
#                   code someone has to keep re-checking, not a property of a file.
#                   What remains is NOT untested — all four
#                   of its behaviours are driven by `#[gtktest::test]` bodies in
#                   pipeline step 5, including a mutation-checked assertion that a
#                   same-application paste arrives as exactly ONE `insert-text`
#                   emission (6 with the override removed). Those run under the
#                   `gtk-integration-tests` feature, which this gate deliberately does
#                   not enable, so counting the file here would report 0% for code the
#                   suite exercises thoroughly.
#   codeview/       mod (GObject subclass + snapshot chip painting), geometry
#                   (line/cell buffer-Y reads), markers/markerrows/markernav/markercard
#                   (popover UI) are all view-bound → excluded. The one pure piece,
#                   group_by_line, keeps its unit tests but rides along inside the
#                   excluded markernav.rs.
#                   `marker_substitute` used to be a second such piece, and QA round 1
#                   named the exclusion swallowing it. It is no longer here: the
#                   marker's precedence moved to `theme::decor`, which is gated and at
#                   100%. That is the shape POLICY § Build pipeline asks for — extract the
#                   decision core rather than widen the gate — and it is why this
#                   exclusion did not need narrowing.
#   outline_view.rs the outline sidebar's GObject subclass (HeadingObject), its
#                   GtkTreeListModel/GtkSignalListItemFactory wiring, and the
#                   expand-all TreeListRow walk — all live widget construction and
#                   signal wiring, on the same terms as codeview/ above → excluded.
#                   The heading data model and tree-folding it renders live in
#                   outline.rs, gated and unit-tested — the module's own doc comment
#                   already states this split; this entry just brings it here too.
#
# `gtk_suite` and `suite_registry` are the main-thread GTK suite's own plumbing (a
# second crate root and the registry `#[gtktest::test]` submits into). Excluding
# test infrastructure from a coverage figure
# about the product is not a concession; counting a test runner's own lines would move
# the number without saying anything about the code under test.
#
# `main|lib` is ONE exclusion, not two: `src/lib.rs` is the crate root and holds the
# startup sequence + `GApplication` construction that used to live in `src/main.rs`
# (the library split — `main.rs` is now three lines of delegation). It is the same
# GTK-wired, headlessly-unexercisable code under a new name, so it keeps the same
# scoping decision. Both names stay listed because both files still exist.
#
# `logging` bridges glib's structured-log writer into the `log` facade and its
# `init()` installs PROCESS-GLOBAL state (`glib::log_set_writer_func`,
# `log::set_logger`) that a running binary can arm exactly once — neither call is
# something a unit-test run can exercise repeatedly, and both need a live glib
# runtime besides. The one pure piece, `is_benign_gtk_startup_noise` (the substring
# match that demotes known-benign GTK startup diagnostics), keeps its own unit test
# (`demotes_only_the_known_benign_gtk_startup_transients`) but rides along inside
# the excluded file, the same shape as `codeview/markernav.rs`'s group_by_line above.
#
# `tags` registers every fixed `GtkTextTag` via direct property setters
# (`set_scale`, `set_left_margin`, `set_background_rgba`, …) against a live
# `GtkTextBuffer`'s tag table — GObject construction that needs a live GTK runtime
# and so cannot run in this unit-only pass. The pure piece, `TagName::name()` /
# `TagName::is_list_item()` (the fixed-tag-name vocabulary and its totality over
# every depth, including depths the caller contract says cannot occur), keeps its
# own unit tests (`list_depth_tests`) but rides along inside the excluded file, the
# same shape as `logging` and `codeview/markernav.rs` above.
#
# Every separator below is the class `[/\\]`, not a literal `/`, because llvm-cov
# reports paths in the host's native form — `src\window\toolbar.rs` on Windows. With
# a `/`-only regex NOTHING matches there, so the scope silently evaporates and the
# gate compares the FLOOR against the UNSCOPED total (37.9% vs 71.7%) and fails every
# run. That reads as "your change tanked coverage" rather than "the filter missed",
# which is the worst way for a gate to break — keep the class if you edit this.
# This guards a HAND-RUN invocation of this script on a Windows box (e.g. under Git
# Bash/WSL), not the pipeline: `scripts/pipeline.steps`' `na.windows coverage
# permanent` entry means step 5c never runs here through the pipeline at all — a
# Windows figure would sit below the Linux floor for an unrelated reason
# (`atomic_io.rs`'s unix-only code not compiled) and POLICY already says never to
# chase that gap. The class still has to hold for that hand-run case, because
# `cargo llvm-cov` reports native Windows paths regardless of who invokes it.
# The ANIMATION seam, and why only four of its files are here. `animation/` splits
# deliberately into decision cores and GTK drivers, and the split is what decides scope:
# `schedule`, `policy/mod`, `source`, `visibility/mod`, `worker` and `paintable/badge`
# are decided from data and stay IN (they carry the truth tables, the slope arithmetic,
# the geometry and the pool gate — `schedule` measures 100% on unit tests alone).
# `paintable/mod`, `paintable/drive`, `visibility/watch` and `sprites/mod` are the other
# kind: GObject subclass plumbing, signal wiring and frame-clock callbacks that cannot
# run without a live display, and they measure 0% in leg A for that reason rather than
# for want of tests — every one of them is exercised by `#[gtktest::test]` bodies in
# leg B. `animation/tick` joins them: twelve lines wrapping a `TickCallbackId`, whose
# only assertion needs a real frame clock to observe a callback GTK actually runs.
# `imagecache/loader` is the same shape one layer down — it decodes into `GdkTexture`s
# and its behaviour is asserted by the memory-gate class, not by unit tests. It was for a
# while carrying display-free logic that had no business being excluded with it — the
# cache-key arithmetic (`file_stamp`, `local_cache_key`, `local_animation_key`) touches
# only `std::fs::metadata` and `format!`. That is now `imagecache/keys.rs`, IN scope and
# unit-tested, which is the remedy the paragraph below prescribes rather than the
# widening it warns against.
# `imagecache/remote` is the wiring that hands an address to GLib's pool and the bytes back:
# a `spawn_local`, a `spawn_blocking` and the calls between them, run in leg B by
# `preview/lateimagetests`. Which address is next and who waits for it is
# `imagecache/queue`'s, IN scope and unit-tested. `imagecache/shown` is a table of weak
# references to textures: it decides nothing, and leg B runs it from the same tests.
# `widgets/sprite_icon` is a widget that draws one theme sprite at a fixed size:
# `measure`, `snapshot`, a constructor and `dispose`, every body a GTK call. It decides
# nothing — which rung of the decoration applies is `theme::decor`'s, and when a frame is
# due or a sprite may play is `animation::schedule`'s and `animation::sprites`'s — and
# its assertions need a realized widget and a frame clock, so they run in leg B.
# `saferizer/owned_mark` is a `GtkTextMark` wrapper whose whole body is a `Drop` that
# calls `delete_mark` on a live buffer. It decides nothing, and its assertion needs a
# real `GtkTextBuffer`, so it is exercised in leg B by `preview/splice/tests` and
# `window/find/bartests`, which check the marks are deleted.
# `popoverrelease` is compiled into the shipped app on macOS only, so on Linux it exists
# solely under the test feature and leg A cannot see it. Its body is a GLib emission
# hook, a timeout and an `unrealize`; its pending-release bookkeeping holds `WeakRef`s
# and `SourceId`s and has no meaning without them. It is exercised in leg B by its own
# `#[gtktest::test]` bodies, which assert the release, the reopen and a GTK-built popover.
# `window` and `window_suite`, and `window/ask` by the editor's term, are the session
# manager's window (`manager/src/window.rs`): widgets and the main thread's wiring, which run
# in leg B by `manager_window`. What is done to a session is decided in `managing.rs`.
# ⚠ Excluding these is the thing POLICY § Build pipeline warns about, so it is worth being explicit:
# what is excluded is the WIRING, and every decision any of them takes was extracted into
# a file that stayed in scope. If a future change puts logic back into one of these, the
# answer is to extract it again, not to widen this term.
IGNORE='src[/\\](window|window_suite|window[/\\](tabs[/\\]|editbar[/\\]|navhistory[/\\])?[a-z_]+|window[/\\]find[/\\](show|editorhit|keepselection)|app[/\\](appactions|application|menubar|openbatch|open|setup|startfront)|clipboard([/\\]paste)?|main|lib|gtk_suite|suite_registry|logging|tags|codeview[/\\][a-z_]+|outline_view|preview[/\\]annotate[/\\]overlay|animation[/\\](tick|sprites[/\\]mod|paintable[/\\](mod|drive)|visibility[/\\]watch)|imagecache[/\\](loader|remote|shown)|saferizer[/\\]owned_mark|popoverrelease|widgets[/\\](sprite_icon|table[/\\]mod|tab[/\\](imp|bar|ops|view|mod)))\.rs'

# IGNORE_TESTONLY — leg B's extra filter, and ONLY leg B's.
#
# Enabling `gtk-integration-tests` compiles whole FILES that exist only to test with:
# `testpump.rs` (the main-loop pump every GTK body waits on) and the excursion rig under
# `preview/splice/excursion/`. They are not in leg A's scope because they are not
# compiled there, and they must not enter leg B's, because coverage OF TEST CODE moves
# the number without saying anything about the code under test — the same argument the
# `gtk_suite|suite_registry` entry in `IGNORE` already makes.
#
# The excursion term is depth-AGNOSTIC (`([/\\][a-z_]+)*`, not `?`): the rig had a
# subdirectory once, and a term that matched exactly one level meant a file inside it
# arrived as a leg-B scope mismatch rather than being recognised as the scaffolding it
# is. One axis over from the `[/\\]` class discipline this block already argues for.
#
# `preview/altsuppression.rs` is the third kind: not a rig but a whole module of
# `#[gtktest::test]` bodies, sited in its own file because the one it would otherwise
# have joined (`preview/build.rs`) is far past the file-size soft limit. It is named
# individually rather than by a `preview/[a-z_]+` shape, because that shape would also
# swallow a future PRODUCTION file added beside it — the failure this block's own
# depth-agnostic argument warns about, pointed the other way.
#
# This names a path SHAPE and will not know about a seventh scaffolding file added later.
# That is deliberate and is why leg B carries its own scope check: an unrecognised file
# entering is NAMED and stops the run, rather than being quietly absorbed at whatever
# coverage a test file happens to have. Same `[/\\]` class rule as `IGNORE` above, and
# for the same reason.
# `animation/visibility/gtk_tests/` is the fourth kind and the first DIRECTORY of them:
# a whole module of `#[gtktest::test]` bodies (the seven-row visibility table plus the
# four GTK-behaviour claims it verifies before relying on them), sited outside
# `visibility/mod.rs` because that file would otherwise pass the file-size soft limit.
# Named depth-agnostically for the same reason the excursion term is: the table already
# lives in its own file beside `mod.rs`, and a third would otherwise arrive as a leg-B
# mismatch rather than being recognised as the scaffolding it is.
# `window/tabs/documents/gtk_integration_tests.rs` is the fifth, and the same kind as
# `altsuppression`: `documents.rs`'s `#[gtktest::test]` bodies, moved beside it when a new
# body would have taken that file past the file-size soft limit. Named individually for
# the reason `altsuppression` is — `IGNORE`'s `window/tabs/[a-z_]+` matches one level
# only, so this deeper file would otherwise enter leg B as a scope mismatch.
# `gtk_log_harness.rs` and `logrepeat_reproduce.rs` are the sixth and seventh: the GTK test
# harnesses' collapsing glib log writer (installed only by `gtk_suite.rs` and
# `#[gtktest::test]`'s wrapper) and the `harness = false` target that floods GLib to prove
# it. Both exist only to test with; `logrepeat.rs`, the decision core they share with
# `logging::forward`, is production code and stays in scope.
# `animation/sprites/testkit.rs` is the eighth: the fixtures and render oracles every
# animated-sprite host's `#[gtktest::test]` bodies share (the driver's, the preview's, and
# each widget that hosts a sprite table). Compiled only under the feature, and named
# individually for the reason `altsuppression` is. `preview/markertests.rs` is the ninth,
# and the same kind as `altsuppression`: `#[gtktest::test]` bodies for the heading marker's
# two shapes, beside `preview/build.rs` rather than inside it for the same size reason.
# `window/find/parity.rs`, `window/find/bartests.rs`, `window/find/splittests.rs` and
# `window/find/testkit.rs` (the helpers the two bar suites share) are the tenth to
# thirteenth, and
# they are named individually for a reason the others only imply: the directory they sit
# in, `window/find/`, holds three PRODUCTION files that must stay measured
# (`matcher`, `options`, `bodytext`, `plan`), so a `window[/\\]find[/\\][a-z_]+` shape
# would take the whole feature's decision core out of the gate in one term.
# `preview/linebreaks.rs` is the fourteenth, and the same kind as `altsuppression`: the
# `#[gtktest::test]` bodies for TDD 2.20's line breaks, rendered for real and so behind the
# feature, beside `preview/build.rs` rather than inside it for the same size reason. Named
# individually for the reason `altsuppression` is. `preview/scripttests.rs` is the same
# kind again: the `#[gtktest::test]` body for Hangul in the preview's code faces (TDD 25.18).
# `preview/cellmarkertests.rs` is the same kind as `markertests`: `#[gtktest::test]` bodies
# for a table cell's margin chips, named individually for the reason `altsuppression` is.
# `widgets/spritetests.rs` is the same kind again: the theme-sprite painters'
# `#[gtktest::test]` pixel oracles, beside `widgets/mod.rs` rather than inside it for the
# same size reason, named individually because `widgets/` holds production files beside it.
# `preview/longpara.rs` is the same kind as `linebreaks`: the `#[gtktest::test]` bodies for a
# long paragraph's insertion count and its gathered-versus-each-piece equivalence, named
# individually for the reason `altsuppression` is.
# `preview/itemsplittests.rs` is the same kind again: the `#[gtktest::test]` bodies for a
# paragraph too long for one Pango item, laid out in a presented view.
# `window/find/looktests.rs` is the same kind as `parity`: the `#[gtktest::test]` bodies that
# read a match's drawn colours in every theme; `washtests.rs` beside it, the selection's.
# `window/editbar/renumber/gtk_integration_tests/page.rs` is the same kind again: the
# `#[gtktest::test]` bodies for where the page rests once a list is renumbered, a child of
# the test module that `IGNORE` already names and split from it for size.
# `focusrelease/gtk_integration_tests.rs` is the same kind again: the `#[gtktest::test]`
# bodies for `gtkbase`'s `focusrelease`, which need the editor's suite.
# `app/sessionsmenu/testing.rs` is the stand-in for starting editors and for the
# application ID, which that menu's `#[gtktest::test]` bodies set.
IGNORE_TESTONLY='src[/\\](focusrelease[/\\]gtk_integration_tests|app[/\\]sessionsmenu[/\\]testing|testpump|window[/\\]editbar[/\\]renumber[/\\]gtk_integration_tests[/\\]page|testmotion|animation[/\\]sprites[/\\]testkit|preview[/\\]markertests|preview[/\\]cellmarkertests|preview[/\\]linebreaks|preview[/\\]longpara|preview[/\\]itemsplittests|preview[/\\]altsuppression|preview[/\\]adjacenttests|preview[/\\]htmlordertests|preview[/\\]bmptests|preview[/\\]lateimagetests|preview[/\\]sectionordertests|preview[/\\]refusalnotice|preview[/\\]scripttests|preview[/\\]splice[/\\]excursion([/\\][a-z_]+)*|animation[/\\]visibility[/\\]gtk_tests([/\\][a-z_]+)*|window[/\\]tabs[/\\]documents[/\\]gtk_integration_tests|window[/\\]filter_escape_tests|window[/\\]frontmost_tests|window[/\\]find[/\\](parity|bartests|replacetests|splittests|foldtests|foldlandtests|navtests|navcelltests|annotatetests|showtests|selectiontests|looktests|washtests|testkit)|widgets[/\\]spritetests|gtk_log_harness|logrepeat_reproduce)\.rs'

# SCOPE_FILE — the measured set, recorded. Its own header states its role; the one thing
# worth repeating HERE, where the enforcement lives, is what keeps the two files from
# becoming two policies: this script never passes SCOPE_FILE to llvm-cov. `IGNORE` above
# is the only filter, and the manifest is only ever an argument to `comm`.
SCOPE_FILE="scripts/coverage.scope"

# The crates measured: the application, and those that are application logic in a crate of
# their own (`htmlmark`, `support`, `fetch`, `updater`, `sessions`, `gtkbase`), and `manager`, the
# second program. Named on every RUN and on every `report`: each leaves out the files of
# any workspace crate it is not told to keep, so a `report` without this drops a crate the
# run measured, and says nothing.
PACKAGES=(-p scribobulate -p manager -p htmlmark -p support -p fetch -p updater -p sessions -p gtkbase)

# A profile that cannot be read is left out, with a warning, instead of ending the step.
# Tests kill programs of ours on purpose, and one killed while it writes its profile
# leaves a damaged file: that failed a CI run whose every test had passed (2026-12-31).
# What is left out can only lower the figures, so neither floor is made easier to meet.
# On every RUN and every `report`, since each merges the profiles again.
MERGE=(--failure-mode all)

UPDATE_SCOPE=0
UNIT_ONLY=0
for arg in "$@"; do
    case "$arg" in
        --update-scope) UPDATE_SCOPE=1 ;;
        --unit-only)    UNIT_ONLY=1 ;;
        # **A caller may not reshape a GATE RUN** (F-AP-B-107). Leg B refuses forwarded
        # arguments outright, saying in as many words that a gate run is not a report the
        # caller shapes — while leg A forwarded whatever it was handed and rendered its
        # floor verdict against the result anyway. An argument narrowing the run to a
        # single test still printed "FLOOR OK".
        #
        # Rejected rather than tolerated with a caveat, because the one documented use
        # does not work either: MEASURED 2026-09-02, `scripts/coverage.sh --html` dies in
        # llvm-cov with `--summary-only may not be used together with --html`, since this
        # script passes `--summary-only` on every invocation. So the forwarding had no
        # working use at all — only the failure mode.
        *)
            echo "coverage: unknown argument ${arg@Q}." >&2
            echo "coverage: this is a GATE, not a report the caller shapes: its verdicts are" >&2
            echo "coverage: only meaningful over the run it defines. The two accepted flags are" >&2
            echo "coverage:   --unit-only     leg A only, PARTIAL, no FLOOR_FULL verdict" >&2
            echo "coverage:   --update-scope  re-pin scripts/coverage.scope (does not CHECK it)" >&2
            echo "coverage: (--html is not among them: llvm-cov refuses it alongside the" >&2
            echo "coverage: --summary-only this script passes on every run.)" >&2
            exit 2
            ;;
    esac
done

# --------------------------------------------------------------------------------------
# 1. MEASURE — LEG A. This is the run: it builds, executes the unit tests, and leaves the
#    profile data behind. Everything after it is a `report` against that same data — sub-second,
#    and derived from ONE `IGNORE`, so no verdict below can be reading a different scope
#    than another (a gate is its pattern, its input set, AND the invocation consuming
#    both; a second enumeration here would be the defect this whole change is about).
#    Deliberately WITHOUT --fail-under-lines: the floor verdict must not pre-empt the
#    scope verdict.
#
#    ⚠ EVERY `report` LEG A NEEDS MUST HAPPEN BEFORE LEG B RUNS. `cargo llvm-cov report`
#    reads whatever profile data the last `cargo llvm-cov` left behind, so leg B's run
#    replaces leg A's. The ordering below is load-bearing, not stylistic.
# --------------------------------------------------------------------------------------
cargo llvm-cov "${PACKAGES[@]}" "${MERGE[@]}" --summary-only --ignore-filename-regex "$IGNORE"

# --------------------------------------------------------------------------------------
# 2. SCOPE verdict — reported first, and separately, from any verdict about the number.
# --------------------------------------------------------------------------------------
# llvm-cov reports absolute, host-native paths. Normalise to repo-relative `/` form, and
# TRIPWIRE on anything that will not normalise: a path this cannot anchor is a file from
# somewhere the gate has never measured, and silently dropping it would make the scope
# check leniently incomplete without saying so. Same rule as the scan set's `maxdepth`.
#
# Takes the ignore regex as `$1`, because leg B measures the same manifest through a wider
# filter (`IGNORE|IGNORE_TESTONLY`) and the two must derive their sets the same way — a
# second copy of this awk is exactly where two "identical" scope checks stop being.
#
# ⚠ `report` TAKES NO `--features`, AND DOES NOT NEED ONE. Leg B measures with
# `--features gtk-integration-tests` and every `report` below runs without it, which
# reads like a gate deriving its verdict from a differently-configured object set. It is
# not. MEASURED 2026-09-02, and twice: `cargo llvm-cov report --features
# gtk-integration-tests` exits with `invalid option '--features' for subcommand
# 'report'`, and the flagless report over a feature-enabled run returns the full 161-file
# set rather than the unit-only one. `report` renders whatever profile data and object
# list the preceding `cargo llvm-cov` RUN left behind; the feature selection belongs to
# that run and is already baked into what it wrote. (Packages are the other way round:
# see `PACKAGES`.) Recorded here so the next reader does
# not re-derive it — the shape of the concern is right, and the answer is that this
# particular tool has no second configuration to disagree with.
measured_scope() {
    cargo llvm-cov report "${PACKAGES[@]}" "${MERGE[@]}" --lcov --summary-only --ignore-filename-regex "$1" \
        | awk -v root="$PWD/" '
            /^SF:/ {
                p = substr($0, 4)
                gsub(/\\/, "/", p)
                if (index(p, root) == 1)    p = substr(p, length(root) + 1)
                else if (match(p, /.*\/src\//)) p = substr(p, RSTART + RLENGTH - 4)
                if (p !~ /^((htmlmark|support|fetch|updater|sessions|gtkbase|manager)\/)?src\//) {
                    print "coverage: SCOPE CHECK REFUSED — cannot make this repo-relative: " p > "/dev/stderr"
                    exit 3
                }
                print p
            }' \
        | LC_ALL=C sort -u
}

now="$(measured_scope "$IGNORE")"
if [ -z "$now" ]; then
    echo "coverage: SCOPE CHECK REFUSED — llvm-cov reported no files at all." >&2
    echo "coverage: an empty measured set is not a passing one. Check IGNORE and the run above." >&2
    exit 2
fi

if [ "$UPDATE_SCOPE" = 1 ]; then
    [ -f "$SCOPE_FILE" ] || { echo "coverage: $SCOPE_FILE missing; cannot preserve its header." >&2; exit 2; }
    # Keep the file's own header (everything above its first path) and replace the list.
    tmp="$SCOPE_FILE.tmp.$$"
    awk '/^[^#]/ && !/^[[:space:]]*$/ { exit } { print }' "$SCOPE_FILE" > "$tmp"
    printf '%s\n' "$now" >> "$tmp"
    mv "$tmp" "$SCOPE_FILE"
    echo "coverage: rewrote $SCOPE_FILE from this run ($(printf '%s\n' "$now" | wc -l) files measured)."
fi

if [ ! -f "$SCOPE_FILE" ]; then
    echo "coverage: SCOPE CHECK REFUSED — $SCOPE_FILE is missing." >&2
    echo "coverage: the gate does not know what it is supposed to be measuring, so it will" >&2
    echo "coverage: not report on how much of it is covered. Regenerate with --update-scope." >&2
    exit 2
fi
recorded="$(grep -vE '^[[:space:]]*(#|$)' "$SCOPE_FILE" | LC_ALL=C sort -u || true)"
if [ -z "$recorded" ]; then
    echo "coverage: SCOPE CHECK REFUSED — $SCOPE_FILE records no files." >&2
    exit 2
fi

entered="$(LC_ALL=C comm -13 <(printf '%s\n' "$recorded") <(printf '%s\n' "$now"))"
departed="$(LC_ALL=C comm -23 <(printf '%s\n' "$recorded") <(printf '%s\n' "$now"))"

if [ -n "$entered" ] || [ -n "$departed" ]; then
    {
        echo
        echo "=== coverage: SCOPE CHANGED ==="
        echo "The set of files this gate MEASURES no longer matches $SCOPE_FILE."
        echo "This is NOT a statement about how well-tested anything is. What changed is"
        echo "WHAT IS BEING MEASURED, and the percentage moving is a consequence of that."
        if [ -n "$entered" ]; then
            echo
            echo "ENTERED scope — now measured, and at 0% until tested:"
            printf '%s\n' "$entered" | sed 's/^/  + /'
        fi
        if [ -n "$departed" ]; then
            echo
            echo "LEFT scope — no longer measured. Coverage here is surrendered, not earned:"
            printf '%s\n' "$departed" | sed 's/^/  - /'
        fi
        cat <<'EOF'

Decide which side each file belongs on, then record the decision:
  * it holds pure decision logic -> it is IN scope. Test it, then re-run with
    --update-scope in the same commit.
  * it is GTK signal-wiring that cannot be exercised headlessly -> extend IGNORE in
    scripts/coverage.sh with the NARROWEST term that names it, and its rationale beside
    the others, then re-run with --update-scope in the same commit.

Do not widen IGNORE merely to restore the number. POLICY § Build pipeline's scope rule is to
extract the decision core out of the excluded file instead; every widened exclusion is
coverage quietly surrendered, and this gate now makes you say so out loud.

The FLOOR verdict is WITHHELD: a ratchet compared across two different scopes measures
nothing, and would report this as a coverage regression, which it is not.
EOF
    } >&2
    exit 1
fi
# A run that WROTE the manifest has not checked it against anything — it made the two
# equal by construction, and comparing them afterwards is comparing a value with itself.
# Printing the same "SCOPE OK" line either way meant the one output a reader scans for
# said "verified" when nothing had been (F-AP-B-109). The floor verdicts below still run;
# only the claim goes.
if [ "$UPDATE_SCOPE" = 1 ]; then
    echo "coverage: SCOPE RE-PINNED — $(printf '%s\n' "$now" | wc -l) files, NOT checked (this run wrote $SCOPE_FILE)."
else
    echo "coverage: SCOPE OK — $(printf '%s\n' "$now" | wc -l) files measured, matching $SCOPE_FILE."
fi

# --------------------------------------------------------------------------------------
# 3. FLOOR verdict — only now, and only over a scope that has been shown to be unchanged.
#    `--fail-under-lines` stays the authority on the comparison (it reads the right column
#    by construction); the number below is echoed for the reader, not used to decide.
# --------------------------------------------------------------------------------------
lines_pct="$(cargo llvm-cov report "${PACKAGES[@]}" "${MERGE[@]}" --summary-only --ignore-filename-regex "$IGNORE" \
             | awk '$1 == "TOTAL" { print $10 }')"
if ! cargo llvm-cov report "${PACKAGES[@]}" "${MERGE[@]}" --summary-only --fail-under-lines "$FLOOR" \
         --ignore-filename-regex "$IGNORE" >/dev/null; then
    echo "coverage: FLOOR FAILED — leg A (unit) scoped LINES ${lines_pct:-?} is below FLOOR=$FLOOR." >&2
    echo "coverage: the measured scope is UNCHANGED (SCOPE OK above), so this is a real" >&2
    echo "coverage: coverage regression: the same files are being measured and less of them" >&2
    echo "coverage: is covered. Add tests; do not lower the floor and do not widen IGNORE." >&2
    echo "coverage: if the new code is GTK-wired and genuinely tested by the integration" >&2
    echo "coverage: suite, leg B below is where that shows — but lowering FLOOR is only" >&2
    echo "coverage: available in a change that RAISES FLOOR_FULL. See this file's header." >&2
    exit 1
fi
echo "coverage: FLOOR OK — leg A (unit) scoped LINES ${lines_pct:-?} >= FLOOR $FLOOR."

if [ "$UNIT_ONLY" = 1 ]; then
    echo "coverage: PARTIAL — --unit-only was passed, so leg B (the full suite) did NOT run"
    echo "coverage: and FLOOR_FULL=$FLOOR_FULL was NOT evaluated. This is the development"
    echo "coverage: loop's shortcut; the gate is both legs. Do not read this as a pass."
    exit 0
fi

# --------------------------------------------------------------------------------------
# 4. MEASURE — LEG B. The same 160 files, with the GTK integration suite running, so the
#    code leg A can only see at 0% is measured where it is actually exercised.
#
#    Runs through `scripts/gtk-run.sh` for the same four reasons step 5 does — a private
#    display, a private bus, criticals fatal, and output that cannot wedge a reader — and
#    through the SAME script rather than a second copy of that nesting, because getting
#    the order wrong fails favourably and a green run proves nothing.
#
#    NOT merged with step 5. Running the suite once under instrumentation and taking both
#    verdicts would be tidier and is wrong twice: `cargo llvm-cov` sets `cfg(coverage)`
#    and changes the build profile, so the suite would no longer be verified in the shape
#    it ships in, and a coverage-tool failure would then also read as a test failure.
#    Nothing is forwarded from the caller here either — see the argument parser, which
#    now refuses an unknown flag rather than letting one reshape leg A's run.
# --------------------------------------------------------------------------------------
echo
echo "coverage: leg B — measuring the same scope with the GTK integration suite..."
targets="$(leg_b_targets)" || exit 1
read -ra LEG_B_TARGETS <<< "$targets"
if ! "$(dirname "$0")/gtk-run.sh" coverage "$FULL_BUDGET" \
        cargo llvm-cov "${PACKAGES[@]}" "${MERGE[@]}" "${LEG_B_TARGETS[@]}" \
        --summary-only --features gtk-integration-tests \
        --ignore-filename-regex "$IGNORE|$IGNORE_TESTONLY"; then
    echo "coverage: LEG B REFUSED — the instrumented integration run did not succeed, so" >&2
    echo "coverage: there is no full-suite figure to render a verdict on. That is a failure" >&2
    echo "coverage: of the run, not a coverage regression: read the output above." >&2
    exit 1
fi

# --------------------------------------------------------------------------------------
# 5. LEG B's SCOPE verdict, against the SAME manifest. This is what makes leg B's number
#    comparable to anything: enabling the feature pulls test scaffolding into the measured
#    set, `IGNORE_TESTONLY` removes the files known to be scaffolding, and the equality
#    below is what catches the ones that are not yet.
# --------------------------------------------------------------------------------------
full_now="$(measured_scope "$IGNORE|$IGNORE_TESTONLY")"
full_entered="$(LC_ALL=C comm -13 <(printf '%s\n' "$recorded") <(printf '%s\n' "$full_now"))"
full_departed="$(LC_ALL=C comm -23 <(printf '%s\n' "$recorded") <(printf '%s\n' "$full_now"))"
if [ -n "$full_entered" ] || [ -n "$full_departed" ]; then
    {
        echo
        echo "=== coverage: LEG B SCOPE MISMATCH ==="
        echo "Leg B measured a different set of files from $SCOPE_FILE, so its percentage"
        echo "is not comparable to FLOOR_FULL and no verdict is rendered on it."
        if [ -n "$full_entered" ]; then
            echo
            echo "ONLY IN LEG B — measured with the feature on, but not in the manifest:"
            printf '  + %s\n' $full_entered
            echo
            echo "Almost certainly test scaffolding that only compiles with the feature. If it"
            echo "is, add it to IGNORE_TESTONLY with the narrowest term that names it — coverage"
            echo "OF TEST CODE moves the number without saying anything about the product. If it"
            echo "is production code that only exists under the feature, that is a different"
            echo "problem and the scope decision belongs in IGNORE."
        fi
        if [ -n "$full_departed" ]; then
            echo
            echo "ONLY IN THE MANIFEST — leg A measures these and leg B does not:"
            printf '  - %s\n' $full_departed
            echo
            echo "IGNORE_TESTONLY is over-broad: it is removing production files from leg B,"
            echo "which would let untested GTK-wired code hide from the only leg that can see it."
        fi
    } >&2
    exit 1
fi
echo "coverage: LEG B SCOPE OK — $(printf '%s\n' "$full_now" | wc -l) files measured, matching $SCOPE_FILE."

# --------------------------------------------------------------------------------------
# 6. FLOOR_FULL verdict — the number that must go up.
# --------------------------------------------------------------------------------------
full_pct="$(cargo llvm-cov report "${PACKAGES[@]}" "${MERGE[@]}" --summary-only --ignore-filename-regex "$IGNORE|$IGNORE_TESTONLY" \
            | awk '$1 == "TOTAL" { print $10 }')"
if cargo llvm-cov report "${PACKAGES[@]}" "${MERGE[@]}" --summary-only --fail-under-lines "$FLOOR_FULL" \
       --ignore-filename-regex "$IGNORE|$IGNORE_TESTONLY" >/dev/null; then
    echo "coverage: FLOOR_FULL OK — leg B (unit + GTK suite) scoped LINES ${full_pct:-?} >= FLOOR_FULL $FLOOR_FULL."
    exit 0
fi
echo "coverage: FLOOR_FULL FAILED — leg B scoped LINES ${full_pct:-?} is below FLOOR_FULL=$FLOOR_FULL." >&2
echo "coverage: the scope is unchanged and BOTH test suites ran, so this is code that no" >&2
echo "coverage: test reaches at all — not code that merely needs a display. This is the" >&2
echo "coverage: verdict the two-leg split exists to render; it has no lever but tests." >&2
exit 1
