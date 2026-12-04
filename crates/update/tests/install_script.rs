// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `packaging/install.sh`, run from an unpacked tarball tree into a scratch
//! home: the versioned layout `kori-update apply` switches.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use support::OutputRetry;
use support::Sandbox;

const BINARIES: [&str; 4] = ["kori", "korid", "korictl", "kori-update"];
const SHARED: [&str; 3] = [
    "share/applications/kori.desktop",
    "share/icons/hicolor/scalable/apps/kori.svg",
    "share/metainfo/io.github.arthjean.kori.metainfo.xml",
];

fn link(path: &Path) -> PathBuf {
    std::fs::read_link(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn install(sandbox: &Sandbox, version: &str) -> String {
    let tree = sandbox.tree(version, None);
    let output = sandbox.install_sh(&tree, None);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_default_prefix_gets_the_versioned_layout() {
    let sandbox = Sandbox::new("install-layout");
    install(&sandbox, "1.2.3");
    let prefix = sandbox.prefix();
    let lib = prefix.join("lib/kori");

    for binary in BINARIES {
        let file = lib.join("1.2.3/bin").join(binary);
        assert!(
            std::fs::symlink_metadata(&file).unwrap().is_file(),
            "{binary}"
        );
        assert_eq!(
            link(&prefix.join("bin").join(binary)),
            Path::new("../lib/kori/current/bin").join(binary)
        );
    }
    assert_eq!(link(&lib.join("current")), Path::new("1.2.3"));

    for path in SHARED {
        let target = link(&prefix.join(path));
        assert!(target.is_relative(), "{path}: {}", target.display());
        assert!(
            target.ends_with(Path::new("lib/kori/current").join(path)),
            "{path}: {}",
            target.display()
        );
        assert!(prefix.join(path).is_file(), "{path} does not resolve");
    }

    let unit = std::fs::read_to_string(sandbox.unit_file()).unwrap();
    let korid = prefix.join("bin/korid");
    assert!(
        unit.lines()
            .any(|line| line == format!("ExecStart=\"{}\"", korid.display())),
        "{unit}"
    );
    assert_eq!(sandbox.kori_version(), "kori 1.2.3");
}

#[test]
fn a_flat_install_is_replaced_by_links_and_no_flat_file_remains() {
    let sandbox = Sandbox::new("install-flat");
    let bin = sandbox.prefix().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for binary in BINARIES {
        let path = bin.join(binary);
        std::fs::write(&path, "#!/bin/sh\necho old\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    install(&sandbox, "1.2.3");

    for entry in std::fs::read_dir(&bin).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name.starts_with("kori") {
            assert!(
                entry.file_type().unwrap().is_symlink(),
                "{name} is still a regular file"
            );
            assert!(!name.ends_with(".kori-new"), "{name} left behind");
        }
    }
    assert_eq!(sandbox.kori_version(), "kori 1.2.3");
}

/// A flat install whose upgrade fails after its links are in place still
/// starts: no stable path is left pointing at a `current` that does not exist.
#[test]
fn a_failed_upgrade_of_a_flat_install_leaves_working_programs() {
    let sandbox = Sandbox::new("install-flat-fails");
    let bin = sandbox.prefix().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for binary in BINARIES {
        let path = bin.join(binary);
        std::fs::write(&path, format!("#!/bin/sh\necho '{binary} 0.1.0'\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // The unit cannot be written, which stops install.sh after the links.
    let units = sandbox.unit_file().parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&units).unwrap();
    std::fs::set_permissions(&units, std::fs::Permissions::from_mode(0o555)).unwrap();

    let tree = sandbox.tree("1.2.3", None);
    let output = sandbox.install_sh(&tree, None);
    std::fs::set_permissions(&units, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(!output.status.success(), "{output:?}");
    let version = sandbox.kori_version();
    assert!(
        version == "kori 0.1.0" || version == "kori 1.2.3",
        "{version}"
    );
}

/// systemd splits `ExecStart` on spaces; the quoted path survives it.
#[test]
fn a_prefix_with_a_space_yields_a_unit_systemd_accepts() {
    let sandbox = Sandbox::new("install-space");
    let prefix = sandbox.root.join("my prefix 100%");
    let tree = sandbox.tree("1.2.3", None);
    let output = sandbox.install_sh(&tree, Some(&prefix));
    assert!(output.status.success(), "{output:?}");

    // A runtime directory of its own, so the check needs no session: without
    // one, `--user` fails to start its manager before reading the unit.
    let runtime = sandbox.root.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let verify = Command::new("systemd-analyze")
        .args(["--user", "verify"])
        .arg(sandbox.unit_file())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &sandbox.root)
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("XDG_CONFIG_HOME", sandbox.root.join("config"))
        .output_retry()
        .expect("systemd-analyze runs");
    assert!(
        verify.status.success(),
        "{}",
        String::from_utf8_lossy(&verify.stderr)
    );
}

#[test]
fn a_read_only_bin_stops_a_second_install_before_current_moves() {
    let sandbox = Sandbox::new("install-readonly");
    install(&sandbox, "1.2.3");
    let bin = sandbox.prefix().join("bin");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o555)).unwrap();

    let tree = sandbox.tree("1.2.4", None);
    let output = sandbox.install_sh(&tree, None);
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        link(&sandbox.prefix().join("lib/kori/current")),
        Path::new("1.2.3")
    );
    assert_eq!(sandbox.kori_version(), "kori 1.2.3");
}

#[test]
fn a_prefix_systemd_cannot_start_from_is_refused_before_any_write() {
    let sandbox = Sandbox::new("install-quote");
    let prefix = sandbox.root.join("a\"b");
    let tree = sandbox.tree("1.2.3", None);
    let output = sandbox.install_sh(&tree, Some(&prefix));
    assert!(!output.status.success());
    assert!(!prefix.exists());
    assert!(!sandbox.unit_file().exists());
}

/// `apply` shows the udev block `install.sh` prints, line for line.
#[test]
fn the_root_command_apply_shows_is_the_one_install_sh_prints() {
    let sandbox = Sandbox::new("install-rules");
    let printed = install(&sandbox, "1.2.3");
    let rules = sandbox
        .prefix()
        .join("lib/kori/1.2.3/lib/udev/rules.d/70-kori.rules");
    for line in [
        "sudo groupadd --force --system kori".to_owned(),
        "sudo usermod --append --groups kori \"$USER\"".to_owned(),
        format!(
            "sudo install -m 0644 '{}' /etc/udev/rules.d/",
            rules.display()
        ),
        "sudo udevadm control --reload".to_owned(),
        "sudo udevadm trigger --action=change --subsystem-match=hwmon".to_owned(),
    ] {
        assert!(
            printed.lines().any(|printed| printed.trim() == line),
            "install.sh does not print {line:?}:\n{printed}"
        );
    }
}
