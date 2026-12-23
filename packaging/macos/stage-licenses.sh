#!/usr/bin/env bash
#
# Stage a licence text for every Homebrew formula the bundle redistributes, and write the
# manifest that records what was staged and what is NOT being claimed. (TDD 26.6)
#
# WHY THIS EXISTS: the .app now carries a GTK runtime it did not build. Redistributing an
# LGPL-family runtime without its notices is a licence breach, and the About dialog
# already tells the user the full notices are in the distribution — so the staging is what
# makes that sentence true rather than a decoration on top of it.
#
# THE ROW SET IS DERIVED, THE DETERMINATION IS NOT. Every staged Mach-O, and every bundled
# icon, is mapped back to its formula through the Cellar, so the set cannot drift from what is shipped and nobody
# maintains a list by hand. The mapping is written into the bundle too (attribution.sh), so
# a finished installer can be checked on a Mac without this one's Cellar. What is NOT derivable is which licence covers which binary,
# and the SBOM data says so itself: a third of these formulae declare expressions like
# `LGPL-2.1-only OR MPL-1.1` or `GPL-3.0-or-later AND LGPL-2.1-or-later`. An OR needs an
# ELECTION, which is a decision we make rather than a fact to read; an AND does not say
# which part covers the artefact we staged. The GPL/LGPL pair is the sharp case — it is
# gettext, where the GPL covers the tools and the LGPL covers the libintl we actually
# ship, so a derived row would carry GPL-3.0 with perfect provenance and be WRONG ABOUT
# THE PRODUCT. The manifest therefore records the declared expression verbatim and marks
# the determination NOT-GATE-ENFORCED. Do not "finish" this by deriving it.
#
# WHAT IS STAGED: every regular file at the formula's prefix root, minus a denylist of
# history files. That is deliberately over-inclusive and has NO heuristic for picking the
# licence, because a filename heuristic on the INCLUDE side fails dangerous — it drops a
# licence silently — while one on the EXCLUDE side fails safe, over-shipping a NEWS file.
# Four filename-pattern misses in one session are the evidence for that asymmetry.
#
# Usage: packaging/macos/stage-licenses.sh <path-to-.app>
set -euo pipefail

APP="${1:?usage: stage-licenses.sh <path-to-.app> | --self-test}"

# The fail-closed arms, run against throwaway bundles by invoking this script on them: a
# Frameworks/ holding no Mach-O, a `file` that crashes, and a library or an icon no formula
# maps to must each refuse to stage. ANTI-VACUITY first: a bundle holding one Homebrew
# dylib and one Homebrew icon stages, and records the formula of both.
if [ "$APP" = "--self-test" ]; then
    # shellcheck source=rpath.sh
    . "$(dirname "${BASH_SOURCE[0]}")/rpath.sh"
    # shellcheck source=attribution.sh
    . "$(dirname "${BASH_SOURCE[0]}")/attribution.sh"
    tmp="$(mktemp -d)"; failures=0
    mkb() {  # $1 = case; a bundle with libglib in Frameworks/ and one icon
        mkdir -p "$tmp/$1/Contents/Frameworks" "$tmp/$1/Contents/Resources/share/icons/hicolor"
        cp /opt/homebrew/lib/libglib-2.0.0.dylib "$tmp/$1/Contents/Frameworks/"
        cp /opt/homebrew/share/icons/hicolor/index.theme "$tmp/$1/Contents/Resources/share/icons/hicolor/"
    }
    stages() {  # $1 = case, $2 = expected (ok|fail), $3 = stub dir (optional)
        rc=0; ( [ -z "${3:-}" ] || PATH="$3:$PATH"; bash "${BASH_SOURCE[0]}" "$tmp/$1" >/dev/null 2>&1 ) || rc=$?
        if { [ "$2" = ok ] && [ "$rc" -eq 0 ]; } || { [ "$2" = fail ] && [ "$rc" -ne 0 ]; }; then
            echo "   ok    $1"
        else
            echo "   FAILED $1 (expected $2, got $rc)"; failures=$((failures + 1))
        fi
    }
    records() {  # $1 = case, $2 = file, $3 = formula
        if grep -qx "$2"$'\t'"$3" "$tmp/$1/$ATTRIBUTION_RECORD"; then
            echo "   ok    $1 records $3"
        else
            echo "   FAILED $1 (no record that $2 is from $3)"; failures=$((failures + 1))
        fi
    }
    mkb agreeing;  stages agreeing ok
    records agreeing Frameworks/libglib-2.0.0.dylib glib
    records agreeing Resources/share/icons/hicolor/index.theme hicolor-icon-theme
    mkb unmappable-library
    cp /opt/homebrew/lib/libglib-2.0.0.dylib "$tmp/unmappable-library/Contents/Frameworks/libzzz-nobody.dylib"
    stages unmappable-library fail
    mkb unmappable-icon
    printf 'x\n' > "$tmp/unmappable-icon/Contents/Resources/share/icons/hicolor/zzz-nobody.svg"
    stages unmappable-icon fail
    mkb no-machos; rm -f "$tmp/no-machos/Contents/Frameworks/"*.dylib
    printf 'text\n' > "$tmp/no-machos/Contents/Frameworks/readme"
    stages no-machos fail
    stub_tool "$tmp/file-crashes" file 'exit 1'
    mkb file-unreadable; stages file-unreadable fail "$tmp/file-crashes"
    rm -rf "$tmp"
    [ "$failures" -eq 0 ] || { echo ":: self-test FAILED ($failures)"; exit 1; }
    echo ":: self-test passed"; exit 0
