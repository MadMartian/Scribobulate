# Plan: Sessions
> **Status**: Approved. Stage 1, the foundation, is built: the crates `support`, `fetch`, `updater` and `sessions`. Stage 2, the split into a Manager and editors, is being built on `feature/sessions-split`, whose copy of this plan is ahead of this one: read it there. Nothing from stage 2 on reaches master before the operator has used that build for a few hours.
>
> **Date/Time**: 2026-12-29 07:30

## Problem

Someone working on several things at once wants each set of windows and documents kept apart
and easy to return to, as Kate's sessions do. Scribobulate can already do this:
`--instance NAME` runs a separate copy with its own windows and documents. But it is only
reachable from the command line, a copy cannot be named once it is running, and nothing
lists, renames or deletes the ones that exist.

### Root cause

An instance's name is decided once, before the application starts, and fixed until it ends.
Everything that depends on the name was free to assume it never changes.

## Vocabulary

- **Session**: a set of windows, their documents and their settings, kept together and
  running in a process of its own. This is the word users see. A *named instance* is how the
  code runs one.
- **Everyday session**: the one a plain launch opens, and the only one without a name. Files
  opened from the file manager go to it. Someone who ignores sessions only ever uses this one.
- **Manager**: the process named `scribobulate`. Every launch reaches it first. It starts the
  sessions and brings them forward, and shows the window that lists them.
- **Editor**: the process named `scribobulate-editor`. There is one for each open session.

## Decisions

### ✅ Sessions are optional

Someone who never opens the Sessions menu sees no difference: no questions at startup, no
change to titles, and the same files in the same places.

### ✅ One menu, four commands

**Sessions** sits just before Help:

- **New** clears the everyday session, or goes to it from a named one.
- **Open** lists the sessions. Choosing one starts it, or brings it forward if already open.
- **Save As…** asks for a name, and the running copy becomes that session.
- **Manage…** opens the Manager's window.

### ✅ Every session is its own process

As named instances are today. The cost is memory: each open session is a whole copy of the
application, not just another window.

### ✅ Save As re-points the running copy

Nothing closes or restarts. From then on the process belongs to the new name and no longer
to the one it was started under. Unsaved changes and undo history stay as they are.

### ✅ Save As never replaces a session that is open

If a session with that name is open in another process, Save As stops with an error and
nothing changes. If it exists but is closed, Save As asks before replacing it, and says so
if that session holds unsaved work left by a crash.

Every running session holds a lock on a small file in its folder. The lock ends with the
process, however it ends, so a crash never leaves a session looking open.

### ✅ What the old session keeps after Save As

- **From the everyday session: nothing.** The windows now belong to the named session, so this is
  a move, and the next plain launch opens a blank document.
- **From a named session: a copy.** It keeps the windows it had at that moment, and the new session
  continues from there, as Save As does for a file.

In both cases unsaved work goes only to the new session, so it is never offered twice.

### ✅ What a session may be called

ASCII letters, digits, spaces, hyphens and underscores. "Vet notes" and "vet_notes" are different
sessions, so a space and an underscore are written differently in the folder's name and ID.
Capitals make no difference: "Work" and "work" are one session, as today. A name has at least three
characters, which refuses a one or two letter name that an older version accepted.

A name starts with a letter or a digit and does not end with a space. Were a leading hyphen allowed,
`--instance --help` would open a session called "--help".

One spelling serves as folder name and ID, and can be read back into the name: letters in lower case, digits as
they are, `_s` for a space, `_h` for a hyphen, `__` for an underscore, and `_` before a leading digit
(an ID may not start with one). So every name allowed before keeps its folder. A hyphen is never
written as itself, because GLib turns it into an underscore in the address it registers, and two
names would then share one address while a session changes from one to the other.

### ✅ Sessions ▸ Open lists the sessions

Choosing one opens it, or brings it forward if it is already open. The submenu is greyed out while
there is nothing to list.

### ✅ The Manager can rename and delete an open session

**Rename** asks the session to rename itself, which takes the same step as Save As and refuses a
name that is in use. Measured at under 10 ms on all three platforms.

**Delete** asks for confirmation, closes the session, then deletes it. Closing asks about unsaved
documents as Quit does, and cancelling there cancels the deletion. A session that does not answer
is neither closed nor deleted, because its unsaved text could still be saved.

### ✅ What closing the everyday session does

What it does now: it asks about unsaved changes, then remembers its windows for the next plain
launch.

### ✅ There is only ever one unnamed session

