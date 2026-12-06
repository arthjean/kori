// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The systemd manager that runs `korid.service`, reached over D-Bus.
//!
//! Two can. A package installs the machine's service, run by the system
//! manager; a tarball or a source install runs the daemon from the user's own
//! manager. The machine's service is looked for first, in the same order a
//! client looks for its socket.
//!
//! For the user's unit, `restart` asks three things about `korid.service`
//! (loaded, active, and whether its file changed since it was read) and asks
//! it to do two (reload the unit files, restart the unit). No `systemctl`
//! subprocess is started, so nothing depends on `PATH`, and the restart is the
//! same SIGTERM path systemd takes on `Restart=on-failure`. The machine's
//! service is never restarted from here: that would take a privilege this
//! process does not have, and the package's own script already restarted it
//! onto the new binary when the package manager installed it.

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
    manager: Manager,
}

/// Which systemd manager runs the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manager {
    /// The machine's service, restarted by the package that updated it.
    System,
    /// The user's own unit, restarted from here.
    Session,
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
    /// The machine's service when the socket this process talks to is the
    /// service's, otherwise the user's unit. Deciding by the socket keeps the
    /// unit and the daemon that answers one and the same: an overridden socket
    /// is a test or a second daemon, never the machine's service. What is
    /// reported when neither answers is the session's reason, because that is
    /// the unit a tarball install would have.
    pub fn find() -> Result<Self, Unmanaged> {
        let serves_the_machine =
            kori_core::ipc::socket_path_from_env() == kori_core::ipc::system_socket_path();
        if serves_the_machine
            && let Ok(system) = Connection::system()
            && let Ok(korid) = Self::find_on(system, Manager::System)
        {
            return Ok(korid);
        }
        let session = Connection::session().map_err(|_| Unmanaged::NoBus)?;
        Self::find_on(session, Manager::Session)
    }

    /// Whether the daemon is restarted by whoever updated it rather than here.
    pub fn restarted_by_its_package(&self) -> bool {
        self.manager == Manager::System
    }

    fn find_on(connection: Connection, which: Manager) -> Result<Self, Unmanaged> {
        let manager = ManagerProxy::new(&connection).map_err(|_| Unmanaged::NoBus)?;
        let unit = manager.get_unit(UNIT).map_err(|_| Unmanaged::NotLoaded)?;
        let korid = Self {
            connection,
            unit,
            manager: which,
        };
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
