// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update download`, run from the stable path of a tarball install
//! against a loopback feed serving the signed 99.0.0 fixtures.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use support::OutputRetry;
use support::{Framing, Reply, Run, Sandbox, Server, release};

const RUNNING: &str = env!("CARGO_PKG_VERSION");
const TARBALL: &str = "kori-99.0.0-x86_64-linux.tar.gz";

/// A tarball install of this build, and a feed serving `fixture`.
fn setup(name: &str, fixture: &str) -> (Sandbox, Server) {
    let sandbox = Sandbox::new(name);
    sandbox.install_version(RUNNING);
    let feed = Server::start();
    feed.serve_release(&release(fixture));
    (sandbox, feed)
}

fn download(sandbox: &Sandbox, feed: &Server) -> Run {
    download_with(sandbox, feed, &[])
}

fn download_with(sandbox: &Sandbox, feed: &Server, env: &[(&str, String)]) -> Run {
    let mut command = sandbox.stable();
    command
        .env("KORI_UPDATE_FEED_URL", feed.base())
        .arg("download");
    for (name, value) in env {
        command.env(name, value);
    }
    Run::from(command.output_retry().unwrap())
}

/// The last line, parsed, and every line before it.
fn last(run: &Run) -> (serde_json::Value, Vec<serde_json::Value>) {
    let mut lines: Vec<serde_json::Value> = run
        .stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let last = lines
        .pop()
        .unwrap_or_else(|| panic!("no output: {}", run.stderr));
    for line in &lines {
        assert_eq!(line["schema"], 1);
    }
    (last, lines)
}

fn lib(sandbox: &Sandbox) -> PathBuf {
    sandbox.prefix().join("lib/kori")
}

fn current(sandbox: &Sandbox) -> PathBuf {
    std::fs::read_link(lib(sandbox).join("current")).unwrap()
}

/// Every file under `dir`, relative to it.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                found.push(entry.path().strip_prefix(dir).unwrap().to_path_buf());
            }
        }
    }
    found.sort();
    found
}

/// Nothing staged, nothing partial, and the live version untouched.
fn assert_nothing_left(sandbox: &Sandbox) {
    assert_eq!(current(sandbox), Path::new(RUNNING));
    let leftovers: Vec<String> = std::fs::read_dir(lib(sandbox))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != "current" && name != RUNNING)
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    assert_eq!(files(&sandbox.root.join("cache")), Vec::<PathBuf>::new());
}

#[test]
fn a_verified_tarball_is_staged_beside_the_live_version() {
    let (sandbox, feed) = setup("download-ok", "v99.0.0");
    let run = download(&sandbox, &feed);
    let (event, progress) = last(&run);

    assert_eq!(event["event"], "downloaded", "{}", run.stderr);
    assert_eq!(event["version"], "99.0.0");
    let staged = lib(&sandbox).join("99.0.0");
    assert_eq!(
        event["orchestrator"],
        staged.join("bin/kori-update").to_str().unwrap()
    );
    assert_eq!(run.code, Some(0));
    assert!(staged.join("bin/kori").is_file());
    assert!(staged.join("lib/systemd/user/korid.service").is_file());

    // Progress lines before the answer, each a whole percent above the last.
    let percents: Vec<u64> = progress
        .iter()
        .map(|line| {
            assert_eq!(line["event"], "progress", "{line}");
            line["percent"].as_u64().unwrap()
        })
        .collect();
    assert!(!percents.is_empty());
    assert!(
        percents.windows(2).all(|pair| pair[0] < pair[1]),
        "{percents:?}"
    );
    assert_eq!(percents.last(), Some(&100));

    // Nothing live changed, and the download left nothing in the cache.
    assert_eq!(current(&sandbox), Path::new(RUNNING));
    assert_eq!(sandbox.kori_version(), format!("kori {RUNNING}"));
    assert_eq!(files(&sandbox.root.join("cache")), Vec::<PathBuf>::new());
    assert_eq!(
        feed.paths(),
        [
            "/SHA256SUMS.minisig".to_owned(),
            "/SHA256SUMS".to_owned(),
            format!("/{TARBALL}")
        ]
    );
}

#[test]
fn a_tarball_whose_digest_differs_from_the_manifest_is_deleted() {
    let (sandbox, feed) = setup("download-digest", "v99.0.0");
    let mut bytes = std::fs::read(release("v99.0.0").join(TARBALL)).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    feed.route(&format!("/{TARBALL}"), Reply::ok(bytes));

    let run = download(&sandbox, &feed);
    let (event, _) = last(&run);
    assert_eq!(event["event"], "failed");
    assert_eq!(event["reason"], "digest_mismatch");
    assert_eq!(run.code, Some(1));
    assert_nothing_left(&sandbox);
}

