// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The liquid-temperature curve editor and the plot it draws.
//!
//! Editing here changes nothing on the device: the surface is a pure view of
//! the pending curve, and what turns it into a write happens elsewhere. The
//! plot, its two axes, the value of the node the keyboard is on and the marker
//! showing where the coolant sits are one canvas, so the mapping between a
//! node and a pixel is stated once and read by the painter, the labels and the
//! hit test alike.

use std::rc::Rc;

use gpui::{
    App, Bounds, Div, FontWeight, Hsla, PathBuilder, Pixels, Point, Stateful, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::*, px, size,
};

use kori_core::profile::{
    CURVE_NODE_COUNT, CurveNodes, MAX_DUTY_PERCENT, duty_from_percent, duty_to_percent,
};

use crate::theme::{CURVE_EDITOR_HEIGHT, DEGREE_C, color, numeric_font, text};

use super::chart::{line_height, measure, paint_text, ramp};
use super::{ControlState, focus_ring, stroke_line};

/// The liquid-temperature curve editor.
///
/// Editing here changes nothing on the device: the surface is a pure view of
/// the pending curve, and applying it is a separate, explicit action.
pub struct CurveEditor {
    nodes: CurveNodes,
    selected: usize,
    state: ControlState,
    tab_index: isize,
    /// Where to publish the plot area, so a press can be mapped onto a node.
    bounds_sink: Option<Rc<dyn Fn(Bounds<Pixels>)>>,
    /// Liquid temperature to mark on the plot, when one has been read.
    liquid_c: Option<f32>,
}

impl CurveEditor {
    pub fn new(nodes: CurveNodes) -> Self {
        Self {
            nodes,
            selected: 0,
            state: ControlState::Enabled,
            tab_index: 0,
            bounds_sink: None,
            liquid_c: None,
        }
    }

    /// The reading the curve is actually steered by, marked on the plot.
    ///
    /// `None` when nothing has been read, which is drawn as no marker rather
    /// than as a marker at zero.
    pub fn liquid(mut self, celsius: Option<f32>) -> Self {
        self.liquid_c = celsius;
        self
    }

    pub fn selected(mut self, index: usize) -> Self {
        self.selected = index.min(CURVE_NODE_COUNT - 1);
        self
    }

    pub fn state(mut self, state: ControlState) -> Self {
        self.state = state;
        self
    }

    pub fn tab_index(mut self, index: isize) -> Self {
        self.tab_index = index;
        self
    }

    /// Where to publish the plot area, for hit testing.
    ///
    /// The same shape the slider publishes through, and withheld for the same
    /// reason: a plot that cannot be edited records nothing, so a press cannot
    /// grab a curve the hardware refused.
    pub fn bounds_sink(mut self, sink: Rc<dyn Fn(Bounds<Pixels>)>) -> Self {
        self.bounds_sink = Some(sink);
        self
    }

    pub fn render(self) -> Stateful<Div> {
        let nodes = self.nodes;
        let selected = self.selected;
        let enabled = self.state.is_enabled();
        let sink = self.bounds_sink.clone();
        let liquid_c = self.liquid_c;

        let plot = canvas(
            move |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window: &mut Window, cx: &mut App| {
                let area = plot_area(window, bounds);
                if let Some(sink) = &sink {
                    sink(area);
                }
                paint_axes(window, cx, bounds, area);
                paint_curve(window, area, &nodes, enabled);
                paint_liquid_marker(window, area, liquid_c, &nodes);
                paint_handles(window, area, &nodes, selected, enabled);
                if enabled {
                    paint_bubble(window, cx, bounds, area, &nodes, selected);
                }
            },
        )
        .size_full();

        let frame = div()
            .id("curve-plot")
            .w_full()
            .min_w_0()
            .h(CURVE_EDITOR_HEIGHT)
            .child(plot);

        let mut frame = focus_ring(frame, enabled);
        if enabled {
            frame = frame
                .tab_index(self.tab_index)
                .tab_stop(true)
                .cursor_pointer();
        }
        frame
    }
}

