// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Lighting screen: the controller's channels, and the panel on the Kraken.
//!
//! Two cards, each with everything in view. The controller card opens on a
//! segmented switch of its channels, one segment per channel and one for all
//! of them, each led by its channel drawn as a small ring lit in what it is set
//! to show; the editor under it edits the chosen one. Every choice among a few named values is a segmented
//! switch, every color is a palette lying open with its digits beside it, and
//! every level says its number. Nothing hides behind a row to open, so what
//! the screen holds is what it shows, to an operator and to an agent reading
//! the window alike.
//!
//! The panel card follows the same grammar around the picture the daemon
//! would send.

use gpui::{
    AnyElement, BoxShadow, Div, Hsla, PathBuilder, Pixels, Point, SharedString, Window, canvas,
    div, point, prelude::*, px,
};

use kori_core::RGB_CONTROLLER;
use kori_core::capability::CapabilityId;
use kori_core::ipc::ChannelState;
use kori_core::lighting::{EffectDirection, EffectSpeed, LightingCommand, LightingEffect};

use crate::assets::Icon;
use crate::components::{Note, NoteLevel, eyebrow, icon, panel_surface, parse_hex_color};
use crate::feed::{Command, CommandSubject};
use crate::lighting::{ChannelEditor, LightingMode};
use crate::shell::Shell;
use crate::shell::sync::Domain;
use crate::theme::{
    CHANNEL_RING, CHANNEL_RING_WIDTH, Color, GLYPH_TILE_ICON, RING_GLOW_BLUR, color, space, text,
};
use gpui::Context;

use super::row::LightingRow;
use super::segment::{Segment, segment, segmented};
use super::swatch::{digits, hue_color, hue_of, hue_strip, palette_row};
use super::tab::LightingTabs;
use super::write::WriteTarget;
use super::{block, screen};

/// What the controller's card is headed with.
///
/// What the device does rather than the product string it reports: that string
/// is a vendor wordmark, and this heading says which of the two devices the
/// card is for, which is what the operator needs from it. The reported string
/// is still shown on the monitoring screen's device strip.
pub const RGB_CONTROLLER_NAME: &str = "RGB & Fan Controller";
/// Degrees one arrow press moves the hue strip.
const HUE_STEP: f32 = 10.0;

/// What a channel's tile says is plugged into it.
///
/// What the controller answered for the identifier byte it returned, never a
/// label this product chose. Nothing in that answer says what kind of thing is
/// on the channel, so nothing here calls it one: a strip named "Fan 2" would be
/// a fabricated fact sitting next to a control that writes to real hardware.
pub fn channel_headline(state: &ChannelState) -> String {
    match state.accessories.len() {
        0 => "No accessory reported".to_string(),
        1 => state.accessories[0].clone(),
        count => format!("{count} accessories"),
    }
}

/// How a channel's ring is lit: what its pending program shows, at its level.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Glow {
    /// Off, at zero brightness, or a color that cannot be read.
    Dark,
    /// One color, at a level from 0 to 1.
    Solid(Color, f32),
    /// The whole spectrum, at a level.
    Spectrum(f32),
}

impl Glow {
    fn of(editor: &ChannelEditor) -> Self {
        let level = f32::from(editor.brightness) / 100.0;
        if level <= 0.0 {
            return Self::Dark;
        }
        match editor.mode {
            LightingMode::Off => Self::Dark,
            LightingMode::Effect(LightingEffect::SpectrumWave) => Self::Spectrum(level),
            _ => match parse_hex_color(&editor.color) {
                Ok(value) => Self::Solid(value, level),
                Err(_) => Self::Dark,
            },
        }
    }

    /// The ink of the ring at `share` of the way round.
    ///
    /// Dimmed with the level rather than drawn at full strength: a channel at
    /// 20% is a faint ring, which is what the hardware shows.
    fn at(self, share: f32) -> Hsla {
        let lit = |level: f32| 0.35 + 0.65 * level;
        match self {
            Self::Dark => color::TRACK.hsla(),
            Self::Solid(value, level) => value.alpha(lit(level)),
            Self::Spectrum(level) => hue_color(share * 360.0).alpha(lit(level)),
        }
    }

