//! Build script: emit `rustc-env` variables for key dependency versions so the
//! About dialog can display them without hardcoding.  Reads `Cargo.lock` (which
//! is committed and always present) and re-runs only when it changes.  Also
//! compiles `data/resources.gresource.xml` (the bundled icons — see that file's
//! own header comment) into a GResource blob embedded
//! in the binary via `gio::resources_register_include!` at startup, and
//! `data/language-specs.gresource.xml` (the editor's corrected Markdown language,
//! registered by `mdlanguage`) into a second one.  When the
//! TARGET is Windows it additionally embeds a Win32 resource section so the shell
//! can identify the executable — see `embed_windows_resources` below.

fn main() {
    println!("cargo:rerun-if-changed=Cargo.lock");

    let lock = std::fs::read_to_string("Cargo.lock").expect("Cargo.lock not found");

    for (var, pkg) in &[
        ("SCRIB_GTK4_CRATE_VERSION", "gtk4"),
        ("SCRIB_SOURCEVIEW_CRATE_VERSION", "sourceview5"),
        ("SCRIB_PULLDOWN_CRATE_VERSION", "pulldown-cmark"),
    ] {
        if let Some(ver) = lock_version(&lock, pkg) {
            println!("cargo:rustc-env={var}={ver}");
        }
    }

    emit_git_commit();
    emit_published_build();

    // The librsvg security floor is written once, in `packaging/librsvg-floor`, for the
    // packaging gates and for the run-time XInclude stand-down
    // (`platform::svg_decoder_is_delivered_fixed`). A malformed floor fails the build
    // rather than reaching run time.
    println!("cargo:rerun-if-changed=packaging/librsvg-floor");
    let floor = std::fs::read_to_string("packaging/librsvg-floor")
        .expect("packaging/librsvg-floor not found");
    let floor = floor.trim();
    let parts: Vec<&str> = floor.split('.').collect();
    assert!(
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
        "packaging/librsvg-floor must be MAJOR.MINOR.MICRO, found {floor:?}"
    );
    println!("cargo:rustc-env=SCRIB_LIBRSVG_FLOOR={floor}");

    generate_third_party_notices();

    // One source dir: `data/icons` is a freedesktop icon tree holding every
    // bundled icon, the application icon included. Its layout mirrors the
    // install target exactly (`scalable/apps/…` here becomes
    // `hicolor/scalable/apps/…` under packaging/linux/install.sh), so the same file serves the
    // GResource and the system install with no alias and no second copy.
    glib_build_tools::compile_resources(
        &["data/icons"],
        "data/resources.gresource.xml",
        "scribobulate.gresource",
    );
    glib_build_tools::compile_resources(
        &["data/language-specs"],
        "data/language-specs.gresource.xml",
        "language-specs.gresource",
    );

    // Gated on the TARGET, not the host. A build script is compiled for the host, so
    // `#[cfg(windows)]` here asks "am I running on Windows?" — which is the wrong
    // question in both directions: a Windows host cross-compiling elsewhere would
    // embed a Win32 section into a non-Windows binary, and a non-Windows host
    // targeting Windows would skip it silently, which is precisely the unbranded-exe
    // outcome `res.compile()`'s `expect` below exists to make impossible.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

/// Generate `THIRD-PARTY-LICENSES.md` from its inputs.
///
/// **The file is DERIVED and is deliberately not versioned** (`.gitignore`). It used to
/// be committed while claiming to be generated, which was false -- its whole history was
/// one commit and nothing regenerated it, so a `two-face` bump would have left the legal
/// notices describing a grammar set we no longer ship. Guarding a committed copy with a
/// staleness gate was the first attempt; generating it removes the failure mode instead
/// of policing it, which is the same reasoning as the typed seams in POLICY.
///
/// Hand-authored prose lives in `notices/*.md`, one file per section, emitted in filename
/// order ahead of the generated body. Those ARE versioned: they are the input. Adding a
/// section means adding a file, never editing the output.
///
/// **This writes into the source tree rather than `OUT_DIR`, which is a deliberate
/// deviation.** All seven packaging scripts across the three platforms consume
/// `<repo-root>/THIRD-PARTY-LICENSES.md`, and every one of them runs `cargo build` first,
/// so generating here means none of them changes and none of them can read a stale or
/// missing file. Emitting to `OUT_DIR` would buy convention at the cost of teaching three
/// packagers a path they cannot easily discover.
///
/// CRLF is normalised to LF: `two-face`'s embedded assets are not uniformly LF (one theme
/// licence carries CRLF inside the crate's own data), and an artefact whose byte count
/// differs per platform for invisible reasons is one nobody can verify -- that exact
/// discrepancy already sent one seat chasing a wrong explanation.
fn generate_third_party_notices() {
    println!("cargo:rerun-if-changed=notices");
    // Watch the OUTPUT too, so deleting or hand-editing it regenerates rather than
    // persisting. Without this the "it cannot be stale" claim is false: cargo re-runs a
    // build script only when a declared input changes, so a corrupted output survives
    // every subsequent build. MEASURED -- injecting a CR byte into the generated file
    // survived `cargo build` until this line existed. Safe against a perpetual re-run
    // because the write below is conditional: unchanged content leaves the mtime alone.
    println!("cargo:rerun-if-changed=THIRD-PARTY-LICENSES.md");

    let mut parts: Vec<std::path::PathBuf> = std::fs::read_dir("notices")
        .expect("notices/ not found: the authored sections are the generator's input")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    parts.sort();
    // FILENAME ORDER IS LOAD-BEARING, and the constraint is on the LAST file rather than
    // the first. `to_md()` opens with an unheaded paragraph crediting the `bat` project,
    // so it is adopted by whichever authored heading precedes it -- which means the final
    // authored section must be the one that INTRODUCES the generated body
    // (`90-grammars.md`). A new section belongs anywhere in 10-80; adding one after
    // grammars silently reparents that credit under it. The numbering leaves the gap on
    // purpose. This note lives here and NOT in a `notices/` file because everything in
    // that directory ships to users inside THIRD-PARTY-LICENSES.md -- build guidance in a
    // legal notice is the wrong artefact, which was learned by putting it there first.

    // A missing input is a defect, not an empty section: rendering from an empty
    // directory would silently produce a document with no preamble, and nothing
    // downstream inspects it closely enough to notice.
    assert!(
        !parts.is_empty(),
        "no notices/*.md sections found -- the hand-authored inputs are missing"
    );

    let mut out = String::new();
    for part in &parts {
        out.push_str(&std::fs::read_to_string(part).expect("read notices section"));
    }
    out.push_str(&two_face::acknowledgement::listing().to_md());

    let rendered = out.replace("\r\n", "\n");

    // Write only on a real change. Rewriting identical bytes would bump the mtime of a
    // file this script declares as an input, so every `cargo build` would re-run the
    // whole build script -- including the GResource compile -- for no reason.
    let current = std::fs::read_to_string("THIRD-PARTY-LICENSES.md").unwrap_or_default();
    if current != rendered {
        std::fs::write("THIRD-PARTY-LICENSES.md", &rendered)
            .expect("write THIRD-PARTY-LICENSES.md");
    }
}

/// Say whether this is a published build, one the packaging workflow makes for a release in
/// the project's own repository (it sets `SCRIB_PUBLISHED_BUILD` there and nowhere else). It
/// decides what a reader is told when a newer version is out: any build not marked is a
/// source build, whoever made it, a fork's installers included.
fn emit_published_build() {
    println!("cargo:rerun-if-env-changed=SCRIB_PUBLISHED_BUILD");
    println!("cargo:rustc-check-cfg=cfg(published_build)");
    let given = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    // A binary built with the tests' features is never marked, as published or as a
    // rehearsal: the memory gates leave one where the packages are made from, and this is
    // how the check of the finished package refuses it.
    let for_tests = std::env::var_os("CARGO_FEATURE_GTK_INTEGRATION_TESTS").is_some();
    let is_published = given("SCRIB_PUBLISHED_BUILD").is_some() && !for_tests;
    if is_published {
        println!("cargo:rustc-cfg=published_build");
    }

    // A rehearsal build (`src/update/rehearsal.rs`), made by giving the throwaway public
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

/// Emit `SCRIB_GIT_COMMIT` — the source revision a crash report is tied back to.
///
/// Deliberately the abbreviated hash and nothing else. A "-dirty" marker would need
/// `git status` over the whole tree on every build, and to be correct it would need
/// `rerun-if-changed` on every file — trading a real rebuild cost for a flag that
/// the crash report's *executable* fingerprint (size + mtime, see `identity.rs`)
/// already supplies in a form that cannot go stale.
///
/// Falls back to `unknown` rather than failing: the crate must build from a release
/// tarball, from a vendored copy, and inside a container with no `git` on PATH.
/// Where git keeps `name` for this checkout (`git rev-parse --git-path`), if git is
/// there to ask and the file exists.
fn git_path(name: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "--git-path", name])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let path = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    std::path::Path::new(&path).exists().then_some(path)
}

