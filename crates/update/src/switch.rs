// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Switches a tarball install to a staged version in one atomic step.
//!
//! The switch is a single `rename(2)` of `current.new` over `current`, so a
//! reader of any stable path sees the old version or the new one and never a
//! mix. Everything else `apply` does is ordered around that one rename so a
//! kill between any two operations leaves a working install:
//!
//! 1. a flat (legacy) install is first copied into its own version directory
//!    by hard links and relinked one path at a time, each by a rename;
//! 2. every stable link is checked and repaired, again one rename each;
//! 3. `current` is switched;
//! 4. the user unit is rewritten when the new template differs, the switch is
//!    recorded, and versions older than the previous one are removed.
//!
//! Each operation ends with `hooks::step`, which is where a debug build can be
//! made to abort, and where the kill test cuts it.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use semver::Version;

use crate::event::{Event, Failure, Method};
use crate::hooks::step;
use crate::install::{
    BINARIES, Install, SHARED, exec_start_line, lib_dir, stable_paths, through_current,
};
use crate::local::{self, Applied, Dirs};

/// The device rule's path inside a version directory, and where an
/// administrator installs it.
const RULES: &str = "lib/udev/rules.d/70-kori.rules";
const INSTALLED_RULES: &str = "etc/udev/rules.d/70-kori.rules";
const UNIT_TEMPLATE: &str = "lib/systemd/user/korid.service";

/// Everything `apply` reads.
pub struct Apply<'a> {
    pub dirs: &'a Dirs,
    pub install: &'a Install,
    pub system_root: &'a Path,
    /// The version of the `kori-update` running, which is the version of a
    /// flat install's files.
    pub running: &'a str,
    pub version: &'a Version,
}

pub fn apply(job: &Apply<'_>) -> Event {
    run(job).unwrap_or_else(|reason| Event::Failed { reason })
}

fn run(job: &Apply<'_>) -> Result<Event, Failure> {
    let root = job
        .install
        .lib()
        .and(job.install.root.as_deref())
        .ok_or(Failure::NotSelfUpdatable)?;
    let lib = lib_dir(root);
    let to = job.version.to_string();
    let target = lib.join(&to);
    if !target.join("bin/kori-update").is_file() {
        return Err(Failure::NotStaged);
    }

    if job.install.method == Method::TarballLegacy {
        migrate(root, &lib, job.running)?;
    }
    ensure_links(root)?;

    let live = std::fs::read_link(lib.join("current"))
        .ok()
        .and_then(|link| link.to_str().map(str::to_owned))
        .ok_or(Failure::Io)?;
    let from = if live == to {
        // Already switched, by a run cut short or by an earlier apply: the
        // version it came from is the one recorded, not the live one.
        local::recorded_from(job.dirs, &to).unwrap_or(live)
    } else {
        local::record_switch_intent(job.dirs, &live, &to)?;
        step();
        relink(&lib.join("current"), Path::new(&to))?;
        live
    };

    let unit_changed =
        rewrite_unit(job.dirs, root, &target, &to)? || local::recorded_unit_change(job.dirs, &to);
    local::record_apply(
        job.dirs,
        &Applied {
            from: from.clone(),
            to: to.clone(),
            at: local::now(),
            unit_changed,
        },
    )?;
    step();
    let root_command = rules_command(job.system_root, &target);
    // With no switch recorded to the live version, `from` is that version
    // too, and nothing tells the previous one from older ones: keep them all.
    if from != to {
        prune(&lib, &from, &to);
    }
    // A version a rollback left behind goes with the next update that works.
    if let Some(failed) = local::failed_version(job.dirs)
        && failed != from
        && failed != to
    {
        let _ = std::fs::remove_dir_all(lib.join(&failed));
        step();
        local::clear_failed_version(job.dirs)?;
    }

    Ok(Event::Applied {
        from,
        to,
        unit_changed,
        root_command,
    })
}

/// Moves a flat install into the versioned layout at `running`, the version
/// of the flat files, and links every stable path through `current`, which
/// then names that same version: `kori --version` does not change. `download`
/// runs it first on a legacy install, so the orchestrator it stages finds
/// `current` and detects a tarball install.
pub fn adopt(root: &Path, running: &str) -> Result<(), Failure> {
    migrate(root, &lib_dir(root), running)?;
    ensure_links(root)
}

/// Points `current` back at `version`, an installed directory, and restores
/// that version's unit. What a rollback does to the files; restarting the
/// daemon is the caller's.
pub fn switch_back(dirs: &Dirs, root: &Path, version: &str) -> Result<(), Failure> {
    let lib = lib_dir(root);
    let target = lib.join(version);
    if !target.join("bin/korid").exists() {
        return Err(Failure::NoPreviousVersion);
    }
    relink(&lib.join("current"), Path::new(version))?;
    rewrite_unit(dirs, root, &target, version)?;
    Ok(())
}

/// The newest installed version below the live one, which `rollback` goes
/// back to.
pub fn previous_version(root: &Path) -> Option<String> {
    let lib = lib_dir(root);
    let live = Version::parse(std::fs::read_link(lib.join("current")).ok()?.to_str()?).ok()?;
    std::fs::read_dir(&lib)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.path().join("bin/korid").exists())
        .filter_map(|entry| Version::parse(entry.file_name().to_str()?).ok())
        .filter(|version| version.cmp_precedence(&live).is_lt())
        .max_by(|a, b| a.cmp_precedence(b))
        .map(|version| version.to_string())
}

