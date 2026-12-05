// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Updates a `.deb` or `.rpm` install through PackageKit.
//!
//! `download --package` streams the package the signed manifest names into
//! the staging directory, with the tarball's digest check and size cap, and
//! records it in `update.json`. `install` checks its digest again and hands
//! its path to PackageKit's `InstallFiles` over the system bus. PackageKit asks
//! polkit for the administrator password itself, so Kori never escalates: it
//! only ever runs as the operator.
//!
//! Whenever PackageKit cannot do it (no service, a backend without the
//! install-files role, only the future `org.freedesktop.packagekit1`
//! interface, or no staging directory packagekitd can read), the answer is
//! `manual` with the command that installs the same verified file from a
//! terminal.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use ring::digest::{Context as Digest, SHA256};
use zbus::MatchRule;
use zbus::blocking::fdo::DBusProxy;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::names::{BusName, OwnedUniqueName};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::event::{Event, Failure, Method, emit};
use crate::hooks::Quota;
use crate::install::Install;
use crate::local::{self, Dirs, StagedPackage};
use crate::manifest::Release;
use crate::stage::{self, Fetch, PARTIAL};

/// Where a package waits for packagekitd, which opens the path itself, as
/// root, under SELinux. Measured by `scripts/probe-packagekit.py`, which
/// records it as `staging_dir` in `docs/packagekit-install-files-probe.json`
/// (a test holds the two equal): on Fedora 45 with SELinux enforcing, dnf5
/// read a package from both places, and the cache was asked first.
pub const STAGING: Staging = Staging::Cache;

/// The places the probe tries, in its order, and `None` when it found none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Staging {
    /// `$XDG_CACHE_HOME/kori/updates`.
    Cache,
    /// `$XDG_RUNTIME_DIR/kori/updates`.
    Runtime,
    /// packagekitd could read neither: every install is `manual`.
    None,
}

impl Staging {
    /// The spelling the probe writes.
    pub fn as_str(self) -> &'static str {
        match self {
            Staging::Cache => "$XDG_CACHE_HOME/kori/updates",
            Staging::Runtime => "$XDG_RUNTIME_DIR/kori/updates",
            Staging::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Staging::Cache, Staging::Runtime, Staging::None]
            .into_iter()
            .find(|staging| staging.as_str() == text)
    }
}

fn staging() -> Staging {
    crate::hooks::package_staging(STAGING)
}

/// The directory `download --package` writes into. With no directory
/// packagekitd can read, the package still goes to the cache, from which the
/// `manual` command installs it as root.
pub fn package_dir(dirs: &Dirs) -> PathBuf {
    if staging() == Staging::Runtime
        && let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    {
        return runtime.join("kori/updates");
    }
    dirs.cache.join("updates")
}

/// The name of the package the release builds for `method`, as the verified
/// manifest lists it.
fn artifact(release: &Release, method: Method) -> Option<&crate::manifest::Entry> {
    let version = release.version.to_string();
    let (prefix, suffix) = match method {
        Method::Rpm => (format!("kori-{version}-"), ".x86_64.rpm"),
        Method::Deb => (format!("kori_{version}-"), "_amd64.deb"),
        _ => return None,
    };
    // The manifest already held every name to the signed version and a
    // numeric package release (`manifest::check_name`).
    release
        .entries
        .iter()
        .find(|entry| entry.name.starts_with(&prefix) && entry.name.ends_with(suffix))
}

/// Downloads and verifies the package of `release` for this install, prints
/// progress on `out`, and records it for `install`.
pub fn download(
    dirs: &Dirs,
    install: &Install,
    release: &Release,
    fetch: &mut Fetch<'_>,
    out: &mut dyn Write,
) -> Event {
    let Some(entry) = artifact(release, install.method) else {
        return Event::Failed {
            reason: Failure::NoArtifact,
        };
    };
    let version = release.version.to_string();
    let dir = package_dir(dirs).join(&version);
    let partial = dir.join(format!("{}{PARTIAL}", entry.name));
    let target = dir.join(&entry.name);
    let mut quota = Quota::from_env();
    let digest = match stage::receive(&dir, &partial, &mut quota, fetch, &entry.name, out) {
        Ok(digest) => digest,
        Err(reason) => {
            let _ = std::fs::remove_file(&partial);
            return Event::Failed { reason };
        }
    };
    if digest != entry.sha256 {
        let _ = std::fs::remove_file(&partial);
        return Event::Failed {
            reason: Failure::DigestMismatch,
        };
    }
    if let Err(error) = std::fs::rename(&partial, &target) {
        let _ = std::fs::remove_file(&partial);
        return Event::Failed {
            reason: stage::write_failure(&error),
        };
    }
    let staged = StagedPackage {
        version: version.clone(),
        path: target.clone(),
        sha256: digest,
    };
    if let Err(reason) = local::record_package(dirs, &staged) {
        return Event::Failed { reason };
    }
    Event::Downloaded {
        version,
        // The package replaces the stable updater in place, so the one that
        // finishes the update is found where this one is.
        orchestrator: install.kori_update.to_string_lossy().into_owned(),
        package: Some(target.to_string_lossy().into_owned()),
    }
}

