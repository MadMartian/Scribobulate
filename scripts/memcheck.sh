#!/usr/bin/env bash
#
# The GTK integration suite under Valgrind memcheck: a use-after-free or invalid read is
# reported at its first touch, with the access stack and the stack that freed the block.
#
#     scripts/memcheck.sh [gtk_suite arguments...]
#     scripts/memcheck.sh focusrelease              # one module, the way a seat runs it
#     scripts/memcheck.sh --skip window::           # what CI's second shard runs
#
# Linux only. Not a pipeline step: under memcheck the suite is 20 to 50 times slower, so
# it runs weekly on CI (.github/workflows/memcheck.yml) and by hand on one filter. The
# suite is the pipeline's own `gtk_suite` target, run through `scripts/gtk-run.sh` like
# every other GTK run, so the display, the private bus and `G_DEBUG=fatal-criticals` are
# the pipeline's and not a second copy of them. Valgrind enters as Cargo's target RUNNER,
# which wraps the test binary and nothing else; `--trace-children=yes` then follows the
# driver into every per-module child it starts, which is where GTK runs.
#
# WHY VALGRIND AND NOT ASAN. The defect this exists for (the finalized-object death in the
# GTK suite) shows as `g_object_ref` reading a freed GObject, i.e. the bad READ happens
# inside libgobject. ASan checks only code it instrumented, and the distribution's GLib
# and GTK are not instrumented, so ASan would poison the freed block and then not look at
# the one access that matters. Valgrind checks every instruction in every library. ASan
# would also need a nightly toolchain for `-Zsanitizer`, and rust-toolchain.toml pins a
# stable one so that the gates mean the same thing on every machine.
#
# WHAT FAILS THE RUN, AND WHAT DOES NOT.
#   - Any memcheck error (invalid read or write, invalid or mismatched free, overlapping
#     copy) not covered by scripts/memcheck.supp. `--exit-on-first-error` ends the child at
#     the first one, so the driver marks THAT case failed (exit code 99) and starts a fresh
#     child for the rest of its module: the guilty case fails, not whichever ran next.
#   - Any suite failure, reported separately so a slowdown-induced timeout is not read as
#     a memory error, and the other way round.
#   - A child log with no ERROR SUMMARY: that process died before memcheck could finish,
#     so the run cannot vouch for it.
#   - Leaks do NOT fail it, and are not checked (`--leak-check=no`). This run answers one
#     question, "does anything touch freed memory?". Leak growth is owned by pipeline step
#     5b, which asserts that the objects of a known unit die (GEP-105); a leak report
#     printed here would be a warning nobody acts on (GEP-6), and it would need a large
#     suppression file for GTK's process-lifetime allocations to say anything at all.
#   - Uninitialised-value errors are off (`--undef-value-errors=no`). They are the bulk of
#     memcheck's noise in pixman, cairo, fontconfig and Xlib, they are not this run's
#     question, and turning them off makes memcheck markedly faster. Addressability
#     checking, which is what finds a use-after-free, is unaffected.
#
# Exit: 0 clean · 3 memcheck errors · 1 suite failures only · 2 could not run ·
#       124/137 passed through from gtk-run.sh (a wedge or a kill: no verdict).
#
# Environment:
#   SCRIB_MEMCHECK_BUDGET        whole-run wall clock, seconds (default 20400, 5h40m)
#   SCRIB_MEMCHECK_CASE_TIMEOUT  gtk_suite's per-case cap, seconds (default 1800)
#   SCRIB_MEMCHECK_LOGDIR        where the per-process memcheck logs go (default: a new
#                                private temp directory, kept and named at the end)
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(dirname "$here")
supp="$here/memcheck.supp"

if [ "$(uname -s)" != Linux ]; then
    echo "memcheck: Linux only (Valgrind memcheck; the suite runs on a private Xvfb)." >&2
    exit 2
fi
command -v valgrind >/dev/null || { echo "memcheck: valgrind is not installed." >&2; exit 2; }
[ -r "$supp" ] || { echo "memcheck: suppressions file $supp is missing." >&2; exit 2; }
# VALGRIND_OPTS is split on whitespace, so a path with a space would break it silently
# into two options. Refuse instead.
case "$repo" in *[[:space:]]*) echo "memcheck: the checkout path contains whitespace; Valgrind's option string cannot carry it." >&2; exit 2 ;; esac

budget="${SCRIB_MEMCHECK_BUDGET:-20400}"
case_timeout="${SCRIB_MEMCHECK_CASE_TIMEOUT:-1800}"
if [ -n "${SCRIB_MEMCHECK_LOGDIR:-}" ]; then
    logdir="$SCRIB_MEMCHECK_LOGDIR"
    mkdir -p "$logdir" || exit 2
    # Stale logs from an earlier run would be read as this run's verdict.
    if [ -n "$(ls -A "$logdir")" ]; then
        echo "memcheck: $logdir is not empty; refusing to mix runs." >&2
        exit 2
    fi
else
    logdir=$(mktemp -d -t scrib-memcheck.XXXXXX) || exit 2
fi

