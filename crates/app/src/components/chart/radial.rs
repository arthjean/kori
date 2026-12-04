// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! One value against its limit: shadcn's radial chart with text, as a meter.

use std::f32::consts::PI;

use gpui::{
    Bounds, Div, Hsla, PathBuilder, Pixels, Point, Rgba, SharedString, Window, canvas, div, point,
    prelude::*, px, size,
};

use crate::theme::TypeSize;
use crate::theme::{color, text};

/// Side of the square a gauge is drawn in.
const GAUGE_SIDE: Pixels = px(112.0);
/// Thickness of the ring.
const RING: Pixels = px(10.0);
/// Where the arc starts, clockwise from three o'clock: the lower left.
const START: f32 = 0.75 * PI;
/// How far it sweeps: three quarters of a turn, open at the bottom so the eye
/// reads it as a dial with a beginning and an end rather than as a ring.
const SWEEP: f32 = 1.5 * PI;

/// A meter: how far a value has gone toward its limit, with the value written
/// in the middle.
///
/// The track is the same arc in the subtle fill, so the share that is left
/// reads as much as the share that is used. At rest the fill climbs
/// [`color::GAUGE`] with the scale, so each point of the arc wears the color
/// of where it sits between zero and the limit; a severity replaces it with
/// the one color that state calls for, and the caption under the value says
/// the same thing in a word, so the state is never carried by color alone.
pub struct RadialGauge {
    fraction: Option<f32>,
    fill: Fill,
    value: SharedString,
    caption: SharedString,
    value_color: Hsla,
}

impl RadialGauge {
    /// `fraction` is the share of the limit reached, `None` when there is no
    /// reading, which leaves the track empty rather than at zero.
    pub fn new(
        fraction: Option<f32>,
        value: impl Into<SharedString>,
        caption: impl Into<SharedString>,
    ) -> Self {
        Self {
            fraction: fraction.map(|fraction| fraction.clamp(0.0, 1.0)),
            fill: Fill::Ramp,
            value: value.into(),
            caption: caption.into(),
            value_color: color::TEXT.hsla(),
        }
    }

    /// Fill solid in `fill`, in place of the resting gradient.
    pub fn fill(mut self, fill: Hsla) -> Self {
        self.fill = Fill::Solid(fill);
        self
    }

    /// Dim the value, for a reading that is stale or missing.
    pub fn muted(mut self) -> Self {
        self.value_color = color::TEXT_MUTED.hsla();
        self
    }

    #[cfg(test)]
    pub(crate) fn fraction(&self) -> Option<f32> {
        self.fraction
    }

    #[cfg(test)]
    pub(crate) fn caption(&self) -> &SharedString {
        &self.caption
    }

    pub fn render(self) -> Div {
        let fraction = self.fraction;
        let fill = self.fill;
        div()
            .relative()
            .flex_none()
            .size(GAUGE_SIDE)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| paint_gauge(window, bounds, fraction, fill),
                )
                .absolute()
                .size_full(),
            )
            .child(
                // Proportional figures: a standalone value at this size reads
                // loose with every digit as wide as a zero.
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .type_size(text::READING)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(self.value_color)
                            .child(self.value),
                    )
                    .child(
                        div()
                            .type_size(text::LABEL_SM)
                            .text_color(color::TEXT_MUTED.hsla())
                            .child(self.caption),
                    ),
            )
    }
}

/// What the reached arc is painted with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fill {
    /// [`color::GAUGE`], laid along the whole scale.
    Ramp,
    Solid(Hsla),
}

impl Fill {
    /// The color at `share` of the whole sweep.
    fn at(self, share: f32) -> Hsla {
        match self {
            Self::Ramp => ramp(share),
            Self::Solid(color) => color,
        }
    }
}

/// The point on the arc at `share` of the sweep.
fn arc_point(center: Point<Pixels>, radius: Pixels, share: f32) -> Point<Pixels> {
    let angle = START + SWEEP * share.clamp(0.0, 1.0);
    point(
        center.x + radius * angle.cos(),
        center.y + radius * angle.sin(),
    )
}

/// [`color::GAUGE`] at `share` of the scale, its stops spread evenly and
/// mixed in OKLab, so the steps between them are even to the eye rather than
/// to the RGB channels: an RGB mix of two blues sags dark and grayish between
/// them, and the sag reads as a band.
pub(crate) fn ramp(share: f32) -> Hsla {
    let stops = color::GAUGE;
    let last = stops.len() - 1;
    let at = share.clamp(0.0, 1.0) * last as f32;
    let index = (at.floor() as usize).min(last - 1);
    let (from, to) = (oklab(stops[index].hsla()), oklab(stops[index + 1].hsla()));
    let t = at - index as f32;
    let mix = |a: f32, b: f32| a + (b - a) * t;
    from_oklab([
        mix(from[0], to[0]),
        mix(from[1], to[1]),
        mix(from[2], to[2]),
    ])
}

