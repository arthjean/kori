// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the Cooling screen shows of each channel, and the curve that drives
//! it.
//!
//! Three tiles across the head of the screen say what the hardware is doing
//! now: the coolant the curve is steered by, and what the pump and the fan
//! report. Under them, one curve at a time, switched above the plot.
//!
//! Every reading on a tile comes from the hardware rather than from the
//! pending edit. A tile that still names the previous program after an edit
//! is a write that has not landed, and that is exactly what it has to be able
//! to say.

use gpui::{
    Context, Div, Hsla, Stateful, div, linear_color_stop, linear_gradient, prelude::*, relative,
};

use kori_core::KRAKEN_BASE;
use kori_core::profile::{Channel, duty_to_percent};
use kori_core::telemetry::{
    LIQUID_CRITICAL_C, MetricView, PwmMode, SafetyAlert, format_temperature,
};

use crate::assets::Icon;
use crate::components::chart::{grouped, ramp};
use crate::components::{Button, ButtonVariant, ControlState, CurveEditor, icon, panel_surface};
use crate::cooling::CoolingMode;
use crate::shell::Shell;
use crate::theme::{
    DEGREE_C, GLYPH_TILE_ICON, META_SEPARATOR, METER_HEIGHT, RADIUS, color, numeric_font, space,
    text,
};
use crate::theme::{TypeSize, baseline_drop};

use super::segment::{SegmentTrack, segment, segmented};
use super::tab::{COOLING_TAB_USE_CURVE, cooling_editor_tab, cooling_switch_tab};
use super::write::WriteTarget;

/// Where the coolant tile's meter starts: the floor the overview dial uses,
/// so the two say the same thing about the same reading.
const LIQUID_FLOOR_C: f32 = 20.0;

/// The glyph a channel is drawn with, wherever it is named on this screen.
pub fn channel_icon(channel: Channel) -> Icon {
    match channel {
        Channel::Pump => Icon::Droplet,
        Channel::Fan => Icon::Propeller,
    }
}

/// What the device says a channel is running, in the words of the mode select.
///
/// Read back from the hardware rather than taken from the pending edit. A row
/// that still names the previous program after a mode change is a write that has
/// not landed yet, and that is exactly what this line has to be able to say.
/// The failsafe mode is named without a percentage on purpose. The kernel calls
/// it "100% failsafe", but the duty read back beside this line is whatever the
/// firmware is actually running, and a label claiming 100% next to a reading of
/// 52% states a number the hardware is not at.
fn reported_program(mode: Option<PwmMode>, percent: Option<f32>) -> String {
    match (mode, percent) {
        (None, _) => "Mode not reported".to_string(),
        (Some(PwmMode::FullSpeed), _) => "Firmware failsafe".to_string(),
        (Some(PwmMode::Fixed), Some(percent)) => format!("Fixed duty {percent:.0}%"),
        (Some(PwmMode::Fixed), None) => "Fixed duty".to_string(),
        (Some(PwmMode::Curve), _) => "Onboard curve".to_string(),
    }
}
/// A reading as a tile writes it: its value and whether that value is current.
fn tile_value(
    view: &MetricView<f32>,
    format: impl Fn(f32) -> String,
) -> (String, Option<&'static str>) {
    match view {
        MetricView::Fresh { value } => (format(*value), None),
        MetricView::Stale { value, .. } => (format(*value), Some("Stale")),
        MetricView::Unavailable { .. } => ("--".to_string(), Some("N/A")),
    }
}

/// A thin bar under a reading, filled on the overview dials' ramp.
///
/// The same ramp the dials climb, read on the same scale, so a pump at full
/// speed wears the ice a full dial does. `None` is no reading: an empty track
/// rather than one at zero.
fn meter(share: Option<f32>) -> Div {
    let track = div()
        .w_full()
        .h(METER_HEIGHT)
        .rounded(METER_HEIGHT)
        .bg(color::CONTROL_HOVER.hsla());
    match share.map(|share| share.clamp(0.0, 1.0)) {
        Some(share) if share > 0.0 => {
            track.child(div().h_full().w(relative(share)).rounded(METER_HEIGHT).bg(
                linear_gradient(
                    90.0,
                    linear_color_stop(color::GAUGE[0].hsla(), 0.0),
                    linear_color_stop(ramp(share), 1.0),
                ),
            ))
        }
        _ => track,
    }
}

