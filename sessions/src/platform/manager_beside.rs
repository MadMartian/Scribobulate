//! How an editor starts the Manager on Linux and Windows: as a program of its own,
//! detached. It inherits the editor's environment, so a redirected state home needs no
//! argument.

use std::io;
use std::path::Path;

pub(crate) fn start(_redirected_state_home: Option<&Path>) -> io::Result<()> {
    crate::manager::start_beside_this_program()
}
