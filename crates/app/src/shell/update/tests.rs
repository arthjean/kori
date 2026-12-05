// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The update button driven from the window, against a stand-in `kori-update`.
//!
//! The stand-in is a shell script at the path the window runs: it records
//! every invocation and answers each command with the lines a test gives it,
//! so what is proven here is the window's half of the contract, from a click
//! or a key to the arguments the updater received.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

use super::*;
use crate::feed::Feed;
use crate::shell::screen::settings::{NETWORK_DAILY, NETWORK_MANUAL, NETWORK_NONE};
use crate::shell::{Destination, key_bindings};
use crate::theme::{WINDOW_HEIGHT, WINDOW_WIDTH};
use crate::update::{Detail, Reason};

const PATIENCE: Duration = Duration::from_secs(10);

/// A stand-in updater in a scratch directory.
struct Fake {
    dir: PathBuf,
    program: PathBuf,
    log: PathBuf,
}

/// A `status` line for a copy installed by `method`, routed by `route`,
/// whose stable window binary is `kori`.
fn status_line(method: &str, route: &str, kori: &str, outcome: Option<&str>) -> String {
    let outcome = outcome
        .map(|outcome| format!(",\"last_outcome\":{outcome}"))
        .unwrap_or_default();
    format!(
        r#"{{"schema":1,"event":"status","method":"{method}","route":"{route}","version":"9.9.9","kori":"{kori}","korid":"/x/korid","kori_update":"/x/kori-update"{outcome}}}"#
    )
}

impl Fake {
    /// `answers` maps the arguments of a call to the shell lines that answer
    /// it; `status` and `config` answer for a source build with the daily
    /// check off unless a test says otherwise.
    fn new(name: &str, answers: &[(&str, &str)]) -> Self {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kori-app-updater-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("calls");
        let mut cases = String::new();
        let mut answered = |arguments: &str, body: &str| {
            cases.push_str(&format!("  \"{arguments}\")\n{body}\n    ;;\n"));
        };
        let defaults = [
            (
                "status",
                echo(&status_line("source", "notify", "/nonexistent/kori", None)),
            ),
            (
                "config",
                echo(r#"{"schema":1,"event":"config","auto_check":false}"#),
            ),
        ];
        for (arguments, body) in answers {
            answered(arguments, body);
        }
        for (arguments, body) in &defaults {
            if !answers.iter().any(|(given, _)| given == arguments) {
                answered(arguments, body);
            }
        }
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in\n{cases}esac\n",
            log.display()
        );
        let program = dir.join("kori-update");
        std::fs::write(&program, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir, program, log }
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The calls after the two the window starts with, which run side by
    /// side and so land in either order.
    fn later_calls(&self) -> Vec<String> {
        let mut calls = self.calls();
        let rest = calls.split_off(2.min(calls.len()));
        calls.sort();
        assert_eq!(calls, ["config", "status"], "the window starts with both");
        rest
    }

    fn setup(&self) -> UpdaterSetup {
        UpdaterSetup {
            program: Some(self.program.clone()),
            seen_file: Some(self.dir.join("state/update-seen")),
            quit_after_restart: false,
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A shell line printing `line` as it is: `echo` in dash reads `\n`.
fn echo(line: &str) -> String {
    format!("printf '%s\\n' '{line}'")
}

fn window_on(
    setup: UpdaterSetup,
    socket: PathBuf,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| cx.bind_keys(key_bindings()));
    let (feed, notifications) = Feed::spawn(socket, Duration::from_secs(3_600));
    let (shell, cx) = cx.add_window_view(|window, cx| {
        Shell::new(feed, notifications, setup, Motion::fixed(false), window, cx)
    });
    cx.simulate_resize(gpui::size(WINDOW_WIDTH, WINDOW_HEIGHT));
    cx.update(|window, _| window.activate_window());
    draw(&shell, cx);
    (shell, cx)
}

fn window(setup: UpdaterSetup, cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    window_on(setup, PathBuf::from("/nonexistent/kori/absent.sock"), cx)
}

/// A whole frame of the window, as the platform asks for one: focus changes
/// are delivered and the pointer is hit-tested against what it painted.
fn draw(_shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
}

/// Pump the window, the updater's threads included, until `done` holds.
fn settle(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Shell) -> bool,
) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        cx.run_until_parked();
        if shell.read_with(cx, |shell, _| done(shell)) {
            draw(shell, cx);
            return;
        }
        assert!(Instant::now() < deadline, "never reached: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A key pressed and released on a drawn frame, as a person types it: GPUI's
/// `simulate_keystrokes` sends the press alone, and a focused element turns
/// Enter or Space into a click on the release.
fn key(stroke: &str, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    draw(shell, cx);
    cx.simulate_keystrokes(stroke);
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(stroke).unwrap(),
    });
    draw(shell, cx);
}

fn state(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> UpdateState {
    shell.read_with(cx, |shell, _| shell.update.machine.state.clone())
}

fn click(selector: &'static str, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    draw(shell, cx);
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(shell, cx);
}

fn calls_settle(fake: &Fake, shell: &Entity<Shell>, cx: &mut VisualTestContext, call: &str) {
    let deadline = Instant::now() + PATIENCE;
    while !fake.calls().iter().any(|made| made == call) {
        cx.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "{call} never ran: {:?}",
            fake.calls()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    settle(shell, cx, "the run's answer", |shell| {
        shell.update.running.is_none()
    });
}

fn started(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settle(shell, cx, "status and config", |shell| {
        shell.update.status.is_some() && shell.update.auto_check.is_some()
    });
}

// US-015

#[gpui::test]
fn no_updater_at_the_stable_path_leaves_the_button_unavailable(cx: &mut TestAppContext) {
    let (shell, cx) = window(UpdaterSetup::absent(), cx);
    assert_eq!(
        state(&shell, cx),
        UpdateState::Unavailable {
            reason: "The updater is not installed.".into()
        }
    );
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.update.sentence(), "The updater is not installed.");
        assert!(shell.updates_control().is_disabled());
        assert_eq!(shell.network_fact(), NETWORK_NONE);
        assert!(!shell.popover_facts().can_restart);
    });
    // Disabled is real: the click does nothing.
    click("rail-update", &shell, cx);
    assert!(matches!(state(&shell, cx), UpdateState::Unavailable { .. }));
}

