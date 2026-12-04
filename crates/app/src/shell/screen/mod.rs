// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The four destinations, and the vocabulary they share.
//!
//! One module per screen, each holding the state that screen owns and the
//! `impl Shell` block that draws it. The shell itself keeps the frame: the
//! rail, the window chrome, the focus model and the one write schedule every
//! screen queues into.
//!
//! What lives here is what more than one screen needs: the surfaces a screen is
//! laid out on, the menu skin every popover wears, which rows each screen has
//! open, and the select that is the only control all four use.

use std::rc::Rc;

use gpui::{Div, SharedString, Stateful, div, prelude::*, px};

use kori_core::profile::{CURVE_NODE_COUNT, Channel};

use crate::assets::Icon;
use crate::components::{
    ControlState, Select, SelectOption, focus_visible, hairline, icon, panel_surface, surface,
};
use crate::display::DisplayColorField;
use crate::shell::Shell;
use crate::theme::TypeSize;
use crate::theme::{
    BLOCK_GAP, FOCUS_RING, MENU_CHECK_SIZE, MENU_MAX_HEIGHT, MENU_MAX_WIDTH, MENU_MIN_WIDTH,
    MENU_OFFSET, MENU_PADDING, MENU_RADIUS, MENU_ROW_GAP, MENU_ROW_HEIGHT, MENU_ROW_INSET,
    MENU_ROW_RADIUS, SETTING_ROW_PADDING_X, SETTING_ROW_PADDING_Y, TEXT_INSET, color, space, text,
};
use gpui::Context;
use keyed::Keyed;
use tab::MENU_TAB_BASE;

pub mod channel;
pub mod cooling;
pub mod drag;
pub mod keyed;
pub mod lighting;
pub mod monitoring;
pub mod panel;
pub mod row;
pub mod segment;
pub mod settings;
pub mod swatch;
pub mod tab;
pub mod write;

/// Which popover, if any, is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Popover {
    /// The palette anchored to one of the panel's color chips.
    Swatches { field: DisplayColorField },
    /// An option list anchored to one select.
    Options { select: SelectId },
}

/// Which select a control and the list it opens are.
///
/// Typed rather than a string built at each call site. The popover is keyed on
/// this, and the swatch popover next door was already typed on [`ColorPicker`]
/// while this one compared a `SharedString` the caller spelled by hand: a
/// mismatch between the id given to the control and the id compared against the
/// open popover is invisible, because the list simply never opens.
///
/// It carries the caption rule too. Whether a select shows its name is a
/// property of which select it is rather than a flag threaded through the
/// builder: the two that sit on a device row are named by the row they are on,
/// and every other one names itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectId {
    Profile,
    /// One of the panel's reading slots, by index.
    LcdMetric(usize),
}

impl SelectId {
    /// Stable fragment for the element ids this control and its rows carry.
    pub fn key(self) -> SharedString {
        match self {
            Self::Profile => "profile".into(),
            Self::LcdMetric(slot) => format!("lcd-metric-{}", slot + 1).into(),
        }
    }

    /// What the control is called, which an error message also names.
    ///
    /// Never drawn above the control: every select sits under a caption of the
    /// screen's own, a setting line's title or a field label, so a caption of
    /// its own would say the same thing twice.
    pub fn label(self) -> SharedString {
        match self {
            Self::Profile => "Active profile".into(),
            Self::LcdMetric(slot) => format!("Reading {}", slot + 1).into(),
        }
    }
}

/// Everything one select needs beyond what its [`SelectId`] already says.
///
/// One value rather than six more positional arguments. Four of them were a
/// `Vec`, a `String`, a state and a number, which is exactly the set a call site
/// can reorder without the compiler noticing, and naming them is also what took
/// the builder back inside the argument budget: it carried a
/// `#[allow(clippy::too_many_arguments)]` for nine.
pub(crate) struct SelectField {
    pub(crate) id: SelectId,
    pub(crate) options: Vec<SelectOption>,
    pub(crate) selected: String,
    pub(crate) state: ControlState,
    pub(crate) tab_index: isize,
}

