//! Keymaps: which keystrokes invoke which command (TDD §28; the file format is SCHEMA § Keymap file).
//!
//! Three shipped files, `data/keymaps/{linux,windows,macos}.toml`, each bind every
//! command in that platform's own terms; the build picks one by `cfg(target_os)`
//! ([`Platform::host`]). A reader's own `keymap.toml` in the user config directory is
//! merged over it **per command** ([`resolve`]). The result is the one table the
//! binding (`setup::register_accelerators`), the menu hints, toolbar tooltips,
//! context-menu hints and the Keyboard Shortcuts window all read ([`active`]).
//!
//! This module holds **no per-command and no per-platform branches**: a platform's
//! conventions, and every exception to the shortcut rules, are lines in its keymap
//! file with the reason in a comment beside them. The only platform fact in code is
//! what `Cmd` means ([`spelling`]).
//!
//! The shipped files are compiled in with `include_str!`, not the gresource bundle,
//! so every guard test reads all three files from any host without registering
//! resources.

pub(crate) mod load;
pub(crate) mod spelling;
#[cfg(test)]
mod tests;

use crate::accel::Platform;
use std::sync::OnceLock;

/// The reader's keymap is refused above this size; the shipped files
/// are about 4 KiB.
pub(crate) const MAX_FILE_BYTES: u64 = 64 * 1024;
/// At most two shortcuts per command: the one every surface shows, and an alternate.
pub(crate) const MAX_SHORTCUTS: usize = 2;
/// How much of the reader's text a notice or log line quotes back.
const MAX_ECHO_CHARS: usize = 60;

const LINUX: &str = include_str!("../../data/keymaps/linux.toml");
const WINDOWS: &str = include_str!("../../data/keymaps/windows.toml");
const MACOS: &str = include_str!("../../data/keymaps/macos.toml");

/// The shipped keymap text for `platform`.
pub(crate) const fn shipped_text(platform: Platform) -> &'static str {
    match platform {
        Platform::Linux => LINUX,
        Platform::Windows => WINDOWS,
        Platform::Mac => MACOS,
    }
}

/// A resolved keymap: each command, in name order (one only the reader names comes last), with zero to [`MAX_SHORTCUTS`]
/// keystrokes in GTK's accelerator spelling (canonical, see [`spelling`]). The first
/// is the one every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Keymap {
    entries: Entries,
}

impl Keymap {
    /// The keystrokes bound to `command` (a detailed action name, `win.format::bold`).
    pub(crate) fn accels(&self, command: &str) -> &[String] {
        self.entries
            .iter()
            .find(|(c, _)| c == command)
            .map_or(&[], |(_, keys)| keys.as_slice())
    }

    /// The keystroke every surface shows for `command`, if it has one.
    pub(crate) fn primary(&self, command: &str) -> Option<&str> {
        self.accels(command).first().map(String::as_str)
    }

    /// Every command the keymap names, with its keystrokes, in name order. A command
    /// explicitly unbound (`[]`) is listed with none.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.entries
            .iter()
            .map(|(c, keys)| (c.as_str(), keys.as_slice()))
    }

    fn set(&mut self, command: &str, keys: Vec<String>) {
        match self.entries.iter_mut().find(|(c, _)| c == command) {
            Some((_, slot)) => *slot = keys,
            None => self.entries.push((command.to_string(), keys)),
        }
    }
}

/// Why the reader's keymap could not be read at all. Every command then keeps its
/// usual shortcut (TDD 28.5, second case).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FileError {
    /// Larger than [`MAX_FILE_BYTES`].
    TooLarge,
    /// A directory, pipe, socket or device.
    NotARegularFile,
    /// Not UTF-8.
    NotUtf8,
    /// Not TOML, or not a table of command names Carries the parser's message.
    Syntax(String),
    /// The file exists and could not be read.
    Io(String),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge => write!(f, "it is larger than {MAX_FILE_BYTES} bytes"),
            Self::NotARegularFile => f.write_str("it is not a regular file"),
            Self::NotUtf8 => f.write_str("it is not UTF-8 text"),
            Self::Syntax(why) => write!(f, "it is not a keymap: {}", echo(why)),
            Self::Io(why) => write!(f, "{}", echo(why)),
        }
    }
}

