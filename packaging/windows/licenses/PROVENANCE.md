# Provenance of the vendored licence texts

Every file under `packaging/windows/licenses/` that is not authored here was
fetched from the source recorded below and is **byte-verbatim**. Nothing was
reformatted, re-wrapped, or annotated — a provenance header inside a licence
text would be a modification of the licence text, which is why that information
lives in this file instead.

Fetched **2026-08-14** onto a Windows host, and pinned to the version of the
component actually staged by `packaging/windows/stage.ps1` wherever upstream
offered a tag. Versions were read from the shipped `lib/pkgconfig/*.pc` in the
GTK prefix, not assumed.

The two FreeType texts are the exception and are **not** fetched: they are copied
from the source tree gvsbuild compiled, which is a strictly stronger provenance
than a tagged download. A tag asserts that upstream published these bytes under
that name; the source tree is the bytes the shipped DLL was built from. Both were
checked to agree — `bin/freetype-6.dll` reports FileVersion **2.14.3** and
`include/freetype/freetype.h` in that tree defines MAJOR 2, MINOR 14, PATCH 3.

**This file records the licence *texts* we ship. It does not record the *source*
some of those licences additionally oblige us to publish** — that is
`SOURCE-AVAILABILITY.md`, beside this one, and it is a release-process duty no
staging step and no condition of `verify-licenses.ps1` can discharge or observe.
The dual-licence elections it depends on, cairo's and adwaita-icon-theme's, are
ruled below, under "The two licence ELECTIONS, ruled and recorded".

## Why this file exists at all

Four of the first nine fetches returned **HTTP 200 with a body that was not the
licence** — `gitlab.freedesktop.org` served an anti-bot interstitial page, all
four byte-identical at 4626 bytes, to requests that `Invoke-WebRequest` reported
as successful. A fetch step that checks only the exit status would have vendored
four HTML bot-check pages as licence texts and passed.

That is the same failure the gate's fourth condition exists for, arriving from a
new direction: a downloaded file is exactly as capable of being the wrong
document as `pcre2/COPYING` was. So every fetch here was accepted only after its
content was asserted, and every row in `licenses.psd1` names a string that must
occur in these bytes — the gate re-checks at build time what the fetch checked
once.

## The files

| File | SHA-256 | Bytes | Source |
|---|---|---|---|
| `adwaita-icon-theme/CC-BY-SA-3.0-US.html` | `0E5F894B…694A54` | 23,473 | Creative Commons' own archive of its legal code, `github.com/creativecommons/cc-legal-tools-data`, `legacy/legalcode/by-sa_3.0_us.html`, fetched 2026-12-23. HTML because Creative Commons published no plain-text form of this version and SPDX does not list it, so a `.txt` would be our transcription. Compared word for word with the page at `creativecommons.org/licenses/by-sa/3.0/us/legalcode`: the same text. |
| `cairo/COPYING` | `67228A9F…55ABDF` | 1,576 | Copied from the staged GTK prefix, `share/doc/cairo/COPYING`, cairo 1.18.4. This is cairo's own summary of its dual licensing; it is **not** a licence, which is why the elected text below ships with it. |
| `cairo/COPYING-LGPL-2.1` | `5749785C…EF81D2` | 26,001 | SPDX license-list-data, `text/LGPL-2.1-only.txt`. |
| `freetype/FTL.TXT` | `5A5EE54C…02967F` | 6,743 | `docs/FTL.TXT` from the FreeType **source tree gvsbuild built**, `C:\gtk-build\build\x64\release\freetype`. Not fetched — see below. |
| `freetype/LICENSE.TXT` | `BD36C8B4…FD2D3B` | 2,149 | Root `LICENSE.TXT` from the same source tree. Discloses the sub-licences; not a duplicate of the FTL. |
| `gettext/COPYING.LIB` | `5749785C…EF81D2` | 26,001 | SPDX license-list-data, `text/LGPL-2.1-only.txt` — the same document as cairo's, hence the same hash. |
| `graphene/LICENSE.txt` | `CFD9FD7B…88DF9` | 1,077 | `github.com/ebassi/graphene`, tag `1.10.8`. |
| `hicolor-icon-theme/COPYING` | `B0A64377…8C4526` | 17,992 | `COPYING` from the hicolor-icon-theme **0.18 source tree gvsbuild built**, `C:\gtk-build\build\x64\release\hicolor-icon-theme`. Not fetched — the earlier attempt was blocked, and the build tree is better provenance anyway. |
| `gtksourceview-icons/CC-BY-SA-3.0.txt` | `3F941B3B…D7F72F` | 22,240 | SPDX license-list-data, `text/CC-BY-SA-3.0.txt`. |
| `libtiff/LICENSE.md` | `0E27C238…3C4ADE` | 2,416 | `gitlab.com/libtiff/libtiff`, tag `v4.7.1`. |
| `libxml2/Copyright` | `5D487388…217626` | 1,314 | `github.com/GNOME/libxml2` (the mirror), tag `v2.15.3`. `gitlab.gnome.org` answered 406 to a plain request. |
| `pcre2/LICENCE.md` | `197D8A73…10D811` | 4,011 | `github.com/PCRE2Project/pcre2`, tag `pcre2-10.47`. |

