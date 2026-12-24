#!/usr/bin/env bash
#
# Build an .rpm an ordinary user can install with no Rust toolchain and no GTK
# development packages. Companion to build-deb.sh; the payload is defined once in
# payload.sh and shared, so the two packages cannot drift in what they install.
#
# BUILT FROM A PRE-STAGED BUILDROOT, not from a %build section. The spec below has no
# %prep or %build: the binary is already compiled by the pipeline's step 3, and having
# rpmbuild compile it again would mean the packaged artefact is not the one the gates
# ran against. `%install` is a copy of the staged tree, nothing more.
#
# DEPENDENCY NAMES ARE RPM-WORLD NAMES. `gtk4` and `gtksourceview5` are what Fedora and
# openSUSE call these; the deb's `libgtk-4-1`/`libgtksourceview-5-0` are Debian names
# for the same libraries. This is the one place the two packages legitimately differ in
# substance rather than in format, which is why it is not in payload.sh.
#
# CROSS-BUILDING CAVEAT, stated because it is easy to over-claim: this can be built on
# Debian/Ubuntu with the `rpm` package installed, and the result is a well-formed rpm.
# That is NOT the same as having been tested on an RPM distribution — no dependency here
# has been resolved against a real Fedora/openSUSE repository, and the package has never
# been installed on one. Treat a successful build as "the artefact is well-formed", not
# as "the artefact installs".
#
# Usage:
#   packaging/linux/build-rpm.sh            # build (expects a release binary)
#   packaging/linux/build-rpm.sh --build    # cargo build --release first
#
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo"
# shellcheck source=packaging/linux/payload.sh
. "$repo/packaging/linux/payload.sh"

command -v rpmbuild >/dev/null 2>&1 || {
    echo "build-rpm: rpmbuild not found. On Debian/Ubuntu: apt install rpm" >&2
    exit 1
}

VERSION="$(read_version)"
[ -n "$VERSION" ] || { echo "build-rpm: could not read version from Cargo.toml" >&2; exit 1; }

BIN="target/release/$PKG"
[ "${1:-}" = "--build" ] && cargo build --release
require_fresh_binary "$BIN"

# rpm's arch names differ from dpkg's; ask uname rather than translating dpkg's answer.
ARCH="$(uname -m)"

top="$PWD/target/rpm"
# Staged OUTSIDE the buildroot on purpose. rpmbuild runs `rm -rf %{buildroot}` as part
# of %install's preamble (%__spec_install_pre), so a tree pre-staged directly into the
# buildroot is deleted before %files ever looks for it — which presents as "File not
# found" for every payload entry while the identical stage_payload call succeeds for the
# deb. So stage here, and let %install copy it in.
payload="$top/payload"
rm -rf "$top"
mkdir -p "$top"/{BUILD,RPMS,SOURCES,SPECS,SRPMS} "$payload"

stage_payload "$payload" "$BIN" "$VERSION"

# The project's own licence text. The .deb states it in its `copyright` file instead,
# which is Debian's form, so this is staged here and not in payload.sh.
install -Dm644 LICENSE "$payload/usr/share/doc/$PKG/LICENSE"

# %files, DERIVED from the staged tree rather than restated beside it.
#
# It used to be a hand-written list, and payload.sh's own header says why that is
# wrong: "build-deb.sh and build-rpm.sh install the same five things ... Written twice,
# the two layouts drift." The payload became shared and the manifest did not — so when
# `stage_payload` gained `data/sprites/`, the list here did not, and rpmbuild's default
# `%_unpackaged_files_terminate_build` turned that into a hard BUILD FAILURE
# ("Installed (but unpackaged) file(s) found"). The `.deb` was unaffected, because
# `dpkg-deb --build` packages the staged tree wholesale — which is exactly the shape
# this derivation gives the rpm. There is now no second enumeration to forget.
#
# Directories are owned only under the package's own `%{_datadir}/$PKG` subtree and doc folder;
# `/usr/bin`, `/usr/share/applications` and the icon and man hierarchies belong to
# other packages and must not be claimed.
#
# THE LICENCE AND THE NOTICE FILE ARE THE ENTRIES THAT ARE NOT PLAIN. `%license`, not `%doc` and not a
# bare path: rpm marks a `%license` file so it survives an `--excludedocs` install, which
# is precisely the case a licence notice must not be dropped by. The syntect grammars
# reach the binary through `two-face` and are statically linked into it, and their terms
# require the notice to travel with the binary. Each path is EXCLUDED from the plain sweep
# and re-emitted with its marker.
filelist="$top/SPECS/$PKG.files"
notice="/usr/share/doc/$PKG/THIRD-PARTY-LICENSES.md"
licence="/usr/share/doc/$PKG/LICENSE"
(
    cd "$payload"
    find . -mindepth 1 \( -type f -o -type l \) ! -path ".$notice" ! -path ".$licence" -printf '"/%P"\n'
    find . -mindepth 1 -type d \( -path "./usr/share/$PKG*" -o -path "./usr/share/doc/$PKG" \) \
        -printf '%%dir "/%P"\n'
) | sort > "$filelist"
for marked in "$notice" "$licence"; do
    [ -f "$payload$marked" ] || { echo "build-rpm: staged payload has no $marked" >&2; exit 1; }
    echo "%license \"$marked\"" >> "$filelist"
