// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The user's systemd manager, reached over the session bus.
//!
//! `restart` asks it three things about `korid.service` (loaded, active, and
//! whether its file changed since it was read) and asks it to do two (reload
//! the unit files, restart the unit). No `systemctl` subprocess is started,
//! so nothing depends on `PATH`, and the restart is the same SIGTERM path
//! systemd takes on `Restart=on-failure`.

use zbus::blocking::Connection;
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedObjectPath;

/// The unit the daemon runs under, packaged and tarball alike.
pub const UNIT: &str = "korid.service";

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1",
    gen_async = false
)]
trait Manager {
    fn get_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    fn restart_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn reset_failed_unit(&self, name: &str) -> zbus::Result<()>;
    fn reload(&self) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Unit",
    default_service = "org.freedesktop.systemd1",
    gen_async = false
)]
trait Unit {
    #[zbus(property)]
    fn load_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn need_daemon_reload(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Service",
    default_service = "org.freedesktop.systemd1",
    gen_async = false
)]
trait Service {
    #[zbus(property, name = "MainPID")]
    fn main_pid(&self) -> zbus::Result<u32>;
}

/// The session's systemd manager, with `korid.service` loaded and active.
pub struct Korid {
    connection: Connection,
    unit: OwnedObjectPath,
}

/// Why the daemon is not one `restart` may restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unmanaged {
    /// No session bus answered.
    NoBus,
    /// The manager does not know the unit, or holds it not loaded.
    NotLoaded,
    /// The unit is loaded but not running.
    NotActive,
}

impl Unmanaged {
    pub fn as_str(self) -> &'static str {
        match self {
            Unmanaged::NoBus => "no_session_bus",
            Unmanaged::NotLoaded => "unit_not_loaded",
            Unmanaged::NotActive => "unit_not_active",
        }
    }
}

impl Korid {
    /// Finds the unit on the session bus, or says why it cannot be restarted.
    /// Asks only: nothing is signalled here.
    pub fn find() -> Result<Self, Unmanaged> {
        let connection = Connection::session().map_err(|_| Unmanaged::NoBus)?;
        let manager = ManagerProxy::new(&connection).map_err(|_| Unmanaged::NoBus)?;
        let unit = manager.get_unit(UNIT).map_err(|_| Unmanaged::NotLoaded)?;
        let korid = Self { connection, unit };
        let (load, active) = {
            let properties = korid.unit_properties().map_err(|_| Unmanaged::NotLoaded)?;
            (
                properties.load_state().map_err(|_| Unmanaged::NotLoaded)?,
                properties
                    .active_state()
                    .map_err(|_| Unmanaged::NotLoaded)?,
            )
        };
        if load != "loaded" {
            return Err(Unmanaged::NotLoaded);
        }
        if active != "active" {
            return Err(Unmanaged::NotActive);
        }
        Ok(korid)
    }

    fn manager(&self) -> zbus::Result<ManagerProxy<'_>> {
        ManagerProxy::new(&self.connection)
    }

    /// A proxy read afresh at every call: a cached `NeedDaemonReload` read
    /// before `apply` rewrote the unit would answer for the old file.
    fn unit_properties(&self) -> zbus::Result<UnitProxy<'_>> {
        UnitProxy::builder(&self.connection)
            .path(self.unit.clone())?
            .cache_properties(CacheProperties::No)
            .build()
    }

    /// Whether systemd holds an older copy of the unit file than the disk.
    pub fn needs_reload(&self) -> zbus::Result<bool> {
        self.unit_properties()?.need_daemon_reload()
    }

    /// Makes systemd read every unit file again (`daemon-reload`).
    pub fn reload(&self) -> zbus::Result<()> {
        self.manager()?.reload()
    }

    /// The process systemd runs the unit as, 0 when none.
    pub fn main_pid(&self) -> zbus::Result<u32> {
        ServiceProxy::builder(&self.connection)
            .path(self.unit.clone())?
            .cache_properties(CacheProperties::No)
            .build()?
            .main_pid()
    }

    /// `RestartUnit("korid.service", "replace")`.
    pub fn restart(&self) -> zbus::Result<()> {
        self.manager()?.restart_unit(UNIT, "replace").map(|_| ())
    }

    /// Clears a failed state and the start rate limit, so a restart after
    /// a daemon that kept failing is not refused. systemd refuses a sixth
    /// start inside ten seconds by default, which US-012 hit on real
    /// hardware.
    pub fn reset_failed(&self) -> zbus::Result<()> {
        self.manager()?.reset_failed_unit(UNIT)
    }
}
