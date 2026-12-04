// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update check` against a loopback feed that records every request,
//! and against the real feed's address through a proxy that lets nothing out.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::time::{Duration, Instant};

use support::OutputRetry;
use support::{RecordingProxy, Reply, Sandbox, Server, release};

#[test]
fn a_newer_signed_release_is_available_after_two_requests() {
    let sandbox = Sandbox::new("available");
    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));

    let run = sandbox.run_against(&feed, &["check"]);
    let event = run.assert_event("available");
    assert_eq!(event["version"], "99.0.0");
    assert_eq!(run.code, Some(0));
    // The signature is asked for first, and nothing else is asked for.
    assert_eq!(feed.paths(), ["/SHA256SUMS.minisig", "/SHA256SUMS"]);

    for request in feed.requests.lock().unwrap().iter() {
        assert_eq!(
            request.headers.get("user-agent").map(String::as_str),
            Some(concat!("kori-update/", env!("CARGO_PKG_VERSION")))
        );
        assert!(!request.headers.contains_key("cookie"));
        assert!(!request.headers.contains_key("authorization"));
    }
}

#[test]
fn an_older_signed_release_is_not_offered() {
    let sandbox = Sandbox::new("replay");
    let feed = Server::start();
    feed.serve_release(&release("v0.1.0"));
    let event = sandbox
        .run_against(&feed, &["check"])
        .assert_event("up_to_date");
    assert_eq!(event["version"], "0.1.0");
}

#[test]
fn no_signature_means_no_release_and_no_manifest_request() {
    let sandbox = Sandbox::new("no-release");
    let feed = Server::start();
    feed.route("/SHA256SUMS", Reply::ok("anything"));
    sandbox
        .run_against(&feed, &["check"])
        .assert_event("no_release");
    assert_eq!(feed.paths(), ["/SHA256SUMS.minisig"]);
}

#[test]
fn untrusted_releases_are_refused() {
    for (fixture, reason) in [
        ("unknown-key", "unknown_key"),
        ("version-mismatch", "version_mismatch"),
        ("legacy", "legacy_signature"),
    ] {
        let sandbox = Sandbox::new(fixture);
        let feed = Server::start();
        feed.serve_release(&release(fixture));
        sandbox
            .run_against(&feed, &["check"])
            .assert_reason("refused", reason);
    }

    let sandbox = Sandbox::new("tampered-feed");
    let feed = Server::start();
    let mut sums = std::fs::read(release("v99.0.0").join("SHA256SUMS")).unwrap();
    sums[0] = if sums[0] == b'0' { b'1' } else { b'0' };
    feed.route("/SHA256SUMS", Reply::ok(sums)).route(
        "/SHA256SUMS.minisig",
        Reply::file(&release("v99.0.0").join("SHA256SUMS.minisig")),
    );
    sandbox
        .run_against(&feed, &["check"])
        .assert_reason("refused", "bad_signature");
}

#[test]
fn redirects_within_the_feed_are_followed() {
    let sandbox = Sandbox::new("redirect-ok");
    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));
    feed.route(
        "/SHA256SUMS.minisig",
        Reply::redirect(&format!("{}/hop/1", feed.base())),
    );
    for hop in 1..5 {
        feed.route(
            &format!("/hop/{hop}"),
            Reply::redirect(&format!("/hop/{}", hop + 1)),
        );
    }
    feed.route(
        "/hop/5",
        Reply::file(&release("v99.0.0").join("SHA256SUMS.minisig")),
    );
    // Five redirects in a row is the most allowed, and still arrives.
    sandbox
        .run_against(&feed, &["check"])
        .assert_event("available");
}

#[test]
fn a_sixth_redirect_is_refused() {
    let sandbox = Sandbox::new("redirect-loop");
    let feed = Server::start();
    feed.route("/SHA256SUMS.minisig", Reply::redirect("/hop/1"));
    for hop in 1..=5 {
        feed.route(
            &format!("/hop/{hop}"),
            Reply::redirect(&format!("/hop/{}", hop + 1)),
        );
    }
    sandbox
        .run_against(&feed, &["check"])
        .assert_reason("failed", "too_many_redirects");
    // The sixth `Location` was read and never requested.
    assert!(!feed.paths().contains(&"/hop/6".to_owned()));
}

#[test]
fn redirects_out_of_the_allowlist_are_refused_unrequested() {
    let elsewhere = Server::start();
    for location in [
        // Another host entirely.
        "https://evil.example/SHA256SUMS.minisig".to_owned(),
        // A GitHub API host is not an asset host.
        "https://api.github.com/repos/arthjean/kori/releases/latest".to_owned(),
        // Plain HTTP to an allowed host.
        "http://github.com/arthjean/kori/releases/download/v99.0.0/SHA256SUMS.minisig".to_owned(),
        // Credentials on an allowed host.
        "https://user@github.com/arthjean/kori/releases/download/v99.0.0/SHA256SUMS.minisig"
            .to_owned(),
        // A loopback server other than the feed, which records whether it
        // was reached.
        format!("{}/SHA256SUMS.minisig", elsewhere.base()),
    ] {
        let sandbox = Sandbox::new("redirect-out");
        let feed = Server::start();
        feed.route("/SHA256SUMS.minisig", Reply::redirect(&location));
        sandbox
            .run_against(&feed, &["check"])
            .assert_reason("failed", "redirect_refused");
        assert_eq!(feed.paths(), ["/SHA256SUMS.minisig"], "{location}");
    }
    assert_eq!(elsewhere.connection_count(), 0);
}

#[test]
fn a_feed_that_never_answers_times_out_within_the_budget() {
    let sandbox = Sandbox::new("timeout");
    let feed = Server::silent();
    let started = Instant::now();
    sandbox
        .run_against(&feed, &["check"])
        .assert_reason("failed", "timeout");
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(31), "{elapsed:?}");
    assert!(elapsed >= Duration::from_secs(29), "{elapsed:?}");
}

#[test]
fn the_real_feed_is_github_and_never_its_api() {
    let sandbox = Sandbox::new("proxy");
    let proxy = RecordingProxy::start();
    let run = support::Run::from(
        sandbox
            .command()
            .env("HTTPS_PROXY", proxy.url())
            .args(["check"])
            .output_retry()
            .unwrap(),
    );
    run.assert_reason("failed", "network");
    let targets = proxy.targets();
    assert_eq!(
        targets.first().map(String::as_str),
        Some("CONNECT github.com:443 HTTP/1.1")
    );
    assert!(
        targets.iter().all(|t| !t.contains("api.github.com")),
        "{targets:?}"
    );
}

#[test]
fn a_non_loopback_feed_variable_is_ignored_with_a_warning() {
    let sandbox = Sandbox::new("feed-ignored");
    let proxy = RecordingProxy::start();
    let run = support::Run::from(
        sandbox
            .command()
            .env("HTTPS_PROXY", proxy.url())
            .env("KORI_UPDATE_FEED_URL", "https://evil.example/")
            .args(["check"])
            .output_retry()
            .unwrap(),
    );
    assert!(
        run.stderr.contains("KORI_UPDATE_FEED_URL"),
        "{}",
        run.stderr
    );
    assert_eq!(
        proxy.targets().first().map(String::as_str),
        Some("CONNECT github.com:443 HTTP/1.1")
    );
}
