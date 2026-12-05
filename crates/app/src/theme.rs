// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! Centralized design tokens.
//!
//! Every color, size and font used by a component comes from here, so the
//! interface can be checked as a system: the contrast tests below run against
//! these values, not against a screenshot.
//!
//! The system is Paneflow's, taken whole rather than sampled: its Classic
//! interface style (the edge-to-edge shell, the Settings kit, the menu
//! contract) and its Cursor Dark preset (`cursor_dark_ui` in
//! `src-app/src/theme/builtin.rs`), as `DESIGN.md` in that repository states
//! them. Where a role is a translucent wash in Paneflow, the value here is that
//! wash composited over the surface it is drawn on, measured on a capture of
//! Paneflow 0.20.0 at 100% scale on 2026-12-02, so the contrast tests below can
//! read it as one opaque color. Nothing here reuses a vendor logo, asset or
//! wordmark.

use gpui::{Font, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Rgba, Styled, px};
use std::sync::Arc;

/// Product name shown in the shell. Deliberately not a vendor trademark.
pub const PRODUCT_NAME: &str = "Kori";
/// The identifier the window hands to the compositor, and the one
/// `packaging/desktop/kori.desktop` declares as `StartupWMClass`. A desktop
/// finds an icon for a window by matching these two strings, so they are one
/// constant and a test, not two spellings that happen to agree today.
pub const APP_ID: &str = "kori";
/// Shown wherever the product identifies itself.
pub const UNOFFICIAL_NOTICE: &str = "Unofficial. Not affiliated with or endorsed by NZXT.";

/// One color token, kept as packed RGB so contrast can be computed on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(value: u32) -> Self {
        Self(value)
    }

    /// Relative luminance, per WCAG 2.1.
    pub fn luminance(self) -> f32 {
        fn channel(value: f32) -> f32 {
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        let r = channel(((self.0 >> 16) & 0xff) as f32 / 255.0);
        let g = channel(((self.0 >> 8) & 0xff) as f32 / 255.0);
        let b = channel((self.0 & 0xff) as f32 / 255.0);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// WCAG contrast ratio between two tokens, from 1.0 to 21.0.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        let (lighter, darker) = if a > b { (a, b) } else { (b, a) };
        (lighter + 0.05) / (darker + 0.05)
    }

    pub fn hsla(self) -> Hsla {
        Rgba {
            r: ((self.0 >> 16) & 0xff) as f32 / 255.0,
            g: ((self.0 >> 8) & 0xff) as f32 / 255.0,
            b: (self.0 & 0xff) as f32 / 255.0,
            a: 1.0,
        }
        .into()
    }

    /// The ink to draw on top of this color.
    ///
    /// Every other pairing in this file is two tokens checked against each
    /// other once, in the tests below. This one cannot be: the color under the
    /// glyph is whatever the operator sent to a channel or set as the panel's
    /// background, so the choice has to be made at paint time. Picking the
    /// better of the two extremes of the palette never drops under 4:1, which
    /// `readable_ink_clears_the_non_text_bar_on_any_color` measures over the
    /// whole cube rather than over the colors this product happens to offer.
    pub fn readable_ink(self) -> Self {
        if self.contrast(color::TEXT_ON_SOLID) >= self.contrast(color::RAIL) {
            color::TEXT_ON_SOLID
        } else {
            color::RAIL
        }
    }

    /// The same color at reduced opacity, for overlays and disabled fills.
    pub fn alpha(self, alpha: f32) -> Hsla {
        let mut hsla = self.hsla();
        hsla.a = alpha.clamp(0.0, 1.0);
        hsla
    }
}

/// A color the operator sent to a channel or to the panel, as a theme token.
///
/// The conversion lives here rather than at each call site because this is the
/// type that owns the packed form: a hand-rolled shift-and-or beside every
/// contrast check is the same expression written four times, and one of the
/// four getting the channel order wrong is a defect nothing would catch.
impl From<kori_core::lighting::Rgb> for Color {
    fn from(color: kori_core::lighting::Rgb) -> Self {
        Self::rgb((u32::from(color.r) << 16) | (u32::from(color.g) << 8) | u32::from(color.b))
    }
}

/// The palette: Paneflow's Cursor Dark preset, role for role.
pub mod color {
    use super::Color;

    /// The shell: title band, navigation rail and the window ground. Cursor
    /// Dark's `surface`, which is also its title bar color.
    pub const RAIL: Color = Color::rgb(0x181818);
    /// The page the screens are laid on. Cursor Dark's `base`.
    ///
    /// Darker than the rail beside it: the Classic shell separates the two
    /// with a hairline rather than with an inset card, and the page reads as
    /// the deeper well the cards sit in.
    pub const SURFACE: Color = Color::rgb(0x141414);
    /// A card on the page. Paneflow's `kit::group` paints white at 0.031 over
    /// the page; this is that composite.
    pub const PANEL: Color = Color::rgb(0x1b1b1b);
    /// The edge of a card: the text color at 0.04 over it, `kit::rule`.
    pub const CARD_EDGE: Color = Color::rgb(0x242424);
    /// Input and control fill: a select trigger, a secondary button. Measured
    /// on Paneflow's select trigger.
    pub const CONTROL: Color = Color::rgb(0x272727);
    /// The same fill under the pointer: [`CONTROL`] moved 6% toward [`TEXT`],
    /// which is Paneflow's `select_trigger` and `secondary_button` alike.
    pub const CONTROL_HOVER: Color = Color::rgb(0x333333);
    /// Hairlines: the rail divider, the title band rule, a control's edge.
    /// Cursor Dark's `border`.
    pub const SEPARATOR: Color = Color::rgb(0x292929);
    /// Surface a floating menu is drawn on: `surface` lifted by 0.035 in HSL
    /// lightness, Paneflow's `select_menu_surface`.
    pub const MENU: Color = Color::rgb(0x212121);
    /// The empty part of a track: the text color at 0.14 over a card, which is
    /// Paneflow's `kit` switch track when off.
    pub const TRACK: Color = Color::rgb(0x393939);

    /// Cursor Dark's `accent`, its pale blue. Links, selected metadata and
    /// data: the readings, the curve, the history. Never a fill under text.
    pub const ACCENT: Color = Color::rgb(0xa0d0f0);
    /// Paneflow's toggle blue: the filled part of a track a pointer drags.
    pub const SWITCH: Color = Color::rgb(0x339cff);
    /// A solid action under a white label: Paneflow's update blue, the one
    /// blue of its palette that holds white at 4.5:1.
    pub const SOLID: Color = Color::rgb(0x1a6ff6);
    /// The same fill under the pointer, 0.05 darker as `solid_button` does.
    pub const SOLID_HOVER: Color = Color::rgb(0x0961ed);
    /// Focus ring. Paneflow's `FOCUS_BLUE`.
    pub const FOCUS: Color = Color::rgb(0x007aff);

