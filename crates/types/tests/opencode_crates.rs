//! Which of our crates may use which of OpenCode's is in `crates/opencode-crates.json`. Nothing may be added to it: every
//! part takes away what it replaces.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde::Deserialize;

const PARTS: [&str; 5] =
    ["Conversation", "Text box", "Approvals and questions", "Projects, channels and home", "Display"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(rename = "crate")]
    ours: String,
    uses: String,
    /// The parts that replace it. It goes with the last of them.
    #[serde(default)]
    until: Vec<String>,
    /// Why it stays for good.
    stays: Option<String>,
    /// It may be used, and isn't yet.
    #[serde(default)]
    unused: bool,
}

/// Every dependency of ours on a crate of OpenCode's, whatever it is called here.
fn used() -> BTreeSet<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args(["metadata", "--no-deps", "--locked", "--format-version", "1"]).current_dir(root);
    let output = cargo.output().expect("cargo runs");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let packages = metadata["packages"].as_array().expect("packages");
    let dependencies = packages.iter().flat_map(|package| {
        let ours = package["name"].as_str().expect("a name");
        let all = package["dependencies"].as_array().expect("dependencies").iter();
        all.map(move |dependency| (ours, dependency))
    });
    let theirs = dependencies.filter(|(_, dependency)| {
        dependency["source"].as_str().is_some_and(|source| source.contains("github.com/anomalyco/opencode"))
    });
    theirs
        .map(|(ours, dependency)| (ours.to_owned(), dependency["name"].as_str().expect("a name").to_owned()))
        .collect()
}

#[test]
fn only_what_is_on_the_list_uses_opencode() {
    let entries: Vec<Entry> = serde_json::from_str(include_str!("../../opencode-crates.json")).expect("the list");
    for entry in &entries {
        let name = format!("{} uses {}", entry.ours, entry.uses);
        assert!(entry.stays.is_some() == entry.until.is_empty(), "{name}: until when, or why does it stay?");
        assert!(entry.until.iter().all(|part| PARTS.contains(&&**part)), "{name} until an unknown part");
        assert!(entry.stays.is_some() || !entry.unused, "{name}: what goes is not worth reserving");
    }
    let listed: BTreeSet<(String, String)> =
        entries.iter().map(|entry| (entry.ours.clone(), entry.uses.clone())).collect();
    assert_eq!(listed.len(), entries.len(), "an entry stands on the list twice");

    let used = used();
    let more: Vec<_> = used.difference(&listed).collect();
    assert!(more.is_empty(), "These use OpenCode and aren't on the list. Use our own types instead: {more:?}");
    let gone =
        entries.iter().filter(|entry| !entry.unused && !used.contains(&(entry.ours.clone(), entry.uses.clone())));
    let gone: Vec<String> = gone.map(|entry| format!("{} uses {}", entry.ours, entry.uses)).collect();
    assert!(gone.is_empty(), "These are done with. Take them off crates/opencode-crates.json: {gone:?}");
    let begun = entries.iter().filter(|entry| entry.unused && used.contains(&(entry.ours.clone(), entry.uses.clone())));
    let begun: Vec<String> = begun.map(|entry| format!("{} uses {}", entry.ours, entry.uses)).collect();
    assert!(begun.is_empty(), "These are used now. Take \"unused\" off their entries: {begun:?}");
}