#[test]
fn a_stream_past_64_mib_stops_whether_announced_or_not() {
    let oversized = vec![0u8; 64 * 1024 * 1024 + 1];
    for framing in [Framing::Length, Framing::UntilClose] {
        let (sandbox, feed) = setup("download-large", "v99.0.0");
        feed.route(
            &format!("/{TARBALL}"),
            Reply::ok(oversized.clone()).framed(framing),
        );
        let run = download(&sandbox, &feed);
        let (event, _) = last(&run);
        assert_eq!(event["event"], "failed", "{framing:?}");
        assert_eq!(event["reason"], "too_large", "{framing:?}");
        assert_nothing_left(&sandbox);
    }
}

#[test]
fn links_absolute_paths_and_dot_dot_are_refused_and_nothing_stays() {
    let outside = std::env::temp_dir().join("kori-update-fixture-evil");
    for kind in ["symlink", "hardlink", "absolute", "dotdot"] {
        let (sandbox, feed) = setup("download-unsafe", &format!("unsafe-{kind}"));
        let run = download(&sandbox, &feed);
        let (event, _) = last(&run);
        assert_eq!(event["event"], "failed", "{kind}: {}", run.stderr);
        assert_eq!(event["reason"], "unsafe_archive", "{kind}");
        assert_nothing_left(&sandbox);
        assert!(
            !lib(&sandbox).join("kori-update-fixture-evil").exists(),
            "{kind}"
        );
        assert!(
            !sandbox
                .prefix()
                .join("lib/kori-update-fixture-evil")
                .exists(),
            "{kind}"
        );
    }
    assert!(
        !outside.exists(),
        "an entry escaped to {}",
        outside.display()
    );
}

/// The disk fills up first while the tarball streams, then while it unpacks.
#[test]
fn a_full_disk_removes_what_was_written_and_leaves_current_alone() {
    let size = std::fs::metadata(release("v99.0.0").join(TARBALL))
        .unwrap()
        .len();
    for after in [100, size + 100] {
        let (sandbox, feed) = setup("download-enospc", "v99.0.0");
        let run = download_with(
            &sandbox,
            &feed,
            &[("KORI_UPDATE_TEST_NO_SPACE_AFTER", after.to_string())],
        );
        let (event, _) = last(&run);
        assert_eq!(event["event"], "failed", "after {after}");
        assert_eq!(event["reason"], "no_space", "after {after}");
        assert_nothing_left(&sandbox);
    }
}

/// A download killed mid-stream leaves its `.partial` at the documented path;
/// the next command that takes the lock removes it, and a `.staging` with it.
#[test]
fn what_a_killed_download_left_is_removed_by_the_next_run() {
    let (sandbox, feed) = setup("download-killed", "v99.0.0");
    let bytes = std::fs::read(release("v99.0.0").join(TARBALL)).unwrap();
    feed.route(
        &format!("/{TARBALL}"),
        Reply::ok(bytes.clone()).framed(Framing::Stall(bytes.len() / 2)),
    );
    let partial = sandbox
        .root
        .join("cache/kori/updates/99.0.0")
        .join(format!("{TARBALL}.partial"));

    let mut child = sandbox
        .stable()
        .env("KORI_UPDATE_FEED_URL", feed.base())
        .arg("download")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while std::fs::metadata(&partial).map_or(true, |m| m.len() < (bytes.len() / 2) as u64) {
        assert!(
            Instant::now() < deadline,
            "no partial at {}",
            partial.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let staging = lib(&sandbox).join("99.0.0.staging");
    std::fs::create_dir_all(staging.join("bin")).unwrap();

    // Any command holding the lock sweeps before it acts; this one finds no
    // release at all.
    let empty = Server::start();
    let run = Run::from(
        sandbox
            .stable()
            .env("KORI_UPDATE_FEED_URL", empty.base())
            .arg("check")
            .output_retry()
            .unwrap(),
    );
    run.assert_event("no_release");
    assert!(!partial.exists());
    assert!(!staging.exists());
}

#[test]
fn an_install_updated_by_its_package_manager_downloads_nothing() {
    let sandbox = Sandbox::new("download-package");
    let usr = sandbox.system_root().join("usr");
    std::fs::create_dir_all(usr.join("lib/kori")).unwrap();
    std::fs::write(usr.join("lib/kori/install-method"), "rpm\n").unwrap();
    std::fs::create_dir_all(usr.join("bin")).unwrap();
    let updater = usr.join("bin/kori-update");
    std::fs::copy(env!("CARGO_BIN_EXE_kori-update"), &updater).unwrap();
    let before = files(&sandbox.system_root());

    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));
    for program in [
        updater.as_path(),
        Path::new(env!("CARGO_BIN_EXE_kori-update")),
    ] {
        let run = Run::from(
            sandbox
                .command_for(program)
                .env("KORI_UPDATE_FEED_URL", feed.base())
                .arg("download")
                .output_retry()
                .unwrap(),
        );
        run.assert_reason("failed", "not_self_updatable");
    }
    assert_eq!(feed.connection_count(), 0);
    assert_eq!(files(&sandbox.system_root()), before);
    assert_eq!(files(&sandbox.root.join("cache")), Vec::<PathBuf>::new());
}