**New** in the everyday session clears it: it asks about unsaved changes, closes the documents
and leaves one blank window, in the same process. Cancelling any question changes nothing.

### ✅ New leaves a named session alone

In a named session, **New** goes to the everyday session, starting it or bringing it forward,
and clears neither. Only **New** chosen in the everyday session itself clears anything.

### ✅ Every launch goes through a resident Manager

`scribobulate` is the Manager. It starts or brings forward the session asked for, checks for
updates, and quits with the last session. It leaves GTK alone until its window is wanted, which
keeps it to between 2 and 8 MB.

It wins because one process then owns the update answer, knows which sessions are open, and can
send a file opened from Finder to the everyday session. Without it, macOS gives such a file to
whichever copy has run longest (measured).

### ✅ The Manager is `scribobulate`, the editor `scribobulate-editor`

Every existing command, launcher, file association and script already says `scribobulate`, so
all of them reach the Manager unchanged.

### ✅ The Manager is a crate of its own

It is a separate crate in the workspace and cannot use the editor's code, nor the editor the
Manager's. The compiler then enforces what the design promises: the Manager stays small, a fault in
the editor's code cannot reach it, and the two share only what is named below.

| Crate | Holds | Used by |
|---|---|---|
| `manager` | The program `scribobulate`: launches, its window, when to check for updates | nobody |
| `updater` | Checking, verifying, downloading, installing. No GTK | the Manager |
| `sessions` | Names, folders, locks, and the messages between the two programs. No GTK | both |
| `fetch` | Fetching over the network. No GTK | `updater`, and the editor for images |
| `support` | Logging, crash reports, writing a file safely, bounded text. No GTK | all of them |
| `scribobulate` (as now) | The program `scribobulate-editor` | nobody |

**Nothing is copied between crates.** Code that both programs need moves into a shared crate, in the
change that first needs it twice.

`support`, `fetch` and `updater` move out first, in stage 1, with nothing changed in what they do. They wait
until auto-update is finished, so that no branch is moved under anybody's work.

### ✅ The editor's windows still say "Scribobulate"

The title, taskbar, Dock and macOS menu bar show "Scribobulate", since a file name there would look
like a different application. `scribobulate-editor` appears only in process lists such as the task
manager.

### ✅ `--instance` stays, and the help says it names a session

`--instance NAME` keeps its name and is not deprecated: launchers and scripts use it, and a second
switch meaning the same would only add a choice. What users read about it says *session*: the
`--help` text, the manual page, the README, the message that refuses a name, and the few places in
the application that say "instance". For example:

```
 --instance NAME      Open the session called NAME, with its own windows and documents
 -n, --new-instance   Start a separate Scribobulate process; this is not a new session
```

The second line needs the reminder, because there "instance" means a process, not a session.

### ✅ Updates move to the Manager straight after the split

Auto-update is finished first, as it is, with every copy checking for itself. As soon as the
split has passed, all of it moves to the Manager: the first-time question's answer, the automatic
checks, the skipped version, the download, and the installation. One process then checks and
updates, however many sessions are open. The editors keep the two Help menu items, which pass the
request on, and show the notice when asked.

- **Each copy's saved answer is replaced by one.** By then the feature will have been released, so the
  everyday session's answer is taken over. Where there is none, the user is asked once.
- **The Manager replaces itself too.** It starts the new Manager as its last act.

### ✅ An update restarts every session that was open

One click updates everything, and each session that was open comes back with its windows. All of them
ask about unsaved documents before any of them closes, and cancelling in one cancels the update
for all. No old editor is left running on new files, which could fail when a version brings a
different GTK.

## Previously attempted

Nothing in the application. The renaming methods below were tried in small test programs.

## Possible approaches

How a running copy changes its name:

### ✅ 1. Take a second name, then give up the first

The application and its windows stay as they are. A small second object claims the new name
and passes on whatever arrives there. Once it holds the name, the old one is given up. If the
name is taken, nothing has changed yet. It works, can be repeated, and can go back.

### ❌ 2. Move every window to a second application object

Also works. But it means rebuilding every command and shortcut on the new object, and running
startup work twice that is written to run once.

### ❌ 3. Change the name on the same application object

GTK refuses while the application is running. Stopping it first gives up the old name before
the new one is certain, so a failure would leave the copy with neither.

### ❌ 4. Restart under the new name

Loses undo history, and closes and reopens every window.

## Recommendation

**The Manager keeps no list of open sessions.** Each editor holds its session's name and lock, and
the Manager asks the system who is there. So a Manager that crashed or was replaced finds every
open session again, and no session depends on it once it is running.

