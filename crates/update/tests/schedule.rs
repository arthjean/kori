// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The opt-in daily check, its recorded state, and the lock that keeps two
//! runs from acting at once. "No socket" is measured as zero connections on a
//! loopback feed the run is pointed at.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::time::{SystemTime, UNIX_EPOCH};

use support::{Sandbox, Server, release};

const DAY: u64 = 24 * 60 * 60;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn feed() -> Server {
    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));
    feed
}

fn write_config(sandbox: &Sandbox, text: &str) {
    std::fs::create_dir_all(sandbox.config_dir()).unwrap();
    std::fs::write(sandbox.config_dir().join("update.toml"), text).unwrap();
}

fn record_last_check(sandbox: &Sandbox, at: u64) {
    std::fs::create_dir_all(sandbox.state_dir()).unwrap();
    std::fs::write(
        sandbox.state_dir().join("update.json"),
        format!("{{\"last_check_at\":{at}}}"),
    )
    .unwrap();
}

fn last_check(sandbox: &Sandbox) -> Option<u64> {
    let bytes = std::fs::read(sandbox.state_dir().join("update.json")).ok()?;
    let state: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    state["last_check_at"].as_u64()
}

#[test]
fn automatic_checks_are_off_without_a_file() {
    let sandbox = Sandbox::new("default");
    let event = sandbox.run(&["config"]).assert_event("config");
    assert_eq!(event["auto_check"], false);
}

#[test]
fn turning_automatic_checks_on_writes_the_file() {
    let sandbox = Sandbox::new("on");
    let event = sandbox
        .run(&["config", "--auto-check", "on"])
        .assert_event("config");
    assert_eq!(event["auto_check"], true);
    let text = std::fs::read_to_string(sandbox.config_dir().join("update.toml")).unwrap();
    assert!(
        text.lines().any(|line| line == "auto_check = true"),
        "{text}"
    );
    assert_eq!(sandbox.run(&["config"]).event()["auto_check"], true);

    sandbox.run(&["config", "--auto-check", "off"]);
    assert_eq!(sandbox.run(&["config"]).event()["auto_check"], false);
}

#[test]
fn a_check_that_is_off_opens_no_socket() {
    let sandbox = Sandbox::new("off");
    let feed = feed();
    let run = sandbox.run_against(&feed, &["check", "--if-due"]);
    run.assert_event("skipped");
    assert_eq!(run.code, Some(0));
    assert_eq!(feed.connection_count(), 0);
    assert_eq!(last_check(&sandbox), None);
}

#[test]
fn a_check_made_within_a_day_opens_no_socket() {
    let sandbox = Sandbox::new("recent");
    write_config(&sandbox, "auto_check = true\n");
    let recent = now() - DAY + 60;
    record_last_check(&sandbox, recent);
    let feed = feed();
    sandbox
        .run_against(&feed, &["check", "--if-due"])
        .assert_event("skipped");
    assert_eq!(feed.connection_count(), 0);
    assert_eq!(last_check(&sandbox), Some(recent));
}

#[test]
fn a_due_check_runs_once_and_is_recorded() {
    for previous in [None, Some(now() - DAY), Some(now() - 3 * DAY)] {
        let sandbox = Sandbox::new("due");
        write_config(&sandbox, "auto_check = true\n");
        if let Some(at) = previous {
            record_last_check(&sandbox, at);
        }
        let feed = feed();
        let before = now();
        sandbox
            .run_against(&feed, &["check", "--if-due"])
            .assert_event("available");
        assert_eq!(feed.paths(), ["/SHA256SUMS.minisig", "/SHA256SUMS"]);
        let recorded = last_check(&sandbox).unwrap();
        assert!(recorded >= before && recorded <= now(), "{previous:?}");
    }
}

#[test]
fn an_unreadable_config_is_off_and_left_untouched() {
    let sandbox = Sandbox::new("unreadable");
    let garbage = "auto_check = [unterminated\n\u{1}";
    write_config(&sandbox, garbage);
    let path = sandbox.config_dir().join("update.toml");

    assert_eq!(sandbox.run(&["config"]).event()["auto_check"], false);
    let feed = feed();
    sandbox
        .run_against(&feed, &["check", "--if-due"])
        .assert_event("skipped");
    assert_eq!(feed.connection_count(), 0);

    // Not even an explicit choice overwrites what the operator may have meant.
    sandbox
        .run(&["config", "--auto-check", "on"])
        .assert_reason("failed", "config_unreadable");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), garbage);
}

#[test]
fn a_second_run_is_busy_while_the_lock_is_held() {
    let sandbox = Sandbox::new("busy");
    std::fs::create_dir_all(sandbox.state_dir()).unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sandbox.state_dir().join("update.lock"))
        .unwrap();
    held.try_lock().unwrap();

    let feed = feed();
    let run = sandbox.run_against(&feed, &["check"]);
    run.assert_event("busy");
    assert_eq!(run.code, Some(3));
    assert!(
        run.stderr.contains("Another update is in progress."),
        "{}",
        run.stderr
    );
    assert_eq!(feed.connection_count(), 0);

    drop(held);
    sandbox
        .run_against(&feed, &["check"])
        .assert_event("available");
}