fi

[ -d "$APP/Contents/Frameworks" ] || { echo "error: no Frameworks in $APP" >&2; exit 1; }

DEST="$APP/Contents/Resources/licenses"
MANIFEST="$APP/Contents/Resources/licenses/MANIFEST.tsv"
rm -rf "$DEST"
mkdir -p "$DEST"

# Pure history, and nothing a licence obligation is ever discharged by. AUTHORS and README
# are deliberately NOT here: copyright notices live in them often enough that dropping one
# could lose an attribution the licence requires.
is_history() {
    case "$(printf '%s' "$1" | tr '[:upper:]' '[:lower:]')" in
        changelog*|news|changes|todo|install_receipt.json|sbom.spdx.json) return 0 ;;
        *) return 1 ;;
    esac
}

# The text of a licence we were offered and did not elect. Shipping it beside the elected
# one would read as redistributing under either (packaging/windows/licenses/PROVENANCE.md
# rules the same for cairo). $1 = formula, $2 = file name.
is_declined() {
    case "$1/$2" in
        cairo/COPYING-MPL-1.1) return 0 ;;
        *) return 1 ;;
    esac
}

# Mach-O detection that fails closed, the bundle's attribution record, and the
# file-to-formula mapping, each written once.
# shellcheck source=rpath.sh
. "$(dirname "${BASH_SOURCE[0]}")/rpath.sh"
# shellcheck source=attribution.sh
. "$(dirname "${BASH_SOURCE[0]}")/attribution.sh"
# shellcheck source=homebrew.sh
. "$(dirname "${BASH_SOURCE[0]}")/homebrew.sh"

printf 'formula\tspdx_declared\tdetermination\tstaged_files\n' > "$MANIFEST"

