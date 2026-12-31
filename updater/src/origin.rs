//! Where this copy came from, which decides how its reader updates it. A notice is the
//! editor's to word.

use super::{mark, Source};

/// Where this copy came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Built by the packaging workflow and published on a release.
    Published,
    /// Built from source, by anybody, or packaged by a fork.
    FromSource,
}

impl Origin {
    /// This copy. `published_build` is set by `build.rs` when the packaging workflow says
    /// so; every other build is a source build.
    pub const THIS: Self = if cfg!(published_build) {
        Origin::Published
    } else {
        Origin::FromSource
    };

    /// What this copy updates as: [`THIS`](Self::THIS), except that a build driven against a
    /// manifest on this machine shows what a published copy would.
    pub fn current() -> Self {
        if Source::current().is_some_and(|source| source.is_a_rehearsal()) {
            Origin::Published
        } else {
            Self::THIS
        }
    }

    /// What this copy's executable holds to say so. A constant, so that it holds this one
    /// and not the other; it stays in the executable because the log is given it.
    pub const MARK: &str = if cfg!(rehearsal_build) {
        mark::REHEARSAL
    } else {
        match Self::THIS {
            Origin::Published => mark::PUBLISHED,
            Origin::FromSource => mark::FROM_SOURCE,
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_with_no_source_of_its_own_is_what_it_was_built_as() {
        assert_eq!(Origin::current(), Origin::THIS);
    }

    #[test]
    fn a_build_nobody_marked_is_a_source_build() {
        assert_eq!(Origin::THIS == Origin::Published, cfg!(published_build));
    }
}
