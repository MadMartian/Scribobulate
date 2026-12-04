# Plan: Test flakes eliminated by construction

## Problem

Five tests fail intermittently. Each failure costs a gate re-run and, worse, teaches everyone to
re-run instead of reading. The operator's brief: remove the flake risk **by construction**. A
verdict must not depend on scheduling, timing, load, instrumentation or the order of platform
events. Retries, longer timeouts and quarantine are ruled out.

The five:

| Test | Platform seen | Instrument today |
|---|---|---|
| XInclude screen's linear-time guard (`src/imagedecode/xinclude/tests.rs`) | Linux, under coverage | ratio of two wall-clock timings |
| Split-mode live-reload position tests (`src/window/outline_reload_tests.rs`) | Windows CI, once macOS | a quiet period read as "arrived" |
| macOS zoomed-window positive control (`a_maximized_window_is_saved_maximized_while_a_sibling_is_full_screen`, `src/window/lifecycle.rs`) | macOS CI and local | a quiet period read as "AppKit has misreported" |
| Raw-thread stack-overflow report (`a_stack_overflow_on_a_thread_rust_did_not_start_is_reported`, `src/forensics/exception/tests.rs`) | Windows CI | the stack Windows leaves after its own dispatch |
| GTK suite death on an already-finalized object (unrelated `window::` tests) | macOS and Linux CI | none: a real dangling pointer whose crash depends on timing |

### Root cause (shared)

Three of the five read a **quiet period as completion**. `testpump::until_stable` (26 references in
12 files) declares "settled" once a sampled value has not changed for N ms. A platform that is only
*slow* (a starved frame clock, a late AppKit Space switch) gives exactly that reading before it has
acted, so the green run and the flake share one code path. The other two are a wall-clock ratio and
the stack left over after an OS-owned path ran first. The finalized-object death is not a timing
verdict at all: it is a real dangling pointer whose *visibility* depends on timing.

## Per-test analysis

### ✅ XInclude linear-time guard (implemented; awaiting weeks of CI)

- **Mechanism (measured, three sightings, all under coverage):** the old test asserted
  `full < quarter*9 + 0.5 s` on two `Instant` timings of different length. Noise that grows with
  time (instrumentation, preemption) lands on the longer sample (GEP-77).
- **Proves:** the four overlapping-declaration shapes are screened in linear work, with no
  rescans in `check_doctypes`, `check_encodings` or `Unended::find`.
- **Built:** work is counted, not timed.
  `cap_sized_runs_of_declarations_are_screened_in_linear_work` (`src/imagedecode/xinclude/tests.rs`)
  reads a `#[cfg(test)]` thread-local `EXAMINED` in `src/imagedecode/xinclude.rs`, charged by every
  scan primitive through the `examined!` macro, which expands to nothing outside a test build. Its
  doc comment states the charging rule. Verdict: the work at the cap is under the test's
  `GROWTH` times the work at a quarter of it, and a step ceiling of `PER_BYTE` positions per input
  byte, enforced while the screen runs (`EXAMINED_CEILING`), so a quadratic panics in steps instead
  of hanging. The ceiling is wide because the overlapping DOCTYPE scans are bounded by the
  inspection budget, not the input. **No longer covers:** a quadratic inside a
  primitive that does not charge `EXAMINED`, and gzip inflation, which is bounded by the budget
  instead.

**Decided** (operator, 2026-12-04): a step-count ceiling is the only bound; no wall-clock hang
ceiling.

