#!/usr/bin/env bash
#
# User-local installer for Scribobulate (no root required).
#
# THE THIRD LINUX INSTALL ROUTE, and the one that needs a toolchain. build-deb.sh and
# build-rpm.sh beside it produce transferable artefacts for someone with no Rust and no
# GTK development packages; this one builds from source straight into ~/.local, so it
# needs cargo and the -dev libraries and cannot be handed to anyone. That is the whole
# difference, and it is why it lives here rather than being folded into them: same
# destination shape, same payload, different audience.
#
#   binary   -> ~/.local/bin/scribobulate
#   desktop  -> ~/.local/share/applications/scribobulate.desktop
#   icon     -> ~/.local/share/icons/hicolor/scalable/apps/<app-id>.svg
#   themes   -> ~/.local/share/scribobulate/themes.toml
#   man pages -> ~/.local/share/man/man{1,5}/scribobulate.{1,5}.gz
#   notices  -> ~/.local/share/doc/scribobulate/THIRD-PARTY-LICENSES.md
#
# WHAT GOES WHERE IS NOT DECIDED HERE. payload.sh owns the layout and all three routes
# read it, because XDG's user tree is shaped like /usr — so this is one payload with a
# different anchor, not a second one. Add a file there, and the packages and this script
# gain it together. Written twice, they drift, and a drifted layout is invisible: each
# route installs cleanly on its own and nothing compares them.
#
# Then registers Scribobulate as the default handler for Markdown files so a
# double-click in Dolphin (or any file manager) opens it here.
#
# Usage:
#   packaging/linux/install.sh          # build, then install into ~/.local
#   packaging/linux/install.sh --no-build   # install an existing release binary
#   packaging/linux/install.sh --instance NAME [--state-home DIR] [--config-home DIR]
#       # add a launcher for the named instance NAME to an existing install (TDD 8.17);
#       # builds nothing. See instance.sh.
#
# REACHED BY `./install.sh` AT THE REPO ROOT, which is a router that dispatches on
# `uname -s`; running this file directly is equivalent. The root script holds no install
# logic of its own, so the three platforms cannot answer an install question differently
# by accident — each one's answer lives in its own packaging/<os>/ directory.
set -euo pipefail

# The router already dispatched on the platform, but this script is directly runnable and
# a direct run must not be the lenient path. `install -D`, `xdg-mime` and the desktop
# database are all Linux here: on macOS the first of them fails with a message naming a
# path rather than the platform, minutes into a release build.
[ "$(uname -s)" = "Linux" ] || { echo "error: Linux only (see packaging/macos/install.sh)" >&2; exit 1; }

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo"
# shellcheck source=packaging/linux/payload.sh
. "$repo/packaging/linux/payload.sh"

VERSION="$(read_version)"
[ -n "$VERSION" ] || { echo "install: could not read version from Cargo.toml" >&2; exit 1; }

# XDG_BIN_HOME is not a real XDG variable — there is no such key in the basedir spec,
# which stops at DATA/CONFIG/STATE/CACHE. It is honoured anyway because it is a common
# convention and someone who sets it means it; ~/.local/bin is the default either way.
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN_PATH="$BIN_DIR/$PKG"
APP_DIR="$DATA_DIR/applications"
DESKTOP_PATH="$APP_DIR/$PKG.desktop"

