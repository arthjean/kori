// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Choosing a color, wherever the interface offers one.
//!
//! Two shapes for one act. A lighting channel's color is the first thing an
//! operator changes about it, so its palette lies open on the card with a hue
//! strip under it for every color between. The panel carries up to seven
//! colors at once, so each is a chip that names its role and its digits and
//! opens the same palette as a list.
//!
//! The digits are always written out beside the color. A swatch alone says
//! "blue"; `#339CFF` is what an agent reading the window, or an operator
//! matching another device, can act on.

use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Corners, Div, Pixels, Point, SharedString, Stateful, Window, canvas, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};

use crate::components::{ControlState, focus_ring, parse_hex_color, surface};
use crate::display::DisplayColorField;
use crate::shell::Shell;
use crate::theme::TypeSize;
use crate::theme::{
    COLOR_CHIP_WIDTH, Color, FOCUS_RING, HUE_KNOB, HUE_TRACK, RADIUS, SWATCH_CELL, SWATCH_DOT,
    color, numeric_font, space, text,
};
use gpui::Context;

use super::row::LightingRow;
use super::tab::MENU_TAB_BASE;
use super::write::WriteTarget;
use super::{Popover, menu_surface, popover_surface};

/// The colors offered wherever one is chosen, in hue order after white.
///
/// Saturated, because an LED shows a saturated color as itself and washes a
/// pastel out toward white. Black is not among them: on a channel it is Off by
/// another name, and Off is a mode of its own.
pub const PALETTE: [Color; 11] = [
    Color::rgb(0xffffff),
    Color::rgb(0xff3b30),
    Color::rgb(0xff8a00),
    Color::rgb(0xffd000),
    Color::rgb(0x34d058),
    Color::rgb(0x00d4b4),
    Color::rgb(0x00c8ff),
    Color::rgb(0x339cff),
    Color::rgb(0x1a4cff),
    Color::rgb(0x7b3ff2),
    Color::rgb(0xff3dcb),
];
/// What the panel's list adds: black, which on glass is a background rather
/// than a light switched off.
pub const PANEL_EXTRA: Color = Color::rgb(0x000000);
/// How many cells a palette list puts on one line.
const MENU_COLUMNS: usize = 6;

/// Six hexadecimal digits, uppercase, as the editors hold them.
pub fn digits(value: Color) -> String {
    format!("{:06X}", value.0 & 0x00ff_ffff)
}

/// The fully saturated color at `hue` degrees.
pub fn hue_color(hue: f32) -> Color {
    let hue = hue.rem_euclid(360.0) / 60.0;
    let rising = 1.0 - (hue % 2.0 - 1.0).abs();
    let (r, g, b) = match hue as u32 {
        0 => (1.0, rising, 0.0),
        1 => (rising, 1.0, 0.0),
        2 => (0.0, 1.0, rising),
        3 => (0.0, rising, 1.0),
        4 => (rising, 0.0, 1.0),
        _ => (1.0, 0.0, rising),
    };
    let byte = |channel: f32| (channel * 255.0).round() as u32;
    Color::rgb((byte(r) << 16) | (byte(g) << 8) | byte(b))
}

/// The hue of `value`, or `None` for a gray, which has none.
pub fn hue_of(value: Color) -> Option<f32> {
    let [r, g, b] = [16, 8, 0].map(|shift| ((value.0 >> shift) & 0xff) as f32 / 255.0);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    if delta < 0.08 {
        return None;
    }
    let sector = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    Some(sector * 60.0)
}

