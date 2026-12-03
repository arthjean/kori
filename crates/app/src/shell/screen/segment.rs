// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! A segmented switch: a short list of mutually exclusive choices, all in view.
//!
//! Every choice the Cooling and Lighting screens offer among two to five named
//! values is one of these, so the pump and fan switch, a channel's mode, an
//! effect's speed and the panel's mode read and operate alike. They used to be
//! selects, which hid every value but the current one behind a press and gave
//! an agent reading the screen one word where there were five.
//!
//! One stop per segment, Enter or Space to choose, the same as a button. A
//! segment that cannot be chosen keeps its place and its name, and carries no
//! handler: GPUI has no disabled semantics of its own, so a refusal is real only
//! when nothing is attached.

use gpui::{AnyElement, Div, SharedString, Stateful, div, prelude::*};

use crate::components::{focus_ring, surface};
use crate::theme::{RADIUS, SEGMENT_HEIGHT, SEGMENT_INSET, color, space, text};

/// The track the segments sit in.
pub(crate) fn segmented(segments: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    div()
        .flex()
        .flex_none()
        .h(SEGMENT_HEIGHT)
        .p(SEGMENT_INSET)
        .gap(SEGMENT_INSET)
        .rounded(RADIUS)
        .bg(color::CONTROL.hsla())
        .children(segments)
}

/// One choice of a [`segmented`] switch.
///
/// `id` is the element id, stable across renders, which is also what names the
/// choice to anything driving the window. `lead` is drawn before the label: a
/// glyph or a color mark. The caller attaches the click handler, and only when
/// `enabled`.
pub(crate) fn segment(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    lead: Option<AnyElement>,
    chosen: bool,
    enabled: bool,
    tab_index: isize,
) -> Stateful<Div> {
    let id = id.into();
    let ink = match (chosen, enabled) {
        (true, true) => color::TEXT.hsla(),
        (false, true) => color::TEXT_MUTED.hsla(),
        (true, false) => color::TEXT_MUTED.hsla(),
        (false, false) => color::TEXT_DISABLED.hsla(),
    };
    let element = surface::skin(
        div().id(id.clone()),
        SharedString::from(format!("{id}-skin")),
        RADIUS - SEGMENT_INSET,
        chosen.then(|| color::CONTROL_HOVER.hsla()),
        (!chosen && enabled).then(|| color::TEXT.alpha(color::WASH_HOVER)),
    )
    .flex()
    .items_center()
    .justify_center()
    .gap(space::XS)
    .h_full()
    .px(space::MD)
    .rounded(RADIUS - SEGMENT_INSET)
    .text_size(text::BODY)
    .font_weight(gpui::FontWeight::MEDIUM)
    .text_color(ink)
    .whitespace_nowrap()
    .children(lead.map(|lead| div().relative().flex().child(lead)))
    .child(div().relative().child(label.into()));
    let element = if enabled {
        element.cursor_pointer().tab_index(tab_index).tab_stop(true)
    } else {
        element
    };
    focus_ring(element, enabled)
}
