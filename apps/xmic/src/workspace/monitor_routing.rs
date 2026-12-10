//! Monitor and Routing composition from the immutable 4053f5e JSX/CSS.
use super::route_presentation::{
    effective_virtual_mode, known_cable_offline, physical_capture_options,
};
use super::*;
use xmic_app_runtime::route_validation::{
    configuration_issue, custom_pair_confirmed, standard_vb_cable_pair,
};
use xmic_engine_protocol::{
    ConfigurationIssue, DelayCalibrationState, PrimaryReasonCode, VirtualDeviceIssueReason,
    VirtualDeviceMode, VirtualRouteConflictKind,
};
use xmic_platform_api::{DeviceRole, EndpointDescriptor};

const ACTIVE_ROUTE_ZH_FONT: &str = "Microsoft YaHei";

fn route_tile_value_style(label: &str, value: &str, language: Language) -> (Font, f32) {
    let english = language == Language::English;
    let mixed_capture = label == "routing.xmicPhysicalCapture"
        && value.chars().any(|ch| ch.is_ascii_alphabetic())
        && value
            .chars()
            .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch));
    let value_font = Font {
        weight: FontWeight(650.),
        fallbacks: mixed_capture.then(|| {
            FontFallbacks::from_fonts(vec![if english {
                "Noto Sans SC".to_owned()
            } else {
                ACTIVE_ROUTE_ZH_FONT.to_owned()
            }])
        }),
        ..font(UI_FONT)
    };
    let line_height = match (english, mixed_capture) {
        (true, true) => 19.,
        (true, false) => 18.,
        (false, _) => 17.,
    };
    (value_font, line_height)
}

