// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! `kori-update download --package` and `install`, run from the `/usr/bin`
//! of a packaged install, against a loopback feed serving the signed 99.0.0
//! fixtures and a private D-Bus system bus on which the test plays
//! PackageKit.
//!
//! The binary under test goes through everything it does on a desktop: a
//! real bus (`dbus-daemon`), real `org.freedesktop.PackageKit` calls, and the
//! transaction's signals as packagekitd 1.4.1 emits them. Only the far side
//! is the test's, which records each call and replays one ending: installed,
//! the polkit prompt dismissed (`ErrorCode` `not-authorized` then `Finished`
//! failed, `pk-transaction.c`), or another error.
//!
//! Every command here runs with `DBUS_SYSTEM_BUS_ADDRESS` set, so none can
//! reach the machine's real PackageKit.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use support::{Bus, OutputRetry, Reply, Run, Sandbox, Server, release};
use zbus::zvariant::{OwnedObjectPath, Value};

const RPM: &str = "kori-99.0.0-1.x86_64.rpm";
const DEB: &str = "kori_99.0.0-1_amd64.deb";
const TRANSACTION: &str = "/7_kori";

/// How the fake PackageKit ends the transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Installed,
    Dismissed,
    Error,
    /// Another peer on the bus emits `Finished` success on the
    /// transaction's path first; PackageKit then fails it.
    Spoofed,
    /// packagekitd leaves the bus mid-transaction, emitting no `Finished`.
    Vanished,
}

/// What the fake PackageKit offers and was asked.
struct State {
    roles: u64,
    ending: Ending,
    calls: Vec<String>,
}

struct PackageKit {
    state: Arc<Mutex<State>>,
}

#[zbus::interface(name = "org.freedesktop.PackageKit")]
impl PackageKit {
    fn create_transaction(&self) -> OwnedObjectPath {
        self.state
            .lock()
            .unwrap()
            .calls
            .push("CreateTransaction".into());
        OwnedObjectPath::try_from(TRANSACTION).unwrap()
    }

    #[zbus(property)]
    fn roles(&self) -> u64 {
        self.state.lock().unwrap().roles
    }
}

/// What the interface of a PackageKit newer than 1.4 looks like from here:
/// the same object under another interface name.
struct PackageKit1;

#[zbus::interface(name = "org.freedesktop.packagekit1")]
impl PackageKit1 {
    fn create_transaction(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(TRANSACTION).unwrap()
    }

    #[zbus(property)]
    fn roles(&self) -> u64 {
        u64::MAX
    }
}

struct Transaction {
    state: Arc<Mutex<State>>,
    connection: Arc<Mutex<Option<zbus::blocking::Connection>>>,
    /// A second, unprivileged connection on the same bus.
    intruder: zbus::blocking::Connection,
}

#[zbus::interface(name = "org.freedesktop.PackageKit.Transaction")]
impl Transaction {
    fn set_hints(&self, hints: Vec<String>) {
        self.state
            .lock()
            .unwrap()
            .calls
            .push(format!("SetHints {hints:?}"));
    }

    fn install_files(&self, flags: u64, paths: Vec<String>) {
        let ending = {
            let mut state = self.state.lock().unwrap();
            state.calls.push(format!("InstallFiles {flags} {paths:?}"));
            state.ending
        };
        let connection = self.connection.lock().unwrap().clone().unwrap();
        let intruder = self.intruder.clone();
        // After the reply, as packagekitd emits them from its main loop.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let percent = |value: u32| {
                let mut changed: HashMap<&str, Value<'_>> = HashMap::new();
                changed.insert("Percentage", Value::from(value));
                changed.insert("Status", Value::from(9u32));
                connection
                    .emit_signal(
                        None::<&str>,
                        TRANSACTION,
                        "org.freedesktop.DBus.Properties",
                        "PropertiesChanged",
                        &(
                            "org.freedesktop.PackageKit.Transaction",
                            changed,
                            Vec::<&str>::new(),
                        ),
                    )
                    .unwrap();
            };
            let signal = |member: &str, body: &(u32, &str)| {
                connection
                    .emit_signal(
                        None::<&str>,
                        TRANSACTION,
                        "org.freedesktop.PackageKit.Transaction",
                        member,
                        body,
                    )
                    .unwrap();
            };
            let finished = |exit: u32| {
                connection
                    .emit_signal(
                        None::<&str>,
                        TRANSACTION,
                        "org.freedesktop.PackageKit.Transaction",
                        "Finished",
                        &(exit, 1200u32),
                    )
                    .unwrap();
            };
            match ending {
                Ending::Installed => {
                    for value in [101, 0, 0, 40, 101, 100] {
                        percent(value);
                    }
                    finished(1);
                }
                Ending::Dismissed => {
                    signal("ErrorCode", &(48, "Failed to obtain authentication."));
                    finished(2);
                }
                Ending::Error => {
                    percent(10);
                    signal("ErrorCode", &(4, "dnf5 says no"));
                    finished(2);
                }
                Ending::Spoofed => {
                    intruder
                        .emit_signal(
                            None::<&str>,
                            TRANSACTION,
                            "org.freedesktop.PackageKit.Transaction",
                            "Finished",
                            &(1u32, 0u32),
                        )
                        .unwrap();
                    std::thread::sleep(Duration::from_millis(50));
                    signal("ErrorCode", &(4, "dnf5 says no"));
                    finished(2);
                }
                Ending::Vanished => {
                    percent(10);
                    connection
                        .release_name("org.freedesktop.PackageKit")
                        .unwrap();
                }
            }
        });
    }
}

