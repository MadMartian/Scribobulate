//! The build-time facts this crate shares with the application's own build script.

include!("../scripts/build_flags.rs");

fn main() {
    emit_version("../Cargo.toml");
    emit_published_build(std::env::var_os("CARGO_FEATURE_TEST_SUPPORT").is_some());
}
