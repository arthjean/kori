// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the Lighting screen addresses, and the brightness every one of those
//! things carries.
//!
//! The screen used to be a list of openable rows, one per channel and one for
//! the panel, each restating the same scaffold. It is two cards now, and what
//! is left here is what both share: the name of a write target and the slider
//! that dims it.

use gpui::{Div, SharedString, div, prelude::*};

use crate::assets::Icon;
use crate::components::{ControlState, Slider};
use crate::shell::Shell;
use crate::theme::TypeSize;
use crate::theme::{READOUT_WIDTH, color, numeric_font, space, text};
use gpui::Context;

use super::write::WriteTarget;

/// Percentage one press of an arrow key moves a brightness slider.
///
/// A property of the control rather than of either editor. Both rows carry the
/// same slider and the same keyboard, and the constant used to exist twice, once
/// per editor, with only the lighting copy actually driving anything: the panel
/// row's keyboard step came from the lighting one too. Two constants where one
/// is live is two that can drift with nothing to notice.
pub const BRIGHTNESS_STEP: u8 = 5;

/// One write target of the Lighting screen: a controller channel, or the
/// panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightingRow {
    Channel(u8),
    Lcd,
}
impl LightingRow {
    /// Stable fragment for the element ids this row's controls carry.
    pub fn key(self) -> String {
        match self {
            Self::Channel(channel) => format!("channel-{channel}"),
            Self::Lcd => "lcd".to_string(),
        }
    }
}
impl Shell {
    /// The brightness a row carries on its line, as a slider the pointer drags.
    ///
    /// A real slider rather than a pair of buttons: the track publishes the
    /// rectangle it was painted at, the press captures that rectangle, and
    /// every later move is converted against it. Capturing it is what lets a
    /// drag leave the slider and keep working, and what keeps a second row's
    /// slider from answering for the one under the cursor.
    ///
    /// The keyboard reaches the same values: Left and Right move one step,
    /// Home and End go to the ends. A control that only a pointer can operate
    /// would fail the screen's keyboard-only gate.
    pub(crate) fn brightness_slider(
        &self,
        row: LightingRow,
        value: u8,
        state: ControlState,
        tab_index: isize,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = state.is_enabled();
        let max = f32::from(kori_core::lighting::MAX_BRIGHTNESS);

        let mut slider = Slider::new(
            SharedString::from(format!("brightness-{}", row.key())),
            "Brightness",
            f32::from(value),
        )
        .range(0.0, max)
        .unit("%")
        .icons(Icon::SunLow, Icon::SunHigh)
        // The row names the device and the two glyphs name the axis, so the
        // caption would only repeat the line above it.
        .label_hidden()
        .state(state)
        .tab_index(tab_index);
        if let Some(sink) = self.interaction.brightness_sink(row, enabled) {
            slider = slider.bounds_sink(sink);
        }

        let control = slider.render().when(enabled, |slider| {
            slider.on_key_down(
                cx.listener(move |shell, event: &gpui::KeyDownEvent, _, cx| {
                    let step = i16::from(BRIGHTNESS_STEP);
                    let next = match event.keystroke.key.as_str() {
                        "left" | "down" => i16::from(value) - step,
                        "right" | "up" => i16::from(value) + step,
                        "home" => 0,
                        "end" => i16::from(kori_core::lighting::MAX_BRIGHTNESS),
                        _ => return,
                    };
                    shell.interaction.dismiss();
                    shell.set_brightness(row, next);
                    // A held arrow key arrives by the dozen and each press
                    // pushes the deadline out, so the value the operator stops
                    // on is the one that is written.
                    match row {
                        LightingRow::Channel(_) => shell.schedule_lighting(cx),
                        LightingRow::Lcd => shell.schedule_write(WriteTarget::Lighting(row), cx),
                    }
                }),
            )
        });

        // The value beside the track, in figures: the handle shows where it
        // is, the number says what it is, which is what an operator matching
        // two devices and an agent reading the window both need.
        div()
            .flex()
            .items_center()
            .gap(space::MD)
            .w_full()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(control))
            .child(
                div()
                    .flex_none()
                    .w(READOUT_WIDTH)
                    // Figures end on the column's edge, where the control under
                    // this one ends, and a shorter value keeps its sign there.
                    .text_right()
                    .type_size(text::BODY)
                    .line_height(text::LINE_SM)
                    .font(numeric_font())
                    .text_color(color::TEXT.hsla())
                    .child(format!("{value}%")),
            )
    }

    /// Set one row's pending brightness, clamped to what the daemon accepts.
    ///
    /// Takes a signed value so a keyboard step past either end arrives here to
    /// be clamped rather than wrapping around in the caller.
    pub(crate) fn set_brightness(&mut self, row: LightingRow, percent: i16) {
        let percent = percent.clamp(0, i16::from(kori_core::lighting::MAX_BRIGHTNESS)) as u8;
        match row {
            LightingRow::Channel(_) => {
                self.mirror_lighting(|editor| editor.set_brightness(percent));
            }
            LightingRow::Lcd => self.lcd.edit(|editor| editor.set_brightness(percent)),
        }
    }
}
