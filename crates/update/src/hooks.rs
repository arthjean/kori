// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a debug build lets a test change, and nothing a release build reads.
//!
//! Three faults cannot be produced on demand from outside the process: a disk
//! filling up at a chosen byte, a kill between two chosen filesystem
//! operations, and a `/usr` that is not this machine's. A fourth variable
//! shortens the restart's validation window, which a test of a daemon that
//! never answers would otherwise wait out in full, and a fifth picks the
//! package staging directory the PackageKit probe did not select. Each has a variable
//! here, compiled only under `debug_assertions` like the test keys in
//! `keys.rs`, so a release binary neither reads them nor contains their names.

use std::path::PathBuf;

/// Replaces `/` for the system paths install detection reads
/// (`/usr/bin`, `/usr/lib/kori/install-method`, `/etc/udev/rules.d`).
#[cfg(debug_assertions)]
pub const ROOT_VARIABLE: &str = "KORI_UPDATE_ROOT";

/// Makes every write past this many bytes, counted over the whole run, fail
/// with `ENOSPC`.
#[cfg(debug_assertions)]
pub const NO_SPACE_VARIABLE: &str = "KORI_UPDATE_TEST_NO_SPACE_AFTER";

/// Aborts the process right after `apply`'s filesystem operation of this
/// number, counted from 1, as a kill at that point would.
#[cfg(debug_assertions)]
pub const ABORT_VARIABLE: &str = "KORI_UPDATE_TEST_ABORT_AT";

/// Replaces the validation window `restart` waits for the daemon, in
/// milliseconds, so a test of a daemon that never answers does not wait 20 s.
#[cfg(debug_assertions)]
pub const VALIDATION_VARIABLE: &str = "KORI_UPDATE_TEST_VALIDATION_MS";

/// Replaces the compiled-in package staging directory with one of the
/// values `docs/packagekit-install-files-probe.json` may record (`none`
/// included), so a test reaches the branch the probe did not select.
#[cfg(debug_assertions)]
pub const STAGING_VARIABLE: &str = "KORI_UPDATE_TEST_PACKAGE_STAGING";

#[cfg(debug_assertions)]
fn number(variable: &str) -> Option<u64> {
    std::env::var(variable).ok()?.parse().ok()
}

/// The directory system paths are resolved against: `/` in a release build.
pub fn system_root() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os(ROOT_VARIABLE).map(PathBuf::from)
        && root.is_absolute()
    {
        return root;
    }
    PathBuf::from("/")
}

/// The window `restart` gives the restarted daemon: `window` in a release
/// build.
pub fn validation_window(window: std::time::Duration) -> std::time::Duration {
    #[cfg(debug_assertions)]
    if let Some(ms) = number(VALIDATION_VARIABLE) {
        return std::time::Duration::from_millis(ms);
    }
    window
}

/// The package staging directory: `compiled` in a release build.
pub fn package_staging(compiled: crate::package::Staging) -> crate::package::Staging {
    #[cfg(debug_assertions)]
    if let Some(staging) = std::env::var(STAGING_VARIABLE)
        .ok()
        .and_then(|value| crate::package::Staging::parse(&value))
    {
        return staging;
    }
    compiled
}

/// Marks the end of one filesystem operation of `apply`.
pub fn step() {
    #[cfg(debug_assertions)]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static DONE: AtomicU64 = AtomicU64::new(0);
        let done = DONE.fetch_add(1, Ordering::SeqCst) + 1;
        if number(ABORT_VARIABLE) == Some(done) {
            std::process::abort();
        }
    }
}

/// The bytes this run may still write before the disk reports full.
#[derive(Debug)]
pub struct Quota {
    left: Option<u64>,
}

impl Quota {
    /// Unlimited, unless a debug build is told otherwise.
    pub fn from_env() -> Self {
        #[cfg(debug_assertions)]
        if let Some(left) = number(NO_SPACE_VARIABLE) {
            return Self { left: Some(left) };
        }
        Self { left: None }
    }

    /// Accounts for `bytes` about to be written.
    pub fn charge(&mut self, bytes: usize) -> std::io::Result<()> {
        if let Some(left) = self.left.as_mut() {
            let bytes = bytes as u64;
            if bytes > *left {
                *left = 0;
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            *left -= bytes;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quota_fails_the_write_that_would_cross_it() {
        let mut quota = Quota { left: Some(10) };
        assert!(quota.charge(6).is_ok());
        let error = quota.charge(5).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
        assert!(Quota { left: None }.charge(usize::MAX).is_ok());
    }
}
