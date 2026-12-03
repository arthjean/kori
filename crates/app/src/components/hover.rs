// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! A fill that fades between its resting and hovered color.
//!
//! GPUI swaps a hover style in on the frame the pointer arrives. Paneflow's
//! caption buttons do not: their wash eases toward the hovered tint over
//! 120 ms and back the same way (`AnimatedHover` in its `ui_primitives.rs`),
//! and this is that element for the GPUI release Kori builds against.
//!
//! The progress lives in the element's own state, keyed by its id, so it
//! survives the frames a fade spans without the view holding anything. A
//! frame is requested only while a fade is running, or when the pointer has
//! crossed the element since the last layout and the next one has to start
//! the fade: a still pointer over a resting element costs nothing.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, Hitbox, Hsla,
    InspectorElementId, InteractiveElement, Interactivity, IntoElement, LayoutId, ParentElement,
    Pixels, Rgba, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window,
};

use crate::theme::HOVER_FADE;

/// Where a fade is, kept between frames.
struct Fade {
    from: f32,
    target: f32,
    started_at: Instant,
    duration: Duration,
    /// Where the element was hit-tested last frame, which is how the next
    /// layout knows whether the pointer is over it before it is painted.
    hitbox: Option<Hitbox>,
}

impl Fade {
    fn resting() -> Self {
        Self {
            from: 0.0,
            target: 0.0,
            started_at: Instant::now(),
            duration: Duration::ZERO,
            hitbox: None,
        }
    }

    fn progress_at(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return self.target;
        }
        let elapsed = now.duration_since(self.started_at).as_secs_f32();
        let linear = (elapsed / self.duration.as_secs_f32()).clamp(0.0, 1.0);
        self.from + (self.target - self.from) * ease_out_quint(linear)
    }

    fn running_at(&self, now: Instant) -> bool {
        !self.duration.is_zero() && now.duration_since(self.started_at) < self.duration
    }

    /// Turn toward the new target from wherever the fade is now, over the
    /// share of the full span that is left to cover, so a pointer that leaves
    /// halfway in comes back out in half the time.
    fn retarget(&mut self, hovered: bool, now: Instant, span: Duration) {
        let target = if hovered { 1.0 } else { 0.0 };
        if target == self.target {
            return;
        }
        let current = self.progress_at(now);
        self.from = current;
        self.target = target;
        self.started_at = now;
        self.duration = span.mul_f32((target - current).abs());
    }

    fn aims_at(&self, hovered: bool) -> bool {
        self.target == if hovered { 1.0 } else { 0.0 }
    }
}

fn ease_out_quint(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(5)
}

/// The color `delta` of the way from `from` to `to`, mixed in sRGB with
/// alpha, as Paneflow mixes it.
pub fn lerp_color(from: Hsla, to: Hsla, delta: f32) -> Hsla {
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    let delta = delta.clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * delta;
    Hsla::from(Rgba {
        r: mix(from.r, to.r),
        g: mix(from.g, to.g),
        b: mix(from.b, to.b),
        a: mix(from.a, to.a),
    })
}

/// An element whose background fades to `hovered` under the pointer.
pub struct HoverFade {
    element: Stateful<Div>,
    resting: Hsla,
    hovered: Hsla,
}

/// Fade `element`'s background between `resting` and `hovered`.
///
/// The element needs an id: the fade is kept in its element state.
pub fn hover_fade(element: Stateful<Div>, resting: Hsla, hovered: Hsla) -> HoverFade {
    HoverFade {
        // An empty hover style is what asks GPUI to re-render the view when the
        // pointer crosses the element, which is the moment a fade starts.
        element: element.hover(|style| style),
        resting,
        hovered,
    }
}

impl Styled for HoverFade {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl InteractiveElement for HoverFade {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.interactivity()
    }
}

impl StatefulInteractiveElement for HoverFade {}

impl ParentElement for HoverFade {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements);
    }
}

impl IntoElement for HoverFade {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for HoverFade {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        <Stateful<Div> as Element>::id(&self.element)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        self.element.source_location()
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let progress = match global_id {
            Some(global_id) => {
                let now = Instant::now();
                let dragging = cx.has_active_drag();
                let (progress, running) =
                    window.with_element_state(global_id, |state: Option<Fade>, window| {
                        let mut fade = state.unwrap_or_else(Fade::resting);
                        let hovered = !dragging
                            && fade
                                .hitbox
                                .as_ref()
                                .is_some_and(|hitbox| hitbox.is_hovered(window));
                        fade.retarget(hovered, now, HOVER_FADE);
                        ((fade.progress_at(now), fade.running_at(now)), fade)
                    });
                if running {
                    window.request_animation_frame();
                }
                progress
            }
            None => 0.0,
        };
        self.element.style().background =
            Some(lerp_color(self.resting, self.hovered, progress).into());
        self.element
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
        let hitbox =
            self.element
                .prepaint(global_id, inspector_id, bounds, request_layout, window, cx);
        if let Some(global_id) = global_id {
            let seen = hitbox.clone();
            window.with_element_state(global_id, |state: Option<Fade>, _| {
                let mut fade = state.unwrap_or_else(Fade::resting);
                fade.hitbox = seen;
                ((), fade)
            });
        }
        hitbox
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
        // The first frame after the element is laid out under a pointer that
        // was already there has nothing that re-renders the view, so the fade
        // asks for the frame that starts it.
        if let Some(global_id) = global_id {
            let dragging = cx.has_active_drag();
            let stale = window.with_element_state(global_id, |state: Option<Fade>, window| {
                let fade = state.unwrap_or_else(Fade::resting);
                let hovered = !dragging
                    && fade
                        .hitbox
                        .as_ref()
                        .is_some_and(|hitbox| hitbox.is_hovered(window));
                (!fade.aims_at(hovered), fade)
            });
            if stale {
                window.request_animation_frame();
            }
        }
        self.element.paint(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_reaches_its_target_in_the_span_and_eases_out() {
        let start = Instant::now();
        let mut fade = Fade::resting();
        fade.retarget(true, start, HOVER_FADE);
        assert_eq!(fade.progress_at(start), 0.0);
        let midway = fade.progress_at(start + HOVER_FADE / 2);
        assert!(
            midway > 0.5,
            "eased out, so past half at half time: {midway}"
        );
        assert_eq!(fade.progress_at(start + HOVER_FADE), 1.0);
        assert!(!fade.running_at(start + HOVER_FADE));
    }

    #[test]
    fn leaving_halfway_returns_in_the_time_it_took_to_get_there() {
        let start = Instant::now();
        let mut fade = Fade::resting();
        fade.retarget(true, start, HOVER_FADE);
        let left = start + HOVER_FADE / 4;
        let reached = fade.progress_at(left);
        fade.retarget(false, left, HOVER_FADE);
        assert_eq!(fade.progress_at(left), reached, "no jump on the way back");
        assert_eq!(fade.duration, HOVER_FADE.mul_f32(reached));
    }

    #[test]
    fn a_still_pointer_starts_nothing() {
        let start = Instant::now();
        let mut fade = Fade::resting();
        fade.retarget(false, start, HOVER_FADE);
        assert!(!fade.running_at(start));
        assert!(fade.aims_at(false));
    }

    #[test]
    fn the_mix_lands_on_both_ends() {
        let (from, to) = (gpui::black(), gpui::white());
        assert_eq!(lerp_color(from, to, 0.0), from);
        assert_eq!(lerp_color(from, to, 1.0), to);
    }
}
