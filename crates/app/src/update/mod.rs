// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's side of updating: a state machine fed by `kori-update`.
//!
//! The window opens no network socket for this. It runs `kori-update`, a
//! separate binary, and reads one JSON object per line from its stdout
//! ([`line`]); the button's state is derived from those lines alone
//! ([`machine`]), and says what it says through [`copy`]. [`process`] finds
//! the updater and reads it off the window's thread.

pub mod copy;
pub mod line;
pub mod machine;
pub mod motion;
pub mod process;

pub use machine::{Detail, Effect, Input, Job, Machine, Reason, Route, Step, UpdateState};
pub use motion::Motion;
pub use process::UpdaterSetup;

/// How often a window left open runs `check --if-due` (L5): a due daily
/// check runs at most this late.
pub const DUE_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// The version of this window.
pub const WINDOW_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The route `kori-update status` names.
pub fn route_of(text: &str) -> Route {
    match text {
        "self" => Route::SelfUpdate,
        "packagekit" => Route::Packagekit,
        _ => Route::Notify,
    }
}