/// Room above the top of the scale, which the value bubble of a node near the
/// top folds into rather than past the edge.
const TOP_ROOM: Pixels = px(12.0);
/// The band under the plot the temperature labels sit in.
const X_AXIS_BAND: Pixels = px(24.0);
/// Gap between the duty labels and the grid they name.
const Y_AXIS_GAP: Pixels = px(10.0);
/// Space kept between the grid's ends and the first and last node, so a
/// handle at either end is whole rather than cut by the edge of the grid.
const NODE_INSET: Pixels = px(10.0);
/// A node: a dot of the curve's color in a ring of the card, and the one the
/// keyboard is on wears a halo around both.
const HANDLE_DOT: Pixels = px(4.5);
const HANDLE_RING: Pixels = px(7.0);
const HANDLE_HALO: Pixels = px(12.0);
/// The value bubble over the selected node.
const BUBBLE_PADDING_X: Pixels = px(8.0);
const BUBBLE_HEIGHT: Pixels = px(22.0);
const BUBBLE_GAP: Pixels = px(12.0);
/// The duty steps with a gridline, and the ones with a label beside it.
const GRID_STEPS: [u8; 5] = [0, 25, 50, 75, 100];
const LABELED_STEPS: [u8; 3] = [0, 50, 100];
/// The nodes whose temperature is written under the plot: every ten degrees,
/// and the last node, which closes the range.
const LABELED_NODES: [usize; 5] = [0, 2, 4, 6, CURVE_NODE_COUNT - 1];

/// The rectangle the nodes are placed in, which is also the one published for
/// hit testing, so a press lands where a handle is drawn.
fn plot_area(window: &Window, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
    let gutter = measure(window, "100%", text::LABEL_SM, numeric_font()) + Y_AXIS_GAP;
    Bounds::new(
        point(
            bounds.origin.x + gutter + NODE_INSET,
            bounds.origin.y + TOP_ROOM,
        ),
        size(
            (bounds.size.width - gutter - NODE_INSET * 2.0).max(px(1.0)),
            (bounds.size.height - TOP_ROOM - X_AXIS_BAND).max(px(1.0)),
        ),
    )
}

/// The color the curve wears at `duty`: the overview dials' ramp, read on the
/// duty scale, so a high speed is the same ice here as a full dial there.
fn tint(duty: u8, enabled: bool) -> Hsla {
    if enabled {
        ramp(f32::from(duty) / 255.0)
    } else {
        color::TEXT_DISABLED.hsla()
    }
}

/// Gridlines, quiet and solid, and the few labels the eye needs: three duty
/// steps up the side and five temperatures along the foot.
fn paint_axes(window: &mut Window, cx: &mut App, bounds: Bounds<Pixels>, area: Bounds<Pixels>) {
    let left = area.origin.x - NODE_INSET;
    let right = area.origin.x + area.size.width + NODE_INSET;
    let font = numeric_font();
    let label_line = line_height(text::LABEL_SM);
    for step in GRID_STEPS {
        let y = plot_node(0, duty_from_percent(step), area).y;
        stroke_line(
            window,
            point(left, y),
            point(right, y),
            px(1.0),
            color::GRID.hsla(),
        );
        if LABELED_STEPS.contains(&step) {
            let label = format!("{step}%");
            let width = measure(window, &label, text::LABEL_SM, font.clone());
            paint_text(
                window,
                cx,
                &label,
                point(left - Y_AXIS_GAP - width, y - label_line / 2.0),
                text::LABEL_SM,
                color::TEXT_MUTED.hsla(),
                font.clone(),
            );
        }
    }
    let foot = bounds.origin.y + bounds.size.height - X_AXIS_BAND + px(6.0);
    for index in LABELED_NODES {
        let label = format!("{:.0}{DEGREE_C}", CurveNodes::temperature_at(index));
        let width = measure(window, &label, text::LABEL_SM, font.clone());
        let x = plot_node(index, 0, area).x - width / 2.0;
        paint_text(
            window,
            cx,
            &label,
            point(x.min(right - width), foot),
            text::LABEL_SM,
            color::TEXT_MUTED.hsla(),
            font.clone(),
        );
    }
}

