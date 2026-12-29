//! The project's public keys, which decide whose update manifests this application
//! believes.
//!
//! **This is the one place they go.** Each is an Ed25519 public key as 64 hexadecimal
//! digits, and a manifest signed by any of them is accepted, so a new key can be added a
//! release before an old one is dropped.
//!
//! With none here nothing is accepted: no manifest verifies, no automatic check runs and
//! the first-time question is never put (TDD 32.9). `cargo xtask check-update-keys` fails
//! while that is so, and the release procedure runs it (RELEASE.md gate 2).
//!
//! Compiled into `xtask` as well, which signs with the matching private key and refuses
//! one whose public half is not listed here. Nothing in it may name another module.

/// The built-in public keys, in hexadecimal.
pub(crate) const RELEASE_KEYS: &[&str] =
    &["bded99c0b911e378bda2622dd65d8c56ccdf1816aed2a51587137f7f89cc28de"];
