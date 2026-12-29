//! What the packaging workflow and the packaging scripts must say, read from their text
//! with the comments left out, so that a step commented out is a step missing.

use super::mark;
use std::path::{Path, PathBuf};

const EXECUTE: [&str; 3] = ["execute-linux", "execute-macos", "execute-windows"];
const PACKAGING: &str = "if: github.event_name == 'release' || inputs.package";
const RELEASING: &str = "if: github.event_name == 'release'";
const NOT_RELEASING: &str = "if: github.event_name != 'release'";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// `file` without its comments.
fn code(file: &str) -> String {
    let text = std::fs::read_to_string(root().join(file)).unwrap();
    uncommented(&text)
}

fn uncommented(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .map(|line| line.split(" #").next().unwrap_or_default().trim_end())
        .collect::<Vec<_>>()
        .join("\n")
}

fn workflow() -> String {
    code(".github/workflows/pipeline.yml")
}

/// The steps of a job, each as its own text.
fn steps(workflow: &str, job: &str) -> Vec<String> {
    let (_, rest) = workflow.split_once(&format!("\n  {job}:\n")).unwrap();
    let job: Vec<&str> = rest
        .lines()
        .take_while(|line| line.is_empty() || line.starts_with("   "))
        .collect();
    let job = job.join("\n");
    let (_, steps) = job.split_once("\n    steps:\n").unwrap();
    format!("\n{steps}")
        .split("\n      - ")
        .skip(1)
        .map(str::to_owned)
        .collect()
}

/// The one step of a job that holds `text`, and where it comes among them.
fn step<'a>(steps: &'a [String], text: &str) -> (usize, &'a str) {
    let mut found = steps.iter().enumerate().filter(|(_, s)| s.contains(text));
    let (Some((at, step)), None) = (found.next(), found.next()) else {
        panic!("not exactly one step holds {text:?}");
    };
    (at, step)
}

/// Whether `step` runs exactly when `condition` (a whole `if:`) holds, and stops its job.
fn guards(step: &str, condition: &str) {
    let conditions: Vec<&str> = step
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("if:"))
        .collect();
    assert_eq!(conditions, [condition], "{step}");
    assert!(!step.contains("continue-on-error"), "{step}");
}

#[test]
fn a_commented_line_is_not_read() {
    let text = "a: 1 # b\n  # c\nd: ${#e[@]}\n";
    assert_eq!(uncommented(text), "a: 1\nd: ${#e[@]}");
}

/// TDD 32.11: the workflow marks in one place, only in the project's repository and never
/// in a fork.
#[test]
fn the_workflow_marks_only_the_projects_own_copies() {
    let workflow = workflow();
    let marking: Vec<&str> = workflow
        .lines()
        .filter(|line| line.contains("SCRIB_PUBLISHED_BUILD"))
        .collect();
    let only_ours = format!(
        "  SCRIB_PUBLISHED_BUILD: ${{{{ github.repository == '{}' && \
         !github.event.repository.fork && (",
        mark::REPOSITORY
    );
    assert!(
        matches!(marking[..], [line] if line.starts_with(&only_ours)),
        "{marking:?}"
    );
}

/// TDD 32.11: each platform's installers are checked before they are kept, whatever
/// repository this is.
#[test]
fn every_platforms_installers_are_checked_for_their_mark() {
    let check =
        "cargo xtask ${{ env.SCRIB_REHEARSAL_KEY && 'check-rehearsal' || 'check-published' }} ";
    let workflow = workflow();
    for job in EXECUTE {
        let steps = steps(&workflow, job);
        let (checked, step_text) = step(&steps, check);
        guards(step_text, PACKAGING);
        let (kept, _) = step(&steps, "name: installers-");
        assert!(checked < kept, "{job}");
    }
}

/// No release can be a rehearsal, and no rehearsal is marked as published.
#[test]
fn the_workflow_rehearses_only_when_asked_to() {
    let workflow = workflow();
    let set = |name: &str| {
        let start = format!("  {name}: ");
        let lines: Vec<&str> = workflow.lines().filter(|l| l.starts_with(&start)).collect();
        assert_eq!(lines.len(), 1, "{name}");
        lines[0].to_owned()
    };
    assert!(set("SCRIB_REHEARSAL_KEY")
        .contains("github.event_name == 'workflow_dispatch' && inputs.package && "));
    assert!(set("SCRIB_PUBLISHED_BUILD").contains("&& !inputs.rehearsal_key &&"));
}

