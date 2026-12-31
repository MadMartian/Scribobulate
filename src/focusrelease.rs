//! [`gtkbase::focusrelease`], which the editor and the Manager both install, and its test,
//! which needs the editor's suite.

pub(crate) use gtkbase::focusrelease::install;

#[cfg(all(test, feature = "gtk-integration-tests"))]
mod gtk_integration_tests;