    /// The halo the ring casts.
    fn halo(self) -> Option<BoxShadow> {
        let (ink, level) = match self {
            Self::Dark => return None,
            Self::Solid(value, level) => (value, level),
            Self::Spectrum(level) => (color::ACCENT, level),
        };
        Some(BoxShadow {
            color: ink.alpha(color::RING_GLOW * level),
            offset: point(px(0.0), px(0.0)),
            blur_radius: RING_GLOW_BLUR,
            spread_radius: px(0.0),
        })
    }
}

/// A channel drawn as a ring, lit as its pending program would light it.
///
/// A ring because that is what most of what plugs into these channels looks
/// like from the front, and a dot of color reads as a palette instead. The
/// shape claims nothing about the accessory: an empty channel is drawn the
/// same way, dark.
fn ring(glow: Glow, side: Pixels) -> Div {
    let band = side * (f32::from(CHANNEL_RING_WIDTH) / f32::from(CHANNEL_RING));
    div()
        .flex_none()
        .size(side)
        .rounded(side)
        .when_some(glow.halo(), |ring, halo| ring.shadow(vec![halo]))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window: &mut Window, _| {
                    let radius = (bounds.size.width.min(bounds.size.height) - band) / 2.0;
                    let center = bounds.center();
                    paint_ring(window, center, radius, band, glow);
                },
            )
            .size_full(),
        )
}

fn paint_ring(
    window: &mut Window,
    center: Point<Pixels>,
    radius: Pixels,
    band: Pixels,
    glow: Glow,
) {
    // Six degrees a segment: round at this size, and a solid ring is one path.
    const SEGMENTS: usize = 60;
    let at = |step: usize| {
        let angle = std::f32::consts::TAU * step as f32 / SEGMENTS as f32;
        point(
            center.x + radius * angle.sin(),
            center.y - radius * angle.cos(),
        )
    };
    let stroke = |window: &mut Window, steps: std::ops::RangeInclusive<usize>, ink: Hsla| {
        let mut builder = PathBuilder::stroke(band);
        for step in steps.clone() {
            if step == *steps.start() {
                builder.move_to(at(step));
            } else {
                builder.line_to(at(step));
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, ink);
        }
    };
    match glow {
        Glow::Spectrum(_) => {
            // One path per segment in the hue of its middle, each running one
            // past its end so no hairline shows between neighbors.
            for step in 0..SEGMENTS {
                let middle = (step as f32 + 0.5) / SEGMENTS as f32;
                stroke(window, step..=step + 1, glow.at(middle));
            }
        }
        _ => stroke(window, 0..=SEGMENTS + 1, glow.at(0.0)),
    }
}

/// A caption over the control it names.
pub(crate) fn field(label: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(space::SM)
        .w_full()
        .min_w_0()
        .child(
            div()
                .text_size(text::LABEL_SM)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(color::TEXT_MUTED.hsla())
                .child(label),
        )
        // In a row, so a control sized to its content keeps its own width
        // instead of being stretched across the column.
        .child(div().flex().w_full().min_w_0().child(control))
}

/// A quiet line of the card: what was last sent, or why something is refused.
fn quiet(line: impl Into<SharedString>) -> Div {
    div()
        .text_size(text::LABEL_SM)
        .text_color(color::TEXT_MUTED.hsla())
        .child(line.into())
}

impl Shell {
    /// The Lighting screen.
    pub(crate) fn lighting(&self, cx: &mut Context<Self>) -> Div {
        let channels = self.channel_numbers();
        let tabs = LightingTabs::new(channels.len());

        screen(
            "Lighting",
            "What the controller's channels and the panel on the Kraken show.",
        )
        .child(block(
            eyebrow(RGB_CONTROLLER_NAME),
            self.controller_card(&channels, tabs, cx),
        ))
        .child(block(eyebrow("LCD display"), self.panel_card(tabs, cx)))
        .children(self.outcome_note(CommandSubject::is_appearance))
    }