# A LICENCE ELECTION is the one thing this script adds beyond upstream's own files, and
# it is a DECISION RECORDED AS DATA, not a derivation (the header's rule stands): where
# the declared expression leaves the distributor a choice, or leaves only a copyleft
# licence whose "or later" clause is what makes the bundle coherent, the choice and its
# reasons are written beside the texts it elects from, as ELECTION.txt, listed in the
# manifest's staged files like any other. GPL-family terms also require an offer of
# Corresponding Source for the library as built, so the election carries the URLs.
# $1 = formula, $2 = the version the Cellar holds. Returns 1 for a formula with no
# election, which is every formula but the ones named here.
election_for() {
    case "$1" in
        lzo) printf '%s\n' \
            "Elected licence: GPL-3.0-or-later" \
            "Licence text: COPYING.GPLv3, in this folder. The COPYING beside it is the GPL-2.0 text upstream ships, whose 'or any later version' is what permits this election." \
            "Declared by upstream: GPL-2.0-or-later (no LGPL or permissive alternative)" \
            "Why: Scribobulate is Apache-2.0, which is compatible with GPL-3.0 and not with GPL-2.0. liblzo2 is loaded at every launch through Homebrew's libgtk-4 -> libcairo-script-interpreter -> liblzo2; nothing in Scribobulate calls it." \
            "Corresponding Source for lzo $2: https://www.oberhumer.com/opensource/lzo/download/lzo-$2.tar.gz (project page https://www.oberhumer.com/opensource/lzo/), built by Homebrew's formula https://github.com/Homebrew/homebrew-core/blob/HEAD/Formula/l/lzo.rb" ;;
        gettext) printf '%s\n' \
            "Elected licence: LGPL-2.1-or-later, for libintl" \
            "Licence text: COPYING.LIB, in this folder" \
            "Declared by upstream: GPL-3.0-or-later AND LGPL-2.1-or-later" \
            "Why: the bundle ships only gettext's runtime library, libintl, which upstream licenses under LGPL-2.1-or-later. The GPL-3.0 COPYING beside this file covers gettext's tools, none of which is shipped." \
            "Corresponding Source for gettext $2: https://ftp.gnu.org/pub/gnu/gettext/ (project page https://www.gnu.org/software/gettext/), built by Homebrew's formula https://github.com/Homebrew/homebrew-core/blob/HEAD/Formula/g/gettext.rb" ;;
        cairo) printf '%s\n' \
            "Elected licence: LGPL-2.1-only" \
            "Licence text: COPYING-LGPL-2.1, in this folder" \
            "Declared by upstream: a choice of LGPL-2.1 or MPL-1.1 (COPYING, beside this file)." \
            "Why: the other copyleft libraries in this bundle are taken under the GNU licences, so this adds no second set of terms; the Windows bundle elects the same." \
            "Corresponding Source for cairo $2: https://cairographics.org/releases/cairo-$2.tar.xz (project page https://cairographics.org/), built by Homebrew's formula https://github.com/Homebrew/homebrew-core/blob/HEAD/Formula/c/cairo.rb" ;;
        freetype) printf '%s\n' \
            "Elected licence: FTL (the FreeType License)" \
            "Licence text: FTL.TXT, in this folder" \
            "Declared by upstream: a choice of FTL or GPL-2.0-or-later (LICENSE.TXT, beside this file)" \
            "Why: the FTL is the permissive one of the two, and the one the Windows bundle elects. The credit it asks for is in THIRD-PARTY-LICENSES.md." ;;
        adwaita-icon-theme) printf '%s\n' \
            "Elected licence: LicenseRef-CC-BY-SA-3.0-US (Creative Commons Attribution-ShareAlike 3.0 United States)" \
            "Licence text: CC-BY-SA-3.0-US.html, in this folder" \
            "Declared by upstream: a choice of LGPL-3.0 or Creative Commons Attribution-Share Alike 3.0 United States (COPYING, beside this file)" \
            "Which version: the notice names the United States version, while the address it gives, http://creativecommons.org/licenses/by-sa/3.0/, leads to the Unported one. The version it names is the one taken here." \
            "Why: it is the licence written for artwork, and the one the Windows bundle elects. The icons are shipped unmodified." \
            "Credit: Adwaita icon theme $2, by the GNOME Project, https://www.gnome.org (source https://gitlab.gnome.org/GNOME/adwaita-icon-theme)" ;;
        *) return 1 ;;
    esac
}

# Artwork a formula ships under a licence of its own, which the texts at its prefix root do
# not mention: GtkSourceView's completion icons are CC-BY-SA-3.0 while its COPYING is the
# code's LGPL-2.1, and upstream installs no notice for them
# (packaging/windows/licenses/gtksourceview-icons/CREDITS.txt). Written as ARTWORK.txt.
# $1 and $2 as election_for.
artwork_for() {
    case "$1" in
        gtksourceview5) printf '%s\n' \
            "Artwork licence: CC-BY-SA-3.0, for the completion icons (lang-*-symbolic.svg and completion-*-symbolic.svg)" \
            "Licence text: CC-BY-SA-3.0.txt, in this folder" \
            "Credit: GtkSourceView $2 completion icons, by Christian Hergert (source https://gitlab.gnome.org/GNOME/gtksourceview)" \
            "The icons are shipped unmodified." ;;
        *) return 1 ;;
    esac
}

