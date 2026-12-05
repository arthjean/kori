// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update status`: how this copy was installed, read from where the
//! running binary sits, with `/usr` redirected by `KORI_UPDATE_ROOT`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use support::OutputRetry;
use support::{Run, Sandbox};

const BUILD: &str = env!("CARGO_BIN_EXE_kori-update");

/// Copies this build to `path` and runs `status` from there.
fn status_from(sandbox: &Sandbox, path: &Path) -> serde_json::Value {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(BUILD, path).unwrap();
    let run = Run::from(
        sandbox
            .command_for(path)
            .arg("status")
            .output_retry()
            .unwrap(),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    run.assert_event("status")
}

fn assert_paths(status: &serde_json::Value, bin: &Path) {
    for (field, name) in [
        ("kori", "kori"),
        ("korid", "korid"),
        ("kori_update", "kori-update"),
    ] {
        assert_eq!(
            status[field],
            bin.join(name).to_str().unwrap(),
            "{field} in {status}"
        );
    }
}

fn marker(sandbox: &Sandbox, value: &str) -> PathBuf {
    let path = sandbox.system_root().join("usr/lib/kori/install-method");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, format!("{value}\n")).unwrap();
    path
}

#[test]
fn the_versioned_layout_is_a_tarball_install_updated_by_itself() {
    let sandbox = Sandbox::new("status-tarball");
    sandbox.install_version(env!("CARGO_PKG_VERSION"));
    let run = Run::from(sandbox.stable().arg("status").output_retry().unwrap());
    let status = run.assert_event("status");
    assert_eq!(status["method"], "tarball");
    assert_eq!(status["route"], "self");
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(status["root"], sandbox.prefix().to_str().unwrap());
    assert_paths(&status, &sandbox.prefix().join("bin"));
}

#[test]
fn a_current_link_this_user_cannot_replace_is_not_self_updatable() {
    let sandbox = Sandbox::new("status-readonly");
    sandbox.install_version(env!("CARGO_PKG_VERSION"));
    let lib = sandbox.prefix().join("lib/kori");
    std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o555)).unwrap();
    let run = Run::from(sandbox.stable().arg("status").output_retry().unwrap());
    std::fs::set_permissions(&lib, std::fs::Permissions::from_mode(0o755)).unwrap();
    let status = run.assert_event("status");
    assert_eq!(status["method"], "source");
    assert_eq!(status["route"], "notify");
}

#[test]
fn flat_files_started_by_the_user_unit_are_a_legacy_tarball() {
    let sandbox = Sandbox::new("status-legacy");
    let prefix = sandbox.root.join("legacy prefix");
    let bin = prefix.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("korid"), "#!/bin/sh\n").unwrap();
    std::fs::create_dir_all(sandbox.unit_file().parent().unwrap()).unwrap();
    // The unquoted line every install.sh before the versioned layout wrote.
    std::fs::write(
        sandbox.unit_file(),
        format!("[Service]\nExecStart={}/bin/korid\n", prefix.display()),
    )
    .unwrap();

    let status = status_from(&sandbox, &bin.join("kori-update"));
    assert_eq!(status["method"], "tarball_legacy");
    assert_eq!(status["route"], "self");
    assert_eq!(status["root"], prefix.to_str().unwrap());
    assert_paths(&status, &bin);

    // The same files, but a unit starting another korid: not this install.
    std::fs::write(
        sandbox.unit_file(),
        "[Service]\nExecStart=/opt/elsewhere/bin/korid\n",
    )
    .unwrap();
    let status = status_from(&sandbox, &bin.join("kori-update"));
    assert_eq!(status["method"], "source");
}

/// A home reached through a symlink: the unit names the path the operator's
/// shell knew, while detection starts from this binary's canonical path.
#[test]
fn a_legacy_prefix_reached_through_a_symlink_is_still_a_legacy_tarball() {
    let sandbox = Sandbox::new("status-legacy-link");
    let real = sandbox.root.join("disk/home");
    let bin = real.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("korid"), "#!/bin/sh\n").unwrap();
    let home = sandbox.root.join("home");
    std::os::unix::fs::symlink(&real, &home).unwrap();
    std::fs::create_dir_all(sandbox.unit_file().parent().unwrap()).unwrap();
    std::fs::write(
        sandbox.unit_file(),
        format!("[Service]\nExecStart={}/.local/bin/korid\n", home.display()),
    )
    .unwrap();

    let status = status_from(&sandbox, &home.join(".local/bin/kori-update"));
    assert_eq!(status["method"], "tarball_legacy", "{status}");
    assert_eq!(status["route"], "self");
}

#[test]
fn the_package_marker_names_the_method_of_a_packaged_updater() {
    for (value, method, route) in [
        ("deb", "deb", "packagekit"),
        ("rpm", "rpm", "packagekit"),
        ("aur", "aur", "notify"),
    ] {
        let sandbox = Sandbox::new("status-package");
        marker(&sandbox, value);
        let bin = sandbox.system_root().join("usr/bin");
        let status = status_from(&sandbox, &bin.join("kori-update"));
        assert_eq!(status["method"], method, "{value}");
        assert_eq!(status["route"], route, "{value}");
        assert!(status.get("root").is_none());
        assert_paths(&status, &bin);
    }
}

#[test]
fn an_unknown_or_unreadable_marker_is_a_source_build() {
    let sandbox = Sandbox::new("status-bad-marker");
    let bin = sandbox.system_root().join("usr/bin");

    marker(&sandbox, "flatpak");
    let status = status_from(&sandbox, &bin.join("kori-update"));
    assert_eq!(
        (status["method"].clone(), status["route"].clone()),
        ("source".into(), "notify".into())
    );

    let path = marker(&sandbox, "deb");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let status = status_from(&sandbox, &bin.join("kori-update"));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(status["method"], "source");
    assert_eq!(status["route"], "notify");
    assert_paths(&status, &bin);
}

/// The build under `target/` on a machine with a marker is still a build from
/// source: the marker speaks for `/usr/bin` alone.
#[test]
fn a_binary_in_the_build_directory_is_a_source_build() {
    let sandbox = Sandbox::new("status-source");
    marker(&sandbox, "deb");
    let run = sandbox.run(&["status"]);
    let status = run.assert_event("status");
    assert_eq!(status["method"], "source");
    assert_eq!(status["route"], "notify");
    let bin = std::fs::canonicalize(BUILD).unwrap();
    assert_paths(&status, bin.parent().unwrap());
}

#[test]
fn status_carries_the_outcome_the_last_restart_recorded() {
    let sandbox = Sandbox::new("status-outcome");
    sandbox.install_version(env!("CARGO_PKG_VERSION"));
    let stable_status = || {
        let run = Run::from(sandbox.stable().arg("status").output_retry().unwrap());
        run.assert_event("status")
    };
    assert!(stable_status().get("last_outcome").is_none());

    std::fs::create_dir_all(sandbox.state_dir()).unwrap();
    std::fs::write(
        sandbox.state_dir().join("update.json"),
        r#"{"outcome":"rolled_back","outcome_at":1764900000,"expected_version":"0.1.3",
            "reason":"no_answer","from":"0.1.1","to":"0.1.3","failed_version":"0.1.3"}"#,
    )
    .unwrap();
    let outcome = &stable_status()["last_outcome"];
    assert_eq!(outcome["outcome"], "rolled_back");
    assert_eq!(outcome["at"], 1_764_900_000);
    assert_eq!(outcome["from"], "0.1.1");
    assert_eq!(outcome["to"], "0.1.3");
    assert_eq!(outcome["reason"], "no_answer");
    assert!(outcome.get("daemon_version").is_none());
}
