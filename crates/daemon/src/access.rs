// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may talk to this daemon.
//!
//! A session daemon answers its own user alone, as it always has. The machine's
//! service runs as its own user, so that rule would admit nobody: it admits
//! instead the users sitting at this machine, which is the rule polkit applies
//! to a desktop action marked `allow_active`. A user is at the machine when one
//! of their sessions is attached to a seat, is not remote, is a user session,
//! and is the one in the foreground of that seat. A session switched away from
//! stops being active, so a user who walked away from a fast user switch can
//! still read but no longer write.
//!
//! logind's own `active` is not enough on its own: it reports every session
//! without a seat as active (`session_is_active` in systemd's
//! `logind-session.c`), an SSH login included, and the user's aggregate state
//! follows. On the development machine the `manager` session that
//! `user@.service` holds reads `Seat=` empty and `Active=yes`. The seat is what
//! says the user is at the machine.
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

/// One of a user's sessions, as logind describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The seat it is attached to, empty for none.
    pub seat: String,
    pub remote: bool,
    /// logind's `Active`, which is also true for a session with no seat.
    pub active: bool,
    /// `user`, `greeter`, `manager`, `background` and so on.
    pub class: String,
}

impl Session {
    /// Whether this session puts its user in front of the machine.
    pub fn at_the_machine(&self) -> bool {
        !self.seat.is_empty() && !self.remote && self.active && self.class == "user"
    }
}

/// Where the daemon learns whether a user is at the machine.
pub trait Seats: Send + Sync {
    /// Every session logind holds for `uid`, none for a user with no session.
    /// An error is a question that could not be answered.
    fn sessions(&self, uid: u32) -> Result<Vec<Session>, String>;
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
        match self.seats.sessions(uid) {
            Ok(sessions) if sessions.iter().any(Session::at_the_machine) => Ok(()),
            Ok(sessions) => Err(format!(
                "peer uid {uid} has no active session at a seat of this machine \
                 ({} session(s), none local and in the foreground)",
                sessions.len()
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
    fn sessions(&self) -> zbus::Result<Vec<(String, OwnedObjectPath)>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1",
    gen_async = false
)]
trait LoginSession {
    #[zbus(property)]
    fn seat(&self) -> zbus::Result<(String, OwnedObjectPath)>;
    #[zbus(property)]
    fn remote(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn active(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn class(&self) -> zbus::Result<String>;
}

/// logind over the system bus, connected on first use and reconnected after an
/// error. A session daemon never asks, so it never connects.
#[derive(Default)]
pub struct Logind {
    connection: Mutex<Option<Connection>>,
}

impl Logind {
    fn ask(connection: &Connection, uid: u32) -> zbus::Result<Vec<Session>> {
        let manager = ManagerProxy::new(connection)?;
        let path = match manager.get_user(uid) {
            Ok(path) => path,
            // logind answers NoSuchUser for a user with no session at all.
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.login1.NoSuchUser" =>
            {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        let listed = UserProxy::builder(connection)
            .path(path)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()?
            .sessions()?;
        let mut sessions = Vec::with_capacity(listed.len());
        for (_, path) in listed {
            let session = LoginSessionProxy::builder(connection)
                .path(path)?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()?;
            sessions.push(Session {
                seat: session.seat()?.0,
                remote: session.remote()?,
                active: session.active()?,
                class: session.class()?,
            });
        }
        Ok(sessions)
    }
}

impl Seats for Logind {
    fn sessions(&self, uid: u32) -> Result<Vec<Session>, String> {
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

    struct Fixed(HashMap<u32, Result<Vec<Session>, String>>);

    impl Seats for Fixed {
        fn sessions(&self, uid: u32) -> Result<Vec<Session>, String> {
            self.0.get(&uid).cloned().unwrap_or_else(|| Ok(Vec::new()))
        }
    }

    /// The graphical login on the development machine, as logind reported it.
    fn desktop() -> Session {
        Session {
            seat: "seat0".to_string(),
            remote: false,
            active: true,
            class: "user".to_string(),
        }
    }

    /// `user@.service`'s session on the same machine: no seat, yet active.
    fn manager() -> Session {
        Session {
            seat: String::new(),
            active: true,
            class: "manager".to_string(),
            ..desktop()
        }
    }

    /// An SSH login: no seat, remote, and still active to logind.
    fn ssh() -> Session {
        Session {
            seat: String::new(),
            remote: true,
            active: true,
            ..desktop()
        }
    }

    fn service(states: Vec<(u32, Result<Vec<Session>, &str>)>) -> Access {
        let states = states
            .into_iter()
            .map(|(uid, state)| (uid, state.map_err(str::to_string)))
            .collect();
        Access::new(Scope::System, 960, Box::new(Fixed(states)))
    }

    #[test]
    fn the_service_admits_a_user_at_the_machine() {
        let access = service(vec![(1000, Ok(vec![manager(), desktop()]))]);
        assert!(access.check(1000).is_ok());
    }

    #[test]
    fn an_active_session_without_a_seat_does_not_admit() {
        let local_seatless = Session {
            remote: false,
            ..ssh()
        };
        let access = service(vec![
            (1000, Ok(vec![ssh()])),
            (1001, Ok(vec![manager()])),
            (1002, Ok(vec![local_seatless])),
        ]);
        for uid in [1000, 1001, 1002] {
            let refused = access.check(uid).unwrap_err();
            assert!(refused.contains(&uid.to_string()), "{refused}");
        }
    }

    #[test]
    fn a_session_at_a_seat_admits_only_in_the_foreground_as_a_user() {
        let switched_away = Session {
            active: false,
            ..desktop()
        };
        let greeter = Session {
            class: "greeter".to_string(),
            ..desktop()
        };
        let remote_at_a_seat = Session {
            remote: true,
            ..desktop()
        };
        for session in [switched_away, greeter, remote_at_a_seat] {
            let access = service(vec![(1000, Ok(vec![session.clone()]))]);
            assert!(access.check(1000).is_err(), "{session:?}");
        }
    }

    #[test]
    fn the_service_refuses_a_user_with_no_session() {
        assert!(service(Vec::new()).check(1000).is_err());
    }

    #[test]
    fn the_service_admits_root_and_itself_without_asking() {
        let access = service(vec![(0, Err("unreachable")), (960, Err("unreachable"))]);
        assert!(access.check(0).is_ok());
        assert!(access.check(960).is_ok());
    }

    #[test]
    fn an_unanswered_question_refuses() {
        let refused = service(vec![(1000, Err("no bus"))])
            .check(1000)
            .unwrap_err();
        assert!(refused.contains("no bus"), "{refused}");
    }

    #[test]
    fn a_session_daemon_admits_its_own_user_alone() {
        for scope in [Scope::Session, Scope::Override] {
            let states = HashMap::from([(1001, Ok(vec![desktop()])), (0, Ok(vec![desktop()]))]);
            let access = Access::new(scope, 1000, Box::new(Fixed(states)));
            assert!(access.check(1000).is_ok());
            assert!(access.check(1001).is_err(), "another user at the machine");
            assert!(access.check(0).is_err(), "root");
        }
    }
}
