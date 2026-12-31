//! Check 28: the direction of the dependencies between the application's own crates.
//!
//! Cargo refuses only a cycle. `support` reaching for `fetch`, or any of them reaching for
//! GTK, builds cleanly and quietly undoes what the split is for: a program that draws
//! nothing can be built on these crates. What the two programs share of GTK is `gtkbase`'s.

use super::{fail, header, pass};
use crate::lint::Tree;

/// Each crate under the application, and what it may depend on of the workspace's crates and
/// of GTK's. A new one is a row here.
pub(crate) const MAY_USE: &[(&str, &[&str])] = &[
    ("support", &[]),
    ("fetch", &["support"]),
    ("updater", &["fetch", "support"]),
    ("sessions", &["support"]),
    ("gtkbase", &["gtk4", "support"]),
    (
        "manager",
        &["gtk4", "gtkbase", "sessions", "support", "updater"],
    ),
];

/// The workspace members that are not under the application in this sense, each for its
/// reason: the application itself, its tools, a widget library, and two libraries of their
/// own that predate the split.
const NOT_UNDER: &[&str] = &[".", "xtask", "gtktest", "winplace", "richimg", "htmlmark"];

/// Package names that begin so are GTK's or draw with it.
const GTK: &[&str] = &[
    "gtk",
    "gdk",
    "gsk",
    "sourceview",
    "libadwaita",
    "pango",
    "cairo",
    "graphene",
];

/// The tables of a manifest, and of each of its `[target.*]`, that name dependencies.
const TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];

pub fn dependency_directions(tree: &Tree) -> bool {
    header(
        "28",
        "a crate under the application depends against the grain",
    );
    let Some(root) = tree.text("Cargo.toml") else {
        return fail("Cargo.toml is not in the scan set", &[], &[]);
    };
    let mut findings = unlisted(root);
    for &(name, may_use) in MAY_USE {
        let path = format!("{name}/Cargo.toml");
        match tree.text(&path) {
            Some(manifest) => findings.extend(
                against_the_grain(manifest, root, may_use)
                    .into_iter()
                    .map(|found| format!("{path}: {found}")),
            ),
            None => findings.push(format!("{path}: missing, so nothing about it is checked")),
        }
    }
    if findings.is_empty() {
        return pass();
    }
    fail(
        "a dependency the split forbids:",
        &findings,
        &["What a crate may not know is handed to it by the application, not depended on."],
    )
}

/// The members of the workspace manifest `root` that nothing here speaks of, so that a new
/// crate cannot go unchecked.
pub(crate) fn unlisted(root: &str) -> Vec<String> {
    let members = toml::from_str::<toml::Table>(root).ok().and_then(|root| {
        let members = root.get("workspace")?.get("members")?.as_array()?;
        Some(members.clone())
    });
    let Some(members) = members else {
        return vec!["Cargo.toml: no list of workspace members".to_owned()];
    };
    members
        .iter()
        .filter_map(toml::Value::as_str)
        .filter(|member| {
            !NOT_UNDER.contains(member) && !MAY_USE.iter().any(|(name, _)| name == member)
        })
        .map(|member| format!("{member}: a workspace member with no row and no exemption"))
        .collect()
}

/// The dependencies of `manifest` it may not have: a crate of the workspace (one with a
/// `path`) or a package of GTK's, outside `may_use`. `root` is the workspace's manifest,
/// where a `workspace = true` entry is spelled out.
pub(crate) fn against_the_grain(manifest: &str, root: &str, may_use: &[&str]) -> Vec<String> {
    let parse = |text: &str| toml::from_str::<toml::Table>(text);
    let (manifest, root) = match (parse(manifest), parse(root)) {
        (Ok(manifest), Ok(root)) => (manifest, root),
        (Err(why), _) | (_, Err(why)) => return vec![format!("does not parse: {why}")],
    };
    let shared = root
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"));
    let platforms = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::values)
        .filter_map(toml::Value::as_table);
    let mut findings = Vec::new();
    for scope in std::iter::once(&manifest).chain(platforms) {
        for table in TABLES {
            let Some(entries) = scope.get(*table).and_then(toml::Value::as_table) else {
                continue;
            };
            for (key, value) in entries {
                let spelled = match value.get("workspace") {
                    Some(_) => shared.and_then(|shared| shared.get(key)).unwrap_or(value),
                    None => value,
                };
                let package = spelled
                    .get("package")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(key);
                let is_ours = spelled.get("path").is_some();
                if may_use.contains(&package) {
                    continue;
                }
                if is_ours {
                    findings.push(format!("[{table}] {package}"));
                } else if GTK.iter().any(|start| package.starts_with(start)) {
                    findings.push(format!("[{table}] {package} (GTK)"));
                }
            }
        }
    }
    findings
}
