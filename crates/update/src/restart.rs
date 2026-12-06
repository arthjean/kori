// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `restart` and `rollback`: putting a version into service and proving it
//! runs.
//!
//! The window spawns the *new* `kori-update` as `restart --wait-pid <its pid>
//! [--apply <version>]` and exits. This binary is the newer code, so it speaks
//! the new release's protocol, and it outlives the window because the window
//! starts it in its own process group. In order:
//!
//! 1. wait for the window to exit, through a pidfd, at most 10 s;
//! 2. with `--apply`, switch the tarball install (`switch::apply`);
//! 3. find `korid.service` on the session bus, and stop there, launching the
//!    window, when there is none: nothing is signalled;
//! 4. `Reload` when the unit file changed, then `RestartUnit`;
//! 5. wait, within the window US-012 measured, for a new daemon process to
//!    answer `Hello`, and compare its version with this binary's;
//! 6. on silence, switch a tarball update of this run back and restart the
//!    previous version;
//! 7. launch the stable `kori`, without a shell, and record the outcome.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kori_core::client::{Client, ClientError};
use kori_core::ipc::{IpcError, socket_path_from_env};
use semver::Version;

use crate::event::{Event, Failure, Outcome};
use crate::hooks;
use crate::install::Install;
use crate::local::{self, Dirs, Ended};
use crate::switch;
use crate::systemd::Korid;

/// How long the restarted daemon has to answer `Hello` with the expected
/// version. `docs/update-restart-validation.json` holds the measurement it
/// comes from (US-012: ten restarts on the owned Kraken, the slowest
/// answering in 954 ms, so the 20 s floor applies); a test keeps the two
/// equal.
pub const VALIDATION_WINDOW: Duration = Duration::from_secs(20);

/// How long the window has to exit before the restart goes on without it.
pub const WINDOW_EXIT_LIMIT: Duration = Duration::from_secs(10);

/// The pause between two looks at the daemon.
const POLL: Duration = Duration::from_millis(100);

/// The longest one `Hello` may block.
const HELLO_TIMEOUT: Duration = Duration::from_secs(1);

/// Everything `restart` reads.
pub struct Restart<'a> {
    pub dirs: &'a Dirs,
    pub install: &'a Install,
    pub system_root: &'a Path,
    /// This binary's version, which the restarted daemon must report.
    pub version: &'a str,
    pub wait_pid: u32,
    pub apply: Option<&'a Version>,
}