/// Position of one curve node inside the plot area.
///
/// Temperature runs left to right over the kernel's 20-59 C range, duty runs
/// bottom to top over the full 0-255 PWM scale.
fn plot_node(index: usize, duty: u8, bounds: Bounds<Pixels>) -> Point<Pixels> {
    let across = index.min(CURVE_NODE_COUNT - 1) as f32 / (CURVE_NODE_COUNT - 1) as f32;
    let up = duty as f32 / 255.0;
    Point {
        x: bounds.origin.x + bounds.size.width * across,
        y: bounds.origin.y + bounds.size.height * (1.0 - up),
    }
}

/// The node a pointer position selects, and the duty that height represents.
///
/// The height is read as whole percent rather than as one of 256 duties. That
/// is the scale the device actually has: the driver stores a percentage, so
/// two duties a step apart routinely mean the same setting. Reading finer than
/// the hardware can hold would make some values unreachable, since the plot is
/// shorter than 256 pixels, and would let a pixel of hand tremor produce an
/// edit that writes a full curve and changes nothing.
pub fn node_at(bounds: Bounds<Pixels>, position: Point<Pixels>) -> (usize, u8) {
    let width = f32::from(bounds.size.width).max(1.0);
    let height = f32::from(bounds.size.height).max(1.0);
    let across = ((f32::from(position.x) - f32::from(bounds.origin.x)) / width).clamp(0.0, 1.0);
    let up = 1.0 - ((f32::from(position.y) - f32::from(bounds.origin.y)) / height).clamp(0.0, 1.0);

    let index = (across * (CURVE_NODE_COUNT - 1) as f32).round() as usize;
    let percent = (up * MAX_DUTY_PERCENT as f32).round().clamp(0.0, 100.0) as u8;
    (index.min(CURVE_NODE_COUNT - 1), duty_from_percent(percent))
}

/// The line and the wash under it.
///
/// Straight between nodes, because that is what the device runs: the daemon
/// writes the linear interpolation, and a smoothed drawing would show a speed
/// at some temperature that the hardware is not going to hold. The line takes
/// the dials' ramp from the lowest node's duty to the highest's, so the color
/// of a stretch of the line says how hard it drives the channel.
fn paint_curve(window: &mut Window, area: Bounds<Pixels>, nodes: &CurveNodes, enabled: bool) {
    let points: Vec<Point<Pixels>> = nodes
        .duty
        .iter()
        .enumerate()
        .map(|(index, duty)| plot_node(index, *duty, area))
        .collect();
    let (low, high) = nodes
        .duty
        .iter()
        .fold((u8::MAX, u8::MIN), |(low, high), duty| {
            (low.min(*duty), high.max(*duty))
        });
    let (top, foot) = (tint(high, enabled), tint(low, enabled));
    // The wash is the ramp's blue whatever the curve's height: the ice the
    // line reaches near full speed is near white, and a wash of it reads as
    // gray fog rather than as an amount of cooling.
    let wash_color = if enabled {
        color::GAUGE[1].hsla()
    } else {
        color::TEXT_DISABLED.hsla()
    };
    let floor = area.origin.y + area.size.height;

    let mut wash = PathBuilder::fill();
    wash.move_to(point(points[0].x, floor));
    for at in &points {
        wash.line_to(*at);
    }
    wash.line_to(point(points[points.len() - 1].x, floor));
    wash.close();
    if let Ok(path) = wash.build() {
        window.paint_path(
            path,
            linear_gradient(
                180.0,
                linear_color_stop(
                    Hsla {
                        a: color::CURVE_AREA,
                        ..wash_color
                    },
                    0.0,
                ),
                linear_color_stop(
                    Hsla {
                        a: 0.0,
                        ..wash_color
                    },
                    1.0,
                ),
            ),
        );
    }

    let mut line = PathBuilder::stroke(px(2.5));
    line.move_to(points[0]);
    for at in &points[1..] {
        line.line_to(*at);
    }
    if let Ok(path) = line.build() {
        // A gradient across a flat line has no height to run over and paints
        // nothing; a flat curve is one duty, so it is one color.
        if high == low {
            window.paint_path(path, top);
        } else {
            window.paint_path(
                path,
                linear_gradient(
                    180.0,
                    linear_color_stop(top, 0.0),
                    linear_color_stop(foot, 1.0),
                ),
            );
        }
    }
}