**Save As** happens in the editor, which takes its new name by approach 1. A failure at any step
before 4 leaves everything as it was:

1. Claim the new name and lock its folder. If either is taken, say so and stop.
2. If a closed session has that name, ask before replacing it.
3. Write the session into the new folder: windows, unsaved work and ignored words.
4. Switch the process to the new name, and give up the old one.
5. Update the titles, remove the unsaved work from the old folder, and settle what the old
   session keeps.

**What the Manager has to get right**

- **Surroundings.** An editor is started with the environment, current folder and terminal of the
  launch that asked for it, not with the Manager's.
- **Focus.** It passes on the right to come to the front. Windows: works if passed on, never if not.
  macOS: worked every time, not promised. Linux: untested.
- **Installers.** Installing, updating and removing wait for the application by the name of its one
  program and of the session bus it starts. They have to know both programs from stage 2 on, and
  the Manager may outlive the last window. The updates section of TDD (previous version kept, nothing
  left running in the way, no other program touched, no work lost) holds unchanged for the two
  together, and is part of the stage 2 gate.
- **Its own update.** After an update it replaces itself before starting another session, so old and
  new never mix.
- **Not answering.** A launch that gets no answer starts an editor directly, as a launch does today
  when a running copy does not answer.
- **Notices.** It has no window of its own to show one in, so it asks a session to.
- **macOS packaging.** The editor is a second application inside the Manager's, with an identifier
  of its own. Otherwise Finder's files go astray once the Manager has been restarted.

`--new-instance` starts an editor directly and leaves the Manager out of it, since it exists to run
a development build beside the installed one. `--help` and `--version` are answered on the spot.

The QA reviewer verifies every stage before it is merged, and its blocking findings are fixed first.

Build it in five stages:

1. **Foundation**: the shared crates are moved out, names can change while running, and a session
   can tell it is open.
2. **The split**: Manager and editor, with nothing new to see. Every existing launch rule still holds.
3. **Updates move to the Manager**, straight after the split and before anything new is added.
4. **The Sessions menu**: New, Open and Save As.
5. **The Manager's window.**

