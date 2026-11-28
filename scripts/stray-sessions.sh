#!/usr/bin/env bash
#
# List — and with --reap, stop — this user's processes still attached to a D-Bus session
# bus that no longer exists.
#
#     scripts/stray-sessions.sh                # report; exit 1 if any stray is found
#     scripts/stray-sessions.sh --reap SECONDS # stop those started in the last SECONDS
#
# Reaping is bounded by age on purpose. A stray daemon hands its dead bus to whatever it
# launches, so the report also lists the operator's own programs started through one (a
# file manager, a terminal); killing those loses their windows. A rig's leftovers were
# started during the session that ran it, so that session reaps by its own age and leaves
# older entries for the operator to close.
#
# A test rig that starts a private bus (`dbus-run-session`, a hand-made `dbus-daemon`)
# lets that bus ACTIVATE the desktop's own services — kglobalaccel5, kactivitymanagerd,
# xdg-desktop-portal-kde. When the rig ends the bus goes, but they do not: they are
# re-parented to `systemd --user` and run for weeks. One that reached the live display
# holds X11 key grabs there, so the operator's shortcuts die or the keyboard stops
# answering; and anything such a daemon launches — a Konsole from a shortcut — inherits
# the dead bus, so every program started from that terminal runs cut off from the
# desktop (Scribobulate, for one, can no longer find its running copy and starts a
# second). POLICY § Test rigs and the live desktop; gtk4-rs skill AP-300 family.
#
# "Stray" is decided by the BUS, never by process name: the same daemons run on the real
# desktop under identical names, and matching by name is how a teardown kills the
# operator's own (gtk4-rs skill AP-132). The live bus is never a stray, whatever its state.
set -u

reap=false
window=0
case "${1:-}" in
    "") ;;
    --reap)
        reap=true; window=${2:-}
        case "$window" in '' | *[!0-9]*) echo "usage: $0 [--reap SECONDS]" >&2; exit 2 ;; esac ;;
    *) echo "usage: $0 [--reap SECONDS]" >&2; exit 2 ;;
esac

live="unix:path=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/bus"

# True when the bus an address names has no listening socket any more. A path is looked
# up through the process's own root, so a sandbox's bus (Steam's pressure-vessel, a
# WebKit or Flatpak sandbox), which exists only inside its mount namespace, is not
# mistaken for a dead one.
bus_is_dead() {
    local pid=$1 addr=$2 sock
    case "$addr" in
        unix:path=*)
            sock=${addr#unix:path=}; sock=${sock%%,*}
            [ -r "/proc/$pid/root/" ] || return 1
            [ ! -S "/proc/$pid/root$sock" ] ;;
        unix:abstract=*)
            sock=${addr#unix:abstract=}; sock=${sock%%,*}
            ! grep -qF " @$sock" /proc/net/unix ;;
        *) return 1 ;;
    esac
}

victims=()
found=0
for dir in /proc/[0-9]*; do
    pid=${dir#/proc/}
    [ "$pid" = "$$" ] && continue
    [ -O "$dir" ] || continue
    [ -r "$dir/environ" ] || continue
    addr=$({ tr '\0' '\n' < "$dir/environ" | sed -n 's/^DBUS_SESSION_BUS_ADDRESS=//p'; } 2>/dev/null) || continue
    [ -n "$addr" ] || continue
    case "$addr" in "$live" | "$live,"*) continue ;; esac
    # Steam's launcher holds the address of the bus it builds inside its container, which
    # its own mount namespace does not have yet; the root lookup below cannot see it.
    case "$addr" in unix:path=/run/pressure-vessel/*) continue ;; esac
    bus_is_dead "$pid" "$addr" || continue
    found=$((found + 1))
    age=$(ps -o etimes= -p "$pid" 2>/dev/null | tr -d ' ')
    $reap && [ -n "$age" ] && [ "$age" -le "$window" ] && victims+=("$pid")
    printf '%s  %s  %s\n' "$pid" "$(ps -o lstart= -p "$pid" 2>/dev/null)" \
        "$({ tr '\0' ' ' < "$dir/cmdline"; } 2>/dev/null | cut -c1-80)"
done

if [ "$found" -eq 0 ]; then
    echo "no processes on a dead session bus"
    exit 0
fi
if ! $reap; then
    echo "$found process(es) on a dead session bus"
    exit 1
fi
if [ "${#victims[@]}" -eq 0 ]; then
    echo "$found process(es) on a dead session bus, none started in the last ${window}s; nothing stopped"
    exit 1
fi
kill "${victims[@]}" 2>/dev/null
sleep 0.5
kill -9 "${victims[@]}" 2>/dev/null
echo "stopped ${#victims[@]} of $found process(es) on a dead session bus"
