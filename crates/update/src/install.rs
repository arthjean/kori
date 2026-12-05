// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! How this copy of Kori was installed, and the versioned layout a tarball
//! install keeps.
//!
//! `packaging/install.sh` writes the layout and `apply` keeps it:
//!
//! ```text
//! <root>/lib/kori/<version>/    one release's tarball tree
//! <root>/lib/kori/current       relative symlink to <version>
//! <root>/bin/<binary>           -> ../lib/kori/current/bin/<binary>
//! <root>/share/<path>           -> ../../…/lib/kori/current/share/<path>
//! ```
//!
//! Every stable path reaches its file through `current`, so one `rename(2)` of
//! that link switches every file of the install at once.
//!
//! Detection starts from this executable's canonical path, which is the truth
//! about *this* copy: a build in `target/release` on a machine that also has
//! the `.deb` installed is a source build, not the package.

use std::path::{Component, Path, PathBuf};

use crate::event::{Method, Route, Status};

/// The programs every version ships, the updater first: `apply` relinks it
/// first so that a run killed mid-migration is found as a tarball install by
/// the next one (see `ensure_links`).
pub const BINARIES: [&str; 4] = ["kori-update", "kori", "korid", "korictl"];

/// The shared files every version ships, relative to the prefix.
pub const SHARED: [&str; 3] = [
    "share/applications/kori.desktop",
    "share/icons/hicolor/scalable/apps/kori.svg",
    "share/metainfo/io.github.arthjean.kori.metainfo.xml",
];

/// The file the `.deb`, `.rpm` and AUR packages write their method into.
pub const MARKER: &str = "usr/lib/kori/install-method";

/// What detection found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub method: Method,
    pub route: Route,
    /// The prefix of a tarball install, `~/.local` by default.
    pub root: Option<PathBuf>,
    pub kori: PathBuf,
    pub korid: PathBuf,
    pub kori_update: PathBuf,
}

impl Install {
    fn at(method: Method, route: Route, root: Option<PathBuf>, bin: &Path) -> Self {
        Self {
            method,
            route,
            root,
            kori: bin.join("kori"),
            korid: bin.join("korid"),
            kori_update: bin.join("kori-update"),
        }
    }

    /// The directory holding one directory per version, for an install
    /// `kori-update` updates itself.
    pub fn lib(&self) -> Option<PathBuf> {
        match self.route {
            Route::SelfUpdate => self.root.as_ref().map(|root| lib_dir(root)),
            Route::Packagekit | Route::Notify => None,
        }
    }

    pub fn status(&self, version: &str) -> Status {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        Status {
            method: self.method,
            route: self.route,
            version: version.to_owned(),
            root: self.root.as_deref().map(text),
            kori: text(&self.kori),
            korid: text(&self.korid),
            kori_update: text(&self.kori_update),
            last_outcome: None,
        }
    }
}

/// `<root>/lib/kori`.
pub fn lib_dir(root: &Path) -> PathBuf {
    root.join("lib/kori")
}

/// Finds how the copy whose updater is `exe` was installed. `system_root` is
/// `/` outside tests, and `unit_file` the operator's `korid.service`.
pub fn detect(exe: &Path, system_root: &Path, unit_file: &Path) -> Install {
    let exe = std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let usr_bin = system_root.join("usr/bin");
    if exe == usr_bin.join("kori-update") {
        // A packaged copy, or one nobody can say how it got there.
        return match package_method(system_root) {
            Some(method) => {
                let route = match method {
                    Method::Deb | Method::Rpm => Route::Packagekit,
                    _ => Route::Notify,
                };
                Install::at(method, route, None, &usr_bin)
            }
            None => source(&exe),
        };
    }
    tarball(&exe)
        .or_else(|| legacy(&exe, unit_file))
        .unwrap_or_else(|| source(&exe))
}

fn package_method(system_root: &Path) -> Option<Method> {
    let marker = std::fs::read_to_string(system_root.join(MARKER)).ok()?;
    match marker.trim() {
        "deb" => Some(Method::Deb),
        "rpm" => Some(Method::Rpm),
        "aur" => Some(Method::Aur),
        _ => None,
    }
}

fn source(exe: &Path) -> Install {
    let bin = exe.parent().unwrap_or(Path::new("/"));
    Install::at(Method::Source, Route::Notify, None, bin)
}

fn named(path: &Path, name: &str) -> bool {
    path.file_name().is_some_and(|file| file == name)
}

