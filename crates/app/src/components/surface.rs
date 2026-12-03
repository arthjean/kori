// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The fills every card, menu, row and button is drawn with.
//!
//! Paneflow's Classic interface style rounds every surface with a circular
//! corner, so a fill is a plain rounded quad. What this module keeps is where
//! that fill sits: laid under the element's content as an absolute child, so
//! it stays inside the focus ring a control reserves around itself, and so a
//! hover fill can be revealed without taking the element's own `hover` style.

use gpui::{Div, Hsla, Pixels, SharedString, Stateful, div, prelude::*};

/// A fill of `color` in the shape of the element it is laid in.
///
/// Absolute and first among its parent's children, so everything the parent
/// holds paints over it. The parent has to be `relative`.
pub fn fill(radius: Pixels, color: Hsla) -> Div {
    div().absolute().inset_0().rounded(radius).bg(color)
}

/// A hairline of `color` along the same outline.
pub fn border(radius: Pixels, width: Pixels, color: Hsla) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .border(width)
        .border_color(color)
}

/// Give an element a resting fill and a fill under the pointer.
///
/// Paneflow's `squircle_skin`, in the Classic shape. The hover layer is always
/// laid out and only made visible while the group is hovered, so the element's
/// own `hover` style stays free: GPUI asserts it is set once, and a skin that
/// took it would make every caller choose between a lit row and a lit label.
///
/// Must be called before the element gets its content, so the fills paint
/// under it.
pub fn skin(
    element: Stateful<Div>,
    group: impl Into<SharedString>,
    radius: Pixels,
    resting: Option<Hsla>,
    hovered: Option<Hsla>,
) -> Stateful<Div> {
    skin_reaching(element, group, radius, Pixels::ZERO, resting, hovered)
}

/// [`skin`], with fills that reach over the focus ring the element reserves
/// inside its own outline, so the lit shape is the whole element.
///
/// For rows set edge to edge, Paneflow's rail rows: a ring reserved around
/// each one would add its width twice to the gap between two lit rows, and a
/// ring reserved inside with the fill kept within it shrinks every row by the
/// same amount. Here the ring is drawn over the fill when it shows, and `radius`
/// is the element's own.
pub fn skin_to_edge(
    element: Stateful<Div>,
    group: impl Into<SharedString>,
    radius: Pixels,
    ring: Pixels,
    resting: Option<Hsla>,
    hovered: Option<Hsla>,
) -> Stateful<Div> {
    skin_reaching(element, group, radius, ring, resting, hovered)
}

fn skin_reaching(
    element: Stateful<Div>,
    group: impl Into<SharedString>,
    radius: Pixels,
    reach: Pixels,
    resting: Option<Hsla>,
    hovered: Option<Hsla>,
) -> Stateful<Div> {
    let group: SharedString = group.into();
    let mut element = element.relative().group(group.clone());
    if let Some(resting) = resting {
        element = element.child(fill_reaching(radius, reach, resting));
    }
    if let Some(hovered) = hovered {
        element = element.child(
            fill_reaching(radius, reach, hovered)
                .invisible()
                .group_hover(group, |style| style.visible()),
        );
    }
    element
}

/// [`fill`], grown by `reach` past the parent's padding box on every side.
fn fill_reaching(radius: Pixels, reach: Pixels, color: Hsla) -> Div {
    div()
        .absolute()
        .top(-reach)
        .right(-reach)
        .bottom(-reach)
        .left(-reach)
        .rounded(radius)
        .bg(color)
}