- **Validation:** per the [validation policy](#validation-policy). Each historical quadratic put
  back goes red at the ceiling: the DOCTYPE scan uncharged to the budget, `?>` searched again per
  `<?xml`, every `encoding` key judged again per declaration, and a failed end search in
  `Unended::find` repeated. The counts are exact, so every run gives the same ratio. The test's
  register entry stays open until weeks of CI pass with no recurrence.

### ✅ Split-mode live-reload position (implemented; awaiting Windows check and weeks of CI)

- **Mechanism (inferred; the failure shapes are measured on CI):** setup parked the editor with an
  animated `scroll_to_mark_when_ready(.., use_align=true ..)` and then read the position through
  `settled()`, which was `until_stable` with an 800 ms quiet window. An animated scroll writes
  nothing until the first frame-clock tick (GTK4Rs/AP-14). So a Windows runner whose frame clock
  stalls for 800 ms or more read top line 0 as settled, and a partial landing read 70
  (GTK4Rs/AP-115's staged landing). The macOS 441/442 shape is a different, unexplained off-by-one;
  keep it separate (GEP-81).
- **Proves:** TDD 3.2a, 12.16 and 7.5: after a live reload, the reading pane, the caret and the
  outline go back to where the reader was.
- **Built** (`src/window/outline_reload_tests.rs`):
  1. Setup is scaffolding. Animations are off (approach 2), so the park is a value write once
     layout is valid. `parked` waits `until` the known target is at the top with the outline on
     the target heading, then on `farscroll::after_line_heights_validated` so the park's own
     deferred re-issue has run. The split park waits until both panes show the heading.
  2. The restore is the subject. `preview::restore_generation(view)` counts progressive restores
     that have FINISHED on a view with the line placed (`src/preview/scroll.rs`,
     `RESTORES_LANDED`, bumped by `LandingProbe::part_done`). It is compiled only under
     `all(test, feature = "gtk-integration-tests")`. `reload_and_restore` waits for it to pass
     its pre-reload value (a rebuilt preview starts at 0), then reads the place once.
  3. The split preview is placed by the coalesced sync, not the restore. `settled_split_tops`
     waits for both views' layouts to be valid, then for `scroll.tick` to be empty, then reads
     once.
- **Finished, not first landed (measured, Linux/Xvfb):** a restore has two writers, the
  `notify::upper` handler and the kick-off idle. On the reloaded editor the handler "landed" on
  a clamp against a still-tiny `upper` (558, `page_size` 527, top line 1 for target 444); the idle
  ran afterwards whatever the handler decided and wrote line 444. Counting the first landing read
  line 1. The counter moves only when both writers are spent. In production the clamp is still
  treated as settled: if the idle ever ran first, nothing would follow the premature clamp. That
  ordering is not measured; it is a candidate for the Windows shape.
- **No longer covers:** the animated path of the park, which is not the subject. Mode-switch
  helpers in the same file (`settled_preview_top_and_heading`, the inline editor wait) still use
  `until_stable`; they are left for the approach 1 audit.

**Decided** (operator, 2026-12-04): animations are off for the whole GTK suite by default, and a
test whose subject is an animation opts back in, as `testmotion` already does for reduced motion. A
variance that survives with animations off points at an upstream GTK fault, outside our control.

**Decided** (operator, 2026-12-04): test-only completion counters are accepted in production
deferral code. Each is bumped where a deferred restore finishes and is compiled only into the GTK
integration-test build, so the release binary carries none of it.

- **Validation:** per the [validation policy](#validation-policy). Mutations: delete
  `restore_editor_place`, and remove `value_for_top_y`'s margin; both go red. The `windows` seat
  runs `outline_reload_tests` up to 3 times. The `mac` seat re-runs the 441/442 case to see whether
  that shape survives (if it does, it is a real off-by-one).

### ✅ macOS zoomed-window positive control (implemented; awaiting weeks of CI)

- **Mechanism (inferred; five sightings measured):** the control asserts
  `!maximized.is_maximized()` (`src/window/lifecycle.rs`, around line 605), that is, that AppKit has
  *already* misreported `isZoomed`. AppKit does that about 1.7 s after the sibling's Space becomes
  current (`winplace/src/macos/zoom.rs`). The test samples after a 2.5 s quiet window over
  `(is_maximized, is_fullscreen)`. `is_fullscreen` flips about 30 ms after the request, while the
  transition is still running (GTK4Rs/AP-405), so the quiet window can expire before the Space is
  current and before the misread lands.
- **Proves:** TDD 15.10c: a window zoomed at quit is saved maximized even while a sibling's Space
  is current (the `still_zoomed` correction).
- **Redesign:**
  1. Pull the decision out as a pure function,
     `zoomed_at_capture(apple_says_zoomed, frame, remembered: Option<Rect>) -> bool`, and test it
     with synthetic inputs on every platform: misread with the same frame gives true; a real unzoom
     (frame moved) gives false; never zoomed gives false.
  2. Test the wiring deterministically on macOS with ONE window and no Space. Zoom it, wait on
     `notify::maximized`, and assert the remembered frame equals the native frame. Then call capture
     through a test seam that forces `apple_says_zoomed = false`: the test drives the misread itself
     instead of racing AppKit for it.
  3. Any end-to-end test that remains waits on events, not on quiet (operator: quiescence is
     unreliable as a measure): the sibling's
     `NSWindowDidEnterFullScreenNotification` (already observed in
     `winplace/src/macos/fullscreen.rs`; expose a test counter), then `until(!is_maximized)`.

  **Cost:** a refactor of `still_zoomed` of about 20 lines, plus a test-only override, and a test
  rewrite of about 80 lines. **No longer covers (if step 3 is dropped):** that AppKit really
  misreports. That is a premise about the host (GEP-85), not our code.

**Decided** (operator, 2026-12-04): AppKit's real misreport moves to `tests/MANUAL-TEST.md`, with a
`mac`-seat check at each GTK bump. Step 3 is dropped from CI.

- **Built:** steps 1 and 2; step 3 dropped. `zoomed_at_capture` and its `Frame` live in
  `winplace/src/geom.rs`, tested on every platform; `still_zoomed` (`winplace/src/macos/zoom.rs`)
  calls it. `a_maximized_window_is_saved_maximized_when_the_platform_misreports_it`
  (`src/window/lifecycle.rs`, macOS) replaces the sibling test. It waits on `notify::maximized`,
  then `until` the remembered frame is the window's frame: AppKit calls the window zoomed a few
  points short of its final frame, and the next surface layout replaces the frame remembered then
  (MEASURED, GTK 4.24.1: 1718x1018 at the notify, 1728x1022 about 20 ms later, remembered about
  0.75 s on). It captures through `winplace::testing::capture_misread_as_not_maximized`
  (`test-support` only). The real misreport is MANUAL-TEST 15.10m, which reads a `winplace`
  debug line the correction logs.
- **Validation:** per the [validation policy](#validation-policy). Mutation: make `still_zoomed` return `apple_says_zoomed` only. The pure test and the wiring test
  both go red; the pure one goes red on Linux and Windows as well, with no seat needed.

### ✅ Raw-thread stack-overflow report (Windows) (implemented; awaiting weeks of CI)

- **Mechanism (partly measured):** `assert_a_reported_death` (`src/forensics/exception/tests.rs`)
  needs a report from a child process whose overflow leaves whatever stack Windows' own dispatch did
  not use. The unarmed control already dies `0xc0000005` some of the time (measured; GEP-103), so
  that leftover varies from run to run. When the armed child's dispatch re-faults before the filter
  runs, no report exists. Inferred source of the variation: CI VMs with different CPU types save
  XSAVE state of different sizes (AVX-512) onto the dying stack during dispatch.
- **Proves:** `src/platform/win32/crash.rs`'s claim that the report is written in under 8 KiB of
  stack, on a thread with no `SetThreadStackGuarantee` (GLib's workers).
- **Redesign:** prove that claim directly. Add a new mode to the probe child (the filter installs
  process-global state). On a raw `CreateThread` thread: commit the stack below SP and paint it with
  a canary. Invoke the armed filter with a synthetic `EXCEPTION_STACK_OVERFLOW` record and the
  thread's real context. Report the deepest overwritten byte. Assert `high_water <= 8 KiB` and that
  the report is complete. That is deterministic for a given build. Keep `a_stack_overflow_is_reported`
  (a thread Rust started, with a 20 KiB guarantee) as the end-to-end test through the real dispatch.
  The raw-thread *access violation* test keeps covering the raw-thread wiring (the `kernel32`
  frame). Delete the raw-thread overflow end-to-end test. **Cost:** about 80 lines (the child mode and
  the painter); no production change. **No longer covers:** a real overflow on a thread with no
  guarantee, end to end. Our code cannot make that reliable, since Windows decides whether the filter
  runs at all.
- **Built:** `the_report_fits_the_stack_a_raw_thread_has_left_when_it_overflows`
  (`src/forensics/exception/tests.rs`) runs the probe child in its `raw-thread-filter-stack`
  mode. The painter and the filter call are `provoke::filter_stack_on_a_raw_thread` in
  `src/platform/win32/crash.rs`, test-only beside the other provokers, because they reach the
  filter's private entry point. It paints 64 KiB below the measuring frame, checks the canary
  is there (all but the top 4 KiB, where the check's own calls land), calls the filter, and
  reports the deepest overwritten byte. The test asserts it is at most 8 KiB, the report
  complete and owner-only, and the backtrace at `kernel32`. MEASURED on Windows 10 19045, debug
  test build: 5000 bytes, the same on both runs.

**Decided** (operator, 2026-12-04): the coverage loss is accepted, and the unreported raw-thread
overflow does not become a production issue of its own.

- **Validation:** per the [validation policy](#validation-policy); a `windows-latest` loop on
  GitHub CI is permitted for this one (operator, 2026-12-04). Mutation: a 9 KiB stack buffer in the report path goes red every run. A painter that never paints
  (the positive control) must fail its own "canary present" precondition.

### ✅ GTK suite death on an already-finalized object (implemented; awaiting the mac repeat and weeks of CI)

- **Mechanism (inferred; five sightings measured, on two platforms, in five unrelated `window::`
  tests):** something outlives its window's teardown (an idle, timeout or tick source, or a raw
  pointer) and refs an object the teardown finalized. Whether that shows depends on (a) the deferred
  callback firing after finalize and (b) the allocator not having reused the memory. Both depend on
  scheduling and load. This is not a test defect; it is a probable production defect (CAM § Hot-path
  CAM).
- **Proves:** nothing yet; no test owns it.
- **Redesign:** turn "a later case sometimes crashes" into "the guilty case always fails".
  1. A window-teardown barrier in `window::testkit`, used by every GTK test that builds an
     application window (the 64 files with GTK tests under `src/window/`). It covers the window
     and every widget it owns, because those die with it: the barrier checks the window, its tabs'
     state and their views. A test that builds a widget on its own, with no application window,
     is outside it. Destroy the
     window and drop the test's strong refs. Drain the main context, including frame-clock and idle
     sources, until no *source* is pending (a bounded quiescence of pending sources, not of a value).
     Then assert that weak refs to the window, its tab state and its views are dead (GEP-105), and
     that no source still targets them.

     ✅ **Implemented:** `window::testkit::Teardown` (a scope guard, the first statement of every
     `window::` GTK test, inside its `with_state_home_for_test` closure where it has one) and
     `window::testkit::teardown` (for a window closed mid-test). The drain is bounded by a count of
     turns, and a loop still busy at the cap fails the test. "No source still targets them" is
     covered only for sources holding a strong ref: one holding a weak ref or a raw pointer, and
     firing after the drain, keeps nothing alive for a weak ref to witness; item 2 owns that case.
     `cargo xtask lint-references` check 27 refuses a `destroy()` in a window test outside the
     barrier. Its first run found one production leak, fixed: every editor that had been drawn
     outlived its window (GTK4Rs/AP-407). One GTK holder is allow-listed in `window::testkit`: a
     `GtkTextBuffer` that ever held a selection is never freed by GTK. Twelve `window::` test
     files are not yet adopted; check 27's `BARRIER_EXEMPT` lists each with what survives in it.
     Each is a holder still to find and fix in production; the list only shrinks.
  2. ✅ **Implemented:** a Linux memory-checker run of the GTK suite, so that a use-after-free is
     reported at the first touch with both stacks. `scripts/memcheck.sh` runs `gtk_suite`
     through `scripts/gtk-run.sh` with Valgrind memcheck as Cargo's target runner, following
     the driver into every per-module child; `.github/workflows/memcheck.yml` runs it weekly
     and on dispatch, in two shards. **Valgrind, not ASan:** the bad read in this defect is
     inside libgobject (`g_object_ref` on a finalized object), and ASan checks only code it
     instrumented, which the distribution's GLib is not; ASan would also need a nightly
     toolchain, which `rust-toolchain.toml`'s pin rules out. `--exit-on-first-error` ends the
     child at the first error, so the guilty case fails (exit code 99), not a later one. Leaks
     and uninitialised values are not checked; step 5b owns leaks. Proved on Linux with a
     planted read of a freed `Box` in a throwaway case: exit 3, the case named, the access,
     free and allocation stacks printed. **Not yet run on CI:** a scheduled workflow can be
     started only once it is on `master`.

  Once the holder is named, fix it in production and remove the issue. **Cost:** a barrier of about
  60 lines, plus adopting it across the `window::` tests. The memory-checker run is slow (hours), so it
  runs weekly. **Rejected:** per-case process isolation as the fix. Zero failures with
  isolation would mean the defect is hidden, not gone (GEP-92).

**On the memory checker** ("pay" means machine time, not money): run under Valgrind, the GTK suite
is some 20 to 50 times slower, hours instead of minutes. As a scheduled job on GitHub CI it costs
nothing on your hardware; the repository is public, so its CI minutes are free. Its upkeep is
`scripts/memcheck.supp`. Leak checking is off, so GTK's and GLib's one-time allocations need no
entries; each entry is an addressability report in a system library, with the reason it is benign.

**On making the barrier mandatory**, the debt is:
- **Adoption:** each existing window test ends with one barrier call instead of its own teardown,
  in about 64 files. Mechanical, but every one is touched.
- **The lint:** a check in `cargo xtask` that fails on `destroy()` in a window test outside the
  barrier. One more rule to keep working.
- **Time:** each test drains pending work before it ends, adding a little to every test.
- **The first run:** the barrier will likely fail some tests that pass today, because they leave a
  window alive after teardown. Each is a real leak to fix, or a GTK-owned holder to list in an
  allow-list kept short and justified line by line. This is the cost that matters, and it is also
  the point.

**Decided** (operator, 2026-12-04): the barrier is mandatory, with its lint. Its debt is confined
to the tests: the barrier lives in `window::testkit`, the lint in `cargo xtask`, and neither reaches
the release binary. The production fix for whatever holder it finds is the defect's own fix, not debt.
It is adopted module by module, so each failure it surfaces is fixed as it appears.

**Decided** (operator, 2026-12-04): the memory checker runs as a weekly scheduled job on GitHub CI.

- **Validation:** Linux first (the cheapest seat). Plant a strong-capturing idle that touches its
  window after destroy: the barrier must fail that case, and only that case. Then per the
  [validation policy](#validation-policy). The `mac` seat
  repeats this once the barrier lands.

## Validation policy

**Decided** (operator, 2026-12-04): no stress runs on the operator's or the seats' own hardware,
and at most 3 runs of anything there. Each redesign is proved in three ways:
- **Correct:** the redesigned test passes locally, up to 3 runs, on each platform it runs on.
- **The guard still bites:** each planted fault named under its test goes red locally, up to 3
  runs.
- **Robust:** CI, used modestly (its normal runs, no added loops unless a test's own section
  permits one). Once its redesign lands, the test's register entry moves to ISSUES.md's
  Monitored issues table, which sets its trigger, what counts, when it is fixed, its review
  date and its tally.

## Possible approaches (shared harness)

### 💡 1. A quiet-period wait answers only "has it stopped moving?"

`until_stable` stays for tests whose subject IS quiescence. Every wait for a known target uses
`until(value == target)`. Every wait on deferred production work waits on a completion counter
that the work exposes. Audit all 26 references. This removes the shape behind the live-reload and
zoomed-window flakes at its source.

### ✅ 2. Animations off by default in the GTK suite (decided; implemented)

Scrolls become synchronous writes. `testmotion::SuiteMotion` turns `gtk-enable-animations` off
around every body, at both harness entry points (`gtk_suite`'s `run_case` and the `#[gtktest::test]`
wrapper), and resets the property after. A test whose subject is a scroll animation opts back in
with `testmotion::AnimatedScrolls::pin()`; any other animation with
`animation::policy::EnableAnimationsGuard::set(true)`. Three tests had leaned on the old default
without saying so, and now opt in explicitly: the kinetic-glide and play-animations-off-freezes tests
failed their own preconditions with the default off, and the switch-back-before-the-restore-lands
test passed but no longer had a restore in flight. Forcing animations off inside an opted-in test
(the buffer-ends travel click) fails it, which proves the opt-in still reaches the animated path. Cost: an animation-specific regression
(GTK4Rs/AP-260, GTK4Rs/AP-361) is guarded only by the tests that opt in.

### ✅ 3. One window-teardown barrier with a death assertion (implemented; awaiting the mac repeat and weeks of CI)

As described for the finalized-object death. It also gives every `window::` case a deterministic
end state, which removes "the previous case left state behind" as a suspect for the live-reload
flake.

### ❌ 4. Per-case process isolation by default

Hides the finalized-object defect rather than fixing it (GEP-92), and costs about 3.5 s per case on
macOS (a 37-minute run).

### ❌ 5. More samples, wider thresholds, longer quiet windows, re-run on failure

What the brief rules out. GEP-77 measured that more draws cannot fix noise that grows with time.

## Recommendation

Order of work, cheapest and highest-value first:

1. **XInclude linear-time guard:** pure code, Linux-only validation, about a day.
2. **Split-mode live-reload position**, with approach 1 for its two helpers (and a decision on
   approach 2): needs a `windows` run.
3. **macOS zoomed-window control:** the pure decision test lands on any seat; the wiring test needs
   the `mac` seat.
4. **Raw-thread stack-overflow report:** `windows` seat, no production change.
5. **Finalized-object death**, with approach 3: the largest. Its outcome is a production fix.

Then audit the remaining `until_stable` references under approach 1.

## Proposed TDD Rubrics

None: these change tests, not behaviour. TDD 3.2a, 7.5, 12.16 and 15.10c keep their wording and
are proved by different instruments. TDD has no raw-thread clause, so the stack-overflow redesign
changes no rubric; the 8 KiB claim lives in `src/platform/win32/crash.rs`'s module docs.

## Technical details preserved

- `testtiming::matched_growth` exists and is the timing fallback if a step counter is ever rejected
  for the XInclude guard (GEP-77: limit √k; alternate the draws; keep each draw measurably long).
- AppKit misreports `isZoomed` about 1.7 s after a sibling enters full screen and recovers within
  about 35 ms of it leaving (`winplace/src/macos/zoom.rs`). `notify::fullscreened` fires about 30 ms
  after the request, before the transition ends (GTK4Rs/AP-405).
- Raw-thread filter headroom is measured at about 11.7 KiB on Windows 10 19045; Rust threads have
  about 24 KiB. Windows' dispatch path has about 5.5 KiB spare, and taking about 6 KiB flips the
  death to `0xc0000005`.
- `gtk_suite` runs one child process per test module and supports `--per-case` for diagnosis.
