// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What `kori-update` keeps on disk: the operator's setting, its own state and
//! the lock that keeps two runs from acting at once.
//!
//! - `$XDG_CONFIG_HOME/kori/update.toml` holds `auto_check`, the one choice
//!   the operator makes. Off unless the file says `true`.
//! - `$XDG_STATE_HOME/kori/update.json` holds what the updater observed. It is
//!   read as an open map and written back whole, so a field a newer
//!   `kori-update` added survives an older one recording its check.
//! - `$XDG_STATE_HOME/kori/update.lock` is held with `flock` for the life of
//!   any run that touches the network or the install.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::event::Failure;

/// How long a recorded check keeps `check --if-due` from making another.
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// The directories this run reads and writes.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub config: PathBuf,
    pub state: PathBuf,
    /// Where downloads stream to before they are verified.
    pub cache: PathBuf,
    /// The operator's systemd user units, `korid.service` among them.
    pub units: PathBuf,
}

impl Dirs {
    /// Resolves the XDG directories from the process environment. A relative
    /// `XDG_*` value is ignored, as the specification requires.
    pub fn from_env() -> Result<Self, Failure> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let base = |variable: &str, fallback: &str| -> Result<PathBuf, Failure> {
            match std::env::var_os(variable).map(PathBuf::from) {
                Some(path) if path.is_absolute() => Ok(path),
                _ => home
                    .as_ref()
                    .map(|home| home.join(fallback))
                    .ok_or(Failure::NoHome),
            }
        };
        let config = base("XDG_CONFIG_HOME", ".config")?;
        Ok(Self {
            units: config.join("systemd/user"),
            config: config.join("kori"),
            state: base("XDG_STATE_HOME", ".local/state")?.join("kori"),
            cache: base("XDG_CACHE_HOME", ".cache")?.join("kori"),
        })
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("update.toml")
    }

    pub fn state_file(&self) -> PathBuf {
        self.state.join("update.json")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.state.join("update.lock")
    }

    /// Where `download` streams the files of one version.
    pub fn downloads(&self, version: &str) -> PathBuf {
        self.cache.join("updates").join(version)
    }

    /// The installed user unit.
    pub fn unit_file(&self) -> PathBuf {
        self.units.join("korid.service")
    }
}

/// `auto_check` as the configuration file states it. A missing file, a file
/// that does not parse and a value that is not a boolean all read as `false`,
/// and the file is left exactly as it was.
pub fn auto_check(dirs: &Dirs) -> bool {
    std::fs::read_to_string(dirs.config_file())
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| table.get("auto_check").and_then(toml::Value::as_bool))
        .unwrap_or(false)
}

/// Writes `auto_check`, keeping every other key. A file that exists and does
/// not parse is refused rather than replaced: its bytes may be the operator's.
pub fn set_auto_check(dirs: &Dirs, value: bool) -> Result<(), Failure> {
    let path = dirs.config_file();
    let mut table = match std::fs::read_to_string(&path) {
        Ok(text) => text
            .parse::<toml::Table>()
            .map_err(|_| Failure::ConfigUnreadable)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => toml::Table::new(),
        Err(_) => return Err(Failure::ConfigUnreadable),
    };
    table.insert("auto_check".to_owned(), toml::Value::Boolean(value));
    let text = toml::to_string(&table).map_err(|_| Failure::Io)?;
    write_atomically(&path, text.as_bytes())
}

/// Seconds since the epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn read_state(dirs: &Dirs) -> serde_json::Map<String, serde_json::Value> {
    std::fs::read(dirs.state_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// When the last check that reached the network started.
pub fn last_check(dirs: &Dirs) -> Option<u64> {
    read_state(dirs)
        .get("last_check_at")
        .and_then(serde_json::Value::as_u64)
}

/// Records that a check reached the network at `at`.
pub fn record_check(dirs: &Dirs, at: u64) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    state.insert("last_check_at".to_owned(), at.into());
    write_state(dirs, &state)
}

/// What one `apply` switched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub from: String,
    pub to: String,
    pub at: u64,
    pub unit_changed: bool,
}

/// Records a switch about to happen, before `current` moves: a run killed
/// right after the rename still leaves the version it came from on disk,
/// which is what a rollback goes back to. `applied_at` is removed until the
/// switch completes.
pub fn record_switch_intent(dirs: &Dirs, from: &str, to: &str) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    state.remove("outcome");
    state.remove("applied_at");
    state.remove("unit_changed");
    state.insert("from".to_owned(), from.into());
    state.insert("to".to_owned(), to.into());
    write_state(dirs, &state)
}