/// TDD 32.23: a release its copies could not follow is refused, before anything is built.
#[test]
fn a_release_is_refused_for_its_keys_or_its_tag_before_it_is_built() {
    let steps = steps(&workflow(), "execute-linux");
    let (built, _) = step(&steps, "run: scripts/pipeline.sh ");
    for check in [
        "run: cargo xtask check-update-keys",
        "run: cargo xtask check-release-tag \"$TAG\"",
    ] {
        let (at, text) = step(&steps, check);
        guards(text, RELEASING);
        assert!(at < built, "{check}");
    }
    let (_, tag) = step(&steps, "check-release-tag");
    assert!(tag.contains("TAG: ${{ github.event.release.tag_name }}"));
}

/// The push of a tag starts a run on the same ref as its release does.
/// POLICY § Version control: a run is asked for, and the pre-push hook asks whether there was
/// one before master changes.
#[test]
fn no_push_starts_the_pipeline() {
    let workflow = workflow();
    let (_, rest) = workflow.split_once("\non:\n").unwrap();
    let triggers: Vec<&str> = rest
        .lines()
        .take_while(|line| line.is_empty() || line.starts_with(' '))
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .map(str::trim)
        .collect();
    assert_eq!(triggers, ["release:", "workflow_dispatch:"]);
}

#[test]
fn a_release_run_is_cancelled_by_nothing() {
    let workflow = workflow();
    let (_, rest) = workflow.split_once("\nconcurrency:\n").unwrap();
    let settings: Vec<&str> = rest.lines().take(2).map(str::trim).collect();
    assert_eq!(
        settings,
        [
            "group: pipeline-${{ github.event_name }}-${{ github.ref }}",
            "cancel-in-progress: ${{ github.event_name != 'release' }}",
        ]
    );
}

/// TDD 32.24. Whoever can push the release's tag to a commit of his own first can leave a
/// cache under that ref, and the release run would package what it restored. So a release
/// run uses none, and no action whose own caching nobody looked at.
#[test]
fn a_release_run_uses_no_cache() {
    let workflow = workflow();
    let uses = regex::Regex::new(r"(?m)^ *(?:- )?uses: *(\S+)").unwrap();
    let mut caches = 0;
    for job in EXECUTE.iter().chain(&[
        "contract-linux",
        "contract-macos",
        "contract-windows",
        "parity",
        "attach-installers",
    ]) {
        for step in steps(&workflow, job) {
            let Some(action) = uses.captures(&step) else {
                continue;
            };
            match action[1].split('@').next().unwrap() {
                "actions/checkout" | "actions/upload-artifact" => {}
                // Without a run named, it reads this run's own.
                "actions/download-artifact" => assert!(!step.contains("run-id:"), "{step}"),
                "actions/cache" => {
                    guards(&step, NOT_RELEASING);
                    caches += 1;
                }
                other => panic!("{job}: does {other} keep a cache of its own?"),
            }
        }
    }
    // Every one was in a job looked at, and there is no other way to one.
    assert_eq!(
        workflow.matches("uses:").count(),
        uses.find_iter(&workflow).count()
    );
    assert_eq!(workflow.matches("actions/cache").count(), caches);
    for other in std::fs::read_dir(root().join(".github/workflows")).unwrap() {
        let name = other.unwrap().file_name().into_string().unwrap();
        let releases = code(&format!(".github/workflows/{name}")).contains("\n  release:");
        assert_eq!(releases, name == "pipeline.yml", "{name}");
    }
}