fn emit_git_commit() {
    // MEASURED (QA round 5, L-3): `.git/HEAD` alone is NOT enough, and the comment
    // that used to sit here claiming it "covers a commit landing on the current
    // branch" was wrong. On a branch, `.git/HEAD` holds `ref: refs/heads/<branch>` and
    // a new commit does not touch it — only the ref it points at moves. So the hash
    // baked into the binary went stale the moment anyone committed without switching
    // branches: the debug build reported a commit three behind HEAD, in the constant
    // whose entire job is tying a crash report back to a revision.
    //
    // `.git/logs/HEAD` is the reflog, appended on every HEAD movement — commit,
    // checkout, reset, merge — so it moves in exactly the cases a checkout-only watch
    // misses. Both are watched: `.git/HEAD` still catches a branch switch on a repo
    // with reflogs disabled, and a packed-refs-only repository re-resolves on the next
    // `cargo build` anyway.
    //
    // MEASURED (windows seat): the paths are asked of git, never spelled `.git/...`. In a
    // linked worktree `.git` is a FILE and HEAD lives under the common dir's
    // `worktrees/<name>/`, so a literal path never exists and cargo, which treats a
    // missing watched file as changed, rebuilt the crate on every invocation. With no
    // git, nothing is watched: a path that cannot exist would do the same.
    for name in ["HEAD", "logs/HEAD"] {
        if let Some(path) = git_path(name) {
            println!("cargo:rerun-if-changed={path}");
        }
    }

    let commit = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());

    println!("cargo:rustc-env=SCRIB_GIT_COMMIT={commit}");
}

