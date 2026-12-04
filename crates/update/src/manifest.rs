// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Decides whether a release manifest can be trusted.
//!
//! A release publishes `SHA256SUMS`, which lists the digest of every artifact,
//! and `SHA256SUMS.minisig`, a minisign signature over it whose trusted comment
//! is `kori <version>`. minisign signs that comment with a second signature, so
//! the version read here is as authenticated as the digests are. Nothing else
//! about a release is believed: not a tag name, not an API field, not a file
//! name, which is checked against the signed version rather than read for it.

use std::io::Read;
use std::path::Path;

use minisign_verify::{Error as SignatureError, PublicKey, Signature};
use semver::Version;

use crate::event::{Failure, Refusal};

/// The cap on `SHA256SUMS`, its signature and the release notes. A real
/// manifest is a few hundred bytes; the cap is Paneflow's for signatures.
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

/// The name of the signed manifest in a release.
pub const SUMS: &str = "SHA256SUMS";
/// The name of its signature.
pub const SIGNATURE: &str = "SHA256SUMS.minisig";
/// The release notes, the one listed file whose name carries no version.
pub const NOTES: &str = "RELEASE-NOTES.md";

/// One line of a verified manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The file name, with the `./` prefix `sha256sum ./*` writes removed.
    pub name: String,
    /// The lowercase hexadecimal SHA-256 the manifest states.
    pub sha256: String,
}

/// A manifest whose signature, comment and file names all verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub entries: Vec<Entry>,
}

/// Verifies `sums` against `signature` with any of `keys`.
pub fn verify(sums: &[u8], signature: &[u8], keys: &[PublicKey]) -> Result<Release, Refusal> {
    if sums.len() as u64 > MAX_MANIFEST_BYTES || signature.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(Refusal::TooLarge);
    }
    let signature = std::str::from_utf8(signature).map_err(|_| Refusal::BadSignature)?;
    let signature = Signature::decode(signature).map_err(|_| Refusal::BadSignature)?;

    check_signature(sums, &signature, keys)?;
    let version = signed_version(signature.trusted_comment())?;
    let entries = parse(sums)?;
    for entry in &entries {
        check_name(&entry.name, &version)?;
    }
    Ok(Release { version, entries })
}

/// Reads and verifies the two manifest files from a directory, the way the
/// release pipeline hands them over.
pub fn verify_dir(dir: &Path, keys: &[PublicKey]) -> Result<Release, Outcome> {
    let sums = read_capped(&dir.join(SUMS))?;
    let signature = read_capped(&dir.join(SIGNATURE))?;
    verify(&sums, &signature, keys).map_err(Outcome::Refused)
}

/// Why `verify_dir` produced no release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Refused(Refusal),
    Failed(Failure),
}

/// Reads a file only when it fits under the cap, without reading more than
/// one byte past it: an oversized file is refused, never parsed.
fn read_capped(path: &Path) -> Result<Vec<u8>, Outcome> {
    let file = std::fs::File::open(path).map_err(|_| Outcome::Failed(Failure::MissingFile))?;
    let mut bytes = Vec::new();
    file.take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Outcome::Failed(Failure::MissingFile))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(Outcome::Refused(Refusal::TooLarge));
    }
    Ok(bytes)
}

fn check_signature(sums: &[u8], signature: &Signature, keys: &[PublicKey]) -> Result<(), Refusal> {
    for key in keys {
        // `allow_legacy` false: a legacy signature hashes nothing first, and
        // minisign 0.12 never writes one unless asked with `-l`.
        match key.verify(sums, signature, false) {
            Ok(()) => return Ok(()),
            Err(SignatureError::UnexpectedKeyId) => continue,
            Err(SignatureError::UnexpectedAlgorithm) => return Err(Refusal::LegacySignature),
            Err(_) => return Err(Refusal::BadSignature),
        }
    }
    Err(Refusal::UnknownKey)
}

/// The version in a trusted comment of exactly `kori <semver>`.
fn signed_version(comment: &str) -> Result<Version, Refusal> {
    let text = comment.strip_prefix("kori ").ok_or(Refusal::BadComment)?;
    let version = Version::parse(text).map_err(|_| Refusal::BadComment)?;
    // `Version::parse` is already strict (no `v`, no spaces), and this holds
    // the comment to the one spelling a version prints as.
    if version.to_string() != text {
        return Err(Refusal::BadComment);
    }
    Ok(version)
}