/// A tool installed at whatever version is newest runs in the job that then builds the
/// packages.
#[test]
fn every_tool_is_installed_at_a_named_version() {
    let workflow = workflow();
    let tool = regex::Regex::new(r#"cargo install "([a-z-]+)@\$([A-Z_]+)" --locked"#).unwrap();
    let installs: Vec<&str> = workflow
        .lines()
        .filter(|line| line.contains("cargo install"))
        .collect();
    assert_eq!(installs.len(), 3, "{installs:?}");
    for line in installs {
        let found = tool.captures(line).unwrap_or_else(|| panic!("{line}"));
        let variable = &found[2];
        let set = regex::Regex::new(&format!(r#"(?m)^      {variable}: "\d+\.\d+\.\d+"$"#));
        assert_eq!(set.unwrap().find_iter(&workflow).count(), 1, "{variable}");
        // A version that moves must not be answered from a cache of the last one.
        let key = format!("${{{{ env.{variable} }}}}");
        let keyed = |line: &str| line.trim().starts_with("key: ") && line.contains(&key);
        assert!(workflow.lines().any(keyed), "{variable}");
    }
}

/// The memory gates leave the test build where the packages are made from, and a restored
/// `target` holds the packages of an earlier run. Each line must come before the script
/// uses the binary, or makes the package.
#[test]
fn every_packaging_script_builds_what_it_packages_and_clears_what_was_there() {
    let build = "\ncargo build --release\n";
    for (file, use_, before) in [
        ("linux/build-deb.sh", "\nGLIBC_MIN=", build),
        (
            "linux/build-deb.sh",
            "\nstage_payload ",
            "\nrm -rf \"$out\"\n",
        ),
        ("linux/build-rpm.sh", "\nstage_payload ", build),
        (
            "linux/build-rpm.sh",
            "\nstage_payload ",
            "\nrm -rf \"$top\"\n",
        ),
        (
            "macos/bundle.sh",
            "\ncp \"$BIN\"",
            "\n(cd \"$REPO_ROOT\" && cargo build --release)\n",
        ),
        (
            "macos/dmg.sh",
            "\ncp -R \"$APP\"",
            "/bundle.sh\" \"$OUT_DIR\"\n",
        ),
        (
            "macos/dmg.sh",
            "\nhdiutil create ",
            "\nrm -f \"$OUT_DIR\"/Scribobulate-*.dmg\n",
        ),
        (
            "windows/package.ps1",
            "\\stage.ps1\" -GtkPrefix",
            "\n    & \"$PSScriptRoot\\build.bat\" release\n",
        ),
    ] {
        let script = code(&format!("packaging/{file}")).replace("\r\n", "\n");
        let at = |text: &str| {
            let at = script.find(text);
            at.unwrap_or_else(|| panic!("{file}: no {text:?}"))
        };
        assert!(at(before) < at(use_), "{file}: {before:?} is too late");
    }
}

/// TDD 32.25. The step itself, with a GitHub that answers as told.
#[cfg(unix)]
#[test]
fn a_release_already_signed_for_takes_no_other_installer() {
    let steps = steps(&workflow(), "attach-installers");
    let (_, attach) = step(&steps, "gh release upload");
    let (_, script) = attach.split_once("run: |\n").unwrap();
    let attached = |view: &str| {
        let dir = tempfile::tempdir().unwrap();
        let gh = dir.path().join("gh");
        let stub =
            format!("#!/bin/sh\necho \"$*\" >> asked\ncase \"$2\" in view) {view} ;; esac\n");
        std::fs::write(&gh, stub).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&gh, mode).unwrap();
        let path = format!(
            "{}:{}",
            dir.path().display(),
            std::env::var("PATH").unwrap()
        );
        let ran = std::process::Command::new("bash")
            .args(["-c", script])
            .current_dir(dir.path())
            .env("PATH", path)
            .env("TAG", "v1.5.0")
            .env("GITHUB_REPOSITORY", mark::REPOSITORY)
            .output()
            .unwrap();
        let asked = std::fs::read_to_string(dir.path().join("asked")).unwrap();
        let uploaded = asked.contains("release upload v1.5.0 upload/");
        assert_eq!(ran.status.success(), uploaded, "{ran:?}");
        uploaded
    };
    assert!(attached("echo SHA256SUMS.txt"));
    assert!(attached("true"));
    assert!(!attached(&format!(
        "printf 'a.deb\\n{}\\nz.rpm\\n'",
        super::manifest::FILE_NAME
    )));
    // Not known is not "no".
    assert!(!attached("exit 1"));
}