/// Embed the Win32 resource section (icon + VERSIONINFO) into `scribobulate.exe`.
///
/// The Windows shell identifies a program from the file on disk, never by asking
/// the running process — so everything GTK sets at runtime (`icon_name`, the
/// window title) is invisible to it.  Without this section the shell has only the
/// file name to work with, which is why "Open with", Settings ▸ Default apps,
/// Task Manager and Properties ▸ Details all showed a bare `scribobulate.exe`
/// beside a generic icon.
///
/// Two resources carry the whole fix:
///
/// * **`RT_GROUP_ICON`** — the shell draws icon index 0 of the executable named
///   by a ProgID's `shell\open\command`.  It does *not* fall back to that
///   ProgID's `DefaultIcon`; that key is the *document* icon, a different thing.
/// * **`FileDescription`** — the friendly name.  The shell's lookup order is
///   ProgID `FriendlyAppName` → the executable's `FileDescription` → the file
///   name, and the installer now also sets the first (see `scribobulate.iss`),
///   so the name is right whether the app was installed or is being run straight
///   out of `target\release`.
///
/// `FileDescription` is set explicitly because `winresource` otherwise defaults
/// it to `CARGO_PKG_DESCRIPTION` — a full sentence that names Linux, which the
/// shell would then use verbatim as the app's name in every one of those menus.
/// Targeting Windows from a host that cannot do it. `winresource` is a
/// **host**-gated build dependency (`Cargo.toml`, `[target.'cfg(windows)'
/// .build-dependencies]`) because it needs the Windows SDK's `rc.exe`, so it is not
/// even linked here — there is nothing to call. Failing loudly is the whole point:
/// a binary with no resource section runs perfectly and shows a generic icon and a
/// bare `scribobulate.exe` in every shell surface, so nothing downstream would catch
/// it. The documented pipeline is a native MSVC build (packaging/windows/README.md).
#[cfg(not(windows))]
fn embed_windows_resources() -> ! {
    panic!(
        "cross-compiling to Windows from a non-Windows host: the Win32 resource \
         section (icon + VERSIONINFO) cannot be embedded, because `winresource` is a \
         host-gated build dependency needing the Windows SDK's rc.exe. Build on \
         Windows — see packaging/windows/README.md."
    );
}

#[cfg(windows)]
fn embed_windows_resources() {
    // The same art as the GResource app icon and packaging/linux/install.sh's hicolor drop, but
    // pre-rendered: `rc.exe` takes .ico only, and PE icons are raster by nature.
    println!("cargo:rerun-if-changed=packaging/windows/scribobulate.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon("packaging/windows/scribobulate.ico");
    res.set("FileDescription", "Scribobulate");
    res.set("ProductName", "Scribobulate");
    res.set("CompanyName", "Extollit");
    res.set("InternalName", "scribobulate");
    res.set("OriginalFilename", "scribobulate.exe");
    // Fail the build rather than ship a silently unbranded binary: a missing
    // resource section produces a perfectly working exe, so nothing downstream
    // would catch it until a user opened a context menu.
    res.compile().expect(
        "failed to embed the Windows resource section (is the Windows SDK's rc.exe on PATH?)",
    );
}

/// Return the first `version` value for `package_name` in a Cargo.lock file.
/// Parses the `[[package]]` / `name` / `version` block structure line-by-line
/// without pulling in a TOML parser.
fn lock_version(lock: &str, package_name: &str) -> Option<String> {
    let mut in_block = false;
    let mut matched_name = false;

    for line in lock.lines() {
        if line == "[[package]]" {
            in_block = true;
            matched_name = false;
            continue;
        }
        if !in_block {
            continue;
        }
        // A blank line ends the current [[package]] block.
        if line.is_empty() {
            in_block = false;
            matched_name = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("name = ") {
            matched_name = rest.trim_matches('"') == package_name;
            continue;
        }
        if matched_name {
            if let Some(rest) = line.strip_prefix("version = ") {
                return Some(rest.trim_matches('"').to_string());
            }
        }
    }
    None
}
