#!/usr/bin/env bash
#
# Does this .app resolve everything it needs from inside itself? (TDD 26.1, 26.2, 26.3)
# And does it run on every macOS it says it runs on?
#
# STANDALONE ON PURPOSE. It takes a bundle path rather than reaching for the one
# bundle.sh just built, because a gate that can only run against its own producer's
# output cannot be shown to FAIL. Point it at a pre-bundling .app and it must reject it;
# that mutation is the only thing separating this from a check that always passes.
#
# THREE CONDITIONS, and none implies another:
#
#   1. STATIC. Every Mach-O in the bundle, walked with `otool -L`, references only
#      /usr/lib and /System/Library (the OS itself, present on every Mac by definition),
#      `@rpath/<name>` with <name> staged in Frameworks/, or an `@loader_path/…` /
#      `@executable_path/…` path that RESOLVES to an existing file inside the bundle,
#      every form resolved before it is judged (rpath.sh's `reference_problem`).
#      Install IDs are checked as well as load commands: an absolute ID left behind still
#      launches, so a launch test alone reports success on a half-done rewrite. And no
#      LC_RPATH may point outside the bundle (packaging/macos/rpath.sh's header).
#
#   2. DYNAMIC. Each program starts with the Homebrew prefix made unreadable. This is what
#      the static check cannot see -- a library found through some path the walk did not
#      model still fails here -- and it is run under `sandbox-exec` rather than by
#      manipulating DYLD_* variables, WHICH WOULD BE VACUOUS: an absolute load command
#      never consults DYLD_LIBRARY_PATH, so that form of the check passes a bundle that
#      is not self-contained at all. Do not "simplify" condition 2 into an env var.
#
#   3. MINIMUM macOS. No Mach-O needs a newer macOS than Info.plist promises
#      (LSMinimumSystemVersion). Homebrew installs packages built for the macOS it runs on,
#      so a bundle made on a newer Mac carries libraries for that one while its plist still
#      promises the older, and starts perfectly where it was made.
#      `--for-this-mac` is bundle.sh's, whose bundle may well stay here: a file newer than
#      the promise is then a note, and only one newer than this Mac is refused. dmg.sh runs
#      the strict form before it makes an image to hand on.
#
# The development machine HAS Homebrew GTK, so a bundle that still links it launches here
# perfectly. That is the whole reason condition 2 hides the prefix instead of trusting a
# plain launch, and the reason TDD 26.3 makes the control's own falsifiability a rubric.
#
# Usage: packaging/macos/verify-selfcontained.sh [--for-this-mac] <path-to-.app>
#        packaging/macos/verify-selfcontained.sh --self-test
set -euo pipefail

FOR_THIS_MAC=""
if [ "${1:-}" = "--for-this-mac" ]; then FOR_THIS_MAC=1; shift; fi
APP="${1:?usage: verify-selfcontained.sh [--for-this-mac] <path-to-.app> | --self-test}"
[ "$(uname -s)" = "Darwin" ] || { echo "error: macOS only" >&2; exit 1; }

# shellcheck source=rpath.sh
. "$(dirname "${BASH_SOURCE[0]}")/rpath.sh"

# The findings for Mach-O $2 of bundle $1, one line each; returns 2 when any reader fails,
# so a file that could not be read is never a file with nothing wrong with it.
object_findings() {
    local app="$1" obj="$2" name id why deps dep esc rp
    name="$(basename "$obj")"
    # The install ID, which is the half a launch test cannot see.
    id="$(install_id "$obj")" || return 2
    if [ -n "$id" ]; then
        why="$(reference_problem "$app" "$obj" "$id")"
        [ -z "$why" ] || echo "   EXTERNAL ID    $name: $id $why"
    fi
    deps="$(load_deps "$obj")" || return 2
    while IFS= read -r dep; do
        [ -n "$dep" ] || continue
        why="$(reference_problem "$app" "$obj" "$dep")"
        [ -z "$why" ] || echo "   EXTERNAL LOAD  $name: $dep $why"
    done <<< "$deps"
    # An rpath outside the bundle is searched BEFORE the executable's, so a file there
    # replaces a staged library even though every load command above reads as internal.
    esc="$(object_escaping_rpaths "$app" "$obj")" || return 2
    while IFS= read -r rp; do
        [ -n "$rp" ] || continue
        echo "   ESCAPING RPATH $name: $rp"
    done <<< "$esc"
}

