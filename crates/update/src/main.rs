// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

//! `kori-update`, the only Kori program that opens a network socket.
//!
//! The window keeps refusing every HTTP request and `korid` stays confined to
//! Unix sockets by its unit; both guarantees hold because the network lives in
//! this separate process. The window spawns it on demand and reads one JSON
//! object per line from stdout (`event.rs`); an agent runs it the same way.
//! stderr carries prose for a person and is never parsed.
//!
//! A release is believed only through its signed manifest (`manifest.rs`),
//! fetched from GitHub's hosts alone (`feed.rs`).

mod command;
mod event;
mod feed;
mod keys;
mod local;
mod manifest;

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use command::{Command, Invocation};
use event::{Event, Failure, emit};
use feed::{CHECK_BUDGET, Client, Feed, FetchError};
use local::{Dirs, LockError};
use manifest::{Outcome, SIGNATURE, SUMS};

/// The version this binary is, which a release must exceed to be offered.
const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
Usage: kori-update <command>

Finds, verifies and installs Kori releases. Prints one JSON object per line on
stdout, each carrying \"schema\": 1; stderr is for people.

Commands:
  check [--if-due]          Ask GitHub for the latest signed release.
                            --if-due checks only when automatic checks are on
                            and the last one is a day old, and otherwise opens
                            no socket and prints \"skipped\".
  config                    Print the update settings.
  config --auto-check on|off
                            Turn the daily check on or off.
  verify-release <dir>      Verify <dir>/SHA256SUMS against
                            <dir>/SHA256SUMS.minisig, offline.
  --version                 Print the version.

Exit status: 0 done, 1 failed, 2 refused (the release could not be trusted),
3 busy (another kori-update is running), 64 usage error.

Environment:
  KORI_UPDATE_FEED_URL      A loopback base URL to fetch releases from instead
                            of GitHub. Any other host is ignored.
";

const USAGE_EXIT: u8 = 64;

