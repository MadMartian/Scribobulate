//! What a built copy carries to say where it came from (`notice::Origin`), as text that can
//! be found in the executable. Compiled into `xtask` too, whose `check-published` reads it
//! back out of what the packaging workflow packaged.

/// The project's own repository on GitHub, whose packaging workflow alone makes published
/// copies, and whose releases are where a newer version is looked for. A fork's copies are
/// source builds (TDD 32.11). The workflow names it too; a repository under any other name
/// that is no fork is refused there, so a project renamed without this one cannot release.
pub(crate) const REPOSITORY: &str = "MadMartian/Scribobulate";

/// In a copy built by the packaging workflow for a release.
pub(crate) const PUBLISHED: &str = "scribobulate-origin:published";
/// In a rehearsal of one, which updates from a server on its own machine alone.
pub(crate) const REHEARSAL: &str = "scribobulate-origin:rehearsal";
/// In every other copy.
pub(crate) const FROM_SOURCE: &str = "scribobulate-origin:source";