    /// The wordmark's five bands, top to bottom: ice at the crown down to the
    /// action blue at the foot. The pixel build is Mistral's logo's, the
    /// colors are not: its yellow-to-red ramp is that company's identity, and
    /// a cold ramp is what a cooling tool's own name should wear. Each step is
    /// a token already in this palette but the middle one, which sits halfway
    /// between its neighbors.
    pub const WORDMARK: [Color; 5] = [
        Color::rgb(0xe0f6ff),
        ACCENT,
        Color::rgb(0x66b3f0),
        SWITCH,
        SOLID,
    ];

    /// Cursor Dark's `text`. Hue-free, as every neutral of the shell is.
    pub const TEXT: Color = Color::rgb(0xf0f0f0);
    /// Cursor Dark's `muted`: secondary text, icons at rest, eyebrows.
    pub const TEXT_MUTED: Color = Color::rgb(0x9d9d9d);
    pub const TEXT_DISABLED: Color = Color::rgb(0x6b6b6b);
    /// Text drawn on top of a solid fill.
    pub const TEXT_ON_SOLID: Color = Color::rgb(0xffffff);

    /// Cursor Dark's `vc_added`.
    pub const SUCCESS: Color = Color::rgb(0x57d992);
    /// The update button's marks: the dot of a waiting download and the
    /// filled part of the progress ring are the accent, the check badge of a
    /// staged update is the success green, and the check inside the badge is
    /// the rail it sits on.
    pub const UPDATE_DOT: Color = ACCENT;
    pub const UPDATE_RING: Color = ACCENT;
    pub const UPDATE_BADGE: Color = SUCCESS;
    /// The ring's empty part: the text color at 0.14, as [`TRACK`] is on a
    /// card, here over the rail.
    pub const UPDATE_RING_TRACK: f32 = 0.14;
    /// Cursor Dark's `vc_modified`.
    pub const WARNING: Color = Color::rgb(0xffd166);
    /// The word a failure is named in: an error, a stalled channel, a device
    /// that did not answer. A text color, held to the full 4.5:1 on every
    /// surface it is written on, which is why it is a light red rather than a
    /// saturated one. Cursor Dark's `vc_deleted`, which is the same tradeoff.
    pub const DANGER: Color = Color::rgb(0xff6f6a);

    /// Fill of a destructive action. Paneflow's fixed `#ff453a`, the system
    /// red, under a white label.
    ///
    /// Deliberately *not* [`DANGER`]. That token is a word on a surface and is
    /// held to the body-text bar; this one is a surface a word sits on, and the
    /// two cannot be the same color without one of them failing its own job.
    pub const DESTRUCTIVE: Color = Color::rgb(0xff453a);
    /// The same fill under the pointer, 0.05 darker in HSL lightness as
    /// Paneflow's `solid_button` does. Deepening rather than lifting is what
    /// keeps the white label above 3:1.
    pub const DESTRUCTIVE_HOVER: Color = Color::rgb(0xff2d20);
    /// Text drawn on top of a destructive fill.
    pub const TEXT_ON_DESTRUCTIVE: Color = Color::rgb(0xffffff);

    /// The entities the Monitoring charts plot: three steps of the
    /// wordmark's blue, told apart by lightness rather than by hue.
    ///
    /// Color follows the entity, never its rank: the CPU is this ice in every
    /// chart that draws it. Lightness is the one dimension every form of
    /// color blindness keeps, and no cool trio of hues survives it: blue and
    /// violet collapse under protanopia and deuteranopia whatever their steps
    /// (worst separation 1.0 to 3.7 in the dataviz validator). Run through
    /// that validator on the card surface, these three clear the all-pairs
    /// checks that tell series apart (worst CVD separation 15.5, worst
    /// normal-vision 17.1) and each holds 3:1 on the card. The validator's
    /// lightness band and chroma floor, which keep a multi-hue palette even,
    /// are what this trio knowingly leaves: the ice is near white by design.
    /// The legend beside the chart names each one, so identity is never
    /// carried by the shade alone.
    pub const SERIES_CPU: Color = Color::rgb(0xc4e6ff);
    pub const SERIES_GPU: Color = Color::rgb(0x4aa3ff);
    pub const SERIES_COOLANT: Color = Color::rgb(0x2563eb);
    /// "Changed by ..." under a control another client changed.
    ///
    /// Not a warning: nothing is wrong, someone else acted. A blue apart from
    /// the solid action blue and the focus ring, light enough to read as
    /// body-sized text on a card and on a lit row.
    pub const EXTERNAL_CHANGE: Color = Color::rgb(0x7ab8ff);
    /// A gridline: one step off the card, solid, recessive.
    pub const GRID: Color = Color::rgb(0x2a2a2a);
    /// The overview dials' ramp, from the foot of the scale to its end: the
    /// wordmark's bands read upward, deep blue at zero to ice at the limit.
    ///
    /// Bound to the scale, not to the arc: a point of the dial takes the
    /// color of where it sits on the whole sweep, so a low reading is a short
    /// stroke of deep blue and only a high one reaches the light end. A ramp
    /// stretched over whatever the arc reached squeezed both ends of it into
    /// a few pixels at a low reading, which read as two dots.
    ///
    /// The panel's default bands take the two ends of this same ramp, so the
    /// glass and the window wear one palette.
    pub const GAUGE: [Color; 5] = [
        WORDMARK[4],
        WORDMARK[3],
        WORDMARK[2],
        WORDMARK[1],
        WORDMARK[0],
    ];

    /// The wash under a line of the trend chart, at the line's own height:
    /// its color at this alpha, gone by [`CHART_AREA_FADE`] of the way to the
    /// baseline. Faint and short enough that three of them laid over one
    /// another stay a tint rather than pooling into a block at the foot.
    pub const CHART_AREA: f32 = 0.12;
    pub const CHART_AREA_FADE: f32 = 0.75;
    /// The halo around the dot that marks where a line is now.
    pub const CHART_HALO: f32 = 0.24;
    /// The wash under the cooling curve, at its highest node: deeper than a
    /// trend line's, since there is one curve on the plot rather than three.
    pub const CURVE_AREA: f32 = 0.22;
    /// The edge around a dot of content color, white at this alpha: enough to
    /// keep a black or a near-black dot from dissolving into the card, faint
    /// enough not to tint a light one.
    pub const SWATCH_OUTLINE: f32 = 0.10;
    /// The halo a lit channel ring casts, its own color at this alpha.
    pub const RING_GLOW: f32 = 0.45;
    /// A banner that offers an action rather than warns: the switch blue at
    /// this alpha.
    pub const OFFER_WASH: f32 = 0.10;

    /// The translucent washes every row, menu item and nav entry is lit with.
    ///
    /// Paneflow has one highlight material: an alpha of the text color, never a
    /// per-component fill. A row of a card takes `kit::Ink::hover` and
    /// `pressed`, a menu row the menu contract's 0.06, and a navigation entry
    /// the sidebar hover tint, which the Settings navigation also uses for the
    /// page that is open.
    pub const WASH_HOVER: f32 = 0.05;
    /// A segmented switch: its track, and the indicator under the chosen tab.
    /// coss ui's dark `bg-muted` and `bg-input`, white at 4% and 8%, taken
    /// here as the same alpha of the text color every other wash uses.
    pub const TAB_TRACK: f32 = 0.04;
    pub const TAB_INDICATOR: f32 = 0.08;
    pub const WASH_SELECTED: f32 = 0.09;
    pub const MENU_HOVER: f32 = 0.06;
    pub const NAV_WASH: f32 = 0.10;
    /// The entry of the main rail the operator is standing in: Paneflow's
    /// `sidebar_tab_active_background`, a step above the hover wash so the two
    /// read apart.
    pub const NAV_ACTIVE: f32 = 0.16;
    /// A caption button at rest, under the pointer and pressed: Paneflow's
    /// Linux caption washes of the text color.
    pub const CAPTION_REST: f32 = 0.08;
    pub const CAPTION_HOVER: f32 = 0.16;
    pub const CAPTION_PRESSED: f32 = 0.24;
}