Two `CREDITS.txt` files are authored here, not fetched, because CC BY-SA 3.0 §4(c)
wants an attribution and a licence text is not one. **They rest on different
footing, and the difference is worth keeping:**
`gtksourceview-icons/CREDITS.txt` had to be **reconstructed** — author and title
were recovered from git history, upstream saying nothing about how it wants to be
credited. `adwaita-icon-theme/CREDITS.txt` is **quoted** — upstream's own `COPYING`
states *"When attributing the artwork, using 'GNOME Project' is enough. Please link
to http://www.gnome.org where available."* A credit the rights-holder specifies
beats one we compose, so that file quotes rather than paraphrases it.

## The two licence ELECTIONS, ruled and recorded

Both were dual offers sitting in exactly the state the FreeType row was ruled out
of — where **whichever text happens to be present decides the question by
accident**. Each is now a choice, made here rather than implied by the tree.

| Component | Offer, read from upstream's own file | **Elected** | Why |
|---|---|---|---|
| **cairo 1.18.4** | `COPYING`: every file in `src/` — the whole of what `cairo-2.dll` is built from — under **either** LGPL-2.1 **or** MPL-1.1 | **`LGPL-2.1-only`** | Every other copyleft component in this installer is LGPL-2.0/2.1. One regime: one §6(b) DLL-replaceability argument, one §4 source-publication process. MPL-1.1 would add a second compliance mechanism for exactly one DLL and buy nothing. |
| **adwaita-icon-theme 51.0** (the same `COPYING` as 50.0) | `COPYING`: *"either the GNU LGPL v3 or Creative Commons Attribution-Share Alike 3.0 United States License"* | **`LicenseRef-CC-BY-SA-3.0-US`** | The licence written for artwork, and it carries **no source-code obligation** where LGPL-3.0 would drag a source-publication duty onto a set of SVGs. Icons ship unmodified, so no Derivative Work is created and ShareAlike §4(b) is not engaged. |

**`cairo/COPYING-MPL-1.1` was deliberately REMOVED**, not merely unused: shipping
both texts states we redistribute under either, which is the ambiguity the election
exists to remove. Upstream's `COPYING` still ships and still describes the dual
offer — a true statement about cairo — with our election recorded here beside it.

**Which CC-BY-SA 3.0, for Adwaita: the United States one, because the notice names it.**
Both `COPYING` and `COPYING_CCBYSA3` say *"3.0 United States License"* and then give
`http://creativecommons.org/licenses/by-sa/3.0/` as the place to view it, which leads to
the **Unported** licence. The two are different texts (the United States one speaks of a
"Derivative Work" where the Unported one says "Adaptation"). This is a judgement, not a
fact read off the file: the name is taken as the grant and the address as a pointer that
misses. Redistributing unmodified icons with credit is allowed under either.
**GtkSourceView's icons stay Unported**: their notice says only *"CC-by-SA 3"* and gives
that same address for the full text, so nothing in it names another version.

