# Plan: Test flakes eliminated by construction

## Problem

Five tests failed intermittently. Each failure cost a gate re-run and, worse, taught everyone to
re-run instead of reading. The operator's brief: remove the flake risk **by construction**. A
verdict must not depend on scheduling, timing, load, instrumentation or the order of platform
events. Retries, longer timeouts and quarantine are ruled out.

All five are redesigned or worked around (approaches 1 to 5). What keeps this plan open is
[the remaining work](#remaining-work): the window tests still outside the teardown barrier, and the
audit of the quiet-period waits. Neither is recorded anywhere else.

### Root cause

- **Two read a quiet period as completion** (live reload, zoomed window). `testpump::until_stable`
  declares "settled" once a sampled value has not changed for N ms. A platform that is only *slow*
  gives that reading before it has acted, so the green run and the flake share one code path.
- **One compared two wall-clock timings** (XInclude).
- **One depended on the stack Windows' own dispatch left over** (raw-thread overflow).
- **One was a race inside GTK** (finalized object): its icon cache can drop an icon's last
  reference on a loader thread while the main thread looks the same icon up.

## Possible approaches

### ✅ 1. XInclude linear-time guard: count the work, don't time it (implemented; confirmed)

`cap_sized_runs_of_declarations_are_screened_in_linear_work` (`src/imagedecode/xinclude/tests.rs`)
counts the positions the screen examines (`EXAMINED`, charged through `examined!`) and stops at a
ceiling, so a quadratic fails in steps instead of hanging. The count is exact, so every run gives
the same ratio. **Not covered:** a quadratic inside a primitive that does not charge `EXAMINED`.

The other guards that held a walk to a wall-clock ceiling count its work the same way, through
`htmlmark::work` (on in `htmlmark`'s own tests, and in the application's by its dev-dependency's
`work-count` feature): hostile HTML, the copy's deletion marks, the Markdown writer's limit, the
disclosure and tight-construct scans, list renumbering and the source map of nested lists. The
style-text pass of the XInclude screen uses `EXAMINED`. The same limit applies to all of them: a
walk or a search that does not charge is not counted (GEP-77).

Left on a clock, on purpose:

- **Duration-matched growth** (`testtiming::matched_growth`: the annotation scan, two export
  walks, the HTML block, the normaliser, the task section). Both sides take the same time, so
  load lands on both and cancels, and unlike a count it also sees a quadratic inside a primitive.
- **GtkSourceView's highlighting** (`mdlanguage.rs`): the work is the library's, with nothing of
  ours to charge.
- **Time is the subject**: network and lock deadlines, the update helper, and the test in
  `links.rs` that nothing waits for a network share.

### ✅ 2. Split-mode live reload: wait for the restore to finish (implemented; under observation)

The tests in `src/window/outline_reload_tests.rs` park on a known line with animations off, then
wait for `preview::restore_generation`, a test-only count of restores that have finished. Finished,
not first landed: a restore has two writers, and the first can land on a clamp against a layout
that is still tiny. Production still treats that early clamp as settled; whether the second writer
can ever run first is not measured. CI observation, including the separate macOS shape that was one
line off, is tracked in ISSUES.md's Monitored issues.

Two waits in this same file are still quiet-period waits; see
[the audit](#2-audit-the-quiet-period-waits).

### ✅ 3. macOS zoomed window: drive the misreport, don't race AppKit for it (implemented; confirmed)

The decision is a pure function, `winplace::geom::zoomed_at_capture`, tested on every platform. The
macOS wiring test (`a_maximized_window_is_saved_maximized_when_the_platform_misreports_it`) forces
the misreport through a test-only seam. **Not covered by CI:** that AppKit really misreports. That
is MANUAL-TEST 15.10m, run by the `mac` seat at each GTK bump.

### ✅ 4. Raw-thread stack overflow: measure the filter's stack (implemented; confirmed)

`the_report_fits_the_stack_a_raw_thread_has_left_when_it_overflows`
(`support/src/forensics/exception/tests.rs`) paints the stack, calls the crash filter and asserts it used at
most 8 KiB. **Not covered (accepted by the operator):** a real overflow on a thread with no stack
guarantee, end to end, because Windows decides whether the filter runs at all.

### ✅ 5. Finalized-object death: only the main thread lets an icon go (implemented; under observation)

The cause is upstream (GNOME/gtk#8286), not the leaked production callback this plan first
suspected. `src/iconhold.rs` keeps a reference to every icon until the main thread finds it is the
last one, so a loader thread never drops it. The app installs it too, and the suite runs the app's
copy; it replaced one the suite had of its own, which held icons for the length of a case. Clearing
the icon cache between cases was tried first and the crash recurred. CI observation is tracked in
ISSUES.md.

### ✅ 6. A window-teardown barrier with a death assertion (implemented; adoption incomplete)

`window::testkit::Teardown` destroys a test's windows, drains the main loop, and fails the test if
it left a dialog open, or if a window, its tabs' state or their views are still alive. It was built
to find the holder behind the finalized-object death. That turned out to be GTK's, but the barrier
earns its place: it found a production leak on its first run (GTK4Rs/AP-407) and gives every window
test a known end state. POLICY § GTK-object integration tests makes it mandatory, and `cargo xtask
lint-references` check 27 enforces it. **Not covered:** a late callback holding only a weak
reference or a raw pointer; approach 7 covers that.

### ✅ 7. A weekly memory-checker run (implemented; running)

`.github/workflows/memcheck.yml` runs the GTK suite under Valgrind every week, so a use-after-free
fails the case that commits it. Every scheduled run so far has passed. POLICY § Memory-checker run
holds its rules.

### ✅ 8. Animations off by default in the GTK suite (implemented)

`testmotion::SuiteMotion` turns them off around every test, so a scroll is one synchronous write. A
test whose subject is an animation opts back in. The cost, recorded in `src/testmotion.rs`, is that
an animation-only defect is guarded only by the tests that opt in.

### 💡 9. A quiet-period wait answers only "has it stopped moving?"

`until_stable` stays for tests whose subject IS quiescence. A wait for a known target uses
`until(value == target)`. A wait on deferred production work waits on that work's completion:
`farscroll::after_line_heights_validated` for layout, or a test-only counter (the operator accepts
these in production deferral code, compiled only into the GTK integration-test build). Not yet
applied beyond approaches 2 and 3.

### ❌ 10. Per-case process isolation by default

Hides a dangling reference rather than fixing it (GEP-92), and costs about 3.5 s per case on macOS.

### ❌ 11. More samples, wider thresholds, longer quiet windows, re-run on failure

What the brief rules out. GEP-77: more draws cannot fix noise that grows with time.

## Remaining work

### 1. Empty the barrier's exemption list

`BARRIER_EXEMPT` (`xtask/src/lint/checks/architecture.rs`) lists twelve `src/window/` test files
still outside the barrier, each with what survived there. Each survivor is a holder still to
identify: a production leak to fix, something GTK keeps (the allow-list in `window::testkit`), or
the test's own reference.

The list predates `empty_closed_buffer` (`src/winstate/tab.rs`), and no entry has been re-tested
since, so some may already be clean. Start by putting each file on the barrier and recording what
still fails.

### 2. Audit the quiet-period waits

19 `until_stable` calls remain outside `src/testpump.rs`, in 12 files. There were 20 when this plan
was written; two of today's are in test files added since, and no rule discourages another. A first
reading, to be confirmed at each call:

- **A known target, so `until`:** both in `outline_reload_tests.rs` (first, because a flake there
  would spoil approach 2's observation); the parking scroll in `editoractions.rs`; the
  un-maximized size in `lifecycle.rs`.
- **Layout finishing, so its completion:** the preview height in `scrollsync.rs`, the re-rendered
  preview in `editoractions.rs`.
- **Nothing may move, so quiescence may be the honest subject:** the undo/redo check in
  `editoractions.rs`, the excursion rig in `preview/splice/excursion/rig.rs`.
- **Not yet classified:** the rest.

## Recommendation

1. Re-test the twelve exempt files, fix or file what is really held, and shrink the list.
2. Audit the 19 waits, starting with `outline_reload_tests.rs`, and add approach 9's rule to POLICY
   § GTK-object integration tests.
3. Retire this plan. The two CI observations do not hold it open: ISSUES.md carries their
   triggers, tallies and review dates. Retiring it means moving the validation policy below to
   POLICY if it is still wanted, and removing the citations in `AGENTS.md` and in check 27's doc
   comment.

## Validation policy

**Decided** (operator): no stress runs on the operator's or the seats' own hardware, and at most 3
runs of anything there. Each change is proved in three ways:

- **Correct:** the test passes locally, up to 3 runs, on each platform it runs on.
- **The guard still bites:** a planted fault goes red locally, up to 3 runs.
- **Robust:** CI's normal runs, with no added loops. A flake that only time can confirm is tracked
  in ISSUES.md's Monitored issues table.

## Proposed TDD Rubrics

None: this changes tests, not behaviour. A production leak found under the barrier is fixed under
the rubric that covers its feature, or brings its own.