/// The SHA-256 of a file, in lowercase hex.
fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut digest = Digest::new(&SHA256);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(digest
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// The command that installs `path` from a terminal.
fn manual_command(method: Method, path: &Path) -> String {
    let tool = match method {
        Method::Deb => "apt",
        _ => "dnf",
    };
    format!(
        "sudo {tool} install {}",
        shell_quote(&path.to_string_lossy())
    )
}

/// `text` as one shell word: as is when it holds only characters no shell
/// reads specially, single-quoted otherwise.
fn shell_quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-+=:,@%".contains(&b));
    if plain {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

const SERVICE: &str = "org.freedesktop.PackageKit";
const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";
/// The sender, and interface, of the bus's own signals.
const BUS_DRIVER: &str = "org.freedesktop.DBus";

/// `PkRoleEnum` INSTALL_FILES, a bit of the `Roles` bitfield.
const ROLE_INSTALL_FILES: u32 = 10;
/// `PkExitEnum` values `Finished` carries.
const EXIT_SUCCESS: u32 = 1;
const EXIT_CANCELLED: u32 = 3;
/// `PkErrorEnum` values that mean the operator said no: `not-authorized` is
/// what packagekitd emits when polkit's prompt is dismissed ("Failed to
/// obtain authentication.", `pk-transaction.c` 1.4.1), `transaction-cancelled`
/// when the transaction is cancelled.
const ERROR_NOT_AUTHORIZED: u32 = 48;
const ERROR_TRANSACTION_CANCELLED: u32 = 17;
/// The `Percentage` PackageKit reports when it cannot tell.
const PERCENT_UNKNOWN: u32 = 101;

#[zbus::proxy(
    interface = "org.freedesktop.PackageKit",
    default_service = "org.freedesktop.PackageKit",
    default_path = "/org/freedesktop/PackageKit",
    gen_async = false
)]
trait PackageKit {
    fn create_transaction(&self) -> zbus::Result<OwnedObjectPath>;
    #[zbus(property)]
    fn roles(&self) -> zbus::Result<u64>;
}

#[zbus::proxy(
    interface = "org.freedesktop.PackageKit.Transaction",
    default_service = "org.freedesktop.PackageKit",
    gen_async = false
)]
trait Transaction {
    fn set_hints(&self, hints: &[&str]) -> zbus::Result<()>;
    fn install_files(&self, transaction_flags: u64, full_paths: &[&str]) -> zbus::Result<()>;
}

/// Installs the verified package through PackageKit, printing progress on
/// `out`.
pub fn install(
    dirs: &Dirs,
    install: &Install,
    running: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Event {
    let mut printer = Printer { out, last: None };
    install_with(dirs, install, running, &mut printer, err)
}

/// Prints progress lines, each value once.
struct Printer<'a> {
    out: &'a mut dyn Write,
    /// The percent printed last; `Some(None)` is the unknown percent.
    last: Option<Option<u8>>,
}

impl Printer<'_> {
    /// Prints a changed `Percentage`, once per value.
    fn percentage(&mut self, value: u32) {
        let percent = match value {
            0..=100 => Some(value as u8),
            PERCENT_UNKNOWN => None,
            _ => return,
        };
        if self.last != Some(percent) {
            self.last = Some(percent);
            emit(self.out, &Event::Progress { percent });
        }
    }
}