/// The `from` recorded for the last switch to `to`, completed or not.
pub fn recorded_from(dirs: &Dirs, to: &str) -> Option<String> {
    let state = read_state(dirs);
    if state.get("to")?.as_str()? != to {
        return None;
    }
    state.get("from")?.as_str().map(str::to_owned)
}

/// Records that the switch to `to` rewrites the user unit, before the unit is
/// written: a run killed after the write leaves the unit equal to the new
/// template, so the retry could not tell it changed from the unit alone.
pub fn record_unit_change(dirs: &Dirs, to: &str) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    state.insert("to".to_owned(), to.into());
    state.insert("unit_changed".to_owned(), true.into());
    write_state(dirs, &state)
}

/// Whether a switch to `to`, completed or cut short, recorded a unit change.
pub fn recorded_unit_change(dirs: &Dirs, to: &str) -> bool {
    let state = read_state(dirs);
    state.get("to").and_then(|v| v.as_str()) == Some(to)
        && state.get("unit_changed").and_then(|v| v.as_bool()) == Some(true)
}

/// Records a completed switch. An `outcome` left by an earlier update is
/// dropped: it described a switch this one replaces.
pub fn record_apply(dirs: &Dirs, applied: &Applied) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    state.remove("outcome");
    state.insert("from".to_owned(), applied.from.clone().into());
    state.insert("to".to_owned(), applied.to.clone().into());
    state.insert("applied_at".to_owned(), applied.at.into());
    state.insert("unit_changed".to_owned(), applied.unit_changed.into());
    write_state(dirs, &state)
}

/// How a `restart` or a `rollback` ended, as `update.json` keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub outcome: &'static str,
    /// The version the restarted daemon had to report.
    pub expected: String,
    /// What it reported, when it answered.
    pub daemon_version: Option<String>,
    /// Why validation failed or the daemon was not restarted.
    pub reason: Option<&'static str>,
    /// The switch this restart validated, when it made one.
    pub switch: Option<(String, String)>,
    /// How long the window took to exit, in milliseconds.
    pub waited_ms: Option<u64>,
    /// The root commands for a changed device rule, which the reopened
    /// window shows: the `restarted` line carrying them may reach no reader.
    pub root_command: Option<String>,
}

/// Records how a restart ended. A rollback also names the version that failed,
/// which the next successful `apply` removes.
pub fn record_outcome(dirs: &Dirs, ended: &Ended) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    for key in ["daemon_version", "reason", "waited_ms", "root_command"] {
        state.remove(key);
    }
    state.insert("outcome".to_owned(), ended.outcome.into());
    state.insert("expected_version".to_owned(), ended.expected.clone().into());
    state.insert("outcome_at".to_owned(), now().into());
    if let Some(version) = &ended.daemon_version {
        state.insert("daemon_version".to_owned(), version.clone().into());
    }
    if let Some(reason) = ended.reason {
        state.insert("reason".to_owned(), reason.into());
    }
    if let Some(waited) = ended.waited_ms {
        state.insert("waited_ms".to_owned(), waited.into());
    }
    if let Some(command) = &ended.root_command {
        state.insert("root_command".to_owned(), command.clone().into());
    }
    if let Some((from, to)) = &ended.switch {
        state.insert("from".to_owned(), from.clone().into());
        state.insert("to".to_owned(), to.clone().into());
        if ended.outcome == "rolled_back" {
            state.insert("failed_version".to_owned(), to.clone().into());
        }
    }
    write_state(dirs, &state)
}

/// The outcome the last `restart` or `rollback` recorded, if any.
pub fn last_outcome(dirs: &Dirs) -> Option<crate::event::LastOutcome> {
    let state = read_state(dirs);
    let text = |key: &str| {
        state
            .get(key)
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    };
    Some(crate::event::LastOutcome {
        outcome: text("outcome")?,
        at: state
            .get("outcome_at")
            .and_then(serde_json::Value::as_u64)?,
        expected_version: text("expected_version"),
        daemon_version: text("daemon_version"),
        reason: text("reason"),
        from: text("from"),
        to: text("to"),
        root_command: text("root_command"),
    })
}