/// One tile of the status row: what it measures, the reading, a meter, and a
/// line saying what the reading is doing.
fn tile(
    glyph: Icon,
    name: &'static str,
    (value, qualifier): (String, Option<&'static str>),
    unit: &'static str,
    share: Option<f32>,
    caption: (String, Hsla),
) -> Div {
    let current = qualifier.is_none();
    panel_surface()
        .flex_1()
        .min_w(gpui::px(160.0))
        .gap(space::SM)
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .type_size(text::BODY)
                .text_color(color::TEXT_MUTED.hsla())
                .child(icon(glyph, GLYPH_TILE_ICON, color::TEXT_MUTED.hsla()).flex_none())
                .child(name),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(space::XS)
                .child(
                    div()
                        .type_size(text::READING)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .font(numeric_font())
                        .text_color(if current {
                            color::TEXT.hsla()
                        } else {
                            color::TEXT_MUTED.hsla()
                        })
                        .child(value),
                )
                .child(
                    div()
                        .mt(baseline_drop(text::READING, text::LABEL_SM))
                        .type_size(text::LABEL_SM)
                        .text_color(color::TEXT_MUTED.hsla())
                        .child(unit),
                )
                .children(qualifier.map(|word| {
                    div()
                        .mt(baseline_drop(text::READING, text::LABEL_SM))
                        .type_size(text::LABEL_SM)
                        .text_color(color::WARNING.hsla())
                        .child(word)
                })),
        )
        .child(meter(share.filter(|_| current)))
        .child(
            div()
                .type_size(text::LABEL_SM)
                .text_color(caption.1)
                .truncate()
                .child(caption.0),
        )
}

impl Shell {
    /// The status row: the coolant, then each channel as the hardware reports
    /// it.
    pub(crate) fn cooling_tiles(&self) -> Div {
        let now = self.now_unix_ms;
        let liquid = self.metrics.liquid.view(now);
        let critical = self
            .link
            .alerts()
            .iter()
            .any(|alert| matches!(alert, SafetyAlert::LiquidCritical { .. }));
        let coolant = tile(
            Icon::Temperature,
            "Coolant",
            tile_value(&liquid, format_temperature),
            DEGREE_C.trim_start(),
            liquid
                .copied()
                .map(|value| (value - LIQUID_FLOOR_C) / (LIQUID_CRITICAL_C - LIQUID_FLOOR_C)),
            if critical {
                (
                    "Critical: above the limit".to_string(),
                    color::DANGER.hsla(),
                )
            } else {
                (
                    format!("Limit {LIQUID_CRITICAL_C:.0}{DEGREE_C}"),
                    color::TEXT_MUTED.hsla(),
                )
            },
        );
        div()
            .flex()
            .flex_wrap()
            .gap(space::MD)
            .w_full()
            .min_w_0()
            .child(coolant)
            .child(self.channel_tile(Channel::Pump))
            .child(self.channel_tile(Channel::Fan))
    }

    /// One channel as the hardware reports it: its speed, its duty on the
    /// meter, and the program it says it is running.
    fn channel_tile(&self, channel: Channel) -> Div {
        let now = self.now_unix_ms;
        let metrics = self.metrics.channel(channel);
        let rpm = metrics.rpm.view(now);
        let duty = metrics.duty.view(now);
        let mode = metrics.mode.view(now).copied();
        let confirmed_percent = self
            .kraken()
            .and_then(|kraken| kraken.channel(channel).duty_percent());
        let stalled = self
            .link
            .channel_alerts(channel)
            .into_iter()
            .any(|alert| matches!(alert, SafetyAlert::ChannelStalled { .. }));
        let share = confirmed_percent
            .map(|percent| percent / 100.0)
            .or_else(|| duty.copied().map(|duty| f32::from(duty) / 255.0));
        let caption = if stalled {
            ("Critical: not turning".to_string(), color::DANGER.hsla())
        } else {
            let program = reported_program(mode, confirmed_percent);
            (
                match (mode, confirmed_percent) {
                    // A fixed duty already names its percentage.
                    (Some(PwmMode::Fixed), _) | (_, None) => program,
                    (_, Some(percent)) => format!("{program} {META_SEPARATOR} {percent:.0}%"),
                },
                color::TEXT_MUTED.hsla(),
            )
        };
        tile(
            channel_icon(channel),
            channel.label(),
            tile_value(&rpm, grouped),
            "rpm",
            share,
            caption,
        )
    }

