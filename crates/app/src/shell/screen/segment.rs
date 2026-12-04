// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! A segmented switch: a short list of mutually exclusive choices, all in view.
//!
//! Every choice the Cooling and Lighting screens offer among two to five named
//! values is one of these, so the pump and fan switch, a channel's mode, an
//! effect's speed and the panel's mode read and operate alike. They used to be
//! selects, which hid every value but the current one behind a press and gave
//! an agent reading the screen one word where there were five.
//!
//! Drawn as coss ui's Tabs (`components/ui/tabs.tsx` and the
//! `segmented-control.tsx` it shares its sizes with): a track, idle tabs that
//! are only a label, and one indicator under the chosen tab that slides to the
//! next one rather than jumping. The indicator belongs to the track, not to a
//! tab, which is what lets it travel: the track measures where its tabs were
//! laid out in the same frame it paints, so it never trails a frame behind the
//! way a measured overlay would, and a switch shown for the first time opens
//! with its indicator already in place.
//!
//! Two stated divergences from coss. Labels stay at the body size the rest of
//! the screen uses instead of coss's 14 pixels, and an idle label is the muted
//! token at full strength instead of at 72%, which would fall under the 4.5:1
//! the theme tests hold every label to.
//!
//! One stop per segment, Enter or Space to choose, the same as a button. A
//! segment that cannot be chosen keeps its place and its name, and carries no
//! handler: GPUI has no disabled semantics of its own, so a refusal is real only
//! when nothing is attached.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    Interactivity, LayoutId, Pixels, Point, SharedString, Size, Stateful, StyleRefinement, Window,
    div, fill, prelude::*,
};

use crate::components::focus_ring;
use crate::theme::TypeSize;
use crate::theme::{
    SEGMENT_EASE, SEGMENT_HEIGHT, SEGMENT_INSET, SEGMENT_LEAD_GAP, SEGMENT_RADIUS, SEGMENT_SLIDE,
    SEGMENT_TRACK_RADIUS, color, space, text,
};

/// One choice of a [`segmented`] switch, and whether it is the chosen one.
///
/// Styled and clicked like the element it wraps; the track reads `chosen` to
/// know which tab its indicator goes under.
pub(crate) struct Segment {
    element: Stateful<Div>,
    chosen: bool,
}

impl Styled for Segment {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl InteractiveElement for Segment {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.interactivity()
    }
}

impl StatefulInteractiveElement for Segment {}

/// One choice of a [`segmented`] switch.
///
/// `id` is the element id, stable across renders, which is also what names the
/// choice to anything driving the window. `lead` is drawn before the label: a
/// glyph or a color mark. The caller attaches the click handler, and only when
/// `enabled`.
pub(crate) fn segment(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    lead: Option<AnyElement>,
    chosen: bool,
    enabled: bool,
    tab_index: isize,
) -> Segment {
    let id = id.into();
    let ink = match (chosen, enabled) {
        (true, true) => color::TEXT.hsla(),
        (false, true) => color::TEXT_MUTED.hsla(),
        (true, false) => color::TEXT_MUTED.hsla(),
        (false, false) => color::TEXT_DISABLED.hsla(),
    };
    // The focus ring is reserved inside the tab, so the 8 of padding plus the
    // 2 of ring put the label 10 from the tab's edge: coss's 9 plus its
    // one-pixel transparent border.
    let element = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(SEGMENT_LEAD_GAP)
        .h_full()
        .px(space::SM)
        .rounded(SEGMENT_RADIUS)
        .type_size(text::BODY)
        // A whole-pixel line. GPUI's default of 1.618 times the size makes it
        // 19.4 tall, and at 100% its baseline rounds up a pixel, which left
        // every label 1.5 above the middle of its tab and of the ring beside
        // it, measured on the glass. At 16 the capitals sit within half a
        // pixel of that middle at 100% and at 200%.
        .line_height(text::LINE_SM)
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(ink)
        .whitespace_nowrap()
        // coss lights an idle tab by its label alone: no fill under the
        // pointer, because the only fill in a track is the indicator, and a
        // second one would read as a second choice.
        .when(enabled && !chosen, |tab| {
            tab.hover(|style| style.text_color(color::TEXT.hsla()))
        })
        .children(lead.map(|lead| div().flex().flex_none().child(lead)))
        .child(div().child(label.into()));
    let element = if enabled {
        element.cursor_pointer().tab_index(tab_index).tab_stop(true)
    } else {
        element
    };
    Segment {
        element: focus_ring(element, enabled),
        chosen,
    }
}

