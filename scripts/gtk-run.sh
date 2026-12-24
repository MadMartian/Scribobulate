#!/usr/bin/env bash
#
# Run a command against a THROWAWAY GTK session: a private X display, a private D-Bus,
# private runtime, temp, config, data, cache and state directories, criticals fatal, output that cannot wedge a reader,
# and a wall-clock bound.
#
#     scripts/gtk-run.sh <label> <budget-seconds> <command> [args...]
#
# `<label>` names the caller in this script's own verdicts ("integration", "coverage");
# `<budget-seconds>` is that caller's wedge bound. Exit status is the command's own,
# except that a timeout is reported as its own verdict and passed through as 124/137.
# SCRIB_GTK_RUN_SCREEN (e.g. 1600x1000x24) sets the display size; unset, xvfb-run's own.
#
# ── WHY THIS IS A SCRIPT AND NOT FOUR WORDS ON A COMMAND LINE ─────────────────────────
#
# Two runs need this session — the GTK integration suite (`scripts/run-integration.sh`) and
# pipeline step 5's full-suite coverage leg — and every one of the four concerns below was measured the
# hard way. A second hand-written copy of them is a copy that will be right on the day it
# is written and wrong afterwards: the nesting order in particular FAILS FAVOURABLY, so a
# green run in the wrong order is not evidence of anything.
#
#
# 1. IT ARMS `dbus-run-session`, WHICH POLICY HAS ALWAYS PRESCRIBED AND NOTHING RAN.
#
# In a session with no accessibility bus — every agent session, and any session whose
# `at-spi-dbus-bus.service` has gone stale — GTK emits `Unable to connect to the
# accessibility bus` as a `Gtk-CRITICAL`, and `G_DEBUG=fatal-criticals` promotes it to a
# SIGTRAP before a single test runs. The failure names accessibility, is not about
# accessibility, is not about the change under test, and reproduces identically on an
# untouched tree, so it costs a control build to disbelieve every time.
#
# POLICY § Build pipeline has said to run under `dbus-run-session` since that was
# measured. The contract's command did not, so the instruction lived only in prose and
# each caller supplied it by hand or got the SIGTRAP — precisely the failure the pipeline
# contract records about `G_DEBUG=fatal-criticals`, a prescribed gate with nothing in the
# toolchain arming it.
#
#
# 2. IT KEEPS BUS-ACTIVATED DAEMONS OFF THE CALLER'S STDOUT.
#
# ⚠ Without this the pipeline HANGS A READER FOREVER ON A PASSING RUN, which is the worst
# shape a gate can fail in: a green run and a wedged one are indistinguishable from
# outside. MEASURED 2026-08-28 — `scripts/pipeline.sh | tail -45` sat for 70 minutes on a
# pipeline that had finished in about 12.
#
# The mechanism: `dbus-run-session` starts a private bus, and GTK activity activates a
# crowd of services on it — reproduced in isolation as portal.Desktop, portal.Documents,
# PermissionStore, portal-{gnome,kde,gtk}, gvfs, org.a11y.Bus, atspi.Registry and
# secrets. The private `dbus-daemon` forks each one, so every one inherits this process's
# stdout and stderr. They outlive the bus (systemd --user reaps them as subreaper), so the
# write end of the caller's pipe stays open after the pipeline exits, and any reader
# waiting for EOF waits forever. `timeout` does not help: the command already finished.
#
# The fix is to hand the daemons a FILE instead of the caller's pipe. Everything below
# runs with its output redirected to `$log`, which is emitted here once the command is
# done — so a daemon that lingers holds a descriptor on a temp file nobody is waiting on,
# and this script's own exit closes the caller's pipe normally.
#
# Do NOT "simplify" this into a direct `dbus-run-session -- <cmd>`. The redirect IS the
# fix, and its absence is invisible until someone pipes the pipeline. Chasing the daemons
# individually (`GTK_USE_PORTAL=0` and friends) is whack-a-mole: the list above is nine
# services deep and grows with the desktop, and one missed entry restores the hang.
#
#
# 3. THE NESTING ORDER IS LOAD-BEARING: `xvfb-run` OUTSIDE, `dbus-run-session` INSIDE.
#
# ⚠ Inverted — which is how this ran until it was measured — the private bus is started
# BEFORE the display exists, so it inherits the ambient `DISPLAY`. Every service it
# activates then inherits that too, and the crowd from note 2 connects to the DEVELOPER'S
# REAL X SERVER instead of the Xvfb this exists to isolate. `xvfb-run` only rewrites
# `DISPLAY` for the command it wraps, so wrapping the test command alone isolates the
# tests and nothing else.
#
# MEASURED 2026-08-30 on the reference host: inverted, one run made ~20 connections to the
# live `:0` and printed `qt.qpa.xcb: could not connect to display :0` twenty-one times
# alongside `Maximum number of clients reached`; the session's X server was at 251 of
# X.org's 256-client default, so the step aborted under `G_DEBUG=fatal-criticals` with a
# `SIGTRAP` naming the accessibility bus — note 1's failure, arriving by a different road
# and immune to note 1's fix. In this order: zero contacts with `:0`, zero refusals.
#
# IT FAILS FAVOURABLY, which is why it survived. On a desktop with client slots to spare
# the leak is invisible and every test passes; it only goes red once the developer's own
# session is full, at which point it reports a fault in the accessibility bus. So a GREEN
# RUN IN THE INVERTED ORDER WAS NEVER EVIDENCE OF ISOLATION — it was evidence that the
# machine had room. An isolation boundary has to enclose everything that inherits the
# environment, not just the process under test.
#
#
# 4. IT BOUNDS THE RUN.
#
# A wedged GTK suite is a real failure mode (GEP-31 is a whole entry about
# misdiagnosing one), and an unbounded step turns it into a run nobody can tell from a
# slow one. Budgets are the caller's, and are deliberately generous: the timeout exists to
# catch a WEDGE, not to police duration. A timeout is reported as its own distinct verdict
# rather than as a command failure, because "it said no" and "it never answered" are
# different findings and must not print the same way.
set -uo pipefail

