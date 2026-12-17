//! Native 120 FPS GPU-accelerated animation helpers built on GPUI 0.3.0's
//! `AnimationExt` (`with_animation`) and physics `SpringAnimation` (`with_spring`).

use std::time::Duration;

use gpui::{
    div, ease_out_quint, hsla, prelude::*, pulsating_between, px, Animation, AnimationExt,
    AnimationPhase, AnyElement, ElementId, SharedString, SpringAnimation, SpringConfig,
};

use super::theme::Palette;

/// Smooth ease-out fade + subtle vertical settle for page & tab transitions.
pub fn fade_slide_in(
    el: gpui::Div,
    id: impl Into<ElementId>,
    duration_ms: u64,
    slide_px: f32,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(duration_ms)).with_easing(ease_out_quint()),
        move |el, delta| {
            let y = (1.0 - delta) * slide_px;
            el.opacity(delta.clamp(0.0, 1.0)).pt(px(y.max(0.0)))
        },
    )
    .into_any_element()
}

/// Exact MapleLink `ctxIn` popup entrance (150ms ease-out fade + 5px drop-in).
pub fn popup_enter(el: gpui::Div, id: impl Into<ElementId>) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(150)).with_easing(ease_out_quint()),
        |el, delta| {
            let offset = (1.0 - delta) * 5.0;
            el.opacity(delta.clamp(0.0, 1.0)).mt(px(offset))
        },
    )
    .into_any_element()
}

/// Smooth backdrop fade-in (160ms) for modals.
pub fn modal_backdrop_enter(
    el: gpui::Stateful<gpui::Div>,
    id: impl Into<ElementId>,
) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
        |el, delta| el.opacity(delta.clamp(0.0, 1.0)),
    )
    .into_any_element()
}

/// Smooth modal card rise-in (180ms ease-out).
pub fn modal_card_enter(el: gpui::Div, id: impl Into<ElementId>) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
        |el, delta| {
            let offset = (1.0 - delta) * 10.0;
            el.opacity(delta.clamp(0.0, 1.0)).mt(px(offset))
        },
    )
    .into_any_element()
}

/// Smooth toast slide-up + fade-in (180ms ease-out).
pub fn toast_enter(el: gpui::Stateful<gpui::Div>, id: impl Into<ElementId>) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()),
        |el, delta| {
            let offset = (1.0 - delta) * 8.0;
            el.opacity(delta.clamp(0.0, 1.0)).mb(px(offset))
        },
    )
    .into_any_element()
}

/// Subtle GPU breathing pulse for active/running status dots.
pub fn pulse_dot(el: gpui::Div, id: impl Into<ElementId>) -> AnyElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(1800))
            .repeat()
            .with_easing(pulsating_between(0.45, 1.0)),
        |el, alpha| el.opacity(alpha),
    )
    .into_any_element()
}

/// Physics spring toggle switch track + sliding knob (smooth position & color interpolation).
pub fn spring_toggle_inner(
    spring_id: impl Into<SharedString>,
    checked: bool,
    p: &Palette,
) -> AnyElement {
    let off_track = p.surface_hover;
    let on_track = hsla(p.accent.h, p.accent.s, p.accent.l, 0.34);
    let off_knob = p.text_dim;
    let on_knob = p.accent;
    let border_off = p.border;
    let border_on = hsla(p.accent.h, p.accent.s, p.accent.l, 0.40);

    let spring = SpringAnimation::new(SpringConfig::new(420.0, 32.0, 1.0))
        .to(AnimationPhase::from(checked));

    div()
        .relative()
        .w(px(34.0))
        .h(px(18.0))
        .rounded(px(99.0))
        .border_1()
        .with_spring(spring_id.into(), spring, move |track, phase| {
            let knob_left = phase.interpolate_clamped(2.0_f32, 17.0_f32);
            let track_bg = phase.interpolate_clamped(off_track, on_track);
            let knob_bg = phase.interpolate_clamped(off_knob, on_knob);
            let track_border = phase.interpolate_clamped(border_off, border_on);
            track
                .bg(track_bg)
                .border_color(track_border)
                .child(
                    div()
                        .absolute()
                        .top(px(1.5))
                        .left(px(knob_left))
                        .w(px(13.0))
                        .h(px(13.0))
                        .rounded(px(99.0))
                        .bg(knob_bg),
                )
        })
        .into_any_element()
}