#[gpui::test]
fn an_updater_that_stops_without_answering_fails_the_step(cx: &mut TestAppContext) {
    let fake = Fake::new("crash", &[("check", "exit 1")]);
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    assert_eq!(
        state(&shell, cx),
        UpdateState::Failed {
            step: Step::Check,
            reason: Reason::UpdaterCrashed,
            version: None,
        }
    );
}

#[gpui::test]
fn a_line_of_another_schema_or_event_changes_nothing(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "unread",
        &[(
            "check",
            &[
                echo(r#"{"schema":2,"event":"available","version":"9.9.9"}"#),
                echo(r#"{"schema":1,"event":"teleported","version":"9.9.9"}"#),
                echo("not json"),
                echo(r#"{"schema":1,"event":"up_to_date","version":"0.1.1"}"#),
            ]
            .join("\n"),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    assert_eq!(
        state(&shell, cx),
        UpdateState::UpToDate {
            detail: Detail::None
        }
    );
}

#[gpui::test]
fn the_daily_check_runs_at_start_and_every_hour_only_when_on(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "due",
        &[
            (
                "config",
                &echo(r#"{"schema":1,"event":"config","auto_check":true}"#),
            ),
            ("check --if-due", &echo(r#"{"schema":1,"event":"skipped"}"#)),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    calls_settle(&fake, &shell, cx, "check --if-due");
    assert_eq!(
        state(&shell, cx),
        UpdateState::Idle,
        "skipped leaves nothing"
    );
    let due = |fake: &Fake| {
        fake.calls()
            .iter()
            .filter(|c| *c == "check --if-due")
            .count()
    };
    assert_eq!(due(&fake), 1);

    cx.executor().advance_clock(DUE_CHECK_INTERVAL);
    let deadline = Instant::now() + PATIENCE;
    while due(&fake) < 2 {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "{:?}", fake.calls());
        std::thread::sleep(Duration::from_millis(10));
    }

    // Off: neither at start nor an hour later.
    let off = Fake::new("due-off", &[]);
    let (shell, cx) = window(off.setup(), cx);
    started(&shell, cx);
    cx.executor().advance_clock(DUE_CHECK_INTERVAL);
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    let _ = shell;
    assert!(off.later_calls().is_empty());
}

/// L6: a run of five seconds never holds the window's thread for more than
/// 100 ms, because its stdout is read on a thread of its own.
#[gpui::test]
fn a_five_second_run_never_holds_a_frame_past_100_ms(cx: &mut TestAppContext) {
    let progress = r#"i=0
while [ $i -lt 100 ]; do
  printf '{"schema":1,"event":"progress","percent":%d}\n' $i
  i=$((i+1))
  sleep 0.05
done
echo '{"schema":1,"event":"downloaded","version":"9.9.9","orchestrator":"/x/kori-update"}'"#;
    let fake = Fake::new(
        "frames",
        &[
            (
                "status",
                &echo(&status_line("source", "self", "/nonexistent/kori", None)),
            ),
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            ("download", progress),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    click("rail-update", &shell, cx);

    let began = Instant::now();
    let mut last = Instant::now();
    let mut worst = Duration::ZERO;
    let mut seen = std::collections::BTreeSet::new();
    while !matches!(state(&shell, cx), UpdateState::Ready { .. }) {
        assert!(began.elapsed() < Duration::from_secs(20), "never finished");
        cx.run_until_parked();
        draw(&shell, cx);
        if let UpdateState::Downloading {
            percent: Some(percent),
            ..
        } = state(&shell, cx)
        {
            seen.insert(percent);
        }
        let now = Instant::now();
        worst = worst.max(now - last);
        last = now;
        std::thread::sleep(Duration::from_millis(16));
    }
    assert!(
        began.elapsed() >= Duration::from_secs(4),
        "the run was short"
    );
    assert!(
        worst <= Duration::from_millis(100),
        "a frame waited {worst:?}"
    );
    assert!(seen.len() > 10, "the ring followed the run: {seen:?}");
}

// US-016

#[gpui::test]
fn a_daemon_of_another_version_asks_for_a_restart(cx: &mut TestAppContext) {
    let fake = Fake::new("stale-daemon", &[]);
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    assert_eq!(state(&shell, cx), UpdateState::Idle);

    let mut link = crate::link::fixture::connected(kori_core::ipc::AccessMode::ReadWrite, vec![]);
    if let crate::link::LinkState::Connected { status, .. } = &mut link {
        std::sync::Arc::make_mut(status).daemon_version = "0.0.1".to_owned();
    }
    shell.update(cx, |shell, cx| shell.absorb(Some(link), None, None, cx));
    assert_eq!(state(&shell, cx), UpdateState::RestartNeeded);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.update.sentence(), "Restart to finish update");
        assert_eq!(shell.popover_facts().service, "Service 0.0.1");
    });
}

#[gpui::test]
fn a_refused_protocol_asks_for_a_restart(cx: &mut TestAppContext) {
    let socket = crate::testing::refusing_daemon("shell");
    let fake = Fake::new("stale-protocol", &[]);
    let (shell, cx) = window_on(fake.setup(), socket, cx);
    started(&shell, cx);
    settle(&shell, cx, "the refusal", |shell| {
        shell.update.machine.state == UpdateState::RestartNeeded
    });
}

#[gpui::test]
fn another_binary_at_the_stable_path_asks_for_a_restart_except_from_source(
    cx: &mut TestAppContext,
) {
    // The stand-in itself is "the installed kori": not this test binary.
    let other = Fake::new("stale-path", &[]);
    let installed = other.program.display().to_string();
    let fake = Fake::new(
        "stale-path-tarball",
        &[(
            "status",
            &echo(&status_line("tarball", "self", &installed, None)),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    assert_eq!(state(&shell, cx), UpdateState::RestartNeeded);

    let source = Fake::new(
        "stale-path-source",
        &[(
            "status",
            &echo(&status_line("source", "notify", &installed, None)),
        )],
    );
    let (shell, cx) = window(source.setup(), cx);
    started(&shell, cx);
    assert_eq!(state(&shell, cx), UpdateState::Idle);
}

#[gpui::test]
fn an_install_asks_where_the_binaries_are_now(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "installed",
        &[
            (
                "status",
                &echo(&status_line("rpm", "packagekit", "/nonexistent/kori", None)),
            ),
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            (
                "download --package",
                &echo(
                    r#"{"schema":1,"event":"downloaded","version":"9.9.9","orchestrator":"/usr/bin/kori-update","package":"/c/kori.rpm"}"#,
                ),
            ),
            (
                "install",
                &echo(r#"{"schema":1,"event":"installed","version":"9.9.9"}"#),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "install");
    settle(&shell, cx, "the second status", |_| {
        fake.calls().iter().filter(|call| *call == "status").count() == 2
    });
    assert_eq!(state(&shell, cx), UpdateState::RestartNeeded);
    assert_eq!(
        fake.later_calls(),
        ["check", "download --package", "install", "status"]
    );
}

#[gpui::test]
fn a_restart_outcome_is_shown_once(cx: &mut TestAppContext) {
    let outcome = r#"{"outcome":"rolled_back","at":5,"expected_version":"0.1.3","from":"0.1.1","to":"0.1.3","reason":"no_answer"}"#;
    let fake = Fake::new(
        "outcome",
        &[(
            "status",
            &echo(&status_line(
                "source",
                "notify",
                "/nonexistent/kori",
                Some(outcome),
            )),
        )],
    );
    let setup = fake.setup();
    let (shell, cx) = window(setup.clone(), cx);
    started(&shell, cx);
    shell.read_with(cx, |shell, _| {
        assert_eq!(
            shell.update.sentence(),
            "Update to 0.1.3 did not start. Kori rolled back to 0.1.1."
        );
    });
    assert_eq!(
        std::fs::read_to_string(setup.seen_file.as_ref().unwrap()).unwrap(),
        "5\n"
    );

    let (shell, cx) = window(setup, cx);
    started(&shell, cx);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.update.sentence(), "Check for updates");
    });
}

// US-017

#[gpui::test]
fn the_button_sits_before_the_gear_in_its_square(cx: &mut TestAppContext) {
    let fake = Fake::new("layout", &[]);
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    draw(&shell, cx);
    let update = cx.debug_bounds("rail-update").unwrap();
    let gear = cx.debug_bounds("rail-settings").unwrap();
    assert_eq!(update.size, gear.size, "the gear's square");
    assert_eq!(update.size.width, RAIL_BUTTON);
    assert_eq!(update.size.height, RAIL_BUTTON);
    assert_eq!(update.origin.y, gear.origin.y, "one row");
    assert!(update.right() <= gear.left(), "{update:?} before {gear:?}");
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.destination),
        Destination::Monitoring
    );
}

#[test]
fn every_state_draws_the_glyph_its_story_names() {
    let failed = |step| UpdateState::Failed {
        step,
        reason: Reason::Failed("x".into()),
        version: Some("9.9.9".into()),
    };
    let refresh = Glyph {
        icon: Icon::Refresh,
        mark: None,
        ring: None,
        turning: false,
    };
    for state in [
        UpdateState::Idle,
        UpdateState::UpToDate {
            detail: Detail::None,
        },
        failed(Step::Check),
    ] {
        assert_eq!(glyph_of(&state, false), refresh, "{state:?}");
    }
    assert!(glyph_of(&UpdateState::Checking, false).turning);
    assert!(
        !glyph_of(&UpdateState::Checking, true).turning,
        "reduced motion"
    );
    for state in [
        UpdateState::Available {
            version: "9.9.9".into(),
            route: Route::SelfUpdate,
        },
        failed(Step::Download),
    ] {
        let glyph = glyph_of(&state, false);
        assert_eq!((glyph.icon, glyph.mark), (Icon::Download, Some(Mark::Dot)));
    }
    let downloading = |percent| UpdateState::Downloading {
        version: "9.9.9".into(),
        percent,
    };
    let installing = |percent| UpdateState::Installing {
        version: "9.9.9".into(),
        percent,
    };
    for (state, ring, turning) in [
        (downloading(Some(25)), Some(0.25), false),
        (installing(Some(100)), Some(1.0), false),
        (downloading(None), None, true),
        (installing(None), None, true),
    ] {
        let glyph = glyph_of(&state, false);
        assert_eq!(glyph.icon, Icon::Download);
        assert_eq!(glyph.ring, Some(ring), "{state:?}");
        assert_eq!(glyph.turning, turning, "{state:?}");
    }
    for state in [
        UpdateState::Ready {
            version: "9.9.9".into(),
            orchestrator: "/x".into(),
        },
        UpdateState::RestartNeeded,
        failed(Step::Install),
    ] {
        let glyph = glyph_of(&state, false);
        assert_eq!(
            (glyph.icon, glyph.mark),
            (Icon::RotateClockwise, Some(Mark::Badge))
        );
    }
}

#[gpui::test]
fn the_marks_are_drawn_for_the_states_that_carry_them(cx: &mut TestAppContext) {
    let fake = Fake::new("marks", &[]);
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    let show = |state: UpdateState, shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| {
            shell.update.machine.state = state;
            cx.notify();
        });
        draw(shell, cx);
    };
    show(
        UpdateState::Available {
            version: "9.9.9".into(),
            route: Route::SelfUpdate,
        },
        &shell,
        cx,
    );
    // GPUI 0.2.2 never clears a frame's debug bounds, so only presence is
    // read here; which mark a state carries is `glyph_of`'s test.
    assert!(cx.debug_bounds("update-dot").is_some());
    assert!(cx.debug_bounds("update-badge").is_none(), "not drawn yet");
    show(
        UpdateState::Downloading {
            version: "9.9.9".into(),
            percent: Some(30),
        },
        &shell,
        cx,
    );
    let ring = cx.debug_bounds("update-ring").unwrap();
    assert_eq!(ring.size.width, RAIL_BUTTON, "a ring at the button's size");
    show(UpdateState::RestartNeeded, &shell, cx);
    let badge = cx.debug_bounds("update-badge").unwrap();
    let button = cx.debug_bounds("rail-update").unwrap();
    assert!(badge.center().x > button.center().x && badge.center().y > button.center().y);
}

// US-019

#[gpui::test]
fn a_tarball_update_goes_from_a_click_to_the_hand_off(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "tarball",
        &[
            (
                "status",
                &echo(&status_line("source", "self", "/nonexistent/kori", None)),
            ),
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            (
                "download",
                &echo(
                    r#"{"schema":1,"event":"downloaded","version":"9.9.9","orchestrator":"/k/lib/kori/9.9.9/bin/kori-update"}"#,
                ),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    assert!(matches!(state(&shell, cx), UpdateState::Available { .. }));
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "download");
    assert!(matches!(state(&shell, cx), UpdateState::Ready { .. }));

    click("rail-update", &shell, cx);
    let confirm = shell
        .read_with(cx, |shell, _| shell.update.confirm.clone())
        .unwrap();
    assert_eq!(confirm.version, "9.9.9");
    assert_eq!(
        copy::confirm_body(&confirm.version),
        "The window closes and the background service restarts on 9.9.9."
    );
    assert!(cx.debug_bounds("confirm-later").is_some());
    // The orchestrator is the staged one; spawning it would run it, so the
    // test points the confirmation at the stand-in instead and checks the
    // arguments the window chose.
    shell.update(cx, |shell, _| {
        let confirm = shell.update.confirm.as_mut().unwrap();
        assert_eq!(
            confirm.program,
            PathBuf::from("/k/lib/kori/9.9.9/bin/kori-update")
        );
        confirm.program = fake.program.clone();
    });
    click("confirm-restart", &shell, cx);
    let spawned = shell.read_with(cx, |shell, _| shell.update.spawned.clone());
    let pid = std::process::id().to_string();
    assert_eq!(
        spawned,
        [(
            fake.program.clone(),
            vec![
                "restart".to_owned(),
                "--wait-pid".to_owned(),
                pid,
                "--apply".to_owned(),
                "9.9.9".to_owned()
            ]
        )]
    );
}

#[gpui::test]
fn a_package_update_downloads_then_installs_and_copies_a_manual_command(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "package",
        &[
            (
                "status",
                &echo(&status_line("rpm", "packagekit", "/nonexistent/kori", None)),
            ),
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            (
                "download --package",
                &echo(
                    r#"{"schema":1,"event":"downloaded","version":"9.9.9","orchestrator":"/usr/bin/kori-update","package":"/c/kori.rpm"}"#,
                ),
            ),
            (
                "install",
                &format!(
                    "{}\nexit 1",
                    echo(
                        r#"{"schema":1,"event":"manual","command":"sudo dnf install /c/kori.rpm"}"#
                    )
                ),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "install");
    assert_eq!(
        fake.later_calls(),
        ["check", "download --package", "install"]
    );
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("sudo dnf install /c/kori.rpm".to_owned())
    );
    shell.read_with(cx, |shell, _| {
        assert_eq!(
            shell.update.sentence(),
            "Run this in a terminal (copied): sudo dnf install /c/kori.rpm"
        );
    });
}

#[gpui::test]
fn a_notify_route_opens_the_release_page(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "notify",
        &[(
            "check",
            &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    click("rail-update", &shell, cx);
    assert_eq!(
        cx.opened_url(),
        Some("https://github.com/arthjean/kori/releases/tag/v9.9.9".to_owned())
    );
    assert_eq!(fake.later_calls(), ["check"]);
}

#[gpui::test]
fn a_restart_is_asked_first_and_every_way_out_spawns_nothing(cx: &mut TestAppContext) {
    let fake = Fake::new("confirm", &[]);
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    shell.update(cx, |shell, _| {
        shell.update.machine.apply(Input::Stale);
    });
    let confirming = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.update.confirm.is_some())
    };

    click("rail-update", &shell, cx);
    assert!(confirming(&shell, cx));
    key("escape", &shell, cx);
    assert!(!confirming(&shell, cx));

    click("rail-update", &shell, cx);
    draw(&shell, cx);
    // A press on the dimmed window, outside the card.
    cx.simulate_click(gpui::point(px(600.0), px(600.0)), Modifiers::none());
    cx.run_until_parked();
    assert!(!confirming(&shell, cx));

    click("rail-update", &shell, cx);
    click("confirm-later", &shell, cx);
    assert!(!confirming(&shell, cx));
    assert!(shell.read_with(cx, |shell, _| shell.update.spawned.is_empty()));

    // Restart: the stable updater, and no --apply.
    click("rail-update", &shell, cx);
    click("confirm-restart", &shell, cx);
    let spawned = shell.read_with(cx, |shell, _| shell.update.spawned.clone());
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].0, fake.program);
    assert_eq!(
        spawned[0].1,
        ["restart", "--wait-pid", &std::process::id().to_string()]
    );
}

/// The orchestrator takes the run lock first thing, and a window that has
/// quit cannot hear its `busy`: a restart confirmed while the window's own
/// daily check holds the lock waits for that check to end, and a running
/// step offers no restart at all.
#[gpui::test]
fn a_restart_waits_for_the_lock_the_window_itself_holds(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "handoff",
        &[
            (
                "config",
                &echo(r#"{"schema":1,"event":"config","auto_check":true}"#),
            ),
            (
                "check --if-due",
                &format!("sleep 2\n{}", echo(r#"{"schema":1,"event":"skipped"}"#)),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    settle(&shell, cx, "the daily check", |shell| {
        shell.update.running == Some(Job::DueCheck)
    });
    shell.update(cx, |shell, _| {
        shell.update.machine.apply(Input::Stale);
    });
    click("rail-update", &shell, cx);
    click("confirm-restart", &shell, cx);
    shell.read_with(cx, |shell, _| {
        assert!(shell.update.spawned.is_empty(), "spawned beside the check");
        assert!(shell.update.handoff.is_some());
        assert_eq!(shell.update.sentence(), copy::RESTART_WAITING);
    });
    settle(&shell, cx, "the hand-off after the check", |shell| {
        shell.update.spawned.len() == 1
    });
    shell.read_with(cx, |shell, _| {
        assert_eq!(
            shell.update.spawned[0].1,
            ["restart", "--wait-pid", &std::process::id().to_string()]
        );
    });

    // While a step runs, its end decides the restart: none is offered.
    shell.update(cx, |shell, _| {
        shell.update.machine.state = UpdateState::Downloading {
            version: "9.9.9".into(),
            percent: Some(5),
        };
    });
    assert!(!shell.read_with(cx, |shell, _| shell.popover_facts().can_restart));
    shell.update_in(cx, |shell, window, cx| shell.open_confirm(window, cx));
    assert!(shell.read_with(cx, |shell, _| shell.update.confirm.is_none()));
}

#[gpui::test]
fn a_running_step_spawns_nothing_on_click(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "running",
        &[(
            "check",
            &format!("sleep 1\n{}", echo(r#"{"schema":1,"event":"no_release"}"#)),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    assert_eq!(state(&shell, cx), UpdateState::Checking);
    click("rail-update", &shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    assert_eq!(
        state(&shell, cx),
        UpdateState::UpToDate {
            detail: Detail::NoRelease
        }
    );
    assert_eq!(fake.later_calls(), ["check"]);
}

/// The Definition of Done's keyboard run: Tab from the last destination
/// reaches the button before the gear, Enter and Space act, and the
/// confirmation is answered without a pointer.
#[gpui::test]
fn the_flow_from_a_check_to_the_restart_completes_by_keyboard(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "keyboard",
        &[
            (
                "status",
                &echo(&status_line("source", "self", "/nonexistent/kori", None)),
            ),
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            (
                "download",
                &echo(
                    r#"{"schema":1,"event":"downloaded","version":"9.9.9","orchestrator":"/k/lib/kori/9.9.9/bin/kori-update"}"#,
                ),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    let focused = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let shell = shell.read(cx);
            (
                shell.update.focus.is_focused(window),
                shell.update.later_focus.is_focused(window),
                shell.update.restart_focus.is_focused(window),
            )
        })
    };
    // Monitoring, Cooling, Lighting, then the update button.
    for _ in 0..4 {
        key("tab", &shell, cx);
    }
    assert_eq!(focused(&shell, cx), (true, false, false));
    // The popover opened for focus that arrived by keyboard.
    assert!(shell.read_with(cx, |shell, _| shell.update.popover));
    // Into the popover's "Restart Kori", then the gear, which closes it.
    key("tab", &shell, cx);
    let in_popover = cx.update(|window, cx| shell.read(cx).update.popover_focus.is_focused(window));
    assert!(in_popover);
    assert!(shell.read_with(cx, |shell, _| shell.update.popover));
    key("tab", &shell, cx);
    assert_eq!(
        focused(&shell, cx),
        (false, false, false),
        "the gear is next"
    );
    assert!(!shell.read_with(cx, |shell, _| shell.update.popover));
    key("shift-tab", &shell, cx);
    assert_eq!(focused(&shell, cx), (true, false, false));

    key("enter", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    key("space", &shell, cx);
    calls_settle(&fake, &shell, cx, "download");
    assert!(matches!(state(&shell, cx), UpdateState::Ready { .. }));

    key("enter", &shell, cx);
    assert_eq!(
        focused(&shell, cx),
        (false, true, false),
        "Not now has focus"
    );
    shell.update(cx, |shell, _| {
        shell.update.confirm.as_mut().unwrap().program = fake.program.clone();
    });
    key("tab", &shell, cx);
    assert_eq!(focused(&shell, cx), (false, false, true));
    key("tab", &shell, cx);
    assert_eq!(
        focused(&shell, cx),
        (false, true, false),
        "Tab stays inside"
    );
    key("shift-tab", &shell, cx);
    key("enter", &shell, cx);
    let spawned = shell.read_with(cx, |shell, _| shell.update.spawned.clone());
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].1.last().map(String::as_str), Some("9.9.9"));
}

// US-020

#[gpui::test]
fn resting_the_pointer_opens_the_popover_with_versions_and_verified_notes(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "popover",
        &[
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            (
                "notes 9.9.9",
                &echo(
                    r##"{"schema":1,"event":"notes","version":"9.9.9","text":"# Fixed\n<b>not bold</b>"}"##,
                ),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    let center = cx.debug_bounds("rail-update").unwrap().center();
    cx.simulate_mouse_move(center, None, Modifiers::none());
    cx.run_until_parked();
    assert!(
        !shell.read_with(cx, |shell, _| shell.update.popover),
        "not before 150 ms"
    );
    cx.executor().advance_clock(UPDATE_POPOVER_DELAY);
    cx.run_until_parked();
    assert!(shell.read_with(cx, |shell, _| shell.update.popover));
    let facts = shell.read_with(cx, |shell, _| shell.popover_facts());
    assert_eq!(facts.window, format!("Window {WINDOW_VERSION}"));
    assert_eq!(facts.service, "Service not connected");
    assert_eq!(facts.notes, None, "no notes while nothing is pending");

    // Pending: the notes are fetched once, and shown as the text they are.
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    shell.update(cx, |shell, cx| {
        shell.update.popover = false;
        shell.open_update_popover(cx);
    });
    calls_settle(&fake, &shell, cx, "notes 9.9.9");
    let facts = shell.read_with(cx, |shell, _| shell.popover_facts());
    assert_eq!(
        facts.notes.as_ref().map(|notes| notes.as_ref()),
        Some("# Fixed\n<b>not bold</b>")
    );
    shell.update(cx, |shell, cx| {
        shell.update.popover = false;
        shell.open_update_popover(cx);
    });
    cx.run_until_parked();
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|call| call.starts_with("notes"))
            .count(),
        1
    );

    // Restart Kori opens the confirmation with nothing pending to apply.
    draw(&shell, cx);
    click("update-restart-kori", &shell, cx);
    let confirm = shell
        .read_with(cx, |shell, _| shell.update.confirm.clone())
        .unwrap();
    assert_eq!(confirm.apply, None);
    assert_eq!(confirm.version, "9.9.9");
}

#[gpui::test]
fn refused_notes_leave_the_versions_alone(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "notes-refused",
        &[
            (
                "check",
                &echo(r#"{"schema":1,"event":"available","version":"9.9.9"}"#),
            ),
            (
                "notes 9.9.9",
                &format!(
                    "{}\nexit 1",
                    echo(r#"{"schema":1,"event":"failed","reason":"digest_mismatch"}"#)
                ),
            ),
        ],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    click("rail-update", &shell, cx);
    calls_settle(&fake, &shell, cx, "check");
    shell.update(cx, |shell, cx| shell.open_update_popover(cx));
    calls_settle(&fake, &shell, cx, "notes 9.9.9");
    let facts = shell.read_with(cx, |shell, _| shell.popover_facts());
    assert_eq!(facts.notes, None);
    assert_eq!(
        facts.sentence,
        "Update 9.9.9 is available. Click to open the release page."
    );
}

#[gpui::test]
fn escape_closes_the_popover_until_focus_leaves_and_returns(cx: &mut TestAppContext) {
    let fake = Fake::new("escape", &[]);
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    for _ in 0..4 {
        key("tab", &shell, cx);
    }
    let open = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.update.popover)
    };
    assert!(open(&shell, cx));
    key("escape", &shell, cx);
    assert!(!open(&shell, cx));
    // Still focused: it does not reopen.
    cx.run_until_parked();
    draw(&shell, cx);
    assert!(!open(&shell, cx));
    key("tab", &shell, cx);
    key("shift-tab", &shell, cx);
    assert!(open(&shell, cx), "focus left and came back");
}

// US-021

#[gpui::test]
fn the_daily_check_is_set_from_settings_and_the_network_fact_follows(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "settings",
        &[(
            "config --auto-check on",
            &echo(r#"{"schema":1,"event":"config","auto_check":true}"#),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    shell.update(cx, |shell, cx| shell.go(Destination::Settings, cx));
    draw(&shell, cx);
    assert!(cx.debug_bounds("settings-updates").is_some());
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.network_fact()),
        NETWORK_MANUAL
    );
    shell.update(cx, |shell, cx| shell.run_updater(Run::SetConfig(true), cx));
    calls_settle(&fake, &shell, cx, "config --auto-check on");
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.update.auto_check, Some(true));
        assert_eq!(shell.network_fact(), NETWORK_DAILY);
        let (_, network) = shell
            .settings_facts()
            .into_iter()
            .find(|(label, _)| label.as_ref() == "Network")
            .unwrap();
        assert_eq!(network.as_ref(), NETWORK_DAILY);
    });
}

#[gpui::test]
fn a_failed_write_keeps_the_previous_value_and_says_why(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "settings-failed",
        &[(
            "config --auto-check on",
            &format!(
                "{}\nexit 1",
                echo(r#"{"schema":1,"event":"failed","reason":"config_unreadable"}"#)
            ),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    shell.update(cx, |shell, cx| shell.run_updater(Run::SetConfig(true), cx));
    calls_settle(&fake, &shell, cx, "config --auto-check on");
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.update.auto_check, Some(false));
        assert_eq!(
            shell
                .updates_control()
                .message()
                .map(|reason| reason.to_string()),
            Some("The update settings file does not parse, so it was left as it is.".to_owned())
        );
        assert_eq!(shell.network_fact(), NETWORK_MANUAL);
    });
}

#[gpui::test]
fn choosing_daily_on_screen_runs_the_setting(cx: &mut TestAppContext) {
    let fake = Fake::new(
        "settings-click",
        &[(
            "config --auto-check on",
            &echo(r#"{"schema":1,"event":"config","auto_check":true}"#),
        )],
    );
    let (shell, cx) = window(fake.setup(), cx);
    started(&shell, cx);
    // Tall enough that the Updates block is on screen without scrolling.
    cx.simulate_resize(gpui::size(WINDOW_WIDTH, px(1200.0)));
    shell.update(cx, |shell, cx| shell.go(Destination::Settings, cx));
    click("updates-daily", &shell, cx);
    calls_settle(&fake, &shell, cx, "config --auto-check on");
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.update.auto_check),
        Some(true)
    );
}