if [ "$#" -lt 3 ]; then
    echo "usage: $0 <label> <budget-seconds> <command> [args...]" >&2
    exit 2
fi
label="$1"
budget="$2"
shift 2

# `<label>` names the caller. It is only ever printed: nothing builds a path or a command
# from it (F-SEC-207: it once reached a `mktemp` template and a trap's source).

# ── 5. IT OWNS ONE DIRECTORY, AND THE RUN LIVES IN IT ────────────────────────────────
#
# A private bus isolates the SESSION BUS ONLY. Per-user sockets and mounts are found
# through XDG_RUNTIME_DIR, so a rig that inherits the caller's starts its own services
# inside the operator's /run/user/<uid>. MEASURED 2026-12-24: a rig's accessibility bus
# listening at /run/user/1000/at-spi/bus_105, its portals trying to mount
# /run/user/1000/doc, and its dconf writing /run/user/1000/dconf/user. A rig that ends
# there can take the desktop's own `at-spi/bus_0` with it.
#
# So each run gets `/tmp/scrib-run.XXXXXX` (0700), holding:
#
#     rt/    XDG_RUNTIME_DIR. Short on purpose: a socket path is limited to ~108 bytes.
#     tmp/   TMPDIR, so `xvfb-run`'s directory, test tempdirs and everything else a
#            killed run would strand in /tmp goes away with the run.
#     config/ data/ cache/ state/
#            XDG_{CONFIG,DATA,CACHE,STATE}_HOME, empty apart from what rendering reads:
#            the caller's `fontconfig` settings, fonts, icons and MIME types, linked.
#            Without them a run writes the operator's dconf, recent files and caches.
#     log    note 2's output file.
#
# HOME stays the caller's: cargo and rustup live under it. These override anything the
# caller exported, and `.cargo/config.toml`'s [env] pins too (they are not forced), so a
# rig that wants its own sets it inside the command: `... env XDG_STATE_HOME=x app`.
#
# `xvfb-run` is why `tmp/` matters: it removes its own directory in an EXIT trap, and
# `sh` runs no EXIT trap when a signal ends it, so every timeout used to leave one.
#
# ── 6. IT ENDS WHAT THE RUN LEFT BEHIND, THEN REMOVES THE DIRECTORY ──────────────────
#
# Note 2 keeps the bus-activated daemons off the caller's stdout; it does not end them,
# and a test can leave a detached child of its own. Everything the run starts inherits
# XDG_RUNTIME_DIR and TMPDIR, both naming this run's directory, so that is the identity:
# never a process name, because a `pkill Xvfb` or `pkill xdg-desktop-portal` reaches the
# developer's `:0` session, which is the one outcome this must never have.
#
# Then the directory goes, carefully. The document portal and gvfs MOUNT file systems
# inside `rt/`, and a delete that walks into the document portal deletes the real files
# it exports. So: the daemons first, then unmount, then refuse to remove anything while a
# mount remains, and `rm --one-file-system` behind that.
#
# A run that is signalled stops its command and cleans up here. A run that is SIGKILLed
# cannot, so it holds a lock on its directory and the next run removes any directory whose
# lock nobody holds.