# The lowest macOS that bundle $1 promises: the lower of its two programs' Info.plists.
promised_macos() {
    local plist v low=""
    for plist in "$1/Contents/Info.plist" "$1/Contents/Helpers/ScribManager.app/Contents/Info.plist"; do
        v="$(plutil -extract LSMinimumSystemVersion raw "$plist" 2>/dev/null)" && version_at_least "$v" 0 \
            || { echo "   cannot read LSMinimumSystemVersion from $plist" >&2; return 2; }
        if [ -z "$low" ] || version_at_least "$low" "$v"; then low="$v"; fi
    done
    printf '%s\n' "$low"
}

# Those of the Mach-O files $2 (one per line) that need a newer macOS than $1, one line each.
newer_than() {
    local obj needs
    while IFS= read -r obj; do
        [ -n "$obj" ] || continue
        needs="$(min_macos "$obj")" || return 2
        version_at_least "$1" "$needs" || echo "   NEEDS macOS $needs  $(basename "$obj")"
    done <<< "$2"
}

# The fail-closed arms of object_findings, against stand-in tools: a reader that fails
# must fail the object, not report it clean. ANTI-VACUITY first: real tools on an OS dylib
# read cleanly and find nothing; a Homebrew dylib, where present, is found external.
self_test() {
    local tmp failures=0 rc out
    tmp="$(mktemp -d)"
    finds() {  # $1 = stub dir ("" = real tools), $2 = expected (clean|found|unreadable), $3 = obj
        rc=0; out="$( [ -z "$1" ] || PATH="$1:$PATH"; object_findings "$tmp/S.app" "$3" 2>/dev/null )" || rc=$?
        local got=clean
        [ "$rc" -eq 0 ] || got=unreadable
        [ "$rc" -ne 0 ] || [ -z "$out" ] || got=found
        if [ "$got" = "$2" ]; then
            echo "   ok    $3 is $2${1:+ (${1##*/})}"
        else
            echo "   FAILED $3${1:+ (${1##*/})} (expected $2, got $got)"; failures=$((failures + 1))
        fi
    }
    stub_tool "$tmp/otool-crashes" otool 'exit 1'
    stub_tool "$tmp/otool-no-id" otool 'eval "last=\${$#}"; case "$3" in -D) echo "$last:" ;; *) exec /usr/bin/otool "$@" ;; esac'
    stub_tool "$tmp/otool-no-deps" otool 'eval "last=\${$#}"; case "$3" in -L) echo "$last:" ;; *) exec /usr/bin/otool "$@" ;; esac'
    mkdir -p "$tmp/S.app/Contents/MacOS" "$tmp/S.app/Contents/Frameworks"
    local os=/usr/lib/libgmalloc.dylib brew=/opt/homebrew/lib/libglib-2.0.0.dylib
    finds "" clean "$os"
    if [ -e "$brew" ]; then finds "" found "$brew"; else echo "   SKIPPED found case: no $brew"; fi
    finds "$tmp/otool-crashes" unreadable "$os"
    finds "$tmp/otool-no-id" unreadable "$os"
    finds "$tmp/otool-no-deps" unreadable "$os"

    # Condition 3, on programs built here for a macOS of our choosing.
    judges() {  # $1 = stub dir, $2 = expected (clean|found|unreadable), $3 = promised, $4 = file
        local got=clean
        rc=0; out="$( [ -z "$1" ] || PATH="$1:$PATH"; newer_than "$3" "$4" 2>/dev/null )" || rc=$?
        [ -z "$out" ] || got=found
        [ "$rc" -eq 0 ] || got=unreadable
        if [ "$got" = "$2" ]; then
            echo "   ok    ${4##*/} for macOS $3 is $2${1:+ (${1##*/})}"
        else
            echo "   FAILED ${4##*/} for macOS $3${1:+ (${1##*/})} (expected $2, got $got)"; failures=$((failures + 1))
        fi
    }
    printf 'int main(void) { return 0; }\n' > "$tmp/m.c"
    clang -arch arm64 -mmacosx-version-min=26.0 -o "$tmp/for26" "$tmp/m.c"
    clang -arch arm64 -mmacosx-version-min=26.4 -o "$tmp/for26.4" "$tmp/m.c"
    clang -arch x86_64 -mmacosx-version-min=10.13 -o "$tmp/old" "$tmp/m.c"
    lipo -create "$tmp/for26.4" "$tmp/old" -output "$tmp/both"
    stub_tool "$tmp/otool-no-version" otool '/usr/bin/otool "$@" | sed "s/minos/xxxxx/"'
    stub_tool "$tmp/otool-one-version" otool '/usr/bin/otool "$@" | sed "/minos/d"'
    stub_tool "$tmp/lipo-crashes" lipo 'exit 1'
    judges "" clean 26.0 "$tmp/for26"
    judges "" clean 26.10 "$tmp/for26.4"
    judges "" found 26.0 "$tmp/for26.4"
    judges "" found 26.0 "$tmp/both"
    judges "" clean 26.0 "$tmp/old"
    judges "$tmp/otool-crashes" unreadable 26.0 "$tmp/for26"
    judges "$tmp/otool-no-version" unreadable 26.0 "$tmp/for26"
    judges "$tmp/otool-one-version" unreadable 26.0 "$tmp/both"
    judges "$tmp/lipo-crashes" unreadable 26.0 "$tmp/for26"
    promises() {  # $1 = expected answer, or unreadable; $2, $3 = the two plists' versions, - for none
        local got i=2 p
        for p in "$tmp/S.app/Contents" "$tmp/S.app/Contents/Helpers/ScribManager.app/Contents"; do
            mkdir -p "$p"; plutil -create xml1 "$p/Info.plist"
            [ "${!i}" = - ] || plutil -insert LSMinimumSystemVersion -string "${!i}" "$p/Info.plist"
            i=$((i + 1))
        done
        got="$(promised_macos "$tmp/S.app" 2>/dev/null)" || got=unreadable
        if [ "$got" = "$1" ]; then
            echo "   ok    plists of $2 and $3 promise $1"
        else
            echo "   FAILED plists of $2 and $3 (expected $1, got $got)"; failures=$((failures + 1))
        fi
    }
    promises 26.0 26.0 26.0
    promises 26.0 27.0 26.0
    promises 26.0 26.0 27.0
    promises unreadable - 26.0
    promises unreadable 26.0 -
    promises unreadable 26.0 soon
    rm -rf "$tmp"
    [ "$failures" -eq 0 ] || { echo ":: self-test FAILED ($failures)"; return 1; }
    echo ":: self-test passed"
}

