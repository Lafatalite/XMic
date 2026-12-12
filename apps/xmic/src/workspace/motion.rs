//! Frame-driven transitions. The audio service keeps its own polling interval.
use super::*;
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

pub(super) fn animations_enabled() -> bool {
    let mut enabled = windows::core::BOOL(1);
    // SPI_GETCLIENTAREAANIMATION writes one BOOL synchronously.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            Default::default(),
        )
    }
    .is_err()
        || enabled.as_bool()
}

impl Workspace {
    pub(super) fn navigate(&mut self, index: usize) {
        self.popup = None;
        self.popup_index = None;
        self.help = None;
        self.dragging = None;
        self.scroll_drag = None;
        self.pending_control_scroll = None;
        self.about_visited |= index == 3;
        self.page = index;
        self.control_bounds.borrow_mut().clear();
        self.scroll.set_offset(Point::default());
    }

    pub(super) fn reveal(&self, element: Div, id: impl Into<ElementId>) -> AnyElement {
        if !self.animate {
            return element.into_any_element();
        }
        element
            .with_animation(
                id,
                Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint()),
                |panel, t| {
                    panel
                        .relative()
                        .top(px(7. * (1. - t)))
                        .opacity(0.35 + 0.65 * t)
                },
            )
            .into_any_element()
    }

    // The parent control supplies the unique element namespace. This also keeps
    // the switch in the dashboard independent from its counterpart in the editor.
    pub(super) fn switch_track(&self, checked: bool, p: Palette) -> impl IntoElement + use<> {
        let animate = self.animate;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let t = transition("switch", u8::from(checked) as f32, animate, window, cx);
                let color = rgb(p.switch_off).blend(Rgba {
                    a: t,
                    ..rgb(p.switch_on)
                });
                window.paint_quad(fill(bounds, color).corner_radii(px(9.)));
                let thumb = Bounds::new(
                    bounds.origin + point(px(2. + 13. * t), px(2.)),
                    size(px(14.), px(14.)),
                );
                window.paint_quad(fill(thumb, rgb(0xffffff)).corner_radii(px(7.)));
            },
        )
        .flex_none()
        .w(px(31.))
        .h(px(18.))
    }
}

struct Transition {
    from: f32,
    target: f32,
    start: Instant,
}

impl Transition {
    fn value(&self, now: Instant) -> f32 {
        let t = (now.duration_since(self.start).as_secs_f32() / 0.16).min(1.);
        if t >= 1. {
            self.target
        } else {
            self.from + (self.target - self.from) * (1. - (1. - t).powi(3))
        }
    }

    fn advance(&mut self, target: f32, now: Instant) -> f32 {
        let current = self.value(now);
        if self.target != target {
            self.from = current;
            self.target = target;
            self.start = now;
        }
        current
    }
}

/// Resume from the displayed position when a control is reversed mid-transition.
pub(super) fn transition(
    id: &'static str,
    target: f32,
    animate: bool,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    if !animate {
        return target;
    }
    let now = Instant::now();
    let state = window.use_keyed_state(id, cx, |_, _| Transition {
        from: target,
        target,
        start: now,
    });
    let value = state.update(cx, |state, _| state.advance(target, now));
    if value != target {
        window.request_animation_frame();
    }
    value
}

#[cfg(test)]
mod tests {
    use super::Transition;
    use std::time::{Duration, Instant};

    #[test]
    fn switch_reverses_at_the_displayed_position_and_settles() {
        let start = Instant::now();
        let mut tween = Transition {
            from: 0.,
            target: 1.,
            start,
        };
        let halfway = start + Duration::from_millis(80);
        let current = tween.advance(1., halfway);
        assert!(current > 0. && current < 1.);
        assert_eq!(tween.advance(0., halfway), current);
        assert!(tween.advance(0., halfway + Duration::from_millis(50)) < current);
        assert_eq!(tween.advance(0., halfway + Duration::from_millis(160)), 0.);
    }
}