# Build outside the session and outside Valgrind, so a compile error is reported as one.
cd "$repo" || exit 2
cargo test --features gtk-integration-tests --test gtk_suite --no-run || exit 2

host=$(rustc -vV | sed -n 's/^host: //p')
runner_var="CARGO_TARGET_$(printf '%s' "$host" | tr '[:lower:]-' '[:upper:]_')_RUNNER"

# GSlice (GLib before 2.76) hands a freed GObject back to its own magazine instead of to
# free(), so memcheck never sees the free and the use-after-free is invisible. Force
# plain malloc. Harmless on newer GLib, where GSlice is malloc already.
export G_SLICE=always-malloc
# Every wait in the suite's shared pump (src/testpump.rs, "the time scale") is
# multiplied by this, so a watchdog does not fire on work that is merely slow and a
# "has it stopped moving" window does not close before the movement starts. 20 is the
# low end of memcheck's measured slowdown. This script owns the number.
export SCRIB_TEST_TIME_SCALE=20
export "$runner_var=valgrind"
# --trace-children-skip: system helpers a test may spawn are not this tree's code.
# --child-silent-after-fork: a fork's child writes no log of its own. Without it, every
#   fork opened a log, and one that then exec'd a skipped helper (above) ended with no
#   ERROR SUMMARY, which the verdict below must read as a process that died under
#   memcheck: 23 such logs failed the first CI run (2026-12-04). A child that execs a
#   traced program still gets that program's full log; what goes unchecked is only the
#   few instructions between fork and exec.
# --freelist-vol: freed blocks stay unallocatable (and flagged) for this many bytes of
#   later frees; the default 20 MB is a few windows' worth, too short for an idle that
#   fires after a teardown and a few more cases.
# --malloc-fill / --free-fill: a stale read sees a recognisable pattern, not plausible
#   data, so a program that survives the report still misbehaves visibly.
export VALGRIND_OPTS="--tool=memcheck --trace-children=yes \
--trace-children-skip=/usr/*,/bin/*,/sbin/* --child-silent-after-fork=yes \
--exit-on-first-error=yes --error-exitcode=99 \
--undef-value-errors=no --leak-check=no \
--malloc-fill=0xAA --free-fill=0xDD --freelist-vol=500000000 \
--num-callers=50 --gen-suppressions=all \
--suppressions=$supp --log-file=$logdir/memcheck.%p.log"

echo "memcheck: $runner_var=valgrind; logs in $logdir"
"$here/gtk-run.sh" memcheck "$budget" \
    cargo test --features gtk-integration-tests --test gtk_suite -- \
    --timeout "$case_timeout" "$@"
rc=$?
case "$rc" in 124 | 137) exit "$rc" ;; esac

# ── Verdict from the logs, not only from the suite's exit status ─────────────────────
# A clean exit could also mean memcheck never ran (GEP-87), so the logs must show it did:
# one per process, each ending in an ERROR SUMMARY.
shopt -s nullglob
logs=("$logdir"/memcheck.*.log)
dirty=() incomplete=()
for log in "${logs[@]}"; do
    # `--exit-on-first-error` ends the process WITHOUT an ERROR SUMMARY, so its own exit
    # line is the error marker; reading only the summary filed every caught error under
    # "did not finish" (measured on the first planted run).
    if grep -q "Exit program on first error" "$log" || grep -qE "ERROR SUMMARY: [1-9]" "$log"; then
        dirty+=("$log")
    elif ! grep -q "ERROR SUMMARY:" "$log"; then
        incomplete+=("$log")
    fi
done

echo
echo "memcheck: ${#logs[@]} process log(s); ${#dirty[@]} with errors; ${#incomplete[@]} without a summary."
for log in "${dirty[@]}"; do
    echo
    echo "===== memcheck errors: $log ====="
    # Whole, not filtered: `--exit-on-first-error` keeps it to one error, and a filter
    # that missed an error kind memcheck added later would print an empty block (GEP-2).
    # It holds the access stack, the stacks that freed and allocated the block, and a
    # ready-made suppression stanza for scripts/memcheck.supp if the error is benign.
    cat "$log"
done
for log in "${incomplete[@]}"; do
    echo
    echo "===== no ERROR SUMMARY (the process did not finish under memcheck): $log ====="
    tail -n 20 "$log"
done

if [ "${#logs[@]}" -lt 2 ]; then
    echo "memcheck: NO VERDICT — fewer than two memcheck logs (driver and one child), so" \
         "Valgrind did not follow the suite into its children."
    exit 2
fi
if [ "${#dirty[@]}" -gt 0 ] || [ "${#incomplete[@]}" -gt 0 ]; then
    echo "memcheck: FAILED — memory errors (above). Each names its process's Command line;"
    echo "memcheck: the suite output names the case that was running (exit code 99)."
    exit 3
fi
if [ "$rc" -ne 0 ]; then
    echo "memcheck: suite FAILED with no memcheck error. Under memcheck a case can time out"
    echo "memcheck: or miss a frame-clock deadline from slowness alone; re-run that case"
    echo "memcheck: without Valgrind before reading it as a defect."
    exit 1
fi
echo "memcheck: clean."
exit 0