# --- A named instance's launcher, and nothing else ------------------------------------
if [ "${1:-}" = "--instance" ]; then
    # shellcheck source=packaging/linux/instance.sh
    . "$repo/packaging/linux/instance.sh"
    name="${2:-}"
    shift 2 || { echo "install: --instance needs a name" >&2; exit 1; }
    state_home=""
    config_home=""
    while [ $# -gt 0 ]; do
        case "$1" in
            --state-home)  state_home="${2:?--state-home needs a directory}"; shift 2 ;;
            --config-home) config_home="${2:?--config-home needs a directory}"; shift 2 ;;
            *) echo "install: unknown option with --instance: $1" >&2; exit 1 ;;
        esac
    done
    [ -x "$BIN_PATH" ] || {
        echo "install: $BIN_PATH is not installed; run install.sh without --instance first" >&2
        exit 1
    }
    # The installed binary owns the name rules; it prints why it refuses one.
    "$BIN_PATH" --instance "$name" --version >/dev/null || exit 1
    [ -z "$state_home" ] || instance_check_dir "--state-home" "$state_home" || exit 1
    [ -z "$config_home" ] || instance_check_dir "--config-home" "$config_home" || exit 1

    launcher="$(write_instance_launcher "$name" "$BIN_PATH" "$state_home" "$config_home")"
    if command -v desktop-file-validate >/dev/null 2>&1; then
        desktop-file-validate "$launcher" && echo "   desktop entry valid"
    fi
    refresh_launcher_index
    echo
    echo "Added a launcher for the Scribobulate instance \"$name\"."
    echo "  launcher : $launcher"
    echo "  remove   : packaging/linux/uninstall.sh --instance \"$name\""
    exit 0
fi

BIN="target/release/$PKG"
if [ "${1:-}" = "--no-build" ]; then
    require_fresh_binary "$BIN"
else
    echo ":: Building release binary"
    cargo build --release
fi

# The two anchors have to agree, and they only do by default. payload.sh writes
# <root>/bin and <root>/share/…, so it can honour a redirected XDG_DATA_HOME or a
# redirected XDG_BIN_HOME, but not both at once when they disagree about their parent.
# Refuse rather than install half the payload somewhere the user did not ask for.
root="${DATA_DIR%/share}"
if [ "$BIN_DIR" != "$root/bin" ] || [ "$DATA_DIR" != "$root/share" ]; then
    echo "install: XDG_BIN_HOME ($BIN_DIR) and XDG_DATA_HOME ($DATA_DIR) do not share a" >&2
    echo "         parent, so one payload cannot satisfy both. Unset one, or set them to" >&2
    echo "         <prefix>/bin and <prefix>/share." >&2
    exit 1
fi

echo ":: Installing files"
# Empty prefix: root IS the anchor, so paths land at ~/.local/bin and ~/.local/share/…
# rather than ~/.local/usr/…. The absolute Exec path is the other user-local difference
# — ~/.local/bin is frequently absent from the launcher's PATH where /usr/bin never is.
stage_payload "$root" "$BIN" "$VERSION" "" "$BIN_PATH"

if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$DESKTOP_PATH" && echo "   desktop entry valid"
fi

echo ":: Refreshing desktop & icon caches"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" || true
command -v gtk-update-icon-cache  >/dev/null 2>&1 && \
    gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" 2>/dev/null || true

echo ":: Registering as default handler for Markdown"
# text/markdown covers *.md / *.markdown via shared-mime-info; x-markdown is the
# legacy alias some setups still emit.
for mime in text/markdown text/x-markdown; do
    xdg-mime default "$PKG.desktop" "$mime" || true
done

echo
echo "Installed Scribobulate $VERSION."
echo "  binary  : $BIN_PATH (and $MANAGER_BIN beside it)"
echo "  desktop : $DESKTOP_PATH"
echo "  notices : $DATA_DIR/doc/$PKG/THIRD-PARTY-LICENSES.md"
echo "  default : $(xdg-mime query default text/markdown 2>/dev/null || echo '?') for text/markdown"
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "  NOTE: $BIN_DIR is not on your PATH; the launcher still works (absolute Exec)," \
            "but the '$PKG' command in a terminal will not until you add it." ;;
esac

