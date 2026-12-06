// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Settings pages: the service, the devices, diagnostics and the product.
//!
//! The permanent home of the provenance the monitoring strip does not carry.
//! One row per fact, its name over its value, because that is what these are:
//! static facts an operator reads once, or quotes in a report. Each page is
//! laid out in Paneflow's Settings grammar: a heading, then sections of cards.

use gpui::{Context, Div, SharedString, div, prelude::*};

use crate::components::{ControlState, eyebrow};
use crate::shell::update::Run;
use crate::shell::visible::configuration_fact;
use crate::shell::{SettingsPage, Shell};
use crate::theme::{META_SEPARATOR, PRODUCT_NAME, UNOFFICIAL_NOTICE};

use super::segment::{segment, segmented};
use super::tab::SCREEN_TAB_BASE;
use super::{block, screen, setting_card, setting_line, setting_row};

/// The Network fact, by what the updater is set to do.
pub const NETWORK_MANUAL: &str =
    "No network request unless you check for updates. No listening TCP or UDP socket.";
pub const NETWORK_DAILY: &str =
    "One check a day with GitHub for a signed release. No listening TCP or UDP socket.";
/// With no updater installed, nothing in Kori opens a network socket.
pub const NETWORK_NONE: &str = "No network request, no listening TCP or UDP socket.";

/// The two stops of the daily-check switch.
const UPDATES_TAB_MANUAL: isize = SCREEN_TAB_BASE;
const UPDATES_TAB_DAILY: isize = SCREEN_TAB_BASE + 1;

/// How an operator exports diagnostics.
///
/// A sentence rather than a button. The window never sent `diagnostics`, so
/// the button it used to carry did nothing; the command line does exactly
/// this, writes JSON a report can quote, and works whether or not the window
/// is open. The row is the same with the daemon running or not: it states
/// where the export lives, which is true either way, and puts no disabled
/// control in front of the operator.
pub const DIAGNOSTICS_HINT: &str =
    "Run korictl diagnostics to export. Serial numbers are redacted.";

impl Shell {
    /// Every fact the screen states, as label and value: the Service card,
    /// then the Devices card.
    ///
    /// Built for the screen and for the key that decides whether a sample
    /// changed it, so the two cannot drift: a fact the screen shows is a fact
    /// the key compares. Nothing here moves with every sample. The sampling
    /// row used to add how long ago the last pass completed, which changed
    /// every second and was the only reason Settings ever needed to repaint.
    pub(crate) fn settings_facts(&self) -> Vec<(SharedString, SharedString)> {
        let mut facts = self.service_facts();
        facts.extend(self.device_settings());
        facts
    }

    fn service_facts(&self) -> Vec<(SharedString, SharedString)> {
        let (socket, version, config) = match self.link.status() {
            Some(status) => (
                status.socket_path.clone(),
                status.daemon_version.clone(),
                configuration_fact(&status.config),
            ),
            None => (
                "not connected".to_string(),
                "unknown".to_string(),
                "not available".to_string(),
            ),
        };
        let sampling = match self.link.telemetry() {
            Some(snapshot) => format!("Every {} ms", snapshot.interval_ms),
            None => "no telemetry".to_string(),
        };

        let mut facts: Vec<(SharedString, SharedString)> = vec![
            ("Socket".into(), socket.into()),
            ("Daemon version".into(), version.into()),
            ("Configuration".into(), config.into()),
            ("Sampling".into(), sampling.into()),
            ("Network".into(), self.network_fact().into()),
        ];
        for failure in self.link.failed_collectors() {
            facts.push((
                format!("{} collector", failure.collector.label()).into(),
                failure.detail.clone().into(),
            ));
        }
        facts
    }