/// The system bus the updater reaches, and what is on it.
struct System {
    state: Arc<Mutex<State>>,
    _connection: Option<zbus::blocking::Connection>,
    bus: Bus,
}

/// What the system bus holds.
enum Offer {
    /// PackageKit 1.4 with these roles, ending the transaction so.
    PackageKit { roles: u64, ending: Ending },
    /// Only the `org.freedesktop.packagekit1` interface.
    PackageKit1,
    /// No PackageKit at all.
    Nothing,
}

const ALL_ROLES: u64 = u64::MAX;

impl System {
    fn start(sandbox: &Sandbox, offer: Offer) -> Self {
        let dir = sandbox.root.join("run-system");
        std::fs::create_dir_all(&dir).unwrap();
        let bus = Bus::start(&dir);
        let (roles, ending) = match offer {
            Offer::PackageKit { roles, ending } => (roles, ending),
            _ => (0, Ending::Error),
        };
        let state = Arc::new(Mutex::new(State {
            roles,
            ending,
            calls: Vec::new(),
        }));
        let builder = zbus::blocking::connection::Builder::address(bus.address.as_str()).unwrap();
        let connection = match offer {
            Offer::Nothing => None,
            Offer::PackageKit1 => Some(
                builder
                    .name("org.freedesktop.PackageKit")
                    .unwrap()
                    .serve_at("/org/freedesktop/PackageKit", PackageKit1)
                    .unwrap()
                    .build()
                    .unwrap(),
            ),
            Offer::PackageKit { .. } => {
                let shared = Arc::new(Mutex::new(None));
                let connection = builder
                    .name("org.freedesktop.PackageKit")
                    .unwrap()
                    .serve_at(
                        "/org/freedesktop/PackageKit",
                        PackageKit {
                            state: state.clone(),
                        },
                    )
                    .unwrap()
                    .serve_at(
                        TRANSACTION,
                        Transaction {
                            state: state.clone(),
                            connection: shared.clone(),
                            intruder: zbus::blocking::connection::Builder::address(
                                bus.address.as_str(),
                            )
                            .unwrap()
                            .build()
                            .unwrap(),
                        },
                    )
                    .unwrap()
                    .build()
                    .unwrap();
                *shared.lock().unwrap() = Some(connection.clone());
                Some(connection)
            }
        };
        Self {
            state,
            _connection: connection,
            bus,
        }
    }

    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }
}