fn main() -> ExitCode {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = run(
        &arguments,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    ExitCode::from(code)
}

fn run(arguments: &[OsString], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let words: Option<Vec<&str>> = arguments.iter().map(|a| a.to_str()).collect();
    let Some(words) = words else {
        return usage(err, "arguments must be UTF-8");
    };
    match command::parse(&words) {
        Some(Invocation::Version) => {
            let _ = writeln!(out, "kori-update {VERSION}");
            0
        }
        Some(Invocation::Help) => {
            let _ = write!(out, "{USAGE}");
            0
        }
        Some(Invocation::Run(command)) => {
            let event = execute(&command, &Dirs::from_env, err);
            emit(out, &event);
            event.exit_code()
        }
        None => usage(err, "unknown command"),
    }
}

fn usage(err: &mut dyn Write, problem: &str) -> u8 {
    let _ = write!(err, "kori-update: {problem}\n\n{USAGE}");
    USAGE_EXIT
}

fn failed(reason: Failure) -> Event {
    Event::Failed { reason }
}

/// Runs one command. The run lock is taken here and nowhere else, for every
/// command whose `needs_lock` says so, before the command does anything.
fn execute(
    command: &Command,
    dirs: &dyn Fn() -> Result<Dirs, Failure>,
    err: &mut dyn Write,
) -> Event {
    let _lock = if command.needs_lock() {
        let dirs = match dirs() {
            Ok(dirs) => dirs,
            Err(reason) => return failed(reason),
        };
        // Decided before the lock, and on local files alone: a check that is
        // not due opens no socket, takes no lock, and writes nothing.
        if let Command::Check { if_due: true } = command
            && !(local::auto_check(&dirs)
                && local::check_due(local::last_check(&dirs), local::now()))
        {
            return Event::Skipped;
        }
        match local::lock(&dirs) {
            Ok(lock) => Some(lock),
            Err(LockError::Busy) => {
                let _ = writeln!(err, "kori-update: Another update is in progress.");
                return Event::Busy;
            }
            Err(LockError::Failed(reason)) => return failed(reason),
        }
    } else {
        None
    };
    let result = match command {
        Command::VerifyRelease(dir) => return verify_release(dir, err),
        Command::Check { .. } => dirs().map(|dirs| check(&dirs, err)),
        Command::ShowConfig => dirs().map(|dirs| Event::Config {
            auto_check: local::auto_check(&dirs),
        }),
        Command::SetConfig { auto_check } => dirs().map(|dirs| set_config(&dirs, *auto_check)),
    };
    result.unwrap_or_else(failed)
}

fn verify_release(dir: &Path, err: &mut dyn Write) -> Event {
    let keys = match keys::trusted(err) {
        Ok(keys) => keys,
        Err(reason) => return failed(reason),
    };
    match manifest::verify_dir(dir, &keys) {
        Ok(release) => Event::Verified {
            version: release.version.to_string(),
        },
        Err(Outcome::Refused(reason)) => Event::Refused { reason },
        Err(Outcome::Failed(reason)) => failed(reason),
    }
}

/// The check itself, run with the lock held.
fn check(dirs: &Dirs, err: &mut dyn Write) -> Event {
    let keys = match keys::trusted(err) {
        Ok(keys) => keys,
        Err(reason) => return failed(reason),
    };
    let feed = Feed::from_env(err);

    // Recorded when the attempt starts, so an offline machine is asked again
    // tomorrow rather than every hour.
    if let Err(reason) = local::record_check(dirs, local::now()) {
        return failed(reason);
    }

    let client = Client::new(CHECK_BUDGET);
    // The signature first: a release without one is not a release this client
    // will act on, so its manifest is not even requested.
    let signature = match client.fetch(&feed, SIGNATURE) {
        Ok(bytes) => bytes,
        Err(FetchError::NotFound) => return Event::NoRelease,
        Err(error) => return fetch_event(error),
    };
    let sums = match client.fetch(&feed, SUMS) {
        Ok(bytes) => bytes,
        Err(FetchError::NotFound) => return failed(Failure::HttpStatus),
        Err(error) => return fetch_event(error),
    };
    let release = match manifest::verify(&sums, &signature, &keys) {
        Ok(release) => release,
        Err(reason) => return Event::Refused { reason },
    };
    let running = match semver::Version::parse(VERSION) {
        Ok(version) => version,
        Err(_) => return failed(Failure::Io),
    };
    let version = release.version.to_string();
    // A signed release at or below the running version is either the one
    // installed or an older one replayed; neither is offered.
    if is_newer(&release.version, &running) {
        Event::Available { version }
    } else {
        Event::UpToDate { version }
    }
}

/// Whether `release` is above `running` in SemVer precedence. Not `>`:
/// semver's `Ord` also orders build metadata, which precedence ignores, so a
/// signed `1.2.3+rebuild` would otherwise be offered to 1.2.3 as an update.
fn is_newer(release: &semver::Version, running: &semver::Version) -> bool {
    release.cmp_precedence(running).is_gt()
}

fn fetch_event(error: FetchError) -> Event {
    match error {
        FetchError::NotFound => failed(Failure::HttpStatus),
        FetchError::Failed(reason) => failed(reason),
        FetchError::Refused(reason) => Event::Refused { reason },
    }
}

fn set_config(dirs: &Dirs, auto_check: bool) -> Event {
    match local::set_auto_check(dirs, auto_check) {
        Ok(()) => Event::Config {
            auto_check: local::auto_check(dirs),
        },
        Err(reason) => failed(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_words(words: &[&str]) -> (u8, String, String) {
        let arguments: Vec<OsString> = words.iter().map(OsString::from).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&arguments, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn unknown_commands_are_usage_errors() {
        for words in [
            &[][..],
            &["install"],
            &["check", "--now"],
            &["config", "--auto-check", "yes"],
        ] {
            let (code, out, err) = run_words(words);
            assert_eq!(code, USAGE_EXIT, "{words:?}");
            assert!(out.is_empty());
            assert!(err.contains("Usage: kori-update"));
        }
    }

    /// With the lock held, every command that declares it needs the lock
    /// answers `busy` before doing anything, and leaves no trace.
    #[test]
    fn every_locked_command_is_busy_while_another_run_holds_the_lock() {
        let root = std::env::temp_dir().join(format!("kori-update-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dirs = Dirs {
            config: root.join("config/kori"),
            state: root.join("state/kori"),
        };
        // `check --if-due` is due: on, and never checked.
        local::set_auto_check(&dirs, true).unwrap();
        let held = local::lock(&dirs).unwrap();

        let locked: Vec<Command> = Command::samples()
            .into_iter()
            .filter(Command::needs_lock)
            .collect();
        assert!(!locked.is_empty());
        for command in locked {
            let mut err = Vec::new();
            let event = execute(&command, &|| Ok(dirs.clone()), &mut err);
            assert_eq!(event, Event::Busy, "{command:?}");
            assert_eq!(event.exit_code(), 3);
            assert!(
                String::from_utf8(err)
                    .unwrap()
                    .contains("Another update is in progress.")
            );
            assert_eq!(local::last_check(&dirs), None, "{command:?} acted");
        }

        drop(held);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_a_higher_precedence_is_newer() {
        let v = |text: &str| semver::Version::parse(text).unwrap();
        assert!(is_newer(&v("1.2.4"), &v("1.2.3")));
        assert!(is_newer(&v("1.2.3"), &v("1.2.3-rc.1")));
        assert!(!is_newer(&v("1.2.3"), &v("1.2.3")));
        assert!(!is_newer(&v("1.2.2"), &v("1.2.3")));
        assert!(!is_newer(&v("1.2.3+rebuild"), &v("1.2.3")));
        assert!(!is_newer(&v("1.2.3-rc.1"), &v("1.2.3")));
    }

    #[test]
    fn version_names_the_binary() {
        let (code, out, _) = run_words(&["--version"]);
        assert_eq!(code, 0);
        assert_eq!(out, format!("kori-update {VERSION}\n"));
    }
}