done
[ -s "$filelist" ] || { echo "build-rpm: staged payload is empty" >&2; exit 1; }

spec="$top/SPECS/$PKG.spec"
cat > "$spec" <<EOF
Name:           $PKG
Version:        $VERSION
Release:        1
Summary:        Native Markdown viewer and editor that renders on the CPU
# Every licence family the package carries: the project's, the grammars', the statically
# linked crates' and the spelling dictionaries' (HPND-sell-variant). scripts/licences.sh
# (pipeline step 8b) fails when the crate notices carry a family this line does not name.
License:        Apache-2.0 AND MIT AND MIT-0 AND BSD-2-Clause AND BSD-3-Clause AND ISC AND Unicode-3.0 AND CDLA-Permissive-2.0 AND MPL-2.0 AND Zlib AND HPND-sell-variant
BuildArch:      $ARCH

Requires:       gtk4 >= 4.6
Requires:       gtksourceview5
# The SVG loader MODULE, which the toolkit's own chain does not pull: gdk-pixbuf
# arrives with GTK, its SVG loader does not, and without it an SVG is reported as an
# unrecognised format rather than failing loudly.
#
# THE NAME IS THE LOADER'S, NEVER THE LIBRARY'S, and the two are different packages.
# MEASURED on Fedora 41: `librsvg2` carries librsvg-2.so and NOT the loader, which
# ships separately as `rsvg-pixbuf-loader` -- so requiring the library reads correct,
# installs cleanly, and leaves the loader absent, which is the exact failure this line
# exists to prevent. Derived with
# `dnf repoquery --whatprovides '<libdir>/gdk-pixbuf-2.0/2.10.0/loaders/libpixbufloader_svg.so'`;
# re-derive it rather than assume when adding a distribution (openSUSE's is
# gdk-pixbuf-loader-rsvg).
# The app also loads librsvg-2.so.2 itself at run time (src/imagedecode/rsvg.rs);
# rsvg-pixbuf-loader requires librsvg2, which carries it.
Requires:       rsvg-pixbuf-loader

# The binary is built by the pipeline's step 3 and staged into BUILDROOT before
# rpmbuild runs, so there is deliberately no %prep and no %build. Re-compiling here
# would package an artefact the gates never ran against.
%global debug_package %{nil}

%description
Scribobulate renders Markdown into native GTK4 widgets and forces the GSK Cairo
software renderer, so it holds no GL context and no video memory. It offers live
reload, split editing, a document outline, preview reading themes, find and
replace, and CriticMarkup annotation review.

%install
# Copy the tree payload.sh staged. It is staged outside the buildroot because rpmbuild
# clears the buildroot immediately before this section runs.
mkdir -p %{buildroot}
cp -a $payload/. %{buildroot}/

%files -f $filelist

%post
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q %{_datadir}/applications || :
command -v gtk-update-icon-cache   >/dev/null 2>&1 && gtk-update-icon-cache -f -t %{_datadir}/icons/hicolor 2>/dev/null || :
exit 0

%postun
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q %{_datadir}/applications || :
command -v gtk-update-icon-cache   >/dev/null 2>&1 && gtk-update-icon-cache -f -t %{_datadir}/icons/hicolor 2>/dev/null || :
exit 0

%changelog
* $(date '+%a %b %d %Y') extollIT Enterprises <sales@extollit.com> - $VERSION-1
- Packaged release.
EOF

rpmbuild --define "_topdir $top" \
         --define "_rpmdir $top/RPMS" \
         -bb "$spec" >"$top/rpmbuild.log" 2>&1 || {
    echo "build-rpm: rpmbuild failed — see $top/rpmbuild.log" >&2
    tail -20 "$top/rpmbuild.log" >&2
    exit 1
}

rpm_file="$(find "$top/RPMS" -name '*.rpm' -print -quit)"
echo "built $rpm_file"
# POLICY "Artefact signing": see the note in build-deb.sh. The consequence differs here
# and is stricter -- rpm checks by default where dpkg does not.
echo "  Not signed. \`rpm --checksig\` reports NOT OK, and dnf/yum refuse it unless"
echo "  the install passes \`--nogpgcheck\` or the repository sets gpgcheck=0."
