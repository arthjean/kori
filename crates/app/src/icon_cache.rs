// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Removes an icon index that hides the window's icon.
//!
//! Up to 0.2.0 the tarball installer wrote `icon-theme.cache` into the user's
//! hicolor theme. That index outlives the files it lists: after the tarball
//! install was replaced with a package, it still listed `kori`, so GTK and
//! GNOME Shell returned a file that no longer existed and never reached the
//! package's icon under `/usr/share`. The desktop showed no icon at all.
//!
//! The package's install script runs as root and stays out of home
//! directories, so the window repairs this itself, as the user. It removes the
//! index only when the index lists an icon file for `kori` that does not exist.
//! Anything else (an index that is valid, that never mentions `kori`, or that
//! cannot be read) is left alone. Removing it costs only speed: a theme
//! directory with no index is read directly, so the other icons it held still
//! resolve.

use std::io;
use std::path::{Path, PathBuf};

/// The file GTK reads instead of scanning a theme directory.
pub const CACHE_FILE: &str = "icon-theme.cache";

/// The user's hicolor themes an installer under `~/.local` writes to.
pub fn user_themes_from_env() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    let mut themes = Vec::new();
    for data in [data_home, home.map(|home| home.join(".local/share"))]
        .into_iter()
        .flatten()
    {
        let theme = data.join("icons/hicolor");
        if !themes.contains(&theme) {
            themes.push(theme);
        }
    }
    themes
}

/// Removes `theme`'s index when it lists a file for `icon` that is missing.
/// Returns the path removed, if any.
pub fn repair(theme: &Path, icon: &str) -> io::Result<Option<PathBuf>> {
    let cache = theme.join(CACHE_FILE);
    let bytes = match std::fs::read(&cache) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(listed) = listed_files(&bytes, icon) else {
        return Ok(None);
    };
    // `exists` follows links, so a link the tarball left pointing into a
    // removed install counts as missing, which is what GTK finds too.
    if listed.iter().all(|file| theme.join(file).exists()) {
        return Ok(None);
    }
    std::fs::remove_file(&cache)?;
    Ok(Some(cache))
}

/// Every file `cache` lists for `icon`, relative to the theme. `None` when the
/// index is not one this reads or does not mention the icon.
///
/// The format is GTK's (`gtk/gtkiconcache.c`), big-endian: a header naming a
/// hash table and a directory list, each bucket a chain of icons, each icon a
/// name and a list of images, each image a directory index and the suffixes it
/// exists with. Every bucket is walked rather than the icon's own, so the
/// answer does not depend on reproducing GTK's hash.
fn listed_files(cache: &[u8], icon: &str) -> Option<Vec<PathBuf>> {
    const MAJOR_VERSION: u16 = 1;
    const SUFFIXES: [(u16, &str); 4] = [(1, "xpm"), (2, "svg"), (4, "png"), (8, "icon")];
    const END: u32 = u32::MAX;

    let reader = Reader(cache);
    if reader.u16(0)? != MAJOR_VERSION {
        return None;
    }
    let hash = reader.u32(4)?;
    let directories = reader.u32(8)?;
    let buckets = reader.u32(hash)?;

    // A chain that loops would never end; no well-formed index holds more
    // icons than it has bytes.
    let mut budget = cache.len();
    let mut files = Vec::new();
    for bucket in 0..buckets {
        let mut entry = reader.u32(reader.offset(hash, 4 + 4 * bucket)?)?;
        while entry != END {
            budget = budget.checked_sub(1)?;
            if reader.string(reader.u32(reader.offset(entry, 4)?)?)? == icon.as_bytes() {
                let images = reader.u32(reader.offset(entry, 8)?)?;
                for image in 0..reader.u32(images)? {
                    let at = reader.offset(images, 4 + 8 * image)?;
                    let directory = u32::from(reader.u16(at)?);
                    let flags = reader.u16(reader.offset(at, 2)?)?;
                    let name = reader.u32(reader.offset(directories, 4 + 4 * directory)?)?;
                    let directory = std::str::from_utf8(reader.string(name)?).ok()?;
                    for (flag, suffix) in SUFFIXES {
                        if flags & flag != 0 {
                            files.push(Path::new(directory).join(format!("{icon}.{suffix}")));
                        }
                    }
                }
            }
            entry = reader.u32(entry)?;
        }
    }
    (!files.is_empty()).then_some(files)
}