/// The track the segments sit in, with the indicator under the chosen one.
///
/// `id` keys where the indicator is between frames, so it is stable across
/// renders and unique on the screen.
pub(crate) fn segmented(
    id: impl Into<ElementId>,
    segments: impl IntoIterator<Item = Segment>,
) -> SegmentTrack {
    let mut chosen = None;
    let mut tabs = Vec::new();
    for (index, segment) in segments.into_iter().enumerate() {
        if segment.chosen && chosen.is_none() {
            chosen = Some(index);
        }
        tabs.push(segment.element);
    }
    let measured = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&measured);
    let inner = div()
        .on_children_prepainted(move |bounds, _, _| *sink.borrow_mut() = bounds)
        .id(id)
        .flex()
        .flex_none()
        .h(SEGMENT_HEIGHT)
        .p(SEGMENT_INSET)
        .gap(SEGMENT_INSET)
        .rounded(SEGMENT_TRACK_RADIUS)
        .children(tabs);
    SegmentTrack {
        inner,
        chosen,
        measured,
        indicator: None,
    }
}

/// A [`segmented`] switch, ready to be laid out.
pub(crate) struct SegmentTrack {
    inner: Stateful<Div>,
    chosen: Option<usize>,
    /// Where the tabs were laid out this frame, written by the track's own
    /// prepaint before it places the indicator.
    measured: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Where the indicator is painted this frame, in window coordinates.
    indicator: Option<Bounds<Pixels>>,
}

impl Styled for SegmentTrack {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

impl IntoElement for SegmentTrack {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SegmentTrack {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        <Stateful<Div> as Element>::id(&self.inner)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner
            .request_layout(global_id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let prepaint =
            self.inner
                .prepaint(global_id, inspector_id, bounds, request_layout, window, cx);
        // Kept relative to the track, so a track that moves with the page
        // carries its indicator along instead of sliding it across the move.
        let target = self
            .chosen
            .and_then(|index| self.measured.borrow().get(index).copied())
            .map(|tab| Bounds::new(tab.origin - bounds.origin, tab.size));
        self.indicator = target.map(|target| {
            let placed = match global_id {
                Some(global_id) => {
                    let now = Instant::now();
                    let (placed, running) =
                        window.with_element_state(global_id, |state: Option<Slide>, _| {
                            let mut slide = state.unwrap_or_else(|| Slide::resting(target));
                            slide.retarget(target, now, SEGMENT_SLIDE);
                            ((slide.at(now), slide.running_at(now)), slide)
                        });
                    if running {
                        window.request_animation_frame();
                    }
                    placed
                }
                None => target,
            };
            Bounds::new(placed.origin + bounds.origin, placed.size)
        });
        prepaint
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // The track, then the indicator, then the tabs over both: painted here
        // rather than as the track's own background, which the inner element
        // would lay over the indicator.
        let wash = color::TEXT.hsla();
        window.paint_quad(
            fill(bounds, wash.alpha(color::TAB_TRACK)).corner_radii(SEGMENT_TRACK_RADIUS),
        );
        if let Some(indicator) = self.indicator {
            window.paint_quad(
                fill(indicator, wash.alpha(color::TAB_INDICATOR)).corner_radii(SEGMENT_RADIUS),
            );
        }
        self.inner.paint(
            global_id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
    }
}

/// Where the indicator is going, kept between frames.
#[derive(Debug, Clone, Copy)]
struct Slide {
    from: Bounds<Pixels>,
    to: Bounds<Pixels>,
    started_at: Instant,
    duration: Duration,
}

impl Slide {
    /// Already under `at`: a switch shown for the first time does not slide in.
    fn resting(at: Bounds<Pixels>) -> Self {
        Self {
            from: at,
            to: at,
            started_at: Instant::now(),
            duration: Duration::ZERO,
        }
    }

