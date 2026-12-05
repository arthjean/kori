// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The JSON lines `kori-update` prints, which are its whole interface.
//!
//! The window spawns `kori-update` and may be older or newer than it: after a
//! package upgrade the window still running is the previous release while the
//! updater on disk is the new one. Every line therefore carries `"schema": 1`,
//! and a field is only ever added, never renamed, within one schema number.

use std::io::Write;

use serde::Serialize;

/// The contract version stamped on every line.
pub const SCHEMA: u8 = 1;

/// Why a release was refused: something about it could not be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Signed without prehashing (`minisign -l`).
    LegacySignature,
    /// Signed by a key that is neither the current nor the `-next` key.
    UnknownKey,
    /// The signature does not match the manifest, or cannot be decoded.
    BadSignature,
    /// The signed comment is not exactly `kori <semver>`.
    BadComment,
    /// A file name in the manifest carries a version other than the signed one.
    VersionMismatch,
    /// A file above the size cap, refused before it is parsed.
    TooLarge,
    /// The manifest is not a list of `<sha256>  <file name>` lines.
    BadManifest,
}

/// Why a command could not finish: nothing was learned about the release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// No route to the feed: DNS, connection or TLS failure.
    Network,
    /// The whole check took longer than its time budget.
    Timeout,
    /// A redirect left the allowed hosts, left HTTPS, or carried credentials.
    RedirectRefused,
    /// More consecutive redirects than allowed.
    TooManyRedirects,
    /// The feed answered with a status this client does not act on.
    HttpStatus,
    /// A file `verify-release` needs is missing or unreadable.
    MissingFile,
    /// A compiled-in or test key does not decode.
    KeyUnreadable,
    /// No home directory to resolve the XDG directories from.
    NoHome,
    /// `update.toml` exists and does not parse, so it is not rewritten.
    ConfigUnreadable,
    /// A local file could not be written.
    Io,
    /// This install is updated by its package manager or by hand, not by
    /// `kori-update` itself.
    NotSelfUpdatable,
    /// The verified manifest lists no tarball for its version.
    NoArtifact,
    /// A downloaded file's SHA-256 is not the one the signed manifest states.
    DigestMismatch,
    /// A download or an unpacked archive grew past its cap.
    TooLarge,
    /// The archive holds a link, an absolute path, a `..` component, or an
    /// entry that is neither a file nor a directory.
    UnsafeArchive,
    /// The disk filled up while downloading or unpacking.
    NoSpace,
    /// `apply` named a version with no complete directory beside the live one.
    NotStaged,
    /// `rollback` found no installed version below the live one.
    NoPreviousVersion,
}

/// One event, the `event` field naming its kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// The manifest is signed by a trusted key for this version.
    Verified { version: String },
    /// The release could not be trusted, and nothing was downloaded.
    Refused { reason: Refusal },
    /// A verified release above the running version exists.
    Available { version: String },
    /// The latest verified release is not above the running version.
    UpToDate { version: String },
    /// The feed has no signed release yet.
    NoRelease,
    /// The command could not finish.
    Failed { reason: Failure },
    /// `--if-due` decided no check was due, and no socket was opened.
    Skipped,
    /// Another `kori-update` holds the lock, so this one did nothing.
    Busy,
    /// The update settings, as `config` reads them.
    Config { auto_check: bool },
    /// How this copy was installed, and so which route an update may take.
    Status(Box<Status>),
    /// A share of a download received, printed each time it passes a whole
    /// percent. Never a final event.
    Progress { percent: u8 },
    /// A verified release is unpacked beside the live version, and
    /// `orchestrator` is its `kori-update`, which finishes the update.
    Downloaded {
        version: String,
        orchestrator: String,
    },
    /// `current` now names `to`.
    Applied {
        from: String,
        to: String,
        unit_changed: bool,
        /// The commands an administrator runs when the release changes the
        /// device rule. Kori never writes under `/etc` itself.
        #[serde(skip_serializing_if = "Option::is_none")]
        root_command: Option<String>,
    },
    /// How `restart` ended. The window it reopened, if any, reads the same
    /// outcome from `update.json`, because this line may reach no reader.
    Restarted {
        outcome: Outcome,
        /// The version the daemon had to report.
        expected: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        daemon_version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// The switch this run made, and undid when `outcome` is
        /// `rolled_back`.
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        to: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        root_command: Option<String>,
    },
    /// `rollback` switched `current` from `from` back to `to`.
    RolledBack {
        from: String,
        to: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        daemon_version: Option<String>,
    },
}

