# Plan: Sessions
> **Status**: In progress. Stages 1 and 2, the foundation and the split into a Manager and editors, are on `master`. Stage 3, updates in the Manager, is built, reviewed and driven on all three platforms on `feature/sessions-updates`; it is merged once its pipeline run is green. Next: [updating a copy that runs as administrator](#after-stage-3-updating-a-copy-that-runs-as-administrator-on-windows), and stage 4, the Sessions menu, both being built; then stage 5, the Manager's window, not begun. It is blocked on nothing. Before the next release two things of stage 3 need a person: a real download on macOS (MANUAL-TEST 26.8) and an update for all users on Windows (MANUAL-TEST 32.15). Read [How stage 3 works](#-how-stage-3-works), [the security rules](#security-judged-again-for-stage-3), then [Architecture](#architecture).
>
> **Branches**: stage 3 is `feature/sessions-updates` on GitHub and `feature/sessions-updates-2` in the local worktree `Scrib-Sessions`, the same commits. `backup-sessions-updates-prefold` (local) is stage 3 before its commits were folded; it is not to be merged, and is deleted once stage 3 is on `master`. On top of stage 3, all local: `feature/sessions-elevated` (worktree `Scrib-Elevated`; the Windows seat's half comes as `windows/sessions-elevated`), and stage 4 in two halves, `feature/sessions-menu` (`Scrib-SessMenu`) and `feature/sessions-saveas` (`Scrib-SaveAs`). `bug/issue-batch-12` (local, worktree `Scrib-Master`) is separate work that also starts from `master`.
>
> **Date/Time**: 2026-12-30 23:53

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
- **Editor**: the process named `scribobulate`, which has the windows. There is one for each open
  session. It is what every launch starts, as before.
- **Manager**: the process named `scrib-manager`, one for all sessions. It is the one authority for updates
  and for managing sessions, and shows the window that lists them.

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

### ✅ One resident Manager, beside the editors

A launch starts `scribobulate`, the editor, which finds its session's running copy or becomes it, by the rules
that hold today. An editor that has a session open starts a Manager if none is running, and its windows
do not wait for that. The Manager quits with the last session. It leaves GTK alone until its window is wanted, which keeps it to
between 2 and 8 MB.

One process then owns the update answer and knows which sessions are open.

**The Manager never depends on an editor's life.** It starts detached, not as an editor's child in any
sense the system acts on (process group, terminal, job object). Deleting a session from the Manager ends that
session's editor, and must not end the Manager, whichever editor started it. One exception: where the
system is told to end everything a launch started, as stopping a systemd scope does, a Manager started
by an editor of that launch ends with it, and the next launch starts another.

**It learns that a session ended from that session's lock**, by waiting for it, which the system ends
however the session ends. It looks at every lock again before it quits. If waiting proves
unsound on a platform, it looks once a second instead.

**It is reached by a private lock and socket** (on Windows a lock and a pipe), not by the session bus, so
it works where there is no bus and stays small. The lock is in the state folder whose sessions it
watches, so that there is one Manager for each folder whatever runtime folder a launch names. An
idle Manager wakes once a second to stay reachable: its socket on Linux and macOS, its record on Windows.
Measured on macOS at 7 ms of processor time a minute; not measured on Windows.

Rejected: a Manager that every launch reaches first and that starts the editors. It would have to pass on
each launch's terminal, folder, environment, exit status and right to come to the front; the editor
would need another name; and pinned icons, the Dock and the installers would see a different program.

### ✅ An editor goes on without its Manager

**When the Manager is gone, every session stays open, and what needs the Manager is switched off.** That is
updates now, and the session commands from stage 4 on. The editor edits, saves and quits as before. It
is switched off for the life of that process: nothing starts another Manager for it, and it joins none
that a later launch starts. Whether a lost Manager is ever started again is left open.

- **No Manager to be had.** An editor that cannot join one within 30 seconds of first asking for one goes
  on in the same way.
- **The status bar says so briefly**, in every window of the session, as soon as the connection's end is seen or
  the 30 seconds are over. No dialog and no notice.
- **One place.** Everything that needs the Manager is switched off by one function of the editor. A new
  command that needs it is added there.
- **An update under way is off.** Frozen windows take input again at once, and what the reader discarded
  for the update is unsaved text again.
- **Nothing is installed around such a session.** A Manager started by a later launch sees that it is open
  by its lock, and refuses an update while it is.
- **On macOS** a new version counts as started once its Manager answers, or once its editor has given
  up waiting for one. One that ends before either brings the previous version back.
- **Every quit tells the Manager first, and waits for no answer.** The Manager holds nothing up. An editor
  whose connection ends without that word has crashed. Only its own session is affected.
- **A frozen Manager is not a missing one.** Editors carry on, and nothing waits for it. Accepted: what an
  editor tells it fills the connection after some hundreds of lines, which that editor takes for the
  Manager's end. So does one held for about a minute during a download, which takes no more
  progress lines.
- **An editor without its session's lock** depends on no Manager.
- **An upgrade under open sessions** leaves the old Manager until the last session closes, and a newer
  editor joins it. So what the two say to each other may grow, and what is there keeps its meaning.
- **Nobody can ask the Manager to leave while a session is open.** Otherwise any program could switch
  updates off with one word.
- **A copy started with `--new-instance`** depends on no Manager.

Rejected: closing every session with the Manager. It has one way of running fewer, but a fault in a
helper then takes the reader's windows. Rejected too: editors that start another Manager and tell it what they
missed, as stage 2 began to. That has to be built, tested and kept right for a case that means
something is seriously wrong anyway.

### ✅ The editor stays `scribobulate`, the Manager is `scrib-manager`

Every existing command, launcher, pinned icon, file association and script already says `scribobulate`, and goes on
meaning the program with the windows.

### ✅ How it was started decides which session gets a file

Started without a name, as Finder does when a document is opened, the file goes to the everyday session. Started with
`--instance Work`, by whatever means, it goes to Work.

macOS needs help with the first. It gives a file opened from Finder to whichever copy is already running and
has run longest (measured), whatever that copy's session. So a named session's editor that is handed a
document while running passes it to the everyday session, starting it if need be, as a launch of its own
would. The documents that come with its own start belong
to the name it was started with, and stay. They arrive as an event, not as arguments, so a start that will hand
over to a running copy reads them first (`src/platform/mac/launchevents.rs`).

### ✅ The Manager is a crate of its own

It is a separate crate in the workspace and cannot use the editor's code, nor the editor the
Manager's. The compiler then enforces what the design promises: the Manager stays small, a fault in
the editor's code cannot reach it, and the two share only what is named below.

| Crate | Holds | Used by |
|---|---|---|
| `manager` | The program `scrib-manager`: which sessions are open, its window, when to check for updates | nobody |
| `updater` | Checking, verifying, downloading, installing. No GTK | the Manager |
| `sessions` | Names, folders, locks, and the messages between the two programs. No GTK | both |
| `fetch` | Fetching over the network. No GTK | `updater`, and the editor for images |
| `support` | Logging, crash reports, writing a file safely, bounded text. No GTK | all of them |
| `scribobulate` (as now) | The program `scribobulate`, the editor | nobody |

**Nothing is copied between crates.** Code that both programs need moves into a shared crate, in the
change that first needs it twice.

`support`, `fetch` and `updater` move out first, in stage 1, with nothing changed in what they do. They wait
until auto-update is finished, so that no branch is moved under anybody's work.

### ✅ The editor's windows still say "Scribobulate"

The title, taskbar, Dock and macOS menu bar show "Scribobulate", since a file name there would look
like a different application. So does the Manager's window, once there is one; `scrib-manager` appears only
in process lists such as the task manager.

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
- **The Manager is replaced too.** Its last act is to tell the installer to go on, and the first editor of the
  new version starts the new Manager.

### ✅ An update restarts every session that was open

One click updates everything, and each session that was open comes back with its windows. All of them
ask about unsaved documents before any of them closes, and cancelling in one cancels the update
for all. A session that has agreed is frozen until it closes or the update is called off, so that nothing
is typed into it that nobody would be asked about. No old editor is left running on new files, which could fail when a version brings a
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
the Manager asks the system who is there. So what it knows cannot differ from what is so.

**Save As** happens in the editor, which takes its new name by approach 1. A failure at any step
before 4 leaves everything as it was:

1. Claim the new name and lock its folder. If either is taken, say so and stop.
2. If a closed session has that name, ask before replacing it.
3. Write the session into the new folder: windows, unsaved work and ignored words.
4. Switch the process to the new name, and give up the old one.
5. Update the titles, remove the unsaved work from the old folder, and settle what the old
   session keeps.

**What the Manager has to get right**

- **Surroundings.** It keeps nothing of the launch it was started from: no terminal, open files, folder,
  environment secrets passed on, or activation token.
- **Focus.** When it brings a session forward it passes on the right to do so. Windows: works if passed
  on, never if not. macOS: worked every time, not promised. Linux: untested.
- **Installers.** Installing, updating and removing wait for the application by the name of its one
  program and of the session bus it starts. They have to know both programs from stage 2 on, and
  the Manager may outlive the last window. The updates section of TDD (previous version kept, nothing
  left running in the way, no other program touched, no work lost) holds unchanged for the two
  together.
- **Its own update.** After an update the new Manager starts the sessions, so old and new never mix.
- **Not answering.** An editor's windows never wait for it, and one that is frozen costs a launch nothing.
- **Its name** is `com.extollit.scribobulate.session-manager`. No session's ID can equal it, since a session's
  key holds no hyphen. Editors keep the IDs they have, so a copy from before the split is still found.
- **Notices.** It has no window of its own to show one in, so it asks a session to.
- **macOS packaging.** It is a small background application inside ours, with an identifier of its own, started
  through macOS (`open`) and not by the editor itself. Started directly, it keeps the Dock showing
  Scribobulate as running after the editor has quit; and as a bare program in our bundle that uses macOS's
  application services it is taken for Scribobulate, and a file opened from Finder is lost (all measured).
- **An update replaces it.** The Manager that installs an update ends once every session has closed, and the
  new version's first editor starts the new one.

`--new-instance` leaves the Manager out of it, since it exists to run
a development build beside the installed one. `--help` and `--version` are answered on the spot.

The QA reviewer verifies every stage before it is merged, and its blocking findings are fixed first.

Build it in five stages:

1. ✅ **Foundation**: the shared crates are moved out, names can change while running, and a session
   can tell it is open. On `master`.
2. ✅ **The split**: Manager and editor, with nothing new to see. Every launch rule from before still holds.
   On `master`. Its manual checks are in [MANUAL-TEST.md](../tests/MANUAL-TEST.md), section 33.
3. **Updates move to the Manager**, before anything new is added. Built on `feature/sessions-updates`. After it,
   on its own: [updating a copy that runs as administrator](#after-stage-3-updating-a-copy-that-runs-as-administrator-on-windows).
4. **The Sessions menu**: New, Open and Save As.
5. **The Manager's window.**

**The limits stage 2 was accepted under still hold**: at most 100 ms slower to start than one process, and
10 MB more memory. That is the Manager's own memory; pages it shares with other programs do not count.

## Architecture

![Sessions architecture: every launch starts an editor process, one for each open session; the editors make sure that one separate Manager process runs, which watches their locks and exchanges messages with them; the Manager uses the updater and sessions crates, the editor uses the sessions and fetch crates, and the updater uses fetch. All of them use the support crate.](sessions-overview.svg)

**Changed**

| Component | Change |
|---|---|
| `src/app/mod.rs`, the manual page, `README.md`, `packaging/linux/` | The help and guides say that `--instance` names a session |
| `src/instance.rs` | **Responsibility grows.** The current name can change, in one place and only through Save As or a rename. Spaces, hyphens and underscores are allowed, and each name maps to its own folder and ID |
| `src/main.rs`, `src/lib.rs` | Stay the editor's entry point, and how a launch reaches a running copy stays as it is. An editor that opens a session sees that a Manager runs |
| `src/platform/win32/foreground.rs` | Passes on the right to the front at both steps, and withdraws a name that was given up |
| `src/platform/mac/single_instance.rs` | Our own lock and socket: take the new pair before dropping the old, and carry the new messages. A named session passes Finder's files to the everyday one |
| `src/session/statedir.rs`, `src/session/mod.rs` | Already look the folder up each time, so they follow the name. The session file gains the name as typed |
| `src/session/lent.rs` | Its lock on a borrowed session joins the new "this session is open" lock. It stays for `--new-instance` |
| `src/window/swap.rs`, `src/swapfile/` | Finish any write under way, then move the unsaved work to the new folder |
| `src/forensics/` | The log and the crash report path are opened once at startup; both must be re-pointed. The path must stay safe to read while the process is crashing |
| `src/spell/ignore.rs`, `src/app/spellmenu.rs`, `src/winstate/decisions.rs` | Ignored words are copied to the new session; the label and the titles that show its name are refreshed |
| `src/forensics/`, `src/logging.rs`, `src/atomic_io.rs`, `src/strbound.rs` | Become the crate `support` in stage 1. What only an editor can report, such as its windows, is handed in by the editor |
| `src/fetch.rs`, `src/fetch/` | Become the crate `fetch` in stage 1 |
| `src/update/`, `src/platform/update.rs` and its Windows and macOS halves | Become the crate `updater` in stage 1. It is given its folder, session name and limits, and reads none of the application's own |
| `src/app/update.rs` | Stage 3: checking, the answer, the download and the installation move to the Manager; the notice and the Help menu items stay in the editor. `without_a_manager` is the one place that switches off what needs a Manager; the Sessions menu's commands join it in stage 4 |
| `src/app/menubar.rs`, `src/app/setup.rs` | The Sessions menu and its commands |
| `packaging/` | A second program, `scrib-manager`, on every platform, beside `scribobulate`. Nothing the user starts changes |

**New**

| Component | Responsibility |
|---|---|
| `manager/` (crate) | The Manager: watches the open sessions, later starts and brings them forward from its window, checks for updates, and quits with the last session |
| `manager/src/editors.rs` | Stage 3: the editors that are connected, which was last in front, and asking them all something and gathering the answers |
| `manager/src/updates.rs`, `manager/src/record.rs` | Stage 3: when to check and what to announce; and the record of the answers in a file of the Manager's |
| `manager/src/updating.rs`, `manager/src/restart.rs` | Stage 3: the one update, from the download to every session closed; and the list of sessions to open again after it |
| `src/app/managerlink.rs` | Stage 3: the editor's end of the connection. Hands what arrives to `src/app/update.rs` on the main thread, and says when the editor is to go on without a Manager |
| `src/app/updateclose.rs` | Stage 3: this editor's part in an update: the steps it shows, the questions about unsaved documents, freezing, and closing |
| `manager/src/window.rs` | Its window: the list, and add, rename and delete |
| `sessions/src/store.rs` | The sessions on disk: list, whether open, create, rename, delete, replace. Used by the menu, Save As and the Manager |
| `src/sessions/rebind.rs` | Save As's five steps, in order, and undoing them on failure |
| `sessions/src/messages.rs` | What the two programs say to each other, as a closed set of values with one spelling each, and the connection that carries it. A request carries a time limit |
| `sessions/src/identity.rs` | Claiming and giving up names while running; the only place that knows how each platform does it |

**Retired**: nothing. `--instance NAME` keeps working, so existing launchers do too.

A launch is an editor: it hands over to its session's running copy, or becomes it and sees that a Manager
runs. The Manager asks `store` and `lock` which sessions are open, and sends an editor
a message when something is wanted of it. `rebind` runs in the editor and uses the same
two. The Manager never edits an open session's files.

`manager` depends on `updater` and `sessions`, and the editor on `sessions` and `fetch`. All of them may use `support`, which uses none of them. Neither program's
crate depends on the other, and a check in the pipeline refuses a change that makes one do so.

## ✅ How stage 3 works

- **One connection from each editor.** An editor that holds its session opens a connection to the
  Manager and keeps it. News goes one way over it and the reader's answers the other. The Manager
  never looks an editor up by name, and either side sees at once that the other has gone. An editor
  that loses it [goes on without](#-an-editor-goes-on-without-its-manager).
- **One record.** What `[updates]` in each session file holds moves to one file of the Manager's. The
  first Manager to find none takes the everyday session's. No answer is kept anywhere else.
- **One notice**, in the session whose window was last in front.
- **An update** is `updater::Update`, driven by the Manager. Once the installer is ready, the
  editors ask about their unsaved documents one after the other, the one where the update was chosen
  first, and close nothing: questions of several sessions at once would cover each other. One that is
  done says so and freezes: its windows take no input and say why. Only when all have agreed does the Manager tell them to close. One
  refusal, one that does not answer, one that crashes, or one that is open but not connected calls it
  off for all, and thaws them. The last is looked for before the download too: a session that is only
  starting has 30 seconds to join, and one that goes on without a Manager has to be closed first. Cancel is offered in the session where the update was chosen
  until the sessions are told to close. A session whose reader quits it takes its answer back, saying that
  it is asking again, so that none closes while the quit asks. Once it has quit it is simply closed, unless
  the update was chosen there.
- **The Manager leaves for an update only once every editor has ended.** An installer run by hand, on
  Windows, waits until no session is open, as it always did, and may then ask the Manager to end.
- **An editor may run another version than the Manager**, after an upgrade under open sessions. The answer to
  a check carries the version found, and each editor compares it with its own.
- **Coming back.** Before it tells any to close, the Manager writes down every open session, and closes
  none if it cannot. The installer starts the session where the update was chosen, as it does now, and
  the new Manager removes the list and starts the others, behind that one. So the installers' own way of
  restarting, and of going back to the old version, stays as it is. A calling off removes the list and
  starts again whatever closed, also a session that closes only afterwards; one its reader quit stays
  closed. Should the Manager die while sessions close, the list is there for the next launch, for an hour,
  a session its reader quit meanwhile included. Where the new version's Manager cannot run, only the
  session where the update was chosen comes back by itself.

A copy started with `--new-instance` starts no Manager and is asked nothing. Its Check for Updates asks a
Manager if one runs, and is a failed check with a link to the release page if none does.

**What is said over the connection.** One line each, at most 256 bytes, of fixed words, versions and
numbers; a line that is not understood is dropped, and logged once.

| From | Says |
|---|---|
| Editor | which session it is, by its name as typed, or that it is a separate copy; that a window of it came to the front; check; automatic checks on or off; the question was on screen; skip this version; the notice about this version was put away; update to this version; cancel; quitting; asking; ready to close; not closing |
| Manager | the standing answer about automatic checks; the notice to show, by kind, with its version, sizes, step or reason; that a check failed quietly; take down the notice about this version; answers about unsaved documents are awaited; ask about unsaved documents; close; go on as before |

A reason is one of a fixed list. The Manager's log has the details.

### After stage 3: updating a copy that runs as administrator on Windows

**Decided, not built.** Until then such a copy offers the release page. It is to install the update like any
other, but nothing is started afterwards: Setup says in a message that the update is in and that
Scribobulate can be opened again. The reason is what an elevated Setup starts: it has no ordinary user to hand
back to, so every session, also those opened normally, would come back with administrator rights and
nobody asked. The list of sessions stays, so that the reader's own start brings them back with the
rights of that start.

An ordinary editor may not start an update that an elevated Manager would install: Windows would not
prompt, so an ordinary program could set off an installation with administrator rights unasked. The
Manager refuses the request, and that editor offers the release page.

**Design** (on `feature/sessions-elevated`: the shared half is built, TDD 33.22 to 33.24; the Windows half and the
security review are not done)

- **Windows says which editor is elevated, not the editor.** An ordinary program can pose as an editor, so
  no message carries it. Editors open the pipe at identification level, by which the Manager may learn who
  they are and do nothing as them. After the join line it impersonates the caller, reads whether that token
  is elevated, and reverts. Whatever cannot be read counts as ordinary. A process ID is not
  enough: it can be reused, and a pipe can be handed on. The shared code sees `Editor::is_elevated()`, false
  on Linux and macOS.
- **Whether the Manager is elevated** is `Platform::is_elevated()` of `updater`, false on Linux and macOS.
  `can_update_itself` no longer refuses an elevated copy.
- **Who may update.** Under an elevated Manager only an elevated editor is offered the update, and a request
  from any other is refused whatever it was shown. An ordinary editor is shown the version as available on
  its release page. An ordinary Manager is as before, whoever asks.
- **What the notice offers** the elevated editor: "Update and Close", and that Scribobulate closes and has to
  be opened again once the installer says that it is done. The last step says "Every session closes".
- **Setup** gets `/SCRIBNOSTART=1`, from an elevated Manager only. With it an elevated Setup is
  accepted without an ordinary one before it, starts nothing whatever comes of the update, and says how it ended in a message. Without it
  every rule stands as it is, and an ordinary Setup given it refuses. No log is written.
- **The list of sessions stays** when Setup is done, and holds every session, the one where the update was
  chosen too. It does not say which were elevated: whoever opens Scribobulate within the hour gets them all
  with the rights of that start. Accepted: that also holds where an elevated Manager was lost while sessions
  closed, since the start that brings them back is again the reader's own.
- **Called off after some have closed**, an elevated Manager starts again only those whose editor was
  elevated. An ordinary one stays closed, since it would come back with administrator rights, and the notice
  says that sessions have to be opened again.

It changes how an update is installed, so it has a security review of its own (POLICY). That is to judge above
all an installation for one user: an elevated Setup then writes to a folder which ordinary programs can
change. They could already change the program that runs elevated from there, so it should give them nothing
new; if the review finds otherwise, such a copy goes on offering the release page.

**Rubrics**

- *Given* a Manager and an editor that both run as administrator, *when* the reader chooses Update and Close,
  *then* the new version is installed, nothing is started, and a message says that Scribobulate can be opened
  again; opened within the hour, every session comes back with the rights of that start.
- *Given* a Manager that runs as administrator, *when* an ordinary editor, or a program posing as one, asks
  for the update, *then* nothing is downloaded or installed; an ordinary editor's notice leads to the release page.
- *Given* an update by such a Manager that is called off after sessions closed, *then* no session that was
  ordinary comes back as administrator.
- *Given* such an update whose installation fails, *then* the message says so and nothing is started.

### Slices of stage 3

1. **The connection**: `sessions/src/messages.rs` and its transport on each platform, and the Manager's side of
   it. Editors join and are counted. Nothing a user sees changes.
2. **Checks and answers**: the Manager's record, schedule and checks; the editor shows what it is told.
   `[updates]` leaves the session file.
3. **Updating**: the Manager drives the update, all sessions are asked and closed, and all come back.
4. **macOS installation**, by the Manager. Its helper waits for every editor to end, not only for its parent.

### Who starts the installer

The Manager, on both platforms. On macOS (27.3.1, ad-hoc signed test application) it could replace the bundle
around it without a prompt, and the restarted window came to the front. That Mac let an unrelated
application do the same, so it did not show what happens where macOS guards an application against others.
If it refuses there, the update fails, the old version stays, and the reader is sent to the release page.

On Windows the Manager can start the installer (measured on Windows 10): the restarted window came to the
front in every run, and the approval prompt came up the same whoever started it. Each session
passes on its right to the front as it agrees, for the next one's question, and again as it closes. Not measured:
what follows an approval for all users, and Windows 11.

## Security, judged again for stage 3

**The risk.** Another program running as the same user can pose as the Manager, or as an editor. Neither
side can tell: every proof the real one could give, such a program can read or copy. Until now that
could only keep a user without a Manager or delay a launch. From stage 3 on the Manager's word counts, and
its end switches updates off in every session.

**What it could then do**

| Posing as | It could | It could not |
|---|---|---|
| The Manager | Hide that a new version is out; announce a version that does not exist; ask sessions to close, or switch updates off by ending | Put its own words or links in our windows, install anything through us, or close a document with unsaved changes unasked |
| An editor | Change the answer about automatic checks; skip a version; start an update | Install anything but what the project signed, or close another session unasked |

Such a program can already replace the application itself where it is installed for one user, and change its
settings anywhere, so this gives it nothing it lacks.

**Other accounts.** None may be able to take the meeting place first, or it could keep every session
without updates. Nothing another account can name in advance is relied on: the place is
recorded in the user's state folder, and where the usual socket folder cannot be used the Manager
makes one under a random name (Windows: the pipe's name is random at every start). Accepted:
another account that both takes the usual folder in `/tmp` and fills `/tmp` leaves nowhere to meet; and
where two computers use one state folder at once, only one has a Manager, and an editor on the other
goes on without one unless its session is open on the first.

**The rules that keep it so**

- An editor accepts a fixed set of messages holding versions, numbers and fixed words. It writes every
  sentence and makes every address itself.
- A request to close is a Quit: unsaved documents are asked about, whoever asks.
- The installer is started only by the process that checked its signature and digest itself.
- No answer from the Manager is a failed check that says so within a limited time and offers the release
  page. It never reads as "you have the latest version".
- The Manager checks the project's signature on the very file it installs. Editors hold no key: checking
  there too would catch a false announcement of a version, and change nothing about what is installed.
- An editor running as administrator on Windows gets no rule of its own: it joins the Manager, or starts it,
  like any other. A Manager with administrator rights installs nothing and offers the release page,
  until [that is built](#after-stage-3-updating-a-copy-that-runs-as-administrator-on-windows). What another program could make such an editor do is what the table says.

**The remaining risk is accepted under these rules.** The alternative was to leave updates in each editor,
with a check, a question and an installer for every open session.

## Proposed TDD Rubrics

A new section, 33, Sessions. TDD 8.10 and 8.11 change with the name rules, and 8.16 changes because a
name can now arrive while running.

33.1, 33.15 and 33.16 to 33.19a are built: their text is in [TDD.md](TDD.md#33-sessions), section 33. What
stage 3 promises is in section 32 there: one answer for all sessions, one check, notice and
installation, and every session asked and brought back (32.2, 32.4, 32.21, 32.33, 32.34).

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

### 33.15a The command line says that an instance is a session
- **Given** someone who knows sessions only from the menu
- **When** they read the command-line help, or a message refusing a name they gave
- **Then** it says that `--instance` takes the name of a session, and that `--new-instance` does not make one
- **And** neither switch is reported as outdated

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
