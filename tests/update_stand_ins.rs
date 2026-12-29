//! The updater's stand-ins are compiled into whatever `cargo test` builds, the
//! application's binary included, and are chosen by a test harness alone. This is such a
//! build that has not chosen: it must be answered by the real thing (TDD 32.9).

/// The one test of its process, so nothing has chosen before it looks.
#[test]
fn compiling_the_stand_ins_in_does_not_choose_them() {
    assert!(
        updater::Source::current().is_some(),
        "the built-in source, or the one a source build is pointed at"
    );
    // Linux has no platform half of its own, so its real one opens no installer; the
    // stand-in opens any file.
    if cfg!(target_os = "linux") {
        let host = updater::testing::host();
        let opened = updater::platform::update::Platform::current(host).lock_installer(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("Cargo.toml")
                .as_path(),
        );
        assert!(opened.is_err(), "the real platform");
    } else {
        eprintln!("SKIPPED [TDD 32.9]: the platform is told apart on Linux alone");
    }
    let supplied = updater::testing::InForce::new("http://127.0.0.1:9/m", "aa");
    drop(supplied);
    assert!(
        updater::Source::current().is_none(),
        "a test that has supplied a source is never given the built-in one again"
    );
}
