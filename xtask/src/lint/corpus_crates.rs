//! Check 28's corpus.

use crate::lint::checks::crates::{against_the_grain, unlisted};

const ROOT: &str = "\
[workspace.dependencies]
glib = \"0.21\"
widgets = { package = \"gtk4\", version = \"0.10\" }
app = { package = \"scribobulate\", path = \".\" }
";

#[test]
fn what_is_allowed_passes() {
    let manifest = "\
[dependencies]
support = { path = \"../support\" }
glib = { workspace = true }
log = \"0.4\"
[dev-dependencies]
support = { path = \"../support\", features = [\"test-support\"] }
";
    let found = against_the_grain(manifest, ROOT, &["support"]);
    assert!(found.is_empty(), "FALSE POSITIVE: {found:?}");
}

#[test]
fn every_way_of_naming_a_forbidden_crate_is_found() {
    for (manifest, what) in [
        ("[dependencies]\nfetch = { path = \"../fetch\" }\n", "fetch"),
        (
            "[dev-dependencies]\nscribobulate = { path = \"..\" }\n",
            "scribobulate",
        ),
        (
            "[build-dependencies]\nrenamed = { package = \"richimg\", path = \"../richimg\" }\n",
            "richimg",
        ),
        (
            "[dependencies]\napp = { workspace = true }\n",
            "scribobulate",
        ),
        ("[dependencies]\nwidgets = { workspace = true }\n", "gtk4"),
        (
            "[target.'cfg(windows)'.dependencies]\ngdk4-win32 = \"0.10\"\n",
            "gdk4-win32",
        ),
        (
            "[dependencies.editor]\npackage = \"sourceview5\"\nversion = \"0.10\"\n",
            "sourceview5",
        ),
        ("[dependencies]\npangocairo = \"0.20\"\n", "pangocairo"),
        ("[dependencies]\ncairo-rs = \"0.20\"\n", "cairo-rs"),
        ("[dependencies]\ngraphene-rs = \"0.20\"\n", "graphene-rs"),
        ("[dependencies]\ngsk4 = \"0.10\"\n", "gsk4"),
        ("[dependencies]\nlibadwaita = \"0.7\"\n", "libadwaita"),
    ] {
        let found = against_the_grain(manifest, ROOT, &["support"]);
        assert!(
            matches!(&found[..], [one] if one.contains(what)),
            "MISSED {what}: {found:?}"
        );
    }
}

/// A crate with a window may have GTK, by that name alone.
#[test]
fn gtk_is_allowed_only_where_its_row_names_it() {
    let manifest = "\
[dependencies]
widgets = { workspace = true }
sourceview5 = \"0.10\"
";
    let found = against_the_grain(manifest, ROOT, &["gtk4"]);
    assert!(
        matches!(&found[..], [one] if one.contains("sourceview5")),
        "{found:?}"
    );
}

#[test]
fn a_manifest_that_does_not_parse_is_a_finding() {
    assert!(!against_the_grain("[dependencies", ROOT, &[]).is_empty());
}

/// Every member of the workspace has a row or an exemption.
#[test]
fn a_crate_nobody_listed_is_found() {
    let listed = "[workspace]\nmembers = [\".\", \"support\", \"sessions\", \"htmlmark\"]\n";
    assert_eq!(unlisted(listed), [""; 0]);
    let found = unlisted("[workspace]\nmembers = [\"support\", \"stranger\"]\n");
    assert!(
        matches!(&found[..], [one] if one.starts_with("stranger:")),
        "{found:?}"
    );
    assert_eq!(unlisted("[package]\n").len(), 1);
}