/// One palette cell.
///
/// The dot is the color; a ring of the text ink around it marks the chosen
/// one, so the choice is a shape and not only a hue the operator has to match
/// by eye. A hairline of white at low alpha keeps a dark dot visible on the
/// dark card without tinting a light one.
fn palette_cell(
    id: SharedString,
    value: Color,
    chosen: bool,
    enabled: bool,
    tab_index: isize,
) -> Stateful<Div> {
    let ring = SWATCH_CELL - FOCUS_RING * 2.0;
    let cell = div()
        .id(id)
        .flex_none()
        .size(SWATCH_CELL)
        .rounded(SWATCH_CELL)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .size(ring)
                .rounded(ring)
                .flex()
                .items_center()
                .justify_center()
                .border_2()
                .border_color(if chosen {
                    color::TEXT.hsla()
                } else {
                    color::TEXT.alpha(0.0)
                })
                .child(
                    div()
                        .size(SWATCH_DOT)
                        .rounded(SWATCH_DOT)
                        .bg(value.hsla())
                        .border_1()
                        .border_color(color::TEXT_ON_SOLID.alpha(color::SWATCH_OUTLINE))
                        .when(!enabled, |dot| dot.opacity(0.4)),
                ),
        );
    let cell = if enabled {
        cell.cursor_pointer()
            .tab_index(tab_index)
            .tab_stop(true)
            .hover(|this| this.bg(color::TEXT.alpha(color::WASH_HOVER)))
    } else {
        cell
    };
    focus_ring(cell, enabled)
}

/// The row of palette cells and the digits of the current color.
///
/// `on_pick` runs with the chosen color; the caller attaches what it writes.
pub(crate) fn palette_row(
    key: &str,
    current: &str,
    enabled: bool,
    tab_index: impl Fn(usize) -> isize,
    on_pick: impl Fn(Stateful<Div>, Color) -> Stateful<Div>,
) -> Div {
    let current_color = parse_hex_color(current).ok();
    let mut cells = Vec::with_capacity(PALETTE.len());
    for (index, value) in PALETTE.into_iter().enumerate() {
        let chosen = current_color == Some(value);
        let cell = palette_cell(
            SharedString::from(format!("{key}-swatch-{}", digits(value).to_lowercase())),
            value,
            chosen,
            enabled,
            tab_index(index),
        );
        cells.push(if enabled { on_pick(cell, value) } else { cell });
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(2.0))
        .children(cells)
        .child(
            div()
                .ml(space::SM)
                .type_size(text::LABEL_SM)
                .font(numeric_font())
                .text_color(match current_color {
                    Some(_) => color::TEXT_MUTED.hsla(),
                    None => color::DANGER.hsla(),
                })
                .child(format!("#{}", current.to_uppercase())),
        )
}

/// The rainbow rail, and a knob on `hue` filled with `current`.
fn paint_hue(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    hue: Option<f32>,
    current: Color,
    enabled: bool,
) {
    let rail = Bounds {
        origin: Point {
            x: bounds.origin.x,
            y: bounds.origin.y + (bounds.size.height - HUE_TRACK) / 2.0,
        },
        size: gpui::size(bounds.size.width, HUE_TRACK),
    };
    // Six stretches of two stops each, since a gradient here carries two: the
    // primaries and secondaries at their sextants, which is all a hue circle
    // is made of.
    let width = bounds.size.width / 6.0;
    let radius = HUE_TRACK / 2.0;
    for sextant in 0..6 {
        let from = hue_color(sextant as f32 * 60.0);
        let to = hue_color((sextant + 1) as f32 * 60.0);
        let piece = Bounds {
            origin: Point {
                x: rail.origin.x + width * sextant as f32,
                y: rail.origin.y,
            },
            // A pixel of overlap, so no seam of the card shows between pieces
            // at a fractional scale.
            size: gpui::size(width + px(1.0), HUE_TRACK),
        };
        let ends = Corners {
            top_left: if sextant == 0 { radius } else { px(0.0) },
            bottom_left: if sextant == 0 { radius } else { px(0.0) },
            top_right: if sextant == 5 { radius } else { px(0.0) },
            bottom_right: if sextant == 5 { radius } else { px(0.0) },
        };
        let (from, to) = if enabled {
            (from.hsla(), to.hsla())
        } else {
            (from.alpha(0.3), to.alpha(0.3))
        };
        window.paint_quad(
            gpui::fill(
                piece,
                linear_gradient(
                    90.0,
                    linear_color_stop(from, 0.0),
                    linear_color_stop(to, 1.0),
                ),
            )
            .corner_radii(ends),
        );
    }
    let Some(hue) = hue else {
        return;
    };
    let left = (bounds.size.width * (hue / 360.0) - HUE_KNOB / 2.0)
        .clamp(px(0.0), (bounds.size.width - HUE_KNOB).max(px(0.0)));
    let knob = Bounds {
        origin: Point {
            x: bounds.origin.x + left,
            y: bounds.origin.y + (bounds.size.height - HUE_KNOB) / 2.0,
        },
        size: gpui::size(HUE_KNOB, HUE_KNOB),
    };
    window.paint_quad(
        gpui::quad(
            knob,
            HUE_KNOB / 2.0,
            current.hsla(),
            px(3.0),
            color::TEXT_ON_SOLID.hsla(),
            gpui::BorderStyle::Solid,
        )
        .corner_radii(HUE_KNOB / 2.0),
    );
}

