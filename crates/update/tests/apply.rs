// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update apply`, run from the stable path of a tarball install after a
//! `download` from the signed 99.0.0 fixtures: the epic's whole path, then the
//! same path cut after each of its filesystem operations.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use support::OutputRetry;
use support::{Run, Sandbox, Server, release};

const RUNNING: &str = env!("CARGO_PKG_VERSION");
const NEXT: &str = "99.0.0";

fn lib(sandbox: &Sandbox) -> PathBuf {
    sandbox.prefix().join("lib/kori")
}

fn current(sandbox: &Sandbox) -> PathBuf {
    std::fs::read_link(lib(sandbox).join("current")).unwrap()
}

/// Stages 99.0.0 through the stable `kori-update download`.
fn stage(sandbox: &Sandbox) {
    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));
    let run = Run::from(
        sandbox
            .stable()
            .env("KORI_UPDATE_FEED_URL", feed.base())
            .arg("download")
            .output_retry()
            .unwrap(),
    );
    let last = run.stdout.lines().last().unwrap_or_default().to_owned();
    assert!(
        last.contains("\"downloaded\""),
        "{} / {}",
        run.stdout,
        run.stderr
    );
}

fn apply(sandbox: &Sandbox, version: &str) -> Run {
    Run::from(
        sandbox
            .stable()
            .args(["apply", version])
            .output_retry()
            .unwrap(),
    )
}

