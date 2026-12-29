//! HTML in, Markdown out, through a document model both sides share.
//!
//! [`read`] turns HTML this project did not write into [`model`] blocks, under limits its
//! caller sets; [`write`] spells such blocks as Markdown. Neither knows where the HTML came
//! from or where the Markdown goes. [`rawhtml`] is the tokeniser, which an application also
//! reads raw HTML inside Markdown with, and [`destination`] decides where a link may lead.
//!
//! **The HTML is untrusted.** Nothing here fetches, runs or logs any of it.
//!
//! No GTK type and nothing of the application may enter this crate: that is what lets it be
//! tested and fuzzed on its own.

#![forbid(unsafe_code)]

pub mod destination;
pub mod model;
pub mod rawhtml;
pub mod read;
pub mod table;
pub mod work;
pub mod write;