    /// The curve editor: which channel, what its curve calls for now, and the
    /// plot. When the hardware runs another program, the card says so first
    /// and offers to hand it the curve.
    pub(crate) fn curve_card(&self, cx: &mut Context<Self>) -> Div {
        let channel = self.rows.curve();
        let state =
            self.link
                .cooling_state(KRAKEN_BASE, channel.curve_capability(), self.now_unix_ms);
        let liquid_c = self
            .kraken()
            .and_then(|kraken| kraken.liquid_temperature_c.copied());
        // What the curve commands at the coolant temperature right now: the
        // point of the program in force, read from the same interpolation the
        // daemon writes.
        let now = liquid_c.and_then(|celsius| {
            self.cooling
                .curve(channel)
                .interpolate()
                .duty_at(celsius)
                .map(|duty| (celsius, duty_to_percent(duty)))
        });

        panel_surface()
            .gap(space::MD)
            .children(self.foreign_program(state.is_enabled(), cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(space::SM)
                    .w_full()
                    .child(self.curve_switch(channel, cx))
                    .children(now.map(|(celsius, percent)| {
                        div()
                            .flex()
                            .items_start()
                            .gap(space::XS)
                            .type_size(text::LABEL_SM)
                            .text_color(color::TEXT_MUTED.hsla())
                            .child(
                                div()
                                    .mt(baseline_drop(text::BODY_EMPHASIS, text::LABEL_SM))
                                    .child(format!("At {}{DEGREE_C}", format_temperature(celsius))),
                            )
                            .child(
                                div()
                                    .type_size(text::BODY_EMPHASIS)
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .font(numeric_font())
                                    .text_color(color::TEXT.hsla())
                                    .child(format!("{percent}%")),
                            )
                    })),
            )
            .children(state.message().cloned().map(|reason| {
                div()
                    .type_size(text::LABEL_SM)
                    .text_color(color::TEXT_MUTED.hsla())
                    .child(reason)
            }))
            .child(self.curve_editor(channel, state.clone(), liquid_c, cx))
            .when(state.is_enabled(), |card| {
                card.child(
                    div()
                        .type_size(text::LABEL_SM)
                        .text_color(color::TEXT_MUTED.hsla())
                        .child("Drag a point, or use the arrow keys."),
                )
            })
    }

    /// The line a curve card opens with when the hardware runs something
    /// other than a curve.
    ///
    /// The firmware's own program is what the daemon falls back to and what
    /// the built-in safe profile holds, and a fixed speed can still arrive from
    /// `korictl` or a stored profile. Showing the curve alone at those times
    /// would claim the device follows it. Moving a point already hands it the
    /// curve; the button does the same without changing one.
    fn foreign_program(&self, enabled: bool, cx: &mut Context<Self>) -> Option<Div> {
        let running = match self.cooling.mode {
            CoolingMode::Curve => return None,
            CoolingMode::Onboard => "The Kraken is running its own program.",
            CoolingMode::Fixed => "The Kraken is holding a fixed speed.",
        };
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(space::SM)
                .w_full()
                .px(space::MD)
                .py(space::SM)
                .rounded(RADIUS)
                .bg(color::SWITCH.alpha(color::OFFER_WASH))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .min_w_0()
                        .type_size(text::BODY)
                        .text_color(color::TEXT.hsla())
                        .child(
                            icon(Icon::InfoCircle, GLYPH_TILE_ICON, color::ACCENT.hsla())
                                .flex_none(),
                        )
                        .child(running),
                )
                .child(
                    Button::new("cooling-use-curve", "Use this curve")
                        .variant(ButtonVariant::Primary)
                        .state(if enabled {
                            ControlState::Enabled
                        } else {
                            ControlState::disabled("Writing is not available.")
                        })
                        .tab_index(COOLING_TAB_USE_CURVE)
                        .render()
                        .when(enabled, |button| {
                            button.on_click(cx.listener(|shell, _, _, cx| {
                                shell.cooling.set_mode(CoolingMode::Curve);
                                shell.schedule_write(WriteTarget::Cooling, cx);
                            }))
                        }),
                ),
        )
    }

    /// Pump or fan: which curve the plot shows.
    fn curve_switch(&self, shown: Channel, cx: &mut Context<Self>) -> SegmentTrack {
        let mut segments = Vec::new();
        for channel in [Channel::Pump, Channel::Fan] {
            let chosen = channel == shown;
            let ink = if chosen {
                color::TEXT.hsla()
            } else {
                color::TEXT_MUTED.hsla()
            };
            segments.push(
                segment(
                    format!("curve-switch-{}", channel.label().to_lowercase()),
                    channel.label(),
                    Some(
                        icon(channel_icon(channel), GLYPH_TILE_ICON - gpui::px(2.0), ink)
                            .into_any_element(),
                    ),
                    chosen,
                    true,
                    cooling_switch_tab(channel),
                )
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.rows.show_curve(channel);
                    cx.notify();
                })),
            );
        }
        segmented("curve-switch", segments)
    }

    /// The curve of one channel and the keys that edit it.
    fn curve_editor(
        &self,
        channel: Channel,
        state: ControlState,
        liquid_c: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let nodes = *self.cooling.curve(channel);
        let editable = state.is_enabled();
        let mut editor = CurveEditor::new(nodes)
            .selected(self.rows.node(channel))
            .state(state)
            .liquid(liquid_c)
            .tab_index(cooling_editor_tab(channel));
        if let Some(sink) = self.interaction.curve_sink(channel, editable) {
            editor = editor.bounds_sink(sink);
        }
        // The pointer part of the drag is not handled here. It is handled by
        // the window, for the reason the brightness slider already is: a drag
        // routinely leaves the control that started it, and a plot that only
        // hears its own hitbox both stutters at the edge and never sees the
        // release, which leaves the node stuck to the cursor.
        editor.render().when(editable, |plot| {
            plot.on_key_down(
                cx.listener(move |shell, event: &gpui::KeyDownEvent, _, cx| {
                    match event.keystroke.key.as_str() {
                        "left" => {
                            shell.rows.step_node(channel, -1);
                            cx.notify();
                        }
                        "right" => {
                            shell.rows.step_node(channel, 1);
                            cx.notify();
                        }
                        "up" => shell.adjust_curve_node(channel, 1, cx),
                        "down" => shell.adjust_curve_node(channel, -1, cx),
                        _ => {}
                    }
                }),
            )
        })
    }

    /// Move the node the keyboard is on, and arrange for the write it implies.
    fn adjust_curve_node(&mut self, channel: Channel, steps: i16, cx: &mut Context<Self>) {
        self.cooling
            .adjust_node(channel, self.rows.node(channel), steps);
        self.schedule_write(WriteTarget::Cooling, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_row_names_the_program_the_device_reports_not_the_one_pending() {
        // The reported mode is the whole point of this line: after a mode
        // change it keeps naming the old program until the write lands, which
        // is how an operator sees that it has not.
        assert_eq!(
            reported_program(Some(PwmMode::Fixed), Some(70.6)),
            "Fixed duty 71%"
        );
        assert_eq!(
            reported_program(Some(PwmMode::Curve), None),
            "Onboard curve"
        );
        // The failsafe carries no percentage of its own: the duty printed
        // beside it is what the firmware is running, and the kernel's "100%
        // failsafe" wording routinely disagrees with that reading.
        assert_eq!(
            reported_program(Some(PwmMode::FullSpeed), Some(52.0)),
            "Firmware failsafe"
        );
        // A mode nothing answered for is said to be unreported rather than
        // shown as the safe-looking default, which would be a fabricated fact.
        assert_eq!(reported_program(None, Some(50.0)), "Mode not reported");
    }
}