    /// Every channel the controller reported, in its order.
    fn channel_numbers(&self) -> Vec<u8> {
        self.link
            .lighting_channels()
            .iter()
            .map(|state| state.channel)
            .collect()
    }

    /// The channel the editor shows: the one picked, or the first when it
    /// shows them all.
    pub(crate) fn shown_channel(&self) -> Option<u8> {
        let channels = self.channel_numbers();
        match self.rows.lighting_focus() {
            Some(channel) if channels.contains(&channel) => Some(channel),
            _ => channels.first().copied(),
        }
    }

    /// The channels an edit reaches: the one shown, or every one.
    fn edited_channels(&self) -> Vec<u8> {
        match self.rows.lighting_focus() {
            None => self.channel_numbers(),
            Some(_) => self.shown_channel().into_iter().collect(),
        }
    }

    /// Apply an edit to the channel shown and, when the editor shows them all,
    /// give every other channel the result.
    ///
    /// The others take the shown channel's whole look rather than the one field
    /// that moved, so "every channel" ends identical instead of sharing a color
    /// over three different brightnesses. Writes nothing: a drag calls this on
    /// every move and writes once, on release.
    pub(crate) fn mirror_lighting(&mut self, edit: impl FnOnce(&mut ChannelEditor)) {
        let Some(shown) = self.shown_channel() else {
            return;
        };
        let Some(editor) = self.lighting.channel_mut(shown) else {
            return;
        };
        edit(editor);
        let template = editor.clone();
        for channel in self.edited_channels() {
            if channel == shown {
                continue;
            }
            if let Some(other) = self.lighting.channel_mut(channel) {
                other.copy_look_from(&template);
            }
        }
    }

    /// Arrange the write of every channel the last edit reached.
    pub(crate) fn schedule_lighting(&mut self, cx: &mut Context<Self>) {
        for channel in self.edited_channels() {
            self.schedule_write(WriteTarget::Lighting(LightingRow::Channel(channel)), cx);
        }
    }

    /// An edit and its writes, for the controls that are not dragged.
    fn edit_lighting(&mut self, edit: impl FnOnce(&mut ChannelEditor), cx: &mut Context<Self>) {
        self.interaction.dismiss();
        self.mirror_lighting(edit);
        self.schedule_lighting(cx);
    }