/// Which rows each screen has open, and where the keyboard sits on each plot.
///
/// View state, held by the shell rather than by the editors. It used to be
/// split: the Lighting screen's open rows were a field of `Shell` and the
/// Cooling screen's were inside `CoolingEditor`, alongside the duties that
/// editor writes to hardware and the curve node the keyboard is on. Neither is
/// an edit and neither is ever sent, so the same category of state lived in two
/// layers and one of the editors could not be read as "what this screen would
/// send".
#[derive(Debug, Default)]
pub struct Disclosure {
    /// The channel whose curve the Cooling screen's editor shows, when the
    /// operator has picked one. One plot at a time, switched above it: two
    /// stacked plots made the page twice as tall for a comparison the two
    /// tiles above already make.
    curve: Option<Channel>,
    /// The lighting channel the editor shows, or `None` for every channel
    /// at once, which is where the screen starts: the usual wish is one look
    /// for the whole case, and three identical edits is three chances to miss
    /// one.
    lighting: Option<u8>,
    node: Keyed<Channel, usize>,
}

impl Disclosure {
    /// The curve node the keyboard is on for `channel`.
    ///
    /// One per channel rather than one for the screen: with both rows open, a
    /// shared index would move a node on whichever plot was focused last.
    pub fn node(&self, channel: Channel) -> usize {
        self.node.get(channel).copied().unwrap_or(0)
    }

    pub fn select_node(&mut self, channel: Channel, index: usize) {
        self.node.set(channel, index.min(CURVE_NODE_COUNT - 1));
    }

    /// Move the selection along the curve, staying on the plot.
    pub fn step_node(&mut self, channel: Channel, delta: isize) {
        let next = self.node(channel) as isize + delta;
        self.select_node(
            channel,
            next.clamp(0, CURVE_NODE_COUNT as isize - 1) as usize,
        );
    }

    /// The channel the curve editor shows: the pump until another is picked.
    pub fn curve(&self) -> Channel {
        self.curve.unwrap_or(Channel::Pump)
    }

    /// The channel the lighting editor shows, or `None` for all of them.
    pub fn lighting_focus(&self) -> Option<u8> {
        self.lighting
    }

    pub fn focus_lighting(&mut self, channel: Option<u8>) {
        self.lighting = channel;
    }

    /// Show `channel`'s curve. Each channel keeps the node the keyboard was on,
    /// so switching back and forth does not lose the place on either plot.
    pub fn show_curve(&mut self, channel: Channel) {
        self.curve = Some(channel);
    }
}

