//! `cargo xtask <command>` — the build-pipeline gates and release steps that are not a
//! `cargo` subcommand.
//!
//! The release steps are `update`'s. The one gate is `lint-references`, build-pipeline
//! step 8. It replaced a bash
//! script and a PowerShell script that implemented the same checks, ~3,400 lines
//! kept in step by hand — an arrangement that produced seven defects in a single QA
//! round, every one of them a divergence between the two ports rather than a bug in the
//! rule. The rule now has one implementation, so there is nothing to keep in step, and
//! the corpora that prove each pattern discriminates are ordinary `#[test]` cases run by
//! build-pipeline step 4 rather than a hand-rolled `--self-test` runner.
//!
//! Adding a gate here is the sanctioned route for any new mechanical check. Do NOT add a
//! second script in a shell: the interpreter argument is settled — `cargo` is the only one
//! on PATH on all three platforms without a locate-it step.

mod lint;
mod update;
#[cfg(test)]
mod walls;

use std::process::ExitCode;
use update::rehearsal;

fn usage() -> String {
    format!(
        "usage: cargo xtask lint-references [--list-scan]\n       \
         cargo xtask check-update-keys\n       {}",
        [
            update::TAG_USAGE,
            update::PUBLISHED_USAGE,
            update::CHECK_SIGNING_USAGE,
            update::SIGN_USAGE,
            rehearsal::KEY_USAGE,
            rehearsal::VERSION_USAGE,
            rehearsal::SERVE_USAGE,
        ]
        .join("\n       ")
    )
}

fn main() -> ExitCode {
    // `skip(1)` drops the binary path; the alias in `.cargo/config.toml` passes everything
    // after `--` straight through, so argv[1] is the gate name.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let gate = args.first().map(String::as_str);

    match gate {
        // The parity artefact, and the reason it survived the retirement of the two shell
        // ports: one implementation removes PORT divergence, not PLATFORM divergence. The
        // set is still derived by walking a filesystem, and a filesystem answers differently
        // on each of the three — case folding, symlink resolution, ordering. POLICY
        // § "Continuous integration" requires the three to be compared, and this prints the
        // thing that gets compared. Exits before any check runs, so a contract job needs no
        // GTK: that is what makes the three-platform matrix affordable.
        Some("lint-references") if args.len() == 2 && args[1] == "--list-scan" => {
            match lint::list_scan() {
                Ok(listing) => {
                    print!("{listing}");
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    eprintln!("lint-references: {why}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("lint-references") if args.len() == 1 => match lint::run() {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            // A gate that cannot RUN is worse than one that is absent, because its red
            // reads as a verdict. Say which it is, on stderr, and exit non-zero anyway.
            Err(why) => {
                eprintln!("lint-references: {why}");
                ExitCode::FAILURE
            }
        },
        Some("check-update-keys") if args.len() == 1 => {
            report("check-update-keys", update::check_keys())
        }
        Some("check-release-tag") => report("check-release-tag", update::check_tag(&args[1..])),
        Some("check-published") => report("check-published", update::check_published(&args[1..])),
        Some("check-signing") => report("check-signing", update::check_signing(&args[1..])),
        Some("sign-update-manifest") => report("sign-update-manifest", update::sign(&args[1..])),
        Some("check-rehearsal") => report("check-rehearsal", update::check_rehearsal(&args[1..])),
        Some("rehearsal-key") => match rehearsal::make_key(&args[1..]) {
            // Alone on stdout, to be passed on to a build or the workflow.
            Ok(public) => {
                println!("{public}");
                ExitCode::SUCCESS
            }
            Err(why) => report("rehearsal-key", Err(why)),
        },
        Some("rehearsal-version") => {
            report("rehearsal-version", rehearsal::set_version(&args[1..]))
        }
        Some("rehearse") => report(
            "rehearse",
            rehearsal::serve(&args[1..]).map(|()| "stopped".to_owned()),
        ),
        _ => {
            eprintln!("{}", usage());
            ExitCode::FAILURE
        }
    }
}

/// Print what `command` found, or why it failed.
fn report(command: &str, result: Result<String, String>) -> ExitCode {
    match result {
        Ok(found) => {
            println!("{command}: {found}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{command}: {why}");
            ExitCode::FAILURE
        }
    }
}
