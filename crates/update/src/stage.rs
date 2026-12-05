// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Downloads a verified release tarball and unpacks it beside the live
//! version, changing nothing live.
//!
//! The tarball streams to `$XDG_CACHE_HOME/kori/updates/<version>/<file>.partial`
//! while its SHA-256 is computed. Only a file whose digest is the one the
//! signed manifest states is unpacked, into `<root>/lib/kori/<version>.staging`,
//! and that directory is renamed to `<root>/lib/kori/<version>` once complete.
//! A run killed at any point leaves a `.partial` or a `.staging`, which the
//! next run sweeps before it acts (`sweep`).

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};

use ring::digest::{Context as Digest, SHA256};

use crate::event::{Event, Failure};
use crate::feed::Sink;
use crate::hooks::Quota;
use crate::install::lib_dir;
use crate::local::Dirs;
use crate::manifest::Release;

/// The cap on a downloaded artifact: about six times the largest 0.1.1
/// artifact (10.9 MB).
pub const MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;

/// The cap on what one archive unpacks to, so a compressed bomb that a
/// signed release would never be cannot fill the disk either.
pub const MAX_UNPACKED_BYTES: u64 = 512 * 1024 * 1024;

pub const PARTIAL: &str = ".partial";
const STAGING: &str = ".staging";

/// The tarball of `version`, as the release names it.
pub fn tarball_name(version: &str) -> String {
    format!("kori-{version}-x86_64-linux.tar.gz")
}

/// The directory the tarball holds everything under.
fn top_dir(version: &str) -> String {
    format!("kori-{version}-x86_64-linux")
}

/// Turns received bytes into whole percents, reporting each time the share
/// passes one.
#[derive(Debug)]
pub struct Progress {
    received: u64,
    reported: u8,
}

impl Progress {
    pub fn new() -> Self {
        Self {
            received: 0,
            reported: 0,
        }
    }

    /// Accounts for `bytes` more of `total`, and returns the new percent when
    /// it passed a whole one. Without a total there is no share to report.
    pub fn advance(&mut self, bytes: usize, total: Option<u64>) -> Option<u8> {
        self.received += bytes as u64;
        let total = total.filter(|total| *total > 0)?;
        let percent = (self.received.min(total) * 100 / total) as u8;
        (percent > self.reported).then(|| {
            self.reported = percent;
            percent
        })
    }
}

/// Removes what a killed run left: `.partial` downloads and, for an install
/// `kori-update` updates itself, `.staging` directories and the temporary
/// links `apply` renames into place. Called with the run lock held, so none of
/// it belongs to a run still going.
pub fn sweep(dirs: &Dirs, lib: Option<&Path>) {
    let mut downloads = vec![dirs.cache.join("updates")];
    downloads.push(crate::package::package_dir(dirs));
    for updates in downloads {
        for version in entries(&updates) {
            for file in entries(&version) {
                if ends_with(&file, PARTIAL) {
                    let _ = std::fs::remove_file(&file);
                }
            }
        }
    }
    let Some(lib) = lib else { return };
    for entry in entries(lib) {
        if ends_with(&entry, STAGING) {
            let _ = std::fs::remove_dir_all(&entry);
        }
    }
    let _ = std::fs::remove_file(lib.join("current.new"));
    if let Some(root) = lib.parent().and_then(Path::parent) {
        for path in crate::install::stable_paths() {
            let _ = std::fs::remove_file(root.join(format!("{path}.kori-new")));
        }
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default()
}

fn ends_with(path: &Path, suffix: &str) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(suffix))
}

/// Why one file could not be written.
pub fn write_failure(error: &std::io::Error) -> Failure {
    if error.kind() == std::io::ErrorKind::StorageFull {
        Failure::NoSpace
    } else {
        Failure::Io
    }
}

/// Streams the named asset into the sink, as `feed::Client::download`.
pub type Fetch<'a> = dyn FnMut(&str, &mut Sink<'_>) -> Result<(), Failure> + 'a;

