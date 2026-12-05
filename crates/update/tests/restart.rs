// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update restart` and `rollback`, run as the window and the operator
//! run them, against a private D-Bus session bus on which the test plays the
//! systemd manager.
//!
//! The binary under test goes through everything it does on a desktop: a
//! real bus (`dbus-daemon`), real `org.freedesktop.systemd1` calls, and a real
//! `Hello` over a Unix socket. Only the far side is the test's: on
//! `RestartUnit` the fake manager runs the `ExecStart` of the sandbox's unit,
//! a script printing `korid <version>` or failing, and serves `Hello` with
//! that version, as the new daemon would.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_in_result
)]

mod support;

use std::io::{BufRead, BufReader, BufWriter};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kori_core::ipc::{PROTOCOL_VERSION, Request, Response, read_frame, write_frame};
use support::{OutputRetry, Run, Sandbox};
use zbus::zvariant::OwnedObjectPath;

const RUNNING: &str = env!("CARGO_PKG_VERSION");
const PREVIOUS: &str = "0.0.1";
const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit/korid_2eservice";

/// A private session bus, stopped when dropped.
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start(dir: &Path) -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .arg(format!("--address=unix:path={}", dir.join("bus").display()))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon is needed to run the restart tests");
        let mut line = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        Self {
            daemon,
            address: line.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// A daemon answering `Hello` with one version, until stopped.
struct FakeDaemon {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    socket: PathBuf,
}

impl FakeDaemon {
    fn start(socket: &Path, version: String) -> Self {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut connection = 0;
            while !flag.load(Ordering::SeqCst) {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                connection += 1;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut writer = BufWriter::new(stream);
                if let Ok(Request::Hello { .. }) = read_frame::<_, Request>(&mut reader) {
                    let _ = write_frame(
                        &mut writer,
                        &Response::Hello {
                            protocol_version: PROTOCOL_VERSION,
                            daemon_version: version.clone(),
                            connection,
                        },
                    );
                }
            }
        });
        Self {
            stop,
            thread: Some(thread),
            socket: socket.to_path_buf(),
        }
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// What the fake manager knows and was asked.
struct State {
    loaded: bool,
    active: bool,
    main_pid: u32,
    next_pid: u32,
    /// The unit file as systemd last read it.
    read_unit: String,
    calls: Vec<String>,
    daemon: Option<FakeDaemon>,
    unit_file: PathBuf,
    socket: PathBuf,
}

impl State {
    fn unit_on_disk(&self) -> String {
        std::fs::read_to_string(&self.unit_file).unwrap_or_default()
    }

    /// Runs the unit's `ExecStart` as systemd would start the daemon.
    fn start(&mut self) {
        self.daemon = None;
        self.main_pid = 0;
        let exec = self
            .read_unit
            .lines()
            .find_map(|line| line.strip_prefix("ExecStart="))
            .unwrap()
            .trim_matches('"')
            .to_owned();
        let output = Command::new(&exec).output_retry().unwrap();
        if output.status.success() {
            let printed = String::from_utf8(output.stdout).unwrap();
            let version = printed.trim().strip_prefix("korid ").unwrap().to_owned();
            self.next_pid += 1;
            self.main_pid = self.next_pid;
            self.daemon = Some(FakeDaemon::start(&self.socket, version));
        }
    }
}

struct Manager(Arc<Mutex<State>>);

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl Manager {
    fn get_unit(&self, name: &str) -> zbus::fdo::Result<OwnedObjectPath> {
        let state = self.0.lock().unwrap();
        if name != "korid.service" || !state.loaded {
            return Err(zbus::fdo::Error::Failed(format!("Unit {name} not loaded.")));
        }
        Ok(OwnedObjectPath::try_from(UNIT_PATH).unwrap())
    }

    fn restart_unit(&self, name: &str, mode: &str) -> zbus::fdo::Result<OwnedObjectPath> {
        let mut state = self.0.lock().unwrap();
        state.calls.push(format!("RestartUnit {name} {mode}"));
        state.start();
        Ok(OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/1").unwrap())
    }

    fn reset_failed_unit(&self, name: &str) {
        self.0
            .lock()
            .unwrap()
            .calls
            .push(format!("ResetFailedUnit {name}"));
    }

    fn reload(&self) {
        let mut state = self.0.lock().unwrap();
        state.calls.push("Reload".into());
        state.read_unit = state.unit_on_disk();
    }
}

struct Unit(Arc<Mutex<State>>);

#[zbus::interface(name = "org.freedesktop.systemd1.Unit")]
impl Unit {
    #[zbus(property)]
    fn load_state(&self) -> String {
        "loaded".into()
    }

    #[zbus(property)]
    fn active_state(&self) -> String {
        if self.0.lock().unwrap().active {
            "active".into()
        } else {
            "inactive".into()
        }
    }

    #[zbus(property)]
    fn need_daemon_reload(&self) -> bool {
        let state = self.0.lock().unwrap();
        state.read_unit != state.unit_on_disk()
    }
}

struct Service(Arc<Mutex<State>>);

#[zbus::interface(name = "org.freedesktop.systemd1.Service")]
impl Service {
    #[zbus(property, name = "MainPID")]
    fn main_pid(&self) -> u32 {
        self.0.lock().unwrap().main_pid
    }
}

/// The session the orchestrator runs in: a bus, the fake manager on it, and
/// the daemon it started.
struct Session {
    state: Arc<Mutex<State>>,
    _connection: zbus::blocking::Connection,
    bus: Bus,
    socket: PathBuf,
}

impl Session {
    /// A manager holding `korid.service` loaded and active, running the
    /// daemon the sandbox's unit starts.
    fn start(sandbox: &Sandbox) -> Self {
        let runtime = sandbox.root.join("run");
        std::fs::create_dir_all(&runtime).unwrap();
        let bus = Bus::start(&runtime);
        let socket = runtime.join("kori.sock");
        let unit_file = sandbox.unit_file();
        let read_unit = std::fs::read_to_string(&unit_file).unwrap();
        let state = Arc::new(Mutex::new(State {
            loaded: true,
            active: true,
            main_pid: 0,
            next_pid: 1000,
            read_unit,
            calls: Vec::new(),
            daemon: None,
            unit_file,
            socket: socket.clone(),
        }));
        state.lock().unwrap().start();
        let connection = zbus::blocking::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name("org.freedesktop.systemd1")
            .unwrap()
            .serve_at("/org/freedesktop/systemd1", Manager(state.clone()))
            .unwrap()
            .serve_at(UNIT_PATH, Unit(state.clone()))
            .unwrap()
            .serve_at(UNIT_PATH, Service(state.clone()))
            .unwrap()
            .build()
            .unwrap();
        Self {
            state,
            _connection: connection,
            bus,
            socket,
        }
    }

    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }

    /// `program`, run in this session.
    fn command(&self, sandbox: &Sandbox, program: &Path) -> Command {
        let mut command = sandbox.command_for(program);
        command
            .env("DBUS_SESSION_BUS_ADDRESS", &self.bus.address)
            .env("KORI_SOCKET", &self.socket)
            .env("KORI_UPDATE_TEST_VALIDATION_MS", "3000");
        command
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.state.lock().unwrap().daemon = None;
    }
}

fn lib(sandbox: &Sandbox) -> PathBuf {
    sandbox.prefix().join("lib/kori")
}

fn current(sandbox: &Sandbox) -> String {
    std::fs::read_link(lib(sandbox).join("current"))
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A `kori` that prints its version when asked, and otherwise records that
/// it was launched, as the window would show itself.
fn window_script(path: &Path, version: &str, marker: &Path) {
    write_script(
        path,
        &format!(
            "if [ \"$1\" = --version ]; then echo 'kori {version}'; exit 0; fi\n\
             echo \"launched $$\" > '{}'",
            marker.display()
        ),
    );
}

fn launched(marker: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if marker.is_file() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Version `PREVIOUS` installed by `install.sh`, and this build staged beside
/// it as `RUNNING`, its `korid` a script running `korid_body`.
fn staged(sandbox: &Sandbox, korid_body: &str, marker: &Path) -> PathBuf {
    let old = sandbox.tree(PREVIOUS, None);
    window_script(&old.join("bin/kori"), PREVIOUS, marker);
    let output = sandbox.install_sh(&old, None);
    assert!(output.status.success(), "{output:?}");

    let new = sandbox.tree(RUNNING, Some(Path::new(env!("CARGO_BIN_EXE_kori-update"))));
    window_script(&new.join("bin/kori"), RUNNING, marker);
    write_script(&new.join("bin/korid"), korid_body);
    let target = lib(sandbox).join(RUNNING);
    std::fs::rename(&new, &target).unwrap();
    target.join("bin/kori-update")
}

/// A process standing for the window, which exits after `seconds`.
fn window(seconds: &str) -> Child {
    Command::new("sleep").arg(seconds).spawn().unwrap()
}

fn restart(session: &Session, sandbox: &Sandbox, orchestrator: &Path, args: &[&str]) -> Run {
    Run::from(
        session
            .command(sandbox, orchestrator)
            .arg("restart")
            .args(args)
            .output_retry()
            .unwrap(),
    )
}

/// The epic's first proof: the window spawns the new updater with `--apply`,
/// the switch happens after the window exits, the changed unit is reloaded,
/// the daemon restarted over D-Bus answers with the new version, and the
/// window comes back.
#[test]
fn restart_applies_restarts_validates_and_reopens_the_window() {
    let sandbox = Sandbox::new("restart-ok");
    let marker = sandbox.root.join("window-launched");
    let orchestrator = staged(&sandbox, &format!("echo 'korid {RUNNING}'"), &marker);
    // The new release changes its unit, so systemd's copy goes stale.
    let template = lib(&sandbox)
        .join(RUNNING)
        .join("lib/systemd/user/korid.service");
    let mut unit = std::fs::read_to_string(&template).unwrap();
    unit.push_str("# changed in this release\n");
    std::fs::write(&template, unit).unwrap();

    let session = Session::start(&sandbox);
    let mut old_window = window("0.4");
    let pid = old_window.id().to_string();
    let run = restart(
        &session,
        &sandbox,
        &orchestrator,
        &["--wait-pid", &pid, "--apply", RUNNING],
    );
    old_window.wait().unwrap();

    let event = run.assert_event("restarted");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(event["outcome"], "ok");
    assert_eq!(event["daemon_version"], RUNNING);
    assert_eq!(event["from"], PREVIOUS);
    assert_eq!(event["to"], RUNNING);
    assert_eq!(current(&sandbox), RUNNING);
    assert_eq!(
        session.calls(),
        ["Reload", "RestartUnit korid.service replace"],
        "the unit changed, so systemd reloads it before the restart"
    );
    assert!(launched(&marker), "the window was not reopened");

    let state = sandbox.state();
    assert_eq!(state["outcome"], "ok");
    assert_eq!(state["daemon_version"], RUNNING);
    assert_eq!(state["unit_changed"], true);
    // The sandbox installs no device rule, so the new one differs: the
    // window that comes back reads the root commands from here, since the
    // `restarted` line went to a window that had exited.
    assert_eq!(state["root_command"], event["root_command"]);
    assert!(
        state["root_command"]
            .as_str()
            .is_some_and(|command| command.contains("udevadm control --reload")),
        "{state}"
    );
    let waited = state["waited_ms"].as_u64().unwrap();
    assert!((300..10_000).contains(&waited), "{waited}");
    let log = std::fs::read_to_string(sandbox.state_dir().join("update.log")).unwrap();
    assert!(
        log.contains(&format!("waited {waited} ms for the window (pid {pid})")),
        "{log}"
    );
    // The switch happened after the window exited, not before.
    let wait_line = log.lines().position(|l| l.contains("waited")).unwrap();
    let switch_line = log.lines().position(|l| l.contains("switched")).unwrap();
    assert!(wait_line < switch_line, "{log}");
}

/// The epic's second proof: an N+1 whose `korid` exits at start ends with N
/// running again, and `update.json` says `rolled_back`. The failed version
/// stays until the next update that works removes it.
#[test]
fn a_daemon_that_does_not_start_rolls_the_tarball_back() {
    let sandbox = Sandbox::new("restart-rollback");
    let marker = sandbox.root.join("window-launched");
    let orchestrator = staged(&sandbox, "exit 1", &marker);
    let session = Session::start(&sandbox);

    let run = restart(
        &session,
        &sandbox,
        &orchestrator,
        &["--wait-pid", "0", "--apply", RUNNING],
    );
    let event = run.assert_event("restarted");
    assert_eq!(run.code, Some(1));
    assert_eq!(event["outcome"], "rolled_back");
    assert_eq!(event["reason"], "no_answer");
    assert_eq!(current(&sandbox), PREVIOUS);
    assert_eq!(sandbox.kori_version(), format!("kori {PREVIOUS}"));
    assert_eq!(
        session.calls(),
        [
            "RestartUnit korid.service replace",
            "ResetFailedUnit korid.service",
            "RestartUnit korid.service replace",
        ]
    );
    // The previous daemon is back.
    assert_eq!(
        kori_core::client::Client::connect(&session.socket)
            .unwrap()
            .daemon_version(),
        PREVIOUS
    );
    assert!(launched(&marker));

    let state = sandbox.state();
    assert_eq!(state["outcome"], "rolled_back");
    assert_eq!(state["from"], PREVIOUS);
    assert_eq!(state["to"], RUNNING);
    assert_eq!(state["reason"], "no_answer");
    assert!(
        lib(&sandbox).join(RUNNING).is_dir(),
        "the failed version stays"
    );

    // The next update that works removes it.
    let next = sandbox.tree("98.0.0", None);
    std::fs::rename(&next, lib(&sandbox).join("98.0.0")).unwrap();
    let run = Run::from(
        session
            .command(&sandbox, &orchestrator)
            .args(["apply", "98.0.0"])
            .output_retry()
            .unwrap(),
    );
    run.assert_event("applied");
    assert!(
        !lib(&sandbox).join(RUNNING).exists(),
        "the failed version stays"
    );
    assert!(lib(&sandbox).join(PREVIOUS).is_dir());
    assert!(sandbox.state().get("failed_version").is_none());
}

#[test]
fn another_version_answering_is_recorded_and_not_restarted_again() {
    let sandbox = Sandbox::new("restart-mismatch");
    let marker = sandbox.root.join("window-launched");
    let orchestrator = staged(&sandbox, "echo 'korid 0.0.9'", &marker);
    let session = Session::start(&sandbox);

    let run = restart(
        &session,
        &sandbox,
        &orchestrator,
        &["--wait-pid", "0", "--apply", RUNNING],
    );
    let event = run.assert_event("restarted");
    assert_eq!(event["outcome"], "version_mismatch");
    assert_eq!(event["daemon_version"], "0.0.9");
    assert_eq!(event["expected"], RUNNING);
    assert_eq!(session.calls(), ["RestartUnit korid.service replace"]);
    assert_eq!(current(&sandbox), RUNNING, "a daemon that answers is kept");
    let state = sandbox.state();
    assert_eq!(state["outcome"], "version_mismatch");
    assert_eq!(state["daemon_version"], "0.0.9");
    assert_eq!(state["expected_version"], RUNNING);
    assert!(launched(&marker));
}

/// No bus, a unit systemd does not hold, or one that is not running: nothing
/// is signalled, the window comes back, and the outcome says why.
#[test]
fn an_unmanaged_daemon_is_not_signalled() {
    for case in ["no_session_bus", "unit_not_loaded", "unit_not_active"] {
        let sandbox = Sandbox::new("restart-unmanaged");
        let marker = sandbox.root.join("window-launched");
        let orchestrator = staged(&sandbox, &format!("echo 'korid {RUNNING}'"), &marker);
        let session = Session::start(&sandbox);
        {
            let mut state = session.state.lock().unwrap();
            state.loaded = case != "unit_not_loaded";
            state.active = case != "unit_not_active";
        }
        let mut command = session.command(&sandbox, &orchestrator);
        if case == "no_session_bus" {
            command
                .env_remove("DBUS_SESSION_BUS_ADDRESS")
                .env("XDG_RUNTIME_DIR", sandbox.root.join("nowhere"));
        }
        let run = Run::from(
            command
                .args(["restart", "--wait-pid", "0", "--apply", RUNNING])
                .output_retry()
                .unwrap(),
        );
        let event = run.assert_event("restarted");
        assert_eq!(run.code, Some(0), "{case}");
        assert_eq!(event["outcome"], "daemon_unmanaged", "{case}");
        assert_eq!(event["reason"], case);
        assert!(session.calls().is_empty(), "{case}: {:?}", session.calls());
        assert_eq!(sandbox.state()["outcome"], "daemon_unmanaged");
        assert!(launched(&marker), "{case}");
    }
}

/// A packaged install has nothing to roll back: the daemon that does not come
/// back is reported, no file changes, and the window is launched.
#[test]
fn a_packaged_install_is_not_rolled_back() {
    let sandbox = Sandbox::new("restart-package");
    let marker = sandbox.root.join("window-launched");
    let usr = sandbox.system_root().join("usr");
    std::fs::create_dir_all(usr.join("bin")).unwrap();
    std::fs::create_dir_all(usr.join("lib/kori")).unwrap();
    std::fs::write(usr.join("lib/kori/install-method"), "rpm\n").unwrap();
    let orchestrator = usr.join("bin/kori-update");
    std::fs::copy(env!("CARGO_BIN_EXE_kori-update"), &orchestrator).unwrap();
    window_script(&usr.join("bin/kori"), RUNNING, &marker);
    write_script(&usr.join("bin/korid"), "exit 1");
    std::fs::create_dir_all(sandbox.unit_file().parent().unwrap()).unwrap();
    std::fs::write(
        sandbox.unit_file(),
        format!("[Service]\nExecStart={}\n", usr.join("bin/korid").display()),
    )
    .unwrap();
    // The daemon running before the upgrade.
    let before = sandbox.root.join("old-korid");
    write_script(&before, "echo 'korid 0.0.1'");
    let unit = std::fs::read_to_string(sandbox.unit_file()).unwrap();
    std::fs::write(
        sandbox.unit_file(),
        format!("[Service]\nExecStart={}\n", before.display()),
    )
    .unwrap();
    let session = Session::start(&sandbox);
    std::fs::write(sandbox.unit_file(), &unit).unwrap();
    session.state.lock().unwrap().read_unit = unit;
    let listing = |dir: &Path| {
        let mut out = Vec::new();
        for entry in walk(dir) {
            out.push((entry.clone(), std::fs::read(&entry).ok()));
        }
        out
    };
    let usr_before = listing(&usr);

    let run = restart(&session, &sandbox, &orchestrator, &["--wait-pid", "0"]);
    let event = run.assert_event("restarted");
    assert_eq!(event["outcome"], "daemon_failed");
    assert_eq!(session.calls(), ["RestartUnit korid.service replace"]);
    assert_eq!(
        listing(&usr),
        usr_before,
        "a packaged install is not touched"
    );
    assert!(!sandbox.prefix().exists());
    assert_eq!(sandbox.state()["outcome"], "daemon_failed");
    assert!(launched(&marker));
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// `kori-update rollback` from a terminal: back to the previous version with
/// the daemon restarted onto it, then refused once nothing older is left.
#[test]
fn rollback_returns_to_the_previous_version_once() {
    let sandbox = Sandbox::new("rollback");
    let marker = sandbox.root.join("window-launched");
    let orchestrator = staged(&sandbox, &format!("echo 'korid {RUNNING}'"), &marker);
    let session = Session::start(&sandbox);
    let run = restart(
        &session,
        &sandbox,
        &orchestrator,
        &["--wait-pid", "0", "--apply", RUNNING],
    );
    assert_eq!(run.assert_event("restarted")["outcome"], "ok");
    assert!(launched(&marker));
    std::fs::remove_file(&marker).unwrap();

    let stable = sandbox.prefix().join("bin/kori-update");
    let run = Run::from(
        session
            .command(&sandbox, &stable)
            .arg("rollback")
            .output_retry()
            .unwrap(),
    );
    let event = run.assert_event("rolled_back");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(event["from"], RUNNING);
    assert_eq!(event["to"], PREVIOUS);
    assert_eq!(event["daemon_version"], PREVIOUS);
    assert_eq!(current(&sandbox), PREVIOUS);
    assert_eq!(
        session.calls().last().unwrap(),
        "RestartUnit korid.service replace"
    );
    assert!(
        !marker.exists(),
        "a terminal rollback does not open the window"
    );

    // Nothing below 0.0.1: refused, and nothing moves. The stable updater is
    // now 0.0.1's script, so the new version's binary is asked.
    let calls = session.calls().len();
    let run = Run::from(
        session
            .command(&sandbox, &orchestrator)
            .arg("rollback")
            .output_retry()
            .unwrap(),
    );
    run.assert_reason("failed", "no_previous_version");
    assert_eq!(run.code, Some(1));
    assert_eq!(current(&sandbox), PREVIOUS);
    assert_eq!(session.calls().len(), calls, "nothing was restarted");
}
