//! Where a rehearsal build looks for a newer version: a server on this machine, which
//! `cargo xtask rehearse` is. Compiled into both, so that they cannot disagree.
//!
//! A rehearsal build is an optimised one that updates as a published copy does, from real
//! installers of which nothing is published. The address and the public key are fixed when
//! it is compiled, and nothing at run time changes either.

/// A port nothing well known uses.
pub(crate) const PORT: u16 = 47615;

/// The manifest's address. The installers are beside it.
#[allow(dead_code)] // `xtask` listens on the port and has no use for the address.
pub(crate) fn manifest_address() -> String {
    format!("http://127.0.0.1:{PORT}/{}", super::manifest::FILE_NAME)
}