/// Bounds-checked big-endian reads: an index cut short or pointing outside
/// itself reads as `None`, never as a panic.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn offset(&self, base: u32, add: u32) -> Option<u32> {
        base.checked_add(add)
    }

    fn bytes<const N: usize>(&self, at: u32) -> Option<[u8; N]> {
        let at = usize::try_from(at).ok()?;
        self.0.get(at..at.checked_add(N)?)?.try_into().ok()
    }

    fn u16(&self, at: u32) -> Option<u16> {
        self.bytes(at).map(u16::from_be_bytes)
    }

    fn u32(&self, at: u32) -> Option<u32> {
        self.bytes(at).map(u32::from_be_bytes)
    }

    fn string(&self, at: u32) -> Option<&[u8]> {
        let rest = self.0.get(usize::try_from(at).ok()?..)?;
        let end = rest.iter().position(|byte| *byte == 0)?;
        rest.get(..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: u16 = 2;
    const PNG: u16 = 4;

    /// An index in GTK's layout: `icons` names each icon with the directories
    /// (by index) and suffix flags it is listed with, spread over `buckets`.
    fn index(directories: &[&str], icons: &[(&str, &[(u16, u16)])], buckets: u32) -> Vec<u8> {
        let mut out = vec![0; 12];
        out[0..2].copy_from_slice(&1u16.to_be_bytes());
        let put = |out: &mut Vec<u8>, at: usize, value: u32| {
            out[at..at + 4].copy_from_slice(&value.to_be_bytes());
        };
        let string = |out: &mut Vec<u8>, text: &str| {
            let at = out.len() as u32;
            out.extend_from_slice(text.as_bytes());
            out.push(0);
            at
        };

        let names: Vec<u32> = directories
            .iter()
            .map(|dir| string(&mut out, dir))
            .collect();
        let list = out.len();
        put(&mut out, 8, list as u32);
        out.extend_from_slice(&(directories.len() as u32).to_be_bytes());
        for name in names {
            out.extend_from_slice(&name.to_be_bytes());
        }

        let hash = out.len();
        put(&mut out, 4, hash as u32);
        out.extend_from_slice(&buckets.to_be_bytes());
        out.extend(std::iter::repeat_n(0xff, 4 * buckets as usize));

        for (position, (icon, images)) in icons.iter().enumerate() {
            let name = string(&mut out, icon);
            let image_list = out.len() as u32;
            out.extend_from_slice(&(images.len() as u32).to_be_bytes());
            for (directory, flags) in *images {
                out.extend_from_slice(&directory.to_be_bytes());
                out.extend_from_slice(&flags.to_be_bytes());
                out.extend_from_slice(&0u32.to_be_bytes());
            }
            // Pushed onto the front of its bucket's chain.
            let slot = hash + 4 + 4 * (position % buckets as usize);
            let next = u32::from_be_bytes(out[slot..slot + 4].try_into().unwrap());
            let entry = out.len() as u32;
            out.extend_from_slice(&next.to_be_bytes());
            out.extend_from_slice(&name.to_be_bytes());
            out.extend_from_slice(&image_list.to_be_bytes());
            put(&mut out, slot, entry);
        }
        out
    }

    /// A theme holding `index` as its cache and `files` as icon files.
    fn theme(index: &[u8], files: &[&str]) -> tempdir::Dir {
        let dir = tempdir::Dir::new();
        std::fs::write(dir.path().join(CACHE_FILE), index).unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"<svg/>").unwrap();
        }
        dir
    }

    fn left_behind() -> Vec<u8> {
        index(
            &["scalable/apps", "48x48/apps"],
            &[("other", &[(1, PNG)]), ("kori", &[(0, SVG)])],
            3,
        )
    }

    #[test]
    fn an_index_listing_a_missing_icon_is_removed() {
        let theme = theme(&left_behind(), &["48x48/apps/other.png"]);
        let removed = repair(theme.path(), "kori").unwrap();
        assert_eq!(removed, Some(theme.path().join(CACHE_FILE)));
        assert!(!theme.path().join(CACHE_FILE).exists());
    }

    #[test]
    fn a_link_into_a_removed_install_counts_as_missing() {
        let theme = theme(&left_behind(), &[]);
        let apps = theme.path().join("scalable/apps");
        std::fs::create_dir_all(&apps).unwrap();
        std::os::unix::fs::symlink("../../../lib/kori/current/kori.svg", apps.join("kori.svg"))
            .unwrap();
        assert!(repair(theme.path(), "kori").unwrap().is_some());
    }

    #[test]
    fn a_valid_index_is_kept() {
        let theme = theme(&left_behind(), &["scalable/apps/kori.svg"]);
        assert_eq!(repair(theme.path(), "kori").unwrap(), None);
        assert!(theme.path().join(CACHE_FILE).exists());
    }

    #[test]
    fn an_index_that_never_mentions_kori_is_kept() {
        let others = index(
            &["scalable/apps"],
            &[("korigami", &[(0, SVG)]), ("akori", &[(0, SVG)])],
            2,
        );
        let theme = theme(&others, &[]);
        assert_eq!(repair(theme.path(), "kori").unwrap(), None);
        assert!(theme.path().join(CACHE_FILE).exists());
    }

    #[test]
    fn an_index_this_cannot_read_is_kept() {
        let whole = left_behind();
        for cut in [0, 6, 20, whole.len() - 9] {
            let theme = theme(&whole[..cut], &[]);
            assert_eq!(repair(theme.path(), "kori").unwrap(), None, "cut at {cut}");
        }
        let mut looping = index(&["scalable/apps"], &[("other", &[(0, SVG)])], 1);
        let hash = u32::from_be_bytes(looping[4..8].try_into().unwrap()) as usize;
        let entry: [u8; 4] = looping[hash + 4..hash + 8].try_into().unwrap();
        let at = u32::from_be_bytes(entry) as usize;
        looping[at..at + 4].copy_from_slice(&entry);
        assert_eq!(listed_files(&looping, "kori"), None);
    }

    #[test]
    fn a_theme_with_no_index_is_left_alone() {
        let dir = tempdir::Dir::new();
        assert_eq!(repair(dir.path(), "kori").unwrap(), None);
    }

    #[test]
    fn every_suffix_listed_is_checked() {
        let both = index(&["scalable/apps"], &[("kori", &[(0, SVG | PNG)])], 1);
        let theme = theme(&both, &["scalable/apps/kori.svg"]);
        assert!(repair(theme.path(), "kori").unwrap().is_some());
    }

    /// A directory removed when the test ends.
    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU32, Ordering};

        pub struct Dir(PathBuf);

        impl Dir {
            pub fn new() -> Self {
                static NEXT: AtomicU32 = AtomicU32::new(0);
                let path = std::env::temp_dir().join(format!(
                    "kori-icon-cache-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }

            pub fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