**Stage 2 is a gate: stage 3 does not start until it has passed on all three platforms**, by the
[test plan below](#test-plan-for-the-split-stage-2). It changes
how every launch works, and it can be judged cleanly because the user should notice nothing. It
passes when:

- **The existing launch rules hold unchanged** (TDD §8, crash recovery and session restore). A test
  that has to be edited to pass is a change in behaviour, and is explained before it is accepted.
- **A subset of MANUAL-TEST gives the same results** on the last single-process build and on the split
  one.
- **Each check shows that the Manager took part.** A launch that gets no answer starts an editor
  directly, so a broken Manager could otherwise look like success.
- **It costs little**: at most 100 ms slower to start, and 10 MB more memory.
- **The operator has used it for a few hours** and nothing went wrong.

The last point may be met later than the rest. Until it is, stages 3 to 5 are built on a branch of
their own on top of the split, which stays available as a build by itself, and nothing from stage 2
on is merged to master.

Two differences are expected: a second process in the process list, and on macOS a file opened from
Finder reaching the everyday session instead of the copy that has run longest.

## Test plan for the split (stage 2)

Three parts: the existing unit and integration tests, unchanged; a subset of
[MANUAL-TEST.md](../tests/MANUAL-TEST.md); and a few new entries there for the Manager.

### The subset

Run on all three platforms, first on the last single-process build and then on the split one. The
first run is what the second is judged against. A result that was already wrong is not blamed on
the split.

| Entries | Why |
|---|---|
| All of §8, and 1.6 | Launching, handing over files, named instances, switches, freezes, quitting |
| 15.10, 15.10d, 15.10f, 15.10g, 15.11 | Windows and documents come back; unsaved text on quitting |
| 15.15, 15.16, 15.23 | Several files at once; a file already open; minimized windows |
| 22.1, 22.5, 22.8, 22.14, 22.16, 22.17 | Unsaved text after a crash, with one copy and with several |
| 26.1, 26.2, 26.11m | macOS: the package still stands alone with a second program inside it |
| 32.1, 32.4 | The update question and notice |
| 26.10w, and one update by 32.15 | Installing, updating and removing, now with two programs to wait for |

TDD 8.19 (a file opened while the application is in front) has no entry in MANUAL-TEST. It gets one
first.

### New entries for the Manager

- **It took part.** The log of each launch above shows the Manager handled it, except for
  `--new-instance`, `--help` and `--version`. Without this, a launch that falls back to starting an
  editor directly would hide a Manager that never worked.
- **Killed or frozen**: sessions carry on, the next launch opens its file once, and a new Manager
  finds every session.
- **Two launches at the same moment with no Manager running**: one Manager, and both files open.
  Repeated many times, since one pass proves little.
- **The last session closes**: the Manager ends too, and a launch made at that moment still opens.
- **A copy from before the split is still running**: its windows and unsaved text are safe, and a
  launch still opens its file.
- **Terminal launches**: relative paths, the current folder and environment variables reach the
  editor.
- **Out of sight**: one icon in the taskbar or Dock, grouped and pinned as before.

### Cost

Time from launch to a usable window, median of 20, on the same machine for both builds. The limits
are 100 ms slower, and 10 MB more memory with one session.

### Everyday use

The operator uses the split build for a few hours of ordinary work, because focus and timing faults
tend to show there first.

### To pass

Every entry gives the same result as before or has an explained difference, on all three platforms,
the cost is within its limits, and everyday use raised nothing.

## Architecture

![Sessions architecture: every launch goes to one Manager process, which starts or brings forward one editor process for each open session and exchanges messages with it; the Manager uses the updater and sessions crates, the editor uses the sessions and fetch crates, and the updater uses fetch. All of them use the support crate.](sessions-overview.svg)

**Changed**

| Component | Change |
|---|---|
| `src/app/mod.rs`, the manual page, `README.md`, `packaging/linux/` | The help and guides say that `--instance` names a session |
| `src/instance.rs` | **Responsibility grows.** The current name can change, in one place and only through Save As or a rename. Spaces, hyphens and underscores are allowed, and each name maps to its own folder and ID |
| `src/main.rs`, `src/lib.rs` | Become the editor's entry point. What decides between launches moves to the Manager |
| `src/app/handoff.rs`, `src/platform/linux/handoff.rs`, `src/platform/win32/handoff.rs` | A launch hands over to the Manager, and the Manager to an editor |
| `src/platform/win32/foreground.rs` | Passes on the right to the front at both steps, and withdraws a name that was given up |
| `src/platform/mac/single_instance.rs` | Our own lock and socket: take the new pair before dropping the old, and carry the new messages |
| `src/session/statedir.rs`, `src/session/mod.rs` | Already look the folder up each time, so they follow the name. The session file gains the name as typed |
| `src/session/lent.rs` | Its lock on a borrowed session joins the new "this session is open" lock. It stays for `--new-instance` |
| `src/window/swap.rs`, `src/swapfile/` | Finish any write under way, then move the unsaved work to the new folder |
| `src/forensics/` | The log and the crash report path are opened once at startup; both must be re-pointed. The path must stay safe to read while the process is crashing |
| `src/spell/ignore.rs`, `src/app/spellmenu.rs`, `src/winstate/decisions.rs` | Ignored words are copied to the new session; the label and the titles that show its name are refreshed |
| `src/forensics/`, `src/logging.rs`, `src/atomic_io.rs`, `src/strbound.rs` | Become the crate `support` in stage 1. What only an editor can report, such as its windows, is handed in by the editor |
| `src/fetch.rs`, `src/fetch/` | Become the crate `fetch` in stage 1 |
| `src/update/`, `src/platform/update.rs` and its Windows and macOS halves | Become the crate `updater` in stage 1. It is given its folder, session name and limits, and reads none of the application's own |
| `src/app/update.rs` | Stage 3: checking, the answer, the download and the installation move to the Manager; the notice and the Help menu items stay in the editor |
| `src/app/menubar.rs`, `src/app/setup.rs` | The Sessions menu and its commands |
| `packaging/` | Two programs on every platform. Launchers and file associations keep naming `scribobulate` |

**New**

| Component | Responsibility |
|---|---|
| `manager/` (crate) | The Manager: receives launches, starts editors, brings them forward, checks for updates, and quits with the last session |
| `manager/src/window.rs` | Its window: the list, and add, rename and delete |
| `sessions/src/store.rs` | The sessions on disk: list, whether open, create, rename, delete, replace. Used by the menu, Save As and the Manager |
| `src/sessions/rebind.rs` | Save As's five steps, in order, and undoing them on failure |
| `sessions/src/messages.rs` | What one process may ask another: open these files, come forward, take another name, close, show this notice. A request carries a time limit |
| `sessions/src/identity.rs` | Claiming and giving up names while running; the only place that knows how each platform does it |

**Retired**: nothing. `--instance NAME` keeps working, so existing launchers do too.

A launch reaches the Manager, which asks `store` which session is meant and `identity` whether it is
open, then starts an editor or sends it a message. `rebind` runs in the editor and uses the same
two. The Manager never edits an open session's files.

`manager` depends on `updater` and `sessions`, and the editor on `sessions` and `fetch`. All of them may use `support`, which uses none of them. Neither program's
crate depends on the other, and a check in the pipeline refuses a change that makes one do so.

## Proposed TDD Rubrics

A new section, 33, Sessions. TDD 8.10 and 8.11 change with the name rules, and 8.16 changes because a
name can now arrive while running.

### 33.1 Sessions stay out of the way
- **Given** someone who has never used the Sessions menu
- **When** they start, use and close the application
- **Then** nothing asks about sessions, and their windows, titles and files are as they were without the feature

### 33.2 New gives a blank everyday session
- **Given** the everyday session, with any documents open
- **When** the user chooses Sessions ▸ New
- **Then** it asks about unsaved changes as closing does, and ends with one blank window
- **And** cancelling leaves every window and document as it was

### 33.3 New in a named session clears nothing
- **Given** a named session, whether or not the everyday session is open
- **When** the user chooses Sessions ▸ New
- **Then** the everyday session comes forward with the windows it has or remembers, and the named session stays as it is

### 33.4 Save As turns the running copy into the named session
- **Given** any running session, with or without unsaved changes
- **When** the user saves it under a name no session has
- **Then** the same windows stay open with their text, unsaved changes and undo history, and their titles show the new name
- **And** launches for the new name reach this copy, launches for its old name do not, and it can be saved under another name again

### 33.5 Save As never replaces an open session
- **Given** a session with the chosen name is open in another process, even one that is not responding
- **When** the user saves under that name
- **Then** an error says that session is open, and neither session changes

### 33.6 Replacing a closed session is confirmed
- **Given** a closed session with the chosen name
- **When** the user saves under that name
- **Then** they are asked first, and told if that session holds recoverable unsaved work
- **And** declining changes nothing

### 33.7 A failed Save As changes nothing
- **Given** the new session cannot be written, for whatever reason
- **When** the user saves under its name
- **Then** an error says why, and the running copy is still the session it was, with its unsaved work still protected

### 33.8 The old session keeps the right things
- **Given** a session that is saved under a new name
- **When** the old one is next opened
- **Then** the everyday session opens blank, and a named one opens the windows it had at that moment
- **And** neither offers unsaved work that went to the new session

### 33.9 A crash after Save As belongs to the new session
- **Given** a copy that was saved under a new name
- **When** it crashes with unsaved work
- **Then** the new session offers that work and reports the crash, and the old one does neither

### 33.10 The Manager's window lists the sessions
- **Given** any number of named sessions, however they were created
- **When** the user chooses Sessions ▸ Manage
- **Then** the Manager's window lists each by name and says which are open; choosing it again brings that window forward
- **And** opening a session starts it, or brings it forward if it is already open

### 33.11 The Manager adds, renames and deletes sessions
- **Given** the Manager's window
- **When** the user adds, renames or deletes a session
- **Then** the change is there at once and is kept, and a name already in use or not allowed is refused with the reason
- **And** deleting asks first, mentions any recoverable unsaved work, and never touches the documents themselves
- **And** renaming an open session changes it where it runs, as Save As would, without moving anything to a second session

### 33.11a Deleting an open session closes it first
- **Given** a session that is open
- **When** the user deletes it in the Manager and confirms
- **Then** it closes, asking about unsaved documents as Quit does, and only then is it deleted
- **And** if the user cancels, or the session does not answer, it stays as it was, open and undeleted, and the Manager says so

### 33.12 The menu opens a session directly
- **Given** at least one session besides the running one
- **When** the user opens Sessions ▸ Open
- **Then** the sessions are listed, and choosing one starts it or brings it forward

### 33.13 Names that look different are different
- **Given** two allowed names that differ in more than capitals
- **When** each is used for a session
- **Then** they are two sessions, whatever the platform

### 33.14 Application-wide answers are asked once
- **Given** the user has answered the question about automatic update checks in any session
- **When** any other session runs
- **Then** the question is not asked again, and the same answer applies

### 33.15 Existing ways of starting it still work
- **Given** any command, launcher, script or file association that started the application before the Manager existed
- **When** it is used
- **Then** it does what it did: the same session, the same documents, the same switches answered

### 33.15a The command line says that an instance is a session
- **Given** someone who knows sessions only from the menu
- **When** they read the command-line help, or a message refusing a name they gave
- **Then** it says that `--instance` takes the name of a session, and that `--new-instance` does not make one
- **And** neither switch is reported as outdated

### 33.16 A file goes to the everyday session, wherever it is opened from
- **Given** any sessions running, started in any order
- **When** a document is opened from the desktop's file manager without naming a session
- **Then** it opens in the everyday session, started if need be, and that window comes to the front

### 33.17 An editor starts with its launch's surroundings
- **Given** a launch from a terminal or launcher with its own environment and current folder
- **When** the Manager starts a session for it
- **Then** the session behaves as if that launch had started it directly

### 33.18 Losing the Manager loses nothing
- **Given** open sessions, and a Manager that crashed, was ended or does not answer
- **When** the user goes on working, or launches the application again
- **Then** every session works as before, the launch opens what it asked for, and a new Manager finds every open session

### 33.19 The Manager is not noticed
- **Given** any session open
- **When** the user looks at the taskbar, Dock or application switcher
- **Then** the Manager appears there only while its window is open, and it ends when the last session closes

### 33.20 Updates are handled once for all sessions
- **Given** any number of open sessions
- **When** a check is due, a newer version is found, or the user updates
- **Then** there is one check, one notice and one installation, whichever sessions are open
- **And** a choice about updates made in one session holds at once in all of them

### 33.21 An update brings back every session that was open
- **Given** several open sessions, some with unsaved documents
- **When** the user updates from any of them
- **Then** each asks about its unsaved documents, and once all have been answered the update is installed and exactly the sessions that were open return with their windows
- **And** cancelling in any one, or a session that does not answer, leaves every session open and nothing installed

## Technical details preserved

**Run on Linux** (GTK 4.6.9, GLib 2.72.4, X11) **and Windows 10** (GTK 4.24.1, GLib 2.90.1), in
one Rust test with gtk4-rs 0.10, with the same results:

- A plain `gio::Application` registered under the new ID, in a process whose
  `gtk::Application` runs under the old one, receives `open` and can hand it to the first.
- If another process holds the ID, `register` succeeds and `is_remote` is true. The first
  application is unaffected.
- GLib has no call to give up a name, but asking the bus for `ReleaseName` on the application's
  own connection works. A launch for the old ID then starts its own process.
- `RequestName` for the old ID takes it back, and launches reach the original object again.
- A second process that registers the session's ID as a launcher can activate an action
  on it. An action that renames the session took effect in 5 to 6 ms, and refused a name in use. macOS does it over our own socket.
  An action returns no answer, so the sender checks that the same process now owns the new name.
- A session that was frozen when asked renames itself once it wakes, after the sender has given up
  (run on macOS). The request needs a time limit that the session itself checks.
- `g_application_set_application_id` fails an assertion once registered (Linux only).

**Run on Windows alone**: closing the old published-process handle and publishing under the new ID
leaves the old ID finding nothing and the new one finding this process. A launch that is looking
the old one up at that moment can keep it alive briefly.

**What an idle Manager costs**, measured differently on each platform, so compare down, not across:

| Idle process | Linux | Windows | macOS |
|---|---|---|---|
| Only waits for requests | 2 MB | 8 MB | 3 MB, or 8 MB to receive files from Finder |
| With GTK started, ready to show a window | 32 MB | 13 MB | 10 MB |

**Known limits and unknowns**

- **GLib on Windows reads the real command line**, not the arguments the application passes it.
  A process that starts a session must put the switches on its command line.
- **Taskbar grouping**: a window keeps the program identity it was created with, so windows may
  stay grouped under the old session until the next start. On X11 those properties can be
  changed on an open window; whether KDE then regroups it is untested.
- **macOS** (27.3.1, GTK 4.24.1): the same swap works on our own lock and socket, both ways,
  including the refusal. The step that takes a new name must not use the code a launch uses,
  which hands over to the holder instead of refusing. A launch arriving during the swap itself,
  and renaming from or to the everyday session, have not been run.
- **Windows**: run with the development GTK, not an installed build.
- **A separate copy does not hold its session's name**, so checking the name alone can call an
  open session closed. The folder lock has to be checked too.
- **Launchers made by `install.sh --instance`** name their session. After a rename or delete,
  the old launcher would start a new empty session. One that redirects the state folder
  points at a session the Manager cannot see.