# The processes of the run whose directory is $1.
run_processes() {
    local f pid
    for f in $(grep -lzxF -e "XDG_RUNTIME_DIR=$1/rt" -e "TMPDIR=$1/tmp" \
        /proc/[0-9]*/environ 2>/dev/null); do
        pid=${f#/proc/}
        pid=${pid%/environ}
        [ "$pid" = "$$" ] || echo "$pid"
    done
}

end_run_processes() {
    local dir="$1" sig n pids
    pids=$(run_processes "$dir")
    [ -n "$pids" ] || return 0
    echo "$label: reaping $(echo "$pids" | wc -l) process(es) left by a run in $dir."
    for sig in TERM KILL; do
        # shellcheck disable=SC2086  # a list of PIDs, split on purpose
        kill -s "$sig" $pids 2>/dev/null
        for n in 1 2 3 4 5 6 7 8 9 10; do
            sleep 0.1
            pids=$(run_processes "$dir")
            [ -n "$pids" ] || return 0
        done
    done
}

# Mount points below $1, deepest first.
mounts_under() {
    awk -v p="$1/" 'index($5, p) == 1 { print $5 }' /proc/self/mountinfo | sort -r
}

remove_run_dir() {
    local dir="$1" m
    # Only this script's own shape, a real directory, owned by this user.
    case "$dir" in /tmp/scrib-run.??????) ;; *) return 0 ;; esac
    [ -d "$dir" ] && [ ! -L "$dir" ] && [ -O "$dir" ] || return 0
    end_run_processes "$dir"
    for m in $(mounts_under "$dir"); do
        fusermount -u "$m" 2>/dev/null || fusermount -u -z "$m" 2>/dev/null
    done
    if [ -n "$(mounts_under "$dir")" ]; then
        echo "$label: NOT removing $dir: something is still mounted inside it." >&2
        return 1
    fi
    chmod -R u+rwX "$dir" 2>/dev/null
    rm -rf --one-file-system -- "$dir"
}

# Directories left by runs that were killed before they could clean up. `armed` is written
# after the lock is taken, so a run still setting up is never mistaken for a dead one.
sweep_dead_runs() {
    local dir
    for dir in /tmp/scrib-run.??????; do
        [ -e "$dir/armed" ] && [ -O "$dir" ] || continue
        (flock -n 8 && remove_run_dir "$dir") 8<"$dir/lock"
    done
}

sweep_dead_runs

run_dir=$(mktemp -d /tmp/scrib-run.XXXXXX) || exit 2
timeout_pid=
# Single-quoted, so `$run_dir` expands when the trap fires.
trap 'trap "" INT TERM HUP; remove_run_dir "$run_dir"' EXIT

on_signal() {
    trap '' INT TERM HUP
    if [ -n "$timeout_pid" ]; then
        # `timeout` leads its own process group, so a signal to this script's group never
        # reaches the command: pass it on, and insist after a few seconds.
        kill -TERM "$timeout_pid" 2>/dev/null
        for _ in $(seq 50); do
            kill -0 "$timeout_pid" 2>/dev/null || break
            sleep 0.1
        done
        kill -KILL -- "-$timeout_pid" 2>/dev/null
    fi
    echo "$label: interrupted."
    exit "$1"
}
trap 'on_signal 130' INT
trap 'on_signal 143' TERM
trap 'on_signal 129' HUP