/// Type scale, Paneflow's `ui_primitives` constants plus its two headings.
pub mod text {
    use gpui::{Pixels, px};

    /// Micro chips and hints.
    pub const LABEL_XS: Pixels = px(10.0);
    /// Eyebrows, section heads and group labels.
    pub const LABEL_SM: Pixels = px(11.0);
    /// Body text, the lines under a row title, and the size of the interface
    /// at its root.
    pub const BODY: Pixels = px(12.0);
    /// A row title that has to outrank body, and the page description.
    pub const BODY_EMPHASIS: Pixels = px(13.0);
    /// Card titles and empty-state titles.
    pub const TITLE: Pixels = px(14.0);
    /// Navigation rail entries and menu rows: Paneflow sets both at 14.
    pub const NAV: Pixels = px(14.0);
    /// Line height of a navigation entry.
    pub const NAV_LINE: Pixels = px(20.0);
    /// Line height of a row title, and of the lines under it.
    pub const ROW_LINE: Pixels = px(18.0);
    pub const LINE_SM: Pixels = px(16.0);
    pub const LINE_XS: Pixels = px(14.0);
    /// Line height of the page description.
    pub const BODY_LINE: Pixels = px(20.0);
    /// A large reading, where the number is the whole point of the tile.
    pub const READING: Pixels = px(20.0);
    /// The page heading.
    pub const HEADING: Pixels = px(26.0);
}

/// The line a text of `size` is set on when nothing sets one for it: the even
/// whole pixel nearest GPUI's default of 1.618 times the size.
///
/// The default itself is fractional, 19.4 for 12, and a fractional line puts
/// the baseline on a half pixel that rounds up at 100%: labels measured 1.5
/// above the middle of the glyph or the box beside them while measuring 0.25
/// at 200%. A whole line ends that, and an even one keeps the half-leading's
/// fraction the same at every size of line, so the text sits where the 16 that
/// was measured on the glass puts it. Rounded to the nearest even pixel rather
/// than shrunk, the layout every screen was drawn to moves by under a pixel.
pub fn line_for(size: Pixels) -> Pixels {
    let line = f32::from(size) * 1.618_034;
    px((line / 2.0).round() * 2.0)
}

/// Geist's vertical extent as GPUI places its baseline, per unit of size.
///
/// GPUI centers ascent plus descent in the line, so a baseline sits
/// `(ASCENT - DESCENT) / 2` of the size under the line's middle. These are
/// the face's `usWinAscent` and `usWinDescent` rather than its `hhea` 1.005
/// and 0.295: the `hhea` pair put a unit beside a 20-pixel reading a pixel
/// above the reading's baseline, measured on the glass at 100% and at 200%,
/// and the `win` pair matches every row that mixes sizes.
pub const FONT_ASCENT: f32 = 1.088;
pub const FONT_DESCENT: f32 = 0.262;

/// How far above the middle of its line GPUI leaves the middle of the
/// capitals, once it has rounded the baseline to the pixel grid: a pixel at
/// 100%, half of one at 200%, measured on the tabs, the legend and the curve's
/// bubble. A mark drawn by hand beside a text, a legend key or a bubble around
/// a painted label, is centered this much higher to meet the capitals.
pub const CAP_RISE: Pixels = px(0.5);

/// How far below the top of its own line a text of `size` has its baseline.
fn baseline_in_line(size: Pixels) -> f32 {
    f32::from(line_for(size)) / 2.0 + f32::from(size) * (FONT_ASCENT - FONT_DESCENT) / 2.0
}

/// How far to drop a text of `follower` size, laid top-aligned beside a text
/// of `lead` size, so the two share a baseline.
///
/// GPUI lays text out without a baseline to align on, so `items_baseline`
/// falls back to the boxes: a unit beside a reading sat 3 below it, and a
/// series name 1 above its value. Rows that mix sizes align their tops and
/// drop the smaller text by this, whole pixels so it lands on the grid.
pub fn baseline_drop(lead: Pixels, follower: Pixels) -> Pixels {
    px((baseline_in_line(lead) - baseline_in_line(follower)).round())
}

/// Set a text size together with its whole-pixel line.
///
/// Every text size in the interface goes through this, so no label is left on
/// GPUI's fractional default. A `line_height` set after it still wins, which is
/// how a control with a fixed line of its own keeps it.
pub trait TypeSize: Styled + Sized {
    fn type_size(self, size: Pixels) -> Self {
        self.text_size(size).line_height(line_for(size))
    }
}

impl<T: Styled> TypeSize for T {}

/// The interface face, bundled so every machine renders the same letters.
/// Paneflow sets it on the root element, the rail included.
pub const UI_FONT: &str = "Geist";

/// Spacing scale, in logical pixels.
pub mod space {
    use gpui::{Pixels, px};

    pub const XS: Pixels = px(4.0);
    pub const SM: Pixels = px(8.0);
    pub const MD: Pixels = px(12.0);
    pub const LG: Pixels = px(16.0);
    pub const XL: Pixels = px(24.0);
}

/// Minimum size of a pointer target a row offers, in logical pixels.
pub const TARGET_MIN: Pixels = px(40.0);