/// The standard heading and column of a destination.
///
/// Paneflow's Settings page: a 26-pixel semibold heading over one 13-pixel
/// description in the secondary ink, both inset so they line up with the text
/// of the rows below, then the sections at the kit's section gap. The column
/// itself, its width and its margins, belongs to the shell, which lays every
/// destination in the same one.
fn screen(title: &'static str, subtitle: &'static str) -> Div {
    div().flex().flex_col().gap(BLOCK_GAP).w_full().child(
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .px(TEXT_INSET)
            .child(
                div()
                    .type_size(text::HEADING)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(color::TEXT.hsla())
                    .child(title),
            )
            .child(
                div()
                    .type_size(text::BODY_EMPHASIS)
                    .line_height(text::BODY_LINE)
                    .text_color(color::TEXT_MUTED.hsla())
                    .child(subtitle),
            ),
    )
}
/// A section: its head, and the card under it.
///
/// What every screen stacks. Paneflow's `kit::section`, a head and a card with
/// nothing between them, so a page reads as a list of labeled cards.
fn block(heading: impl IntoElement, card: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .child(heading)
        .child(card)
}
/// A card of setting lines, each separated from the next by a rule.
///
/// Paneflow's `kit::separated`: the rows sit flush in the card and the rule
/// between them runs from edge to edge.
fn setting_card(lines: impl IntoIterator<Item = Div>) -> Div {
    let mut card = panel_surface().p(px(0.0)).gap(px(0.0)).overflow_hidden();
    for (index, line) in lines.into_iter().enumerate() {
        if index > 0 {
            card = card.child(hairline());
        }
        card = card.child(line);
    }
    card
}
/// The title and the lines of a row: `kit::Text`, a 13-pixel medium title over
/// 12-pixel lines in the secondary ink.
fn row_text(title: impl Into<SharedString>, lines: impl IntoIterator<Item = SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.0))
        .child(
            div()
                .type_size(text::BODY_EMPHASIS)
                .line_height(text::ROW_LINE)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(color::TEXT.hsla())
                .child(title.into()),
        )
        .children(lines.into_iter().map(|line| {
            div()
                .type_size(text::BODY)
                .line_height(text::LINE_SM)
                .text_color(color::TEXT_MUTED.hsla())
                .child(line)
        }))
}
/// One setting: what it is on the left, the control that sets it on the right.
///
/// Paneflow's `kit::row`: 16 by 12 of padding, the text taking what the
/// control leaves, the control right-aligned and never squeezed.
fn setting_line(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(space::LG)
        .px(SETTING_ROW_PADDING_X)
        .py(SETTING_ROW_PADDING_Y)
        .child(row_text(title, description))
        .child(div().flex_none().child(control))
}
/// One recorded fact: what it is, and what it says.
///
/// Both sides are taken as `SharedString` rather than as two functions, one for
/// a literal label and one for a built one: the device rows name themselves
/// from the capability record, and a second entry point whose only work was a
/// `to_string` is indirection the caller has to choose between.
///
/// Set as a `kit::row` with no control: the fact names itself in the title and
/// the value reads under it, so a long socket path wraps under its own name
/// instead of squeezing a label column.
fn setting_row(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(space::LG)
        .px(SETTING_ROW_PADDING_X)
        .py(SETTING_ROW_PADDING_Y)
        .child(row_text(label, [value.into()]))
}
/// A list of options: the menu skin plus the width clamp a row of text needs.
///
/// Rows are as wide as the menu, so without the floor a menu of short options
/// would be a sliver and one long option would set the width for every other.
fn option_menu(content: impl IntoElement) -> impl IntoElement {
    popover_surface(menu_surface(content).min_w(MENU_MIN_WIDTH))
}
/// The menu skin: Paneflow's menu contract.
///
/// The lifted menu surface under a circular corner of 8, a one-pixel edge of
/// the text color at 0.10, the menu shadow, and 4 pixels of padding around
/// 28-pixel rows. The skin is painted on the shell and the rows scroll in a list
/// inside it, so a long list scrolls under a corner that stays where it is.
fn menu_surface(content: impl IntoElement) -> Stateful<Div> {
    div()
        .id("popover-surface")
        // The list keeps the presses that land on it. Without this the
        // dismissal layer under it would also hear the press, close the
        // list on the way down, and the option the operator was
        // pressing would be gone before the release reached it.
        .occlude()
        .relative()
        .flex()
        .flex_col()
        .max_w(MENU_MAX_WIDTH)
        .max_h(MENU_MAX_HEIGHT)
        .rounded(MENU_RADIUS)
        .bg(color::MENU.hsla())
        .border_1()
        .border_color(color::TEXT.alpha(0.10))
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.8),
            offset: gpui::point(px(0.0), px(18.0)),
            blur_radius: px(44.0),
            spread_radius: px(-18.0),
        }])
        .child(
            div()
                .id("popover-list")
                .flex()
                .flex_col()
                .min_h_0()
                .gap(MENU_ROW_GAP)
                .p(MENU_PADDING)
                .overflow_y_scroll()
                .child(content),
        )
}
/// Float a built menu over the screen.
///
/// `anchored` is what keeps a menu opened near a window edge fully visible: it
/// repositions itself rather than being clipped. `deferred` paints it above
/// panels laid out after it, so a menu is never covered by its neighbor.
fn popover_surface(menu: Stateful<Div>) -> impl IntoElement {
    gpui::deferred(
        gpui::anchored()
            // Off the control rather than against it. Applied before the snap,
            // so a menu opened near the bottom edge still folds back into the
            // window instead of being pushed out of it by the offset.
            .offset(gpui::point(px(0.0), MENU_OFFSET))
            .snap_to_window_with_margin(px(8.0))
            .child(menu),
    )
    .with_priority(1)
}