/// The nodes, each a handle in its own color on the ramp, ringed in the card
/// so it stands off the line it sits on. The one the keyboard is on is larger
/// and haloed, so the selection reads without relying on color alone.
fn paint_handles(
    window: &mut Window,
    area: Bounds<Pixels>,
    nodes: &CurveNodes,
    selected: usize,
    enabled: bool,
) {
    for (index, duty) in nodes.duty.iter().enumerate() {
        let center = plot_node(index, *duty, area);
        let key = tint(*duty, enabled);
        if index == selected && enabled {
            paint_dot(
                window,
                center,
                HANDLE_HALO,
                Hsla {
                    a: color::CHART_HALO,
                    ..key
                },
            );
            paint_dot(window, center, HANDLE_RING + px(1.0), color::PANEL.hsla());
            paint_dot(window, center, HANDLE_DOT + px(1.5), key);
        } else {
            paint_dot(window, center, HANDLE_RING, color::PANEL.hsla());
            paint_dot(window, center, HANDLE_DOT, key);
        }
    }
}

/// The value of the node the keyboard is on, in a bubble over it.
///
/// What a pointer user reads off the axes and a keyboard user cannot, said
/// where the eye already is. Above the node, unless that would leave the
/// canvas, then under it.
fn paint_bubble(
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    area: Bounds<Pixels>,
    nodes: &CurveNodes,
    selected: usize,
) {
    let index = selected.min(CURVE_NODE_COUNT - 1);
    let duty = nodes.duty[index];
    let center = plot_node(index, duty, area);
    let label = format!(
        "{:.0}{DEGREE_C}  {}%",
        CurveNodes::temperature_at(index),
        duty_to_percent(duty)
    );
    let font = crate::components::chart::ui_font(FontWeight::MEDIUM);
    let width = measure(window, &label, text::LABEL_SM, font.clone()) + BUBBLE_PADDING_X * 2.0;
    let above = center.y - BUBBLE_GAP - BUBBLE_HEIGHT;
    let top = if above >= bounds.origin.y {
        above
    } else {
        center.y + BUBBLE_GAP
    };
    // On whole pixels, so the quad and the text inside it round the same way:
    // left on the node's fractional height, the label stood a pixel above the
    // middle of its bubble at 100%.
    let top = top.round();
    let left = (center.x - width / 2.0)
        .max(bounds.origin.x)
        .min(bounds.origin.x + bounds.size.width - width)
        .round();
    let bubble = Bounds::new(point(left, top), size(width, BUBBLE_HEIGHT));
    window.paint_quad(
        gpui::fill(bubble, color::MENU.hsla())
            .corner_radii(BUBBLE_HEIGHT / 2.0)
            .border_widths(px(1.0))
            .border_color(color::TEXT.alpha(0.10)),
    );
    paint_text(
        window,
        cx,
        &label,
        point(
            left + BUBBLE_PADDING_X,
            top + (BUBBLE_HEIGHT - line_height(text::LABEL_SM)) / 2.0 + crate::theme::CAP_RISE,
        ),
        text::LABEL_SM,
        color::TEXT.hsla(),
        font,
    );
}