/// An opaque color in OKLab (Björn Ottosson's matrices).
fn oklab(color: Hsla) -> [f32; 3] {
    let rgb = color.to_rgb();
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(rgb.r), linear(rgb.g), linear(rgb.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// The way back from [`oklab`], clamped into sRGB.
fn from_oklab([lightness, a, b]: [f32; 3]) -> Hsla {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let gamma = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    };
    Rgba {
        r: gamma(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: gamma(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        b: gamma(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: 1.0,
    }
    .into()
}

fn stroke_arc(window: &mut Window, center: Point<Pixels>, radius: Pixels, to: f32, fill: Fill) {
    // Three degrees a segment: smooth at this size, and still a few dozen
    // vertices for a whole dial.
    let segments = ((SWEEP * to) / (3.0f32.to_radians())).ceil().max(1.0) as usize;
    let share_at = |step: usize| to * step as f32 / segments as f32;
    let stroke = |window: &mut Window, steps: std::ops::RangeInclusive<usize>, color: Hsla| {
        let mut builder = PathBuilder::stroke(RING);
        for step in steps.clone() {
            let at = arc_point(center, radius, share_at(step));
            if step == *steps.start() {
                builder.move_to(at);
            } else {
                builder.line_to(at);
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    };
    match fill {
        Fill::Solid(color) => stroke(window, 0..=segments, color),
        Fill::Ramp => {
            // One path per segment, in the color of the scale at its middle.
            // Every one runs a segment past its end so its neighbor overlaps
            // it: two antialiased edges laid end to end leave a hairline
            // between them.
            for step in 0..segments {
                let middle = (share_at(step) + share_at(step + 1)) / 2.0;
                stroke(window, step..=(step + 2).min(segments), fill.at(middle));
            }
        }
    }
    // Round ends, painted rather than asked of the stroker, each in the color
    // of the scale where it closes the arc.
    for share in [0.0, to] {
        let at = arc_point(center, radius, share);
        let cap = RING / 2.0;
        window.paint_quad(
            gpui::fill(
                Bounds::new(point(at.x - cap, at.y - cap), size(RING, RING)),
                fill.at(share),
            )
            .corner_radii(cap),
        );
    }
}

fn paint_gauge(window: &mut Window, bounds: Bounds<Pixels>, fraction: Option<f32>, fill: Fill) {
    let side = bounds.size.width.min(bounds.size.height);
    let center = point(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    let radius = side / 2.0 - RING / 2.0 - px(1.0);
    if radius <= px(0.0) {
        return;
    }
    let track = color::CONTROL_HOVER.hsla();
    stroke_arc(window, center, radius, 1.0, Fill::Solid(track));
    if let Some(fraction) = fraction.filter(|fraction| *fraction > 0.0) {
        stroke_arc(window, center, radius, fraction, fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_opens_at_the_bottom_and_fills_clockwise_over_the_top() {
        let center = point(px(0.0), px(0.0));
        let radius = px(10.0);
        let start = arc_point(center, radius, 0.0);
        let middle = arc_point(center, radius, 0.5);
        let end = arc_point(center, radius, 1.0);
        // Screen coordinates grow downward: the ends sit below the center and
        // the halfway point sits straight above it.
        assert!(start.y > px(0.0) && end.y > px(0.0));
        assert!(start.x < px(0.0) && end.x > px(0.0));
        assert!((middle.x).abs() < px(0.001));
        assert!(middle.y < px(-9.9));
        // Past either end the dial holds at its end rather than wrapping.
        assert_eq!(arc_point(center, radius, 2.0), end);
    }

    fn close(a: Hsla, b: Hsla) -> bool {
        let (a, b) = (a.to_rgb(), b.to_rgb());
        (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs() < 0.01
    }

    #[test]
    fn the_ramp_lands_on_every_stop_and_holds_past_the_ends() {
        let stops = color::GAUGE;
        let last = (stops.len() - 1) as f32;
        for (index, stop) in stops.iter().enumerate() {
            assert!(
                close(ramp(index as f32 / last), stop.hsla()),
                "stop {index}"
            );
        }
        assert!(close(ramp(-0.5), stops[0].hsla()));
        assert!(close(ramp(1.5), stops[stops.len() - 1].hsla()));
    }

    #[test]
    fn the_ramp_brightens_without_a_dip_anywhere_along_the_scale() {
        let lightness = |share: f32| oklab(ramp(share))[0];
        let samples: Vec<f32> = (0..=100)
            .map(|step| lightness(step as f32 / 100.0))
            .collect();
        assert!(
            samples.windows(2).all(|pair| pair[1] >= pair[0] - 1e-4),
            "{samples:?}"
        );
    }

    #[test]
    fn a_low_reading_is_the_foot_of_the_ramp_not_the_whole_of_it() {
        // The color at the head of a 5% arc is the scale's color at 5%, close
        // to the foot, rather than the light end squeezed in beside it.
        let head = Fill::Ramp.at(0.05);
        let (foot, end) = (oklab(color::GAUGE[0].hsla()), oklab(ramp(1.0)));
        let head = oklab(head);
        assert!((head[0] - foot[0]).abs() < (end[0] - foot[0]).abs() * 0.1);
    }

    #[test]
    fn a_severity_fills_solid_and_the_resting_dial_climbs_the_ramp() {
        assert_eq!(RadialGauge::new(Some(0.5), "", "").fill, Fill::Ramp);
        let warm = RadialGauge::new(Some(0.5), "", "").fill(color::WARNING.hsla());
        assert_eq!(warm.fill, Fill::Solid(color::WARNING.hsla()));
        assert_eq!(warm.fill.at(0.9), color::WARNING.hsla());
    }

    #[test]
    fn a_missing_reading_is_an_empty_track_and_a_value_is_held_to_the_dial() {
        assert_eq!(RadialGauge::new(None, "--", "no reading").fraction, None);
        assert_eq!(RadialGauge::new(Some(1.4), "", "").fraction, Some(1.0));
        assert_eq!(RadialGauge::new(Some(-0.2), "", "").fraction, Some(0.0));
    }
}