if [ "$APP" = "--self-test" ]; then
    self_test
    exit $?
fi

[ -d "$APP" ] || { echo "error: no bundle at $APP" >&2; exit 1; }
# Both programs, relative to the bundle: the second reaches the same libraries by an rpath
# of its own, so the first one starting says nothing about it.
PROGRAMS=(
    "Contents/MacOS/scribobulate"
    "Contents/Helpers/ScribManager.app/Contents/MacOS/scrib-manager"
)
for program in "${PROGRAMS[@]}"; do
    [ -x "$APP/$program" ] || { echo "error: no executable at $APP/$program" >&2; exit 1; }
done

echo ":: Condition 1 — no library resolved from outside the bundle"
findings=0
checked=0
# Read through rpath.sh, which FAILS CLOSED: a tool that crashed or answered nothing stops
# the gate here instead of reading as a bundle with nothing in it (its header has the two
# ways that happened). bundle_machos also refuses a bundle with no Mach-O files at all.
exe_rpath_control "$APP" || { echo "   FAIL — the positive control failed; nothing below could be trusted" >&2; exit 1; }
objs="$(bundle_machos "$APP")" || { echo "   FAIL — could not list the bundle's Mach-O files" >&2; exit 1; }
while IFS= read -r obj; do
    [ -n "$obj" ] || continue
    checked=$((checked + 1))
    found="$(object_findings "$APP" "$obj")" \
        || { echo "   FAIL — could not read $(basename "$obj")" >&2; exit 1; }
    [ -z "$found" ] || { printf '%s\n' "$found"; findings=$((findings + $(grep -c . <<< "$found"))); }
done <<< "$objs"

if [ "$findings" -ne 0 ]; then
    echo "   FAIL — $findings external reference(s) across $checked Mach-O files" >&2
    exit 1
fi
echo "   PASS — $checked Mach-O files, every reference internal"

echo ":: Condition 2 — each program launches with the Homebrew prefix unreadable"
# A private directory, removed on every exit: `mktemp -t X` creates X itself, so appending
# `.sb` to its name used to strand an empty X in $TMPDIR on every run.
PROFILE_DIR="$(mktemp -d -t scribo-selfcontained)"
trap 'rm -rf "$PROFILE_DIR"' EXIT
PROFILE="$PROFILE_DIR/profile.sb"
cat > "$PROFILE" <<'PROFILE_EOF'
(version 1)
(allow default)
(deny file-read* (subpath "/opt/homebrew"))
(deny file-read* (subpath "/usr/local"))
PROFILE_EOF