pub fn restart(job: &Restart<'_>, err: &mut dyn Write) -> Event {
    let waited = wait_for_exit(job.wait_pid, WINDOW_EXIT_LIMIT);
    let waited_ms = u64::try_from(waited.elapsed.as_millis()).unwrap_or(u64::MAX);
    local::log(
        job.dirs,
        err,
        &format!(
            "restart: waited {waited_ms} ms for the window (pid {}) to exit{}",
            job.wait_pid,
            if waited.exited {
                ""
            } else {
                ", then went on without it"
            }
        ),
    );

    let mut report = Report {
        dirs: job.dirs,
        install: job.install,
        expected: job.version.to_owned(),
        waited_ms,
        switch: None,
        root_command: None,
    };
    if let Some(version) = job.apply {
        match switch::apply(&switch::Apply {
            dirs: job.dirs,
            install: job.install,
            system_root: job.system_root,
            running: job.version,
            version,
        }) {
            Event::Applied {
                from,
                to,
                root_command,
                ..
            } => {
                local::log(job.dirs, err, &format!("restart: switched {from} to {to}"));
                if from != to {
                    report.switch = Some((from, to));
                }
                report.root_command = root_command;
            }
            other => {
                // Nothing switched: the operator gets the window they had.
                local::log(job.dirs, err, &format!("restart: apply ended {other:?}"));
                launch(job.install, job.dirs, err);
                return other;
            }
        }
    }

    let korid = match Korid::find() {
        Ok(korid) => korid,
        Err(why) => {
            local::log(
                job.dirs,
                err,
                &format!("restart: korid is not restarted ({})", why.as_str()),
            );
            return report.end(Outcome::DaemonUnmanaged, None, Some(why.as_str()), err);
        }
    };
    let window = hooks::validation_window(VALIDATION_WINDOW);
    match restart_and_validate(&korid, &report.expected, window, job.dirs, err) {
        Answer::Version(version) if version == report.expected => {
            report.end(Outcome::Ok, Some(version), None, err)
        }
        Answer::Version(version) => report.end(
            Outcome::VersionMismatch,
            Some(version),
            Some("version_mismatch"),
            err,
        ),
        Answer::OtherProtocol => report.end(
            Outcome::VersionMismatch,
            None,
            Some("unsupported_protocol"),
            err,
        ),
        Answer::Silent => match (report.switch.clone(), job.install.root.as_deref()) {
            (Some((from, to)), Some(root)) => {
                local::log(
                    job.dirs,
                    err,
                    &format!("restart: {to} did not answer, rolling back to {from}"),
                );
                if let Err(reason) = switch::switch_back(job.dirs, root, &from) {
                    local::log(
                        job.dirs,
                        err,
                        &format!("restart: the switch back failed: {reason:?}"),
                    );
                    return report.end(Outcome::DaemonFailed, None, Some("rollback_failed"), err);
                }
                let _ = korid.reset_failed();
                let back = restart_and_validate(&korid, &from, window, job.dirs, err);
                local::log(
                    job.dirs,
                    err,
                    &format!("restart: after the rollback, korid answered {back:?}"),
                );
                report.end(Outcome::RolledBack, None, Some("no_answer"), err)
            }
            _ => report.end(Outcome::DaemonFailed, None, Some("no_answer"), err),
        },
    }
}

/// What a restart ends with, built up as it goes.
struct Report<'a> {
    dirs: &'a Dirs,
    install: &'a Install,
    expected: String,
    waited_ms: u64,
    switch: Option<(String, String)>,
    root_command: Option<String>,
}

impl Report<'_> {
    /// Records the outcome, launches the window, and returns the final event.
    fn end(
        self,
        outcome: Outcome,
        daemon_version: Option<String>,
        reason: Option<&'static str>,
        err: &mut dyn Write,
    ) -> Event {
        let recorded = local::record_outcome(
            self.dirs,
            &Ended {
                outcome: outcome.as_str(),
                expected: self.expected.clone(),
                daemon_version: daemon_version.clone(),
                reason,
                switch: self.switch.clone(),
                waited_ms: Some(self.waited_ms),
                root_command: self.root_command.clone(),
            },
        );
        if recorded.is_err() {
            local::log(self.dirs, err, "restart: update.json could not be written");
        }
        local::log(
            self.dirs,
            err,
            &format!("restart: outcome {}", outcome.as_str()),
        );
        launch(self.install, self.dirs, err);
        let (from, to) = self.switch.unzip();
        Event::Restarted {
            outcome,
            expected: self.expected,
            daemon_version,
            reason: reason.map(str::to_owned),
            from,
            to,
            root_command: self.root_command,
        }
    }
}

