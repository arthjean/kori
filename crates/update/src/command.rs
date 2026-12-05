// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line, parsed into the commands `kori-update` runs.
//!
//! Whether a command holds the run lock is declared here, once per command, by
//! an exhaustive `match`: a new command does not compile until it states
//! whether it writes the install or the update state. The dispatcher takes the lock
//! from that answer alone, so no command can forget to.

use std::path::PathBuf;

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Version,
    Help,
    Run(Command),
}

/// A command that answers with one event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Verify a release directory offline.
    VerifyRelease(PathBuf),
    /// Ask the feed for the latest signed release.
    Check { if_due: bool },
    /// Print the update settings.
    ShowConfig,
    /// Change the daily check setting.
    SetConfig { auto_check: bool },
    /// Say how this copy was installed and which route an update may take.
    Status,
    /// Download, verify and stage the latest release: beside the live one
    /// for a tarball, or, with `--package`, the `.deb` or `.rpm` `install`
    /// hands to PackageKit.
    Download { package: bool },
    /// Install the package `download --package` verified, through
    /// PackageKit.
    Install,
    /// Switch a tarball install to a staged version.
    Apply(semver::Version),
    /// Wait for the window to exit, optionally apply a staged version,
    /// restart `korid`, prove it runs this release, and reopen the window.
    /// The arguments are a contract between releases: an older window spawns
    /// a newer `kori-update` with them.
    Restart {
        wait_pid: u32,
        apply: Option<semver::Version>,
    },
    /// Go back to the newest installed version below the live one.
    Rollback,
    /// Print the notes of a release, believed only when their digest is the
    /// one its signed manifest lists.
    Notes(semver::Version),
}

impl Command {
    /// Whether this command changes the install or `update.json`, and so
    /// runs only while it holds the run lock. `check` writes when it ran.
    pub fn needs_lock(&self) -> bool {
        match self {
            Command::Check { .. }
            | Command::Download { .. }
            | Command::Install
            | Command::Apply(_)
            | Command::Restart { .. }
            | Command::Rollback => true,
            // Reaches the network but writes nothing at all. The window runs
            // it when its popover opens, so holding the lock would answer
            // `busy` to the download or the restart clicked right after.
            Command::Notes(_)
            // Offline and limited to its own file, written by an atomic rename;
            // or, for `status`, reading only.
            | Command::VerifyRelease(_)
            | Command::ShowConfig
            | Command::SetConfig { .. }
            | Command::Status => false,
        }
    }

    /// The arguments that parse back into this command.
    #[cfg(test)]
    pub fn arguments(&self) -> Vec<String> {
        match self {
            Command::VerifyRelease(dir) => {
                vec!["verify-release".into(), dir.display().to_string()]
            }
            Command::Check { if_due: false } => vec!["check".into()],
            Command::Check { if_due: true } => vec!["check".into(), "--if-due".into()],
            Command::ShowConfig => vec!["config".into()],
            Command::SetConfig { auto_check } => vec![
                "config".into(),
                "--auto-check".into(),
                if *auto_check { "on" } else { "off" }.into(),
            ],
            Command::Status => vec!["status".into()],
            Command::Download { package: false } => vec!["download".into()],
            Command::Download { package: true } => {
                vec!["download".into(), "--package".into()]
            }
            Command::Install => vec!["install".into()],
            Command::Apply(version) => vec!["apply".into(), version.to_string()],
            Command::Restart { wait_pid, apply } => {
                let mut words = vec!["restart".into(), "--wait-pid".into(), wait_pid.to_string()];
                if let Some(version) = apply {
                    words.extend(["--apply".into(), version.to_string()]);
                }
                words
            }
            Command::Rollback => vec!["rollback".into()],
            Command::Notes(version) => vec!["notes".into(), version.to_string()],
        }
    }

    /// One instance of every form of every command.
    #[cfg(test)]
    pub fn samples() -> Vec<Command> {
        vec![
            Command::VerifyRelease(PathBuf::from("/nonexistent")),
            Command::Check { if_due: false },
            Command::Check { if_due: true },
            Command::ShowConfig,
            Command::SetConfig { auto_check: true },
            Command::SetConfig { auto_check: false },
            Command::Status,
            Command::Download { package: false },
            Command::Download { package: true },
            Command::Install,
            Command::Apply(semver::Version::new(99, 0, 0)),
            Command::Restart {
                wait_pid: 4242,
                apply: None,
            },
            Command::Restart {
                wait_pid: 4242,
                apply: Some(semver::Version::new(99, 0, 0)),
            },
            Command::Rollback,
            Command::Notes(semver::Version::new(99, 0, 0)),
        ]
    }
}

