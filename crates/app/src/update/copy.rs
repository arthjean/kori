// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the update button says, state by state, in the PRD's words.
//!
//! The sentences of Edge Cases & Error States are written once here. A
//! failure the table has no row for (a download or an install that failed for
//! another reason, an updater that stopped without answering, an outcome
//! other than its four) has one sentence of the same shape, recorded in the
//! PRD beside the table.

use super::line::LastOutcome;
use super::machine::{Detail, Reason, Route, Step, UpdateState};

pub const CHECK: &str = "Check for updates";
pub const CHECKING: &str = "Checking for updates\u{2026}";
pub const UP_TO_DATE: &str = "Kori is up to date";
pub const NO_RELEASE: &str = "No signed release is available yet.";
pub const RESTART_NEEDED: &str = "Restart to finish update";
pub const NOT_INSTALLED: &str = "The updater is not installed.";
pub const BUSY: &str = "Another update is in progress.";
pub const CANCELLED: &str = "Update cancelled.";
pub const CHECK_FAILED: &str = "Could not check for updates. Click to retry.";
pub const BAD_SIGNATURE: &str = "The release signature did not verify. Nothing was installed.";
pub const CRASHED: &str = "The updater stopped before it finished. Click to retry.";
pub const UNMANAGED: &str = "Restart korid yourself: it is not run by systemd.";
/// A confirmed restart waits for the daily check running beside it.
pub const RESTART_WAITING: &str = "Restarting once the update check ends\u{2026}";

/// The confirmation before a restart.
pub const CONFIRM_TITLE: &str = "Restart Kori to finish the update?";
pub const CONFIRM_RESTART: &str = "Restart";
pub const CONFIRM_LATER: &str = "Not now";

pub fn confirm_body(version: &str) -> String {
    format!("The window closes and the background service restarts on {version}.")
}

/// The release page a notify route opens.
pub fn release_page(version: &str) -> String {
    format!("https://github.com/arthjean/kori/releases/tag/v{version}")
}

fn manual(command: &str) -> String {
    format!("Run this in a terminal (copied): {command}")
}

/// The sentence the button's tooltip shows for `state`.
pub fn tooltip(state: &UpdateState) -> String {
    match state {
        UpdateState::Unavailable { reason } => reason.clone(),
        UpdateState::Idle => CHECK.to_owned(),
        UpdateState::Checking => CHECKING.to_owned(),
        UpdateState::UpToDate {
            detail: Detail::None,
        } => UP_TO_DATE.to_owned(),
        UpdateState::UpToDate {
            detail: Detail::NoRelease,
        } => NO_RELEASE.to_owned(),
        UpdateState::Available {
            version,
            route: Route::Notify,
        } => format!("Update {version} is available. Click to open the release page."),
        UpdateState::Available { version, .. } => format!("Update {version} ready to download"),
        UpdateState::Downloading { percent, .. } => with_percent("Downloading update", *percent),
        UpdateState::Installing { percent, .. } => with_percent("Installing update", *percent),
        UpdateState::Ready { version, .. } => {
            format!("Update {version} downloaded. Click to restart and install.")
        }
        UpdateState::RestartNeeded => RESTART_NEEDED.to_owned(),
        UpdateState::Failed {
            step,
            reason,
            version,
        } => failure(*step, reason, version.as_deref().unwrap_or("the update")),
    }
}

/// While PackageKit cannot tell (`percent` null), the sentence carries no
/// number rather than a made-up one.
fn with_percent(lead: &str, percent: Option<u8>) -> String {
    match percent {
        Some(percent) => format!("{lead} ({percent}%)"),
        None => format!("{lead}\u{2026}"),
    }
}

fn failure(step: Step, reason: &Reason, version: &str) -> String {
    match (step, reason) {
        (_, Reason::UpdaterCrashed) => CRASHED.to_owned(),
        (_, Reason::Refused(_)) => BAD_SIGNATURE.to_owned(),
        (_, Reason::Manual { command }) => manual(command),
        (Step::Check, Reason::Failed(_)) => CHECK_FAILED.to_owned(),
        (Step::Download, Reason::Failed(reason)) if reason == "no_space" => {
            format!("Not enough disk space to download {version}.")
        }
        (Step::Download, Reason::Failed(_)) => {
            format!("Could not download {version}. Click to retry.")
        }
        (Step::Install, Reason::Failed(_)) => {
            format!("The system could not install {version}. Click to retry.")
        }
    }
}

