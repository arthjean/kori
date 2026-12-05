// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update notes <version>` against a loopback feed: the notes are printed
//! only when their digest is the one the signed manifest lists.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use support::{Reply, Sandbox, Server, release};

/// The fixture manifests list `RELEASE-NOTES.md` with the SHA-256 of these
/// bytes (`tests/fixtures/sign.sh`).
const SIGNED_NOTES: &str = "notes";

fn feed_with_notes(body: impl Into<Vec<u8>>) -> Server {
    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));
    feed.route("/RELEASE-NOTES.md", Reply::ok(body));
    feed
}

#[test]
fn notes_whose_digest_the_manifest_lists_are_printed() {
    let sandbox = Sandbox::new("notes");
    let feed = feed_with_notes(SIGNED_NOTES);

    let run = sandbox.run_against(&feed, &["notes", "99.0.0"]);
    let event = run.assert_event("notes");
    assert_eq!(event["version"], "99.0.0");
    assert_eq!(event["text"], SIGNED_NOTES);
    assert_eq!(run.code, Some(0));
    assert_eq!(
        feed.paths(),
        ["/SHA256SUMS.minisig", "/SHA256SUMS", "/RELEASE-NOTES.md"]
    );
}

#[test]
fn notes_that_do_not_match_the_manifest_print_nothing_but_the_failure() {
    let sandbox = Sandbox::new("notes-tampered");
    let feed = feed_with_notes("notes, with a line the release never signed");

    let run = sandbox.run_against(&feed, &["notes", "99.0.0"]);
    run.assert_reason("failed", "digest_mismatch");
    assert_eq!(run.code, Some(1));
    assert!(!run.stdout.contains("never signed"), "{}", run.stdout);
}

#[test]
fn notes_larger_than_64_kib_are_refused_unread() {
    let sandbox = Sandbox::new("notes-large");
    let feed = feed_with_notes(vec![b'n'; 64 * 1024 + 1]);

    let run = sandbox.run_against(&feed, &["notes", "99.0.0"]);
    run.assert_reason("failed", "too_large");
    assert_eq!(run.stdout.lines().count(), 1, "{}", run.stdout);
}

#[test]
fn notes_of_a_release_the_feed_does_not_sign_are_not_fetched() {
    let sandbox = Sandbox::new("notes-other");
    let feed = feed_with_notes(SIGNED_NOTES);

    sandbox
        .run_against(&feed, &["notes", "98.0.0"])
        .assert_reason("failed", "not_latest");
    assert_eq!(feed.paths(), ["/SHA256SUMS.minisig", "/SHA256SUMS"]);
}

/// The window fetches notes when its popover opens, and a click on the
/// button usually follows: a `notes` run must not hold the lock the
/// download or the restart it starts needs.
#[test]
fn notes_run_beside_another_run_holding_the_lock() {
    let sandbox = Sandbox::new("notes-unlocked");
    std::fs::create_dir_all(sandbox.state_dir()).unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sandbox.state_dir().join("update.lock"))
        .unwrap();
    held.try_lock().unwrap();

    let feed = feed_with_notes(SIGNED_NOTES);
    let run = sandbox.run_against(&feed, &["notes", "99.0.0"]);
    assert_eq!(run.assert_event("notes")["text"], SIGNED_NOTES);
    assert_eq!(run.code, Some(0));
    drop(held);
}
