//! The tests of the Manager's window, on the process's main thread, one after another in one
//! process: a second crate root beside `main.rs`, over the same modules (`src/gtk_suite.rs`
//! says why it has to be here). Run through `scripts/gtk-run.sh`, for a display of its own.
#![allow(dead_code, unused_imports, unfulfilled_lint_expectations)] // it runs the window's cases, and is delivered nowhere

mod diary;
mod editors;
mod inbox;
mod managing;
mod record;
mod resident;
mod restart;
mod updates;
mod updating;
mod window;

fn main() {
    gtkbase::prepare();
    let only: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect();
    for (name, case) in window::tests::CASES {
        if !only.is_empty() && !only.iter().any(|part| name.contains(part)) {
            continue;
        }
        println!("test window::tests::{name} ...");
        case();
        println!("test window::tests::{name} ... ok");
    }
}
