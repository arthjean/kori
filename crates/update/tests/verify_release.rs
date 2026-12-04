// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update verify-release <dir>`, run as the release pipeline runs it,
//! against manifests signed by the minisign command line (`fixtures/sign.sh`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;

use support::{Sandbox, key, release};

fn verify(sandbox: &Sandbox, dir: &Path) -> support::Run {
    sandbox.run(&["verify-release", dir.to_str().unwrap()])
}

/// A writable copy of a fixture release.
fn copy(sandbox: &Sandbox, name: &str) -> std::path::PathBuf {
    let dir = sandbox.root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for file in ["SHA256SUMS", "SHA256SUMS.minisig"] {
        std::fs::copy(release(name).join(file), dir.join(file)).unwrap();
    }
    dir
}

#[test]
fn a_prehashed_signature_with_the_right_comment_verifies() {
    let sandbox = Sandbox::new("verified");
    let run = verify(&sandbox, &release("v1.2.3"));
    assert_eq!(
        run.stdout, "{\"schema\":1,\"event\":\"verified\",\"version\":\"1.2.3\"}\n",
        "{}",
        run.stderr
    );
    assert_eq!(run.code, Some(0));
}

#[test]
fn a_legacy_signature_is_refused() {
    let sandbox = Sandbox::new("legacy");
    let run = verify(&sandbox, &release("legacy"));
    run.assert_reason("refused", "legacy_signature");
    assert_eq!(run.code, Some(2));
}

#[test]
fn a_key_in_neither_slot_is_refused() {
    let sandbox = Sandbox::new("unknown");
    verify(&sandbox, &release("unknown-key")).assert_reason("refused", "unknown_key");
}

#[test]
fn the_next_key_verifies_when_present_and_only_then() {
    let mut sandbox = Sandbox::new("next");
    verify(&sandbox, &release("next-key")).assert_event("verified");

    sandbox.keys = vec![key("current")];
    verify(&sandbox, &release("next-key")).assert_reason("refused", "unknown_key");
}

#[test]
fn one_changed_byte_breaks_the_signature() {
    let sandbox = Sandbox::new("tampered");
    let dir = copy(&sandbox, "v1.2.3");
    let path = dir.join("SHA256SUMS");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] = if bytes[0] == b'0' { b'1' } else { b'0' };
    std::fs::write(&path, bytes).unwrap();
    verify(&sandbox, &dir).assert_reason("refused", "bad_signature");
}

#[test]
fn a_comment_other_than_kori_and_a_version_is_refused() {
    let sandbox = Sandbox::new("comment");
    verify(&sandbox, &release("bad-comment")).assert_reason("refused", "bad_comment");
}

#[test]
fn file_names_for_another_version_are_refused() {
    let sandbox = Sandbox::new("mismatch");
    verify(&sandbox, &release("version-mismatch")).assert_reason("refused", "version_mismatch");
}

#[test]
fn an_oversized_file_is_refused_unparsed() {
    let sandbox = Sandbox::new("large");
    for file in ["SHA256SUMS", "SHA256SUMS.minisig"] {
        let dir = copy(&sandbox, "v1.2.3");
        // Bytes no parser accepts: had either file been parsed, the refusal
        // would name the parser's complaint rather than the size.
        std::fs::write(dir.join(file), vec![0xff; 64 * 1024 + 1]).unwrap();
        verify(&sandbox, &dir).assert_reason("refused", "too_large");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_missing_signature_fails_the_run() {
    let sandbox = Sandbox::new("missing");
    let dir = copy(&sandbox, "v1.2.3");
    std::fs::remove_file(dir.join("SHA256SUMS.minisig")).unwrap();
    let run = verify(&sandbox, &dir);
    run.assert_reason("failed", "missing_file");
    assert_eq!(run.code, Some(1));
}
