// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The crate graph, as Cargo resolves it for the one target that ships.
//!
//! Two promises live here rather than in review. The window and the daemon
//! keep their per-process network guarantees only while no HTTP client can
//! reach them, so neither may depend on `kori-update` or `ureq`. And the TLS
//! stack must not drag in `webpki-roots` (CDLA-Permissive-2.0) or `aws-lc-rs`,
//! neither of which `deny.toml` allows.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeSet, HashMap};
use std::process::Command;

use serde_json::Value;

struct Graph {
    names: HashMap<String, String>,
    /// Package id to the ids it depends on normally (not dev, not build).
    normal: HashMap<String, Vec<String>>,
    workspace: HashMap<String, String>,
}

fn graph() -> Graph {
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            "x86_64-unknown-linux-gnu",
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();

    let mut names = HashMap::new();
    for package in metadata["packages"].as_array().unwrap() {
        names.insert(
            package["id"].as_str().unwrap().to_owned(),
            package["name"].as_str().unwrap().to_owned(),
        );
    }
    let mut workspace = HashMap::new();
    for id in metadata["workspace_members"].as_array().unwrap() {
        let id = id.as_str().unwrap().to_owned();
        workspace.insert(names[&id].clone(), id);
    }
    let mut normal = HashMap::new();
    for node in metadata["resolve"]["nodes"].as_array().unwrap() {
        let deps = node["deps"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|dep| {
                dep["dep_kinds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|kind| kind["kind"].is_null())
            })
            .map(|dep| dep["pkg"].as_str().unwrap().to_owned())
            .collect();
        normal.insert(node["id"].as_str().unwrap().to_owned(), deps);
    }
    Graph {
        names,
        normal,
        workspace,
    }
}

impl Graph {
    /// Every crate a workspace member links, itself excluded.
    fn closure(&self, member: &str) -> BTreeSet<String> {
        let start = &self.workspace[member];
        let mut seen = BTreeSet::new();
        let mut stack = self.normal[start].clone();
        while let Some(id) = stack.pop() {
            if seen.insert(id.clone()) {
                stack.extend(self.normal.get(&id).cloned().unwrap_or_default());
            }
        }
        seen.iter().map(|id| self.names[id].clone()).collect()
    }
}

#[test]
fn the_updater_links_neither_webpki_roots_nor_aws_lc() {
    let crates = graph().closure("kori-update");
    assert!(
        crates.contains("ureq") && crates.contains("ring"),
        "{crates:?}"
    );
    for forbidden in [
        "webpki-roots",
        "webpki-root-certs",
        "aws-lc-rs",
        "aws-lc-sys",
    ] {
        assert!(!crates.contains(forbidden), "kori-update links {forbidden}");
    }
}

#[test]
fn the_window_and_the_daemon_link_no_http_client_of_ours() {
    let graph = graph();
    for member in ["kori-app", "kori-daemon"] {
        let crates = graph.closure(member);
        for forbidden in ["kori-update", "ureq"] {
            assert!(!crates.contains(forbidden), "{member} links {forbidden}");
        }
    }
}