# --- What else on PATH answers to `scribobulate` ----------------------------------
#
# WARNS, NEVER REFUSES, and that is a deliberate divergence from the macOS script's
# equivalent check (packaging/macos/install.sh, "Gate 2"), which exits non-zero. The
# asymmetry is in the platforms, not in the rigour: on macOS a second copy is always a
# mistake, because both bundles register the same CFBundleIdentifier and the Dock and
# the terminal can then launch different ones. On Linux a distro package in /usr/bin
# alongside a user-local build in ~/.local/bin is an ORDINARY, SUPPORTED arrangement --
# build-deb.sh and build-rpm.sh beside this script exist to produce exactly that package.
# Refusing would reject a configuration this project ships the tooling to create.
#
# AT THE END, not before the build, for the same reason: a warning that cannot stop
# anything gains nothing by arriving early, and one printed ahead of `cargo build
# --release` is scrolled away by the build it precedes. The macOS gate runs first
# precisely because it CAN stop the build and save the minutes.
#
# WHAT RUNS IS THE FIRST *EXECUTABLE* HIT, NOT THE FIRST HIT, and the distinction is the
# whole reason this exists. A dangling symlink is not executable, so the shell SKIPS it
# and keeps walking PATH rather than failing -- it is invisible to an existence test
# while still being what makes resolution land somewhere unexpected. That exact shape,
# a dangling link ahead of a stale real binary, silently ran a four-month-old build on
# the macOS seat's machine. So the check tests `-x` to decide the winner, and reports
# dangling entries separately rather than counting them as contenders.
hits=""
runs=""
dangling=""
while IFS= read -r hit; do
    case "$hits" in *"$hit"$'\n'*) continue ;; esac
    hits="$hits$hit"$'\n'
    if [ -x "$hit" ] && [ ! -d "$hit" ]; then
        [ -n "$runs" ] || runs="$hit"
    elif [ -L "$hit" ] && [ ! -e "$hit" ]; then
        dangling="$dangling$hit"$'\n'
    fi
done < <(
    IFS=:
    for dir in $PATH; do
        [ -n "$dir" ] || dir="."
        if [ -e "$dir/$PKG" ] || [ -L "$dir/$PKG" ]; then
            printf '%s\n' "$dir/$PKG"
        fi
    done
)

others="$(printf '%s' "$hits" | grep -vxF -- "$BIN_PATH" || true)"
if [ -n "$others" ] || [ -n "$dangling" ]; then
    echo
    if [ -n "$runs" ] && [ "$runs" != "$BIN_PATH" ]; then
        echo "  WARNING: typing '$PKG' does not run what was just installed."
        echo "      runs      : $runs"
        echo "      installed : $BIN_PATH"
        echo "  Nothing here removes the other copy -- a system package alongside this"
        echo "  user-local build is a normal setup. But until $BIN_DIR comes earlier in"
        echo "  PATH, the terminal command is the other one. The launcher is unaffected;"
        echo "  its Exec is an absolute path."
    elif [ -n "$others" ]; then
        echo "  NOTE: another '$PKG' is on PATH, after $BIN_DIR:"
        # `%s\n`, not `%s`: $others comes from a command substitution, which strips the
        # trailing newline, and `read` returns false on a final unterminated line -- the
        # loop body would never run and the heading would list nothing. The other lists
        # here are built with an explicit trailing $'\n' and do not need it.
        printf '%s\n' "$others" | while IFS= read -r p; do
            [ -n "$p" ] && echo "      $p"
        done
        echo "  The one just installed wins today because it comes first, which is PATH"
        echo "  order rather than a decision. Two copies drift silently: whichever you"
        echo "  stop updating goes on working."
    fi
    if [ -n "$dangling" ]; then
        echo "  DANGLING symlink(s) named '$PKG' on PATH:"
        printf '%s' "$dangling" | while IFS= read -r p; do
            [ -n "$p" ] && echo "      $p -> $(readlink "$p" 2>/dev/null)"
        done
        echo "  The shell skips these silently rather than failing, so they do not stop"
        echo "  anything -- they just move resolution further down PATH. Remove them."
    fi
fi

echo
echo "Double-click a .md file in Dolphin to open it in Scribobulate."
echo "(If Dolphin still shows the old app, log out/in or restart it to reload the MIME cache.)"
