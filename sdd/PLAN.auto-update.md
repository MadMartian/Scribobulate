# Plan: Auto-update
> **Status**: In progress. The notice and Update and Restart are built for Windows and macOS, reviewed, and rehearsed with marked builds, a throwaway key and a server on the same machine, a Windows copy installed for all users included. The public update signing key is built in. Next: one full pipeline run, then `master`, where the operator tries it out. No release is planned yet; the trial signing and the check against the real release page come with it. For the review, read [Decisions](#decisions) and [Architecture](#architecture).
>
> **Date/Time**: 2026-12-28 15:12

## Problem

A user only learns of a new release by visiting the GitHub page, and then updates by
hand: download, run, relaunch. Releases are frequent and carry fixes for lost work and
security, so a user on an old version keeps faults that are already fixed.

### Root cause

The application has no notion of a newer version, and the release publishes nothing
designed for a program to read and trust. Installers are unsigned
([POLICY § Artefact signing](POLICY.md#artefact-signing)), so the operating system
cannot vouch for a downloaded one either.

## Decisions

### ✅ How far it goes on each platform

| Copy | What the user gets | Why |
|---|---|---|
| Windows installer | Notice, then **Update and Restart** does the rest | The per-user installer normally needs no administrator, and already upgrades in place |
| macOS `.dmg` | Notice, then **Update and Restart**, delivered after Windows | Nothing installs a `.dmg` for us; the app must replace its own bundle, which is more work and riskier |
| Linux `.deb` or `.rpm` | Notice with a link to the release page | `.deb` and `.rpm` files belong to the package manager and need root |
| Built from source with `./install.sh`, or by a fork, any platform | Notice that says to update the source and run `./install.sh` again | The app has no source tree to rebuild from, and replacing a copy the user built could discard their own changes |

### ✅ Automatic checks ask first

The user is asked once, on the second launch, and nothing is sent until they say yes.
**Help ▸ Check for Updates** works whatever they answer.

### ✅ Update commands live on the Help menu

In a section of their own, just above About:

- **Check for Updates** checks now and always gives an answer.
- **Check for Updates Automatically** is a tick item, and the one place to change the
  answer given to the first-time question.

The notice about a new version still appears in the window, since nobody opens the Help
menu to find out whether there is one.

### ✅ Nothing installs without a click

The application holds unsaved documents and restarts to update, so the user picks the
moment.

### ✅ An update already installed is not installed again

Several copies of Scribobulate can be running (named instances), each with its own notice. When
one has updated, the notices in the others are out of date. Choosing **Update and Restart** on
one of those downloads and installs nothing. The copy looks at the version installed on disk
when the user clicks, not at what was true when the notice appeared.

The notice then changes to say that the update is already installed and applies the next time
this copy starts. The copy is not closed or restarted.

### ✅ Updating is as convenient as the platform allows

One click downloads, checks, installs and restarts, and the windows come back as they were.
The user is asked something only where the system insists or a document is unsaved. This covers
Windows and macOS; both are part of finishing auto-update.

### ✅ How an update runs on Windows

1. On the click, the installed version is read from disk. If it is already the new one, the notice
   says so and nothing else happens.
2. The installer is downloaded and checked while the user goes on working.
3. The application quits by its normal path, so unsaved documents are asked about. Cancelling
   ends the update, with nothing changed.
4. The installer, already started and waiting for that copy to end, installs with only a progress
   window, then starts the application again under the same instance name. If it fails, it starts
   the copy that is there, which says what went wrong.
5. Other open copies are left alone. Only then does the installer replace files in use, by swapping
   them; otherwise it installs plainly, which left a working copy however it was cut off.

The installer asks for administrator approval only where Windows insists. For a copy installed for
all users it always does, so there the user confirms Windows' prompt, once, and nothing else. The
prompt comes before the application closes: refusing it leaves everything open and unchanged.
The new version is then started as the user, not as administrator.

### ✅ Built so that one process can take it over

A later change gives Scribobulate a single managing process, and everything here but the notice
and the menu items moves into it. So the check, the answer, the download and the installation
must not depend on a window or on the session they started in.

### ✅ No expiry date on update information

Whoever controls the release's files, but not the signing key, could keep serving the last genuine
information and so withhold news of a newer version. Nothing false can be installed that way. An
expiry date would show it, but would have to be renewed by signing at intervals, and forgetting that
would make every copy report a failure. A copy does refuse to go back behind a version it has announced.

### ✅ Every stage gets a security review before release

An updater downloads a program and runs it, so a fault in it could hand a user's computer to
someone else. Each stage gets a dedicated security review of its finished code, separate from
the ordinary code review, and nothing is released until its findings are fixed. It covers at
least: the signature check and what happens before it; forged, replayed and oversized replies;
the downloaded file being swapped between the check and the installation; where that file is
kept and who can write there; what is passed to the installer; and anything run with
administrator rights.

### ✅ A copy counts as built from source unless marked otherwise

Only the packaging run in the project's own GitHub repository marks an installer as published.
Everything else, a fork's installers included, has no mark and counts as built from source, so
nothing has to detect a fork. Signing alone would not do: a fork carries the project's public
keys and address, so the project's own releases look valid to it. A fork that wants its own
updates puts in its own keys and address.

### ✅ Updates are signed

The application accepts an update only if it is signed by the project, checked against
public keys built into it. It can hold more than one, so a key can be replaced without
stranding installed copies. No CA or certificate is involved. How the project looks after
its private keys is deliberately not documented in this repository.

## Previously attempted

Nothing.

## Possible approaches

### ✅ 1. Signed update manifest, with installation where the platform allows it

Each release carries a small signed file, the **update manifest**: version, and each
installer's name, size and SHA-256. The application fetches it, checks the signature
against the public keys compiled into it, and offers the version if it is newer. On
Windows and macOS it can then download the installer, check it against the manifest,
and install it.

**Pros**: one mechanism on three platforms; no new library compiled in; a taken-over
GitHub account cannot push code to users.
**Cons**: a signing step at each release; replacing a running application needs proof on each
platform.

### ❌ 2. Notice only, everywhere

The same check with a link and no installation. Rejected because Windows and macOS users
would still update by hand; it survives as the first stage of approach 1.

### ❌ 3. Leave it to package channels

Homebrew, winget and Linux repositories. Rejected as the answer here because it does
nothing for users who installed from GitHub, which today is everyone. It remains open in
its own right in [PLAN.distribution.md](PLAN.distribution.md).

### ❌ 4. Adopt Sparkle (macOS) and WinSparkle (Windows)

Rejected: two native libraries to bundle and license, with their own network access,
against the one-fetch-module rule in
[POLICY § Architecture rules](POLICY.md#architecture-rules), and nothing for Linux.

## Recommendation

Approach 1, in three stages, each deliverable alone:

1. **Notice** on all three platforms: manifest, signing, check, setting.
2. **Update and Restart on Windows.**
3. **Update and Restart on macOS**, which its rehearsals have proven workable.

The manifest is signed from stage 1, although a notice alone could do without, so that
the release step is proven before any code is installed on their strength.

## Architecture

- **New**: `src/update/` — display-free. Owns the manifest format, signature check,
  version comparison, choice of installer for this machine, and when a check is due.
  Interface: given fetched bytes and the running version, answer *newer version*,
  *up to date* or *refused, and why*.
- **New**: `src/app/update.rs` — the GTK edge. Owns the menu action, the first-time
  question, the notice, download progress and the hand-over to quit.
- **New**: `src/platform/win32/update.rs`, later `src/platform/mac/update.rs` — whether
  this copy can update itself, and starting the installation as the application exits.
- **New**: an `xtask` command that writes the signed manifest from the published assets.
- **Changed**: `src/fetch.rs` — **responsibility grows**: a manifest fetch with a
  small size cap, HTTPS only, and a download streamed to a file with progress and
  cancel. The installers (up to about 41 MB) do not suit its in-memory path. Now
  named `fetch.rs`.
- **Changed**: `src/session/` — remembers the answer to the question, the last check
  and a skipped version.
- **Changed**: `src/app/menubar.rs` and `src/app/commands.rs` — the two Help menu items.
- **Changed**: `build.rs` and the packaging workflow — a published build is marked as
  one; any other build is a source build. This is how a copy knows which notice to show.
- **Changed**: `packaging/windows/scribobulate.iss` — relaunch after an update.
- **Changed**: `Cargo.toml` — `ring` as a direct dependency. It is already compiled in
  through `rustls`, and verifies Ed25519 signatures.
- **Changed**: `RELEASE.md` — sign and attach the manifest as the last act of gate 13;
  correct its statement that no checksum file is published, since the packaging run
  attaches `SHA256SUMS.txt`.

`app/update.rs` asks `update/` whether a check is due, runs the fetch on GLib's pool, and
passes the bytes back to `update/` for a verdict. Only plain data crosses threads. A
platform module receives a path that `update/` has already verified. Quitting goes
through the existing quit path, so unsaved documents are asked about as usual.

## Proposed TDD Rubrics

### Nothing is sent without consent

- **Given** a user who has not agreed to automatic checks
- **When** the application starts and runs
- **Then** it makes no network request about updates

### Consent can be changed at any time

- **Given** a user who has answered the first-time question either way
- **When** they change the automatic check setting on the Help menu
- **Then** the new choice applies at once, in every window, and is kept after a restart

### A newer release is announced once, quietly

- **Given** a user who agreed to automatic checks, and a release newer than theirs
- **When** a check completes
- **Then** a notice names the new version and offers its release notes, without taking
  focus or interrupting typing

### A skipped version stays skipped

- **Given** a user who chose to skip a version
- **When** later automatic checks find that same version
- **Then** no notice appears, and a still newer version is announced as usual

### A check the user asked for always answers

- **Given** any update setting
- **When** the user chooses Check for Updates
- **Then** they are told that a version is available, that they are up to date, or that
  the check failed and why

### An automatic check that fails says so quietly

- **Given** a computer that is offline or cannot reach the release
- **When** an automatic check fails
- **Then** the application is not delayed, the reason is logged, and the status bar reports the
  failure for a moment; nothing else appears

### Only the project's own releases are accepted

- **Given** update information or an installer that is altered, incomplete or not signed
  by the project
- **When** the application receives it
- **Then** nothing is offered or run from it, and the installed version is unchanged

### Only a newer version is ever offered

- **Given** update information signed by the project, for the version already running or an
  older one
- **When** it is checked
- **Then** no update is offered

### Updating loses no work

- **Given** open windows, some with unsaved documents
- **When** the user chooses Update and Restart
- **Then** each unsaved document is asked about as on any quit, cancelling leaves
  everything as it was, and after the update the windows return as they were

### An update already installed is not installed again

- **Given** several running copies that announced the same version, and that version since
  installed, from one of them or in any other way
- **When** the user chooses Update and Restart in another copy
- **Then** nothing is downloaded or installed, that copy's windows and documents stay as they
  are, and it says that the update applies the next time it starts

### A failed update leaves a working application

- **Given** an update that fails or is interrupted at any point
- **When** the user next starts Scribobulate
- **Then** a working version starts, and no partial download is used
- **And** the one exception is Windows with another copy open: cut off in the moment its files are
  swapped, the application may need its installer run again, which repairs it

### A copy installed for all users needs one confirmation

- **Given** a copy on Windows that was installed for all users
- **When** the user chooses Update and Restart
- **Then** the only thing asked of them besides their unsaved documents is Windows' own prompt for
  approval, once, before anything closes
- **And** refusing it leaves the application open and unchanged, and it says why
- **And** the new version runs with the user's own rights

### A copy that cannot replace itself links to the release page

- **Given** a Linux package, or a copy on Windows or macOS that is not where the project's
  installer puts it, or on macOS is somewhere the user cannot write to
- **When** a newer version is found
- **Then** the notice links to the release page and does not offer Update and Restart

### A copy built from source is told how to update

- **Given** a copy the user built from source, or one built by a fork of the project, on any
  platform
- **When** a newer version is found
- **Then** the notice says to update the source and install again, and does not offer
  Update and Restart

## Technical details preserved

- **The address needs no API.** GitHub serves
  `releases/latest/download/<file>` for the newest release, which avoids the API's
  per-address request limit. A release without a manifest answers 404, which means "no
  update known". Attaching the manifest last therefore announces the release only after
  its downloads have been checked.
- **GitHub's own digests do not prove origin.** They come from the same place as the
  file, so they catch corruption, not a takeover.
- **The manifest is TOML**: `toml` is a dependency and `serde_json` is not.
- **A source build can miss one notice.** `Cargo.toml` is bumped right after a release, so
  source from before v1.3.5 already calls itself 1.3.5 and is not told when 1.3.5 comes
  out. It hears about the version after that.
- **Copies already installed have no updater**, so the first release with this feature
  still has to be installed by hand.
- Published installers cover x64 Windows, arm64 macOS, and x86-64 `.deb` and `.rpm`.

**Run on Windows 10**, the published 1.3.4 updated to a local build, installed for one user,
silently:

- **The installer must never close the application.** By default it closes a running copy without
  asking about unsaved text, and then still fails. Always pass `/NOCLOSEAPPLICATIONS`.
- **`gdbus.exe` locks our files for about 3 s after the last copy closes**, and an installation
  started in that time can fail. Never end it to free them: every running copy shares it, and
  all of them stop at once with their unsaved text.
- **One copy can update while another stays open.** Windows refuses to rename the folder, but
  every file in `bin` can be moved aside, even in use. The installer then ran in 3 s, and the
  open copy went on working. The moved files can be deleted once every copy has closed.
- **An open copy then loads its late parts from the new version.** The two builds had the same
  GTK, so a change of GTK is untested.
- **A plain installation cut off at any of 7 points left a working copy.** While files in use are being
  swapped there is a gap of about 0.1 s in which a cut-off can leave one missing (1 of 12, with
  `ReplaceFileW`). Installing again repairs it.
- **Two installations at once**: one succeeds and the other ends with code 5, so read the version on
  disk before calling that a failure. Codes 2 and 7 mean approval was refused, and nothing changed.
- **A new Visual C++ runtime asks for approval** even in a silent installation.
- **The installed version** is read from the program file. The registry can lag behind it. The kind of
  installation is read from the installer's registry key, whose folder must be the running copy's.
- **No prompt appeared, and file associations survived.** The new copy has to be started by us;
  a silent installation starts nothing. It also installs an older version without objecting, so
  the check that a version is newer has to be ours.

**Run on macOS 27.3.1**, with the published 1.3.4 updating itself in `/Applications` from an
administrator account:

- **Our signature is the only check left.** A `.dmg` the application downloads carries no
  quarantine mark, so its copy opens without a prompt. The same file marked as a browser download
  is refused.
- **Replacing the bundle raised no prompt** in a full run with every prompt recorded. The Mac may
  have remembered an earlier permission, so a first run on a clean Mac is still to prove. A
  Developer ID signature could also change this.
- **The installer is a copy with no name.** It is mounted with `diskutil image attach /dev/fd/0`, which
  accepts such a file where `hdiutil` does not, so nothing can replace it after the check. A Mac
  whose `diskutil` cannot do this gets the link.
- **Staging is in the user's private temporary folder.** An application on another volume, or one that
  another account owns, gets the link.
- **Stopped at any of 23 points, the helper left a complete application**, old or new. In 3 of them it
  was not started again, and the user has to open it.
- **A new version that ends at once is exchanged for the original**, which starts and says so. Of two
  copies updating together, one updates and the other goes on running.
- **macOS probably asks again for access to Documents and the like after every update**, because
  an ad-hoc signature is different for each build. Read from the signature, not run.
- **Exchange the two bundles in one step** (`renamex_np` with `RENAME_SWAP`, about 1 ms), staging
  on the same volume. The path then always holds a complete application. Moving the old one
  aside first leaves a moment with none, and a running copy loses its icons.
- **After the exchange, the running copy loads its late parts from the new bundle.** That worked
  between two close versions, and a larger change of GTK could break it, so exchange as late as
  possible.
- **A small helper does the exchange and the restart**: it waits for the application to end,
  exchanges the bundles, then runs `open -n -a <app> --args --instance NAME`. The right instance
  came back with its document. It must give up if the user cancels quitting, and should keep the
  old bundle until the new one has started.
- **The installed version** is read from `Contents/Info.plist` by the path the program was started
  from. `NSBundle` keeps answering with the old one.
- **Another copy left open keeps running** on the old version. Its notice should suggest a restart.
- **A copy running from a random read-only path** (App Translocation) must not offer to update.

Proven on 2026-12-28 with the operator at Windows' prompt: a copy installed for all users updates and
comes back without administrator rights, and a refused prompt changes nothing. It is not repeated at
every release.

To prove before the stage that relies on it:

- **A copy left open across a change of GTK** (stages 2 and 3), which then loads parts of the new one.
- **macOS (stage 3)**: a first update on a clean Mac; a standard account; privacy permissions after
  an update; cancelling the quit with the real button; macOS 26, the oldest supported.