/// `kori-update rollback`, run by the operator from a terminal when a new
/// version misbehaves: back to the newest installed version below the live
/// one, and `korid` restarted onto it. The window is not launched: it may be
/// what misbehaves.
pub fn rollback(dirs: &Dirs, install: &Install, err: &mut dyn Write) -> Event {
    let Some(root) = install.lib().and(install.root.as_deref()) else {
        return Event::Failed {
            reason: Failure::NotSelfUpdatable,
        };
    };
    let (Some(live), Some(previous)) = (switch::live_version(root), switch::previous_version(root))
    else {
        return Event::Failed {
            reason: Failure::NoPreviousVersion,
        };
    };
    if let Err(reason) = switch::switch_back(dirs, root, &previous) {
        return Event::Failed { reason };
    }
    local::log(
        dirs,
        err,
        &format!("rollback: switched {live} back to {previous}"),
    );
    let daemon_version = match Korid::find() {
        Ok(korid) => {
            let _ = korid.reset_failed();
            let window = hooks::validation_window(VALIDATION_WINDOW);
            match restart_and_validate(&korid, &previous, window, dirs, err) {
                Answer::Version(version) => Some(version),
                other => {
                    local::log(dirs, err, &format!("rollback: korid answered {other:?}"));
                    None
                }
            }
        }
        Err(why) => {
            local::log(
                dirs,
                err,
                &format!("rollback: korid is not restarted ({})", why.as_str()),
            );
            None
        }
    };
    // Recorded as the update from `previous` to `live`, undone: the version
    // left behind is the one the next `apply` removes.
    let _ = local::record_outcome(
        dirs,
        &Ended {
            outcome: Outcome::RolledBack.as_str(),
            expected: previous.clone(),
            daemon_version: daemon_version.clone(),
            reason: Some("operator"),
            switch: Some((previous.clone(), live.clone())),
            waited_ms: None,
            root_command: None,
        },
    );
    Event::RolledBack {
        from: live,
        to: previous,
        daemon_version,
    }
}

/// What the restarted daemon said.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Version(String),
    /// It refused this binary's protocol, so it is another release.
    OtherProtocol,
    /// No new daemon process answered within the window.
    Silent,
}

/// Reloads the unit files when the unit changed, restarts the unit, and waits
/// for a daemon process other than the one running before to answer `Hello`.
/// The old process is told apart by its PID, not by its version: an old
/// daemon answering in the instant before systemd stops it would otherwise
/// pass for a new one reporting the old version.
fn restart_and_validate(
    korid: &Korid,
    expected: &str,
    window: Duration,
    dirs: &Dirs,
    err: &mut dyn Write,
) -> Answer {
    if korid.restarted_by_its_package() {
        return await_version(expected, window, dirs, err);
    }
    if korid.needs_reload().unwrap_or(false) {
        let reloaded = korid.reload();
        local::log(
            dirs,
            err,
            &format!("restart: the unit changed, systemd reloaded: {reloaded:?}"),
        );
    }
    let before = korid.main_pid().unwrap_or(0);
    let started = Instant::now();
    if let Err(error) = korid.restart() {
        local::log(dirs, err, &format!("restart: RestartUnit failed: {error}"));
        return Answer::Silent;
    }
    let socket = socket_path_from_env();
    let deadline = started + window;
    while Instant::now() < deadline {
        let pid = korid.main_pid().unwrap_or(0);
        if pid != 0 && pid != before {
            match Client::connect_with_timeout(&socket, HELLO_TIMEOUT) {
                Ok(client) => {
                    local::log(
                        dirs,
                        err,
                        &format!(
                            "restart: korid (pid {pid}) answered {} after {} ms, {expected} expected",
                            client.daemon_version(),
                            started.elapsed().as_millis()
                        ),
                    );
                    return Answer::Version(client.daemon_version().to_owned());
                }
                Err(ClientError::Refused(IpcError::UnsupportedProtocol { .. })) => {
                    return Answer::OtherProtocol;
                }
                Err(_) => {}
            }
        }
        std::thread::sleep(POLL);
    }
    Answer::Silent
}