/// Width of the navigation rail, the same in the app and in Settings so the
/// shell never changes shape between the two.
///
/// Paneflow's Settings navigation is a fixed 300, and its Workspaces rail
/// resizes from 240 up, giving way so the panel beside it keeps its room.
/// Kori's rail does both: 300 once the page column has reached its 700-pixel
/// cap with room to spare, and down to Paneflow's 240 floor before the column
/// has to narrow, so a 920-pixel window still holds a device row on one line.
/// `shell::rail_width` resolves it.
pub const RAIL_WIDTH: Pixels = px(300.0);
pub const RAIL_MIN_WIDTH: Pixels = px(240.0);
/// Geometry of one navigation entry, Paneflow's sidebar row
/// (`app/sidebar/style.rs`): at least 32 tall, 8 in from the rail edge,
/// padded 7 by 6, 2 apart.
pub const NAV_ROW_HEIGHT: Pixels = px(32.0);
pub const NAV_ROW_MARGIN: Pixels = px(8.0);
pub const NAV_ROW_PADDING_X: Pixels = px(7.0);
pub const NAV_ROW_PADDING_Y: Pixels = px(6.0);
pub const NAV_ROW_GAP: Pixels = px(2.0);
/// Classic's `rail_row_radius`: 8 on a 32-pixel row, circular.
pub const NAV_ROW_RADIUS: Pixels = px(8.0);
/// A navigation glyph in Paneflow's 20-pixel folder slot.
///
/// A stated divergence from Paneflow's `sidebar_glyph_top`, which sets it
/// `ceil((20 - 15) / 2) = 3` from the top of the 20-pixel line. Measured on
/// the glass at 200%, that centers the glyph on the label's x-height, a full
/// pixel under the middle of its capitals, so the glyph read as sagging below
/// the word. A glyph beside mixed-case text is centered on the cap height, the
/// rule SF Symbols and Lucide are drawn to, and 2 puts it there in Geist at 14
/// on 20.
pub const NAV_ICON_SIZE: Pixels = px(15.0);
pub const NAV_ICON_SLOT: Pixels = px(20.0);
pub const NAV_ICON_TOP: Pixels = px(2.0);
/// Gap between the glyph slot and the label of a navigation entry.
pub const NAV_TITLE_GAP: Pixels = px(8.0);
/// The rail header above the destinations, Paneflow's `Workspaces` band: 36
/// tall, 8 in on both sides and 8 off its foot, its label another 10 in so it
/// starts where the row glyphs do.
///
/// Paneflow's 7 reaches the left of the glyph slot, but a 15-pixel glyph is
/// centered in that 20-pixel slot and its ink starts 3 further in, so the
/// heading and the wordmark above it stood 3 left of every glyph under them.
/// 10 puts all three on one edge, measured on the glass at 200%.
pub const RAIL_HEADER_HEIGHT: Pixels = px(36.0);
pub const RAIL_HEADER_INSET: Pixels = px(8.0);
pub const RAIL_HEADER_LABEL_INSET: Pixels = px(10.0);
/// What the header calls the list under it. Paneflow names its list
/// `Workspaces`; Kori's three destinations are views of the hardware.
pub const RAIL_HEADING: &str = "Hardware";
/// The footer under the destinations, Paneflow's: 9.5 above and below the
/// 36-pixel row that holds the Settings button.
pub const RAIL_FOOTER_PADDING: Pixels = px(9.5);
/// The Settings button at the foot of the rail: 36 square, radius 12, an
/// 18-pixel gear for optical balance with Paneflow's 20-pixel filter glyph.
pub const RAIL_BUTTON: Pixels = px(36.0);
pub const RAIL_BUTTON_RADIUS: Pixels = px(12.0);
pub const RAIL_BUTTON_GLYPH: Pixels = px(18.0);
/// The update button beside the gear. t3code's is a 32-pixel circle matched
/// to its own footer; Kori's takes the gear's 36 square and its radius, so
/// the two read as one row. The progress ring keeps t3code's 2-pixel inset
/// and its 1.5 stroke (`DesktopUpdateStatusIcon.tsx`), so its radius is 16
/// where t3code's is 14.
pub const UPDATE_RING_INSET: Pixels = px(2.0);
pub const UPDATE_RING_STROKE: Pixels = px(1.5);
/// The dot that says a download is waiting, at the glyph's top-right corner.
pub const UPDATE_DOT_SIZE: Pixels = px(7.0);
/// The check badge that says a restart finishes the update, at the glyph's
/// bottom-right corner, and the check drawn in it.
pub const UPDATE_BADGE_SIZE: Pixels = px(11.0);
pub const UPDATE_BADGE_GLYPH: Pixels = px(9.0);
/// How long the pointer rests on the button before the popover opens:
/// t3code's 150 ms (`SidebarUpdatePill.tsx`).
pub const UPDATE_POPOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(150);
/// The popover's width, and the longest note it shows before scrolling.
pub const UPDATE_POPOVER_WIDTH: Pixels = px(320.0);
pub const UPDATE_NOTES_MAX_HEIGHT: Pixels = px(180.0);
/// One full turn of the checking glyph, and of an indeterminate ring.
pub const UPDATE_SPIN: std::time::Duration = std::time::Duration::from_millis(1000);
/// The confirmation's width.
pub const CONFIRM_WIDTH: Pixels = px(360.0);
/// Indent of a group label in the navigation: the row margin plus its
/// padding plus the glyph's inset in its slot, so the label starts on the ink
/// of the glyphs under it, as the rail header does.
pub const NAV_GROUP_INDENT: Pixels = px(18.0);

/// Corner radius of a field: a select trigger, a color field. Classic's
/// settings control radius.
pub const RADIUS: Pixels = px(8.0);
/// Corner radius of a button: Paneflow's `kit::button` at its small size.
pub const BUTTON_RADIUS: Pixels = px(6.0);
/// Corner radius of a card: Paneflow's `kit::CARD_RADIUS`, circular.
pub const CARD_RADIUS: Pixels = px(12.0);
/// Inset of the rows inside a card of rows.
pub const CARD_ROW_INSET: Pixels = px(6.0);
/// Corner radius of a row inside a card of rows: concentric with the card
/// through the inset, `CARD_RADIUS - CARD_ROW_INSET`.
pub const ROW_RADIUS: Pixels = px(6.0);
/// Padding of a card whose content is fields or prose: a kit row's.
pub const CARD_PADDING_X: Pixels = px(16.0);
pub const CARD_PADDING_Y: Pixels = px(12.0);
/// Padding of one setting line: a title on the left, its control on the right.
pub const SETTING_ROW_PADDING_X: Pixels = px(16.0);
pub const SETTING_ROW_PADDING_Y: Pixels = px(12.0);
/// Width of the visible focus ring, in logical pixels.
pub const FOCUS_RING: Pixels = px(2.0);

/// The reading column a screen is laid out in: Paneflow's Settings column.
pub const COLUMN_MAX_WIDTH: Pixels = px(700.0);
pub const COLUMN_PADDING: Pixels = px(28.0);
/// Space between two sections of a page, and under the page heading:
/// `kit::SECTION_GAP`.
pub const BLOCK_GAP: Pixels = px(32.0);
/// Space between a section head and its card: `kit::SECTION_HEAD_GAP`.
pub const EYEBROW_GAP: Pixels = px(8.0);
/// Inset of the page heading and of every section head, so their letters
/// line up with the text of the rows below: `kit::TEXT_INSET`.
pub const TEXT_INSET: Pixels = px(17.0);

/// Height of one line of the device strip.
///
/// The strip is provenance, not content: it names which hardware answered and
/// in what state, above the readouts the screen is actually about. So the line
/// is sized like a caption rather than like a row.
pub const DEVICE_LINE_HEIGHT: Pixels = px(22.0);

/// Height of a control: a select, a color field, a slider, a button.
///
/// One height for all four, so a row that carries two different controls has
/// them on the same baseline: Paneflow's 28-pixel select trigger and small
/// `kit::button`, plus the focus ring reserved around them.
pub const CONTROL_HEIGHT: Pixels = px(32.0);
/// Inline padding of a value pill, inside its focus ring: Paneflow's
/// `select_trigger`, 9 from the visible edge to the value.
pub const PILL_PADDING_X: Pixels = px(9.0);
pub const BUTTON_HEIGHT: Pixels = px(32.0);
/// Width clamp of a select trigger.
pub const SELECT_MIN_WIDTH: Pixels = px(190.0);
pub const SELECT_MAX_WIDTH: Pixels = px(260.0);