/// Where the download goes and how it is fetched.
pub struct Download<'a> {
    pub dirs: &'a Dirs,
    pub root: &'a Path,
    pub release: &'a Release,
    /// Streams the named asset into the sink, as `feed::Client::download`.
    pub fetch: &'a mut Fetch<'a>,
}

/// Downloads, verifies and stages `release`'s tarball, printing progress on
/// `out`. Returns `downloaded`, or the failure after removing what it wrote.
pub fn download(job: Download<'_>, out: &mut dyn Write) -> Event {
    let version = job.release.version.to_string();
    let name = tarball_name(&version);
    let Some(entry) = job.release.entries.iter().find(|entry| entry.name == name) else {
        return Event::Failed {
            reason: Failure::NoArtifact,
        };
    };
    let cache = job.dirs.downloads(&version);
    let partial = cache.join(format!("{name}{PARTIAL}"));
    let mut quota = Quota::from_env();

    let digest = match receive(&cache, &partial, &mut quota, job.fetch, &name, out) {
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

    let lib = lib_dir(job.root);
    let staging = lib.join(format!("{version}{STAGING}"));
    let staged = unpack(&partial, &staging, &top_dir(&version), &mut quota)
        .and_then(|()| place(&lib, &staging, &version));
    let _ = std::fs::remove_dir_all(&cache);
    if let Err(reason) = staged {
        let _ = std::fs::remove_dir_all(&staging);
        return Event::Failed { reason };
    }
    Event::Downloaded {
        orchestrator: lib
            .join(&version)
            .join("bin/kori-update")
            .to_string_lossy()
            .into_owned(),
        version,
        package: None,
    }
}

/// Streams the asset `name` to `partial` and returns its SHA-256 in
/// lowercase hex.
pub fn receive(
    cache: &Path,
    partial: &Path,
    quota: &mut Quota,
    fetch: &mut Fetch<'_>,
    name: &str,
    out: &mut dyn Write,
) -> Result<String, Failure> {
    std::fs::create_dir_all(cache).map_err(|e| write_failure(&e))?;
    let mut file = File::create(partial).map_err(|e| write_failure(&e))?;
    let mut digest = Digest::new(&SHA256);
    let mut progress = Progress::new();
    fetch(name, &mut |chunk, total| {
        quota.charge(chunk.len())?;
        file.write_all(chunk)?;
        digest.update(chunk);
        if let Some(percent) = progress.advance(chunk.len(), total) {
            crate::event::emit(
                out,
                &Event::Progress {
                    percent: Some(percent),
                },
            );
        }
        Ok(())
    })?;
    file.sync_all().map_err(|e| write_failure(&e))?;
    Ok(hex(digest.finish().as_ref()))
}

/// Unpacks `archive` into `staging`, refusing anything but plain files and
/// directories under `top`.
fn unpack(archive: &Path, staging: &Path, top: &str, quota: &mut Quota) -> Result<(), Failure> {
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).map_err(|e| write_failure(&e))?;
    let file = File::open(archive).map_err(|_| Failure::Io)?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(BufReader::new(file)));
    let mut unpacked: u64 = 0;
    for entry in archive.entries().map_err(|_| Failure::UnsafeArchive)? {
        let mut entry = entry.map_err(|_| Failure::UnsafeArchive)?;
        let path = entry
            .path()
            .map_err(|_| Failure::UnsafeArchive)?
            .into_owned();
        let Some(relative) = inside(&path, top) else {
            return Err(Failure::UnsafeArchive);
        };
        let target = staging.join(&relative);
        match entry.header().entry_type() {
            tar::EntryType::Directory => {
                std::fs::create_dir_all(&target).map_err(|e| write_failure(&e))?;
            }
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                if relative.as_os_str().is_empty() {
                    return Err(Failure::UnsafeArchive);
                }
                let executable =
                    entry.header().mode().map_err(|_| Failure::UnsafeArchive)? & 0o111 != 0;
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| write_failure(&e))?;
                }
                unpacked = copy_file(&mut entry, &target, executable, quota, unpacked)?;
            }
            // Links, devices, fifos: nothing a release ships, and each is a
            // way out of the staging directory or into a device.
            _ => return Err(Failure::UnsafeArchive),
        }
    }
    Ok(())
}

