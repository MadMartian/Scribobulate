//! The installers on every release, and how each is named. Compiled into `xtask` too, which
//! refuses a release whose files are named otherwise, so the name the application asks for
//! is the one that is there.

/// One kind of installer, and what its packaging script writes before and after the version
/// in the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kind {
    #[allow(dead_code)] // Read in `xtask`; the application never looks one up by it.
    pub(crate) extension: &'static str,
    before: &'static str,
    after: &'static str,
}

const DEB: Kind = Kind {
    extension: "deb",
    before: "scribobulate_",
    after: "_amd64.deb",
};
const DMG: Kind = Kind {
    extension: "dmg",
    before: "Scribobulate-",
    after: "-arm64.dmg",
};
const EXE: Kind = Kind {
    extension: "exe",
    before: "Scribobulate-",
    after: "-x64-setup.exe",
};
const RPM: Kind = Kind {
    extension: "rpm",
    before: "scribobulate-",
    after: "-1.x86_64.rpm",
};

/// One of each is on every release: `attach-installers` in the packaging workflow puts
/// them there.
#[allow(dead_code)] // Read in `xtask`; the application wants only its own machine's.
pub(crate) const EVERY: [Kind; 4] = [DEB, DMG, EXE, RPM];

impl Kind {
    /// The whole name of this kind of installer for `version`, which is digits and dots.
    pub(crate) fn name(&self, version: impl std::fmt::Display) -> String {
        format!("{}{version}{}", self.before, self.after)
    }

    /// The kind with which a copy on `os` and `arch` can replace itself, where there is
    /// one. Linux packages belong to the package manager.
    #[allow(dead_code)] // The application's half; `xtask` updates nothing.
    pub(crate) fn that_updates(os: &str, arch: &str) -> Option<Self> {
        match (os, arch) {
            ("windows", "x86_64") => Some(EXE),
            ("macos", "aarch64") => Some(DMG),
            _ => None,
        }
    }
}