    /// The controller: its channels as tiles, and the editor for the chosen
    /// one.
    fn controller_card(&self, channels: &[u8], tabs: LightingTabs, cx: &mut Context<Self>) -> Div {
        let fixed = self
            .link
            .control_state(RGB_CONTROLLER, CapabilityId::RgbFixedColor);
        // No channel means the controller has not told this daemon what it is.
        // The reason the capability record carries is the whole content of the
        // card: there is nothing to control and nothing to pretend about.
        let Some(shown) = self.shown_channel() else {
            return div().child(
                Note::new(
                    NoteLevel::Warning,
                    fixed.message().cloned().unwrap_or_else(|| {
                        "No lighting controller answered. Lighting is read-only until it does."
                            .into()
                    }),
                )
                .render(),
            );
        };
        let Some(editor) = self.lighting.channel(shown).cloned() else {
            return div();
        };
        let every = self.rows.lighting_focus().is_none();

        let mut targets = Vec::with_capacity(channels.len() + 1);
        targets.push(self.target_segment(None, tabs.target(0), cx));
        for (index, channel) in channels.iter().enumerate() {
            targets.push(self.target_segment(Some(*channel), tabs.target(index + 1), cx));
        }

        // Shown all together while they differ, the editor carries the first
        // channel's look. Saying so is what keeps the next edit from
        // surprising anyone: it gives every channel that look.
        let differ = every
            && channels.iter().any(|channel| {
                self.lighting
                    .channel(*channel)
                    .is_some_and(|other| !other.same_look(&editor))
            });

        panel_surface()
            .gap(space::LG)
            .child(field(
                "Channels",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(space::MD)
                    .gap_y(space::SM)
                    .min_w_0()
                    .child(segmented("lighting-target", targets))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(text::LABEL_SM)
                            .text_color(color::TEXT_MUTED.hsla())
                            .child(self.plugged_in(channels)),
                    ),
            ))
            .when(differ, |card| {
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .text_size(text::LABEL_SM)
                        .text_color(color::TEXT_MUTED.hsla())
                        .child(icon(Icon::InfoCircle, GLYPH_TILE_ICON, color::ACCENT.hsla()))
                        .child(format!(
                            "The channels differ. This shows channel {shown}, and a change here sets every channel to it."
                        )),
                )
            })
            .child(self.channel_editor(&editor, tabs, cx))
            .children(
                channels
                    .iter()
                    .filter_map(|channel| self.change_notice(Domain::Lighting(*channel))),
            )
    }

    /// What is plugged into the channel the switch has chosen, as the
    /// controller reported it.
    ///
    /// Beside the switch rather than in it: the segments name the channels,
    /// and this is the one thing about them the switch cannot show.
    fn plugged_in(&self, channels: &[u8]) -> String {
        let reported = self.link.lighting_channels();
        let headline = |channel: u8| {
            reported
                .iter()
                .find(|state| state.channel == channel)
                .map(channel_headline)
        };
        match self.rows.lighting_focus() {
            Some(channel) => headline(channel).unwrap_or_default(),
            None => {
                let names: Vec<String> = channels.iter().filter_map(|c| headline(*c)).collect();
                match names.first() {
                    Some(first)
                        if names.len() == channels.len()
                            && names.len() > 1
                            && names.iter().all(|name| name == first) =>
                    {
                        format!("{first} on all {} channels", names.len())
                    }
                    _ => format!("{} channels", channels.len()),
                }
            }
        }
    }

    /// One segment of the channel switch: every channel at once, or one.
    fn target_segment(
        &self,
        channel: Option<u8>,
        tab_index: isize,
        cx: &mut Context<Self>,
    ) -> Segment {
        let chosen = self.rows.lighting_focus() == channel;
        let (key, label, mark): (String, String, AnyElement) = match channel {
            Some(channel) => {
                let glow = self
                    .lighting
                    .channel(channel)
                    .map(Glow::of)
                    .unwrap_or(Glow::Dark);
                (
                    format!("lighting-target-{channel}"),
                    format!("Channel {channel}"),
                    ring(glow, CHANNEL_RING).into_any_element(),
                )
            }
            None => {
                let glows: Vec<Glow> = self.lighting.channels().iter().map(Glow::of).collect();
                // The rings of every channel, overlapping: the segment that
                // edits them all shows them all.
                let overlap = CHANNEL_RING * 0.3;
                // Sized by hand: the negative margins that overlap the rings
                // leave the row no intrinsic width to measure.
                let width =
                    CHANNEL_RING + (CHANNEL_RING - overlap) * glows.len().saturating_sub(1) as f32;
                let stack = div().flex().flex_none().items_center().w(width).children(
                    glows.into_iter().enumerate().map(|(index, glow)| {
                        ring(glow, CHANNEL_RING).when(index > 0, |ring| ring.ml(-overlap))
                    }),
                );
                (
                    "lighting-target-all".to_string(),
                    "All".to_string(),
                    stack.into_any_element(),
                )
            }
        };
        segment(key, label, Some(mark), chosen, true, tab_index).on_click(cx.listener(
            move |shell, _, _, cx| {
                shell.interaction.dismiss();
                shell.rows.focus_lighting(channel);
                cx.notify();
            },
        ))
    }

    /// The editor for the channel shown: its mode, then what that mode uses.
    fn channel_editor(
        &self,
        editor: &ChannelEditor,
        tabs: LightingTabs,
        cx: &mut Context<Self>,
    ) -> Div {
        let fixed = self
            .link
            .control_state(RGB_CONTROLLER, CapabilityId::RgbFixedColor);
        let effects = self
            .link
            .control_state(RGB_CONTROLLER, CapabilityId::RgbEffects);
        // Every control here writes by itself, so every one of them carries
        // the capability the pending mode needs: an effect refused on a
        // controller that accepts a fixed color has to say so on the controls
        // that would have sent the effect.
        let write = if matches!(editor.mode, LightingMode::Effect(_)) {
            effects.clone()
        } else {
            fixed.clone()
        };
        let enabled = write.is_enabled();
        let channel = editor.channel;

        // Off last: it is where the operator goes to stop, not where the
        // choice starts. An unproven effect is absent rather than disabled,
        // because a disabled entry still claims the feature exists here.
        let mut modes: Vec<LightingMode> = LightingMode::all(effects.is_enabled())
            .into_iter()
            .filter(|mode| *mode != LightingMode::Off)
            .collect();
        modes.push(LightingMode::Off);
        let mut mode_segments = Vec::with_capacity(modes.len());
        for (index, mode) in modes.into_iter().enumerate() {
            let allowed = match mode {
                LightingMode::Effect(_) => effects.is_enabled(),
                _ => fixed.is_enabled(),
            };
            let element = segment(
                format!("lighting-mode-{}", mode.value()),
                mode.label(),
                None,
                editor.mode == mode,
                allowed,
                tabs.mode(index),
            );
            mode_segments.push(if allowed {
                element.on_click(cx.listener(move |shell, _, _, cx| {
                    shell.edit_lighting(|editor| editor.mode = mode, cx)
                }))
            } else {
                element
            });
        }

        let mut form = div()
            .flex()
            .flex_col()
            .gap(space::LG)
            .w_full()
            .min_w_0()
            .child(field("Mode", segmented("lighting-mode", mode_segments)));

        if editor.mode.uses_color() {
            let current = editor.color.clone();
            let palette = palette_row(
                "lighting",
                &current,
                enabled,
                |index| tabs.swatch(index),
                |cell, value| {
                    cell.on_click(cx.listener(move |shell, _, _, cx| {
                        shell.edit_lighting(|editor| editor.color = digits(value), cx)
                    }))
                },
            );
            let mut strip = hue_strip(
                "lighting-hue",
                &current,
                enabled,
                tabs.hue(),
                self.interaction.hue_sink(channel, enabled),
            );
            if enabled {
                let hue = parse_hex_color(&current).ok().and_then(hue_of);
                strip = strip.on_key_down(cx.listener(
                    move |shell, event: &gpui::KeyDownEvent, _, cx| {
                        let from = hue.unwrap_or(0.0);
                        let to = match event.keystroke.key.as_str() {
                            "left" | "down" => (from - HUE_STEP).max(0.0),
                            "right" | "up" => (from + HUE_STEP).min(360.0),
                            "home" => 0.0,
                            "end" => 360.0,
                            _ => return,
                        };
                        shell.edit_lighting(|editor| editor.color = digits(hue_color(to)), cx);
                    },
                ));
            }
            form = form.child(field(
                "Color",
                div()
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .w_full()
                    .child(palette)
                    .child(strip),
            ));
        }
        if editor.mode.uses_brightness() {
            form = form.child(field(
                "Brightness",
                self.brightness_slider(
                    LightingRow::Channel(channel),
                    editor.brightness,
                    write.clone(),
                    tabs.brightness(),
                    cx,
                ),
            ));
        }
        if editor.mode.uses_speed() {
            let mut speeds = Vec::new();
            for (index, speed) in EffectSpeed::ALL.into_iter().enumerate() {
                let element = segment(
                    format!("lighting-speed-{}", speed.key()),
                    speed.label(),
                    None,
                    editor.speed == speed,
                    enabled,
                    tabs.speed(index),
                );
                speeds.push(if enabled {
                    element.on_click(cx.listener(move |shell, _, _, cx| {
                        shell.edit_lighting(|editor| editor.speed = speed, cx)
                    }))
                } else {
                    element
                });
            }
            form = form.child(field("Speed", segmented("lighting-speed", speeds)));
        }
        if editor.mode.uses_direction() {
            let mut directions = Vec::new();
            for (index, direction) in EffectDirection::ALL.into_iter().enumerate() {
                let element = segment(
                    format!("lighting-direction-{}", direction.key()),
                    direction.label(),
                    None,
                    editor.direction == direction,
                    enabled,
                    tabs.direction(index),
                );
                directions.push(if enabled {
                    element.on_click(cx.listener(move |shell, _, _, cx| {
                        shell.edit_lighting(|editor| editor.direction = direction, cx)
                    }))
                } else {
                    element
                });
            }
            form = form.child(field(
                "Direction",
                segmented("lighting-direction", directions),
            ));
        }

        // A pending program that cannot be built is the one refusal no control
        // carries: each field names what is wrong with its own value, and this
        // names what is wrong with the combination. Nothing is sent while it
        // stands.
        form.children(
            editor
                .program()
                .err()
                .map(|error| Note::new(NoteLevel::Warning, error.to_string()).render()),
        )
        .children(write.message().cloned().map(quiet))
    }

    /// Send one channel's pending program, unless it is already showing it.
    ///
    /// Nothing is sent when the program cannot be built. The control holding
    /// the unusable value already names the problem, and a command the daemon
    /// would refuse would answer it with a sentence about the channel instead.
    ///
    /// The comparison against what the daemon committed does not replace the
    /// daemon's own deduplication, which still runs and is still the authority.
    /// It is what keeps an edit that lands back on the current value from
    /// costing a request, a reply and a polling cycle.
    pub(crate) fn send_lighting(&mut self, channel: u8) -> bool {
        let Some(program) = self
            .lighting
            .channel(channel)
            .and_then(|editor| editor.program().ok())
        else {
            return false;
        };
        let committed = self
            .link
            .lighting_channels()
            .iter()
            .find(|state| state.channel == channel)
            .and_then(|state| state.committed.as_ref());
        if committed == Some(&program) {
            return false;
        }
        self.feed.send(Command::ApplyLighting {
            command: LightingCommand { channel, program },
            expect_revision: self.expected_revision(Domain::Lighting(channel)),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel_state(channel: u8, accessories: &[&str]) -> ChannelState {
        ChannelState {
            channel,
            accessories: accessories.iter().map(|name| name.to_string()).collect(),
            committed: None,
            revision: kori_core::ipc::Revision::initial(),
        }
    }

    /// The tile is subtitled by what the controller answered, never by a type
    /// this product guessed. The controller returns an accessory identifier
    /// and a name for it, and nothing in that answer says whether the thing is
    /// a fan, a strip or anything else, so the line never claims one.
    #[test]
    fn a_channel_is_described_by_what_the_controller_answered() {
        let one = channel_state(1, &["HUE 2 LED Strip 300 mm"]);
        assert_eq!(channel_headline(&one), "HUE 2 LED Strip 300 mm");

        let many = channel_state(2, &["AER RGB 2 120 mm", "AER RGB 2 140 mm"]);
        assert_eq!(channel_headline(&many), "2 accessories");

        let empty = channel_state(3, &[]);
        assert_eq!(channel_headline(&empty), "No accessory reported");
    }

    #[test]
    fn a_ring_is_dark_whenever_the_channel_shows_nothing() {
        let mut editor = ChannelEditor::new(1);
        editor.color = "339CFF".to_string();
        editor.brightness = 50;
        assert_eq!(Glow::of(&editor), Glow::Solid(Color::rgb(0x339cff), 0.5));

        editor.brightness = 0;
        assert_eq!(Glow::of(&editor), Glow::Dark, "zero brightness is dark");

        editor.brightness = 100;
        editor.mode = LightingMode::Off;
        assert_eq!(Glow::of(&editor), Glow::Dark, "off is dark");

        editor.mode = LightingMode::Fixed;
        editor.color = "12".to_string();
        assert_eq!(Glow::of(&editor), Glow::Dark, "an unreadable color is dark");

        editor.mode = LightingMode::Effect(LightingEffect::SpectrumWave);
        assert_eq!(Glow::of(&editor), Glow::Spectrum(1.0));
    }
}
