// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! A trend over time: shadcn's area chart, lines over fading washes.

use std::rc::Rc;

use gpui::{
    Bounds, Div, FontWeight, Hsla, PathBuilder, Pixels, Point, SharedString, Stateful, Window,
    canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, size,
};

use crate::theme::{color, numeric_font, text};

use super::{Plotted, Scale, hairline, line_height, marker, measure, paint_text, ui_font};

/// Height of the plot, axis bands included.
const CHART_HEIGHT: Pixels = px(184.0);
/// Height of the band under the plot the time labels sit in.
const X_AXIS_BAND: Pixels = px(22.0);
/// Gap between the tick labels and the plot.
const Y_AXIS_GAP: Pixels = px(8.0);
/// The dot at the head of each line: a halo, a ring of the card color, and the
/// line's color in the middle.
const HEAD_HALO: Pixels = px(7.0);
const HEAD_RING: Pixels = px(5.0);
const HEAD_DOT: Pixels = px(3.5);

/// Several series over the same window, on one value axis, as lines.
///
/// One axis only: two quantities of different units never share a plot, they
/// get a chart each. The values are already one per point, oldest first, with
/// the last one ending now.
///
/// Each line is a monotone cubic through its readings: smooth, and never above
/// the higher or below the lower of the two readings it joins, so the curve
/// invents no peak and no dip the data does not hold. Under each line, a wash
/// of its color fades from the line to the baseline, faint enough that the
/// three overlap as a tint; the dot at each line's head says where it is now.
///
/// The canvas takes no hitbox and reads no pointer, so moving the pointer over
/// a chart changes nothing it paints and asks for no repaint.
pub struct SeriesChart {
    id: SharedString,
    series: Vec<Plotted>,
    scale: Scale,
    window_s: u64,
    tick: Rc<dyn Fn(f32) -> String>,
    /// A sentence painted over an empty plot, when there is something to say
    /// about why it is empty.
    empty: Option<SharedString>,
}

impl SeriesChart {
    pub fn new(id: impl Into<SharedString>, scale: Scale, window_s: u64) -> Self {
        Self {
            id: id.into(),
            series: Vec::new(),
            scale,
            window_s,
            tick: Rc::new(super::grouped),
            empty: None,
        }
    }

    pub fn series(mut self, series: Plotted) -> Self {
        self.series.push(series);
        self
    }

    /// How an axis tick is written.
    pub fn format(mut self, tick: impl Fn(f32) -> String + 'static) -> Self {
        self.tick = Rc::new(tick);
        self
    }

    /// Say why the plot holds no line. The grid is still drawn under it, so
    /// the chart keeps its place and its scale while it waits.
    pub fn empty(mut self, message: impl Into<SharedString>) -> Self {
        self.empty = Some(message.into());
        self
    }

