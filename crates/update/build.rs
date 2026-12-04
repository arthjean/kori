// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Compiles the release signing keys into `kori-update`.
//!
//! The keys come from `packaging/keys/` in the repository, so a source build
//! verifies releases exactly like a packaged one, and no build can exist without
//! a key: the current key is required and its absence stops the build here. The
//! `-next` key is optional and is how a rotation ships (see `docs/releasing.md`):
//! a release carrying both keeps accepting the old signature while the next
//! releases are signed with the new one.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const CURRENT: &str = "kori-release.pub";
const NEXT: &str = "kori-release-next.pub";

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let keys = manifest_dir.join("../../packaging/keys");
    // A directory here makes Cargo rerun the script when a file inside it is
    // added, removed or changed, which is how dropping in the `-next` key takes
    // effect without a clean build.
    println!("cargo::rerun-if-changed={}", keys.display());

    let current = keys.join(CURRENT);
    if !current.is_file() {
        println!(
            "cargo::error=kori-update needs the release public key at {}; \
             docs/releasing.md explains how it is generated",
            current.display()
        );
        return;
    }

    let mut generated = String::from("/// The release keys compiled in, current first.\n");
    generated.push_str("pub const COMPILED_KEYS: &[(&str, &str)] = &[\n");
    push_key(&mut generated, "current", &current);
    let next = keys.join(NEXT);
    if next.is_file() {
        push_key(&mut generated, "next", &next);
    }
    generated.push_str("];\n");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("keys.rs");
    if let Err(error) = std::fs::write(&out, generated) {
        println!("cargo::error=could not write {}: {error}", out.display());
    }
}

fn push_key(generated: &mut String, slot: &str, path: &Path) {
    // `include_str!` rather than the bytes read here, so the compiler itself
    // records the file as an input of the crate.
    let _ = writeln!(
        generated,
        "    ({slot:?}, include_str!({:?})),",
        path.display().to_string()
    );
}