/// A palette cell, focus ring included: the ring a chosen color wears sits
/// inside it, and the dot of the color inside that.
pub const SWATCH_CELL: Pixels = px(30.0);
pub const SWATCH_DOT: Pixels = px(18.0);
/// The hue strip: its rail, and the knob that rides it.
pub const HUE_TRACK: Pixels = px(10.0);
pub const HUE_KNOB: Pixels = px(18.0);
/// One of the panel's color chips: wide enough for "Background" over its
/// digits.
pub const COLOR_CHIP_WIDTH: Pixels = px(132.0);
/// The ring a lighting channel is drawn as at the head of its segment, and
/// the width of its band: two pixels, so it still reads as a ring and not as
/// a dot at this size.
pub const CHANNEL_RING: Pixels = px(12.0);
pub const CHANNEL_RING_WIDTH: Pixels = px(2.0);
/// How far a lit ring's halo spreads: half the ring, so the glow stays inside
/// the segment it lights.
pub const RING_GLOW_BLUR: Pixels = px(6.0);
/// The figures beside a slider, wide enough for "100%".
pub const READOUT_WIDTH: Pixels = px(40.0);

/// Geometry of a floating menu: Paneflow's menu contract, the same in every
/// interface style.
///
/// Radius 8 and 4 pixels of padding around 28-pixel rows of radius 4, so a row
/// sits concentric in the menu.
pub const MENU_RADIUS: Pixels = px(8.0);
pub const MENU_PADDING: Pixels = px(4.0);
pub const MENU_MIN_WIDTH: Pixels = px(200.0);
pub const MENU_MAX_WIDTH: Pixels = px(280.0);
pub const MENU_MAX_HEIGHT: Pixels = px(400.0);
pub const MENU_ROW_HEIGHT: Pixels = px(28.0);
pub const MENU_ROW_RADIUS: Pixels = px(4.0);
pub const MENU_ROW_INSET: Pixels = px(8.0);
pub const MENU_ROW_GAP: Pixels = px(0.0);
/// Side of the glyph on a menu trigger, and of the check on a chosen row.
pub const MENU_GLYPH_SIZE: Pixels = px(12.0);
pub const MENU_CHECK_SIZE: Pixels = px(14.0);
/// Gap between the control a menu belongs to and the menu itself.
pub const MENU_OFFSET: Pixels = px(4.0);

/// Window size the layout is designed for.
pub const WINDOW_WIDTH: Pixels = px(920.0);
pub const WINDOW_HEIGHT: Pixels = px(640.0);
/// Size the window opens at, room permitting.
///
/// Larger than the size the layout is designed for: that one is the floor
/// every screen has to hold, and opening on the floor left a desktop window
/// cramped. At this width the page column reaches its cap and the rail its
/// full width, so nothing grows past here but margins.
pub const WINDOW_OPEN_WIDTH: Pixels = px(1280.0);
pub const WINDOW_OPEN_HEIGHT: Pixels = px(820.0);
/// Share of the display the window may take when it opens.
const WINDOW_OPEN_SHARE: f32 = 0.9;

/// The size to open the window at on a display of `display`, when the
/// platform reports one.
///
/// [`WINDOW_OPEN_WIDTH`] by [`WINDOW_OPEN_HEIGHT`], held inside nine tenths of
/// the display so a small laptop screen keeps a margin round it, and never
/// under the size the layout is designed for unless the display itself is
/// smaller than that.
pub fn opening_size(display: Option<gpui::Size<Pixels>>) -> gpui::Size<Pixels> {
    let wanted = gpui::size(WINDOW_OPEN_WIDTH, WINDOW_OPEN_HEIGHT);
    let Some(display) =
        display.filter(|display| display.width > Pixels::ZERO && display.height > Pixels::ZERO)
    else {
        return wanted;
    };
    let fit = |wanted: Pixels, floor: Pixels, room: Pixels| {
        wanted.min(room * WINDOW_OPEN_SHARE).max(floor.min(room))
    };
    gpui::size(
        fit(wanted.width, WINDOW_WIDTH, display.width),
        fit(wanted.height, WINDOW_HEIGHT, display.height),
    )
}

/// The key of a chart legend: a dot of the series color, and the gap between
/// it, the series name and its value.
pub const LEGEND_KEY: Pixels = px(8.0);
pub const LEGEND_GAP: Pixels = px(6.0);

/// Height of the cooling curve plot, axes included: tall enough that one
/// percentage point is close to two pixels on the duty scale.
pub const CURVE_EDITOR_HEIGHT: Pixels = px(248.0);
/// The meter under a status tile's reading.
pub const METER_HEIGHT: Pixels = px(4.0);
/// A glyph inline with an 11- or 12-pixel line of a note: within 1.25 times
/// the text beside it, on the same 14 as that line.
pub const NOTE_GLYPH: Pixels = px(14.0);
/// An icon that names a reading or a channel beside its label.
pub const GLYPH_TILE_ICON: Pixels = px(16.0);
/// A segmented switch, coss ui's Tabs at their default size: a 30-pixel tab
/// in a track inset by 2, so the track stands 34, two above [`CONTROL_HEIGHT`]
/// as coss sets its tabs beside a button, which keeps the inset indicator from
/// looking pinched next to the controls around it.
pub const SEGMENT_HEIGHT: Pixels = px(34.0);
pub const SEGMENT_INSET: Pixels = px(2.0);
/// Radius of a tab, and of the indicator under the chosen one.
pub const SEGMENT_RADIUS: Pixels = px(8.0);
/// Radius of the track: concentric with its tabs through the inset.
pub const SEGMENT_TRACK_RADIUS: Pixels = px(10.0);
/// Space between a tab's lead mark and its label: coss's `gap-1.5`.
pub const SEGMENT_LEAD_GAP: Pixels = px(6.0);
/// How long the indicator takes to slide to the tab just chosen: coss's
/// `duration-200`, on the `ease-in-out` curve in [`SEGMENT_EASE`].
pub const SEGMENT_SLIDE: std::time::Duration = std::time::Duration::from_millis(200);
/// Control points of that curve, `cubic-bezier(0.4, 0, 0.2, 1)`.
pub const SEGMENT_EASE: [f32; 4] = [0.4, 0.0, 0.2, 1.0];

/// One block of the wordmark in the title band: five rows of 3 make it 15
/// tall, and a whole number of logical pixels keeps every block edge on the
/// device grid at 100% and 200% alike.
pub const WORDMARK_BLOCK: Pixels = px(3.0);

