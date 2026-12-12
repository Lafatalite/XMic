//! Navigation and live transport shared by every workspace page.
use super::*;
use xmic_app_runtime::ui_model::meter_fill_percent;

impl Workspace {
    pub(super) fn scrollbar(&self, p: Palette, cx: &Context<Self>) -> Div {
        let scroll = self.scroll.clone();
        div()
            .absolute()
            .right(px(2.))
            .top_0()
            .bottom_0()
            .w(px(12.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, event: &MouseDownEvent, _, cx| {
                    if let Some((top, length)) = thumb(&s.scroll) {
                        let y = event.position.y - top;
                        s.scroll_drag = Some(if y >= px(0.) && y <= length {
                            y
                        } else {
                            length / 2.
                        });
                        s.drag_scrollbar(event.position.y);
                        cx.notify();
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        if let Some((top, length)) = thumb(&scroll) {
                            let rect = Bounds::new(
                                point(bounds.left() + px(4.), top),
                                size(px(4.), length),
                            );
                            window.paint_quad(
                                fill(rect, rgba((p.muted << 8) | 0x60)).corner_radii(px(2.)),
                            );
                        }
                    },
                )
                .size_full(),
            )
    }

    pub(super) fn drag_scrollbar(&self, y: Pixels) {
        if let (Some(grab), Some((_, length))) = (self.scroll_drag, thumb(&self.scroll)) {
            let track = self.scroll.bounds();
            let travel = track.size.height - length - px(12.);
            let position = ((y - track.top() - px(6.) - grab) / travel).clamp(0., 1.);
            self.scroll
                .set_offset(point(px(0.), -self.scroll.max_offset().height * position));
        }
    }

    fn bar_content(&self) -> Div {
        div()
            .w(px(self.layout.content_width))
            .mx_auto()
            .h_full()
            .flex()
            .items_center()
            .justify_between()
    }

    pub(super) fn top_bar(&self, p: Palette, cx: &Context<Self>) -> Div {
        let compact = self.layout.medium_content();
        let brand = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .size(px(34.))
                    .rounded(px(11.))
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(rgb(0x9981ff), 0.),
                        linear_color_stop(rgb(0x5540d8), 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon("brand-audio-waveform", 23., 0xffffff)),
            )
            .child(
                div()
                    .text_size(px(21.))
                    .line_height(px(28.))
                    .font_weight(FontWeight(750.))
                    .child(fixture_evidence::text("XMic")),
            );
        let index = self.page;
        let animate = self.animate;
        let tab_width = if compact { 90. } else { 116. };
        let mut links = div().relative().flex().h_full().items_center().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let pos =
                        motion::transition("nav-highlight", index as f32, animate, window, cx);
                    let marker = Bounds::new(
                        point(
                            bounds.left() + px((pos + 0.5) * tab_width - 17.),
                            bounds.bottom() - px(3.),
                        ),
                        size(px(34.), px(3.)),
                    );
                    window.paint_quad(fill(marker, rgb(p.accent)).corner_radii(px(1.5)));
                },
            )
            .absolute()
            .inset_0(),
        );
        for (i, (name, icon)) in [
            ("monitor", "layout-dashboard"),
            ("routing", "route"),
            ("processing", "sliders-horizontal"),
            ("about", "info"),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = index == i;
            let color = if selected { p.accent } else { p.muted };
            let mut tab = self
                .control(format!("nav-{i}"), Action::Nav(i), p, cx)
                .w(px(tab_width))
                .h(px(36.))
                .rounded(px(10.))
                .text_size(px(if compact { 13. } else { 14. }))
                .text_color(rgb(color))
                .font_weight(FontWeight(if selected { 690. } else { 540. }))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(7.))
                .hover(|s| s.bg(rgba(p.nav_active_bg)).text_color(rgb(p.accent)))
                .when(!compact, |tab| tab.child(self.icon(icon, 16., color)))
                .child(fixture_evidence::text(
                    self.tr(&format!("navigation.{name}")),
                ));
            if i == 3 && self.available_update().is_some() {
                tab = tab.child(fixture_evidence::anchor(
                    "update-red-dot",
                    div()
                        .absolute()
                        .right(px(9.))
                        .top(px(5.))
                        .size(px(7.))
                        .rounded_full()
                        .bg(rgb(p.danger)),
                ));
            }
            links = links.child(tab);
        }
        let (theme, next, next_label) = match self.ui.theme {
            ThemePreference::System => (
                "common.themeSystem",
                ThemePreference::Light,
                "common.themeLight",
            ),
            ThemePreference::Light => (
                "common.themeLight",
                ThemePreference::Dark,
                "common.themeDark",
            ),
            ThemePreference::Dark => (
                "common.themeDark",
                ThemePreference::System,
                "common.themeSystem",
            ),
        };
        let english = self.ui.language == Language::English;
        let language = if english {
            Language::Chinese
        } else {
            Language::English
        };
        let preference = |id, icon, label: String, hint: String, ui| {
            self.control(id, Action::Ui(ui), p, cx)
                .h(px(34.))
                .px(px(9.))
                .rounded(px(9.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_color(rgb(p.secondary))
                .text_size(px(12.))
                .font_weight(FontWeight(560.))
                .hover(|style| style.bg(rgb(p.strong)))
                .child(self.icon(icon, 16., p.secondary))
                .child(fixture_evidence::text(label))
                .tooltip(move |_, cx| {
                    cx.new(|_| HelpTooltip {
                        text: hint.clone().into(),
                        p,
                    })
                    .into()
                })
        };
        let preferences = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .child(preference(
                "theme-cycle",
                "sun-moon",
                self.tr(theme),
                format!("{} → {}", self.tr("common.theme"), self.tr(next_label)),
                UiPreferences {
                    theme: next,
                    ..self.ui
                },
            ))
            .child(div().w(px(1.)).h(px(16.)).bg(rgb(p.line)))
            .child(preference(
                "language-cycle",
                "languages",
                if english { "EN" } else { "中文" }.into(),
                if english {
                    "切换到中文"
                } else {
                    "Switch to English"
                }
                .into(),
                UiPreferences {
                    language,
                    ..self.ui
                },
            ));
        div()
            .flex_none()
            .h(px(if self.layout.short { 54. } else { 66. }))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                self.bar_content()
                    .child(fixture_evidence::anchor("brand", brand))
                    .child(fixture_evidence::anchor("navigation", links))
                    .child(preferences),
            )
    }

    pub(super) fn engine_dock(&self, p: Palette, cx: &Context<Self>) -> Div {
        let engine = &self.snapshot.as_ref().expect("loaded workspace").engine;
        let active = engine.session_active();
        let desired = engine.desired_enabled;
        let tone = match engine.state {
            EngineState::Processing => p.cyan,
            EngineState::Degraded => p.amber,
            EngineState::Blocked => p.danger,
            EngineState::Off => p.muted,
        };
        let label = self.tr(&format!(
            "engineStates.{}",
            serde_json::to_value(engine.state)
                .unwrap()
                .as_str()
                .unwrap()
        ));
        let status = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(
                div()
                    .size(px(16.))
                    .rounded_full()
                    .bg(rgba((tone << 8) | 0x22))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().size(px(8.)).rounded_full().bg(rgb(tone))),
            )
            .child(
                div()
                    .font_weight(FontWeight(630.))
                    .child(fixture_evidence::text(label)),
            );
        let mut meters = div().flex_1().min_w_0().flex().items_center().gap(px(
            if self.layout.medium_content() {
                18.
            } else {
                36.
            },
        ));
        for (key, peak, color) in [
            (
                "common.inputShort",
                engine.metrics.input_peak_dbfs,
                p.accent,
            ),
            (
                "common.outputShort",
                engine.metrics.output_peak_dbfs,
                p.cyan,
            ),
        ] {
            let level = meter_fill_percent(peak, active) / 100.;
            let smooth = self.animate && active;
            let value = peak
                .filter(|_| active)
                .map(|v| format!("{v:.1} dB"))
                .unwrap_or_else(|| "—".into());
            meters = meters.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .font_family(MONO_FONT)
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr(key)))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                let level = motion::transition(key, level, smooth, window, cx);
                                let count = (f32::from(bounds.size.width) / 5.).floor().max(1.);
                                let step = bounds.size.width / count;
                                for i in 0..count as usize {
                                    let segment = Bounds::new(
                                        bounds.origin + point(step * i as f32, px(0.)),
                                        size((step - px(1.5)).max(px(1.)), bounds.size.height),
                                    );
                                    let tone = if (i as f32) < level * count {
                                        color
                                    } else {
                                        p.line
                                    };
                                    window
                                        .paint_quad(fill(segment, rgb(tone)).corner_radii(px(1.)));
                                }
                            },
                        )
                        .h(px(10.))
                        .flex_1(),
                    )
                    .child(
                        div()
                            .w(px(62.))
                            .text_right()
                            .text_color(rgb(p.secondary))
                            .child(value),
                    ),
            );
        }
        let (icon, label, ink, bg, border) = if desired {
            (
                "square",
                "common.stop",
                p.danger_button_text,
                p.danger_button_surface,
                p.danger_button_border,
            )
        } else {
            ("play", "common.start", p.accent_ink, p.accent, p.accent)
        };
        let disabled = self.action_disabled(&Action::Toggle);
        let mut power = self
            .control("power", Action::Toggle, p, cx)
            .w(px(if self.layout.medium_content() {
                94.
            } else {
                116.
            }))
            .h(px(36.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(bg))
            .text_color(rgb(ink))
            .font_weight(FontWeight(670.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(self.icon(icon, 15., ink))
            .child(fixture_evidence::text(self.tr(label)));
        if disabled && !desired && (self.draft.dirty || self.settings_reset_pending()) {
            let hint = self.tr("common.applyBeforeStart");
            power = power.tooltip(move |_, cx| {
                cx.new(|_| HelpTooltip {
                    text: hint.clone().into(),
                    p,
                })
                .into()
            });
        } else if !disabled {
            power = power.hover(move |style| {
                if desired {
                    style
                        .bg(rgb(p.danger_button_hover_surface))
                        .border_color(rgb(p.danger_button_hover_border))
                        .text_color(rgb(p.danger_button_hover_text))
                } else {
                    style.bg(rgb(p.accent_strong))
                }
            });
        }
        div()
            .flex_none()
            .h(px(if self.layout.short { 54. } else { 66. }))
            .border_t_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.chrome))
            .child(
                self.bar_content()
                    .gap(px(if self.layout.medium_content() {
                        22.
                    } else {
                        42.
                    }))
                    .child(status)
                    .child(fixture_evidence::anchor("live-meters", meters))
                    .child(power),
            )
    }
}

fn thumb(scroll: &ScrollHandle) -> Option<(Pixels, Pixels)> {
    let viewport = scroll.bounds();
    let overflow = scroll.max_offset().height;
    let track = viewport.size.height - px(12.);
    if overflow <= px(1.) || track <= px(30.) {
        return None;
    }
    let length = (track * (viewport.size.height / (viewport.size.height + overflow))).max(px(30.));
    let progress = (-scroll.offset().y / overflow).clamp(0., 1.);
    Some((
        viewport.top() + px(6.) + (track - length) * progress,
        length,
    ))
}