/// One entry of the reader's keymap that was not applied as written (TDD 28.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// No command has that name (renamed or removed commands land here too).
    UnknownCommand { command: String },
    /// A command name written without quotes, so TOML read its dots as nesting.
    Unquoted { name: String },
    /// The value is not a list of keystroke strings.
    NotAList { command: String },
    /// More than [`MAX_SHORTCUTS`] keystrokes.
    TooMany { command: String },
    /// A keystroke that cannot be read or may not be bound.
    BadKeystroke {
        command: String,
        text: String,
        why: spelling::KeystrokeError,
    },
    /// The reader gave one keystroke to several commands; none of those lines is
    /// applied, so each command keeps its shipped shortcuts.
    SharedInFile {
        keystroke: String,
        commands: Vec<String>,
    },
    /// The reader's binding took a keystroke another command had; that command
    /// loses it (Decisions: a reader's binding that collides wins).
    Displaced {
        keystroke: String,
        from: String,
        to: String,
    },
}

impl Problem {
    /// True when the entry was applied and only another command lost a keystroke.
    pub(crate) fn is_displacement(&self) -> bool {
        matches!(self, Self::Displaced { .. })
    }
}

/// How a problem names what it is about, for the reader of the log, who is the person
/// writing `keymap.toml`: a keystroke in that file's own spelling on `platform`
/// (`Ctrl+S`, never GTK's `<Control>s`), and a command as its menu labels it, with the
/// name the file uses beside it (`Save ("win.save")`).
pub(crate) struct Wording<'a> {
    pub(crate) platform: Platform,
    /// A command's label (`"win.save"` → `Save`), or `None` for a name no command has.
    pub(crate) label: &'a dyn Fn(&str) -> Option<String>,
}

impl Wording<'_> {
    fn keystroke(&self, accel: &str) -> String {
        echo(&spelling::to_written(accel, self.platform))
    }

    fn command(&self, name: &str) -> String {
        match (self.label)(name) {
            Some(label) => format!("{} (\"{}\")", echo(&label), echo(name)),
            None => format!("\"{}\"", echo(name)),
        }
    }
}

impl Problem {
    /// The problem as one log line, worded by `w`. Everything quoted from the
    /// reader's file is escaped ([`echo`]).
    pub(crate) fn describe(&self, w: &Wording<'_>) -> String {
        match self {
            Self::UnknownCommand { command } => {
                format!("{}: no command has that name", w.command(command))
            }
            Self::Unquoted { name } => format!(
                "\"{}\": write command names in quotes, like \"win.save\" = [\"Ctrl+S\"]",
                echo(name)
            ),
            Self::NotAList { command } => format!(
                "{}: the value must be a list of up to {MAX_SHORTCUTS} keystrokes, \
                 like [\"Ctrl+S\"]",
                w.command(command)
            ),
            Self::TooMany { command } => {
                format!(
                    "{}: more than {MAX_SHORTCUTS} shortcuts",
                    w.command(command)
                )
            }
            // The reader's own text, quoted as they wrote it: it did not parse, so it
            // has no other spelling.
            Self::BadKeystroke { command, text, why } => {
                format!("{}: \"{}\" is {why}", w.command(command), echo(text))
            }
            Self::SharedInFile {
                keystroke,
                commands,
            } => {
                let names: Vec<String> = commands.iter().map(|c| w.command(c)).collect();
                format!(
                    "{} is given to {}; none of them gets it",
                    w.keystroke(keystroke),
                    names.join(", ")
                )
            }
            Self::Displaced {
                keystroke,
                from,
                to,
            } => format!(
                "{} now invokes {} and no longer {}",
                w.keystroke(keystroke),
                w.command(to),
                w.command(from)
            ),
        }
    }
}

/// `text` made safe to quote in a notice or a log line: at most
/// [`MAX_ECHO_CHARS`] characters, with control characters, line breaks and the
/// bidirectional overrides and isolates escaped, so a crafted entry can neither forge a
/// log line nor reorder a notice's text. Callers show the result as plain text, never
/// as Pango markup.
pub(crate) fn echo(text: &str) -> String {
    let mut out = String::new();
    for (n, c) in text.chars().enumerate() {
        if n == MAX_ECHO_CHARS {
            out.push('…');
            break;
        }
        push_escaped(&mut out, c);
    }
    out
}

/// `text` with control, line-break and bidirectional-override characters escaped, and
/// nothing cut: for the keymap file's own path in the log and the Keyboard Shortcuts
/// window, which come from the environment rather than the file and would be useless
/// cut short.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        push_escaped(&mut out, c);
    }
    out
}