/// `<root>/lib/kori/<semver>/bin/kori-update`, with a `current` link in a
/// directory this user can write.
fn tarball(exe: &Path) -> Option<Install> {
    if !named(exe, "kori-update") {
        return None;
    }
    let bin = exe.parent().filter(|bin| named(bin, "bin"))?;
    let version = bin.parent()?;
    semver::Version::parse(version.file_name()?.to_str()?).ok()?;
    let kori = version.parent().filter(|dir| named(dir, "kori"))?;
    let lib = kori.parent().filter(|dir| named(dir, "lib"))?;
    let root = lib.parent()?;
    let current = std::fs::symlink_metadata(kori.join("current")).ok()?;
    if !current.file_type().is_symlink() || !writable(kori) {
        return None;
    }
    Some(Install::at(
        Method::Tarball,
        Route::SelfUpdate,
        Some(root.to_path_buf()),
        &root.join("bin"),
    ))
}

/// A tarball installed before the versioned layout: `<P>/bin/kori-update` and
/// `<P>/bin/korid` regular files, and a user unit starting exactly
/// `<P>/bin/korid`.
fn legacy(exe: &Path, unit_file: &Path) -> Option<Install> {
    if !named(exe, "kori-update") {
        return None;
    }
    let bin = exe.parent().filter(|bin| named(bin, "bin"))?;
    let root = bin.parent()?;
    let korid = bin.join("korid");
    if !std::fs::symlink_metadata(&korid)
        .ok()?
        .file_type()
        .is_file()
    {
        return None;
    }
    let unit = std::fs::read_to_string(unit_file).ok()?;
    // The directory is compared resolved, not as text: `bin` comes from this
    // executable's canonical path, while the unit names the path the
    // installer was given, which may pass through a symlink (a home on
    // another disk). The file name is not resolved, or a versioned install's
    // `bin/korid` link would lead to the regular file it points at.
    let started = PathBuf::from(exec_start(&unit)?);
    if !named(&started, "korid")
        || std::fs::canonicalize(started.parent()?).ok()? != std::fs::canonicalize(bin).ok()?
    {
        return None;
    }
    Some(Install::at(
        Method::TarballLegacy,
        Route::SelfUpdate,
        Some(root.to_path_buf()),
        bin,
    ))
}

/// The command path of a unit's `ExecStart`, unquoted and with `%%` read as
/// `%`, the two forms `install.sh` has ever written.
pub fn exec_start(unit: &str) -> Option<String> {
    let value = unit
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))?
        .trim_end();
    let value = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(value);
    Some(value.replace("%%", "%"))
}

/// The `ExecStart` line `install.sh` writes for `korid` at `path`: quoted,
/// because systemd splits on spaces, with `%` doubled so it is no specifier.
pub fn exec_start_line(path: &Path) -> String {
    format!(
        "ExecStart=\"{}\"",
        path.to_string_lossy().replace('%', "%%")
    )
}

/// Whether this user may create and rename entries in `dir`, asked of the
/// kernel: a mode bit cannot answer for an ACL or a read-only mount.
fn writable(dir: &Path) -> bool {
    rustix::fs::access(dir, rustix::fs::Access::WRITE_OK).is_ok()
}

/// The relative target of the stable link for `path`, a path relative to the
/// prefix such as `bin/kori`: `../lib/kori/current/bin/kori`.
pub fn through_current(path: &str) -> PathBuf {
    let depth = Path::new(path)
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter(|c| matches!(c, Component::Normal(_)))
                .count()
        })
        .unwrap_or(0);
    let mut target = PathBuf::new();
    for _ in 0..depth {
        target.push("..");
    }
    target.join("lib/kori/current").join(path)
}

/// Every stable path of the layout, relative to the prefix.
pub fn stable_paths() -> impl Iterator<Item = String> {
    BINARIES
        .iter()
        .map(|binary| format!("bin/{binary}"))
        .chain(SHARED.iter().map(|path| (*path).to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_climb_out_of_their_own_directory() {
        assert_eq!(
            through_current("bin/kori"),
            Path::new("../lib/kori/current/bin/kori")
        );
        assert_eq!(
            through_current("share/applications/kori.desktop"),
            Path::new("../../lib/kori/current/share/applications/kori.desktop")
        );
    }

    #[test]
    fn exec_start_reads_both_spellings() {
        assert_eq!(
            exec_start("[Service]\nExecStart=/home/a/.local/bin/korid\n").as_deref(),
            Some("/home/a/.local/bin/korid")
        );
        assert_eq!(
            exec_start("ExecStart=\"/home/a b/100%%/bin/korid\"\n").as_deref(),
            Some("/home/a b/100%/bin/korid")
        );
        assert_eq!(
            exec_start_line(Path::new("/home/a b/100%/bin/korid")),
            "ExecStart=\"/home/a b/100%%/bin/korid\""
        );
        assert_eq!(exec_start("[Service]\n"), None);
    }
}
