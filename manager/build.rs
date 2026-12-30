//! Windows: the resource section, without which the Task Manager and the firewall show a
//! bare file name beside a generic icon.

#[cfg(windows)]
include!("../scripts/build_flags.rs");

#[cfg(not(windows))]
fn main() {
    // `winresource` needs the Windows SDK, as the application's build script says.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        panic!("build for Windows on Windows: see packaging/windows/README.md");
    }
}

#[cfg(windows)]
fn main() {
    println!("cargo:rerun-if-changed=../packaging/windows/scribobulate.ico");
    let version = version_in("../Cargo.toml");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../packaging/windows/scribobulate.ico");
    res.set("FileDescription", "Scribobulate session manager");
    res.set("ProductName", "Scribobulate");
    res.set("CompanyName", "Extollit");
    res.set("InternalName", "scrib-manager");
    res.set("OriginalFilename", "scrib-manager.exe");
    // The application's, not this crate's own.
    res.set("FileVersion", &version);
    res.set("ProductVersion", &version);
    let packed = version
        .split('.')
        .map(|part| part.parse::<u64>().expect("a version of three numbers"))
        .chain([0])
        .fold(0, |packed, part| packed << 16 | part);
    res.set_version_info(winresource::VersionInfo::FILEVERSION, packed);
    res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);
    res.compile()
        .expect("the Windows resource section (is the Windows SDK's rc.exe on PATH?)");
}
