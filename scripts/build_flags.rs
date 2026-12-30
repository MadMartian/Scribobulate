// The build-time facts that more than one crate compiles in, included by each of their
// build scripts so that no two can decide them differently.

/// Emit `SCRIB_VERSION`, the application's version. `[package] version` in the
/// application's manifest is its one owner; `manifest` is the path to it.
#[allow(dead_code)] // The application reads its own `CARGO_PKG_VERSION`.
fn emit_version(manifest: &str) {
    println!("cargo:rustc-env=SCRIB_VERSION={}", version_in(manifest));
}

/// The application's version, out of the manifest at `manifest`.
fn version_in(manifest: &str) -> String {
    println!("cargo:rerun-if-changed={manifest}");
    let text = std::fs::read_to_string(manifest).expect("the application's Cargo.toml");
    text
        .lines()
        .skip_while(|line| *line != "[package]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("version = "))
        .expect("Cargo.toml: no version under [package]")
        .trim_matches('"')
        .to_owned()
}

/// Say whether this is a published build, one the packaging workflow makes for a release in
/// the project's own repository (it sets `SCRIB_PUBLISHED_BUILD` there and nowhere else). It
/// decides what a reader is told when a newer version is out: any build not marked is a
/// source build, whoever made it, a fork's installers included.
///
/// `for_tests` says that the crate being built has its test hooks compiled in.
#[allow(dead_code)] // `support` has no such cfg.
fn emit_published_build(for_tests: bool) {
    println!("cargo:rerun-if-env-changed=SCRIB_PUBLISHED_BUILD");
    println!("cargo:rustc-check-cfg=cfg(published_build)");
    let given = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    // A binary built with the tests' features is never marked, as published or as a
    // rehearsal: the memory gates leave one where the packages are made from, and this is
    // how the check of the finished package refuses it.
    let is_published = given("SCRIB_PUBLISHED_BUILD").is_some() && !for_tests;
    if is_published {
        println!("cargo:rustc-cfg=published_build");
    }

    // A rehearsal build (`updater/src/rehearsal.rs`), made by giving the throwaway public
    // key it is to believe. Never of a published copy.
    println!("cargo:rerun-if-env-changed=SCRIB_REHEARSAL_KEY");
    println!("cargo:rustc-check-cfg=cfg(rehearsal_build)");
    let Some(key) = given("SCRIB_REHEARSAL_KEY") else {
        return;
    };
    assert!(
        !is_published,
        "SCRIB_REHEARSAL_KEY and SCRIB_PUBLISHED_BUILD are both set: a rehearsal is never published"
    );
    assert!(
        key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "SCRIB_REHEARSAL_KEY is not an Ed25519 public key in 64 hexadecimal digits"
    );
    if for_tests {
        return;
    }
    println!("cargo:rustc-cfg=rehearsal_build");
    println!("cargo:rustc-env=SCRIB_REHEARSAL_KEY={key}");
}