    fn progress_at(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.duration_since(self.started_at).as_secs_f32();
        ease((elapsed / self.duration.as_secs_f32()).clamp(0.0, 1.0))
    }

    fn at(&self, now: Instant) -> Bounds<Pixels> {
        let t = self.progress_at(now);
        let mix = |a: Pixels, b: Pixels| a + (b - a) * t;
        Bounds::new(
            Point::new(
                mix(self.from.origin.x, self.to.origin.x),
                mix(self.from.origin.y, self.to.origin.y),
            ),
            Size::new(
                mix(self.from.size.width, self.to.size.width),
                mix(self.from.size.height, self.to.size.height),
            ),
        )
    }

    fn running_at(&self, now: Instant) -> bool {
        !self.duration.is_zero() && now.duration_since(self.started_at) < self.duration
    }

    /// Head for `target` from wherever the indicator is now, over the whole
    /// span, as a CSS transition restarted mid-flight does. A tab whose width
    /// changed under a still choice takes the same path, so the indicator
    /// follows a label that grows instead of snapping to it.
    fn retarget(&mut self, target: Bounds<Pixels>, now: Instant, span: Duration) {
        if target == self.to {
            return;
        }
        self.from = self.at(now);
        self.to = target;
        self.started_at = now;
        self.duration = span;
    }
}

/// [`SEGMENT_EASE`] at `x`, a CSS `cubic-bezier` curve: the curve's time is
/// found by bisection, which needs no derivative and is exact to a float in
/// 24 halvings, and its height at that time is the progress.
fn ease(x: f32) -> f32 {
    let [x1, y1, x2, y2] = SEGMENT_EASE;
    let bezier = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * a * u * u * t + 3.0 * b * u * t * t + t * t * t
    };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if bezier(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    bezier(y1, y2, (low + high) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn tab(x: f32, width: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(2.0)), size(px(width), px(30.0)))
    }

    #[test]
    fn the_curve_starts_and_lands_where_css_does() {
        assert!(ease(0.0).abs() < 1e-4);
        assert!((ease(1.0) - 1.0).abs() < 1e-4);
        // `cubic-bezier(0.4, 0, 0.2, 1)` is slow out and slow in, symmetric
        // enough to sit near the middle at half time.
        let half = ease(0.5);
        assert!(half > 0.7 && half < 0.85, "{half}");
        assert!(ease(0.1) < 0.1, "eased in: {}", ease(0.1));
    }

    #[test]
    fn a_switch_shown_for_the_first_time_does_not_slide() {
        let start = Instant::now();
        let mut slide = Slide::resting(tab(2.0, 60.0));
        slide.retarget(tab(2.0, 60.0), start, SEGMENT_SLIDE);
        assert!(!slide.running_at(start));
        assert_eq!(slide.at(start), tab(2.0, 60.0));
    }

    #[test]
    fn choosing_another_tab_slides_there_in_the_span() {
        let start = Instant::now();
        let mut slide = Slide::resting(tab(2.0, 60.0));
        slide.retarget(tab(64.0, 80.0), start, SEGMENT_SLIDE);
        assert_eq!(slide.at(start), tab(2.0, 60.0));
        let midway = slide.at(start + SEGMENT_SLIDE / 2);
        assert!(midway.origin.x > px(2.0) && midway.origin.x < px(64.0));
        assert!(midway.size.width > px(60.0) && midway.size.width < px(80.0));
        assert_eq!(slide.at(start + SEGMENT_SLIDE), tab(64.0, 80.0));
        assert!(!slide.running_at(start + SEGMENT_SLIDE));
    }

    #[test]
    fn a_choice_changed_mid_flight_turns_from_where_the_indicator_is() {
        let start = Instant::now();
        let mut slide = Slide::resting(tab(2.0, 60.0));
        slide.retarget(tab(64.0, 80.0), start, SEGMENT_SLIDE);
        let turn = start + SEGMENT_SLIDE / 4;
        let reached = slide.at(turn);
        slide.retarget(tab(146.0, 50.0), turn, SEGMENT_SLIDE);
        assert_eq!(slide.at(turn), reached, "no jump when it turns");
        assert_eq!(slide.at(turn + SEGMENT_SLIDE), tab(146.0, 50.0));
    }
}
