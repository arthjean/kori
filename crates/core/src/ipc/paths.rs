// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the socket and the per-device locks live on this machine.
//!
//! Filesystem layout rather than protocol. A daemon runs in one of two places:
//! as the machine's service, where systemd hands it `/run/kori`, or inside one
//! user's session, where it lives under that user's runtime directory. The
//! daemon resolves where it binds and the client resolves where it connects
//! from the same functions here, so the two cannot drift onto different paths.

use std::path::{Path, PathBuf};

/// Environment variable that overrides the socket path, used by tests and by
/// anyone running a second daemon against a fake sysfs root.
pub const SOCKET_PATH_ENV: &str = "KORI_SOCKET";

/// Socket file name inside the runtime directory.
pub const SOCKET_FILE_NAME: &str = "kori.sock";

/// Environment variable that overrides the runtime directory holding the
/// socket and the per-device locks.
pub const RUNTIME_DIR_ENV: &str = "KORI_RUNTIME_DIR";

/// Set by systemd for a unit declaring `RuntimeDirectory=`. Its presence is
/// what makes a daemon the machine's service rather than a session's.
pub const SYSTEMD_RUNTIME_DIR_ENV: &str = "RUNTIME_DIRECTORY";

/// The machine service's runtime directory: `RuntimeDirectory=kori` in the
/// packaged unit. A test reads the unit to hold the two together.
pub const SYSTEM_RUNTIME_DIR: &str = "/run/kori";

/// Directory name both processes append to a base runtime directory.
const APP_DIR: &str = "kori";

/// Whose daemon a runtime directory belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Named by `KORI_RUNTIME_DIR` or `KORI_SOCKET`: a test or a second daemon
    /// on a fixture, which nothing else on the machine should compete with.
    Override,
    /// The machine's service, started by systemd as its own user. Every local
    /// user with an active session reaches it.
    System,
    /// One user's daemon, reachable by that user alone.
    Session,
}

/// A resolved runtime directory and whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeDir {
    pub path: PathBuf,
    pub scope: Scope,
}

/// Resolve the daemon's runtime directory from explicit inputs.
///
/// Split from the environment so the fallback order is testable without
/// mutating a process-global variable.
///
/// The last resort is the user's own cache directory, never `/tmp`: a socket
/// in a world-writable directory can be created by another user before the
/// daemon binds, and a client reaching it would take its device list, its
/// ownership state and its capability record from whoever won that race.
pub fn runtime_dir(
    override_dir: Option<&Path>,
    systemd_dir: Option<&Path>,
    xdg_runtime_dir: Option<&Path>,
    home: Option<&Path>,
) -> RuntimeDir {
    let (path, scope) = match (override_dir, systemd_dir, xdg_runtime_dir) {
        (Some(path), _, _) => (path.to_path_buf(), Scope::Override),
        (None, Some(path), _) => (path.to_path_buf(), Scope::System),
        (None, None, Some(path)) => (path.join(APP_DIR), Scope::Session),
        (None, None, None) => (
            home.unwrap_or_else(|| Path::new("."))
                .join(".cache")
                .join(APP_DIR),
            Scope::Session,
        ),
    };
    RuntimeDir { path, scope }
}

/// The runtime directory a daemon started here binds in.
pub fn runtime_dir_from_env() -> RuntimeDir {
    runtime_dir(
        env_path(RUNTIME_DIR_ENV).as_deref(),
        systemd_runtime_dir().as_deref(),
        env_path("XDG_RUNTIME_DIR").as_deref(),
        env_path("HOME").as_deref(),
    )
}

/// The socket a daemon started here binds.
pub fn daemon_socket_path_from_env() -> PathBuf {
    match env_path(SOCKET_PATH_ENV) {
        Some(path) => path,
        None => runtime_dir_from_env().path.join(SOCKET_FILE_NAME),
    }
}

/// The machine service's socket.
pub fn system_socket_path() -> PathBuf {
    Path::new(SYSTEM_RUNTIME_DIR).join(SOCKET_FILE_NAME)
}

/// Resolve the socket a client connects to from explicit inputs.
///
/// An override wins, then the machine's service when its socket exists, then
/// the session's own daemon. The service comes first because it is what a
/// package installs and starts: a session daemon is a development build or a
/// tarball install, and a session daemon refuses to start beside a running
/// service, so a machine never has both answering.
///
/// The existence test is safe to trust: `/run` is writable by root alone, so
/// no other user can put a socket at that path for a client to find.
pub fn socket_path(
    override_socket: Option<&Path>,
    override_dir: Option<&Path>,
    system_socket_present: bool,
    xdg_runtime_dir: Option<&Path>,
    home: Option<&Path>,
) -> PathBuf {
    if let Some(path) = override_socket {
        return path.to_path_buf();
    }
    if override_dir.is_none() && system_socket_present {
        return system_socket_path();
    }
    runtime_dir(override_dir, None, xdg_runtime_dir, home)
        .path
        .join(SOCKET_FILE_NAME)
}