/// Client-side window decoration geometry, Paneflow's title bar.
///
/// The bar is `1.75 * rem_size` and never shorter than this floor, so it grows
/// with the interface scale instead of clipping its own controls.
pub const TITLE_BAR_MIN_HEIGHT: Pixels = px(40.0);
/// One caption button, Paneflow's `csd.rs` on Linux: a 24-pixel circle around
/// a 14-pixel glyph.
pub const TITLE_BAR_CONTROL: Pixels = px(24.0);
pub const TITLE_BAR_CONTROL_GLYPH: Pixels = px(14.0);
/// Gap between two caption buttons.
pub const TITLE_BAR_CONTROL_GAP: Pixels = px(12.0);
/// Inset on both sides of the caption group, so the last button sits 10 in
/// from the window's trailing edge.
pub const TITLE_BAR_INSET: Pixels = px(10.0);
/// How long a caption button takes to reach its hovered wash, and to leave it:
/// Paneflow's `HOVER_ANIMATION_DURATION`, eased out (quint).
pub const HOVER_FADE: std::time::Duration = std::time::Duration::from_millis(120);
/// Corner radius of the window itself, dropped edge by edge when tiled.
pub const WINDOW_RADIUS: Pixels = px(10.0);
/// Border the decorated surface draws around itself.
pub const WINDOW_BORDER: Pixels = px(1.0);
/// Invisible band around the window that starts a resize.
pub const RESIZE_BORDER: Pixels = px(10.0);

/// Glyph placed between two fragments of one metadata line.
///
/// A middle dot rather than a comma or a dash: it reads as a column break at
/// the small size these lines are set in, and it does not compete with the
/// punctuation inside the fragments it separates.
pub const META_SEPARATOR: &str = "\u{00b7}";

/// Unit every temperature in the interface is written in.
///
/// One constant rather than a literal per readout: a Celsius reading spelled
/// `31.4 C` on one screen and `31.4 °C` on the next reads as two different
/// products, and the degree sign is the one part of the unit a reader looks for.
pub const DEGREE_C: &str = " \u{00b0}C";