    pub fn render(self) -> Stateful<Div> {
        let chart = Rc::new(self);
        let id = chart.id.clone();
        let selector = id.to_string();
        div()
            .id(id)
            .debug_selector(move || selector)
            .w_full()
            .h(CHART_HEIGHT)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| chart.paint(bounds, window, cx),
                )
                .size_full(),
            )
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut gpui::App) {
        let tick_font = numeric_font();
        let gutter = self
            .scale
            .ticks
            .iter()
            .map(|tick| {
                measure(
                    window,
                    &(self.tick)(*tick),
                    text::LABEL_SM,
                    tick_font.clone(),
                )
            })
            .fold(px(0.0), |widest, width| widest.max(width))
            + Y_AXIS_GAP;
        // Half a line of room above the top tick, so its label is not cut.
        let top = bounds.origin.y + line_height(text::LABEL_SM) / 2.0;
        let plot = Bounds::new(
            point(bounds.origin.x + gutter, top),
            gpui::size(
                bounds.size.width - gutter,
                bounds.size.height - X_AXIS_BAND - (top - bounds.origin.y),
            ),
        );
        if plot.size.width <= px(0.0) || plot.size.height <= px(0.0) {
            return;
        }
        let y_of =
            |value: f32| plot.origin.y + plot.size.height * (1.0 - self.scale.fraction(value));

        // Gridlines and their labels, solid hairlines one step off the card.
        for tick in &self.scale.ticks {
            let y = y_of(*tick);
            hairline(
                window,
                point(plot.origin.x, y),
                point(plot.origin.x + plot.size.width, y),
                color::GRID.hsla(),
            );
            let label = (self.tick)(*tick);
            let width = measure(window, &label, text::LABEL_SM, tick_font.clone());
            paint_text(
                window,
                cx,
                &label,
                point(
                    plot.origin.x - Y_AXIS_GAP - width,
                    y - line_height(text::LABEL_SM) / 2.0,
                ),
                text::LABEL_SM,
                color::TEXT_MUTED.hsla(),
                tick_font.clone(),
            );
        }
        let baseline = plot.origin.y + plot.size.height;

        // The time axis: where the window starts, and now. The steps between
        // added four labels for a span the two ends already state.
        let label_font = ui_font(FontWeight::NORMAL);
        let minutes = self.window_s / 60;
        for step in [0u64, 1] {
            let fraction = step as f32;
            let label = if step == 1 {
                "Now".to_string()
            } else {
                format!("\u{2212}{minutes} min")
            };
            let width = measure(window, &label, text::LABEL_SM, label_font.clone());
            let x = plot.origin.x + plot.size.width * fraction;
            let x = (x - width / 2.0)
                .max(plot.origin.x)
                .min(plot.origin.x + plot.size.width - width);
            paint_text(
                window,
                cx,
                &label,
                point(x, baseline + px(6.0)),
                text::LABEL_SM,
                color::TEXT_MUTED.hsla(),
                label_font.clone(),
            );
        }

        if let Some(message) = &self.empty {
            let width = measure(window, message, text::BODY, label_font.clone());
            paint_text(
                window,
                cx,
                message,
                point(
                    plot.origin.x + (plot.size.width - width).max(px(0.0)) / 2.0,
                    plot.origin.y + (plot.size.height - line_height(text::BODY)) / 2.0,
                ),
                text::BODY,
                color::TEXT_MUTED.hsla(),
                label_font,
            );
            return;
        }

        let count = self
            .series
            .iter()
            .map(|series| series.values.len())
            .max()
            .unwrap_or(0);
        if count < 2 {
            return;
        }
        let x_of =
            |index: usize| plot.origin.x + plot.size.width * (index as f32 / (count - 1) as f32);

        // Washes first, every one of them, so no line is tinted by the wash of
        // another; then the lines; then the heads, over everything.
        let traced: Vec<(Hsla, Vec<Vec<Point<Pixels>>>)> = self
            .series
            .iter()
            .map(|series| {
                let pieces = runs(&series.values)
                    .into_iter()
                    .map(|(first, last)| {
                        (first..=last)
                            .filter_map(|index| {
                                series.values[index].map(|value| point(x_of(index), y_of(value)))
                            })
                            .collect()
                    })
                    .collect();
                (series.color, pieces)
            })
            .collect();
        for (key, pieces) in &traced {
            for piece in pieces.iter().filter(|piece| piece.len() > 1) {
                paint_wash(window, piece, baseline, *key);
            }
        }
        for (key, pieces) in &traced {
            for piece in pieces {
                match piece.as_slice() {
                    // A lone reading between two holes is still a reading.
                    [alone] => marker(window, *alone, *key),
                    _ => paint_line(window, piece, *key),
                }
            }
        }
        for (series, (key, _)) in self.series.iter().zip(&traced) {
            let last = series.values.len().saturating_sub(1);
            if let Some(Some(value)) = series.values.last() {
                paint_head(window, point(x_of(last), y_of(*value)), *key);
            }
        }
    }
}

/// The slope a monotone cubic takes at each of `points`, Steffen's method.
///
/// At a point between a rise and a fall the slope is flat, and elsewhere it is
/// held under twice the gentler of its two neighbors, which keeps every
/// control point inside the band its segment spans. That is what lets the
/// curve be smooth without overshooting a reading.
fn monotone_slopes(points: &[Point<Pixels>]) -> Vec<f32> {
    let count = points.len();
    if count < 2 {
        return vec![0.0; count];
    }
    let secant = |index: usize| {
        let (from, to) = (points[index], points[index + 1]);
        let run = f32::from(to.x - from.x);
        if run.abs() < f32::EPSILON {
            0.0
        } else {
            f32::from(to.y - from.y) / run
        }
    };
    let mut slopes = Vec::with_capacity(count);
    slopes.push(secant(0));
    for index in 1..count - 1 {
        let (before, after) = (secant(index - 1), secant(index));
        let (left, right) = (
            f32::from(points[index].x - points[index - 1].x),
            f32::from(points[index + 1].x - points[index].x),
        );
        let blend = (before * right + after * left) / (left + right);
        let slope = (before.signum() + after.signum())
            * before.abs().min(after.abs()).min(0.5 * blend.abs());
        slopes.push(if before * after <= 0.0 { 0.0 } else { slope });
    }
    slopes.push(secant(count - 2));
    slopes
}

/// The two control points of the cubic from `points[index]` to the next.
fn controls(points: &[Point<Pixels>], slopes: &[f32], index: usize) -> [Point<Pixels>; 2] {
    let (from, to) = (points[index], points[index + 1]);
    let third = (to.x - from.x) / 3.0;
    [
        point(from.x + third, from.y + third * slopes[index]),
        point(to.x - third, to.y - third * slopes[index + 1]),
    ]
}