fn install_with(
    dirs: &Dirs,
    install: &Install,
    running: &str,
    printer: &mut Printer<'_>,
    err: &mut dyn Write,
) -> Event {
    if !matches!(install.method, Method::Deb | Method::Rpm) {
        return Event::Failed {
            reason: Failure::NotPackageInstall,
        };
    }
    let Some(package) = staged(dirs, running) else {
        return Event::Failed {
            reason: Failure::NotStaged,
        };
    };
    match sha256_file(&package.path) {
        Ok(digest) if digest == package.sha256 => {}
        Ok(_) => {
            let _ = std::fs::remove_file(&package.path);
            let _ = local::clear_package(dirs);
            return Event::Failed {
                reason: Failure::DigestMismatch,
            };
        }
        Err(_) => {
            let _ = local::clear_package(dirs);
            return Event::Failed {
                reason: Failure::NotStaged,
            };
        }
    }
    let manual = || Event::Manual {
        command: manual_command(install.method, &package.path),
    };
    if staging() == Staging::None {
        local::log(
            dirs,
            err,
            "no directory packagekitd can read: install by hand",
        );
        return manual();
    }
    let connection = match Connection::system() {
        Ok(connection) => connection,
        Err(error) => {
            local::log(dirs, err, &format!("no system bus: {error}"));
            return manual();
        }
    };
    let transaction = match open_transaction(&connection) {
        Ok(Some(transaction)) => transaction,
        Ok(None) => {
            local::log(dirs, err, "PackageKit cannot install a local file here");
            return manual();
        }
        Err(error) => {
            local::log(dirs, err, &format!("PackageKit unavailable: {error}"));
            return manual();
        }
    };
    let ended = run_transaction(&connection, transaction, &package.path, printer);
    match ended {
        Ok(Ended::Installed) => {
            let _ = std::fs::remove_file(&package.path);
            if let Some(dir) = package.path.parent() {
                let _ = std::fs::remove_dir(dir);
            }
            let _ = local::clear_package(dirs);
            Event::Installed {
                version: package.version,
            }
        }
        Ok(Ended::Cancelled) => Event::Cancelled,
        Ok(Ended::Failed { code, details }) => Event::InstallFailed {
            reason: Failure::Packagekit,
            code,
            details,
        },
        Err(error) => Event::InstallFailed {
            reason: Failure::Packagekit,
            code: None,
            details: error.to_string(),
        },
    }
}

/// The package `download --package` recorded, when it is above `running`.
fn staged(dirs: &Dirs, running: &str) -> Option<StagedPackage> {
    let package = local::staged_package(dirs)?;
    let version = semver::Version::parse(&package.version).ok()?;
    let running = semver::Version::parse(running).ok()?;
    version.cmp_precedence(&running).is_gt().then_some(package)
}

/// A transaction packagekitd created for this connection, and every
/// message that reaches the connection from then on.
struct Opened {
    /// The unique name packagekitd holds: only its signals are believed.
    owner: OwnedUniqueName,
    path: OwnedObjectPath,
    messages: MessageIterator,
}

/// A new transaction, or `None` when this PackageKit cannot install a local
/// file. Reading `Roles` on the 1.x interface answers two questions at once:
/// a daemon that only speaks `org.freedesktop.packagekit1` has no such
/// property there, and a backend without install-files lacks the bit. It is
/// also the call that starts packagekitd, which the bus activates on demand.
fn open_transaction(connection: &Connection) -> zbus::Result<Option<Opened>> {
    let packagekit = PackageKitProxy::builder(connection)
        .cache_properties(CacheProperties::No)
        .build()?;
    let roles = packagekit.roles()?;
    if roles >> ROLE_INSTALL_FILES & 1 == 0 {
        return Ok(None);
    }
    // Any peer on the system bus may emit a signal on any path, and the
    // default policy lets it: a `Finished` is believed only from the unique
    // name that owns `org.freedesktop.PackageKit`, and every call goes to
    // that name, so a packagekitd restarted in between is never mixed up
    // with the one that holds the transaction.
    let bus = DBusProxy::new(connection)?;
    let owner = bus.get_name_owner(BusName::try_from(SERVICE)?)?;
    // Before the rules, so no message they let through can be missed.
    let messages = MessageIterator::from(connection);
    bus.add_match_rule(
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS_DRIVER)?
            .interface(BUS_DRIVER)?
            .member("NameOwnerChanged")?
            .arg(0, SERVICE)?
            .build(),
    )?;
    let path = PackageKitProxy::builder(connection)
        .destination(owner.clone())?
        .cache_properties(CacheProperties::No)
        .build()?
        .create_transaction()?;
    // The object path is unique to this transaction.
    bus.add_match_rule(
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(owner.clone())?
            .path(path.clone())?
            .build(),
    )?;
    Ok(Some(Opened {
        owner,
        path,
        messages,
    }))
}

/// How a transaction ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ended {
    Installed,
    Cancelled,
    Failed { code: Option<u32>, details: String },
}