/// Font for numeric readouts.
///
/// The interface face with tabular figures, as Paneflow sets its diffstats:
/// digit width stays constant, so a value changing from `9` to `10` cannot
/// shift the label next to it, and the number still reads as the same type as
/// the word beside it.
pub fn numeric_font() -> Font {
    Font {
        family: UI_FONT.into(),
        features: FontFeatures(Arc::new(vec![("tnum".into(), 1), ("lnum".into(), 1)])),
        fallbacks: None,
        weight: FontWeight::MEDIUM,
        style: FontStyle::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::color::*;
    use super::*;

    /// WCAG AA for body text.
    const TEXT_MIN: f32 = 4.5;
    /// WCAG AA for interface components and their states.
    const NON_TEXT_MIN: f32 = 3.0;

    /// Composite a wash of [`TEXT`] over an opaque surface, as the renderer
    /// does, so a translucent highlight can be measured like a token.
    fn washed(surface: Color, alpha: f32) -> Color {
        let mix = |shift: u32| {
            let over = ((TEXT.0 >> shift) & 0xff) as f32;
            let under = ((surface.0 >> shift) & 0xff) as f32;
            (over * alpha + under * (1.0 - alpha)).round() as u32
        };
        Color::rgb((mix(16) << 16) | (mix(8) << 8) | mix(0))
    }

    #[test]
    fn body_text_meets_aa_on_every_surface() {
        for surface in [RAIL, SURFACE, PANEL, CONTROL, CONTROL_HOVER, MENU] {
            let ratio = TEXT.contrast(surface);
            assert!(ratio >= TEXT_MIN, "TEXT on {surface:?} is {ratio:.2}:1");
        }
    }

    #[test]
    fn muted_text_meets_aa_on_every_surface() {
        for surface in [RAIL, SURFACE, PANEL, CONTROL, CONTROL_HOVER, MENU] {
            let ratio = TEXT_MUTED.contrast(surface);
            assert!(
                ratio >= TEXT_MIN,
                "TEXT_MUTED on {surface:?} is {ratio:.2}:1"
            );
        }
    }

    /// The washes are where a row's own text sits while it is lit, so they are
    /// held to the same bar as the surfaces under them.
    #[test]
    fn text_stays_legible_on_every_wash() {
        for (surface, alpha) in [
            (RAIL, NAV_WASH),
            (RAIL, NAV_ACTIVE),
            // A caption glyph is drawn in the text color on its own wash, at
            // rest, hovered and pressed. The glyph is not text, but the 4.5:1
            // bar is the stricter one, and it holds.
            (RAIL, CAPTION_REST),
            (RAIL, CAPTION_HOVER),
            (RAIL, CAPTION_PRESSED),
            (PANEL, WASH_HOVER),
            (PANEL, WASH_SELECTED),
            (MENU, MENU_HOVER),
        ] {
            let lit = washed(surface, alpha);
            let ratio = TEXT.contrast(lit);
            assert!(
                ratio >= TEXT_MIN,
                "TEXT on {surface:?} washed at {alpha} is {ratio:.2}:1"
            );
        }
        // Muted text rides on the Settings navigation, lit at the hover wash
        // whether open or hovered, and on the rows of a card. Never on a menu
        // item or on the main rail, which carry one label in the full text
        // color beside a glyph that only has to clear the 3:1 of a mark.
        for (surface, alpha) in [
            (RAIL, NAV_WASH),
            (PANEL, WASH_HOVER),
            (PANEL, WASH_SELECTED),
        ] {
            let ratio = TEXT_MUTED.contrast(washed(surface, alpha));
            assert!(
                ratio >= TEXT_MIN,
                "TEXT_MUTED on {surface:?} washed at {alpha} is {ratio:.2}:1"
            );
        }
    }

    #[test]
    fn every_tab_label_stays_legible_on_its_track_and_its_indicator() {
        // A segmented switch sits on a card. Its idle tabs are muted text on
        // the track; the chosen one is on the indicator, in the full text
        // color, or muted when the write behind it is refused.
        let track = washed(PANEL, TAB_TRACK);
        let chosen = washed(track, TAB_INDICATOR);
        for (ink, surface) in [(TEXT_MUTED, track), (TEXT, chosen), (TEXT_MUTED, chosen)] {
            let ratio = ink.contrast(surface);
            assert!(ratio >= TEXT_MIN, "{ink:?} on {surface:?} is {ratio:.2}:1");
        }
        assert!(chosen.luminance() > track.luminance());
    }

    #[test]
    fn a_tab_track_is_concentric_with_its_tabs() {
        assert_eq!(SEGMENT_TRACK_RADIUS, SEGMENT_RADIUS + SEGMENT_INSET);
        assert_eq!(SEGMENT_HEIGHT, CONTROL_HEIGHT + px(2.0));
    }

    #[test]
    fn white_on_a_solid_action_meets_aa_in_every_interaction_state() {
        for state in [SOLID, SOLID_HOVER] {
            let ratio = TEXT_ON_SOLID.contrast(state);
            assert!(ratio >= TEXT_MIN, "on-solid text is {ratio:.2}:1");
        }
        // Against the surfaces it is laid on, so the button is a shape before
        // it is a label. Resting only: the darker fill exists while the pointer
        // is on top of the button, which has already been found by then, and
        // it lands at 2.96:1 on a card.
        for surface in [SURFACE, PANEL] {
            let ratio = SOLID.contrast(surface);
            assert!(
                ratio >= NON_TEXT_MIN,
                "SOLID on {surface:?} is {ratio:.2}:1"
            );
        }
        assert!(SOLID_HOVER.luminance() < SOLID.luminance());
    }

    /// A logotype owes no contrast under WCAG, so this is the house's own
    /// bar: every band of the name reads as a mark on the band it sits in.
    #[test]
    fn every_band_of_the_wordmark_stands_off_the_title_band() {
        for band in WORDMARK {
            let ratio = band.contrast(RAIL);
            assert!(
                ratio >= NON_TEXT_MIN,
                "{band:?} on the title band is {ratio:.2}:1"
            );
        }
        let lightness: Vec<f32> = WORDMARK.iter().map(|band| band.luminance()).collect();
        assert!(
            lightness.windows(2).all(|pair| pair[0] > pair[1]),
            "the ramp darkens from crown to foot: {lightness:?}"
        );
    }

    /// The update button's dot, badge and ring are what say a download waits,
    /// a restart finishes the update, or how far a step is. They are held to
    /// the bar the glyph beside them is (`TEXT_MUTED`, 4.5:1 on the rail),
    /// at rest and under the hover wash; the check inside the badge to the
    /// same bar against the badge, and the ring's fill to 3:1 against its own
    /// track, as a slider's fill is.
    #[test]
    fn the_update_marks_meet_the_bar_of_the_glyph_they_ride() {
        for surface in [RAIL, washed(RAIL, NAV_WASH)] {
            for (name, mark) in [
                ("dot", UPDATE_DOT),
                ("badge", UPDATE_BADGE),
                ("ring", UPDATE_RING),
            ] {
                let ratio = mark.contrast(surface);
                assert!(ratio >= TEXT_MIN, "{name} on {surface:?} is {ratio:.2}:1");
            }
        }
        let check = RAIL.contrast(UPDATE_BADGE);
        assert!(check >= TEXT_MIN, "check on the badge is {check:.2}:1");
        let track = washed(RAIL, UPDATE_RING_TRACK);
        let fill = UPDATE_RING.contrast(track);
        assert!(
            fill >= NON_TEXT_MIN,
            "ring fill on its track is {fill:.2}:1"
        );
    }

    #[test]
    fn the_accent_is_distinguishable_from_every_surface_it_draws_on() {
        for surface in [SURFACE, PANEL, TRACK] {
            let ratio = ACCENT.contrast(surface);
            assert!(
                ratio >= NON_TEXT_MIN,
                "ACCENT on {surface:?} is {ratio:.2}:1"
            );
        }
    }

    /// The glyph a device row draws over an operator's color.
    ///
    /// Swept rather than sampled: the fill is a color a channel or the panel was
    /// sent, so the only honest check covers the cube. The worst pairing sits
    /// near the luminance where white and [`RAIL`] are equally far away, which
    /// the assertion below measures at just over 4:1, comfortably past the 3:1
    /// bar a non-text mark has to clear.
    #[test]
    fn readable_ink_clears_the_non_text_bar_on_any_color() {
        let mut worst = f32::INFINITY;
        for r in (0u32..=255).step_by(15) {
            for g in (0u32..=255).step_by(15) {
                for b in (0u32..=255).step_by(15) {
                    let fill = Color::rgb((r << 16) | (g << 8) | b);
                    let ratio = fill.readable_ink().contrast(fill);
                    assert!(ratio >= NON_TEXT_MIN, "ink on {fill:?} is {ratio:.2}:1");
                    worst = worst.min(ratio);
                }
            }
        }
        assert!(worst >= 4.0, "worst pairing is {worst:.2}:1");
    }

    /// The destructive fill is the one place this interface knowingly sits under
    /// the body-text bar.
    ///
    /// A saturated red carrying white cannot clear 4.5:1: the luminance a red
    /// that bright has puts the ceiling near 3.5:1, which is why Apple ships
    /// `systemRed` with white on its own destructive buttons at the same figure.
    /// The alternative is a deep maroon that no longer reads as a warning, and a
    /// destructive control that does not read as one is the worse failure.
    ///
    /// So the bar here is the 3:1 one, checked in both states, and the label is
    /// never the only thing carrying the meaning: the button says "Delete
    /// profile" in words and asks a second time before it acts.
    #[test]
    fn the_destructive_button_stays_legible_in_every_interaction_state() {
        for state in [DESTRUCTIVE, DESTRUCTIVE_HOVER] {
            let ratio = TEXT_ON_DESTRUCTIVE.contrast(state);
            assert!(ratio >= NON_TEXT_MIN, "on-destructive text is {ratio:.2}:1");
            for surface in [SURFACE, PANEL] {
                let ratio = state.contrast(surface);
                assert!(
                    ratio >= NON_TEXT_MIN,
                    "{state:?} on {surface:?} is {ratio:.2}:1"
                );
            }
        }
        assert!(DESTRUCTIVE_HOVER.luminance() < DESTRUCTIVE.luminance());

        // The fill and the word a failure is named in are separate tokens on
        // purpose. Collapsing them would put a body-text red behind white, or
        // a saturated red on a panel as text, and each fails its own bar.
        assert_ne!(DESTRUCTIVE, DANGER);
        assert!(DANGER.contrast(PANEL) >= TEXT_MIN);
    }

    #[test]
    fn every_chart_series_is_a_visible_mark_on_the_card() {
        for series in [SERIES_CPU, SERIES_GPU, SERIES_COOLANT] {
            let ratio = series.contrast(PANEL);
            assert!(ratio >= NON_TEXT_MIN, "{series:?} on PANEL is {ratio:.2}:1");
        }
        // One hue, so the steps between them are the whole encoding: each
        // pair stands apart in lightness alone.
        for (lighter, darker) in [(SERIES_CPU, SERIES_GPU), (SERIES_GPU, SERIES_COOLANT)] {
            let ratio = lighter.contrast(darker);
            assert!(ratio >= 1.8, "{lighter:?} and {darker:?} are {ratio:.2}:1");
        }
        // Gridlines recede: visible, and nowhere near a mark.
        let grid = GRID.contrast(PANEL);
        assert!((1.05..1.5).contains(&grid), "grid is {grid:.2}:1");
    }

    #[test]
    fn the_overview_dials_climb_the_wordmark_from_a_visible_foot() {
        // The ramp starts as a mark on the card, not under it, so a reading
        // of a few percent still shows.
        for stop in GAUGE {
            let ratio = stop.contrast(PANEL);
            assert!(ratio >= NON_TEXT_MIN, "{stop:?} on PANEL is {ratio:.2}:1");
        }
        let lightness: Vec<f32> = GAUGE.iter().map(|stop| stop.luminance()).collect();
        assert!(
            lightness.windows(2).all(|pair| pair[0] < pair[1]),
            "the ramp brightens toward the limit: {lightness:?}"
        );
    }

    /// The notice is text, so it is held to the text bar on the card and on
    /// the washes a row lights it with.
    #[test]
    fn the_external_change_notice_reads_as_text_wherever_it_sits() {
        for surface in [
            SURFACE,
            PANEL,
            washed(PANEL, WASH_HOVER),
            washed(PANEL, WASH_SELECTED),
        ] {
            let ratio = EXTERNAL_CHANGE.contrast(surface);
            assert!(
                ratio >= TEXT_MIN,
                "EXTERNAL_CHANGE on {surface:?} is {ratio:.2}:1"
            );
        }
        assert_ne!(EXTERNAL_CHANGE, SOLID);
        assert_ne!(EXTERNAL_CHANGE, FOCUS);
        assert_ne!(EXTERNAL_CHANGE, WARNING);
    }

    #[test]
    fn status_colors_meet_aa_on_the_panel() {
        for status in [SUCCESS, WARNING, DANGER] {
            let ratio = status.contrast(PANEL);
            assert!(ratio >= TEXT_MIN, "{status:?} on PANEL is {ratio:.2}:1");
        }
    }

    #[test]
    fn the_focus_ring_is_visible_against_every_background_it_sits_on() {
        for surface in [RAIL, SURFACE, PANEL, CONTROL, MENU] {
            let ratio = FOCUS.contrast(surface);
            assert!(
                ratio >= NON_TEXT_MIN,
                "FOCUS on {surface:?} is {ratio:.2}:1"
            );
        }
    }

    #[test]
    fn disabled_text_is_visibly_dimmer_but_still_perceivable() {
        assert!(TEXT_DISABLED.contrast(CONTROL) < TEXT.contrast(CONTROL));
        assert!(TEXT_DISABLED.contrast(CONTROL) >= 2.0);
    }

    #[test]
    fn how_much_of_a_track_is_filled_is_visible_without_reading_the_value() {
        // The one thing a slider says at a glance is where the fill stops, so
        // the boundary between the filled part and the empty one is a
        // meaningful non-text element and takes the full 3:1. The knob carries
        // a ring of the shell color, and that ring is what has to clear the
        // fill it rides on.
        let ratio = SWITCH.contrast(TRACK);
        assert!(ratio >= NON_TEXT_MIN, "fill against track is {ratio:.2}:1");
        let ring = RAIL.contrast(SWITCH);
        assert!(
            ring >= NON_TEXT_MIN,
            "knob ring against fill is {ring:.2}:1"
        );
        let knob = TEXT_ON_SOLID.contrast(TRACK);
        assert!(knob >= NON_TEXT_MIN, "knob against track is {knob:.2}:1");
    }

    #[test]
    fn a_menu_reads_as_lifted_off_the_panel_it_covers() {
        // The lift is small on purpose: enough to see the edge of the menu
        // where it overlaps the panel, not so much that the menu reads as a
        // separate window. It only has to be lighter, and by less than a
        // separator is.
        assert!(
            MENU.luminance() > PANEL.luminance(),
            "the menu is not lifted"
        );
        let ratio = MENU.contrast(PANEL);
        assert!(
            (1.05..1.4).contains(&ratio),
            "menu over panel is {ratio:.3}:1"
        );
    }

    #[test]
    fn the_surfaces_keep_cursor_darks_ramp() {
        // The page is the deepest surface, the rail one step up beside it, a
        // card one step up on the page and a control one more on the card. The
        // order is the whole depth model of the Classic shell.
        assert!(RAIL.luminance() > SURFACE.luminance());
        assert!(PANEL.luminance() > SURFACE.luminance());
        assert!(CARD_EDGE.luminance() > PANEL.luminance());
        assert!(CONTROL.luminance() > PANEL.luminance());
        assert!(CONTROL_HOVER.luminance() > CONTROL.luminance());
    }

    #[test]
    fn separators_stay_low_contrast_without_disappearing() {
        // The hairline is what splits the rail from the page and the title
        // band from the column, so it has to show against both.
        for surface in [SURFACE, RAIL] {
            let ratio = SEPARATOR.contrast(surface);
            assert!((1.1..2.5).contains(&ratio), "separator is {ratio:.2}:1");
        }
    }

    #[test]
    fn contrast_is_symmetric_and_bounded() {
        assert!((TEXT.contrast(SURFACE) - SURFACE.contrast(TEXT)).abs() < 0.001);
        let white = Color::rgb(0xffffff);
        let black = Color::rgb(0x000000);
        assert!((white.contrast(black) - 21.0).abs() < 0.01);
        assert!((white.contrast(white) - 1.0).abs() < 0.001);
    }

    #[test]
    fn pointer_targets_clear_the_wcag_minimum() {
        // WCAG 2.2 asks 24 for a target; a row keeps 40 and a nav entry
        // Paneflow's 32.
        assert!(TARGET_MIN >= px(40.0));
        assert!(NAV_ROW_HEIGHT >= px(24.0));
        assert!(BUTTON_HEIGHT >= px(24.0));
    }

    #[test]
    fn a_row_sits_concentric_inside_whatever_holds_it() {
        assert_eq!(MENU_ROW_RADIUS + MENU_PADDING, MENU_RADIUS);
        assert_eq!(ROW_RADIUS + CARD_ROW_INSET, CARD_RADIUS);
    }

    #[test]
    fn a_core_color_packs_into_the_themes_own_form() {
        use kori_core::lighting::Rgb;
        assert_eq!(
            Color::from(Rgb::new(0x6f, 0x4e, 0xf2)),
            Color::rgb(0x6f4ef2)
        );
        assert_eq!(Color::from(Rgb::BLACK), Color::rgb(0x000000));
        assert_eq!(
            Color::from(Rgb::new(0xff, 0xff, 0xff)),
            Color::rgb(0xffffff)
        );
        // The channel order is the whole risk: a red-only color must not come
        // back as a blue one.
        assert_eq!(
            Color::from(Rgb::new(0xff, 0x00, 0x00)),
            Color::rgb(0xff0000)
        );
    }

    #[test]
    fn the_window_opens_large_but_inside_the_display() {
        let open = gpui::size(WINDOW_OPEN_WIDTH, WINDOW_OPEN_HEIGHT);
        assert_eq!(opening_size(None), open, "no display reported");
        assert_eq!(opening_size(Some(gpui::size(px(2560.0), px(1440.0)))), open);
        // A 1366 by 768 laptop keeps a margin round the window.
        let laptop = opening_size(Some(gpui::size(px(1366.0), px(768.0))));
        assert!(laptop.width <= px(1366.0) * 0.9 && laptop.width > WINDOW_WIDTH);
        assert!(laptop.height <= px(768.0) * 0.9 && laptop.height > WINDOW_HEIGHT);
        // Never under the designed size while the display holds it.
        let small = opening_size(Some(gpui::size(px(1000.0), px(700.0))));
        assert_eq!(small, gpui::size(WINDOW_WIDTH, WINDOW_HEIGHT));
        assert!(WINDOW_OPEN_WIDTH > WINDOW_WIDTH && WINDOW_OPEN_HEIGHT > WINDOW_HEIGHT);
    }

    #[test]
    fn the_panel_starts_on_the_ramp_the_window_wears() {
        use kori_core::display::{DEFAULT_BAND_DEEP, DEFAULT_BAND_ICE};
        let as_color = |rgb: kori_core::lighting::Rgb| {
            Color::rgb(u32::from_str_radix(&rgb.to_hex(), 16).unwrap())
        };
        assert_eq!(as_color(DEFAULT_BAND_DEEP), color::GAUGE[0]);
        assert_eq!(as_color(DEFAULT_BAND_ICE), color::ACCENT);
    }
}