fn push_escaped(out: &mut String, c: char) {
    let bidi = matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    );
    if c.is_control() || bidi {
        out.extend(c.escape_unicode());
    } else {
        out.push(c);
    }
}

/// Commands with their keystrokes, as a file names them.
type Entries = Vec<(String, Vec<String>)>;

/// One keymap file read into entries, in name order. Entries that cannot be used are
/// left out and reported; the file as a whole fails only when it is not a TOML table.
fn parse(
    text: &str,
    platform: Platform,
    known: &dyn Fn(&str) -> bool,
) -> Result<(Entries, Vec<Problem>), FileError> {
    // Old Windows Notepad writes a byte-order mark; it is not part of the text.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    // `toml::Table` is a sorted map, so entries come out in name order; nothing
    // depends on file order.
    let table: toml::Table =
        toml::from_str(text).map_err(|e| FileError::Syntax(e.message().to_string()))?;

    let mut entries = Vec::new();
    let mut problems = Vec::new();
    for (command, value) in table {
        if value.is_table() {
            // `win.save = […]` unquoted is a dotted key: TOML reads it as a table
            // named `win`. Say so, rather than calling `win` an unknown command.
            problems.push(Problem::Unquoted { name: command });
            continue;
        }
        if !known(&command) {
            problems.push(Problem::UnknownCommand { command });
            continue;
        }
        let Some(list) = value.as_array() else {
            problems.push(Problem::NotAList { command });
            continue;
        };
        if list.len() > MAX_SHORTCUTS {
            problems.push(Problem::TooMany { command });
            continue;
        }
        let mut keys: Vec<String> = Vec::new();
        let mut usable = true;
        for item in list {
            let Some(text) = item.as_str() else {
                problems.push(Problem::NotAList {
                    command: command.clone(),
                });
                usable = false;
                break;
            };
            match spelling::to_gtk(text, platform) {
                Ok(k) if !keys.contains(&k) => keys.push(k),
                Ok(_) => {}
                Err(why) => {
                    problems.push(Problem::BadKeystroke {
                        command: command.clone(),
                        text: text.to_string(),
                        why,
                    });
                    usable = false;
                    break;
                }
            }
        }
        if usable {
            entries.push((command, keys));
        }
    }
    Ok((entries, problems))
}

/// The shipped keymap for `platform`. A mistake in a shipped file is a programmer
/// error the guard tests catch; at runtime it is logged and that entry is skipped.
pub(crate) fn shipped(platform: Platform) -> Keymap {
    match parse(shipped_text(platform), platform, &|_| true) {
        Ok((entries, problems)) => {
            let w = Wording {
                platform,
                label: &|_| None,
            };
            for p in &problems {
                log::error!("keymap: shipped {platform:?} keymap: {}", p.describe(&w));
            }
            Keymap { entries }
        }
        Err(e) => {
            log::error!("keymap: shipped {platform:?} keymap unreadable: {e}");
            Keymap::default()
        }
    }
}

/// What merging the reader's keymap over the shipped one produced.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) keymap: Keymap,
    pub(crate) problems: Vec<Problem>,
    /// Set when the reader's file could not be read at all.
    pub(crate) file_error: Option<FileError>,
}

