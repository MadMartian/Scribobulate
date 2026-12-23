# The record of which Homebrew formula every redistributed file in the bundle came from.
# Sourced, not run, by stage-licenses.sh, which writes it, and verify-licenses.sh, which
# checks it. Needs rpath.sh sourced first.
#
# WHY A RECORD. Only the building Mac's Homebrew knows where a staged file came from. The
# check also runs by hand on finished installers, on Macs whose Homebrew holds other
# versions or none, and asking THAT Homebrew refused a good installer: an icon newer than
# the local package belonged to nobody. So the answer is written down while it is known,
# and this file, which the check uses, never names Homebrew's directories.
#
# FORMAT. Tab-separated: the header `file<TAB>formula`, then one line per file, its path
# relative to Contents/. It sits in Resources/licenses/, beside the manifest it supports,
# and is written before the bundle is signed, so the signature seals it: a record edited
# after the build fails `codesign --verify`.

ATTRIBUTION_RECORD="Contents/Resources/licenses/FORMULAE.tsv"
ATTRIBUTION_HEADER="$(printf 'file\tformula')"

# Every file in bundle $1 that must be attributed, one per line, relative to Contents/:
# the Mach-O files in Frameworks/, and the icons, which are artwork under their own
# licences. icon-theme.cache is an index generated on the build machine, not anyone's
# artwork. Fails when either listing does; a bundle with no icons lists none.
attributable_files() {
    local contents="$1/Contents" objs icons="" list f
    objs="$(bundle_machos "$contents/Frameworks")" || return 2
    if [ -d "$contents/Resources/share/icons" ]; then
        icons="$(find "$contents/Resources/share/icons" -type f ! -name icon-theme.cache)" \
            || { echo "attribution.sh: find failed under $contents/Resources/share/icons" >&2; return 2; }
    fi
    list="$objs"$'\n'"$icons"
    while IFS= read -r f; do
        [ -z "$f" ] || printf '%s\n' "${f#"$contents"/}"
    done <<< "$list"
}

# Compares record $1 with the files listed on stdin (attributable_files). Prints one line
# per finding: `formula<TAB><name>` for each formula something shipped came from, and
# `problem<TAB><text>` for each way the record is not an account of exactly those files.
# Always read both: a formula line does not mean the record is sound.
read_attribution() {
    local record="$1"
    # awk reads an argument shaped `name=value` as an assignment; one with a slash first is
    # always a file.
    case "$record" in /*) ;; *) record="./$record" ;; esac
    LC_ALL=C awk -F '\t' -v header="$ATTRIBUTION_HEADER" '
        function problem(text) { print "problem\t" text }
        side == "record" && FNR == 1 {
            if ($0 != header) problem("MALFORMED    the record does not start with its header")
            next
        }
        side == "record" {
            if (NF != 2 || $1 == "" || $2 !~ /^[a-z0-9][a-z0-9@+._-]*$/) {
                problem("MALFORMED    record line " FNR " is not a file and a formula")
            } else if ($1 in formula) {
                problem("MALFORMED    " $1 " is recorded twice")
            } else {
                formula[$1] = $2
            }
            next
        }
        $0 == "" { next }
        {
            shipped[$0] = 1
            if (!($0 in formula)) problem("UNRECORDED   " $0 " has no formula in the record")
            else if (!(formula[$0] in seen)) { seen[formula[$0]] = 1; print "formula\t" formula[$0] }
        }
        END {
            for (f in formula) if (!(f in shipped)) problem("NOT SHIPPED  " f " is recorded but is not in the bundle")
        }
    ' side=record "$record" side=bundle -
}
