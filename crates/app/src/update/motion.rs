// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether the desktop asks applications to reduce motion.
//!
//! GPUI 0.2.2 exposes no such preference, so it is read where every desktop
//! publishes it for sandboxed and unsandboxed applications alike: the XDG
//! desktop portal's `org.freedesktop.appearance` `reduced-motion` key, 1 for
//! "reduce", 0 for no preference. Read once, off the window's thread, over
//! the session bus (a Unix socket: the window still opens no network socket).
//! A desktop that does not publish the key gets the default, motion.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The preference, shared between the thread that reads it and the window.
#[derive(Debug, Clone, Default)]
pub struct Motion(Arc<AtomicBool>);

impl Motion {
    /// Starts reading the preference, and returns at once.
    pub fn from_desktop() -> Self {
        let motion = Self::default();
        let flag = Arc::clone(&motion.0);
        let _ = std::thread::Builder::new()
            .name("kori-motion".into())
            .spawn(move || {
                if read_portal() == Some(1) {
                    flag.store(true, Ordering::Relaxed);
                }
            });
        motion
    }

    /// A fixed answer, for tests and captures.
    pub fn fixed(reduce: bool) -> Self {
        Self(Arc::new(AtomicBool::new(reduce)))
    }

    /// Whether an animation should be drawn still.
    pub fn reduce(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// `ReadOne("org.freedesktop.appearance", "reduced-motion")`.
fn read_portal() -> Option<u32> {
    let connection = zbus::blocking::Connection::session().ok()?;
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "reduced-motion"),
        )
        .ok()?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    u32::try_from(value).ok()
}