/// Merge the reader's keymap text over `base`, per command: a command the reader names
/// takes the reader's shortcuts (none, for `[]`); every other command keeps its own.
/// `known` says whether a name is a real command. `user` is `None` when the reader has
/// no keymap, and `Some(Err)` when it could not be read.
pub(crate) fn resolve(
    base: &Keymap,
    user: Option<Result<String, FileError>>,
    platform: Platform,
    known: &dyn Fn(&str) -> bool,
) -> Outcome {
    let mut out = Outcome {
        keymap: base.clone(),
        ..Outcome::default()
    };
    let text = match user {
        None => return out,
        Some(Err(e)) => {
            out.file_error = Some(e);
            return out;
        }
        Some(Ok(text)) => text,
    };
    let (mut entries, mut problems) = match parse(&text, platform, known) {
        Ok(parsed) => parsed,
        Err(e) => {
            out.file_error = Some(e);
            return out;
        }
    };

    // One keystroke given to several commands in the reader's own file. There is
    // no order to break the tie, so none of them gets it.
    let mut shared: Vec<(String, Vec<String>)> = Vec::new();
    for (command, keys) in &entries {
        for k in keys {
            match shared.iter_mut().find(|(key, _)| key == k) {
                Some((_, owners)) => owners.push(command.clone()),
                None => shared.push((k.clone(), vec![command.clone()])),
            }
        }
    }
    shared.retain(|(_, owners)| owners.len() > 1);
    // Every line that gave the key away is not applied at all, like any other mistaken
    // line, so each of those commands keeps its shipped shortcuts (TDD 28.5).
    for (key, owners) in shared {
        entries.retain(|(command, _)| !owners.contains(command));
        problems.push(Problem::SharedInFile {
            keystroke: key,
            commands: owners,
        });
    }

    // The reader's bindings replace the base's, command by command; a keystroke the
    // reader gave away is taken from whichever other command had it.
    for (command, keys) in &entries {
        out.keymap.set(command, keys.clone());
    }
    for (command, keys) in &entries {
        for key in keys {
            for (other, other_keys) in &mut out.keymap.entries {
                if other != command && other_keys.contains(key) {
                    other_keys.retain(|k| k != key);
                    problems.push(Problem::Displaced {
                        keystroke: key.clone(),
                        from: other.clone(),
                        to: command.clone(),
                    });
                }
            }
        }
    }
    out.problems = problems;
    out
}

/// The notice for a keymap that was not applied at all.
pub(crate) const NOT_READ_NOTICE: &str = "Your keymap was not read; see the log.";

/// The single status-bar sentence an outcome earns, or `None` when there is
/// nothing to say. The details go to the log.
pub(crate) fn notice(outcome: &Outcome) -> Option<String> {
    // Short: the info toast ellipsizes a long sentence (measured on Windows). The
    // reason and the details are in the log.
    if outcome.file_error.is_some() {
        return Some(NOT_READ_NOTICE.to_string());
    }
    let displaced = outcome
        .problems
        .iter()
        .filter(|p| p.is_displacement())
        .count();
    // Entries not applied: one per problem, except that a keystroke shared in the
    // reader's file drops every line that named it.
    let refused: usize = outcome
        .problems
        .iter()
        .map(|p| match p {
            Problem::Displaced { .. } => 0,
            Problem::SharedInFile { commands, .. } => {
                let mut distinct = commands.clone();
                distinct.sort_unstable();
                distinct.dedup();
                distinct.len()
            }
            _ => 1,
        })
        .sum();
    let plural = |n: usize, one: &'static str, many: &'static str| if n == 1 { one } else { many };
    match (refused, displaced) {
        (0, 0) => None,
        (r, 0) => Some(format!(
            "{r} keymap {} not applied; see the log.",
            plural(r, "entry", "entries")
        )),
        (0, d) => Some(format!(
            "Keymap moved {d} {}; see the log.",
            plural(d, "shortcut", "shortcuts")
        )),
        (r, d) => Some(format!(
            "{r} keymap {} not applied, {d} moved; see the log.",
            plural(r, "entry", "entries")
        )),
    }
}

static ACTIVE: OnceLock<Keymap> = OnceLock::new();

/// The keymap in force. Until [`install`] runs (at application startup) this is the
/// shipped keymap for this platform, which is also what every test reads.
pub(crate) fn active() -> &'static Keymap {
    ACTIVE.get_or_init(|| shipped(Platform::host()))
}

/// Put `keymap` in force. Called once, at startup, before anything binds or shows a
/// shortcut; a second call, or one after a surface already read the shipped keymap,
/// is a programmer error and changes nothing.
pub(crate) fn install(keymap: Keymap) -> bool {
    match ACTIVE.set(keymap) {
        Ok(()) => true,
        // The same keymap again is harmless: a test process starts the application
        // more than once, and every start installs the one it read.
        Err(refused) if ACTIVE.get() == Some(&refused) => true,
        Err(_) => {
            log::error!("keymap: installed after another keymap was already in use; ignored");
            false
        }
    }
}

/// The keystroke every surface shows for `command`, or `""` when it has none.
pub(crate) fn primary(command: &str) -> &'static str {
    active().primary(command).unwrap_or("")
}

/// Every keystroke bound to `command`, space-separated as `GtkShortcutsShortcut`'s
/// `accelerator` property takes them, or `""` when it has none. The keyboard-shortcuts
/// window shows all of them (TDD 16.2); the menus show only [`primary`].
pub(crate) fn all(command: &str) -> String {
    active().accels(command).join(" ")
}