/// Trace the curve through `points` into `builder`, from where it stands.
fn trace(builder: &mut PathBuilder, points: &[Point<Pixels>]) {
    let slopes = monotone_slopes(points);
    for index in 0..points.len() - 1 {
        let [control_a, control_b] = controls(points, &slopes, index);
        builder.cubic_bezier_to(points[index + 1], control_a, control_b);
    }
}

fn paint_line(window: &mut Window, points: &[Point<Pixels>], key: Hsla) {
    let mut builder = PathBuilder::stroke(px(2.0));
    builder.move_to(points[0]);
    trace(&mut builder, points);
    if let Ok(path) = builder.build() {
        window.paint_path(path, key);
    }
}

/// The area under one run of a line, its color fading to nothing before the
/// baseline. The gradient spans the area's own height, so a line that runs
/// low keeps as much of its tint as one that runs high.
fn paint_wash(window: &mut Window, points: &[Point<Pixels>], baseline: Pixels, key: Hsla) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    let mut builder = PathBuilder::fill();
    builder.move_to(point(first.x, baseline));
    builder.line_to(*first);
    trace(&mut builder, points);
    builder.line_to(point(last.x, baseline));
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(
            path,
            linear_gradient(
                180.0,
                linear_color_stop(
                    Hsla {
                        a: color::CHART_AREA,
                        ..key
                    },
                    0.0,
                ),
                linear_color_stop(Hsla { a: 0.0, ..key }, color::CHART_AREA_FADE),
            ),
        );
    }
}

/// Where a line is now: a dot in its color, ringed in the card color so it
/// stands off any line it sits on, inside a faint halo of its own color.
fn paint_head(window: &mut Window, center: Point<Pixels>, key: Hsla) {
    let disc = |window: &mut Window, radius: Pixels, fill: Hsla| {
        window.paint_quad(
            gpui::fill(
                Bounds::new(
                    point(center.x - radius, center.y - radius),
                    size(radius * 2.0, radius * 2.0),
                ),
                fill,
            )
            .corner_radii(radius),
        );
    };
    disc(
        window,
        HEAD_HALO,
        Hsla {
            a: color::CHART_HALO,
            ..key
        },
    );
    disc(window, HEAD_RING, color::PANEL.hsla());
    disc(window, HEAD_DOT, key);
}

/// Runs of consecutive readings, as inclusive index ranges.
///
/// Each run becomes its own path, which is what leaves every hole visible.
fn runs(values: &[Option<f32>]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for (index, value) in values.iter().enumerate() {
        match (value, start) {
            (Some(_), None) => start = Some(index),
            (None, Some(first)) => {
                runs.push((first, index - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(first) = start {
        runs.push((first, values.len() - 1));
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(heights: &[f32]) -> Vec<Point<Pixels>> {
        heights
            .iter()
            .enumerate()
            .map(|(index, height)| point(px(index as f32 * 4.0), px(*height)))
            .collect()
    }

    #[test]
    fn the_curve_never_leaves_the_band_of_the_readings_it_joins() {
        // A spike, a plateau, a step and a reversal: everything a noisy CPU
        // temperature does in fifteen minutes.
        let points = line(&[40.0, 40.0, 72.0, 41.0, 41.0, 41.0, 55.0, 30.0, 31.0, 60.0]);
        let slopes = monotone_slopes(&points);
        for index in 0..points.len() - 1 {
            let (from, to) = (points[index].y, points[index + 1].y);
            let (low, high) = (from.min(to), from.max(to));
            for control in controls(&points, &slopes, index) {
                assert!(
                    control.y >= low - px(1e-3) && control.y <= high + px(1e-3),
                    "segment {index}: {control:?} outside {low:?}..{high:?}"
                );
            }
        }
    }

    #[test]
    fn a_turn_and_a_plateau_are_flat_where_they_turn() {
        let slopes = monotone_slopes(&line(&[10.0, 30.0, 10.0, 10.0, 10.0]));
        assert_eq!(slopes[1], 0.0, "a peak is flat at its top");
        assert_eq!(slopes[3], 0.0, "a plateau stays flat");
        assert!(monotone_slopes(&line(&[5.0])).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_line_breaks_at_every_hole() {
        assert_eq!(
            runs(&[Some(1.0), Some(2.0), None, Some(4.0), Some(5.0)]),
            vec![(0, 1), (3, 4)]
        );
        assert_eq!(runs(&[None, Some(1.0), None]), vec![(1, 1)]);
        assert!(runs(&[None, None]).is_empty());
        assert!(runs(&[]).is_empty());
    }
}
