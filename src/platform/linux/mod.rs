//! Linux-only plumbing that is not display-backend plumbing (that is `platform::x11`).
//!
//! | Module | Why only Linux needs it |
//! |---|---|
//! | [`automount`] | An `autofs` map mounts a remote host when a name inside it is looked up, so the image and link gates ask the mount table which directories are maps. |
//! | [`handoff`] | A launch whose running instance is frozen exited without opening its file, and what a second process may do to that instance's saved session is settled for Linux only. |
//! | [`process`] | The memory gates read this process's footprint from `/proc` and opt it out of the kernel's huge-page collapse, both Linux interfaces. |

pub(crate) mod automount;
pub(crate) mod handoff;
pub(crate) mod process;