/// A packaged install: this build as `/usr/bin/kori-update` and the marker
/// the package writes.
fn packaged(sandbox: &Sandbox, method: &str) -> PathBuf {
    let bin = sandbox.system_root().join("usr/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let updater = bin.join("kori-update");
    std::fs::copy(env!("CARGO_BIN_EXE_kori-update"), &updater).unwrap();
    let marker = sandbox.system_root().join("usr/lib/kori/install-method");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(marker, format!("{method}\n")).unwrap();
    updater
}

/// A feed serving the signed 99.0.0 release, whose manifest gives the
/// packages the digests of the bytes `deb` and `rpm`.
fn feed() -> Server {
    let feed = Server::start();
    feed.serve_release(&release("v99.0.0"));
    feed.route(&format!("/{RPM}"), Reply::ok("rpm"));
    feed.route(&format!("/{DEB}"), Reply::ok("deb"));
    feed
}

/// `updater` with these arguments, on `system_bus`, against `feed`.
fn run(
    sandbox: &Sandbox,
    updater: &Path,
    system_bus: &str,
    feed: Option<&Server>,
    env: &[(&str, &str)],
    arguments: &[&str],
) -> Run {
    let mut command = sandbox.command_for(updater);
    command.env("DBUS_SYSTEM_BUS_ADDRESS", system_bus);
    if let Some(feed) = feed {
        command.env("KORI_UPDATE_FEED_URL", feed.base());
    }
    for (name, value) in env {
        command.env(name, value);
    }
    Run::from(command.args(arguments).output_retry().unwrap())
}

/// Every line, parsed.
fn lines(run: &Run) -> Vec<serde_json::Value> {
    run.stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn final_event(run: &Run) -> serde_json::Value {
    let lines = lines(run);
    lines
        .last()
        .cloned()
        .unwrap_or_else(|| panic!("no output: {}", run.stderr))
}

/// A bus address nothing listens on: a command that reaches D-Bus there
/// fails rather than finding the machine's own.
fn dead_bus(sandbox: &Sandbox) -> String {
    format!("unix:path={}", sandbox.root.join("no-bus").display())
}

fn cache_dir(sandbox: &Sandbox) -> PathBuf {
    sandbox.root.join("cache/kori/updates/99.0.0")
}

/// `download --package` on an `.rpm` install, which every `install` test
/// starts from.
fn downloaded(sandbox: &Sandbox, updater: &Path) -> PathBuf {
    let feed = feed();
    let run = run(
        sandbox,
        updater,
        &dead_bus(sandbox),
        Some(&feed),
        &[],
        &["download", "--package"],
    );
    let event = final_event(&run);
    assert_eq!(
        event["event"], "downloaded",
        "{} / {}",
        run.stdout, run.stderr
    );
    PathBuf::from(event["package"].as_str().unwrap())
}

#[test]
fn download_package_stages_the_verified_rpm_in_the_compiled_staging_directory() {
    let sandbox = Sandbox::new("package-download");
    let updater = packaged(&sandbox, "rpm");
    let feed = feed();
    let run = run(
        &sandbox,
        &updater,
        &dead_bus(&sandbox),
        Some(&feed),
        &[],
        &["download", "--package"],
    );
    assert_eq!(run.code, Some(0), "{} / {}", run.stdout, run.stderr);
    let lines = lines(&run);
    let event = lines.last().unwrap();
    let path = cache_dir(&sandbox).join(RPM);
    assert_eq!(event["event"], "downloaded");
    assert_eq!(event["version"], "99.0.0");
    assert_eq!(event["package"], path.to_str().unwrap());
    assert_eq!(event["orchestrator"], updater.to_str().unwrap());
    // US-008's streaming: progress lines, then the file, under its own name.
    assert!(
        lines[..lines.len() - 1]
            .iter()
            .all(|line| line["event"] == "progress")
    );
    assert_eq!(lines[lines.len() - 2]["percent"], 100);
    assert_eq!(std::fs::read(&path).unwrap(), b"rpm");
    assert!(!cache_dir(&sandbox).join(format!("{RPM}.partial")).exists());
    assert!(feed.paths().contains(&format!("/{RPM}")));
    assert!(!feed.paths().iter().any(|path| path.ends_with(".deb")));
    assert_eq!(sandbox.state()["package"]["path"], path.to_str().unwrap());
}

#[test]
fn download_package_takes_the_deb_on_a_deb_install() {
    let sandbox = Sandbox::new("package-download-deb");
    let updater = packaged(&sandbox, "deb");
    let feed = feed();
    let run = run(
        &sandbox,
        &updater,
        &dead_bus(&sandbox),
        Some(&feed),
        &[],
        &["download", "--package"],
    );
    let event = final_event(&run);
    assert_eq!(event["event"], "downloaded", "{}", run.stderr);
    assert_eq!(
        event["package"],
        cache_dir(&sandbox).join(DEB).to_str().unwrap()
    );
}

#[test]
fn download_package_refuses_a_digest_mismatch_and_a_file_over_the_cap() {
    let sandbox = Sandbox::new("package-download-bad");
    let updater = packaged(&sandbox, "rpm");
    let feed = feed();
    feed.route(&format!("/{RPM}"), Reply::ok("not the rpm"));
    let mismatch = run(
        &sandbox,
        &updater,
        &dead_bus(&sandbox),
        Some(&feed),
        &[],
        &["download", "--package"],
    );
    let event = final_event(&mismatch);
    assert_eq!(
        (event["event"].as_str(), event["reason"].as_str()),
        (Some("failed"), Some("digest_mismatch"))
    );
    assert!(!cache_dir(&sandbox).join(RPM).exists());
    assert!(!cache_dir(&sandbox).join(format!("{RPM}.partial")).exists());

    feed.route(
        &format!("/{RPM}"),
        Reply::ok(vec![0u8; 64 * 1024 * 1024 + 1]),
    );
    let large = run(
        &sandbox,
        &updater,
        &dead_bus(&sandbox),
        Some(&feed),
        &[],
        &["download", "--package"],
    );
    let event = final_event(&large);
    assert_eq!(
        (event["event"].as_str(), event["reason"].as_str()),
        (Some("failed"), Some("too_large"))
    );
    let state = sandbox.state_dir().join("update.json");
    assert!(!state.exists() || sandbox.state().get("package").is_none());
}

#[test]
fn download_package_is_refused_on_an_install_no_package_made() {
    let sandbox = Sandbox::new("package-download-source");
    let feed = feed();
    let run = run(
        &sandbox,
        Path::new(env!("CARGO_BIN_EXE_kori-update")),
        &dead_bus(&sandbox),
        Some(&feed),
        &[],
        &["download", "--package"],
    );
    run.assert_reason("failed", "not_package_install");
    assert_eq!(feed.connection_count(), 0);
}

#[test]
fn install_hands_the_verified_file_to_packagekit_and_reports_installed() {
    let sandbox = Sandbox::new("package-install");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    let system = System::start(
        &sandbox,
        Offer::PackageKit {
            roles: ALL_ROLES,
            ending: Ending::Installed,
        },
    );
    let run = run(
        &sandbox,
        &updater,
        &system.bus.address,
        None,
        &[],
        &["install"],
    );
    assert_eq!(run.code, Some(0), "{} / {}", run.stdout, run.stderr);
    assert_eq!(
        system.calls(),
        vec![
            "CreateTransaction".to_owned(),
            "SetHints [\"interactive=true\"]".to_owned(),
            format!("InstallFiles 0 [{:?}]", package.to_str().unwrap()),
        ]
    );
    let lines = lines(&run);
    let percents: Vec<&serde_json::Value> = lines
        .iter()
        .filter(|line| line["event"] == "progress")
        .map(|line| &line["percent"])
        .collect();
    // Each change printed once, 101 as null.
    assert_eq!(
        percents,
        vec![
            &serde_json::Value::Null,
            &serde_json::json!(0),
            &serde_json::json!(40),
            &serde_json::Value::Null,
            &serde_json::json!(100),
        ]
    );
    let event = lines.last().unwrap();
    assert_eq!(event["event"], "installed");
    assert_eq!(event["version"], "99.0.0");
    assert!(!package.exists());
    assert!(sandbox.state().get("package").is_none());
}

#[test]
fn a_dismissed_prompt_is_cancelled_and_keeps_the_package() {
    let sandbox = Sandbox::new("package-dismissed");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    let system = System::start(
        &sandbox,
        Offer::PackageKit {
            roles: ALL_ROLES,
            ending: Ending::Dismissed,
        },
    );
    let run = run(
        &sandbox,
        &updater,
        &system.bus.address,
        None,
        &[],
        &["install"],
    );
    run.assert_event("cancelled");
    assert_eq!(run.code, Some(1));
    assert_eq!(std::fs::read(&package).unwrap(), b"rpm");
    assert_eq!(
        sandbox.state()["package"]["path"],
        package.to_str().unwrap()
    );
}

#[test]
fn any_other_error_is_failed_with_packagekits_code_and_details() {
    let sandbox = Sandbox::new("package-error");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    let system = System::start(
        &sandbox,
        Offer::PackageKit {
            roles: ALL_ROLES,
            ending: Ending::Error,
        },
    );
    let run = run(
        &sandbox,
        &updater,
        &system.bus.address,
        None,
        &[],
        &["install"],
    );
    let event = final_event(&run);
    assert_eq!(event["event"], "failed", "{}", run.stdout);
    assert_eq!(event["reason"], "packagekit");
    assert_eq!(event["code"], 4);
    assert_eq!(event["details"], "dnf5 says no");
    assert_eq!(run.code, Some(1));
    assert!(package.exists());
}

/// The bus lets any peer emit a signal on any path: a `Finished` from
/// anyone but packagekitd must not report an install that did not happen,
/// nor delete the verified package.
#[test]
fn a_finished_signal_from_another_peer_is_ignored() {
    let sandbox = Sandbox::new("package-spoofed");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    let system = System::start(
        &sandbox,
        Offer::PackageKit {
            roles: ALL_ROLES,
            ending: Ending::Spoofed,
        },
    );
    let run = run(
        &sandbox,
        &updater,
        &system.bus.address,
        None,
        &[],
        &["install"],
    );
    let event = final_event(&run);
    assert_eq!(event["event"], "failed", "{}", run.stdout);
    assert_eq!(event["code"], 4);
    assert!(package.exists());
}

/// packagekitd leaving the bus ends the wait instead of holding the run
/// lock forever.
#[test]
fn packagekit_leaving_the_bus_mid_transaction_is_failed() {
    let sandbox = Sandbox::new("package-vanished");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    let system = System::start(
        &sandbox,
        Offer::PackageKit {
            roles: ALL_ROLES,
            ending: Ending::Vanished,
        },
    );
    let run = run(
        &sandbox,
        &updater,
        &system.bus.address,
        None,
        &[],
        &["install"],
    );
    let event = final_event(&run);
    assert_eq!(
        (event["event"].as_str(), event["reason"].as_str()),
        (Some("failed"), Some("packagekit")),
        "{}",
        run.stdout
    );
    assert!(
        event["details"]
            .as_str()
            .unwrap()
            .contains("left the system bus"),
        "{}",
        run.stdout
    );
    assert_eq!(run.code, Some(1));
    assert!(package.exists());
}

/// The three ways PackageKit can be missing or unable, each answered with
/// the command, and the `.deb` spelling of it.
#[test]
fn without_a_packagekit_that_installs_files_the_answer_is_the_command() {
    for (name, offer, method) in [
        ("package-none", Offer::Nothing, "rpm"),
        ("package-none-deb", Offer::Nothing, "deb"),
        (
            "package-no-role",
            Offer::PackageKit {
                roles: ALL_ROLES & !(1 << 10),
                ending: Ending::Installed,
            },
            "rpm",
        ),
        ("package-packagekit1", Offer::PackageKit1, "rpm"),
    ] {
        let sandbox = Sandbox::new(name);
        let updater = packaged(&sandbox, method);
        let package = downloaded(&sandbox, &updater);
        let system = System::start(&sandbox, offer);
        let run = run(
            &sandbox,
            &updater,
            &system.bus.address,
            None,
            &[],
            &["install"],
        );
        let event = final_event(&run);
        assert_eq!(event["event"], "manual", "{name}: {}", run.stderr);
        let tool = if method == "deb" { "apt" } else { "dnf" };
        assert_eq!(
            event["command"],
            format!("sudo {tool} install {}", package.display()),
            "{name}"
        );
        assert!(
            !system.calls().contains(&"CreateTransaction".to_owned()),
            "{name}"
        );
        assert!(package.exists(), "{name}");
    }
}

/// A staging directory of `none` decides before any bus is opened: the bus
/// given here does not exist, and a connection attempt would be logged.
#[test]
fn a_staging_directory_of_none_answers_manual_without_d_bus() {
    let sandbox = Sandbox::new("package-staging-none");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    let run = run(
        &sandbox,
        &updater,
        &dead_bus(&sandbox),
        None,
        &[("KORI_UPDATE_TEST_PACKAGE_STAGING", "none")],
        &["install"],
    );
    let event = run.assert_event("manual");
    assert_eq!(
        event["command"],
        format!("sudo dnf install {}", package.display())
    );
    assert!(run.stderr.contains("no directory packagekitd can read"));
    assert!(!run.stderr.contains("system bus"), "{}", run.stderr);
}

#[test]
fn install_refuses_a_package_changed_since_its_download() {
    let sandbox = Sandbox::new("package-tampered");
    let updater = packaged(&sandbox, "rpm");
    let package = downloaded(&sandbox, &updater);
    std::fs::write(&package, b"swapped").unwrap();
    let system = System::start(
        &sandbox,
        Offer::PackageKit {
            roles: ALL_ROLES,
            ending: Ending::Installed,
        },
    );
    let run = run(
        &sandbox,
        &updater,
        &system.bus.address,
        None,
        &[],
        &["install"],
    );
    run.assert_reason("failed", "digest_mismatch");
    assert!(system.calls().is_empty());
    assert!(!package.exists());
}

#[test]
fn install_without_a_downloaded_package_is_not_staged() {
    let sandbox = Sandbox::new("package-not-staged");
    let updater = packaged(&sandbox, "rpm");
    let run = run(
        &sandbox,
        &updater,
        &dead_bus(&sandbox),
        None,
        &[],
        &["install"],
    );
    run.assert_reason("failed", "not_staged");
}