/// Configures and runs the transaction, and follows it to `Finished`, or
/// to packagekitd leaving the bus, which would otherwise be waited on
/// forever with the run lock held.
fn run_transaction(
    connection: &Connection,
    opened: Opened,
    package: &Path,
    printer: &mut Printer<'_>,
) -> zbus::Result<Ended> {
    let Opened {
        owner,
        path,
        messages,
    } = opened;
    let transaction = TransactionProxy::builder(connection)
        .destination(owner.clone())?
        .path(path.clone())?
        .build()?;
    // Without this hint packagekitd refuses rather than asks: the hint is
    // what lets polkit show the operator a password prompt.
    transaction.set_hints(&["interactive=true"])?;
    let file = package.to_string_lossy();
    // Flags 0: not ONLY_TRUSTED, since a local file carries no repository
    // signature, and not SIMULATE.
    transaction.install_files(0, &[file.as_ref()])?;

    let mut error: Option<(u32, String)> = None;
    for message in messages {
        let message = message?;
        let header = message.header();
        if header.message_type() != Type::Signal {
            continue;
        }
        let sender = header.sender().map(|name| name.as_str().to_owned());
        let member = header.member().map(|member| member.as_str().to_owned());
        let interface = header.interface().map(|name| name.as_str().to_owned());
        if sender.as_deref() == Some(BUS_DRIVER)
            && interface.as_deref() == Some(BUS_DRIVER)
            && member.as_deref() == Some("NameOwnerChanged")
        {
            let (name, _old, new): (String, String, String) = message.body().deserialize()?;
            if name == SERVICE && new != owner.as_str() {
                return Err(zbus::Error::Failure(
                    "PackageKit left the system bus before the transaction finished".into(),
                ));
            }
            continue;
        }
        if sender.as_deref() != Some(owner.as_str())
            || header.path().map(|object| object.as_str()) != Some(path.as_str())
        {
            continue;
        }
        match (interface.as_deref(), member.as_deref()) {
            (Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged")) => {
                let (name, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
                    message.body().deserialize()?;
                if name == TRANSACTION
                    && let Some(value) = changed.get("Percentage")
                    && let Ok(percent) = u32::try_from(value)
                {
                    printer.percentage(percent);
                }
            }
            (Some(TRANSACTION), Some("ErrorCode")) => {
                error = Some(message.body().deserialize()?);
            }
            (Some(TRANSACTION), Some("Finished")) => {
                let (exit, _runtime): (u32, u32) = message.body().deserialize()?;
                return Ok(finished(exit, error));
            }
            _ => {}
        }
    }
    Err(zbus::Error::Failure(
        "the system bus closed before PackageKit finished".into(),
    ))
}

/// What `Finished` means, given the last `ErrorCode` before it.
fn finished(exit: u32, error: Option<(u32, String)>) -> Ended {
    match error {
        None if exit == EXIT_SUCCESS => Ended::Installed,
        Some((ERROR_NOT_AUTHORIZED | ERROR_TRANSACTION_CANCELLED, _)) => Ended::Cancelled,
        None if exit == EXIT_CANCELLED => Ended::Cancelled,
        Some((code, details)) => Ended::Failed {
            code: Some(code),
            details,
        },
        None => Ended::Failed {
            code: None,
            details: format!("PackageKit finished with exit {exit}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiled_staging_directory_is_the_one_the_probe_recorded() {
        let record: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../docs/packagekit-install-files-probe.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(record["staging_dir"], STAGING.as_str());
        for staging in [Staging::Cache, Staging::Runtime, Staging::None] {
            assert_eq!(Staging::parse(staging.as_str()), Some(staging));
        }
    }

    #[test]
    fn finished_reads_the_error_that_came_before_it() {
        assert_eq!(finished(1, None), Ended::Installed);
        assert_eq!(
            finished(2, Some((48, "Failed to obtain authentication.".into()))),
            Ended::Cancelled
        );
        assert_eq!(finished(3, None), Ended::Cancelled);
        assert_eq!(
            finished(2, Some((9, "already installed".into()))),
            Ended::Failed {
                code: Some(9),
                details: "already installed".into()
            }
        );
        assert!(matches!(
            finished(2, None),
            Ended::Failed { code: None, .. }
        ));
    }

    #[test]
    fn percentages_print_once_and_unknown_is_null() {
        let mut out = Vec::new();
        {
            let mut printer = Printer {
                out: &mut out,
                last: None,
            };
            for value in [0, 0, 40, 101, 101, 100, 250] {
                printer.percentage(value);
            }
        }
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"schema\":1,\"event\":\"progress\",\"percent\":0}\n\
             {\"schema\":1,\"event\":\"progress\",\"percent\":40}\n\
             {\"schema\":1,\"event\":\"progress\",\"percent\":null}\n\
             {\"schema\":1,\"event\":\"progress\",\"percent\":100}\n"
        );
    }

    #[test]
    fn the_manual_command_names_the_package_manager_and_quotes_the_path() {
        assert_eq!(
            manual_command(
                Method::Rpm,
                Path::new("/home/a/.cache/kori/updates/1.2.3/kori-1.2.3-1.x86_64.rpm")
            ),
            "sudo dnf install /home/a/.cache/kori/updates/1.2.3/kori-1.2.3-1.x86_64.rpm"
        );
        assert_eq!(
            manual_command(Method::Deb, Path::new("/home/a b/it's.deb")),
            "sudo apt install '/home/a b/it'\\''s.deb'"
        );
    }
}