    /// What Kori sends over the network, as the updater is set up. A daily
    /// check not yet read is the default, manual.
    pub(crate) fn network_fact(&self) -> &'static str {
        if self.update.setup.program.is_none() {
            NETWORK_NONE
        } else if self.update.auto_check == Some(true) {
            NETWORK_DAILY
        } else {
            NETWORK_MANUAL
        }
    }

    /// The Updates block: the daily check, set through `kori-update config`.
    /// Whether the daily-check switch can act, and what it says if not: no
    /// updater disables it, and a failed write keeps the value and says why.
    pub(crate) fn updates_control(&self) -> ControlState {
        if self.update.setup.program.is_none() {
            ControlState::disabled(crate::update::copy::NOT_INSTALLED)
        } else {
            match &self.update.config_error {
                Some(reason) => ControlState::error(reason.clone()),
                None => ControlState::Enabled,
            }
        }
    }

    fn updates_block(&self, cx: &mut Context<Self>) -> Div {
        let state = self.updates_control();
        let enabled = !state.is_disabled();
        let daily = self.update.auto_check == Some(true);
        let mut segments = Vec::new();
        for (value, label, tab) in [
            (false, "Manually", UPDATES_TAB_MANUAL),
            (true, "Daily", UPDATES_TAB_DAILY),
        ] {
            let id = format!("updates-{}", label.to_lowercase());
            let choice = segment(id.clone(), label, None, daily == value, enabled, tab)
                .debug_selector(move || id.clone());
            segments.push(if enabled {
                choice.on_click(cx.listener(move |shell, _, _, cx| {
                    shell.run_updater(Run::SetConfig(value), cx);
                }))
            } else {
                choice
            });
        }
        block(
            eyebrow("Updates"),
            setting_card([setting_line(
                "Check for updates",
                state.message().cloned(),
                segmented("updates-auto-check", segments),
            )
            .debug_selector(|| "settings-updates".to_string())]),
        )
    }

    pub(crate) fn settings(&self, cx: &mut Context<Self>) -> Div {
        let rows = |facts: Vec<(SharedString, SharedString)>| {
            facts
                .into_iter()
                .map(|(label, value)| setting_row(label, value))
                .collect::<Vec<_>>()
        };

        match self.settings_page {
            SettingsPage::Service => screen(
                "Service",
                "The background service this window reads from and writes through.",
            )
            .child(block(
                eyebrow("Connection"),
                setting_card(rows(self.service_facts())),
            ))
            .child(self.updates_block(cx)),
            SettingsPage::Devices => screen(
                "Devices",
                "Only the two allowlisted devices are ever opened.",
            )
            .child(block(
                eyebrow("Detected"),
                setting_card(rows(self.device_settings())),
            )),
            SettingsPage::Diagnostics => {
                screen("Diagnostics", "What to attach when you report a problem.").child(block(
                    eyebrow("Export"),
                    setting_card([div()
                        .debug_selector(|| "settings-diagnostics".to_string())
                        .child(setting_row("Export a report", DIAGNOSTICS_HINT))]),
                ))
            }
            SettingsPage::About => screen("About", "Which build this is, and what it is not.")
                .child(block(
                    eyebrow(PRODUCT_NAME),
                    setting_card(rows(about_facts())),
                )),
        }
    }

    /// Every device and everything known about it, for the diagnostics screen.
    ///
    /// The permanent home of the provenance the monitoring strip no longer
    /// carries. One row per device, in the same label-and-value shape as the
    /// service rows beside it, because that is what these are: static facts an
    /// operator reads once, or quotes in a report.
    ///
    /// The state is the first fragment rather than a colored word at the end.
    /// On this screen it is one more recorded fact, not a signal to act on; the
    /// screen that asks for action is the one that colors it.
    fn device_settings(&self) -> Vec<(SharedString, SharedString)> {
        if !self.link.devices_known() {
            return vec![(
                "Devices".into(),
                "Unknown until the background service answers.".into(),
            )];
        }
        let rows = self.link.device_rows();
        if rows.is_empty() {
            return vec![(
                "Devices".into(),
                "No supported NZXT device detected.".into(),
            )];
        }

        rows.into_iter()
            .map(|summary| {
                (
                    summary.name.clone().into(),
                    format!(
                        "{} {META_SEPARATOR} {} {META_SEPARATOR} {}",
                        summary.health.label(),
                        summary.id,
                        summary.detail()
                    )
                    .into(),
                )
            })
            .collect()
    }
}

/// What the About page states: the build and its standing.
pub(crate) fn about_facts() -> Vec<(SharedString, SharedString)> {
    vec![
        ("Version".into(), env!("CARGO_PKG_VERSION").into()),
        ("License".into(), "GPL-3.0-or-later".into()),
        ("Affiliation".into(), UNOFFICIAL_NOTICE.into()),
    ]
}
