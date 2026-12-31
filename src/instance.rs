//! Named instances on the command line: `--instance NAME` (TDD 8.9–8.17).
//!
//! What a name may be and everything derived from one (application ID, state folder,
//! program name, title suffix) is the `sessions` crate's (`sessions::name`). Here is only
//! how a launch says which session it is.
//!
//! The name is decided from raw argv before the application registers (GTK4Rs/AP-17) and
//! before logging starts, because the persistent log and the crash reports live in the
//! state folder and must land in the session's own.

use std::fmt;

use sessions::{NameError, SessionName};

/// The command-line switch. Also accepted as `--instance=NAME`.
pub(crate) const SWITCH: &str = sessions::manager::INSTANCE_SWITCH;

/// Why the command line's instance switch was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ArgError {
    MissingName,
    Repeated,
    Invalid { raw: String, why: NameError },
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingName => write!(f, "{SWITCH} needs a name, e.g. {SWITCH} work"),
            Self::Repeated => write!(f, "{SWITCH} was given more than once"),
            Self::Invalid { raw, why } => {
                write!(f, "the instance name {raw:?} is refused: {why}")
            }
        }
    }
}

/// Take the instance switch out of argv.
///
/// Returns the name (`None` for the default instance) and argv without the switch and
/// its value, so what reaches `HANDLES_OPEN` is file paths only. A bare `--` ends
/// option parsing, as for every other switch (`app::carries_option_argument`): after
/// it, `--instance` is a file name. `argv[0]` is the program and is never examined.
pub(crate) fn instance_argv(
    args: Vec<String>,
) -> Result<(Option<SessionName>, Vec<String>), ArgError> {
    let mut name = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut iter = args.into_iter();
    rest.extend(iter.next());
    let prefixed = format!("{SWITCH}=");
    while let Some(arg) = iter.next() {
        let raw = if arg == "--" {
            rest.push(arg);
            rest.extend(iter.by_ref());
            break;
        } else if arg == SWITCH {
            iter.next().ok_or(ArgError::MissingName)?
        } else if let Some(value) = arg.strip_prefix(&prefixed) {
            value.to_owned()
        } else {
            rest.push(arg);
            continue;
        };
        if name.is_some() {
            return Err(ArgError::Repeated);
        }
        let parsed = SessionName::parse(&raw).map_err(|why| ArgError::Invalid { raw, why })?;
        name = Some(parsed);
    }
    Ok((name, rest))
}

#[cfg(test)]
mod tests;
