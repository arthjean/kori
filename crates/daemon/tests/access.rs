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
use kori_daemon::access::{Access, Seats};

use common::{Harness, Machine};

/// logind as the test states it, changeable while a connection is open.
#[derive(Clone)]
struct Logind(Arc<Mutex<String>>);

impl Seats for Logind {
    fn user_state(&self, _uid: u32) -> Result<String, String> {
        self.0
            .lock()
            .map(|state| state.clone())
            .map_err(|_| "the test's logind state is poisoned".to_string())
    }
}

/// The service, run as a uid other than this process's, with this process's
/// user reported by logind as `state`.
fn service(name: &str, state: &str) -> (Harness, Logind) {
    let logind = Logind(Arc::new(Mutex::new(state.to_string())));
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
    let (harness, _logind) = service("access-active", "active");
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
    let (harness, _logind) = service("access-online", "online");
    match Client::connect(harness.socket()) {
        Err(ClientError::Refused(IpcError::PeerRejected { reason })) => {
            assert!(reason.contains("online"), "{reason}");
        }
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_user_who_switched_away_keeps_reading_but_can_no_longer_write() {
    let (harness, logind) = service("access-switched", "active");
    let mut client = harness.client();

    *logind.0.lock().unwrap() = "online".to_string();

    assert!(client.status().is_ok(), "reads stay open on the connection");
    match client.request(activate_safe()).unwrap() {
        Response::Error(IpcError::PeerRejected { reason }) => {
            assert!(reason.contains("no active session"), "{reason}");
        }
        other => panic!("expected the write refused, got {other:?}"),
    }

    // Switching back restores the write on the same connection.
    *logind.0.lock().unwrap() = "active".to_string();
    let answer = client.request(activate_safe()).unwrap();
    assert!(
        !matches!(answer, Response::Error(IpcError::PeerRejected { .. })),
        "{answer:?}"
    );
}
