//! Linux-only plumbing that is not display-backend plumbing (that is `platform::x11`).
//!
//! | Module | Why only Linux needs it |
//! |---|---|
//! | [`automount`] | An `autofs` map mounts a remote host when a name inside it is looked up, so the image and link gates ask the mount table which directories are maps. |
//! | [`handoff`] | A launch whose running instance is frozen exited without opening its file, and this transport is the session bus; one that crashed keeps its place until its core is written, and is waited for. What follows from a failed hand-over is `app::handoff`'s, shared with Windows. |
//! | [`process`] | The memory gates read this process's footprint from `/proc` and opt it out of the kernel's huge-page collapse, both Linux interfaces. |

pub(crate) mod automount;
pub(crate) mod handoff;
pub(crate) mod process;