/// The version a rollback left behind, until an `apply` removes it.
pub fn failed_version(dirs: &Dirs) -> Option<String> {
    read_state(dirs)
        .get("failed_version")?
        .as_str()
        .map(str::to_owned)
}

/// Forgets the failed version once its directory is gone.
pub fn clear_failed_version(dirs: &Dirs) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    if state.remove("failed_version").is_some() {
        write_state(dirs, &state)?;
    }
    Ok(())
}

/// A package `download --package` verified, which `install` hands over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedPackage {
    pub version: String,
    pub path: PathBuf,
    /// The digest the signed manifest states, checked again before the
    /// install: the file sat in a directory the user can write.
    pub sha256: String,
}

/// Records the verified package, replacing any earlier one.
pub fn record_package(dirs: &Dirs, package: &StagedPackage) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    state.insert(
        "package".to_owned(),
        serde_json::json!({
            "version": package.version,
            "path": package.path.to_string_lossy(),
            "sha256": package.sha256,
        }),
    );
    write_state(dirs, &state)
}

/// The verified package waiting for `install`, if any.
pub fn staged_package(dirs: &Dirs) -> Option<StagedPackage> {
    let state = read_state(dirs);
    let package = state.get("package")?;
    let text = |key: &str| package.get(key)?.as_str().map(str::to_owned);
    Some(StagedPackage {
        version: text("version")?,
        path: PathBuf::from(text("path")?),
        sha256: text("sha256")?,
    })
}

/// Forgets the staged package once it is installed or gone.
pub fn clear_package(dirs: &Dirs) -> Result<(), Failure> {
    let mut state = read_state(dirs);
    if state.remove("package").is_some() {
        write_state(dirs, &state)?;
    }
    Ok(())
}

/// Appends one line to `$XDG_STATE_HOME/kori/update.log` and to `err`.
/// `restart` outlives the window that spawned it, so its stdout and stderr
/// may lead nowhere; the log is what an operator reads afterwards.
pub fn log(dirs: &Dirs, err: &mut dyn Write, line: &str) {
    let _ = writeln!(err, "kori-update: {line}");
    let _ = std::fs::create_dir_all(&dirs.state);
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dirs.state.join("update.log"))
    {
        let _ = writeln!(file, "{} {line}", now());
    }
}

fn write_state(
    dirs: &Dirs,
    state: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), Failure> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|_| Failure::Io)?;
    write_atomically(&dirs.state_file(), &bytes)
}

/// Whether `check --if-due` should reach the network now. A recorded time in
/// the future, which a clock set back produces, counts as due rather than as a
/// reason never to check again.
pub fn check_due(last: Option<u64>, now: u64) -> bool {
    match last {
        None => true,
        Some(last) if last > now => true,
        Some(last) => now - last >= CHECK_INTERVAL_SECS,
    }
}

/// Holds the run lock until dropped.
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

/// Why the lock was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockError {
    /// Another run holds it.
    Busy,
    Failed(Failure),
}

/// Takes the run lock without waiting.
pub fn lock(dirs: &Dirs) -> Result<Lock, LockError> {
    std::fs::create_dir_all(&dirs.state).map_err(|_| LockError::Failed(Failure::Io))?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dirs.lock_file())
        .map_err(|_| LockError::Failed(Failure::Io))?;
    match file.try_lock() {
        Ok(()) => Ok(Lock { _file: file }),
        Err(std::fs::TryLockError::WouldBlock) => Err(LockError::Busy),
        Err(std::fs::TryLockError::Error(_)) => Err(LockError::Failed(Failure::Io)),
    }
}

/// Replaces `path` with `bytes` through a rename, so a reader sees the old
/// file or the new one and never half of either.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let dir = path.parent().ok_or(Failure::Io)?;
    std::fs::create_dir_all(dir).map_err(|_| Failure::Io)?;
    let mut name = path.file_name().ok_or(Failure::Io)?.to_os_string();
    name.push(".new");
    let temporary = dir.join(name);
    let result = (|| {
        let mut file = File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|_| Failure::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_due_after_a_day_or_when_never_made() {
        let day = CHECK_INTERVAL_SECS;
        assert!(check_due(None, 1_000));
        assert!(!check_due(Some(1_000), 1_000));
        assert!(!check_due(Some(1_000), 1_000 + day - 1));
        assert!(check_due(Some(1_000), 1_000 + day));
        assert!(check_due(Some(5_000), 1_000));
    }
}
