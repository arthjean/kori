// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where every screen control sits in keyboard traversal order.
//!
//! Each row of a screen reserves a whole block of stops rather than sharing one
//! detail range: an open row's controls sit above the next row, so a shared
//! range would make Tab jump past a row and come back to it. The offsets inside
//! a block are named rather than counted at the call site, and they are
//! reserved whether or not the control renders, so a mode that hides two of
//! them cannot renumber the rest.
//!
//! The tests below are what makes the arithmetic safe to read: they collect the
//! stops as each screen emits them and assert the sequence is strictly
//! increasing, rather than restating the numbers a second time.

use kori_core::profile::Channel;

use kori_core::display::DisplayMode;
use kori_core::lighting::{EffectDirection, EffectSpeed, LightingEffect};

use crate::display::DisplayColorField;

use super::swatch::PALETTE;

/// First tab index available to a screen's own controls.
pub const SCREEN_TAB_BASE: isize = 10;
/// First tab stop of the rows of an open menu.
///
/// A reserved range far above every screen stop rather than the trigger's own
/// index, which every option row and every swatch used to take. This module
/// asserts that no two controls share a stop, and a list of six options sharing
/// one was that invariant broken in the one place the tests did not look. One
/// range serves every menu because one popover is open at a time.
pub const MENU_TAB_BASE: isize = 1_000;
/// Tab stops of the Cooling screen, in traversal order.
///
/// Top to bottom as the screen draws them: the offer to hand the hardware the
/// curve when it runs something else, the curve switch, the plot, the way
/// back, then the profile. The plot reserves one stop per channel although one
/// is drawn at a time, so the stop a channel's plot takes never depends on
/// which one is showing.
pub const COOLING_TAB_USE_CURVE: isize = SCREEN_TAB_BASE;
/// The curve switch: one stop per channel.
pub const COOLING_TAB_CURVE_SWITCH: isize = COOLING_TAB_USE_CURVE + 1;
/// One plot stop per channel.
pub const COOLING_TAB_EDITOR: isize = COOLING_TAB_CURVE_SWITCH + 2;
/// There is no Apply stop: an edit reaches the hardware on its own.
pub const COOLING_TAB_REVERT: isize = COOLING_TAB_EDITOR + 2;
pub const COOLING_TAB_PROFILE: isize = COOLING_TAB_REVERT + 1;
pub const COOLING_TAB_SAVE: isize = COOLING_TAB_PROFILE + 1;
pub const COOLING_TAB_DELETE: isize = COOLING_TAB_SAVE + 1;

/// The index of `channel` in the Cooling screen's per-channel stops.
fn channel_index(channel: Channel) -> isize {
    match channel {
        Channel::Pump => 0,
        Channel::Fan => 1,
    }
}

/// The stop of one segment of the curve switch.
pub fn cooling_switch_tab(channel: Channel) -> isize {
    COOLING_TAB_CURVE_SWITCH + channel_index(channel)
}

/// The stop of one channel's plot.
pub fn cooling_editor_tab(channel: Channel) -> isize {
    COOLING_TAB_EDITOR + channel_index(channel)
}
/// Tab stops of the Lighting screen, in traversal order.
///
/// Top to bottom as the screen draws them. The controller card: which channels
/// the editor shows (every channel, then each one), the mode, the palette, the
/// hue strip, the brightness, the speed and the direction. Then the panel
/// card: its mode, its brightness, its two readings, its seven colors, the
/// file picker and the recovery button.
///
/// Every group reserves a stop for each control it can ever render, so a mode
/// that hides the speed or two of the panel's colors does not renumber what
/// follows. The first group is as wide as the controller reported, so a
/// controller answering with more channels than expected pushes everything
/// after it down instead of colliding with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightingTabs {
    channels: usize,
}

/// The most modes a channel offers: a fixed color, every validated effect, and
/// off.
const CHANNEL_MODES: isize = 2 + LightingEffect::ALL.len() as isize;

impl LightingTabs {
    pub fn new(channels: usize) -> Self {
        Self { channels }
    }

    /// Every channel at once at index 0, then each channel in the order the
    /// controller reported them.
    pub fn target(self, index: usize) -> isize {
        SCREEN_TAB_BASE + index as isize
    }

    fn after_targets(self) -> isize {
        self.target(self.channels + 1)
    }

    pub fn mode(self, index: usize) -> isize {
        self.after_targets() + index as isize
    }

    pub fn swatch(self, index: usize) -> isize {
        self.mode(0) + CHANNEL_MODES + index as isize
    }

    pub fn hue(self) -> isize {
        self.swatch(PALETTE.len())
    }

    pub fn brightness(self) -> isize {
        self.hue() + 1
    }

    pub fn speed(self, index: usize) -> isize {
        self.brightness() + 1 + index as isize
    }

    pub fn direction(self, index: usize) -> isize {
        self.speed(EffectSpeed::ALL.len()) + index as isize
    }

