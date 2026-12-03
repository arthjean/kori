// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The product name, built from blocks.
//!
//! The construction is Mistral's logo's: square blocks on a five-row grid,
//! stems one block wide, a foot three wide under each, and every row of the
//! grid in its own color, so the ramp runs across the letters rather than
//! along them. The letters themselves are drawn here for this name, and the
//! colors are [`color::WORDMARK`], so nothing of that identity but the method
//! is reused.
//!
//! Drawn as quads rather than set in a font: no typeface file to ship or
//! license, and a block a whole number of pixels wide lands on the device grid
//! at every integer scale.

use gpui::{Div, div, prelude::*, px};

use crate::theme::{PRODUCT_NAME, WORDMARK_BLOCK, color};

/// Rows of the grid, one color each.
const ROWS: usize = 5;
/// Blank columns between two letters.
const TRACKING: usize = 1;

/// One letter: its five rows, `#` for a block.
type Glyph = [&'static str; ROWS];

/// The blocks of each letter [`PRODUCT_NAME`] is spelled with.
const GLYPHS: [(char, Glyph); 4] = [
    ('K', [".#..#.", ".#.#..", ".##...", ".#.#..", "###.##"]),
    ('O', [".###.", "#...#", "#...#", "#...#", ".###."]),
    ('R', ["####.", ".#..#", ".###.", ".#.#.", "###.##"]),
    ('I', ["###", ".#.", ".#.", ".#.", "###"]),
];

fn glyph(letter: char) -> Option<&'static Glyph> {
    GLYPHS
        .iter()
        .find(|(name, _)| *name == letter)
        .map(|(_, glyph)| glyph)
}

/// The glyphs of [`PRODUCT_NAME`], in order. A letter with no glyph is left
/// out rather than drawn as a gap, and a test holds the name to the set.
fn letters() -> impl Iterator<Item = &'static Glyph> {
    PRODUCT_NAME
        .chars()
        .filter_map(|letter| glyph(letter.to_ascii_uppercase()))
}

/// A horizontal run of blocks, in grid units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Run {
    row: usize,
    column: usize,
    length: usize,
}

/// Every run of the word, left to right, and the word's width in columns.
///
/// A run rather than a block per quad: adjacent blocks of one row share a
/// color, so one quad paints them with no seam between them at a fractional
/// scale, and the word costs a few dozen quads instead of a hundred.
fn runs() -> (Vec<Run>, usize) {
    let mut runs = Vec::new();
    let mut origin = 0;
    for (index, letter) in letters().enumerate() {
        if index > 0 {
            origin += TRACKING;
        }
        let width = letter.iter().map(|row| row.len()).max().unwrap_or(0);
        for (row, cells) in letter.iter().enumerate() {
            let mut start = None;
            for (column, cell) in cells.chars().chain(std::iter::once('.')).enumerate() {
                match (cell == '#', start) {
                    (true, None) => start = Some(column),
                    (false, Some(first)) => {
                        runs.push(Run {
                            row,
                            column: origin + first,
                            length: column - first,
                        });
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        origin += width;
    }
    (runs, origin)
}

/// The wordmark, [`WORDMARK_BLOCK`] to a grid unit.
///
/// Laid out an even number of pixels tall, one more than the grid, so a band
/// of even height centers it on a whole pixel rather than splitting every
/// block edge across two.
pub fn wordmark() -> Div {
    let (runs, columns) = runs();
    let block = WORDMARK_BLOCK;
    let height = block * ROWS as f32;
    let laid = height + px((f32::from(height) % 2.0).ceil());
    div()
        .relative()
        .flex_none()
        .w(block * columns as f32)
        .h(laid)
        .debug_selector(|| "wordmark".into())
        .children(runs.into_iter().map(|run| {
            div()
                .absolute()
                .left(block * run.column as f32)
                .top(block * run.row as f32)
                .w(block * run.length as f32)
                .h(block)
                .bg(color::WORDMARK[run.row].hsla())
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_of_the_name_has_its_blocks() {
        for letter in PRODUCT_NAME.chars() {
            assert!(
                glyph(letter.to_ascii_uppercase()).is_some(),
                "no glyph for {letter:?}"
            );
        }
        assert_eq!(letters().count(), PRODUCT_NAME.chars().count());
    }

    #[test]
    fn every_glyph_is_drawn_in_blocks_and_nothing_else() {
        for (name, rows) in &GLYPHS {
            for row in rows {
                assert!(
                    row.chars().all(|cell| cell == '#' || cell == '.'),
                    "{name}: {row:?}"
                );
            }
        }
    }

    #[test]
    fn runs_cover_every_block_once_and_stay_inside_the_word() {
        let (runs, columns) = runs();
        let blocks: usize = letters()
            .flat_map(|rows| rows.iter())
            .map(|row| row.matches('#').count())
            .sum();
        assert_eq!(runs.iter().map(|run| run.length).sum::<usize>(), blocks);
        assert!(runs.iter().all(|run| run.column + run.length <= columns));
        // K, O, R and I with a blank column between each.
        assert_eq!(columns, 6 + 5 + 6 + 3 + TRACKING * 3);
    }
}