impl Workspace {
    fn monitor_columns(&self) -> (f32, f32) {
        if self.layout.narrow_content() {
            return (self.layout.content_width, self.layout.content_width);
        }
        let available = self.layout.content_width - 14.;
        let (ratio, minimum) = if self.layout.medium_content() {
            (0.85 / 2.2, 205_f32)
        } else {
            (0.9 / 2.45, 245_f32)
        };
        let right = (available * ratio).max(minimum);
        (available - right, right)
    }
    fn panel_width(&self, title: &str) -> f32 {
        if title == "views.monitor.telemetryTitle" {
            self.monitor_columns().0
        } else if title == "views.monitor.snapshotTitle" {
            self.monitor_columns().1
        } else if title.starts_with("views.routing.")
            && title != "views.routing.active"
            && !self.layout.narrow_content()
        {
            (self.layout.content_width - 14.) / 2.
        } else {
            self.layout.content_width
        }
    }
    fn wrapped_lines(&self, text: &str, width: f32, size: f32, cx: &Context<Self>) -> usize {
        let fragments = [LineFragment::text(text)];
        1 + cx
            .text_system()
            .line_wrapper(font(UI_FONT), px(size))
            .wrap_line(&fragments, px(width.max(1.)))
            .count()
    }
    fn monitor_heights(&self, status: &EngineStatus, cx: &Context<Self>) -> (f32, f32) {
        let (left, right) = self.monitor_columns();
        let snapshot_heading = 38.
            + 16.
                * self.wrapped_lines(
                    &self.tr("views.monitor.snapshotSubtitle"),
                    right - 65.,
                    12.,
                    cx,
                ) as f32;
        let state =
            62. + 15. * self.wrapped_lines(&self.reason_label(status), right - 30., 11., cx) as f32;
        let snapshot = 2. + snapshot_heading.max(46.) + state.max(68.) + 217.;
        let mut used = 0.;
        let mut rows = 1;
        for label in [
            "views.monitor.vadLegend",
            "views.monitor.attenuationLegend",
            "views.monitor.gateWindow",
        ] {
            let width = self.text_width(&self.tr(label), 12., 400., false, cx) + 15.;
            let gap = if used == 0. { 0. } else { 14. };
            if used + gap + width > left - 30. && used > 0. {
                rows += 1;
                used = width;
            } else {
                used += gap + width;
            }
        }
        let legend = (13. + rows as f32 * 16. + (rows - 1) as f32 * 6.).max(30.);
        let state_label = self.tr(&format!(
            "engineStates.{}",
            serde_json::to_value(status.state)
                .unwrap()
                .as_str()
                .unwrap()
        ));
        let heading_width = left - 65. - self.text_width(&state_label, 11., 650., true, cx) - 39.;
        let telemetry_heading = (38.
            + 16.
                * self.wrapped_lines(
                    &self.tr("views.monitor.telemetrySubtitle"),
                    heading_width,
                    12.,
                    cx,
                ) as f32)
            .max(46.);
        let telemetry = 2.
            + telemetry_heading
            + ((left - 2.) / 2.).max(if self.layout.short { 96. } else { 124. })
            + legend
            + 54.;
        if self.layout.narrow_content() {
            (telemetry, snapshot)
        } else {
            (telemetry.max(snapshot), telemetry.max(snapshot))
        }
    }
    pub(super) fn text_width(
        &self,
        text: &str,
        size: f32,
        weight: f32,
        mono: bool,
        cx: &Context<Self>,
    ) -> f32 {
        let style = TextStyle {
            font_family: if mono { MONO_FONT } else { UI_FONT }.into(),
            font_size: px(size).into(),
            font_weight: FontWeight(weight),
            ..Default::default()
        };
        let font_id = cx.text_system().resolve_font(&style.font());
        text.chars()
            .map(|ch| {
                if ('\u{2e80}'..='\u{ffef}').contains(&ch) {
                    return size;
                }
                cx.text_system()
                    .advance(font_id, px(size), ch)
                    .map(|advance| f32::from(advance.width))
                    .unwrap_or(size)
            })
            .sum()
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep source text style and native shaping context explicit"
    )]
    fn clipped_line(
        &self,
        text: String,
        width: f32,
        size: f32,
        weight: f32,
        family: &'static str,
        color: u32,
        cx: &Context<Self>,
    ) -> Div {
        self.clipped_font_line(
            text,
            width,
            size,
            Font {
                weight: FontWeight(weight),
                ..font(family)
            },
            color,
            cx,
        )
    }

    fn clipped_font_line(
        &self,
        text: String,
        width: f32,
        size: f32,
        font: Font,
        color: u32,
        cx: &Context<Self>,
    ) -> Div {
        let mut runs = vec![TextRun {
            font: font.clone(),
            ..TextStyle::default().to_run(text.len())
        }];
        let text = cx
            .text_system()
            .line_wrapper(font.clone(), px(size))
            .truncate_line(text.into(), px(width.max(0.)), "…", &mut runs);
        div()
            .w(px(width.max(0.)))
            .flex_none()
            .overflow_hidden()
            .whitespace_nowrap()
            .font_family(font.family.clone())
            .font_weight(font.weight)
            .when(font.fallbacks.is_some(), |line| line.font(font))
            .text_size(px(size))
            .text_color(rgb(color))
            .child(fixture_evidence::text(text))
    }

    fn panel_heading(
        &self,
        icon: &str,
        title: &str,
        subtitle: &str,
        trailing: Option<AnyElement>,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let trailing_width = if trailing.is_some() {
            if title == "views.monitor.telemetryTitle" {
                let state = self
                    .snapshot
                    .as_ref()
                    .map(|s| {
                        self.tr(&format!(
                            "engineStates.{}",
                            serde_json::to_value(s.engine.state)
                                .unwrap()
                                .as_str()
                                .unwrap()
                        ))
                    })
                    .unwrap_or_default();
                self.text_width(&state, 11., 650., true, cx) + 30.
            } else {
                29.
            }
        } else {
            0.
        };
        let text_width = self.panel_width(title)
            - 2.
            - 28.
            - 26.
            - 9.
            - if trailing.is_some() {
                trailing_width + 9.
            } else {
                0.
            };
        let panel_title = self.tr(title);
        let title_font =
            if title.starts_with("views.monitor.") || title.starts_with("views.routing.") {
                heading_font(&panel_title)
            } else {
                UI_FONT
            };
        div()
            .flex_none()
            .min_h(px(46.))
            .px(px(14.))
            .py(px(9.))
            .flex()
            .items_center()
            .gap(px(9.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                div()
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.line_strong))
                    .bg(rgb(p.bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon(icon, 16., p.accent)),
            )
            .child(
                div()
                    .w(px(text_width))
                    .flex_none()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        self.clipped_line(
                            panel_title,
                            text_width,
                            14.,
                            670.,
                            title_font,
                            p.text,
                            cx,
                        )
                        .line_height(px(18.)),
                    )
                    .child(
                        div()
                            .when(
                                subtitle == "views.routing.activeSubtitle"
                                    && self.ui.language == Language::Chinese,
                                |subtitle| {
                                    subtitle
                                        .font_family(ACTIVE_ROUTE_ZH_FONT)
                                        .relative()
                                        .top(px(1.))
                                },
                            )
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(self.tr(subtitle))),
                    ),
            )
            .children(trailing)
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Panel heading, body, trailing action and native context mirror the source composition"
    )]
    fn page_panel(
        &self,
        icon: &str,
        title: &str,
        subtitle: &str,
        body: AnyElement,
        trailing: Option<AnyElement>,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let shadow = if title.starts_with("views.routing.") && !p.dark {
            // The GPUI blur kernel renders the legacy light shadow darker at the same alpha.
            BoxShadow {
                color: rgba(0x0f172a0b).into(),
                offset: point(px(0.), px(4.)),
                blur_radius: px(14.),
                spread_radius: px(0.),
            }
        } else {
            p.surface_shadow()
        };
        div()
            .w(px(self.panel_width(title)))
            .min_w_0()
            .flex_none()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.surface))
            .shadow(vec![shadow])
            .flex()
            .flex_col()
            .child(self.panel_heading(icon, title, subtitle, trailing, p, cx))
            .child(body)
            .when(self.fixture, |panel| {
                fixture_evidence::anchor(title.to_owned(), panel)
            })
    }
    fn endpoint_name(&self, status: &EngineStatus, id: Option<&str>, empty: &str) -> String {
        id.map(|id| {
            status
                .endpoints
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.friendly_name.clone())
                .unwrap_or_else(|| self.tr("status.endpointUnavailable"))
        })
        .unwrap_or_else(|| empty.to_owned())
    }
    fn applied_capture_label(&self, status: &EngineStatus) -> String {
        let id = status
            .active_route
            .as_ref()
            .and_then(|r| r.capture_endpoint_id.as_deref());
        let empty = self.tr(if status.active_route.is_some() {
            "routing.notInUse"
        } else {
            "engineOutputs.inactive"
        });
        let name = self.endpoint_name(status, id, &empty);
        if id.is_some() && status.settings.capture_endpoint_id.is_none() {
            self.tr("routing.resolvedDefaultCapture")
                .replace("{0}", &name)
        } else {
            name
        }
    }
    fn applied_dsp_label(&self, status: &EngineStatus) -> String {
        let dsp = &status.settings.dsp;
        self.tr(
            if !dsp.aec.enabled
                && !dsp.rnnoise.enabled
                && !dsp.agc2.enabled
                && !dsp.vad_gate.enabled
            {
                "routing.bypassDspSettings"
            } else {
                "routing.globalDspSettings"
            },
        )
    }
    fn reason_label(&self, status: &EngineStatus) -> String {
        status
            .primary_reason
            .as_ref()
            .map(|reason| {
                self.tr(&format!(
                    "primaryReasons.{}",
                    serde_json::to_value(reason.code).unwrap().as_str().unwrap()
                ))
            })
            .unwrap_or_else(|| self.tr("status.noReason"))
    }
    fn signal_readout(
        &self,
        label: &str,
        value: String,
        color: u32,
        first: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .min_w_0()
            .px(px(12.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(!first, |cell| cell.border_l_1().border_color(rgb(p.line)))
            .child(
                self.clipped_line(
                    self.tr(label),
                    (self.monitor_columns().0 - 2.) / 3. - 24. - if first { 0. } else { 1. },
                    12.,
                    400.,
                    UI_FONT,
                    p.muted,
                    cx,
                )
                .line_height(px(16.)),
            )
            .child(
                div()
                    .font_family(MONO_FONT)
                    .text_size(px(15.))
                    .line_height(px(19.))
                    .font_weight(FontWeight(670.))
                    .text_color(rgb(color))
                    .child(fixture_evidence::text(value)),
            )
    }
    fn chart(&self, active: bool, p: Palette) -> AnyElement {
        let values = if active {
            self.telemetry.clone()
        } else {
            VecDeque::new()
        };
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                fixture_evidence::chart(bounds, window);
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                for row in 1..4 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(
                                bounds.origin.x,
                                bounds.origin.y + px((height / 4. * row as f32).round()),
                            ),
                            size(bounds.size.width, px(1.)),
                        ),
                        rgb(p.line),
                    ));
                }
                for col in 1..8 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(
                                bounds.origin.x + px((width / 8. * col as f32).round()),
                                bounds.origin.y,
                            ),
                            size(px(1.), bounds.size.height),
                        ),
                        rgb(p.line),
                    ));
                }
                if values.is_empty() {
                    let mut x = 0.;
                    while x < width {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(
                                    bounds.origin.x + px(x),
                                    bounds.origin.y + px((height / 2.).floor()),
                                ),
                                size(px(5_f32.min(width - x)), px(1.)),
                            ),
                            rgb(p.line_strong),
                        ));
                        x += 12.;
                    }
                    return;
                }
                let step = width / 71.;
                for (i, (_, _, open)) in values.iter().enumerate() {
                    if *open {
                        let left = (i as f32 * step - step / 2.).max(0.);
                        let right = (i as f32 * step + step / 2.).min(width);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(bounds.origin.x + px(left), bounds.origin.y),
                                size(px(right - left), bounds.size.height),
                            ),
                            rgba(if p.dark { 0xfbbf2424 } else { 0xd9770621 }),
                        ));
                    }
                }
                for (color, series) in [(p.accent, 0), (p.cyan, 1)] {
                    let mut path = PathBuilder::stroke(px(1.75));
                    for (i, (vad, db, _)) in values.iter().enumerate() {
                        let n = if series == 0 { *vad } else { db.abs() / 36. };
                        let xy = point(
                            bounds.origin.x + px(i as f32 * step),
                            bounds.origin.y + px(height * (1. - n.clamp(0., 1.))),
                        );
                        if i == 0 {
                            path.move_to(xy);
                        } else {
                            path.line_to(xy);
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(color));
                    }
                }
                let x = telemetry_terminal_x(values.len(), width).unwrap();
                // Canvas drawLine leaves its stroke width for the terminal;
                // a single sample returns before changing the one-pixel width.
                let terminal_width = if values.len() >= 2 { 1.75 } else { 1. };
                let mut terminal = PathBuilder::stroke(px(terminal_width));
                terminal.move_to(point(bounds.origin.x + px(x), bounds.origin.y));
                terminal.line_to(point(bounds.origin.x + px(x), bounds.bottom()));
                if let Ok(terminal) = terminal.build() {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        window.paint_path(terminal, rgb(p.muted));
                    });
                }
            },
        )
        .w_full()
        .flex_1()
        .min_h(px(if self.layout.short { 96. } else { 124. }))
        .bg(rgb(p.bg))
        .into_any_element()
    }
    fn route_node(
        &self,
        icon: &str,
        label: &str,
        value: String,
        tone: u32,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let node_width = if self.layout.narrow_content() {
            self.layout.content_width - 30.
        } else {
            (self.layout.content_width - 106.) / 3.1
                * if label == "views.monitor.processor" {
                    0.85
                } else if label == "views.monitor.outputDestination" {
                    1.
                } else {
                    1.25
                }
        };
        let copy_width = node_width - 56.;
        let radius = px(7.);
        let accent_width = px(3.);
        div()
            .min_w_0()
            .min_h(px(40.))
            .px(px(10.))
            .py(px(6.))
            .border_1()
            .border_l(accent_width)
            .border_color(rgba(0x00000000))
            .rounded(radius)
            .bg(rgb(p.bg))
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                // The canvas measures the content box; the source accent is the rounded
                // three-pixel left border, including the one-pixel top and bottom borders.
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let border = Bounds::new(
                            bounds.origin - point(accent_width, px(1.)),
                            bounds.size + size(accent_width + px(1.), px(2.)),
                        );
                        fixture_evidence::paint(
                            "route-node-accent",
                            Bounds::new(border.origin, size(accent_width, border.size.height)),
                            window,
                        );
                        window.paint_quad(quad(
                            border,
                            radius,
                            rgba(0x00000000),
                            Edges {
                                left: accent_width,
                                ..Edges::all(px(1.))
                            },
                            rgb(p.line),
                            BorderStyle::Solid,
                        ));
                        let mut accent = quad(
                            border,
                            radius,
                            rgba(0x00000000),
                            px(0.),
                            rgb(tone),
                            BorderStyle::Solid,
                        );
                        accent.border_widths.left = accent_width;
                        window.paint_quad(accent);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .size(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon(icon, if icon == "audio-waveform" { 17. } else { 16. }, tone)),
            )
            .child(
                div()
                    .min_w_0()
                    .w(px(copy_width))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(self.tr(label))),
                    )
                    .child(
                        self.clipped_line(value, copy_width, 12., 640., UI_FONT, p.text, cx)
                            .line_height(px(16.)),
                    ),
            )
    }
    fn quick_control(
        &self,
        key: &str,
        name: &str,
        description: &str,
        icon: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let tile_width = if self.layout.narrow_content() {
            self.layout.content_width - 26.
        } else if self.layout.medium_content() {
            if matches!(key, "vadGate" | "limiter") {
                (self.layout.content_width - 36.) / 2.
            } else {
                (self.layout.content_width - 46.) / 3.
            }
        } else {
            (self.layout.content_width - 66.) / 5.
        };
        let copy_width = tile_width - 77.;
        let path = format!("/dsp/{key}/enabled");
        let locked = key == "limiter";
        let enabled = locked
            || self
                .settings_value()
                .pointer(&path)
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let disabled = !locked && self.action_disabled(&Action::Set(path.clone(), json!(!enabled)));
        let open = self
            .control(
                format!("open-module-{key}"),
                Action::OpenStage(key.into()),
                p,
                cx,
            )
            .min_w_0()
            .min_h(px(66.))
            .p(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .hover(|style| style.bg(rgb(p.raised)))
            .child(
                div()
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if enabled {
                        p.accent_border
                    } else {
                        p.line_strong
                    }))
                    .bg(rgb(p.surface))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon(icon, 15., if enabled { p.accent } else { p.muted })),
            )
            .child(
                div()
                    .w(px(copy_width))
                    .flex_none()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        self.clipped_line(
                            name.to_owned(),
                            copy_width,
                            13.,
                            670.,
                            UI_FONT,
                            p.text,
                            cx,
                        )
                        .line_height(px(17.)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(self.tr(description))),
                    ),
            )
            .child(self.icon("chevron-right", 13., p.muted));
        let mut action = div()
            .min_w_0()
            .px(px(11.))
            .py(px(7.))
            .border_t_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.surface))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .child(
                self.clipped_line(
                    self.tr(if locked {
                        "views.monitor.alwaysEnabled"
                    } else if enabled {
                        "views.monitor.moduleEnabled"
                    } else {
                        "views.monitor.moduleDisabled"
                    }),
                    tile_width - 30. - if locked { 30. } else { 34. },
                    11.,
                    650.,
                    MONO_FONT,
                    if enabled { p.accent } else { p.muted },
                    cx,
                )
                .line_height(px(15.)),
            );
        if locked {
            action = action.child(
                div()
                    .w(px(30.))
                    .h(px(20.))
                    .flex_none()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(p.accent_border))
                    .bg(rgb(p.bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon("lock-keyhole", 12., p.accent)),
            );
        } else {
            let dependency = if key == "rnnoise" && disabled && self.pending.is_none() {
                Some("views.monitor.rnnoiseRequiredByVad")
            } else if key == "vadGate" && disabled && self.pending.is_none() {
                Some("views.monitor.vadRequiresRnnoise")
            } else {
                None
            };
            let mut switch = self
                .control(
                    format!("quick-toggle-{key}"),
                    Action::Set(path, json!(!enabled)),
                    p,
                    cx,
                )
                .relative()
                .w(px(34.))
                .h(px(18.))
                .flex_none()
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(if enabled { p.accent } else { p.line_strong }))
                .bg(rgb(if enabled { p.switch_on } else { p.raised }))
                .child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .left(px(if enabled { 19. } else { 3. }))
                        .size(px(10.))
                        .rounded_full()
                        .bg(rgb(if enabled { 0xffffff } else { p.muted })),
                );
            if let Some(help) = dependency {
                let text = self.tr(help);
                switch = switch.tooltip(move |_, cx| {
                    cx.new(|_| HelpTooltip {
                        text: text.clone().into(),
                        p,
                    })
                    .into()
                });
            }
            action = action.child(switch);
        }
        div()
            .min_w_0()
            .rounded(px(9.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(if enabled { p.accent_border } else { p.line }))
            .bg(rgb(p.bg))
            .flex()
            .flex_col()
            .child(div().flex_1().flex().flex_col().child(open.flex_1()))
            .child(action)
    }
    pub(super) fn monitor(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let status = self
            .snapshot
            .as_ref()
            .map(|s| s.engine.clone())
            .unwrap_or_else(|| EngineStatus::bootstrap(vec![]));
        let m = &status.metrics;
        let active = status.session_active();
        let state = self.tr(&format!(
            "engineStates.{}",
            serde_json::to_value(status.state)
                .unwrap()
                .as_str()
                .unwrap()
        ));
        let live = div()
            .flex_none()
            .px(px(8.))
            .py(px(2.))
            .rounded_full()
            .border_1()
            .border_color(rgb(if active {
                p.accent_border
            } else {
                p.line_strong
            }))
            .bg(rgb(p.bg))
            .flex()
            .items_center()
            .gap(px(6.))
            .font_family(MONO_FONT)
            .text_size(px(11.))
            .line_height(px(15.))
            .font_weight(FontWeight(650.))
            .text_color(rgb(if active { p.accent } else { p.muted }))
            .child(div().size(px(6.)).rounded_full().bg(rgb(if active {
                p.accent
            } else {
                p.muted
            })))
            .child(fixture_evidence::text(state.clone()))
            .into_any_element();
        let legend = div()
            .flex_none()
            .min_h(px(30.))
            .px(px(14.))
            .py(px(6.))
            .border_t_1()
            .border_color(rgb(p.line))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(14.))
            .gap_y(px(6.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(rgb(p.muted))
            .children(
                [
                    ("views.monitor.vadLegend", rgb(p.accent), 2.),
                    ("views.monitor.attenuationLegend", rgb(p.cyan), 2.),
                    (
                        "views.monitor.gateWindow",
                        if p.dark {
                            rgb(0x80673c)
                        } else {
                            rgba(0xd9770666)
                        },
                        7.,
                    ),
                ]
                .into_iter()
                .map(|(label, color, height)| {
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(div().w(px(10.)).h(px(height)).bg(color))
                        .child(fixture_evidence::text(self.tr(label)))
                }),
            );
        let peak = |v: Option<f32>| {
            v.map(|v| format!("{v:.1} dBFS"))
                .unwrap_or_else(|| "--".into())
        };
        let telemetry = self
            .page_panel(
                "radio",
                "views.monitor.telemetryTitle",
                "views.monitor.telemetrySubtitle",
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.chart(active, p))
                    .child(legend)
                    .child(
                        div()
                            .flex_none()
                            .grid()
                            .grid_cols(3)
                            .border_t_1()
                            .border_color(rgb(p.line))
                            .child(self.signal_readout(
                                "views.monitor.inputPeak",
                                peak(m.input_peak_dbfs),
                                p.accent,
                                true,
                                p,
                                cx,
                            ))
                            .child(self.signal_readout(
                                "views.monitor.outputPeak",
                                peak(m.output_peak_dbfs),
                                p.cyan,
                                false,
                                p,
                                cx,
                            ))
                            .child(self.signal_readout(
                                "views.monitor.vadProbability",
                                if active {
                                    m.vad_probability
                                        .map(|v| format!("{:.0}%", v * 100.))
                                        .unwrap_or_else(|| "--".into())
                                } else {
                                    "--".into()
                                },
                                p.accent,
                                false,
                                p,
                                cx,
                            )),
                    )
                    .into_any_element(),
                Some(live),
                p,
                cx,
            )
            .overflow_hidden();
        let live_metric = |text: String| if active { text } else { "--".into() };
        let boolean = |value: Option<bool>, on: &str, off: &str| {
            value
                .map(|v| self.tr(if v { on } else { off }))
                .unwrap_or_else(|| "--".into())
        };
        let snapshot_rows = [
            (
                "views.monitor.pipelineLatency",
                live_metric(format!("{:.0} ms", m.pipeline_latency_ms)),
            ),
            (
                "views.monitor.calibration",
                live_metric(self.tr(match m.host_delay_calibration_state {
                    DelayCalibrationState::Calibrated => "dsp.diagnostics.calibrated",
                    DelayCalibrationState::WarmingUp => "dsp.diagnostics.warming",
                    _ => "dsp.diagnostics.waiting",
                })),
            ),
            (
                "views.monitor.gateState",
                live_metric(boolean(
                    m.vad_gate_open,
                    "dsp.diagnostics.open",
                    "dsp.diagnostics.closed",
                )),
            ),
            (
                "views.monitor.echoGuard",
                live_metric(boolean(
                    m.echo_guard_active,
                    "dsp.diagnostics.active",
                    "dsp.diagnostics.idle",
                )),
            ),
            (
                "status.output",
                self.tr(&format!(
                    "engineOutputs.{}",
                    serde_json::to_value(status.output)
                        .unwrap()
                        .as_str()
                        .unwrap()
                )),
            ),
            ("status.reason", self.reason_label(&status)),
            (
                "status.cpuLoad",
                self.tr(&format!(
                    "processingLoads.{}",
                    serde_json::to_value(m.processing_load_mode)
                        .unwrap()
                        .as_str()
                        .unwrap()
                )),
            ),
        ];
        let snapshot = self.page_panel(
            "circle-gauge",
            "views.monitor.snapshotTitle",
            "views.monitor.snapshotSubtitle",
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_none()
                        .min_h(px(68.))
                        .px(px(14.))
                        .py(px(10.))
                        .border_b_1()
                        .border_color(rgb(p.line))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(14.))
                                .text_color(rgb(p.muted))
                                .child(fixture_evidence::text(
                                    self.tr("status.title").to_uppercase(),
                                )),
                        )
                        .child(
                            div()
                                .w_full()
                                .whitespace_nowrap()
                                .font_family(heading_font(&state))
                                .text_size(px(18.))
                                .line_height(px(23.))
                                .font_weight(FontWeight(720.))
                                .text_color(rgb(match status.state {
                                    EngineState::Processing => p.accent,
                                    EngineState::Degraded => p.amber,
                                    EngineState::Blocked => p.danger,
                                    _ => p.secondary,
                                }))
                                .child(state),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .text_color(rgb(p.muted))
                                .child(self.reason_label(&status)),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .px(px(14.))
                        .pt(px(6.))
                        .pb(px(8.))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .children(snapshot_rows.into_iter().enumerate().map(
                            |(i, (label, value))| {
                                div()
                                    .min_w_0()
                                    .min_h(px(29.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.))
                                    .when(i < 6, |row| row.border_b_1().border_color(rgb(p.line)))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_size(px(12.))
                                            .line_height(px(17.))
                                            .text_color(rgb(p.muted))
                                            .child(fixture_evidence::text(self.tr(label))),
                                    )
                                    .child(
                                        self.clipped_line(
                                            value,
                                            self.monitor_columns().1
                                                - 30.
                                                - 10.
                                                - self.text_width(
                                                    &self.tr(label),
                                                    12.,
                                                    400.,
                                                    false,
                                                    cx,
                                                ),
                                            12.,
                                            650.,
                                            MONO_FONT,
                                            p.text,
                                            cx,
                                        )
                                        .line_height(px(17.))
                                        .text_right(),
                                    )
                            },
                        )),
                )
                .into_any_element(),
            None,
            p,
            cx,
        );
        let available = self.layout.content_width - 14.;
        let (ratio, min) = if self.layout.medium_content() {
            (0.85 / 2.2, 205_f32)
        } else {
            (0.9 / 2.45, 245_f32)
        };
        let right = (available * ratio).max(min);
        let (telemetry_height, snapshot_height) = self.monitor_heights(&status, cx);
        let top = div()
            .flex()
            .gap(px(14.))
            .when(self.layout.narrow_content(), |top| top.flex_col())
            .child(
                div()
                    .when(!self.layout.narrow_content(), |col| {
                        col.w(px(available - right))
                    })
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .h(px(telemetry_height))
                    .child(telemetry.flex_1()),
            )
            .child(
                div()
                    .when(!self.layout.narrow_content(), |col| col.w(px(right)))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .h(px(snapshot_height))
                    .child(snapshot.flex_1()),
            );
        let route = status.active_route.as_ref();
        let route_empty = self.tr(if route.is_some() {
            "routing.notInUse"
        } else {
            "engineOutputs.inactive"
        });
        let sources = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.route_node(
                "speaker",
                "views.monitor.renderSource",
                self.endpoint_name(
                    &status,
                    route.and_then(|r| r.render_endpoint_id.as_deref()),
                    &route_empty,
                ),
                p.amber,
                p,
                cx,
            ))
            .child(self.route_node(
                "mic-2",
                "views.monitor.captureSource",
                self.applied_capture_label(&status),
                p.accent,
                p,
                cx,
            ));
        let connector = |merge: bool| {
            div()
                .flex_none()
                .w(px(if self.layout.narrow_content() {
                    self.layout.content_width - 30.
                } else {
                    22.
                }))
                .h(px(if self.layout.narrow_content() {
                    18.
                } else {
                    30.
                }))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    self.icon(
                        if merge { "git-merge" } else { "arrow-right" },
                        17.,
                        if merge { p.accent } else { p.muted },
                    )
                    .when(self.layout.narrow_content(), |icon| {
                        icon.with_transformation(Transformation::rotate(radians(
                            std::f32::consts::FRAC_PI_2,
                        )))
                    }),
                )
        };
        let route_width = (self.layout.content_width - 30. - 44. - 32.) / 3.1;
        let route_map = div()
            .min_w_0()
            .px(px(14.))
            .py(px(12.))
            .flex()
            .items_center()
            .gap(px(if self.layout.narrow_content() { 6. } else { 8. }))
            .when(self.layout.narrow_content(), |map| {
                let mut map = map.flex_col();
                map.style().align_items = Some(AlignItems::Stretch);
                map
            })
            .child(
                div()
                    .min_w_0()
                    .when(!self.layout.narrow_content(), |col| {
                        col.w(px(route_width * 1.25))
                    })
                    .child(sources),
            )
            .child(connector(true))
            .child(
                div()
                    .min_w_0()
                    .when(!self.layout.narrow_content(), |col| {
                        col.w(px(route_width * 0.85))
                    })
                    .child(self.route_node(
                        "audio-waveform",
                        "views.monitor.processor",
                        self.applied_dsp_label(&status),
                        p.accent,
                        p,
                        cx,
                    )),
            )
            .child(connector(false))
            .child(
                div()
                    .min_w_0()
                    .when(!self.layout.narrow_content(), |col| col.w(px(route_width)))
                    .child(self.route_node(
                        "cable",
                        "views.monitor.outputDestination",
                        self.endpoint_name(
                            &status,
                            route.map(|r| r.output_endpoint_id.as_str()),
                            &self.tr("engineOutputs.inactive"),
                        ),
                        p.cyan,
                        p,
                        cx,
                    )),
            );
        let cols = if self.layout.narrow_content() {
            2
        } else if self.layout.medium_content() {
            3
        } else {
            6
        };
        let anomalies = m.render_underruns
            + m.render_overflows
            + m.capture_overflows
            + m.device_discontinuities
            + m.output_underruns
            + m.output_queue_overflows
            + m.dsp_failures;
        let health = div().grid().grid_cols(cols).children(
            [
                ("status.processedBlocks", grouped(m.processed_blocks)),
                ("status.deviceRestarts", grouped(m.device_restarts)),
                (
                    "status.outputQueue",
                    format!("{:.1} ms", m.output_queue_depth_ms),
                ),
                ("status.audioAnomalies", grouped(anomalies)),
                (
                    "status.dspP99",
                    format!("{:.0} µs", m.processing_time_p99_us),
                ),
                (
                    "status.deviceDiscontinuities",
                    grouped(m.device_discontinuities),
                ),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (label, value))| {
                div()
                    .min_w_0()
                    .px(px(12.))
                    .py(px(9.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .when(i % cols as usize != 0, |cell| {
                        cell.border_l_1().border_color(rgb(p.line))
                    })
                    .when(i >= cols as usize, |cell| {
                        cell.border_t_1().border_color(rgb(p.line))
                    })
                    .child(
                        self.clipped_line(
                            self.tr(label),
                            (self.layout.content_width - 2.) / cols as f32
                                - 24.
                                - if i % cols as usize == 0 { 0. } else { 1. },
                            12.,
                            400.,
                            UI_FONT,
                            p.muted,
                            cx,
                        )
                        .line_height(px(16.)),
                    )
                    .child(
                        self.clipped_line(
                            value,
                            (self.layout.content_width - 2.) / cols as f32
                                - 24.
                                - if i % cols as usize == 0 { 0. } else { 1. },
                            14.,
                            670.,
                            MONO_FONT,
                            p.text,
                            cx,
                        )
                        .line_height(px(18.)),
                    )
            }),
        );
        let modules = [
            ("aec", "AEC3", "views.monitor.aecQuickDescription", "waves"),
            (
                "rnnoise",
                "RNNoise",
                "views.monitor.rnnoiseQuickDescription",
                "audio-lines",
            ),
            (
                "agc2",
                "AGC2",
                "views.monitor.agc2QuickDescription",
                "gauge",
            ),
            (
                "vadGate",
                "VAD Gate",
                "views.monitor.vadQuickDescription",
                "mic-2",
            ),
            (
                "limiter",
                "Limiter",
                "views.monitor.limiterQuickDescription",
                "shield-check",
            ),
        ];
        let tile = |(key, name, description, icon)| {
            self.quick_control(key, name, description, icon, p, cx)
        };
        // Separate implicit rows keep GPUI's intrinsic grid measurement at the source's natural height.
        let quick = if self.layout.narrow_content() {
            div()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(modules.into_iter().map(tile))
        } else if self.layout.medium_content() {
            div()
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex_none()
                        .grid()
                        .grid_cols(3)
                        .gap(px(10.))
                        .children(modules[..3].iter().copied().map(tile)),
                )
                .child(
                    div()
                        .flex_none()
                        .grid()
                        .grid_cols(2)
                        .gap(px(10.))
                        .children(modules[3..].iter().copied().map(tile)),
                )
        } else {
            div()
                .p(px(12.))
                .grid()
                .grid_cols(5)
                .gap(px(10.))
                .children(modules.into_iter().map(tile))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(top)
            .child(
                self.page_panel(
                    "network",
                    "views.monitor.activeRoute",
                    "views.monitor.activeRouteSubtitle",
                    route_map.into_any_element(),
                    None,
                    p,
                    cx,
                )
                .overflow_hidden(),
            )
            .child(
                self.page_panel(
                    "activity",
                    "views.monitor.healthTitle",
                    "views.monitor.healthSubtitle",
                    health.into_any_element(),
                    None,
                    p,
                    cx,
                )
                .overflow_hidden(),
            )
            .child(
                self.page_panel(
                    "sliders-horizontal",
                    "views.monitor.chainTitle",
                    "views.monitor.chainSubtitle",
                    quick.into_any_element(),
                    None,
                    p,
                    cx,
                )
                .overflow_hidden(),
            )
            .into_any_element()
    }
    pub(super) fn configuration_issue(&self) -> Option<ConfigurationIssue> {
        let snapshot = self.snapshot.as_ref()?;
        configuration_issue(self.draft.settings.as_ref()?, &snapshot.engine.endpoints).or_else(
            || {
                (!self.draft.dirty)
                    .then(|| snapshot.engine.configuration_issue().cloned())
                    .flatten()
            },
        )
    }
    fn configuration_message(&self, issue: &ConfigurationIssue) -> String {
        let status = &self.snapshot.as_ref().unwrap().engine;
        match issue {
            ConfigurationIssue::PhysicalCaptureRequired {
                virtual_capture_endpoint_id,
            } => self.tr("routing.physicalCaptureRequiredHelp").replace(
                "{0}",
                &self.endpoint_name(status, virtual_capture_endpoint_id.as_deref(), "-"),
            ),
            ConfigurationIssue::VirtualDeviceRequired { reason } => self.tr(match reason {
                VirtualDeviceIssueReason::VbCableUnavailable => "routing.vbCableMissingHelp",
                VirtualDeviceIssueReason::CustomPairIncomplete => "routing.customPairIncomplete",
                VirtualDeviceIssueReason::CustomPairUnconfirmed => "routing.customPairUnconfirmed",
            }),
            ConfigurationIssue::VirtualRouteConflict { kind, endpoint_id } => self
                .tr(match kind {
                    VirtualRouteConflictKind::DefaultRender => "routing.defaultRenderConflict",
                    VirtualRouteConflictKind::FixedRender => "routing.renderConflict",
                })
                .replace("{0}", &self.endpoint_name(status, Some(endpoint_id), "-")),
        }
    }
    pub(super) fn configuration_target(&self, issue: &ConfigurationIssue) -> String {
        match issue {
            ConfigurationIssue::PhysicalCaptureRequired { .. } => "select-/captureEndpointId",
            ConfigurationIssue::VirtualDeviceRequired { .. }
                if self.draft.settings.as_ref().is_some_and(|s| {
                    effective_virtual_mode(s, &self.snapshot.as_ref().unwrap().engine.endpoints)
                        == VirtualDeviceMode::Custom
                }) =>
            {
                "select-/outputEndpointId"
            }
            ConfigurationIssue::VirtualDeviceRequired { .. } => "virtual-mode-vbCable",
            ConfigurationIssue::VirtualRouteConflict {
                kind: VirtualRouteConflictKind::FixedRender,
                ..
            } => "select-/renderEndpointId",
            _ => "toggle-/followDefaultRender",
        }
        .into()
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Source label/help and checked state accompany the existing native action"
    )]
    fn routing_switch(
        &self,
        id: String,
        label: &str,
        help: &str,
        checked: bool,
        action: Action,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = self.tr(label);
        let width = self.panel_width("views.routing.configuration") - 32.;
        let label_width = self
            .text_width(&label, 13., 400., false, cx)
            .min(width - 63.);
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                self.control(id, action, p, cx)
                    .w(px(label_width + 39.))
                    .flex_none()
                    .min_h(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(rgb(p.secondary))
                    .child(
                        div()
                            .w(px(31.))
                            .h(px(17.))
                            .flex_none()
                            .rounded(px(9.))
                            .border_1()
                            .border_color(rgb(if checked { p.accent } else { p.line_strong }))
                            .bg(rgb(if checked { p.switch_on } else { p.raised }))
                            .relative()
                            .child(
                                div()
                                    .absolute()
                                    .top(px(2.))
                                    .left(px(if checked { 16. } else { 2. }))
                                    .size(px(11.))
                                    .rounded_full()
                                    .bg(rgb(if checked { 0xffffff } else { p.muted })),
                            ),
                    )
                    .child(
                        div()
                            .w(px(label_width + 2.))
                            .flex_none()
                            .when(
                                self.text_width(&label, 13., 400., false, cx) <= width - 63.,
                                |label| label.whitespace_nowrap(),
                            )
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .child(fixture_evidence::text(label)),
                    ),
            )
            .child(self.help_tip(help, self.tr(help), p, cx))
            .into_any_element()
    }
    fn control_label(
        &self,
        id: &str,
        label: &str,
        help: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(rgb(p.muted))
            .child(fixture_evidence::text(self.tr(label)))
            .child(self.help_tip(id, self.tr(help), p, cx))
    }
    fn route_tile(
        &self,
        icon: &str,
        label: &str,
        value: String,
        p: Palette,
        cx: &Context<Self>,
        width: f32,
    ) -> Div {
        let (value_font, line_height) = route_tile_value_style(label, &value, self.ui.language);
        let lower_mixed_capture =
            self.ui.language == Language::Chinese && value_font.fallbacks.is_some();
        div()
            .min_w_0()
            .min_h(px(52.))
            .px(px(11.))
            .py(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.bg))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(4.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child(
                        div()
                            .w(px(18.))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .child(self.icon(icon, 14., p.muted)),
                    )
                    .child(
                        self.clipped_line(
                            self.tr(label),
                            width - 49.,
                            12.,
                            400.,
                            UI_FONT,
                            p.muted,
                            cx,
                        )
                        .line_height(px(16.)),
                    ),
            )
            .child(
                self.clipped_font_line(value, width - 24., 13., value_font, p.accent, cx)
                    .line_height(px(line_height))
                    .when(lower_mixed_capture, |line| line.relative().top(px(1.)))
                    // The mixed English line uses 19px within the existing 18px flow slot.
                    .when(line_height == 19., |line| line.mb(px(-1.))),
            )
    }
    fn endpoint_options(
        &self,
        candidates: Vec<&EndpointDescriptor>,
        current: Option<&String>,
        placeholder: &str,
        unavailable: &str,
    ) -> Vec<(Value, String)> {
        let mut options = vec![(Value::Null, self.tr(placeholder))];
        if let Some(current) = current
            && !candidates.iter().any(|e| &e.id == current)
        {
            options.push((json!(current), self.tr(unavailable)));
        }
        options.extend(
            candidates
                .into_iter()
                .map(|e| (json!(e.id), e.friendly_name.clone())),
        );
        options
    }
    fn microphone_gain(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let spec = self
            .numbers
            .iter()
            .find(|s| s.path == "/dsp/limiter/gainDb")
            .unwrap();
        let gain = self
            .draft
            .settings
            .as_ref()
            .map(|s| s.dsp.limiter.gain_db)
            .unwrap_or(0.);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.numeric_at_width(
                spec,
                Some(self.panel_width("views.routing.configuration") - 32.),
                p,
                cx,
            ))
            .child(div().grid().grid_cols(4).gap(px(6.)).children(
                [0., 10., 20., 30.].into_iter().map(|value| {
                    let active = gain == value;
                    self.control(
                        format!("routing-gain-{value}"),
                        Action::Set("/dsp/limiter/gainDb".into(), json!(value)),
                        p,
                        cx,
                    )
                    .min_w_0()
                    .min_h(px(28.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if active { p.accent } else { p.line }))
                    .bg(rgb(if active { p.accent } else { p.raised }))
                    .text_color(rgb(if active { p.accent_ink } else { p.secondary }))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .font_weight(FontWeight(600.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if value == 0. {
                        "0 dB".to_owned()
                    } else {
                        format!("+{value} dB")
                    })
                }),
            ))
            .into_any_element()
    }
    fn virtual_notice(
        &self,
        title: &str,
        help: &str,
        advisory: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (surface, border, text, muted) = p.notice_colors(if advisory {
            NoticeTone::Info
        } else {
            NoticeTone::Warning
        });
        let mut body = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(17.))
                    .font_weight(FontWeight(700.))
                    .child(fixture_evidence::text(self.tr(title))),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(muted))
                    .child(fixture_evidence::text(self.tr(help))),
            );
        if !advisory {
            body = body.child(
                div()
                    .pl(px(18.))
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(muted))
                    .children(
                        [
                            "routing.vbCableInstallStepDownload",
                            "routing.vbCableInstallStepAdmin",
                            "routing.vbCableInstallStepRefresh",
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, key)| {
                            div().child(fixture_evidence::text(format!(
                                "{}. {}",
                                i + 1,
                                self.tr(key)
                            )))
                        }),
                    ),
            );
        }
        let mut actions = div().mt(px(3.)).flex().flex_wrap().gap(px(6.));
        if !advisory {
            actions = actions.child(self.button(
                "cable",
                self.tr("routing.openVbCableDownload"),
                Action::Link("https://vb-audio.com/Cable/"),
                p,
                cx,
            ));
        }
        actions = actions.child(self.button(
            "copy-devices",
            self.tr("routing.copyDeviceDiagnostics"),
            Action::CopyDevices,
            p,
            cx,
        ));
        body = body.child(actions);
        div()
            .min_w_0()
            .p(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(surface))
            .text_color(rgb(text))
            .flex()
            .items_start()
            .gap(px(8.))
            .child(div().w(px(20.)).flex_none().pt(px(1.)).child(self.icon(
                "triangle-alert",
                17.,
                if advisory { p.cyan } else { p.amber },
            )))
            .child(body)
            .into_any_element()
    }
    pub(super) fn routing(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let Some(snapshot) = &self.snapshot else {
            return div().into_any_element();
        };
        let status = &snapshot.engine;
        let settings = self.draft.settings.as_ref().unwrap_or(&status.settings);
        let endpoints = &status.endpoints;
        let renders = || {
            endpoints
                .iter()
                .filter(|e| e.flow == DataFlow::Render)
                .collect::<Vec<_>>()
        };
        let captures = || {
            endpoints
                .iter()
                .filter(|e| e.flow == DataFlow::Capture)
                .collect::<Vec<_>>()
        };
        let cable = standard_vb_cable_pair(endpoints);
        let mode = effective_virtual_mode(settings, endpoints);
        let trusted = custom_pair_confirmed(settings, endpoints);
        let offline = trusted
            && (!endpoints
                .iter()
                .any(|e| Some(&e.id) == settings.output_endpoint_id.as_ref())
                || !endpoints
                    .iter()
                    .any(|e| Some(&e.id) == settings.virtual_capture_endpoint_id.as_ref()));
        let known_offline = known_cable_offline(settings, endpoints);
        let issue = self.configuration_issue();
        let route = status.active_route.as_ref();
        let empty = self.tr(if route.is_some() {
            "routing.notInUse"
        } else {
            "engineOutputs.inactive"
        });
        let mut lines = div()
            .px(px(14.))
            .py(px(12.))
            .grid()
            .grid_cols(if self.layout.narrow_content() { 1 } else { 6 })
            .gap(px(8.));
        for (i, (icon, label, value)) in [
            (
                "speaker",
                "routing.render",
                self.endpoint_name(
                    status,
                    route.and_then(|r| r.render_endpoint_id.as_deref()),
                    &empty,
                ),
            ),
            (
                "mic-2",
                "routing.windowsDefaultCapture",
                endpoints
                    .iter()
                    .find(|e| {
                        e.flow == DataFlow::Capture
                            && e.default_roles.contains(&DeviceRole::Multimedia)
                    })
                    .map(|e| e.friendly_name.clone())
                    .unwrap_or_else(|| "-".into()),
            ),
            (
                "mic-2",
                "routing.xmicPhysicalCapture",
                self.applied_capture_label(status),
            ),
            (
                "cable",
                "routing.output",
                self.endpoint_name(
                    status,
                    route.map(|r| r.output_endpoint_id.as_str()),
                    &self.tr("engineOutputs.inactive"),
                ),
            ),
            (
                "sliders-horizontal",
                "routing.dspSettings",
                self.applied_dsp_label(status),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            lines = lines.child(
                self.route_tile(
                    icon,
                    label,
                    value,
                    p,
                    cx,
                    if self.layout.narrow_content() {
                        self.layout.content_width - 30.
                    } else if i < 3 {
                        (self.layout.content_width - 46.) / 3.
                    } else {
                        (self.layout.content_width - 38.) / 2.
                    },
                )
                .when(!self.layout.narrow_content(), |tile| {
                    tile.col_span(if i < 3 { 2 } else { 3 })
                }),
            );
        }
        let mut physical =
            div()
                .p(px(15.))
                .flex()
                .flex_col()
                .gap(px(13.))
                .child(self.routing_switch(
                    "toggle-/followDefaultRender".into(),
                    "routing.followDefaultRender",
                    "routing.followDefaultRenderHelp",
                    settings.follow_default_render,
                    Action::Set(
                        "/followDefaultRender".into(),
                        json!(!settings.follow_default_render),
                    ),
                    p,
                    cx,
                ));
        if !settings.follow_default_render {
            physical = physical.child(self.select(
                "/renderEndpointId",
                self.tr("routing.renderReference"),
                self.endpoint_options(
                    renders(),
                    settings.render_endpoint_id.as_ref(),
                    "routing.selectRender",
                    "routing.savedRenderUnavailable",
                ),
                p,
                cx,
            ));
        }
        physical = physical.child(self.select(
            "/captureEndpointId",
            self.tr("routing.captureInput"),
            self.endpoint_options(
                physical_capture_options(settings, endpoints),
                settings.capture_endpoint_id.as_ref(),
                "routing.followDefaultCapture",
                "routing.savedCaptureUnavailable",
            ),
            p,
            cx,
        ));
        if let Some(issue @ ConfigurationIssue::PhysicalCaptureRequired { .. }) = &issue {
            physical = physical.child(self.configuration_blocker(
                "physical-capture-required",
                self.tr("routing.physicalCaptureRequired"),
                self.configuration_message(issue),
                self.configuration_target(issue),
                p,
                cx,
            ));
        }
        let mut channels = vec![(Value::Null, "Auto".into())];
        if let Some(channel) = settings.capture_channel
            && channel >= 16
        {
            channels.push((
                json!(channel),
                self.tr("routing.savedChannel")
                    .replace("{0}", &(channel + 1).to_string()),
            ));
        }
        channels.extend((0..16).map(|i| (json!(i), format!("Channel {}", i + 1))));
        physical = physical
            .child(self.select(
                "/captureChannel",
                self.tr("routing.captureChannel"),
                channels,
                p,
                cx,
            ))
            .child(self.microphone_gain(p, cx));
        let refresh = self
            .control("refresh-devices", Action::Refresh, p, cx)
            .size(px(29.))
            .flex_none()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(p.line_strong))
            .bg(rgb(p.raised))
            .flex()
            .items_center()
            .justify_center()
            .child(self.icon("refresh-cw", 15., p.muted));
        let physical = self.page_panel(
            "route",
            "views.routing.configuration",
            "views.routing.configurationSubtitle",
            physical.into_any_element(),
            Some(refresh.into_any_element()),
            p,
            cx,
        );
        let virtual_modes = div().w_full().flex().children(
            [
                ("vbCable", "routing.vbCableMode", VirtualDeviceMode::VbCable),
                (
                    "custom",
                    "routing.customVirtualMode",
                    VirtualDeviceMode::Custom,
                ),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (key, label, value))| {
                let active = mode == value;
                let label_text = self.tr(label);
                let available_width =
                    (self.panel_width("views.routing.virtualBridge") - 32.) / 2. - 22.;
                let caption_width = if i == 0
                    && self.ui.language == Language::Chinese
                    && self.text_width(&label_text, 13., 650., false, cx) > available_width
                {
                    let chars: Vec<_> = label_text.chars().collect();
                    let first_line = chars
                        .iter()
                        .take(chars.len().saturating_sub(2))
                        .copied()
                        .collect::<String>();
                    (self.text_width(&first_line, 13., 650., false, cx) + 1.).min(available_width)
                } else {
                    available_width
                };
                self.control(
                    format!("virtual-mode-{key}"),
                    Action::Set("/virtualDeviceMode".into(), json!(key)),
                    p,
                    cx,
                )
                .flex_1()
                .min_w_0()
                .min_h(px(34.))
                .px(px(10.))
                .border_1()
                .border_color(rgb(if active { p.accent } else { p.line_strong }))
                .bg(rgb(if active { p.accent } else { p.raised }))
                .text_color(rgb(if active { p.accent_ink } else { p.muted }))
                .font_weight(FontWeight(650.))
                .text_size(px(13.))
                .line_height(px(17.))
                .when(i == 0, |button| button.rounded_l(px(7.)))
                .when(i == 1, |button| button.ml(px(-1.)).rounded_r(px(7.)))
                .flex()
                .items_center()
                .justify_center()
                .text_center()
                .child(
                    div()
                        .w(px(caption_width))
                        .flex_none()
                        .child(fixture_evidence::text(label_text)),
                )
            }),
        );
        let mut virtual_body = div()
            .p(px(15.))
            .flex()
            .flex_col()
            .gap(px(11.))
            .child(self.control_label(
                "virtual-mode",
                "routing.virtualDeviceMode",
                "routing.virtualDeviceModeHelp",
                p,
                cx,
            ))
            .child(virtual_modes);
        if offline || cable.is_none() {
            let (title, help) = if known_offline {
                ("routing.vbCableWaiting", "routing.vbCableWaitingHelp")
            } else if offline {
                (
                    "routing.customDeviceWaiting",
                    "routing.customDeviceWaitingHelp",
                )
            } else if trusted {
                (
                    "routing.customDeviceActive",
                    "routing.customDeviceActiveHelp",
                )
            } else {
                ("routing.vbCableMissing", "routing.vbCableMissingHelp")
            };
            virtual_body = virtual_body.child(self.virtual_notice(
                title,
                help,
                trusted || known_offline,
                p,
                cx,
            ));
        }
        if mode == VirtualDeviceMode::VbCable {
            let waiting = cable.is_none();
            let (surface, border, text, muted) = p.notice_colors(if waiting {
                NoticeTone::Warning
            } else {
                NoticeTone::Success
            });
            let render = cable
                .map(|pair| pair.render.friendly_name.clone())
                .or_else(|| settings.output_endpoint_id.clone())
                .unwrap_or_else(|| self.tr("routing.savedOutputUnavailable"));
            let capture = cable
                .map(|pair| pair.capture.friendly_name.clone())
                .or_else(|| settings.virtual_capture_endpoint_id.clone())
                .unwrap_or_else(|| self.tr("routing.savedVirtualCaptureUnavailable"));
            virtual_body = virtual_body.child(
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(border))
                    .bg(rgb(surface))
                    .text_color(rgb(text))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(div().w(px(20.)).flex_none().child(self.icon(
                        if waiting {
                            "triangle-alert"
                        } else {
                            "circle-check"
                        },
                        17.,
                        if waiting { p.amber } else { p.cyan },
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(17.))
                                    .font_weight(FontWeight(700.))
                                    .child(fixture_evidence::text(self.tr(if waiting {
                                        "routing.vbCableWaiting"
                                    } else {
                                        "routing.vbCableDetected"
                                    }))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .text_color(rgb(muted))
                                    .child(
                                        div()
                                            .w(px(self
                                                .text_width(&render, 12., 400., false, cx)
                                                .min(
                                                    self.panel_width("views.routing.virtualBridge")
                                                        - 87.,
                                                )))
                                            .flex_none()
                                            .child(render),
                                    )
                                    .child(self.icon("arrow-right", 13., muted))
                                    .child(
                                        div()
                                            .w(px(self
                                                .text_width(&capture, 12., 400., false, cx)
                                                .min(
                                                    self.panel_width("views.routing.virtualBridge")
                                                        - 87.,
                                                )))
                                            .flex_none()
                                            .child(capture),
                                    ),
                            ),
                    ),
            );
        } else {
            let outputs = renders()
                .into_iter()
                .filter(|e| !cable.is_some_and(|pair| pair.render.id == e.id))
                .collect();
            let inputs = captures()
                .into_iter()
                .filter(|e| {
                    Some(&e.id) != settings.capture_endpoint_id.as_ref()
                        && !cable.is_some_and(|pair| pair.capture.id == e.id)
                })
                .collect();
            let custom = settings.virtual_device_mode == Some(VirtualDeviceMode::Custom);
            virtual_body = virtual_body
                .child(self.select(
                    "/outputEndpointId",
                    self.tr("routing.customVirtualRender"),
                    self.endpoint_options(
                        outputs,
                        if custom {
                            settings.output_endpoint_id.as_ref()
                        } else {
                            None
                        },
                        "routing.selectCustomVirtualRender",
                        "routing.savedOutputUnavailable",
                    ),
                    p,
                    cx,
                ))
                .child(self.select(
                    "/virtualCaptureEndpointId",
                    self.tr("routing.customVirtualCapture"),
                    self.endpoint_options(
                        inputs,
                        if custom {
                            settings.virtual_capture_endpoint_id.as_ref()
                        } else {
                            None
                        },
                        "routing.selectCustomVirtualCapture",
                        "routing.savedVirtualCaptureUnavailable",
                    ),
                    p,
                    cx,
                ));
            let (surface, border, _, _) = p.notice_colors(NoticeTone::Success);
            let confirm = self
                .control("trust-custom-pair", Action::Trust(!trusted), p, cx)
                .p(px(10.))
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(if trusted { border } else { p.line_strong }))
                .bg(rgb(if trusted { surface } else { p.raised }))
                .flex()
                .items_start()
                .gap(px(8.))
                .child(
                    div()
                        .mt(px(1.))
                        .size(px(14.))
                        .flex_none()
                        .rounded(px(2.))
                        .border_1()
                        .border_color(rgb(if trusted { p.accent } else { p.line_strong }))
                        .bg(rgb(if trusted { p.accent } else { p.bg }))
                        .when(trusted, |check| {
                            check.child(self.icon("check", 12., p.accent_ink))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight(700.))
                                .child(fixture_evidence::text(
                                    self.tr("routing.confirmCustomPair"),
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .text_color(rgb(p.muted))
                                .child(fixture_evidence::text(
                                    self.tr("routing.confirmCustomPairHelp"),
                                )),
                        ),
                );
            virtual_body = virtual_body.child(confirm);
            if let Some(ConfigurationIssue::VirtualDeviceRequired { reason }) = &issue {
                let (_, border, text, _) = p.notice_colors(NoticeTone::Danger);
                virtual_body = virtual_body.child(
                    div()
                        .px(px(9.))
                        .py(px(8.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(border))
                        .bg(rgb(p.notice_colors(NoticeTone::Danger).0))
                        .text_color(rgb(text))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(self.icon("triangle-alert", 15., text))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .child(fixture_evidence::text(self.tr(
                                    if *reason == VirtualDeviceIssueReason::CustomPairUnconfirmed {
                                        "routing.customPairUnconfirmed"
                                    } else {
                                        "routing.customPairIncomplete"
                                    },
                                ))),
                        ),
                );
            }
            if !settings.trusted_virtual_audio_pairs.is_empty() {
                let mut manager = div()
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .flex()
                    .flex_col()
                    .child(
                        self.control("manage-trusted", Action::ExpandTrusted, p, cx)
                            .pt(px(9.))
                            .pb(px(4.))
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .font_weight(FontWeight(620.))
                            .text_color(rgb(p.secondary))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(self.icon(
                                if self.trusted_expanded {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                12.,
                                p.muted,
                            ))
                            .child(fixture_evidence::text(format!(
                                "{} · {}",
                                self.tr("routing.manageTrustedDevices"),
                                settings.trusted_virtual_audio_pairs.len()
                            ))),
                    );
                if self.trusted_expanded {
                    manager =
                        manager.child(div().pt(px(4.)).flex().flex_col().children(
                            settings.trusted_virtual_audio_pairs.iter().enumerate().map(
                                |(i, pair)| {
                                    div()
                                        .min_w_0()
                                        .min_h(px(44.))
                                        .border_b_1()
                                        .border_color(rgb(p.line))
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .truncate()
                                                        .text_size(px(12.))
                                                        .line_height(px(17.))
                                                        .font_weight(FontWeight(700.))
                                                        .child(fixture_evidence::text(
                                                            pair.render_name.clone(),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .truncate()
                                                        .text_size(px(11.))
                                                        .line_height(px(15.))
                                                        .text_color(rgb(p.muted))
                                                        .child(fixture_evidence::text(
                                                            pair.capture_name.clone(),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            self.control(
                                                format!("revoke-pair-{i}"),
                                                Action::RevokePair(
                                                    pair.render_endpoint_id.clone(),
                                                    pair.capture_endpoint_id.clone(),
                                                ),
                                                p,
                                                cx,
                                            )
                                            .size(px(29.))
                                            .flex_none()
                                            .rounded(px(7.))
                                            .border_1()
                                            .border_color(rgb(p.line_strong))
                                            .bg(rgb(p.raised))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(self.icon("trash-2", 14., p.muted)),
                                        )
                                },
                            ),
                        ));
                }
                virtual_body = virtual_body.child(manager);
            }
        }
        let virtual_panel = self.page_panel(
            "cable",
            "views.routing.virtualBridge",
            "views.routing.virtualBridgeSubtitle",
            fixture_evidence::anchor("virtual-controls", virtual_body).into_any_element(),
            None,
            p,
            cx,
        );
        let safety = self.page_panel(
            "shield-check",
            "views.routing.safety",
            "views.routing.safetySubtitle",
            div()
                .pb(px(14.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(14.))
                        .pt(px(12.))
                        .pb(px(7.))
                        .child(self.control_label(
                            "degraded-output",
                            "routing.degradedOutput",
                            "routing.degradedOutputHelp",
                            p,
                            cx,
                        )),
                )
                .child(
                    div().mx(px(14.)).child(
                        self.segments(
                            "degraded-output",
                            [
                                ("raw", "routing.rawMicrophone"),
                                ("silence", "routing.silence"),
                            ]
                            .into_iter()
                            .map(|(value, label)| {
                                (
                                    self.tr(label),
                                    Action::Set("/degradedOutput".into(), json!(value)),
                                    self.settings_value()["degradedOutput"] == value,
                                )
                            })
                            .collect(),
                            p,
                            cx,
                        ),
                    ),
                )
                .into_any_element(),
            None,
            p,
            cx,
        );
        let lifecycle = &snapshot.lifecycle;
        let reset = self.settings_reset_pending();
        let lifecycle_body = div()
            .px(px(14.))
            .pt(px(12.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(11.))
            .children(
                [
                    (
                        1,
                        StartupOption::StartInTray,
                        "routing.startInTray",
                        "routing.startInTrayHelp",
                        lifecycle.start_in_tray,
                    ),
                    (
                        0,
                        StartupOption::LaunchAtLogin,
                        "routing.launchAtLogin",
                        "routing.launchAtLoginHelp",
                        lifecycle.launch_at_login,
                    ),
                    (
                        2,
                        StartupOption::StartEngineOnLaunch,
                        "routing.startOnLaunch",
                        if reset {
                            "routing.startOnLaunchResetHelp"
                        } else if issue.is_some() {
                            "routing.startOnLaunchBlockedHelp"
                        } else {
                            "routing.startOnLaunchHelp"
                        },
                        lifecycle.start_engine_on_launch,
                    ),
                ]
                .into_iter()
                .map(|(id, option, label, help, value)| {
                    self.routing_switch(
                        format!("life-{id}"),
                        label,
                        help,
                        value,
                        Action::Startup(option, !value),
                        p,
                        cx,
                    )
                }),
            );
        let lifecycle = self.page_panel(
            "power",
            "views.routing.lifecycle",
            "views.routing.lifecycleSubtitle",
            lifecycle_body.into_any_element(),
            None,
            p,
            cx,
        );
        let grid = if self.layout.narrow_content() {
            div()
                .w(px(self.layout.content_width))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(physical)
                .child(virtual_panel)
                .child(safety)
                .child(lifecycle)
        } else {
            div()
                .w(px(self.layout.content_width))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    div()
                        .flex_none()
                        .w(px(self.layout.content_width))
                        .grid()
                        .grid_cols(2)
                        .gap(px(14.))
                        .child(physical)
                        .child(virtual_panel),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(self.layout.content_width))
                        .grid()
                        .grid_cols(2)
                        .gap(px(14.))
                        .child(safety)
                        .child(lifecycle),
                )
        };
        div()
            .w(px(self.layout.content_width))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.page_panel(
                "network",
                "views.routing.active",
                "views.routing.activeSubtitle",
                lines.into_any_element(),
                None,
                p,
                cx,
            ))
            .child(grid)
            .into_any_element()
    }
    pub(super) fn fixture_scenario(&mut self) {
        let scenario = std::env::var("XMIC_UI_FIXTURE_SCENARIO").unwrap_or_default();
        self.fixture_scroll = std::env::var("XMIC_UI_FIXTURE_SCROLL")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.);
        let snapshot = self.snapshot.as_mut().expect("fixture snapshot");
        match scenario.as_str() {
            "aec-expanded" => self.diagnostics_expanded = true,
            "processing-help" => self.help = Some("help-aec-preset".into()),
            "dirty" => {
                self.draft.settings.as_mut().unwrap().dsp.aec.enabled = false;
                self.draft.dirty = true;
            }
            "error" => self.error = Some("Synthetic operation failure".into()),
            "override" => self.override_warning = true,
            "degraded" => {
                snapshot.engine.state = EngineState::Degraded;
                snapshot.engine.output = xmic_engine_protocol::EngineOutput::Silence;
                snapshot.engine.primary_reason = Some(xmic_engine_protocol::PrimaryReason::new(
                    PrimaryReasonCode::CpuOverload,
                ));
            }
            "blocked" | "reset" => {
                snapshot.engine.transition_to_inactive(
                    EngineState::Blocked,
                    Some(xmic_engine_protocol::PrimaryReason::new(
                        if scenario == "reset" {
                            PrimaryReasonCode::SettingsReset
                        } else {
                            PrimaryReasonCode::DspFailure
                        },
                    )),
                );
                snapshot.engine.desired_enabled = false;
            }
            "configuration" => {
                self.draft.settings.as_mut().unwrap().capture_endpoint_id =
                    Some("fixture-virtual".into());
                self.draft.dirty = true;
            }
            "virtual-default-capture" => {
                let virtual_capture = snapshot
                    .engine
                    .endpoints
                    .iter_mut()
                    .find(|endpoint| endpoint.id == "fixture-virtual")
                    .expect("fixture virtual capture endpoint");
                virtual_capture.default_roles.push(DeviceRole::Multimedia);
            }
            "offline" => {
                let settings = &mut snapshot.engine.settings;
                settings.virtual_device_mode = Some(VirtualDeviceMode::VbCable);
                settings.known_vb_cable_pair = Some(xmic_engine_protocol::KnownVbCablePair {
                    render_endpoint_id: "fixture-out".to_owned().into(),
                    capture_endpoint_id: "fixture-virtual".to_owned().into(),
                });
                snapshot
                    .engine
                    .endpoints
                    .retain(|e| e.id != "fixture-out" && e.id != "fixture-virtual");
                snapshot.engine.transition_to_inactive(
                    EngineState::Degraded,
                    Some(xmic_engine_protocol::PrimaryReason::waiting(
                        PrimaryReasonCode::WaitingForVirtualOutput,
                        Some("fixture-out".into()),
                    )),
                );
                self.draft.replace(snapshot.engine.settings.clone());
            }
            "custom" | "trusted" | "trusted-offline" => {
                let render = EndpointDescriptor {
                    platform: "windows".into(),
                    id: "fixture-custom-out".into(),
                    group_id: Some("fixture-custom".into()),
                    friendly_name: "Virtual Audio Write".into(),
                    flow: DataFlow::Render,
                    default_roles: vec![],
                };
                let mut capture = render.clone();
                capture.id = "fixture-custom-in".into();
                capture.friendly_name = "Virtual Audio Read".into();
                capture.flow = DataFlow::Capture;
                let settings = self.draft.settings.as_mut().unwrap();
                settings.virtual_device_mode = Some(VirtualDeviceMode::Custom);
                settings.output_endpoint_id = Some(render.id.clone());
                settings.virtual_capture_endpoint_id = Some(capture.id.clone());
                if scenario != "custom" {
                    settings
                        .trusted_virtual_audio_pairs
                        .push(TrustedVirtualAudioPair {
                            render_endpoint_id: render.id.clone(),
                            capture_endpoint_id: capture.id.clone(),
                            render_name: render.friendly_name.clone(),
                            capture_name: capture.friendly_name.clone(),
                        });
                    self.trusted_expanded = true;
                }
                if scenario != "trusted-offline" {
                    snapshot.engine.endpoints.extend([render, capture]);
                }
                self.draft.dirty = true;
            }
            "lifecycle" => snapshot.lifecycle.session_available = false,
            "dropdown" => self.popup = Some("/captureEndpointId".into()),
            "help" => self.help = Some("help-routing.followDefaultRenderHelp".into()),
            _ => {}
        }
    }
    pub(super) fn settings_reset_pending(&self) -> bool {
        self.snapshot
            .as_ref()
            .and_then(|s| s.engine.primary_reason.as_ref())
            .is_some_and(|r| r.code == PrimaryReasonCode::SettingsReset)
    }
    fn configuration_blocker(
        &self,
        id: &str,
        title: String,
        message: String,
        target: String,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (surface, border, text, muted) = p.notice_colors(NoticeTone::Danger);
        self.control(id.to_owned(), Action::FocusRoute(target), p, cx)
            .w_full()
            .px(px(10.))
            .py(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(surface))
            .text_color(rgb(text))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.icon("triangle-alert", 15., text))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .font_weight(FontWeight(700.))
                            .child(fixture_evidence::text(title)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(rgb(muted))
                            .child(fixture_evidence::text(message)),
                    ),
            )
            .child(self.icon("chevron-right", 15., text))
            .into_any_element()
    }
    pub(super) fn banners(&self, p: Palette, cx: &Context<Self>) -> Div {
        let mut stack = div().flex_none().flex().flex_col();
        if self.error.is_some() {
            stack = stack.child(self.banner(
                None,
                self.tr("app.operationFailed"),
                None,
                NoticeTone::Danger,
                p,
                cx,
            ));
        }
        if self.override_warning {
            stack = stack.child(self.banner(
                Some(self.tr("app.dspOverrideNotAppliedTitle")),
                self.tr("app.dspOverrideNotApplied"),
                Some(Action::DismissOverride),
                NoticeTone::Warning,
                p,
                cx,
            ));
        }
        if let Some(issue) = self.configuration_issue() {
            stack = stack.child(self.banner(
                Some(self.tr("routing.configurationRequired")),
                self.configuration_message(&issue),
                Some(Action::FocusRoute(self.configuration_target(&issue))),
                NoticeTone::Danger,
                p,
                cx,
            ));
        }
        if let Some(snapshot) = &self.snapshot {
            let status = &snapshot.engine;
            if status.state == EngineState::Blocked {
                stack = stack.child(self.reason_banner(
                    Some(self.tr("status.blockedTitle")),
                    status,
                    NoticeTone::Danger,
                    p,
                    cx,
                ));
            } else if status.state == EngineState::Degraded && status.primary_reason.is_some() {
                stack = stack.child(self.reason_banner(None, status, NoticeTone::Warning, p, cx));
            }
            if snapshot.lifecycle.last_error.is_some() || !snapshot.lifecycle.session_available {
                stack = stack.child(self.banner(
                    None,
                    self.tr(if snapshot.lifecycle.last_error.is_some() {
                        "app.lifecycleOperationFailed"
                    } else {
                        "app.sessionUnavailable"
                    }),
                    None,
                    NoticeTone::Warning,
                    p,
                    cx,
                ));
            }
            if snapshot
                .service_error
                .as_ref()
                .is_some_and(|error| self.error.as_ref() != Some(error))
            {
                stack = stack.child(self.banner(
                    None,
                    self.tr("app.operationFailed"),
                    None,
                    NoticeTone::Danger,
                    p,
                    cx,
                ));
            }
        }
        stack
    }
    fn reason_banner(
        &self,
        title: Option<String>,
        status: &EngineStatus,
        tone: NoticeTone,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut message = self.reason_label(status);
        if let Some(reason) = &status.primary_reason {
            if let Some(id) = &reason.endpoint_id {
                message.push_str(&format!("\n{}", self.endpoint_name(status, Some(id), "-")));
            }
            if let Some(ms) = reason.retry_after_ms {
                message.push_str(&format!(
                    "\n{}",
                    self.tr("status.retryingIn")
                        .replace("{0}", &format!("{:.1}", (ms as f32 / 1000.).max(0.1)))
                ));
            }
        }
        self.banner(title, message, None, tone, p, cx)
    }
    fn banner(
        &self,
        title: Option<String>,
        message: String,
        action: Option<Action>,
        tone: NoticeTone,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (surface, border, text, _) = p.notice_colors(tone);
        let navigation = matches!(action, Some(Action::FocusRoute(_)));
        let mut content = div()
            .min_h(px(38.))
            .px(px(20.))
            .py(px(8.))
            .border_b_1()
            .border_color(rgb(border))
            .bg(rgb(surface))
            .text_color(rgb(text))
            .flex()
            .items_center()
            .gap(px(9.))
            .child(self.icon("triangle-alert", 16., text))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(if navigation { 1. } else { 2. }))
                    .children(title.map(|title| {
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .font_weight(FontWeight(700.))
                            .child(fixture_evidence::text(title))
                    }))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .child(fixture_evidence::text(message)),
                    ),
            );
        if let Some(action) = action {
            if navigation {
                content = content.child(self.icon("chevron-right", 15., text));
                return self
                    .control("configuration-banner", action, p, cx)
                    .child(content)
                    .into_any_element();
            }
            content = content.child(
                self.control("dismiss-override", action, p, cx)
                    .size(px(29.))
                    .flex_none()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(border))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon("x", 14., text)),
            );
        }
        content.into_any_element()
    }
    pub(super) fn apply_dock(&self, p: Palette, cx: &Context<Self>) -> Div {
        let reset = self.settings_reset_pending();
        div()
            .min_h(px(52.))
            .flex_none()
            .px(px(18.))
            .py(px(7.))
            .border_t_1()
            .border_color(rgb(p.accent_border))
            .bg(rgb(p.raised))
            .text_color(rgb(p.secondary))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .child(
                div()
                    .size(px(7.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(p.amber)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .child(fixture_evidence::text(self.tr(if reset {
                        "common.settingsResetPending"
                    } else {
                        "common.pendingSettings"
                    }))),
            )
            .children(self.draft.dirty.then(|| {
                self.button(
                    "discard",
                    self.tr("common.discardSettings"),
                    Action::Discard,
                    p,
                    cx,
                )
            }))
            .child(self.button(
                "apply",
                self.tr("common.applySettings"),
                Action::Apply,
                p,
                cx,
            ))
    }
}
fn grouped(value: u64) -> String {
    let text = value.to_string();
    text.chars()
        .enumerate()
        .flat_map(|(i, ch)| {
            if i > 0 && (text.len() - i).is_multiple_of(3) {
                vec![',', ch]
            } else {
                vec![ch]
            }
        })
        .collect()
}

// Canvas centers its one-pixel terminal stroke at lastX + 0.5; a full
// history places that stroke beyond the plot instead of moving it inward.
fn telemetry_terminal_x(sample_count: usize, width: f32) -> Option<f32> {
    sample_count
        .checked_sub(1)
        .map(|last| last as f32 / 71. * width + 0.5)
}

#[cfg(test)]
mod tests {
    use super::{Language, UI_FONT, route_tile_value_style, telemetry_terminal_x};
    use gpui::{FontWeight, font};

    #[test]
    fn telemetry_terminal_x_preserves_full_history_plot_boundary() {
        for width in [1., 317., 352.5] {
            let center = telemetry_terminal_x(72, width).unwrap();
            assert_eq!(center, width + 0.5);
            assert_eq!(center - 0.5, width);
        }
    }

    #[test]
    fn telemetry_terminal_x_preserves_partial_history_sample_spacing() {
        assert_eq!(telemetry_terminal_x(0, 317.), None);
        assert_eq!(telemetry_terminal_x(1, 317.), Some(0.5));
        for count in [2, 18, 36, 71] {
            let center = telemetry_terminal_x(count, 317.).unwrap();
            let last_sample = (count - 1) as f32 / 71. * 317.;
            assert_eq!(center - 0.5, last_sample);
            assert!(center + 0.5 < 317.);
        }
    }

    #[test]
    fn route_tile_value_style_limits_mixed_fallback_to_active_physical_capture() {
        let label = "routing.xmicPhysicalCapture";
        let value = "USB Mic · 物理麦克风";
        for (language, cjk, height) in [
            (Language::Chinese, "Microsoft YaHei", 17.),
            (Language::English, "Noto Sans SC", 19.),
        ] {
            let (mixed_font, mixed_height) = route_tile_value_style(label, value, language);
            assert_eq!(mixed_font.family.as_ref(), UI_FONT);
            assert_eq!(mixed_font.weight, FontWeight(650.));
            assert_eq!(mixed_font.fallbacks.unwrap().fallback_list(), [cjk]);
            assert_eq!(mixed_height, height);
        }
        let mut unchanged = font(UI_FONT);
        unchanged.weight = FontWeight(650.);
        assert_eq!(
            route_tile_value_style(label, "USB Mic", Language::English),
            (unchanged.clone(), 18.)
        );
        assert_eq!(
            route_tile_value_style("routing.render", value, Language::English),
            (unchanged, 18.)
        );
    }
}