/// A tarball installed before the versioned layout: flat files in
/// `<prefix>/bin` and `<prefix>/share`, and the unquoted unit line.
fn legacy_install(sandbox: &Sandbox) {
    let tree = sandbox.tree(RUNNING, Some(Path::new(env!("CARGO_BIN_EXE_kori-update"))));
    let prefix = sandbox.prefix();
    for binary in ["kori", "korid", "korictl", "kori-update"] {
        let path = prefix.join("bin").join(binary);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(tree.join("bin").join(binary), &path).unwrap();
    }
    for shared in [
        "share/applications/kori.desktop",
        "share/icons/hicolor/scalable/apps/kori.svg",
        "share/metainfo/io.github.arthjean.kori.metainfo.xml",
    ] {
        let path = prefix.join(shared);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(tree.join(shared), &path).unwrap();
    }
    let unit = std::fs::read_to_string(tree.join("lib/systemd/user/korid.service"))
        .unwrap()
        .lines()
        .map(|line| {
            if line.starts_with("ExecStart=") {
                format!("ExecStart={}/bin/korid", prefix.display())
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::create_dir_all(sandbox.unit_file().parent().unwrap()).unwrap();
    std::fs::write(sandbox.unit_file(), unit + "\n").unwrap();
}

/// The epic's Definition of Done: a version-N install made by `install.sh`,
/// `download` then `apply` against the fixture feed for N+1, and `kori
/// --version` prints N+1.
#[test]
fn download_then_apply_switches_the_install_to_the_new_version() {
    let sandbox = Sandbox::new("apply-dod");
    sandbox.install_version(RUNNING);
    assert_eq!(sandbox.kori_version(), format!("kori {RUNNING}"));
    stage(&sandbox);

    let run = apply(&sandbox, NEXT);
    let event = run.assert_event("applied");
    assert_eq!(run.code, Some(0));
    assert_eq!(event["from"], RUNNING);
    assert_eq!(event["to"], NEXT);

    assert_eq!(sandbox.kori_version(), format!("kori {NEXT}"));
    assert_eq!(current(&sandbox), Path::new(NEXT));
    // The previous version stays, to go back to.
    assert!(lib(&sandbox).join(RUNNING).join("bin/kori").is_file());

    let state = sandbox.state();
    assert_eq!(state["from"], RUNNING);
    assert_eq!(state["to"], NEXT);
    assert!(state["applied_at"].as_u64().unwrap() > 0);
}

/// `current` is replaced by exactly one rename, from `current.new`.
#[test]
fn the_switch_is_one_rename_of_current_new_over_current() {
    let sandbox = Sandbox::new("apply-strace");
    sandbox.install_version(RUNNING);
    stage(&sandbox);

    let trace = sandbox.root.join("trace");
    let mut command = Command::new("strace");
    command
        .args(["-f", "-e", "trace=rename,renameat,renameat2", "-o"])
        .arg(&trace)
        .arg(sandbox.prefix().join("bin/kori-update"))
        .args(["apply", NEXT]);
    // The same environment the sandbox gives a direct run.
    let reference = sandbox.stable();
    command.env_clear();
    for (name, value) in reference.get_envs() {
        if let Some(value) = value {
            command.env(name, value);
        }
    }
    let output = command.output_retry().expect("strace runs");
    assert!(output.status.success(), "{output:?}");

    let trace = std::fs::read_to_string(trace).unwrap();
    let lib = lib(&sandbox);
    let current = format!("\"{}\"", lib.join("current").display());
    let onto_current: Vec<&str> = trace
        .lines()
        .filter(|line| line.contains("rename") && line.contains(&current))
        .collect();
    assert_eq!(onto_current.len(), 1, "{trace}");
    assert!(
        onto_current[0].contains(&format!("\"{}\"", lib.join("current.new").display())),
        "{}",
        onto_current[0]
    );
    assert!(onto_current[0].contains("= 0"), "{}", onto_current[0]);
}

#[test]
fn versions_older_than_the_previous_one_are_removed() {
    let sandbox = Sandbox::new("apply-prune");
    sandbox.install_version(RUNNING);
    stage(&sandbox);
    for old in ["0.0.1", "0.0.2"] {
        std::fs::create_dir_all(lib(&sandbox).join(old).join("bin")).unwrap();
    }

    apply(&sandbox, NEXT).assert_event("applied");
    assert!(!lib(&sandbox).join("0.0.1").exists());
    assert!(!lib(&sandbox).join("0.0.2").exists());
    assert!(lib(&sandbox).join(RUNNING).is_dir());
    assert!(lib(&sandbox).join(NEXT).is_dir());
}

/// `apply` naming the live version with no switch recorded to it, as after
/// `install.sh` put that version in place: there is no previous version to
/// tell from the older ones, so none is removed.
#[test]
fn applying_the_live_version_again_removes_no_version() {
    let sandbox = Sandbox::new("apply-live-again");
    sandbox.install_version(RUNNING);
    // A newer version installed by hand, with this build as its updater.
    let tree = sandbox.tree(NEXT, Some(Path::new(env!("CARGO_BIN_EXE_kori-update"))));
    let output = sandbox.install_sh(&tree, None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(current(&sandbox), Path::new(NEXT));

    apply(&sandbox, NEXT).assert_event("applied");
    assert!(
        lib(&sandbox).join(RUNNING).join("bin/kori").is_file(),
        "the version before {NEXT} was removed"
    );
    assert_eq!(sandbox.kori_version(), format!("kori {NEXT}"));
}

#[test]
fn a_legacy_install_is_moved_into_the_layout_before_the_switch() {
    let sandbox = Sandbox::new("apply-legacy");
    legacy_install(&sandbox);
    assert_eq!(sandbox.kori_version(), format!("kori {RUNNING}"));
    stage(&sandbox);

    let run = apply(&sandbox, NEXT);
    let event = run.assert_event("applied");
    assert_eq!(event["from"], RUNNING);

    let moved = lib(&sandbox).join(RUNNING).join("bin");
    for binary in ["kori", "korid", "korictl", "kori-update"] {
        assert!(moved.join(binary).is_file(), "{binary} was not moved");
        let stable = sandbox.prefix().join("bin").join(binary);
        assert_eq!(
            std::fs::read_link(&stable).unwrap(),
            Path::new("../lib/kori/current/bin").join(binary)
        );
    }
    assert_eq!(sandbox.kori_version(), format!("kori {NEXT}"));

    // The unit now names the stable path in the quoted form.
    let unit = std::fs::read_to_string(sandbox.unit_file()).unwrap();
    let line = format!(
        "ExecStart=\"{}\"",
        sandbox.prefix().join("bin/korid").display()
    );
    assert!(unit.lines().any(|l| l == line), "{unit}");
    assert_eq!(event["unit_changed"], true);
    assert_eq!(sandbox.state()["unit_changed"], true);
}

#[test]
fn a_unit_that_differs_from_the_new_template_is_rewritten() {
    let sandbox = Sandbox::new("apply-unit");
    sandbox.install_version(RUNNING);
    stage(&sandbox);
    let mut unit = std::fs::read_to_string(sandbox.unit_file()).unwrap();
    unit.push_str("# an older release's unit\n");
    std::fs::write(sandbox.unit_file(), &unit).unwrap();

    let event = apply(&sandbox, NEXT).assert_event("applied");
    assert_eq!(event["unit_changed"], true);
    assert_eq!(sandbox.state()["unit_changed"], true);

    let template = std::fs::read_to_string(
        lib(&sandbox)
            .join(NEXT)
            .join("lib/systemd/user/korid.service"),
    )
    .unwrap();
    let written = std::fs::read_to_string(sandbox.unit_file()).unwrap();
    let korid = sandbox.prefix().join("bin/korid");
    for (template, written) in template.lines().zip(written.lines()) {
        if template.starts_with("ExecStart=") {
            assert_eq!(written, format!("ExecStart=\"{}\"", korid.display()));
        } else {
            assert_eq!(written, template);
        }
    }
    assert_eq!(template.lines().count(), written.lines().count());
}

/// The rule under `/etc` is never written; a differing one is reported with
/// the commands `install.sh` prints for it.
#[test]
fn a_changed_device_rule_is_shown_as_a_root_command_and_not_written() {
    let sandbox = Sandbox::new("apply-rules");
    sandbox.install_version(RUNNING);
    stage(&sandbox);
    let installed = sandbox.system_root().join("etc/udev/rules.d/70-kori.rules");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::write(&installed, "# an older rule\n").unwrap();
    std::fs::set_permissions(
        installed.parent().unwrap(),
        std::fs::Permissions::from_mode(0o555),
    )
    .unwrap();

    let event = apply(&sandbox, NEXT).assert_event("applied");
    std::fs::set_permissions(
        installed.parent().unwrap(),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&installed).unwrap(),
        "# an older rule\n"
    );

    let command = event["root_command"].as_str().unwrap();
    let rules = lib(&sandbox)
        .join(NEXT)
        .join("lib/udev/rules.d/70-kori.rules");
    // What install.sh prints for the same rule file, its indentation removed.
    let probe = sandbox.tree(NEXT, None);
    let printed = sandbox.install_sh(&probe, Some(&sandbox.root.join("probe")));
    assert!(printed.status.success(), "{printed:?}");
    let printed = String::from_utf8(printed.stdout).unwrap();
    let printed: Vec<&str> = printed
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("sudo "))
        .take(5)
        .collect();
    let rules_in_probe = sandbox
        .root
        .join("probe/lib/kori")
        .join(NEXT)
        .join("lib/udev/rules.d/70-kori.rules");
    let expected: Vec<String> = printed
        .iter()
        .map(|line| line.replace(rules_in_probe.to_str().unwrap(), rules.to_str().unwrap()))
        .collect();
    assert_eq!(command.lines().collect::<Vec<_>>(), expected);

    // The same rule as the new version's: nothing to report.
    let sandbox = Sandbox::new("apply-rules-same");
    sandbox.install_version(RUNNING);
    stage(&sandbox);
    let installed = sandbox.system_root().join("etc/udev/rules.d/70-kori.rules");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::copy(
        lib(&sandbox)
            .join(NEXT)
            .join("lib/udev/rules.d/70-kori.rules"),
        &installed,
    )
    .unwrap();
    let event = apply(&sandbox, NEXT).assert_event("applied");
    assert!(event.get("root_command").is_none(), "{event}");
}

#[test]
fn a_version_that_is_not_staged_is_refused_and_current_stays() {
    let sandbox = Sandbox::new("apply-not-staged");
    sandbox.install_version(RUNNING);
    // A staging directory is not a staged version.
    std::fs::create_dir_all(lib(&sandbox).join("98.0.0.staging/bin")).unwrap();
    std::fs::create_dir_all(lib(&sandbox).join("98.0.0")).unwrap();

    let run = apply(&sandbox, "98.0.0");
    run.assert_reason("failed", "not_staged");
    assert_eq!(run.code, Some(1));
    assert_eq!(current(&sandbox), Path::new(RUNNING));
}

/// Cuts `apply` after each of its filesystem operations in turn, until a run
/// completes. After every cut `kori --version` prints N or N+1, and a second
/// `apply` finishes the update.
/// `unit_changed` is what the uncut run records: a cut between the unit's
/// rewrite and the record must not make the retry report it unchanged.
fn killed_at_every_step(name: &str, install: &dyn Fn(&Sandbox), unit_changed: bool) {
    let mut cut = 1;
    loop {
        let sandbox = Sandbox::new(name);
        install(&sandbox);
        stage(&sandbox);
        let output = sandbox
            .stable()
            .env("KORI_UPDATE_TEST_ABORT_AT", cut.to_string())
            .args(["apply", NEXT])
            .output_retry()
            .unwrap();
        let version = sandbox.kori_version();
        assert!(
            version == format!("kori {RUNNING}") || version == format!("kori {NEXT}"),
            "killed after operation {cut}: {version}"
        );
        if output.status.success() {
            assert_eq!(version, format!("kori {NEXT}"));
            assert!(cut > 3, "only {cut} operations were cut");
            return;
        }
        assert_eq!(
            output.status.signal(),
            Some(6),
            "operation {cut} did not abort: {output:?}"
        );

        // The operator retries from the stable path. Once `current` names
        // 99.0.0 that is 99.0.0's updater, a script in these fixtures, so the
        // retry then runs N's own binary from its version directory.
        let stable = sandbox.prefix().join("bin/kori-update");
        let retry = if std::fs::canonicalize(&stable)
            .unwrap()
            .starts_with(lib(&sandbox).join(NEXT))
        {
            lib(&sandbox).join(RUNNING).join("bin/kori-update")
        } else {
            stable
        };
        let run = Run::from(
            sandbox
                .command_for(&retry)
                .args(["apply", NEXT])
                .output_retry()
                .unwrap(),
        );
        assert!(
            run.stdout.contains("\"applied\""),
            "retry after operation {cut} from {}: {} / {}",
            retry.display(),
            run.stdout,
            run.stderr
        );
        assert_eq!(
            sandbox.kori_version(),
            format!("kori {NEXT}"),
            "after operation {cut}"
        );
        // The version to roll back to survives the cut.
        let state = sandbox.state();
        assert_eq!(state["from"], RUNNING, "after operation {cut}: {state}");
        assert_eq!(state["to"], NEXT, "after operation {cut}: {state}");
        assert_eq!(
            state["unit_changed"], unit_changed,
            "after operation {cut}: {state}"
        );
        cut += 1;
        assert!(cut < 200, "apply never completed");
    }
}

#[test]
fn a_tarball_apply_killed_at_any_step_leaves_a_working_version() {
    killed_at_every_step(
        "apply-kill",
        &|sandbox| sandbox.install_version(RUNNING),
        false,
    );
}

#[test]
fn a_legacy_apply_killed_at_any_step_leaves_a_working_version() {
    killed_at_every_step("apply-kill-legacy", &legacy_install, true);
}

/// The orchestrator of a legacy install: `download` moves the flat files into
/// the versioned layout at their own version first, so nothing the operator
/// runs changes version, and the `kori-update` it stages finds `current` and
/// detects a tarball install it can `restart --apply`.
#[test]
fn download_adopts_a_legacy_install_so_its_orchestrator_can_apply() {
    let sandbox = Sandbox::new("apply-legacy-orchestrator");
    legacy_install(&sandbox);
    assert_eq!(sandbox.kori_version(), format!("kori {RUNNING}"));
    stage(&sandbox);

    assert_eq!(sandbox.kori_version(), format!("kori {RUNNING}"));
    assert_eq!(current(&sandbox), Path::new(RUNNING));
    for binary in ["kori", "korid", "korictl", "kori-update"] {
        let link = std::fs::read_link(sandbox.prefix().join("bin").join(binary)).unwrap();
        assert_eq!(
            link,
            Path::new("../lib/kori/current/bin").join(binary),
            "{binary}"
        );
    }

    // The staged orchestrator, this build standing in for 99.0.0's.
    let orchestrator = lib(&sandbox).join(NEXT).join("bin/kori-update");
    std::fs::copy(env!("CARGO_BIN_EXE_kori-update"), &orchestrator).unwrap();
    let run = Run::from(
        sandbox
            .command_for(&orchestrator)
            .arg("status")
            .output_retry()
            .unwrap(),
    );
    let status = run.assert_event("status");
    assert_eq!(status["method"], "tarball");
    assert_eq!(status["route"], "self");

    let run = Run::from(
        sandbox
            .command_for(&orchestrator)
            .args(["apply", NEXT])
            .output_retry()
            .unwrap(),
    );
    let event = run.assert_event("applied");
    assert_eq!(event["from"], RUNNING);
    assert_eq!(sandbox.kori_version(), format!("kori {NEXT}"));
}
