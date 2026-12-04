// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The public keys a release manifest must be signed with.

use std::io::Write;

use minisign_verify::PublicKey;

use crate::event::Failure;

include!(concat!(env!("OUT_DIR"), "/keys.rs"));

/// Replaces the compiled-in keys with the `.pub` files it lists, separated by
/// `:`. Read only by debug builds: it is how the integration tests sign
/// fixtures with throwaway keys, and a release build has no such variable at
/// all, so nothing in a user's environment can widen what it trusts.
#[cfg(debug_assertions)]
pub const TEST_KEYS_VARIABLE: &str = "KORI_UPDATE_TEST_PUBKEYS";

/// The keys this build trusts, current first.
pub fn trusted(warnings: &mut dyn Write) -> Result<Vec<PublicKey>, Failure> {
    #[cfg(debug_assertions)]
    if let Some(list) = std::env::var_os(TEST_KEYS_VARIABLE) {
        let _ = writeln!(
            warnings,
            "kori-update: debug build trusting the keys in {TEST_KEYS_VARIABLE} instead of its own"
        );
        let mut keys = Vec::new();
        for path in std::env::split_paths(&list) {
            let text = std::fs::read_to_string(&path).map_err(|_| Failure::KeyUnreadable)?;
            keys.push(PublicKey::decode(&text).map_err(|_| Failure::KeyUnreadable)?);
        }
        return Ok(keys);
    }
    let _ = warnings;
    COMPILED_KEYS
        .iter()
        .map(|(_, text)| PublicKey::decode(text).map_err(|_| Failure::KeyUnreadable))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_compiled_key_decodes() {
        assert!(!COMPILED_KEYS.is_empty());
        for (slot, text) in COMPILED_KEYS {
            assert!(
                PublicKey::decode(text).is_ok(),
                "{slot} key does not decode"
            );
        }
    }

    /// The build compiles in exactly what `packaging/keys/` holds: the current
    /// key always, the `-next` key when its file is there.
    #[test]
    fn compiled_keys_are_the_files_in_packaging_keys() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/keys");
        let mut expected = vec![(
            "current",
            std::fs::read_to_string(dir.join("kori-release.pub")).unwrap(),
        )];
        if let Ok(next) = std::fs::read_to_string(dir.join("kori-release-next.pub")) {
            expected.push(("next", next));
        }
        let compiled: Vec<(&str, String)> = COMPILED_KEYS
            .iter()
            .map(|(slot, text)| (*slot, (*text).to_owned()))
            .collect();
        assert_eq!(compiled, expected);
    }
}