/// A filled circle of `radius` centered on `center`.
fn paint_dot(window: &mut Window, center: Point<Pixels>, radius: Pixels, color: Hsla) {
    let bounds = Bounds::new(
        point(center.x - radius, center.y - radius),
        size(radius * 2.0, radius * 2.0),
    );
    window.paint_quad(gpui::fill(bounds, color).corner_radii(radius));
}

/// Where the coolant currently sits, and what the curve commands there.
///
/// Drawn only when the reading falls inside the range the curve covers: a
/// marker pinned to an edge would claim a temperature the plot cannot show.
///
/// Dashed rather than solid, because everything else on the plot is an
/// intention and this one line is a measurement. It runs from the foot of the
/// plot up to the curve and stops there, and the dot where it meets the curve
/// is the duty in force right now, white in a halo, from the same
/// interpolation the daemon writes.
fn paint_liquid_marker(
    window: &mut Window,
    area: Bounds<Pixels>,
    liquid_c: Option<f32>,
    nodes: &CurveNodes,
) {
    let Some(celsius) = liquid_c else { return };
    let first = CurveNodes::temperature_at(0);
    let last = CurveNodes::temperature_at(CURVE_NODE_COUNT - 1);
    if celsius < first || celsius > last {
        return;
    }
    let Some(duty) = nodes.interpolate().duty_at(celsius) else {
        return;
    };
    let across = (celsius - first) / (last - first);
    let x = area.origin.x + area.size.width * across;
    let y = area.origin.y + area.size.height * (1.0 - f32::from(duty) / 255.0);
    let mut builder = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(4.0)]);
    builder.move_to(point(x, area.origin.y + area.size.height));
    builder.line_to(point(x, y));
    if let Ok(path) = builder.build() {
        window.paint_path(path, color::TEXT_MUTED.alpha(0.7));
    }
    let center = point(x, y);
    paint_dot(window, center, px(9.0), color::TEXT.alpha(0.16));
    paint_dot(window, center, px(5.5), color::PANEL.hsla());
    paint_dot(window, center, px(3.5), color::TEXT.hsla());
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn plot() -> Bounds<Pixels> {
        Bounds {
            origin: Point {
                x: px(0.0),
                y: px(0.0),
            },
            size: size(px(400.0), px(200.0)),
        }
    }

    #[test]
    fn curve_nodes_map_onto_the_plot_area() {
        let bounds = plot();

        let bottom_left = plot_node(0, 0, bounds);
        assert_eq!(bottom_left.x, px(0.0));
        assert_eq!(bottom_left.y, px(200.0));

        let top_right = plot_node(CURVE_NODE_COUNT - 1, 255, bounds);
        assert_eq!(top_right.x, px(400.0));
        assert_eq!(top_right.y, px(0.0));

        // An index past the last node is clamped into the plot rather than
        // painted outside it.
        assert_eq!(plot_node(99, 255, bounds).x, px(400.0));
    }

    #[test]
    fn a_pointer_position_resolves_to_a_node_and_a_duty() {
        let bounds = plot();

        assert_eq!(
            node_at(
                bounds,
                Point {
                    x: px(0.0),
                    y: px(200.0)
                }
            ),
            (0, 0)
        );
        assert_eq!(
            node_at(
                bounds,
                Point {
                    x: px(400.0),
                    y: px(0.0)
                }
            ),
            (CURVE_NODE_COUNT - 1, 255)
        );

        // Halfway across selects the middle node; halfway up is half duty.
        let (index, duty) = node_at(
            bounds,
            Point {
                x: px(200.0),
                y: px(100.0),
            },
        );
        assert!((4..=5).contains(&index), "index {index}");
        assert!((126..=129).contains(&duty), "duty {duty}");

        // A position outside the plot is clamped, never wrapped.
        assert_eq!(
            node_at(
                bounds,
                Point {
                    x: px(-40.0),
                    y: px(900.0)
                }
            ),
            (0, 0)
        );
    }
}