    pub fn lcd_mode(self, index: usize) -> isize {
        self.direction(EffectDirection::ALL.len()) + index as isize
    }

    pub fn lcd_brightness(self) -> isize {
        self.lcd_mode(DisplayMode::ALL.len())
    }

    pub fn lcd_metric(self, slot: usize) -> isize {
        self.lcd_brightness() + 1 + slot as isize
    }

    /// One stop per color field, by its place in [`DisplayColorField::ALL`].
    pub fn lcd_color(self, index: usize) -> isize {
        self.lcd_metric(2) + index as isize
    }

    /// The file picker, which only image mode renders.
    pub fn lcd_image(self) -> isize {
        self.lcd_color(DisplayColorField::ALL.len())
    }

    /// The one action the panel still carries, and only while it is faulted.
    ///
    /// Not an Apply: an edit is already on its way. A stopped stream is the
    /// one state no edit can clear, because nothing about the preset changed
    /// when the transfer failed, so it takes a deliberate activation.
    pub fn lcd_resume(self) -> isize {
        self.lcd_image() + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::Destination;

    /// Every stop the Lighting screen can emit, in the order it draws them,
    /// with every control any mode can render.
    fn lighting_stops(channels: usize) -> Vec<isize> {
        let tabs = LightingTabs::new(channels);
        let mut stops: Vec<isize> = (0..=channels).map(|index| tabs.target(index)).collect();
        stops.extend((0..CHANNEL_MODES as usize).map(|index| tabs.mode(index)));
        stops.extend((0..PALETTE.len()).map(|index| tabs.swatch(index)));
        stops.extend([tabs.hue(), tabs.brightness()]);
        stops.extend((0..EffectSpeed::ALL.len()).map(|index| tabs.speed(index)));
        stops.extend((0..EffectDirection::ALL.len()).map(|index| tabs.direction(index)));
        stops.extend((0..DisplayMode::ALL.len()).map(|index| tabs.lcd_mode(index)));
        stops.push(tabs.lcd_brightness());
        stops.extend((0..2).map(|slot| tabs.lcd_metric(slot)));
        stops.extend((0..DisplayColorField::ALL.len()).map(|index| tabs.lcd_color(index)));
        stops.extend([tabs.lcd_image(), tabs.lcd_resume()]);
        stops
    }

    #[test]
    fn every_lighting_control_keeps_traversal_order_equal_to_visual_order() {
        for channels in 0..8usize {
            let stops = lighting_stops(channels);
            let mut sorted = stops.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(
                stops, sorted,
                "{channels} channels: no two controls share a stop, and they run in visual order"
            );
            assert!(stops.iter().all(|stop| *stop >= SCREEN_TAB_BASE));
        }
    }

    #[test]
    fn every_cooling_control_keeps_traversal_order_equal_to_visual_order() {
        // The stops the screen emits, in the order they are drawn, with both
        // plots although one shows at a time.
        let mut indices: Vec<isize> = vec![COOLING_TAB_USE_CURVE];
        indices.extend([
            cooling_switch_tab(Channel::Pump),
            cooling_switch_tab(Channel::Fan),
            cooling_editor_tab(Channel::Pump),
            cooling_editor_tab(Channel::Fan),
            COOLING_TAB_REVERT,
            COOLING_TAB_PROFILE,
            COOLING_TAB_SAVE,
            COOLING_TAB_DELETE,
        ]);

        let mut sorted = indices.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            indices, sorted,
            "no two cooling controls share a stop, and they run in visual order"
        );
        assert!(
            indices.iter().all(
                |index| *index >= SCREEN_TAB_BASE && *index > Destination::Settings.tab_index()
            ),
            "screen controls come after every rail entry"
        );
    }

    /// A menu's rows take stops of their own, clear of every screen control.
    ///
    /// They used to take the trigger's index, so six options and the select
    /// that opened them all answered to one stop.
    #[test]
    fn an_open_menu_reaches_past_every_stop_a_screen_can_emit() {
        let widest = lighting_stops(16)
            .into_iter()
            .chain([COOLING_TAB_DELETE])
            .max()
            .expect("a screen emits stops");
        assert!(
            widest < MENU_TAB_BASE,
            "a controller with sixteen channels reaches {widest}, into the menu range"
        );
    }

    #[test]
    fn rail_tab_order_is_stable_and_precedes_screen_controls() {
        let mut indices: Vec<isize> = Destination::PRIMARY
            .into_iter()
            .chain([Destination::Settings])
            .map(Destination::tab_index)
            .collect();
        let sorted = {
            let mut copy = indices.clone();
            copy.sort();
            copy
        };
        assert_eq!(indices, sorted, "rail order must match visual order");

        indices.dedup();
        assert_eq!(indices.len(), 4, "every entry needs its own tab stop");
        assert!(indices.iter().all(|index| *index < SCREEN_TAB_BASE));
    }
}
