// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Who the machine's service lets in, exercised over a real socket.
//!
//! A test process cannot connect as another user, so the service is told it
//! runs as a uid this process is not. The peer is then a user like any other,
//! and what logind reports for it is the one thing the test states.

mod common;

use std::sync::{Arc, Mutex};

use kori_core::client::{Client, ClientError};
use kori_core::ipc::{IpcError, Request, Response, Scope};
use kori_core::profile::SAFE_PROFILE_NAME;
use kori_daemon::access::{Access, Seats, Session};

use common::{Harness, Machine};

/// logind as the test states it: whether this process's user has a graphical
/// session in the foreground of a seat, changeable while a connection is open.
#[derive(Clone)]
struct Logind(Arc<Mutex<bool>>);

impl Seats for Logind {
    fn sessions(&self, _uid: u32) -> Result<Vec<Session>, String> {
        let foreground = self
            .0
            .lock()
            .map(|foreground| *foreground)
            .map_err(|_| "the test's logind state is poisoned".to_string())?;
        Ok(vec![Session {
            seat: "seat0".to_string(),
            remote: false,
            active: foreground,
            class: "user".to_string(),
        }])
    }
}

/// The service, run as a uid other than this process's, with this process's
/// user at a seat, in the foreground or not.
fn service(name: &str, foreground: bool) -> (Harness, Logind) {
    let logind = Logind(Arc::new(Mutex::new(foreground)));
    let own_uid = rustix::process::getuid().as_raw();
    let access = Access::new(
        Scope::System,
        own_uid.wrapping_add(1),
        Box::new(logind.clone()),
    );
    let harness = Harness::start_admitting(name, Machine::default(), |_, _| {}, Some(access));
    (harness, logind)
}

fn activate_safe() -> Request {
    Request::ActivateProfile {
        name: SAFE_PROFILE_NAME.to_string(),
    }
}

#[test]
fn a_user_at_the_machine_is_served() {
    let (harness, _logind) = service("access-active", true);
    let mut client = harness.client();
    assert!(client.status().is_ok());
    let answer = client.request(activate_safe()).unwrap();
    assert!(
        !matches!(answer, Response::Error(IpcError::PeerRejected { .. })),
        "{answer:?}"
    );
}

#[test]
fn a_user_away_from_the_machine_is_turned_away() {
    let (harness, _logind) = service("access-away", false);
    match Client::connect(harness.socket()) {
        Err(ClientError::Refused(IpcError::PeerRejected { reason })) => {
            assert!(reason.contains("no active session at a seat"), "{reason}");
        }
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_user_who_switched_away_keeps_reading_but_can_no_longer_write() {
    let (harness, logind) = service("access-switched", true);
    let mut client = harness.client();

    *logind.0.lock().unwrap() = false;

    assert!(client.status().is_ok(), "reads stay open on the connection");
    match client.request(activate_safe()).unwrap() {
        Response::Error(IpcError::PeerRejected { reason }) => {
            assert!(reason.contains("no active session at a seat"), "{reason}");
        }
        other => panic!("expected the write refused, got {other:?}"),
    }

    // Switching back restores the write on the same connection.
    *logind.0.lock().unwrap() = true;
    let answer = client.request(activate_safe()).unwrap();
    assert!(
        !matches!(answer, Response::Error(IpcError::PeerRejected { .. })),
        "{answer:?}"
    );
}