fn parse(sums: &[u8]) -> Result<Vec<Entry>, Refusal> {
    let text = std::str::from_utf8(sums).map_err(|_| Refusal::BadManifest)?;
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines() {
        let (digest, rest) = line.split_at_checked(64).ok_or(Refusal::BadManifest)?;
        if !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Refusal::BadManifest);
        }
        // `sha256sum` writes two spaces in text mode and ` *` in binary mode.
        let name = rest
            .strip_prefix("  ")
            .or_else(|| rest.strip_prefix(" *"))
            .ok_or(Refusal::BadManifest)?;
        let name = name.strip_prefix("./").unwrap_or(name);
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains('/')
            || name.contains('\0')
            || entries.iter().any(|entry| entry.name == name)
        {
            return Err(Refusal::BadManifest);
        }
        entries.push(Entry {
            name: name.to_owned(),
            sha256: digest.to_owned(),
        });
    }
    if entries.is_empty() {
        return Err(Refusal::BadManifest);
    }
    Ok(entries)
}

/// Holds a file name to the signed version. A name starting with `kori-` or
/// `kori_` is an artifact and must be one of the three the release builds for
/// exactly this version; the notes are the one other name allowed.
fn check_name(name: &str, version: &Version) -> Result<(), Refusal> {
    if name == NOTES {
        return Ok(());
    }
    if !(name.starts_with("kori-") || name.starts_with("kori_")) {
        return Err(Refusal::BadManifest);
    }
    let v = version.to_string();
    let tarball = name == format!("kori-{v}-x86_64-linux.tar.gz");
    let deb = name
        .strip_prefix(&format!("kori_{v}-"))
        .and_then(|rest| rest.strip_suffix("_amd64.deb"))
        .is_some_and(is_release_number);
    let rpm = name
        .strip_prefix(&format!("kori-{v}-"))
        .and_then(|rest| rest.strip_suffix(".x86_64.rpm"))
        .is_some_and(is_release_number);
    if tarball || deb || rpm {
        Ok(())
    } else {
        Err(Refusal::VersionMismatch)
    }
}

/// The package release number nfpm appends (`release: "1"`).
fn is_release_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_comment_must_be_exactly_kori_and_a_version() {
        assert_eq!(signed_version("kori 1.2.3"), Ok(v("1.2.3")));
        assert_eq!(signed_version("kori 1.2.3-rc.1"), Ok(v("1.2.3-rc.1")));
        for bad in [
            "kori v1.2.3",
            "kori  1.2.3",
            "kori 1.2.3 ",
            "Kori 1.2.3",
            "kori 1.2",
            "kori 01.2.3",
            "timestamp:1 file:SHA256SUMS",
            "",
        ] {
            assert_eq!(signed_version(bad), Err(Refusal::BadComment), "{bad:?}");
        }
    }

    #[test]
    fn manifest_lines_parse_in_both_sha256sum_modes() {
        let digest = "a".repeat(64);
        let text =
            format!("{digest}  ./kori-1.2.3-x86_64-linux.tar.gz\n{digest} *RELEASE-NOTES.md\n");
        let entries = parse(text.as_bytes()).unwrap();
        assert_eq!(entries[0].name, "kori-1.2.3-x86_64-linux.tar.gz");
        assert_eq!(entries[1].name, "RELEASE-NOTES.md");
    }

    #[test]
    fn malformed_manifests_are_refused() {
        let digest = "a".repeat(64);
        for bad in [
            String::new(),
            format!("{}  kori.tar.gz", "A".repeat(64)),
            format!("{digest} kori.tar.gz"),
            format!("{digest}  ../kori.tar.gz"),
            format!("{digest}  dir/kori.tar.gz"),
            format!("{digest}  ./"),
            format!("{digest}  a\n{digest}  a"),
        ] {
            assert_eq!(parse(bad.as_bytes()), Err(Refusal::BadManifest), "{bad:?}");
        }
    }

    #[test]
    fn file_names_must_carry_the_signed_version() {
        let version = v("1.2.3");
        for good in [
            "kori-1.2.3-x86_64-linux.tar.gz",
            "kori_1.2.3-1_amd64.deb",
            "kori-1.2.3-1.x86_64.rpm",
            "RELEASE-NOTES.md",
        ] {
            assert_eq!(check_name(good, &version), Ok(()), "{good}");
        }
        for mismatched in [
            "kori-1.2.4-x86_64-linux.tar.gz",
            "kori_1.2.2-1_amd64.deb",
            "kori-1.2.3-rc.1-1.x86_64.rpm",
            "kori-1.2.3-x86_64-linux.tar.gz.extra",
            "kori_1.2.3-_amd64.deb",
        ] {
            assert_eq!(
                check_name(mismatched, &version),
                Err(Refusal::VersionMismatch),
                "{mismatched}"
            );
        }
        assert_eq!(check_name("evil.sh", &version), Err(Refusal::BadManifest));
    }

    #[test]
    fn oversized_inputs_are_refused_before_decoding() {
        let big = vec![b'a'; MAX_MANIFEST_BYTES as usize + 1];
        assert_eq!(verify(&big, b"x", &[]), Err(Refusal::TooLarge));
        assert_eq!(verify(b"x", &big, &[]), Err(Refusal::TooLarge));
    }
}