/// Every hue between the palette's cells, on one strip the pointer drags.
///
/// The knob sits on the current color's hue and is filled with it, and a gray
/// leaves the strip without one, since a gray has no hue to stand on. The
/// keyboard moves ten degrees a press, Home and End reach the two reds.
pub(crate) fn hue_strip(
    id: impl Into<SharedString>,
    current: &str,
    enabled: bool,
    tab_index: isize,
    sink: Option<Rc<dyn Fn(Bounds<Pixels>)>>,
) -> Stateful<Div> {
    let value = parse_hex_color(current).ok();
    let hue = value.and_then(hue_of);
    let current = value.unwrap_or(Color::rgb(0xffffff));
    let strip = div()
        .id(id.into())
        .w_full()
        .h(HUE_KNOB + FOCUS_RING * 2.0)
        .px(px(2.0))
        .rounded(RADIUS)
        .child(
            canvas(
                move |bounds: Bounds<Pixels>, _, _| {
                    if let Some(sink) = &sink {
                        sink(bounds);
                    }
                },
                move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
                    paint_hue(window, bounds, hue, current, enabled);
                },
            )
            .size_full(),
        );
    let strip = if enabled {
        strip.cursor_pointer().tab_index(tab_index).tab_stop(true)
    } else {
        strip
    };
    focus_ring(strip, enabled)
}

/// The caption one of the panel's colors carries: its role, numbered by slot
/// only when the mode draws two slots.
pub fn panel_color_label(field: DisplayColorField, slots: usize) -> String {
    match field.slot() {
        Some(slot) if slots > 1 => format!("{} {}", field.role(), slot + 1),
        _ => field.role().to_string(),
    }
}