/// `path` with the archive's top directory removed, when every component is a
/// plain name and the first one is `top`.
fn inside(path: &Path, top: &str) -> Option<PathBuf> {
    let mut components = path.components().filter(|c| *c != Component::CurDir);
    match components.next()? {
        Component::Normal(first) if first == top => {}
        _ => return None,
    }
    let mut relative = PathBuf::new();
    for component in components {
        match component {
            Component::Normal(name) => relative.push(name),
            _ => return None,
        }
    }
    Some(relative)
}

/// Writes one entry to a new file, never over an existing one, and returns
/// the running total of unpacked bytes.
fn copy_file(
    entry: &mut dyn Read,
    target: &Path,
    executable: bool,
    quota: &mut Quota,
    mut unpacked: u64,
) -> Result<u64, Failure> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(if executable { 0o755 } else { 0o644 })
        .open(target)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                Failure::UnsafeArchive
            } else {
                write_failure(&error)
            }
        })?;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = match entry.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Failure::UnsafeArchive),
        };
        unpacked += read as u64;
        if unpacked > MAX_UNPACKED_BYTES {
            return Err(Failure::TooLarge);
        }
        quota.charge(read).map_err(|e| write_failure(&e))?;
        file.write_all(&buffer[..read])
            .map_err(|e| write_failure(&e))?;
    }
    file.sync_all().map_err(|e| write_failure(&e))?;
    Ok(unpacked)
}

/// Renames a complete staging directory to `<lib>/<version>`. A directory of
/// that version from an earlier download is replaced, unless `current` names
/// it: the live version is never removed.
fn place(lib: &Path, staging: &Path, version: &str) -> Result<(), Failure> {
    if !staging.join("bin/kori-update").is_file() {
        return Err(Failure::NoArtifact);
    }
    let target = lib.join(version);
    if target.exists() {
        let live = std::fs::read_link(lib.join("current"))
            .is_ok_and(|current| current == Path::new(version));
        if live {
            let _ = std::fs::remove_dir_all(staging);
            return Ok(());
        }
        std::fs::remove_dir_all(&target).map_err(|_| Failure::Io)?;
    }
    std::fs::rename(staging, &target).map_err(|e| write_failure(&e))
}

/// The lowercase hexadecimal SHA-256 of `bytes`, as a manifest states it.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&SHA256, bytes).as_ref())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_reports_each_whole_percent_once() {
        let mut progress = Progress::new();
        assert_eq!(progress.advance(5, Some(1000)), None);
        assert_eq!(progress.advance(5, Some(1000)), Some(1));
        assert_eq!(progress.advance(1, Some(1000)), None);
        assert_eq!(progress.advance(39, Some(1000)), Some(5));
        assert_eq!(progress.advance(950, Some(1000)), Some(100));
        assert_eq!(progress.advance(10, Some(1000)), None);
        assert_eq!(Progress::new().advance(10, None), None);
    }

    #[test]
    fn only_plain_names_under_the_top_directory_are_inside() {
        let top = "kori-1.2.3-x86_64-linux";
        let inside = |path: &str| inside(Path::new(path), top);
        assert_eq!(
            inside("kori-1.2.3-x86_64-linux/bin/kori"),
            Some("bin/kori".into())
        );
        assert_eq!(
            inside("./kori-1.2.3-x86_64-linux/VERSION"),
            Some("VERSION".into())
        );
        assert_eq!(inside("kori-1.2.3-x86_64-linux/"), Some(PathBuf::new()));
        assert_eq!(inside("/kori-1.2.3-x86_64-linux/bin/kori"), None);
        assert_eq!(inside("kori-1.2.3-x86_64-linux/../evil"), None);
        assert_eq!(inside("kori-1.2.3-x86_64-linux/bin/../../evil"), None);
        assert_eq!(inside("other/bin/kori"), None);
    }
}