/// The version `current` names.
pub fn live_version(root: &Path) -> Option<String> {
    std::fs::read_link(lib_dir(root).join("current"))
        .ok()?
        .to_str()
        .map(str::to_owned)
}

/// Replaces `path` with a symlink to `target` through a rename in the same
/// directory, so `path` is never missing.
fn relink(path: &Path, target: &Path) -> Result<(), Failure> {
    let mut name = path.file_name().ok_or(Failure::Io)?.to_os_string();
    // `current.new` for the switch, which `sweep` also knows.
    name.push(if path.ends_with("current") {
        ".new"
    } else {
        ".kori-new"
    });
    let temporary = path.with_file_name(name);
    let _ = std::fs::remove_file(&temporary);
    symlink(target, &temporary).map_err(|_| Failure::Io)?;
    step();
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(io_failure(&error));
    }
    step();
    Ok(())
}

fn io_failure(error: &std::io::Error) -> Failure {
    if error.kind() == std::io::ErrorKind::StorageFull {
        Failure::NoSpace
    } else {
        Failure::Io
    }
}

/// Makes every stable path a link through `current`, touching only those that
/// are not one yet. The updater goes first (`BINARIES`): once it is a link, a
/// run killed further on is detected as a tarball install and finishes here.
fn ensure_links(root: &Path) -> Result<(), Failure> {
    for path in stable_paths() {
        let link = root.join(&path);
        let wanted = through_current(&path);
        if std::fs::read_link(&link).is_ok_and(|current| current == wanted) {
            continue;
        }
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io_failure(&e))?;
        }
        relink(&link, &wanted)?;
    }
    Ok(())
}

/// Moves a flat install into `<lib>/<running>/` and points `current` at it,
/// before any stable path changes: the files are hard-linked (copied across
/// filesystems) into a staging directory renamed into place, so the flat
/// files stay valid until each is replaced by its link.
fn migrate(root: &Path, lib: &Path, running: &str) -> Result<(), Failure> {
    let version_dir = lib.join(running);
    if !version_dir.is_dir() {
        let staging = lib.join(format!("{running}.staging"));
        let _ = std::fs::remove_dir_all(&staging);
        let flat = BINARIES
            .iter()
            .map(|binary| format!("bin/{binary}"))
            .chain(SHARED.iter().map(|path| (*path).to_owned()));
        for path in flat {
            let source = root.join(&path);
            let is_file = std::fs::symlink_metadata(&source).is_ok_and(|m| m.file_type().is_file());
            if !is_file {
                continue;
            }
            let destination = staging.join(&path);
            if let Some(parent) = destination.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io_failure(&e))?;
            }
            if std::fs::hard_link(&source, &destination).is_err() {
                std::fs::copy(&source, &destination).map_err(|e| io_failure(&e))?;
            }
            step();
        }
        std::fs::rename(&staging, &version_dir).map_err(|e| io_failure(&e))?;
        step();
    }
    let current = lib.join("current");
    if std::fs::symlink_metadata(&current).is_err() {
        relink(&current, Path::new(running))?;
    }
    Ok(())
}

/// Writes the new version's unit, with `ExecStart` set to the stable `korid`,
/// when it differs from the installed one, recording the change first.
/// Returns whether it wrote.
fn rewrite_unit(dirs: &Dirs, root: &Path, target: &Path, to: &str) -> Result<bool, Failure> {
    let Ok(template) = std::fs::read_to_string(target.join(UNIT_TEMPLATE)) else {
        return Ok(false);
    };
    let line = exec_start_line(&root.join("bin/korid"));
    let mut unit: String = template
        .lines()
        .map(|text| {
            if text.starts_with("ExecStart=") {
                line.as_str()
            } else {
                text
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if template.ends_with('\n') {
        unit.push('\n');
    }
    let path = dirs.unit_file();
    if std::fs::read_to_string(&path).is_ok_and(|installed| installed == unit) {
        return Ok(false);
    }
    local::record_unit_change(dirs, to)?;
    step();
    local::write_atomically(&path, unit.as_bytes())?;
    step();
    Ok(true)
}

/// The commands `install.sh` prints for the device rule, when the new
/// version's rule is not the one installed. Kori never writes under `/etc`.
fn rules_command(system_root: &Path, target: &Path) -> Option<String> {
    let rules = target.join(RULES);
    let new = std::fs::read(&rules).ok()?;
    let installed = std::fs::read(system_root.join(INSTALLED_RULES)).ok();
    if installed.as_deref() == Some(new.as_slice()) {
        return None;
    }
    Some(root_command(&rules))
}

/// The udev block of `install.sh`, line for line; `tests/install_script.rs`
/// holds the two together.
pub fn root_command(rules: &Path) -> String {
    format!(
        "sudo groupadd --force --system kori\n\
         sudo usermod --append --groups kori \"$USER\"\n\
         sudo install -m 0644 '{}' /etc/udev/rules.d/\n\
         sudo udevadm control --reload\n\
         sudo udevadm trigger --action=change --subsystem-match=hwmon",
        rules.display()
    )
}

/// Removes every version directory older than `from`, keeping `from` and `to`.
fn prune(lib: &Path, from: &str, to: &str) {
    let Ok(previous) = Version::parse(from) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(lib) else {
        return;
    };
    let stale: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = Version::parse(&name).ok()?;
            (name != to && name != from && version.cmp_precedence(&previous).is_lt())
                .then(|| entry.path())
        })
        .collect();
    for dir in stale {
        let _ = std::fs::remove_dir_all(dir);
        step();
    }
}