/// The sentence for how the last restart ended, shown once after it.
pub fn outcome(last: &LastOutcome) -> String {
    let expected = last
        .expected_version
        .as_deref()
        .unwrap_or("the new version");
    let mut sentence = match last.outcome.as_str() {
        "ok" => format!("Kori was updated to {expected}."),
        "daemon_unmanaged" => UNMANAGED.to_owned(),
        // `kori-update rollback`, asked for from a terminal: nothing failed.
        "rolled_back" if last.reason.as_deref() == Some("operator") => format!(
            "Kori was rolled back to {}.",
            last.from.as_deref().unwrap_or(expected),
        ),
        "rolled_back" => format!(
            "Update to {} did not start. Kori rolled back to {}.",
            last.to.as_deref().unwrap_or(expected),
            last.from.as_deref().unwrap_or("the previous version"),
        ),
        "daemon_failed" => format!("The service did not start on {expected}."),
        "version_mismatch" => match &last.daemon_version {
            Some(daemon) => format!("The service answered {daemon} instead of {expected}."),
            None => format!("The service refused to speak with {expected}."),
        },
        other => format!("The last restart ended with {other}."),
    };
    if let Some(command) = &last.root_command {
        sentence.push_str(" This release changes the device rule. Run (copied): ");
        sentence.push_str(command);
    }
    sentence
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(step: Step, reason: Reason) -> UpdateState {
        UpdateState::Failed {
            step,
            reason,
            version: Some("9.9.9".into()),
        }
    }

    #[test]
    fn every_state_reads_the_sentence_the_prd_gives_it() {
        let cases = [
            (UpdateState::Idle, "Check for updates"),
            (UpdateState::Checking, "Checking for updates\u{2026}"),
            (
                UpdateState::UpToDate {
                    detail: Detail::None,
                },
                "Kori is up to date",
            ),
            (
                UpdateState::UpToDate {
                    detail: Detail::NoRelease,
                },
                "No signed release is available yet.",
            ),
            (
                UpdateState::Available {
                    version: "9.9.9".into(),
                    route: Route::SelfUpdate,
                },
                "Update 9.9.9 ready to download",
            ),
            (
                UpdateState::Available {
                    version: "9.9.9".into(),
                    route: Route::Packagekit,
                },
                "Update 9.9.9 ready to download",
            ),
            (
                UpdateState::Available {
                    version: "9.9.9".into(),
                    route: Route::Notify,
                },
                "Update 9.9.9 is available. Click to open the release page.",
            ),
            (
                UpdateState::Downloading {
                    version: "9.9.9".into(),
                    percent: Some(42),
                },
                "Downloading update (42%)",
            ),
            (
                UpdateState::Installing {
                    version: "9.9.9".into(),
                    percent: Some(7),
                },
                "Installing update (7%)",
            ),
            (
                UpdateState::Ready {
                    version: "9.9.9".into(),
                    orchestrator: "/x".into(),
                },
                "Update 9.9.9 downloaded. Click to restart and install.",
            ),
            (UpdateState::RestartNeeded, "Restart to finish update"),
            (
                UpdateState::Unavailable {
                    reason: NOT_INSTALLED.into(),
                },
                "The updater is not installed.",
            ),
            (
                failed(Step::Check, Reason::Failed("network".into())),
                "Could not check for updates. Click to retry.",
            ),
            (
                failed(Step::Check, Reason::Refused("bad_signature".into())),
                "The release signature did not verify. Nothing was installed.",
            ),
            (
                failed(Step::Download, Reason::Failed("no_space".into())),
                "Not enough disk space to download 9.9.9.",
            ),
            (
                failed(
                    Step::Install,
                    Reason::Manual {
                        command: "sudo dnf install /c/kori.rpm".into(),
                    },
                ),
                "Run this in a terminal (copied): sudo dnf install /c/kori.rpm",
            ),
        ];
        for (state, sentence) in cases {
            assert_eq!(tooltip(&state), sentence, "{state:?}");
        }
    }

    #[test]
    fn each_outcome_reads_its_row() {
        let last = |outcome: &str| LastOutcome {
            outcome: outcome.into(),
            at: 1,
            expected_version: Some("0.1.3".into()),
            daemon_version: None,
            reason: None,
            from: Some("0.1.1".into()),
            to: Some("0.1.3".into()),
            root_command: None,
        };
        assert_eq!(
            outcome(&last("rolled_back")),
            "Update to 0.1.3 did not start. Kori rolled back to 0.1.1."
        );
        assert_eq!(
            outcome(&last("daemon_failed")),
            "The service did not start on 0.1.3."
        );
        assert_eq!(outcome(&last("daemon_unmanaged")), UNMANAGED);
        // `rollback` records the switch it undid as `from` the version it
        // went back to, `to` the one it left (`restart::rollback`).
        let mut asked = last("rolled_back");
        asked.reason = Some("operator".into());
        assert_eq!(outcome(&asked), "Kori was rolled back to 0.1.1.");
        let mut changed = last("ok");
        changed.root_command = Some("sudo cp a b".into());
        assert_eq!(
            outcome(&changed),
            "Kori was updated to 0.1.3. This release changes the device rule. Run (copied): sudo cp a b"
        );
    }
}
