//! Claiming and giving up an application ID while running: the step that lets a launch of a
//! session's new name reach the copy that now is that session.
//!
//! The shape is the same on every platform. An `Identity` is what this process answers to;
//! its `claim` takes another session's identity beside the current one, or fails and changes
//! nothing; the `Claim`'s `commit` gives up the old one, and dropping it gives the new one
//! back. A claim borrows its `Identity`, so there is never a second beside it.
//!
//! **A claimed name is served before it is committed**: a launch that reaches it in between
//! is delivered to the handler like any other, so a caller that asks the user something
//! between the two acts on such a launch in the session it still is. A name given up still
//! delivers what had already arrived for it (Linux and Windows). Only how an `Identity` is made differs, because what a platform holds differs: see
//! [`crate::platform::bus`] (Linux, Windows) and `platform::mac` (macOS).
//!
//! It does not change [`crate::current`]; the caller does, once everything else that
//! belongs to the move has succeeded.

use std::fmt;

use gio::prelude::*;
use glib::translate::ToGlibPtr;

#[cfg(not(target_os = "macos"))]
pub use crate::platform::bus::{Claim, Identity};
#[cfg(target_os = "macos")]
pub use crate::platform::mac::identity::{Claim, Identity};

/// Why an identity could not be claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimError {
    /// Another process answers to it.
    Held,
    /// It could not be asked for.
    Unavailable(String),
}

impl fmt::Display for ClaimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Held => write!(f, "another process holds that name"),
            Self::Unavailable(why) => write!(f, "the name cannot be claimed: {why}"),
        }
    }
}

impl std::error::Error for ClaimError {}

/// A remote action the application exports for its launches to ask for.
#[derive(Debug, Clone)]
pub struct RemoteAction {
    pub name: &'static str,
    pub parameter: Option<glib::VariantType>,
}

/// What a launch sent to a claimed ID.
#[derive(Debug)]
pub enum Arrival {
    Activate,
    Open {
        files: Vec<gio::File>,
        hint: String,
    },
    Action {
        name: String,
        parameter: Option<glib::Variant>,
    },
}

/// One thing that arrived, and what came with it.
#[derive(Debug)]
pub struct Delivery {
    pub arrival: Arrival,
    /// The sender's platform data, which carries its right to come to the front.
    pub platform_data: Option<glib::Variant>,
}

/// Act in `app` on what arrived under another of its IDs, as `GApplication` would have had
/// it arrived under its own: its class sees the platform data before and after.
pub fn deliver(app: &gio::Application, delivery: Delivery) {
    let Delivery {
        arrival,
        platform_data,
    } = delivery;
    let act = || match arrival {
        Arrival::Activate => app.activate(),
        Arrival::Open { files, hint } => app.open(&files, &hint),
        Arrival::Action { name, parameter } => app.activate_action(&name, parameter.as_ref()),
    };
    let Some(data) = platform_data else {
        act();
        return;
    };
    let application: *mut gio::ffi::GApplication = app.to_glib_none().0;
    // SAFETY: a live `GApplication`'s class struct begins with `GApplicationClass`; it
    // lives as long as the object.
    let class = unsafe {
        let instance = application.cast::<glib::gobject_ffi::GTypeInstance>();
        &*(*instance).g_class.cast::<gio::ffi::GApplicationClass>()
    };
    if let Some(before) = class.before_emit {
        // SAFETY: the vfunc's own contract: a live application and its platform data,
        // both borrowed for the call.
        unsafe { before(application, data.to_glib_none().0) };
    }
    act();
    if let Some(after) = class.after_emit {
        // SAFETY: as above.
        unsafe { after(application, data.to_glib_none().0) };
    }
}