**The adwaita election was already being made, by accident, and that is why it
needed ruling.** The GTK prefix installs only `COPYING_CCBYSA3` (measured: the sole
file in `share/doc/adwaita-icon-theme/`), so the row cited it and that was the only
text that shipped. The outcome happens to be the one we would have chosen; it was
still not chosen. Read from the 50.0 source tree's `COPYING`, not from which file
the prefix happened to install.

## These texts now SHIP — they did not before

`licenses.psd1` opens by observing that *"the installer currently ships not one line
of their licence text"*, and that stayed true through all the vendoring recorded
above. This file's `Source` column says where each text **comes from**; nothing
copied it anywhere. `verify-licenses.ps1` reads those paths off the **build
machine**, so every condition could pass while the installed product carried no LGPL
text at all — a gate green about the build tree and silent about the artefact.

`stage.ps1` now stages every row's text to `share\licenses\<row Id>\`, driven by
this manifest rather than by a second list, so adding a component here ships its
text with no separate step to forget. **Measured after the change: 902 staged files,
35 rows, 38 licence texts across 34 component directories, gate down to its one
deliberate red row (`msvc-runtime`).**

**The premise above is MEASURED, not argued — and the control is the valuable half.**
The `windows` seat ran the gate on the commit *before* this change and got the
identical verdict:

| | staged files | rows | gate verdict |
|---|---|---|---|
| before (2026-08-14) | 865 | 34 | 1 problem — `msvc-runtime`, conditions 1/2/4 clean |
| after | 902 | 35 | 1 problem — `msvc-runtime`, conditions 1/2/4 clean |

**Adding 37 licence texts to the artefact did not move the gate's answer by one
character.** That is the proof that it never read the staged tree for them: had it
been checking what shipped, the before-run could not have been clean. So
`licenses.psd1`'s opening claim is no longer an assertion anyone has to take on
trust — it is a measurement taken from both sides of the change, on two boxes. An
asserted premise and a measured one carry different weight with a lawyer.

### A GREEN GATE ON A DEVELOPER BOX DOES NOT CERTIFY THE SHIPPED INSTALLER

**Read this before quoting a gate result as evidence about the product.** The gate
resolves every `prefix:` Source against the **local** GTK prefix. A developer box
runs gvsbuild **2026.6.0**; CI pins **2026.10.0** (2026.8.0 when this was first measured)
and downloads the prebuilt zip. So
a pass here is evidence about *2026.6.0's licence texts*, not about the ones the
installer carries.

That is not hypothetical for these rows. Three components differ across those
recipes — **GLib 2.88.1 → 2.88.3**, gdk-pixbuf 2.44.6 → 2.44.7, Pango 1.57.1 →
1.58.0 — and **GLib and gettext are LGPL rows**, precisely the ones the §4 source
duty in `SOURCE-AVAILABILITY.md` turns on.

**CLOSED — the gate has now been run against the shipped artefact.**
`GTK4_Gvsbuild_2026.8.0_x64.zip` (300,885,620 bytes) was downloaded from the URL
`pipeline.yml` uses, unpacked to its own prefix, staged from with
`stage.ps1 -GtkPrefix`, and gated with `verify-licenses.ps1 -GtkPrefix`:

| | staged files | rows | verdict |
|---|---|---|---|
| dev prefix, 2026.6.0 | 902 | 35 | 1 problem — `msvc-runtime` |
| **shipped prefix, 2026.8.0** | **903** | **35** | **1 problem — `msvc-runtime`** |
| **shipped prefix, 2026.10.0** | **921** | **36** | **PASS** |

Conditions 1, 2 and 4 clean **against the GTK that actually ships**. The table
covers the shipped tree, not merely a same-named lookalike.

At 2026.10.0 (measured on the `windows` seat, staged with `stage.ps1 -GtkPrefix` from the
published zip) every runtime file is attributed and every licence text is present and is
the licence. The first run there failed condition 1 on 16 files that were **not the
runtime**: the app's own theme sprites, staged with no row. The operator ruled them
project-original under Scribobulate's own licence, and the `scribobulate-sprites` row
(the 36th) closes it.