/// The socket a client started here connects to.
pub fn socket_path_from_env() -> PathBuf {
    socket_path(
        env_path(SOCKET_PATH_ENV).as_deref(),
        env_path(RUNTIME_DIR_ENV).as_deref(),
        system_socket_path().exists(),
        env_path("XDG_RUNTIME_DIR").as_deref(),
        env_path("HOME").as_deref(),
    )
}

/// The first directory systemd named, when it named any.
///
/// systemd joins several `RuntimeDirectory=` entries with colons. The unit
/// declares one, and the first is the one a daemon binds in either way.
fn systemd_runtime_dir() -> Option<PathBuf> {
    let value = std::env::var_os(SYSTEMD_RUNTIME_DIR_ENV)?;
    let value = value.to_string_lossy();
    let first = value.split(':').next().unwrap_or_default();
    (!first.is_empty()).then(|| PathBuf::from(first))
}

/// A non-empty environment variable read as a path.
fn env_path(key: &str) -> Option<PathBuf> {
    match std::env::var_os(key) {
        Some(value) if !value.is_empty() => Some(PathBuf::from(value)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_directory_never_falls_back_to_a_world_writable_place() {
        let home = Path::new("/home/a");
        let resolved = runtime_dir(None, None, None, Some(home));
        assert!(resolved.path.starts_with(home), "{resolved:?}");
        assert!(!resolved.path.starts_with("/tmp"), "{resolved:?}");
        assert!(!resolved.path.starts_with("/var/tmp"), "{resolved:?}");
        assert_eq!(resolved.scope, Scope::Session);
    }

    #[test]
    fn the_runtime_directory_prefers_the_override_then_systemd_then_xdg() {
        let user = Some(Path::new("/run/user/1000"));
        let home = Some(Path::new("/home/a"));
        let system = Some(Path::new(SYSTEM_RUNTIME_DIR));
        assert_eq!(
            runtime_dir(Some(Path::new("/explicit")), system, user, home),
            RuntimeDir {
                path: PathBuf::from("/explicit"),
                scope: Scope::Override
            }
        );
        assert_eq!(
            runtime_dir(None, system, user, home),
            RuntimeDir {
                path: PathBuf::from(SYSTEM_RUNTIME_DIR),
                scope: Scope::System
            }
        );
        assert_eq!(
            runtime_dir(None, None, user, home),
            RuntimeDir {
                path: PathBuf::from("/run/user/1000/kori"),
                scope: Scope::Session
            }
        );
    }

    #[test]
    fn a_client_finds_the_service_a_package_started() {
        let user = Some(Path::new("/run/user/1000"));
        // The daemon systemd starts binds here...
        let service = runtime_dir(None, Some(Path::new(SYSTEM_RUNTIME_DIR)), None, None);
        let bound = service.path.join(SOCKET_FILE_NAME);
        // ...and a client in any session connects here while it exists.
        assert_eq!(socket_path(None, None, true, user, None), bound);
    }

    #[test]
    fn a_client_without_a_service_finds_its_own_session_daemon() {
        let user = Some(Path::new("/run/user/1000"));
        let session = runtime_dir(None, None, user, None);
        assert_eq!(
            socket_path(None, None, false, user, None),
            session.path.join(SOCKET_FILE_NAME)
        );
        assert_eq!(
            socket_path(None, None, false, user, None),
            Path::new("/run/user/1000/kori/kori.sock")
        );
    }

    #[test]
    fn an_override_outranks_a_running_service() {
        let user = Some(Path::new("/run/user/1000"));
        assert_eq!(
            socket_path(Some(Path::new("/x/k.sock")), None, true, user, None),
            Path::new("/x/k.sock")
        );
        assert_eq!(
            socket_path(None, Some(Path::new("/fixture")), true, user, None),
            Path::new("/fixture/kori.sock")
        );
    }

    #[test]
    fn the_service_directory_is_the_one_the_packaged_unit_declares() {
        let unit = include_str!("../../../../packaging/systemd/korid.service");
        let declared = unit
            .lines()
            .find_map(|line| line.trim().strip_prefix("RuntimeDirectory="))
            .map(str::trim);
        let expected = SYSTEM_RUNTIME_DIR.strip_prefix("/run/");
        assert_eq!(declared, expected, "packaging/systemd/korid.service");
    }
}
