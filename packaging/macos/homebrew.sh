# Where this packaging finds things in Homebrew. Sourced, not run, by bundle.sh,
# stage-licenses.sh and verify-licenses.sh, so the loader directory and the
# file-to-formula mapping are written once.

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

# Every formula whose files are in the icon themes bundled in $1/Contents/Resources/share/icons,
# one per line. Icons are artwork under their own licences, and no Mach-O names them, so
# formula_of never sees them. `hicolor` is shared: three formulae install into it.
# icon-theme.cache is an index generated on the build machine, not anyone's artwork.
# A bundle with no icons prints nothing; an icon that maps to no formula fails.
icon_formulae() {
    local icons="$1/Contents/Resources/share/icons" list f real out=""
    [ -d "$icons" ] || return 0
    list="$(find "$icons" -type f ! -name icon-theme.cache)" \
        || { echo "homebrew.sh: find failed under $icons" >&2; return 2; }
    [ -n "$list" ] || return 0
    while IFS= read -r f; do
        real="$(/usr/bin/readlink -f "/opt/homebrew/share/icons/${f#"$icons"/}" 2>/dev/null)" || real=""
        case "$real" in
            */Cellar/*) real="${real#*/Cellar/}"; out="$out${real%%/*}"$'\n' ;;
            *) echo "homebrew.sh: no formula maps to bundled icon ${f#"$icons"/}" >&2; return 2 ;;
        esac
    done <<< "$list"
    printf '%s' "$out" | sort -u
}