impl Shell {
    /// A select plus its popover, placed so it stays inside the window.
    fn select(
        &self,
        field: SelectField,
        cx: &mut Context<Self>,
        on_select: impl Fn(&mut Self, &str, &mut Context<Self>) + 'static,
    ) -> Div {
        let SelectField {
            id,
            options,
            selected,
            state,
            tab_index,
        } = field;
        let key = id.key();
        // GPUI has no disabled semantics of its own: a handler left attached
        // still fires. Withholding it is what makes the refusal real rather
        // than a matter of styling.
        let enabled = state.is_enabled();
        let open = enabled && self.interaction.showing(&Popover::Options { select: id });
        let current = selected.clone();

        let control = Select::new(key.clone(), id.label())
            .label_hidden()
            .options(options.clone())
            .selected(selected)
            .state(state)
            .tab_index(tab_index)
            .render()
            .when(enabled, |this| {
                this.on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_popover(Popover::Options { select: id }, cx)
                }))
            });

        let on_select = Rc::new(on_select);

        div().relative().child(control).when(open, |this| {
            this.child(option_menu(
                div().flex().flex_col().gap(MENU_ROW_GAP).children(
                    options.into_iter().enumerate().map(|(index, option)| {
                        let value = option.value.clone();
                        let chosen = option.value == current;
                        let on_select = Rc::clone(&on_select);
                        // Paneflow's menu row: one wash of the text color at
                        // 0.06 under the pointer, and a check on the chosen
                        // row rather than a fill. A menu that marked its value
                        // with a fill would read as if choosing had already
                        // happened.
                        let row_id = format!("{key}-{}", option.value);
                        surface::skin(
                            div().id(SharedString::from(row_id.clone())),
                            SharedString::from(format!("{row_id}-skin")),
                            MENU_ROW_RADIUS,
                            None,
                            Some(color::TEXT.alpha(color::MENU_HOVER)),
                        )
                        // Its own stop in the reserved menu range. Every row
                        // used to take the trigger's index, which is the
                        // invariant `tab.rs` asserts broken in the one place
                        // its tests do not reach.
                        .tab_index(MENU_TAB_BASE + index as isize)
                        .tab_stop(true)
                        .flex_none()
                        .w_full()
                        .h(MENU_ROW_HEIGHT)
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .px(MENU_ROW_INSET)
                        .rounded(MENU_ROW_RADIUS)
                        .cursor_pointer()
                        .type_size(text::NAV)
                        .text_color(color::TEXT.hsla())
                        .when(focus_visible(), |this| {
                            this.focus(|this| {
                                this.border(FOCUS_RING).border_color(color::FOCUS.hsla())
                            })
                        })
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(option.label),
                        )
                        .children(chosen.then(|| {
                            icon(Icon::Check, MENU_CHECK_SIZE, color::TEXT.hsla())
                                .relative()
                                .flex_none()
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            on_select(this, &value, cx);
                            this.interaction.dismiss();
                            cx.notify();
                        }))
                    }),
                ),
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The id is the popover key, so two selects that could ever be on screen
    /// together must not answer to the same one: a collision opens the wrong
    /// list, or the right one under the wrong control.
    #[test]
    fn every_select_on_a_screen_carries_its_own_identity() {
        let ids = [
            SelectId::Profile,
            SelectId::LcdMetric(0),
            SelectId::LcdMetric(1),
        ];

        let mut keys: Vec<String> = ids.iter().map(|id| id.key().to_string()).collect();
        let spelled = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), spelled, "two selects share an element id");

        for id in ids {
            assert!(!id.label().is_empty(), "{id:?} has no caption to show");
        }
    }

    #[test]
    fn a_reading_slot_is_numbered_from_one_wherever_it_is_named() {
        assert_eq!(SelectId::LcdMetric(0).label(), "Reading 1");
        assert_eq!(SelectId::LcdMetric(1).label(), "Reading 2");
        assert_eq!(SelectId::LcdMetric(0).key(), "lcd-metric-1");
        assert_eq!(SelectId::LcdMetric(1).key(), "lcd-metric-2");
    }

    #[test]
    fn switching_curves_keeps_each_channel_on_its_own_node() {
        let mut rows = Disclosure::default();
        assert_eq!(rows.curve(), Channel::Pump, "the editor opens on the pump");

        rows.step_node(Channel::Pump, 4);
        rows.show_curve(Channel::Fan);
        assert_eq!(rows.curve(), Channel::Fan);
        // Walking the fan's nodes must not move the point selected on the
        // pump's plot, and coming back finds it where it was left.
        rows.step_node(Channel::Fan, 2);
        rows.show_curve(Channel::Pump);
        assert_eq!(rows.node(Channel::Pump), 4);
        assert_eq!(rows.node(Channel::Fan), 2);
    }

    #[test]
    fn node_selection_stays_inside_the_curve() {
        let mut rows = Disclosure::default();
        rows.step_node(Channel::Pump, -5);
        assert_eq!(rows.node(Channel::Pump), 0);
        rows.step_node(Channel::Pump, 100);
        assert_eq!(rows.node(Channel::Pump), CURVE_NODE_COUNT - 1);
        rows.select_node(Channel::Pump, 999);
        assert_eq!(rows.node(Channel::Pump), CURVE_NODE_COUNT - 1);
    }

    #[test]
    fn the_lighting_editor_starts_on_every_channel() {
        let mut rows = Disclosure::default();
        assert_eq!(rows.lighting_focus(), None);
        rows.focus_lighting(Some(2));
        assert_eq!(rows.lighting_focus(), Some(2));
        rows.focus_lighting(None);
        assert_eq!(rows.lighting_focus(), None);
    }
}
