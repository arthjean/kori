// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may talk to this daemon.
//!
//! A session daemon answers its own user alone, as it always has. The machine's
//! service runs as its own user, so that rule would admit nobody: it admits
//! instead the users sitting at this machine, which is the rule polkit applies
//! to a desktop action marked `allow_active`. A user is at the machine when
//! logind reports one of their sessions active, meaning in the foreground on a
//! local seat. A remote login is never active, and a session switched away from
//! stops being active, so a user who walked away from a fast user switch can
//! still read but no longer write.
//!
//! The identity is the kernel's (`SO_PEERCRED`), never the client's. The answer
//! is asked again for every write, not cached from the connection, because the
//! connection outlives the session state it was admitted under.
//!
//! logind is asked over its D-Bus API, the stable interface. The files under
//! `/run/systemd/users` hold the same answer but open with "This is private
//! data. Do not parse."

use std::sync::Mutex;

use kori_core::ipc::Scope;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedObjectPath;

/// Where the daemon learns whether a user is at the machine.
pub trait Seats: Send + Sync {
    /// logind's state for `uid`: `active`, `online`, `lingering`, `closing` or
    /// `offline`. An error is a question that could not be answered.
    fn user_state(&self, uid: u32) -> Result<String, String>;
}

/// The admission rule for one daemon.
pub struct Access {
    scope: Scope,
    own_uid: u32,
    seats: Box<dyn Seats>,
}

impl Access {
    /// The rule for a daemon of `scope` running as this process's user, asking
    /// logind on the system bus.
    pub fn for_scope(scope: Scope) -> Self {
        Self::new(
            scope,
            rustix::process::getuid().as_raw(),
            Box::new(Logind::default()),
        )
    }

    pub fn new(scope: Scope, own_uid: u32, seats: Box<dyn Seats>) -> Self {
        Self {
            scope,
            own_uid,
            seats,
        }
    }

    /// Whether `uid` may connect, and may write. `Err` carries the reason a
    /// refused peer is told.
    ///
    /// Fails closed: a logind that cannot be asked admits nobody but the
    /// daemon's own user and root.
    pub fn check(&self, uid: u32) -> Result<(), String> {
        if uid == self.own_uid {
            return Ok(());
        }
        if self.scope != Scope::System {
            return Err(format!("peer uid {uid} does not own this daemon"));
        }
        if uid == 0 {
            return Ok(());
        }
        match self.seats.user_state(uid) {
            Ok(state) if state == "active" => Ok(()),
            Ok(state) => Err(format!(
                "peer uid {uid} has no active session on this machine (logind reports {state})"
            )),
            Err(reason) => Err(format!(
                "could not ask logind whether peer uid {uid} is at this machine: {reason}"
            )),
        }
    }
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1",
    gen_async = false
)]
trait Manager {
    fn get_user(&self, uid: u32) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1",
    gen_async = false
)]
trait User {
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;
}

/// logind over the system bus, connected on first use and reconnected after an
/// error. A session daemon never asks, so it never connects.
#[derive(Default)]
pub struct Logind {
    connection: Mutex<Option<Connection>>,
}

impl Logind {
    fn ask(connection: &Connection, uid: u32) -> zbus::Result<String> {
        let manager = ManagerProxy::new(connection)?;
        let path = match manager.get_user(uid) {
            Ok(path) => path,
            // logind answers NoSuchUser for a user with no session at all.
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.login1.NoSuchUser" =>
            {
                return Ok("offline".to_string());
            }
            Err(error) => return Err(error),
        };
        UserProxy::builder(connection)
            .path(path)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()?
            .state()
    }
}

impl Seats for Logind {
    fn user_state(&self, uid: u32) -> Result<String, String> {
        let mut held = self
            .connection
            .lock()
            .map_err(|_| "the logind connection is unavailable".to_string())?;
        if held.is_none() {
            *held = Some(Connection::system().map_err(|error| error.to_string())?);
        }
        let Some(connection) = held.as_ref() else {
            return Err("no system bus".to_string());
        };
        let answer = Self::ask(connection, uid).map_err(|error| error.to_string());
        if answer.is_err() {
            // The next question opens a fresh connection: a bus that dropped
            // this one would otherwise refuse every peer until a restart.
            *held = None;
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fixed(HashMap<u32, Result<String, String>>);

    impl Seats for Fixed {
        fn user_state(&self, uid: u32) -> Result<String, String> {
            self.0
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| Ok("offline".to_string()))
        }
    }

    fn service(states: &[(u32, Result<&str, &str>)]) -> Access {
        let states = states
            .iter()
            .map(|(uid, state)| (*uid, state.map(str::to_string).map_err(str::to_string)))
            .collect();
        Access::new(Scope::System, 960, Box::new(Fixed(states)))
    }

    #[test]
    fn the_service_admits_a_user_at_the_machine() {
        assert!(service(&[(1000, Ok("active"))]).check(1000).is_ok());
    }

    #[test]
    fn the_service_refuses_a_user_who_is_not_at_the_machine() {
        let access = service(&[(1000, Ok("online")), (1001, Ok("lingering"))]);
        for uid in [1000, 1001, 1002] {
            let refused = access.check(uid).unwrap_err();
            assert!(refused.contains(&uid.to_string()), "{refused}");
        }
    }

    #[test]
    fn the_service_admits_root_and_itself_without_asking() {
        let access = service(&[(0, Err("unreachable")), (960, Err("unreachable"))]);
        assert!(access.check(0).is_ok());
        assert!(access.check(960).is_ok());
    }

    #[test]
    fn an_unanswered_question_refuses() {
        let refused = service(&[(1000, Err("no bus"))]).check(1000).unwrap_err();
        assert!(refused.contains("no bus"), "{refused}");
    }

    #[test]
    fn a_session_daemon_admits_its_own_user_alone() {
        let states = [
            (1001, Ok("active".to_string())),
            (0, Ok("active".to_string())),
        ];
        for scope in [Scope::Session, Scope::Override] {
            let access = Access::new(scope, 1000, Box::new(Fixed(states.clone().into())));
            assert!(access.check(1000).is_ok());
            assert!(access.check(1001).is_err(), "another active user");
            assert!(access.check(0).is_err(), "root");
        }
    }
}