/// Waits for the machine's service to answer as `expected`.
///
/// The package's script restarted it while the package manager ran, so there
/// is nothing to restart: only an answer to wait for. The last version heard is
/// what a timeout reports, so a service still on the old binary is a version
/// mismatch rather than silence.
fn await_version(expected: &str, window: Duration, dirs: &Dirs, err: &mut dyn Write) -> Answer {
    let socket = socket_path_from_env();
    let started = Instant::now();
    let deadline = started + window;
    let mut heard = None;
    while Instant::now() < deadline {
        match Client::connect_with_timeout(&socket, HELLO_TIMEOUT) {
            Ok(client) if client.daemon_version() == expected => {
                local::log(
                    dirs,
                    err,
                    &format!(
                        "restart: the service answered {expected} after {} ms",
                        started.elapsed().as_millis()
                    ),
                );
                return Answer::Version(expected.to_owned());
            }
            Ok(client) => heard = Some(client.daemon_version().to_owned()),
            Err(ClientError::Refused(IpcError::UnsupportedProtocol { .. })) => {
                return Answer::OtherProtocol;
            }
            Err(_) => {}
        }
        std::thread::sleep(POLL);
    }
    local::log(
        dirs,
        err,
        &format!("restart: the service still answers {heard:?}, {expected} expected"),
    );
    heard.map_or(Answer::Silent, Answer::Version)
}

/// Starts the stable `kori` in its own process group, detached from this
/// process's stdio, and without a shell: the path is passed to `execve` as is.
fn launch(install: &Install, dirs: &Dirs, err: &mut dyn Write) {
    use std::os::unix::process::CommandExt;
    let spawned = Command::new(&install.kori)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let line = match spawned {
        Ok(child) => format!(
            "restart: launched {} (pid {})",
            install.kori.display(),
            child.id()
        ),
        Err(error) => format!(
            "restart: {} did not launch: {error}",
            install.kori.display()
        ),
    };
    local::log(dirs, err, &line);
}

/// How the wait for the window ended.
struct Waited {
    elapsed: Duration,
    exited: bool,
}

/// Waits for `pid` to exit, at most `limit`, through a pidfd: readable once
/// the process is gone, whoever its parent is. A PID that no longer exists
/// has already exited.
fn wait_for_exit(pid: u32, limit: Duration) -> Waited {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::process::{Pid, PidfdFlags, pidfd_open};

    let started = Instant::now();
    let done = |exited| Waited {
        elapsed: started.elapsed(),
        exited,
    };
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return done(true);
    };
    let Ok(fd) = pidfd_open(pid, PidfdFlags::empty()) else {
        return done(true);
    };
    loop {
        let left = limit.saturating_sub(started.elapsed());
        if left.is_zero() {
            return done(false);
        }
        let timeout = Timespec {
            tv_sec: i64::try_from(left.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(left.subsec_nanos()),
        };
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) => return done(false),
            Ok(_) => return done(true),
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return done(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The compiled-in window is the one the measurement on real hardware
    /// wrote, so changing either alone fails here.
    #[test]
    fn the_validation_window_is_the_measured_one() {
        let record: serde_json::Value =
            serde_json::from_str(include_str!("../../../docs/update-restart-validation.json"))
                .unwrap();
        assert_eq!(
            record["validation_window_s"].as_u64(),
            Some(VALIDATION_WINDOW.as_secs())
        );
        assert_eq!(record["restart_safe"], true);
    }

    #[test]
    fn a_process_that_already_exited_is_not_waited_for() {
        let mut child = Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        let waited = wait_for_exit(pid, Duration::from_secs(5));
        assert!(waited.exited);
        assert!(waited.elapsed < Duration::from_secs(1));
    }

    #[test]
    fn the_wait_ends_when_the_process_exits_and_stops_at_the_limit() {
        let mut child = Command::new("sleep").arg("0.3").spawn().unwrap();
        let waited = wait_for_exit(child.id(), Duration::from_secs(5));
        child.wait().unwrap();
        assert!(waited.exited);
        assert!(
            waited.elapsed >= Duration::from_millis(250),
            "{:?}",
            waited.elapsed
        );
        assert!(waited.elapsed < Duration::from_secs(4));

        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        let waited = wait_for_exit(child.id(), Duration::from_millis(300));
        let _ = child.kill();
        let _ = child.wait();
        assert!(!waited.exited);
        assert!(waited.elapsed >= Duration::from_millis(300));
    }
}
