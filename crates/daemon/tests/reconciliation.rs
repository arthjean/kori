// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! What the daemon settles on its own clock.
//!
//! Neither of these opens a client until after the fact. That is the point: the
//! reconciliation guards writes this daemon made, and a write does not stop
//! needing a guard because nobody is looking at it. Both used to hang off a
//! telemetry request, so a machine with the window closed never noticed.

mod common;

use std::time::Duration;

use kori_core::diagnostics::{EventKind, Severity};
use kori_core::display::DisplayMode;
use kori_core::ipc::HardwareState;
use kori_core::profile::{Channel, CoolingProgram};

use common::{FAST_INTERVAL, Harness, apply, preset};

/// The panel sits on the same device as the thermal path, so a Kraken that
/// goes away takes the panel with it. The record of what the panel is showing
/// has to go too: a panel that comes back has swapped nothing, so a preserved
/// record would let the next Apply deduplicate against a picture the glass no
/// longer holds, and would leave the link believing it is still primed when the
/// device it was primed against is gone.
///
/// The client here only watches. Nothing it sends causes the record to be
/// dropped: the daemon settles that on its own clock, which is what makes the
/// same thing happen with no window open at all.
#[test]
fn a_kraken_that_goes_away_takes_the_panel_record_with_it() {
    let harness = Harness::start_lcd("lcd-disconnect", "2.0.0");
    let mut client = harness.client();

    client
        .apply_display(preset(DisplayMode::DualInfographic))
        .expect("a validated firmware accepts a frame");
    assert!(
        client.status().unwrap().display.committed.is_some(),
        "the panel is showing something before the device leaves"
    );

    // How a device that unplugs mid-session presents: every reading stops
    // answering at once, and the instance stops resolving, so re-locating it on
    // the next tick finds nothing.
    for attribute in ["temp1_input", "fan1_input", "fan2_input", "name"] {
        harness
            .fake
            .remove_attribute(&harness.hwmon_path(), attribute);
    }

    let status = harness.wait_for_status(&mut client, Duration::from_secs(5), |status| {
        status.display.committed.is_none()
    });
    assert!(
        status.display.committed.is_none(),
        "the panel record must not outlive the device it describes"
    );
    assert!(
        !client.telemetry().unwrap().kraken.present,
        "the device is gone"
    );
    // The preset the operator asked for is deliberately kept, which is what
    // lets the panel resume on its own once the device answers again. Only the
    // claim about what the glass currently holds is dropped. The fixture's link
    // is in memory and never notices the device leave, so `streaming` still
    // reads true here; on real hardware the transport would be gone.
}

/// The daemon settles what the hardware says with nothing connected to it.
///
/// The reconciliation used to hang off the telemetry request, so a machine with
/// the window closed never noticed a device leave and never checked that the
/// curve it wrote is the one the firmware is running. Both are guards on writes
/// this daemon made, and a write does not stop needing a guard because nobody is
/// looking. This opens no client until after the fact, so the only thing that
/// can have moved the state is the daemon's own clock.
#[test]
fn the_daemon_notices_a_device_leaving_with_no_client_connected() {
    let harness = Harness::start_lcd("lcd-headless", "2.0.0");
    {
        let mut client = harness.client();
        client
            .apply_display(preset(DisplayMode::DualInfographic))
            .expect("a validated firmware accepts a frame");
        assert!(client.status().unwrap().display.committed.is_some());
    }

    // Nothing is connected from here until the assertion below.
    for attribute in ["temp1_input", "fan1_input", "fan2_input", "name"] {
        harness
            .fake
            .remove_attribute(&harness.hwmon_path(), attribute);
    }
    std::thread::sleep(FAST_INTERVAL * 20);

    let mut client = harness.client();
    assert!(
        client.status().unwrap().display.committed.is_none(),
        "the daemon must settle this on its own clock, not when a client asks"
    );
}

/// How long the daemon leaves a fixed duty alone before it compares it with the
/// one the device reports, plus a margin for the tick that makes the check.
/// Mirrors `REPORT_SETTLE_MS` in `crates/daemon/src/cooling.rs`.
const PAST_REPORT_SETTLE: Duration = Duration::from_millis(5_000 + 1_500);

/// Show `pwmN` the way `kraken2023` does: the duty the device last reported,
/// whatever was just written.
fn report_duty(harness: &Harness, pump: u8, fan: u8) {
    let hwmon = harness.hwmon_path();
    harness.fake.set_reading(&hwmon, "pwm1", &pump.to_string());
    harness.fake.set_reading(&hwmon, "pwm2", &fan.to_string());
}

/// The failure the owned Kraken showed on 2026-11-18, driven over the socket:
/// `pwmN` still carries the previous report when the write returns, and the
/// device's next report carries the new duty. The reply is `confirmed`, and
/// `status` keeps the program committed past the settle with no divergence.
#[test]
fn a_fixed_duty_the_device_reports_one_report_late_is_confirmed_and_committed() {
    let harness = Harness::start("reconcile-fixed-late");
    let mut client = harness.client();
    let program = CoolingProgram::Fixed {
        pump: 153,
        fan: 102,
    };

    let outcome = apply(&mut client, program.clone());
    // The write landed, but the report the driver serves predates it.
    report_duty(&harness, 255, 255);
    assert_eq!(outcome.hardware, HardwareState::Confirmed, "{outcome:?}");
    assert_eq!(
        client.status().unwrap().cooling.committed,
        Some(program.clone())
    );

    // The next report carries the written duty.
    std::thread::sleep(Duration::from_millis(500));
    report_duty(&harness, 153, 102);
    std::thread::sleep(PAST_REPORT_SETTLE);

    assert_eq!(client.status().unwrap().cooling.committed, Some(program));
    let events = client.events(Some(0), Some(512)).unwrap().events;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.kind, EventKind::DutyDiverged { .. })),
        "{events:?}"
    );
}

/// A fixed duty the device never reports is dropped from `committed` once a
/// report has had time to carry it, and the daemon records why, on its own
/// clock, as it does for a diverged curve.
#[test]
fn a_fixed_duty_the_device_never_reports_leaves_committed_with_an_event() {
    let harness = Harness::start("reconcile-fixed-never");
    let mut client = harness.client();
    let program = CoolingProgram::Fixed {
        pump: 153,
        fan: 102,
    };

    let outcome = apply(&mut client, program.clone());
    report_duty(&harness, 255, 255);
    assert_eq!(outcome.hardware, HardwareState::Confirmed, "{outcome:?}");

    let status = harness.wait_for_status(
        &mut client,
        PAST_REPORT_SETTLE + Duration::from_secs(3),
        |status| status.cooling.committed.is_none(),
    );
    assert_eq!(status.cooling.committed, None, "{:?}", status.cooling);

    let events = client.events(Some(0), Some(512)).unwrap().events;
    let diverged: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::DutyDiverged {
                channel,
                expected,
                reported,
            } => Some((event.severity, *channel, *expected, *reported)),
            _ => None,
        })
        .collect();
    assert_eq!(
        diverged,
        vec![
            (Severity::Warning, Channel::Pump, 153, 255),
            (Severity::Warning, Channel::Fan, 102, 255),
        ],
        "{events:?}"
    );
}