impl Shell {
    /// One of the panel's colors, as a chip that opens the palette.
    ///
    /// The chip names the role and writes the digits under it, so the panel's
    /// whole palette is legible without opening anything. It carries the
    /// device's refusal: choosing a swatch is what sends the command, so a
    /// chip that opened over a panel nothing can be written to would be a
    /// control that acts and changes nothing.
    pub(crate) fn color_chip(
        &self,
        field: DisplayColorField,
        label: String,
        state: ControlState,
        tab_index: isize,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = state.is_enabled();
        let open = enabled && self.interaction.showing(&Popover::Swatches { field });
        let key = format!("lcd-color-{}", field.key());
        let text = self.lcd.editor().color_text(field).to_string();
        let parsed = parse_hex_color(&text).ok();

        let chip = surface::skin(
            div().id(SharedString::from(key.clone())),
            SharedString::from(format!("{key}-skin")),
            RADIUS,
            Some(color::CONTROL.hsla()),
            enabled.then(|| color::CONTROL_HOVER.hsla()),
        )
        .flex()
        .items_center()
        .gap(space::SM)
        .w(COLOR_CHIP_WIDTH)
        .px(space::SM)
        .py(space::XS)
        .rounded(RADIUS)
        .child(
            div()
                .relative()
                .flex_none()
                .size(SWATCH_DOT)
                .rounded(SWATCH_DOT)
                .border_1()
                .map(|dot| match parsed {
                    Some(value) => dot
                        .bg(value.hsla())
                        .border_color(color::TEXT_ON_SOLID.alpha(color::SWATCH_OUTLINE)),
                    None => dot.border_color(color::DANGER.hsla()),
                }),
        )
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .type_size(text::LABEL_SM)
                        .text_color(color::TEXT_MUTED.hsla())
                        .child(label),
                )
                .child(
                    div()
                        .type_size(text::BODY)
                        .font(numeric_font())
                        .text_color(match (parsed, enabled) {
                            (None, _) => color::DANGER.hsla(),
                            (Some(_), true) => color::TEXT.hsla(),
                            (Some(_), false) => color::TEXT_DISABLED.hsla(),
                        })
                        .child(format!("#{}", text.to_uppercase())),
                ),
        );
        // GPUI has no disabled semantics of its own: a handler left attached
        // still fires, so withholding it is what makes the refusal real.
        let chip = if enabled {
            chip.cursor_pointer()
                .tab_index(tab_index)
                .tab_stop(true)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_popover(Popover::Swatches { field }, cx)
                }))
        } else {
            chip
        };

        div()
            .relative()
            .child(focus_ring(chip, enabled))
            .when(open, |this| {
                let mut cells: Vec<AnyElement> = Vec::new();
                for (index, value) in PALETTE.into_iter().chain([PANEL_EXTRA]).enumerate() {
                    // Its own stop in the reserved menu range, as an option row
                    // takes, so no two controls share a stop.
                    cells.push(
                        palette_cell(
                            SharedString::from(format!(
                                "{key}-swatch-{}",
                                digits(value).to_lowercase()
                            )),
                            value,
                            parsed == Some(value),
                            true,
                            MENU_TAB_BASE + index as isize,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_panel_color(field, value, cx)
                        }))
                        .into_any_element(),
                    );
                }
                let mut rows = Vec::new();
                while !cells.is_empty() {
                    let taken = MENU_COLUMNS.min(cells.len());
                    let line: Vec<AnyElement> = cells.drain(..taken).collect();
                    rows.push(div().flex().gap(px(2.0)).children(line));
                }
                this.child(popover_surface(menu_surface(
                    div().flex().flex_col().gap(px(2.0)).children(rows),
                )))
            })
    }

    /// Put a chosen color in one of the panel's fields and schedule the write.
    ///
    /// Closing the list is part of choosing: leaving it open over the chip it
    /// just changed would hide the result of the press.
    fn choose_panel_color(
        &mut self,
        field: DisplayColorField,
        value: Color,
        cx: &mut Context<Self>,
    ) {
        self.lcd
            .edit(|editor| editor.set_color_text(field, digits(value)));
        self.interaction.dismiss();
        self.schedule_write(WriteTarget::Lighting(LightingRow::Lcd), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_offers_distinct_colors() {
        let mut values: Vec<u32> = PALETTE
            .iter()
            .chain([&PANEL_EXTRA])
            .map(|value| value.0)
            .collect();
        values.sort();
        values.dedup();
        assert_eq!(values.len(), PALETTE.len() + 1);
    }

    #[test]
    fn a_hue_comes_back_from_the_color_it_makes() {
        for hue in (0..360).step_by(15) {
            let back = hue_of(hue_color(hue as f32)).unwrap();
            assert!((back - hue as f32).abs() < 1.5, "{hue} came back as {back}");
        }
        assert_eq!(hue_color(0.0), Color::rgb(0xff0000));
        assert_eq!(hue_color(120.0), Color::rgb(0x00ff00));
        assert_eq!(hue_color(240.0), Color::rgb(0x0000ff));
        assert_eq!(hue_color(360.0), Color::rgb(0xff0000));
    }

    #[test]
    fn a_gray_has_no_hue_to_put_a_knob_on() {
        assert_eq!(hue_of(Color::rgb(0xffffff)), None);
        assert_eq!(hue_of(Color::rgb(0x000000)), None);
        assert_eq!(hue_of(Color::rgb(0x808080)), None);
    }

    #[test]
    fn a_panel_color_is_numbered_only_when_two_slots_are_drawn() {
        assert_eq!(panel_color_label(DisplayColorField::ReadingOne, 1), "Band");
        assert_eq!(
            panel_color_label(DisplayColorField::ReadingOne, 2),
            "Band 1"
        );
        assert_eq!(panel_color_label(DisplayColorField::TextTwo, 2), "Text 2");
        assert_eq!(
            panel_color_label(DisplayColorField::Background, 2),
            "Background"
        );
    }
}
