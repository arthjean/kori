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
mod hooks;
mod install;
mod keys;
mod local;
mod manifest;
mod package;
mod restart;
mod stage;
mod switch;
mod systemd;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use command::{Command, Invocation};
use event::{Event, Failure, emit};
use feed::{CHECK_BUDGET, Client, DOWNLOAD_BUDGET, DownloadError, Feed, FetchError};
use install::Install;
use local::{Dirs, LockError};
use manifest::{Outcome, Release, SIGNATURE, SUMS};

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
  status                    Say how this copy was installed, which route an
                            update may take, and the stable paths of kori,
                            korid and kori-update.
  download                  Download the latest signed release's tarball,
                            check its digest and unpack it beside the live
                            version. Tarball installs only; prints progress
                            lines, then \"downloaded\".
  download --package        The same for a .deb or .rpm install: download
                            and check the release's package, for install.
  install                   Hand the package download --package verified to
                            PackageKit, which asks for the administrator
                            password. Prints \"installed\", \"cancelled\",
                            or \"manual\" with the command that installs it
                            from a terminal when PackageKit cannot.
  apply <version>           Switch a tarball install to a downloaded version
                            in one atomic step, keeping the previous one.
  restart --wait-pid <pid> [--apply <version>]
                            Wait for the window <pid> to exit, apply
                            <version> if given, restart korid through
                            systemd, check it answers with this version, roll
                            a tarball update back if it does not, and reopen
                            the window. Logs to $XDG_STATE_HOME/kori/update.log.
  rollback                  Switch a tarball install back to the newest
                            version below the live one and restart korid.
  notes <version>           Print the release notes of <version>, the latest
                            signed release, only if their SHA-256 is the one
                            its signed manifest lists.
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
            let event = execute(&command, &Context::from_env, out, err);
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

/// What a command reads about the machine it runs on.
#[derive(Debug, Clone)]
struct Context {
    dirs: Dirs,
    /// This executable, from which the install is detected.
    exe: PathBuf,
    /// `/`, or a fixture tree in a debug build's tests.
    system_root: PathBuf,
}

impl Context {
    fn from_env() -> Result<Self, Failure> {
        Ok(Self {
            dirs: Dirs::from_env()?,
            exe: std::env::current_exe().map_err(|_| Failure::Io)?,
            system_root: hooks::system_root(),
        })
    }

    fn install(&self) -> Install {
        install::detect(&self.exe, &self.system_root, &self.dirs.unit_file())
    }
}