/// How a `restart` ended, also kept in `update.json` as `outcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The daemon answered `Hello` with the orchestrator's version.
    Ok,
    /// No systemd unit to restart, or no session bus: nothing was signalled.
    DaemonUnmanaged,
    /// The restarted daemon answered with another version. No second restart
    /// is attempted.
    VersionMismatch,
    /// A tarball update whose daemon did not answer was switched back.
    RolledBack,
    /// The daemon did not answer, and no switch of this run can be undone.
    DaemonFailed,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::DaemonUnmanaged => "daemon_unmanaged",
            Outcome::VersionMismatch => "version_mismatch",
            Outcome::RolledBack => "rolled_back",
            Outcome::DaemonFailed => "daemon_failed",
        }
    }
}

/// What `status` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub method: Method,
    pub route: Route,
    /// The version of this `kori-update`.
    pub version: String,
    /// The prefix a tarball install lives under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// The stable paths of the three programs the window starts.
    pub kori: String,
    pub korid: String,
    pub kori_update: String,
}

/// How a copy of Kori was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// The versioned tarball layout, `<root>/lib/kori/<version>/`.
    Tarball,
    /// A tarball installed before the versioned layout: flat files in
    /// `<root>/bin`.
    TarballLegacy,
    Deb,
    Rpm,
    Aur,
    /// Anything else, a build from source included.
    Source,
}

/// Which way an update can reach this copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// `kori-update` downloads, stages and switches the version itself.
    #[serde(rename = "self")]
    SelfUpdate,
    /// The verified package is handed to PackageKit.
    Packagekit,
    /// The operator is told, and updates by the means the install came from.
    Notify,
}

impl Event {
    /// The process exit code that goes with this event as a final answer:
    /// 0 when the command did what it was asked, 1 for a failure, 2 for a
    /// refusal, and 3 when another run holds the lock.
    pub fn exit_code(&self) -> u8 {
        match self {
            Event::Failed { .. } => 1,
            Event::Restarted { outcome, .. } => match outcome {
                Outcome::Ok | Outcome::DaemonUnmanaged => 0,
                Outcome::VersionMismatch | Outcome::RolledBack | Outcome::DaemonFailed => 1,
            },
            Event::Refused { .. } => 2,
            Event::Busy => 3,
            _ => 0,
        }
    }
}

#[derive(Serialize)]
struct Line<'a> {
    schema: u8,
    #[serde(flatten)]
    event: &'a Event,
}

/// Prints one event as one line.
pub fn emit(out: &mut dyn Write, event: &Event) {
    let line = Line {
        schema: SCHEMA,
        event,
    };
    // Serializing a derived enum of strings and booleans cannot fail, and a
    // closed stdout leaves nobody to tell.
    if let Ok(text) = serde_json::to_string(&line) {
        let _ = writeln!(out, "{text}");
        let _ = out.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(event: &Event) -> String {
        let mut out = Vec::new();
        emit(&mut out, event);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn schema_comes_first_and_fields_follow_the_event() {
        assert_eq!(
            line(&Event::Verified {
                version: "1.2.3".into()
            }),
            "{\"schema\":1,\"event\":\"verified\",\"version\":\"1.2.3\"}\n"
        );
        assert_eq!(
            line(&Event::Refused {
                reason: Refusal::LegacySignature
            }),
            "{\"schema\":1,\"event\":\"refused\",\"reason\":\"legacy_signature\"}\n"
        );
        assert_eq!(
            line(&Event::NoRelease),
            "{\"schema\":1,\"event\":\"no_release\"}\n"
        );
    }
}