# `--probe-startup` prints a marker this project owns and exits 0. dyld binds the whole
# library graph before main() runs, so a missing library fails BEFORE the flag is looked
# at -- which is what makes a successful probe evidence about the graph.
#
# LC_ALL=C is retained deliberately though it is no longer load-bearing: the marker is
# ours and untranslated. It costs nothing and keeps this invocation independent of the
# tester's environment, which is the property the previous version of this check lost.
for program in "${PROGRAMS[@]}"; do
name="$(basename "$program")"
out="$(LC_ALL=C sandbox-exec -f "$PROFILE" "$APP/$program" --probe-startup 2>&1 || true)"

# Here-strings, never `printf | grep -q`: under pipefail grep quitting at its first match
# can SIGPIPE the writer and fail the pipeline (rpath.sh's header).
if grep -q 'Library not loaded\|dyld\[' <<< "$out"; then
    echo "   FAIL — $name: dyld could not resolve the graph with the prefix hidden:" >&2
    printf '%s\n' "$out" | head -4 >&2
    exit 1
fi

# ABSENCE OF A dyld ERROR IS NOT EVIDENCE THE BINARY RAN. A process that died for some
# other reason -- or never started -- also prints no dyld error, so a check that stops at
# the line above passes on silence. Requiring a rejected probe flag proves main() was
# entered, which in turn proves dyld resolved every library first, since the graph is
# bound before main().
#
# THE MARKER IS OURS, and that is the point of it. `app::STARTUP_PROBE_MARKER` is a
# constant with this gate named beside it, so there is one definition and whoever changes
# it is told what they break. It replaces a grep for GLib's `Unknown option`, which was
# never the application's string at all and which GLib TRANSLATES -- measured on one
# binary as `Unbekannte Option`, `Option inconnue`, `Opción desconocida`, i.e. a gate that
# went red on a good bundle in German. LC_ALL=C above is now belt-and-braces rather than
# load-bearing, and stays because it costs nothing.
#
# WHAT REACHING THIS PROVES, AND WHAT IT DOES NOT. The probe is the first thing either
# program looks at (the editor in run(), the session manager in main()), ahead of the renderer pin, the logger and GTK, so reaching it proves the LIBRARY
# GRAPH bound and nothing else -- which is exactly the question this gate asks. It says
# nothing about anything dlopen'ed later: pixbuf loaders, GIO modules, GSettings schemas.
# A zero exit here is not "the bundle is complete", the same way an internal-LOOKING
# @rpath reference is not an internal one. The resource assertions are what cover that.
if ! grep -qF 'scribobulate: startup-probe ok' <<< "$out"; then
    echo "   FAIL — $name: no dyld error, but the program never spoke either." >&2
    echo "          Silence is not a pass; it never reached the probe at its start." >&2
    printf '   output: %s\n' "${out:-<empty>}" | head -3 >&2
    exit 1
fi
echo "   PASS — $name: dyld resolved the whole graph and main() was reached"
done

echo ":: Condition 3 — no program needs a newer macOS than the bundle promises"
promised="$(promised_macos "$APP")" || { echo "   FAIL — which macOS the bundle promises is unknown" >&2; exit 1; }
newer="$(newer_than "$promised" "$objs")" \
    || { echo "   FAIL — could not read which macOS a program needs" >&2; exit 1; }
if [ -n "$newer" ]; then
    count="$(grep -c . <<< "$newer")"
    if [ -z "$FOR_THIS_MAC" ]; then
        printf '%s\n' "$newer" >&2
        echo "   FAIL — $count of $checked Mach-O files need a newer macOS than Info.plist promises, $promised" >&2
        echo "          Homebrew's packages are for the macOS they were installed on: build on macOS ${promised%%.*}." >&2
        exit 1
    fi
    this="$(sw_vers -productVersion)" && version_at_least "$this" 0 \
        || { echo "   FAIL — could not read this Mac's own macOS version" >&2; exit 1; }
    beyond="$(newer_than "$this" "$objs")" || { echo "   FAIL — could not read which macOS a program needs" >&2; exit 1; }
    if [ -n "$beyond" ]; then
        printf '%s\n' "$beyond" >&2
        echo "   FAIL — they need a newer macOS than this Mac's, $this" >&2
        exit 1
    fi
    echo "   PASS for this Mac alone (macOS $this)"
    echo "   NOTE: $count of $checked Mach-O files need a newer macOS than Info.plist promises, $promised."
    echo "   Do not hand this bundle to anybody; dmg.sh refuses to make an image of it."
else
    echo "   PASS — $checked Mach-O files, none needs more than macOS $promised"
fi

echo ":: self-contained"
