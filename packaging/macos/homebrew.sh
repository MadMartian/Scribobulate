# Where this packaging finds things in Homebrew. Sourced, not run, by bundle.sh and
# stage-licenses.sh, so the loader directory and the file-to-formula mapping are written
# once. BUILD-TIME ONLY: a check that runs on a finished installer must not source this,
# because the checking Mac's Homebrew is not the building Mac's (attribution.sh).

# The gdk-pixbuf module ABI directory, which names the loaders directory.
PIXBUF_VER="2.10.0"
PIXBUF_LOADERS="/opt/homebrew/lib/gdk-pixbuf-2.0/$PIXBUF_VER/loaders"

# The formula a staged binary named $1 came from, via the Cellar path its Homebrew
# original resolves to. Loaders live in their own directory, so both roots are tried.
# Fails when nothing maps.
formula_of() {
    local name="$1" cand real
    for cand in "/opt/homebrew/lib/$name" "$PIXBUF_LOADERS/$name"; do
        [ -e "$cand" ] || continue
        real="$(/usr/bin/readlink -f "$cand" 2>/dev/null)" || continue
        case "$real" in
            */Cellar/*) real="${real#*/Cellar/}"; printf '%s\n' "${real%%/*}"; return 0 ;;
        esac
    done
    return 1
}

# The formula the bundled icon at $1, relative to share/icons, came from. No Mach-O names
# an icon, so formula_of never sees one. `hicolor` is shared: several formulae install into
# it. Fails when nothing maps.
icon_formula_of() {
    local real
    real="$(/usr/bin/readlink -f "/opt/homebrew/share/icons/$1" 2>/dev/null)" || return 1
    case "$real" in
        */Cellar/*) real="${real#*/Cellar/}"; printf '%s\n' "${real%%/*}" ;;
        *) return 1 ;;
    esac
}