exec 9>"$run_dir/lock" && flock -n 9 || exit 2
: >"$run_dir/armed"
mkdir -m 700 "$run_dir"/{rt,tmp,config,data,cache,state} || exit 2
# Links, so a run sees the same fonts; removing the run directory removes only the link.
link_real() {
    [ -e "$1" ] && ln -s "$1" "$2"
}
real_config="${XDG_CONFIG_HOME:-${HOME:-}/.config}"
real_data="${XDG_DATA_HOME:-${HOME:-}/.local/share}"
link_real "$real_config/fontconfig" "$run_dir/config/fontconfig"
for shared in fonts icons mime; do
    link_real "$real_data/$shared" "$run_dir/data/$shared"
done
log="$run_dir/log"

# `--kill-after` so a command ignoring SIGTERM still dies rather than becoming the hang
# this script exists to prevent.
#
# Wall clock around it, because the exit status alone cannot tell a timeout from a kill
# (F-SEC-208). 137 is "died on SIGKILL" and says nothing about who sent it: `timeout`
# does after the budget, and so does the kernel's OOM killer — or `earlyoom` — after a
# few seconds. Diagnosing the second as the first sends the reader after a wedge that
# never happened, which is the one misdiagnosis this project has a written anti-pattern
# about (GTK4Rs/AP-133).
#
# Run in the background and waited for, so a signal to this script is acted on at once
# rather than after the command ends. `<&0` keeps the caller's stdin, which a background
# job would otherwise lose. WAYLAND_DISPLAY and AT_SPI_BUS_ADDRESS would each lead the
# session back to the caller's desktop.
started=$(date +%s)
env -u WAYLAND_DISPLAY -u AT_SPI_BUS_ADDRESS \
    XDG_RUNTIME_DIR="$run_dir/rt" TMPDIR="$run_dir/tmp" \
    XDG_CONFIG_HOME="$run_dir/config" XDG_DATA_HOME="$run_dir/data" \
    XDG_CACHE_HOME="$run_dir/cache" XDG_STATE_HOME="$run_dir/state" \
    timeout --kill-after=60s "$budget" \
    xvfb-run -a ${SCRIB_GTK_RUN_SCREEN:+-s "-screen 0 $SCRIB_GTK_RUN_SCREEN"} \
    dbus-run-session -- \
    env G_DEBUG=fatal-criticals "$@" \
    <&0 >"$log" 2>&1 9>&- &
timeout_pid=$!
wait "$timeout_pid"
rc=$?
timeout_pid=
elapsed=$(( $(date +%s) - started ))

# A reader that has gone away must not end the script before it has cleaned up.
trap '' PIPE
cat "$log"

# `$budget` is a `timeout` duration and may carry a suffix; strip it for the comparison,
# and treat an unparseable one as "assume the budget elapsed" — the old behaviour, and
# the conservative direction for a verdict about a hang.
budget_secs=${budget%%[!0-9]*}
if [ "$rc" -eq 124 ] || { [ "$rc" -eq 137 ] && [ -n "$budget_secs" ] && [ "$elapsed" -ge "$budget_secs" ]; }; then
    echo
    echo "$label: NO VERDICT — the command did not finish within ${budget}s and was killed."
    echo "$label: this is a WEDGE, not a failure of the thing under test; the output above"
    echo "$label: is whatever it managed to print. Do not diagnose it from a parallel run"
    echo "$label: (GEP-31)."
elif [ "$rc" -eq 137 ]; then
    echo
    echo "$label: NO VERDICT — the command was killed by SIGKILL after ${elapsed}s, BEFORE"
    echo "$label: its ${budget}s budget elapsed. This is NOT a timeout and NOT a wedge:"
    echo "$label: something outside the command killed it. Check 'dmesg | grep -i oom' and"
    echo "$label: 'pgrep -a earlyoom' (GTK4Rs/AP-133) before reading anything above as a"
    echo "$label: result — an OOM kill mid-suite leaves output that looks like a failure."
fi

exit "$rc"