# The licence text an election or artwork notice names, where upstream's prefix does not carry it: gettext's
# holds only the GPL-3.0 of its tools, lzo's only the GPL-2.0, and freetype's only a
# LICENSE.TXT that points at a docs/FTL.TXT Homebrew does not install. The gettext,
# freetype and artwork texts are the ones the Windows bundle vendors for the same components
# (packaging/windows/licenses/PROVENANCE.md). licenses/COPYING.GPLv3 is
# https://www.gnu.org/licenses/gpl-3.0.txt, unmodified.
# $1 = formula. Prints a repo path; returns 1 for a formula that needs none.
elected_text_for() {
    case "$1" in
        gettext) printf '%s\n' "$(dirname "${BASH_SOURCE[0]}")/../windows/licenses/gettext/COPYING.LIB" ;;
        freetype) printf '%s\n' "$(dirname "${BASH_SOURCE[0]}")/../windows/licenses/freetype/FTL.TXT" ;;
        lzo) printf '%s\n' "$(dirname "${BASH_SOURCE[0]}")/licenses/COPYING.GPLv3" ;;
        adwaita-icon-theme) printf '%s\n' "$(dirname "${BASH_SOURCE[0]}")/../windows/licenses/adwaita-icon-theme/CC-BY-SA-3.0-US.html" ;;
        gtksourceview5) printf '%s\n' "$(dirname "${BASH_SOURCE[0]}")/../windows/licenses/gtksourceview-icons/CC-BY-SA-3.0.txt" ;;
        *) return 1 ;;
    esac
}

declare -a SEEN=()
count=0
# Listed through attribution.sh, which fails closed, never `< <(find …)`, which loses the
# exit status of whatever produced the list.
files="$(attributable_files "$APP")" \
    || { echo "error: could not list the libraries and icons in $APP" >&2; exit 1; }
formulae=""
RECORD="$APP/$ATTRIBUTION_RECORD"
printf '%s\n' "$ATTRIBUTION_HEADER" > "$RECORD"
while IFS= read -r file; do
    [ -n "$file" ] || continue
    formula=""
    case "$file" in
        Resources/share/icons/*) formula="$(icon_formula_of "${file#Resources/share/icons/}")" || formula="" ;;
        *) formula="$(formula_of "$(basename "$file")")" || formula="" ;;
    esac
    if [ -z "$formula" ]; then
        echo "error: no Homebrew formula maps to staged file '$file'." >&2
        echo "       Every redistributed file must be attributable; refusing to" >&2
        echo "       produce a manifest that silently omits one." >&2
        exit 1
    fi
    printf '%s\t%s\n' "$file" "$formula" >> "$RECORD"
    formulae="$formulae$formula"$'\n'
done <<< "$files"

while IFS= read -r formula; do
    [ -n "$formula" ] || continue
    case " ${SEEN[*]-} " in *" $formula "*) continue ;; esac
    SEEN+=("$formula")

    root="/opt/homebrew/opt/$formula"
    mkdir -p "$DEST/$formula"
    staged=""
    for entry in "$root"/*; do
        [ -f "$entry" ] || continue
        base="$(basename "$entry")"
        is_history "$base" && continue
        is_declined "$formula" "$base" && continue
        [ "$(stat -f%z "$entry")" -le 1000000 ] || continue
        cp "$entry" "$DEST/$formula/$base"
        staged="${staged:+$staged,}$base"
    done
    [ -n "$staged" ] || { echo "error: $formula staged no files from $root" >&2; exit 1; }

    # The Cellar directory the opt symlink resolves to is named by the version.
    version="$(basename "$(cd "$root" && pwd -P)")"
    if election="$(election_for "$formula" "$version")"; then
        printf '%s\n' "$election" > "$DEST/$formula/ELECTION.txt"
        staged="$staged,ELECTION.txt"
    fi
    if artwork="$(artwork_for "$formula" "$version")"; then
        printf '%s\n' "$artwork" > "$DEST/$formula/ARTWORK.txt"
        staged="$staged,ARTWORK.txt"
    fi
    if text="$(elected_text_for "$formula")"; then
        [ -f "$text" ] || { echo "error: $formula's elected licence text $text is missing" >&2; exit 1; }
        cp "$text" "$DEST/$formula/$(basename "$text")"
        staged="$staged,$(basename "$text")"
    fi

    # The declared expression, verbatim from Homebrew's own SBOM. Recorded as evidence of
    # what upstream says, never as our determination of what covers the binary.
    spdx="$(/usr/bin/python3 -c '
import json,sys
try:
    d=json.load(open(sys.argv[1]))
except Exception:
    print("NO-SBOM"); raise SystemExit
for p in d.get("packages",[]):
    if p.get("name")==sys.argv[2]:
        print(p.get("licenseConcluded") or p.get("licenseDeclared") or "NOASSERTION"); raise SystemExit
print("NOT-IN-SBOM")' "$root/sbom.spdx.json" "$formula" 2>/dev/null || echo "NO-SBOM")"

    printf '%s\t%s\tNOT-GATE-ENFORCED\t%s\n' "$formula" "$spdx" "$staged" >> "$MANIFEST"
    count=$((count + 1))
done <<< "$formulae"

echo "   staged licence texts for $count formulae"