/// Runs one command. The run lock is taken here and nowhere else, for every
/// command whose `needs_lock` says so, before the command does anything; with
/// it held, what a killed run left is swept first.
fn execute(
    command: &Command,
    context: &dyn Fn() -> Result<Context, Failure>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Event {
    let _lock = if command.needs_lock() {
        let dirs = match context() {
            Ok(context) => context.dirs,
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
            Ok(lock) => {
                if let Ok(context) = context() {
                    stage::sweep(&context.dirs, context.install().lib().as_deref());
                }
                Some(lock)
            }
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
        Command::Check { .. } => context().map(|context| check(&context.dirs, err)),
        Command::ShowConfig => context().map(|context| Event::Config {
            auto_check: local::auto_check(&context.dirs),
        }),
        Command::SetConfig { auto_check } => {
            context().map(|context| set_config(&context.dirs, *auto_check))
        }
        Command::Status => context().map(|context| {
            let mut status = context.install().status(VERSION);
            status.last_outcome = local::last_outcome(&context.dirs);
            Event::Status(Box::new(status))
        }),
        Command::Download { package } => {
            context().map(|context| download(&context, *package, out, err))
        }
        Command::Install => context()
            .map(|context| package::install(&context.dirs, &context.install(), VERSION, out, err)),
        Command::Restart { wait_pid, apply } => context().map(|context| {
            restart::restart(
                &restart::Restart {
                    dirs: &context.dirs,
                    install: &context.install(),
                    system_root: &context.system_root,
                    version: VERSION,
                    wait_pid: *wait_pid,
                    apply: apply.as_ref(),
                },
                err,
            )
        }),
        Command::Rollback => {
            context().map(|context| restart::rollback(&context.dirs, &context.install(), err))
        }
        Command::Notes(version) => return notes(version, err),
        Command::Apply(version) => context().map(|context| {
            switch::apply(&switch::Apply {
                dirs: &context.dirs,
                install: &context.install(),
                system_root: &context.system_root,
                running: VERSION,
                version,
            })
        }),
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
    let feed = Feed::from_env(err);
    // Recorded when the attempt starts, so an offline machine is asked again
    // tomorrow rather than every hour.
    if let Err(reason) = local::record_check(dirs, local::now()) {
        return failed(reason);
    }
    let client = Client::new(CHECK_BUDGET);
    match latest(&client, &feed, err) {
        Ok(Latest::Newer(release)) => Event::Available {
            version: release.version.to_string(),
        },
        Ok(Latest::NotNewer(version)) => Event::UpToDate { version },
        Err(event) => *event,
    }
}

/// What the feed's latest signed release is to this binary.
enum Latest {
    Newer(Release),
    /// A signed release at or below the running version: the one installed,
    /// or an older one replayed. Neither is offered.
    NotNewer(String),
}

/// Fetches and verifies the latest release, or the event that ends the run,
/// boxed because `restarted` makes an `Event` large.
fn latest(client: &Client, feed: &Feed, err: &mut dyn Write) -> Result<Latest, Box<Event>> {
    let keys = keys::trusted(err).map_err(failed)?;
    // The signature first: a release without one is not a release this client
    // will act on, so its manifest is not even requested.
    let signature = match client.fetch(feed, SIGNATURE) {
        Ok(bytes) => bytes,
        Err(FetchError::NotFound) => return Err(Event::NoRelease.into()),
        Err(error) => return Err(fetch_event(error).into()),
    };
    let sums = match client.fetch(feed, SUMS) {
        Ok(bytes) => bytes,
        Err(error) => return Err(fetch_event(error).into()),
    };
    let release =
        manifest::verify(&sums, &signature, &keys).map_err(|reason| Event::Refused { reason })?;
    let running = semver::Version::parse(VERSION).map_err(|_| failed(Failure::Io))?;
    if is_newer(&release.version, &running) {
        Ok(Latest::Newer(release))
    } else {
        Ok(Latest::NotNewer(release.version.to_string()))
    }
}

/// The notes of `version`, without the lock, since nothing is written. They
/// are fetched from the same feed as the manifest that lists them, so only
/// the latest release has a manifest this run can verify them against: any
/// other version is `not_latest`, and nothing is printed but the event.
fn notes(version: &semver::Version, err: &mut dyn Write) -> Event {
    let feed = Feed::from_env(err);
    let client = Client::new(CHECK_BUDGET);
    let release = match verified_release(&client, &feed, err) {
        Ok(release) => release,
        Err(event) => return *event,
    };
    if release.version.cmp_precedence(version).is_ne() {
        return failed(Failure::NotLatest);
    }
    let Some(entry) = release
        .entries
        .iter()
        .find(|entry| entry.name == manifest::NOTES)
    else {
        return failed(Failure::NoArtifact);
    };
    // Capped at 64 KiB by `fetch`, which refuses a longer body unread.
    let bytes = match client.fetch(&feed, manifest::NOTES) {
        Ok(bytes) => bytes,
        Err(FetchError::Refused(_)) => return failed(Failure::TooLarge),
        Err(error) => return fetch_event(error),
    };
    if stage::sha256_hex(&bytes) != entry.sha256 {
        return failed(Failure::DigestMismatch);
    }
    match String::from_utf8(bytes) {
        Ok(text) => Event::Notes {
            version: release.version.to_string(),
            text,
        },
        Err(_) => failed(Failure::DigestMismatch),
    }
}

/// The latest signed release whatever its version, for `notes`.
fn verified_release(
    client: &Client,
    feed: &Feed,
    err: &mut dyn Write,
) -> Result<Release, Box<Event>> {
    let keys = keys::trusted(err).map_err(failed)?;
    let signature = match client.fetch(feed, SIGNATURE) {
        Ok(bytes) => bytes,
        Err(FetchError::NotFound) => return Err(Event::NoRelease.into()),
        Err(error) => return Err(fetch_event(error).into()),
    };
    let sums = client
        .fetch(feed, SUMS)
        .map_err(|error| Box::new(fetch_event(error)))?;
    manifest::verify(&sums, &signature, &keys).map_err(|reason| Event::Refused { reason }.into())
}

/// Downloads and stages the latest release, with the lock held. An install
/// the asked route does not update is refused before any request: without
/// `--package`, one `kori-update` does not update itself, with nothing
/// written under its root; with it, one no package installed.
fn download(context: &Context, package: bool, out: &mut dyn Write, err: &mut dyn Write) -> Event {
    let install = context.install();
    let root = if package {
        if install.route != event::Route::Packagekit {
            return failed(Failure::NotPackageInstall);
        }
        None
    } else {
        match install.lib().and(install.root.clone()) {
            Some(root) => Some(root),
            None => return failed(Failure::NotSelfUpdatable),
        }
    };
    let feed = Feed::from_env(err);
    let client = Client::new(DOWNLOAD_BUDGET);
    let release = match latest(&client, &feed, err) {
        Ok(Latest::Newer(release)) => release,
        Ok(Latest::NotNewer(version)) => return Event::UpToDate { version },
        Err(event) => return *event,
    };
    let mut fetch = |asset: &str, sink: &mut feed::Sink<'_>| -> Result<(), Failure> {
        client
            .download(&feed, asset, stage::MAX_ARTIFACT_BYTES, sink)
            .map_err(|error| match error {
                DownloadError::Fetch(FetchError::Failed(reason)) => reason,
                DownloadError::Fetch(FetchError::NotFound) => Failure::HttpStatus,
                DownloadError::Fetch(FetchError::Refused(_)) | DownloadError::TooLarge => {
                    Failure::TooLarge
                }
                DownloadError::Sink(error) if error.kind() == std::io::ErrorKind::StorageFull => {
                    Failure::NoSpace
                }
                DownloadError::Sink(_) => Failure::Io,
            })
    };
    let Some(root) = root else {
        return package::download(&context.dirs, &install, &release, &mut fetch, out);
    };
    // A flat install moves into the versioned layout first, at its own
    // version, so `kori --version` does not change: the orchestrator staged
    // next to it then finds `current`, and detects a tarball install.
    if install.method == event::Method::TarballLegacy
        && let Err(reason) = switch::adopt(&root, VERSION)
    {
        return failed(reason);
    }
    stage::download(
        stage::Download {
            dirs: &context.dirs,
            root: &root,
            release: &release,
            fetch: &mut fetch,
        },
        out,
    )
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
            &["install", "--now"],
            &["download", "--tarball"],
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
            cache: root.join("cache/kori"),
            units: root.join("config/systemd/user"),
        };
        let context = Context {
            dirs: dirs.clone(),
            exe: root.join("lib/kori/1.0.0/bin/kori-update"),
            system_root: root.clone(),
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
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let event = execute(&command, &|| Ok(context.clone()), &mut out, &mut err);
            assert!(out.is_empty(), "{command:?} printed before answering");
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