/// Parses the words after the program name, or `None` for a usage error.
pub fn parse(words: &[&str]) -> Option<Invocation> {
    let command = match words {
        ["--version"] => return Some(Invocation::Version),
        ["--help" | "-h"] => return Some(Invocation::Help),
        ["verify-release", dir] => Command::VerifyRelease(PathBuf::from(dir)),
        ["check"] => Command::Check { if_due: false },
        ["check", "--if-due"] => Command::Check { if_due: true },
        ["config"] => Command::ShowConfig,
        ["config", "--auto-check", "on"] => Command::SetConfig { auto_check: true },
        ["config", "--auto-check", "off"] => Command::SetConfig { auto_check: false },
        ["status"] => Command::Status,
        ["download"] => Command::Download { package: false },
        ["download", "--package"] => Command::Download { package: true },
        ["install"] => Command::Install,
        // A version, never a path: it names a directory under lib/kori.
        ["apply", version] => Command::Apply(semver::Version::parse(version).ok()?),
        ["restart", "--wait-pid", pid] => Command::Restart {
            wait_pid: pid.parse().ok()?,
            apply: None,
        },
        ["restart", "--wait-pid", pid, "--apply", version] => Command::Restart {
            wait_pid: pid.parse().ok()?,
            apply: Some(semver::Version::parse(version).ok()?),
        },
        ["rollback"] => Command::Rollback,
        ["notes", version] => Command::Notes(semver::Version::parse(version).ok()?),
        _ => return None,
    };
    Some(Invocation::Run(command))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A distinct number per variant. The `match` is exhaustive, so a new
    /// variant must be numbered here, and the test below then fails until
    /// `samples` holds it: the lock test cannot silently skip a command.
    fn variant(command: &Command) -> usize {
        match command {
            Command::VerifyRelease(_) => 0,
            Command::Check { .. } => 1,
            Command::ShowConfig => 2,
            Command::SetConfig { .. } => 3,
            Command::Status => 4,
            Command::Download { .. } => 5,
            Command::Install => 9,
            Command::Apply(_) => 6,
            Command::Restart { .. } => 7,
            Command::Rollback => 8,
            Command::Notes(_) => 10,
        }
    }
    const VARIANTS: usize = 11;

    #[test]
    fn the_samples_cover_every_command() {
        let mut seen = [false; VARIANTS];
        for command in Command::samples() {
            seen[variant(&command)] = true;
        }
        assert!(seen.iter().all(|seen| *seen), "{seen:?}");
    }

    #[test]
    fn every_sample_round_trips_through_the_parser() {
        for command in Command::samples() {
            let arguments = command.arguments();
            let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
            assert_eq!(parse(&words), Some(Invocation::Run(command)));
        }
    }

    /// The words a window of any release spawns the orchestrator with. They
    /// are written out here rather than built from `arguments`, so a change
    /// to the parser that an older window would trip over fails this test.
    #[test]
    fn restart_arguments_are_a_contract_between_releases() {
        assert_eq!(
            parse(&["restart", "--wait-pid", "1234"]),
            Some(Invocation::Run(Command::Restart {
                wait_pid: 1234,
                apply: None
            }))
        );
        assert_eq!(
            parse(&["restart", "--wait-pid", "1234", "--apply", "1.2.3"]),
            Some(Invocation::Run(Command::Restart {
                wait_pid: 1234,
                apply: Some(semver::Version::new(1, 2, 3))
            }))
        );
        for bad in [
            &["restart"][..],
            &["restart", "--wait-pid"],
            &["restart", "--wait-pid", "-1"],
            &["restart", "--wait-pid", "12", "--apply", "../1.2.3"],
            &["restart", "--apply", "1.2.3", "--wait-pid", "12"],
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn apply_takes_a_version_and_nothing_else() {
        for bad in ["../1.2.3", "1.2", "v1.2.3", "current", ""] {
            assert_eq!(parse(&["apply", bad]), None, "{bad}");
        }
    }
}