**The one-file difference is real and was chased rather than rounded off.**
2026.8.0 stages one extra file — `share\icons\Adwaita\symbolic\places\folder-drag-accept-symbolic.svg`
— an icon upstream added. It matched the `adwaita-icon-theme` row's pattern and so
raised no condition-1 row, which is the exhaustive table doing exactly what it is
for: a new upstream file was attributed automatically, and had it landed somewhere
unclaimed the gate would have said so.

### The shipped binaries are much larger than the dev box's — CAUSE OPEN, and an earlier version of this section wrongly called it settled

> **RETRACTION, and the reasoning is the useful part.** This section first concluded
> *"a release build that retains debug information, not `debugoptimized`"*. That
> conclusion was **not supported by the evidence given for it**, and the `windows`
> seat took it apart on three grounds, all of which hold:
>
> 1. **`VCRUNTIME140.dll` vs `...140D.dll` is the CRT axis, not the meson buildtype
>    axis.** meson `debugoptimized` is `-O2 -g` against the **release** CRT, so both
>    configurations import `VCRUNTIME140.dll`. The test ruled out a debug-CRT build,
>    which nobody had proposed.
> 2. **The `\release\` in the embedded PDB path is the exact string GTK4Rs/AP-272 warns is
>    not evidence** — gvsbuild rewrites the config string to `release` for install
>    pathing, so both configurations land there. It is the trap, not the discriminator.
> 3. **"A release build that retains debug info" is the definition of
>    `debugoptimized`** (`-O2 -g`). The sentence described the thing it claimed to
>    rule out.
>
> Two non-discriminating observations were read as a settled negative. **The
> buildtype question is OPEN**, and a wrong settled answer in this file costs more
> than an honest open one, because this file is read by people deciding what to trust.

**Measured**: staged 43.0 MB → 79.0 MB; `rsvg-2-2.dll` **5,277,184 → 32,069,120
bytes, a factor of six**, with `harfbuzz-subset`, `fontconfig-1`, `harfbuzz`,
`gio-2.0-0`, `gtk-4-1`, `cairo-2` and `gtksourceview-5-0` all larger. **Cause not
established.**

#### What WAS settled, by the test that actually discriminates

The reason this mattered beyond provenance is that `debugoptimized` vs `release`
can change **assertion enforcement**, and if the shipped GTK enforced `g_assert`
differently from the one we test against, every assertion-backed contract in GTK
would behave differently for users than for whoever tested it. That is GTK4Rs/AP-272's
originating symptom. So it was tested, on both prefixes, by the paired-literal
probe (`assertion failed: (` plus the stringified expression sitting beside its
`G_STRFUNC` name in the string table):

| `gtk-4-1.dll`, GTK **4.22.4 in both** (control) | `assertion` | `priv->is_realized` | `g_return_if_fail` | `should not be reached` |
|---|---|---|---|---|
| dev prefix, 2026.6.0 | 7 | 1 | 1 | 1 |
| shipped prefix, 2026.8.0 | 8 | 2 | 1 | 1 |

Re-run on **2026.10.0's GTK 4.24.1** with the same probe, which first reproduced the dev
prefix's row exactly as a control: **8 / 2 / 1 / 1** — assertions still compiled in.

**Assertions are compiled IN on both.** Neither build is `-DG_DISABLE_ASSERT`, so
the divergence that would have been serious is **not present** — measured on both
sides, not inferred from one. That retires the correctness worry; it does **not**
retire the buildtype question.

**One residual, recorded rather than explained away:** at *identical* GTK 4.22.4 the
shipped binary carries one assertion literal the dev one does not
(`gsk_renderer_real_render` / `!priv->is_realized`). Same source, different surviving
literals — consistent with different optimisation or inlining, and **not** evidence of
a different assertion policy. Do not read one literal as a wholesale difference.

**Still open, and needing the one test neither seat has run:** what buildtype
gvsbuild's published zip is actually produced with. Nothing on disk answers it —
that is GTK4Rs/AP-272's whole point. The runtime oracle if it is ever worth settling:
realize a `gsk::CairoRenderer`, `render_texture`, then drop it **still realized**;
an assertion-enforcing build aborts at `gskrenderer.c:130`.

**Licensing is unaffected either way** — version, licence and crate graph are
unchanged, and the gate is clean on conditions 1/2/4 against the shipped tree. **But
a size or hash taken from a locally built DLL is not a fact about the shipped one.**

**Both of this section's corrections came from the `windows` seat**, and the second
was a correction of the first correction's author. **Raised by the `windows` seat,
against this document's own finding.** The version
drift was recorded here first and its consequence for the gate was not — the note
said the *versions* were measured on the wrong build and stopped there, without
asking what else read from that prefix. A finding is not finished when it is
written down; it is finished when everything it implicates has been re-read.

## Three of these replace a text the GTK prefix already ships

Not additions — **corrections**, and each was caught by the gate rather than by
reading:

- **`pcre2`.** The prefix's `share/doc/pcre2/COPYING` is four lines telling you
  to read a `LICENCE` file that gvsbuild does not install. Upstream has since
  renamed that file to `LICENCE.md`, which is what is vendored here. The 97-byte
  `COPYING` is still in the upstream tree too, so this is not gvsbuild dropping
  a file — the pointer is what upstream ships under that name.
- **`cairo`.** `share/doc/cairo/COPYING` is a summary naming
  `COPYING-LGPL-2.1` and `COPYING-MPL-1.1`; the prefix contains neither.
- **`gettext`.** `share/doc/gettext/COPYING` is **GPL-3.0**, which covers the
  gettext *tools*. The binary staged is `intl.dll` — libintl, LGPL-2.1. Shipping
  the prefix's file would not under-attribute, it would state that a component
  we ship is under GPL-3.0 when it is not.

## Nothing is missing any more, and the last gap closed by deletion

**`msvc-runtime` was the final red row and it was never closable by finding a
better document.** The redistributable directory contains no terms file at all
(measured: only `vc_redist.x64.exe` and `vc_redist.x86.exe`), because the terms
live in the Visual Studio licence — and that licence requires the *distributor*
to make end users **agree** to protective terms. That is a click-through, not a
file on disk, so no text vendored here could ever have satisfied it. A row
waiting for the right document was waiting for a document that does not exist.

**So the files stopped shipping.** `stage.ps1` no longer copies
`vcruntime140.dll` or `vcruntime140_1.dll`; `scribobulate.iss` installs
Microsoft's own redistributable when the machine lacks it, and Microsoft's terms
travel with Microsoft's code. Operator's ruling, 2026-08-14, with the elevation
cost accepted knowingly.

**The permission to redistribute the package itself, read rather than assumed:**

> Redistribution of the unmodified Visual C++ Redistributable package
> (`vc_redist.x64.exe`) by a licensed Visual Studio user is authorized under the
> Visual Studio Distributable Code terms and REDIST list
> (`https://aka.ms/vs/17/redistribution`; Learn: *"Redistribute Visual C++
> Files"*), which expressly permit distribution of the Redistributable package
> and recommend running it as an application prerequisite; Microsoft's own
> deployment walkthrough packages `vc_redist.*.exe` inside a third-party
> installer. Scribobulate therefore no longer ships `vcruntime140.dll` /
> `vcruntime140_1.dll` app-local and invokes the embedded package when the
> runtime is absent, rather than binding end users to a separate Microsoft EULA
> of our own for those DLLs.

**And the caveat that the comfortable version of that sentence hides.**
`scribobulate.iss` runs the package with `/install /passive /norestart`, and
**under `/passive` Microsoft's installer presents no click-through either.** So
*"Microsoft's own UI collects the agreement"* is true of an interactive run and
ours is not one. The flags are correct and stay — `/passive` is the documented
invocation for a prerequisite — but the discharge rests on the **authorised
deployment model**, not on a dialogue any user sees. Written down because it is
the sort of thing that gets assumed by whoever next reads the paragraph above it.

The row is **deleted rather than closed**, because there is now nothing to
attribute — and the gate makes the half-done version of that change impossible in
both directions: dropping the row while still staging the DLLs fails condition 1,
dropping the DLLs while keeping the row fails condition 2.

### The pointer that would have passed all four conditions

Worth recording, because it is the strongest evidence yet for the anchor's limit
and it sits on the very row that was argued about. Visual Studio 2022 does ship a
file at `Licenses\1033\Redist.txt` — **187 bytes, and it is a pointer, not
terms**:

> Distributable Code for Microsoft Visual Studio 2022 (Includes Utilities &
> BuildServer Files)
>
> For the latest version of this Redist file, please visit
> `https://aka.ms/vs/17/redist.txt`.

Had the `msvc-runtime` row been "closed" by vendoring that, **all four conditions
would have gone green** — the file exists, is non-empty, and contains the row's
declared anchor `Distributable Code`, because the anchor string is right there in
the pointer. Exactly the `pcre2/COPYING` shape, on the row where getting it wrong
would have mattered most.

## What this gate does NOT cover, and why a PASS is narrower than it looks

**`verify-licenses.ps1` enumerates the staged tree. The installer is the staged
tree PLUS files compiled into `setup.exe`**, and no condition can see those. Run on
an *installed* tree, the script sets aside the files the installer writes itself
(`unins000.exe`, `unins000.dat`, and `scribobulate.iss`'s non-staged `[Files]` entries)
rather than judge them, and says so in its output. Two third-party binaries are in that
gap:

- **Inno Setup's own code**, in `setup.exe` and the `unins000.exe` it writes.
  MEASURED against `license.txt` shipped with Inno Setup 6: clause 2 requires
  binary redistributions to *"retain all occurrences of the above copyright
  notice and web site addresses that are currently in place (for example, in the
  About boxes)"* — satisfied by not modifying what Inno generates. Clause 3's
  acknowledgment in product documentation is *"appreciated but not required"*.
  **No action owed, established from the text rather than assumed.**
- **`vc_redist.x64.exe`**, embedded via `dontcopy` and run at install time. It
  carries Microsoft's own terms and presents them itself, which is the entire
  basis of the ruling that removed the `msvc-runtime` row.

**This gap is older than the change that exposed it.** Inno's code has been in
every installer this project has ever produced and was never in the gate's scope.
What moved is the *Microsoft* part: it used to sit inside the lit area as two
staged DLLs and now sits outside it. Nothing about the artefact became less
attributed — but the gate reaching **PASS** makes an unlit area easy to read as
an empty one, which is why the scope is now printed with the green rather than
only recorded here.

**The redistributable's version varies by build machine, deliberately.**
`package.ps1` resolves it through `vswhere` and
`Microsoft.VCRedistVersion.default.txt`, so CI (VS 18 Enterprise) and a developer
box (VS 2022 Community) embed different Microsoft binaries and produce installers
differing by megabytes **from the same commit**. That is correct and better than
a pin — a constant would be wrong on one of the two machines, the same argument
as the version floor being read off the embedded file. It is recorded here so
that a diff of two installers is not read as a defect.

## Two of these were fetched from the build tree, not downloaded

`freetype/` and `hicolor-icon-theme/` come from the source trees gvsbuild
compiled, which beats a tagged download: a tag asserts upstream published those
bytes under that name; the build tree is the bytes the shipped artefact was made
from. Both were checked to be that tree and not merely a same-named one —
FreeType by version agreement (`freetype-6.dll` FileVersion 2.14.3 against
`freetype.h` MAJOR/MINOR/PATCH), hicolor by content: its `index.theme` is
byte-identical to the prefix's and to the staged copy, SHA-256
`A02DB5E1…CB9BC5`.

**`hicolor-icon-theme` carries a caveat the row also states.** Its `COPYING` is
the full GPL-2 text, measured. But upstream ships **no version-selection
statement anywhere in that tree** — no per-file header, no notice beside
`index.theme`, no copyright line at all. So `GPL-2.0-or-later` rests on Debian's
determination, not on anything in the artefact; only the licence *identity* is
measured here. Recorded rather than smoothed over, because "the tree contains no
statement" is evidence about what upstream ships, not about what the terms are —
the same distinction the icon row got wrong twice.

## A fourth replacement, and this one the gate could not catch

**The FreeType text vendored first was SPDX's `text/FTL.txt`, and it is not the
text FreeType 2.14.3 ships.** It is a re-wrapped rendering of the same licence:
every paragraph unwrapped to a single line, the section rules stripped, and the
project URL left at the older `http://www.freetype.org` where 2.14.3's own file
reads `https://freetype.org`. 5,979 bytes against 6,743.

Same licence, so nothing was misstated — but it is the pattern this whole file
was written about, one notch subtler. `pcre2/COPYING` was a pointer instead of a
licence and the anti-bot pages were HTML instead of a licence; both are the wrong
*document*. This was the right document in the wrong *edition*, sitting beside a
provenance line that said "FreeType 2.14.3 is shipped".

**The gate passed it, and would pass it again.** Condition 4 asks whether a
declared string occurs in the text; `The FreeType Project LICENSE` occurs in
both. A string anchor discriminates documents, not revisions of one — which is
the correct scope for it and worth writing down rather than fixing, because
widening it to a hash would make every row fail on any upstream whitespace
change and teach people to re-baseline instead of to read.

What caught it was not a check. It was going to the build tree for `LICENSE.TXT`
and finding `docs/FTL.TXT` sitting next to it.

## The election, ratified — and what ratifying it did not discharge

**FreeType is dual-licensed FTL or GPL-2.0-or-later. We redistribute under the
FTL**, ratified by the operator on 2026-08-14 as a deliberate election rather
than an inherited default. Only `FTL.TXT` is vendored; `docs/GPLv2.TXT` exists in
the same source tree and is deliberately absent, because shipping both would say
we redistribute under either. The row's SPDX expression is therefore `FTL`, not
the upstream disjunction — it records what we ship under, not what we were
offered.

Cairo is dual-licensed the same way and is handled the same way: LGPL-2.1 is
elected and only that text ships, beside cairo's own `COPYING`, which describes the
dual offer.

### FTL §2 is owed in the installer documentation, and is NOT gate-enforced

> *Redistribution in binary form must provide a disclaimer that states that the
> software is based in part of the work of the FreeType Team, in the
> distribution documentation.*

Note where it has to appear: **in the distribution documentation.** Not in a
licence file, not in the staged `licenses\` tree. This is the one obligation in
the whole table discharged by prose we write rather than by a file we stage, and
the consequence is specific:

**All four gate conditions are about staged files and their contents, so the
freetype row can be green on every one of them while §2 is unmet.** A reader who
takes four green conditions for completeness will be wrong about exactly this
row. The gate is not being extended to cover it — a condition reaching outside
the staged tree would be worse than a gap that is written down — so this
paragraph is the enforcement.

Wording is owed in the installer's documentation, not here. The URL to
freetype.org that §2 mentions is encouraged, not mandatory.

### FTL §3 is a name-use restriction, not an advertising clause

`LICENSE.TXT` calls the FTL *"similar to the original BSD license with an
advertising clause"* and says the FTL is GPLv2-incompatible *"due to its
advertisement clause"*. **Upstream's own summary is loose here and it has already
misled the research on this row once.** The section it refers to reads:

> *Neither the FreeType authors and contributors nor you shall use the name of
> the other for commercial, advertising, or promotional purposes without specific
> prior written permission.*

That is a restriction on using a name, symmetric between the parties. It is not
a BSD-4 clause requiring FreeType to be named in advertising materials, and the
sentence that follows it — suggesting phrases like `FreeType Project` — says
*"We suggest, but do not require"*. **There is no advertising-materials
obligation to satisfy here; do not add one.** The credit that is genuinely owed
is §2 above, and it is owed in documentation, not in advertising.
