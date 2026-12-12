//! Live signal monitoring, module shortcuts and device routing.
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
const ROUTING_GAP: f32 = 14.;

// Rows and controls share the page's animated origin and scroll offset. Measure
// relative to the first row so neither affects the final scroll position.
fn route_scroll_offset(
    rows: &[Bounds<Pixels>],
    control: Bounds<Pixels>,
    viewport_height: Pixels,
    padding: Pixels,
) -> Option<Pixels> {
    let origin = rows.first()?.top();
    let row = rows.iter().find(|row| row.contains(&control.center()))?;
    let top = row.top() - origin;
    let available = viewport_height - padding * 2.;
    if control.bottom() - row.top() <= available {
        return Some(top);
    }
    // On short windows keep the field and its label together, without
    // pulling the next card into view just to center a low control.
    let centered = control.center().y - origin - available / 2.;
    Some(centered.min(row.bottom() - origin - available).max(top))
}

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
    fn panel_width(&self, title: &str) -> f32 {
        if title.starts_with("views.routing.")
            && title != "views.routing.active"
            && !self.layout.narrow_content()
        {
            (self.layout.content_width - ROUTING_GAP) / 2.
        } else {
            self.layout.content_width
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
        let trailing_width = if trailing.is_some() { 29. } else { 0. };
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
            .min_h(px(58.))
            .px(px(14.))
            .py(px(14.))
            .flex()
            .items_center()
            .gap(px(9.))
            .child(
                div()
                    .size(px(26.))
                    .flex_none()
                    .rounded(px(8.))
                    .bg(rgba(p.nav_active_bg))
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
                            15.,
                            670.,
                            title_font,
                            p.text,
                            cx,
                        )
                        .line_height(px(20.)),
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
        div()
            .w(px(self.panel_width(title)))
            .min_w_0()
            .flex_none()
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.surface))
            .shadow(vec![p.surface_shadow()])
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
    fn route_gap(&self) -> f32 {
        if self.layout.medium_content() {
            9.
        } else {
            15.
        }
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
        let compact = self.layout.medium_content();
        // Four equal columns share the space left by the frame, plus sign and arrows.
        let column =
            (self.layout.content_width - 34. - 14. - 2. * 16. - 6. * self.route_gap()) / 4.;
        let width = if compact { column } else { column - 32. - 9. };
        let copy = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .truncate()
                    .text_size(px(11.5))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr(label))),
            )
            .child(self.clipped_line(value.clone(), width, 12.5, 600., UI_FONT, p.text, cx));
        div().flex_1().min_w_0().child(
            div()
                .id(SharedString::from(label.to_owned()))
                .flex()
                .items_center()
                .gap(px(9.))
                .when(!compact, |node| {
                    node.child(
                        div()
                            .flex_none()
                            .size(px(32.))
                            .rounded(px(10.))
                            .bg(rgba((tone << 8) | 0x19))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.icon(icon, 17., tone)),
                    )
                })
                .child(copy)
                .tooltip(move |_, cx| {
                    cx.new(|_| HelpTooltip {
                        text: value.clone().into(),
                        p,
                    })
                    .into()
                }),
        )
    }
    fn quick_control(&self, key: &str, name: &str, p: Palette, cx: &Context<Self>) -> Div {
        let path = format!("/dsp/{key}/enabled");
        let locked = key == "limiter";
        let enabled = locked
            || self
                .settings_value()
                .pointer(&path)
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let action = Action::Set(path, json!(!enabled));
        let copy = processing_stage_copy_key(key);
        let description = self.tr(&format!("views.monitor.{copy}QuickDescription"));
        let open = self
            .control(
                format!("open-module-{key}"),
                Action::OpenStage(key.into()),
                p,
                cx,
            )
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(9.))
            .p(px(if self.layout.medium_content() {
                11.
            } else {
                14.
            }))
            .rounded(px(15.))
            .hover(|style| style.bg(rgb(p.raised)))
            .child(self.module_icon(key, p))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight(670.))
                                    .child(fixture_evidence::text(name.to_owned())),
                            )
                            .child(self.icon("chevron-right", 14., p.muted)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(
                                self.tr(&format!("dsp.{copy}Subtitle")),
                            )),
                    ),
            )
            .tooltip(move |_, cx| {
                cx.new(|_| HelpTooltip {
                    text: description.clone().into(),
                    p,
                })
                .into()
            });
        let mut card = div()
            .relative()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(p.surface))
            .shadow(vec![p.surface_shadow()])
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(p.line))
            .hover(|style| style.border_color(rgb(p.accent_border)))
            .child(open);
        let slot = div()
            .absolute()
            .block_mouse_except_scroll()
            .top(px(if self.layout.medium_content() {
                15.
            } else {
                18.
            }))
            .right(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .w(px(39.))
            .h(px(26.));
        if locked {
            let hint = self.tr("views.monitor.alwaysEnabled");
            card = card.child(
                slot.id("limiter-lock")
                    .child(self.icon("lock-keyhole", 15., p.muted))
                    .tooltip(move |_, cx| {
                        cx.new(|_| HelpTooltip {
                            text: hint.clone().into(),
                            p,
                        })
                        .into()
                    }),
            );
        } else {
            let hint = if self.action_disabled(&action)
                && self.pending.is_none()
                && key == "rnnoise"
            {
                self.tr("views.monitor.rnnoiseRequiredByVad")
            } else if self.action_disabled(&action) && self.pending.is_none() && key == "vadGate" {
                self.tr("views.monitor.vadRequiresRnnoise")
            } else {
                self.tr(if enabled {
                    "views.monitor.moduleEnabled"
                } else {
                    "views.monitor.moduleDisabled"
                })
            };
            card = card.child(
                slot.child(
                    self.control(format!("quick-toggle-{key}"), action, p, cx)
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.switch_track(enabled, p))
                        .tooltip(move |_, cx| {
                            cx.new(|_| HelpTooltip {
                                text: hint.clone().into(),
                                p,
                            })
                            .into()
                        }),
                ),
            );
        }
        card
    }

    pub(super) fn monitor(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let status = &self.snapshot.as_ref().expect("loaded workspace").engine;
        let m = &status.metrics;
        let active = status.session_active();
        let live = |value: String| if active { value } else { "—".into() };
        let boolean = |value: Option<bool>, yes: &str, no: &str| {
            live(
                value
                    .map(|v| self.tr(if v { yes } else { no }))
                    .unwrap_or_else(|| "—".into()),
            )
        };
        let output = self.tr(&format!(
            "engineOutputs.{}",
            serde_json::to_value(status.output)
                .unwrap()
                .as_str()
                .unwrap()
        ));
        let load = self.tr(&format!(
            "processingLoads.{}",
            serde_json::to_value(m.processing_load_mode)
                .unwrap()
                .as_str()
                .unwrap()
        ));
        let calibration = live(self.tr(match m.host_delay_calibration_state {
            DelayCalibrationState::Calibrated => "dsp.diagnostics.calibrated",
            DelayCalibrationState::WarmingUp => "dsp.diagnostics.warming",
            _ => "dsp.diagnostics.waiting",
        }));
        let mut rows = vec![
            ("status.output", output),
            ("views.monitor.calibration", calibration),
            (
                "views.monitor.gateState",
                boolean(
                    m.vad_gate_open,
                    "dsp.diagnostics.open",
                    "dsp.diagnostics.closed",
                ),
            ),
            (
                "views.monitor.echoGuard",
                boolean(
                    m.echo_guard_active,
                    "dsp.diagnostics.active",
                    "dsp.diagnostics.idle",
                ),
            ),
            ("status.cpuLoad", live(load)),
        ];
        if status.primary_reason.is_some() {
            rows.push(("status.reason", self.reason_label(status)));
        }
        let compact = self.layout.medium_content();
        let snapshot = div()
            .w(px(if compact { 245. } else { 316. }))
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(if compact { 15. } else { 20. }))
            .rounded(px(19.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.surface))
            .shadow(vec![p.surface_shadow()])
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(self.icon("circle-gauge", 18., p.accent))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight(680.))
                            .child(fixture_evidence::text(
                                self.tr("views.monitor.snapshotTitle"),
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .py(px(9.))
                    .child(div().text_color(rgb(p.muted)).child(fixture_evidence::text(
                        self.tr("views.monitor.pipelineLatency"),
                    )))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_color(rgb(p.accent))
                                    .text_size(px(27.))
                                    .line_height(px(34.))
                                    .font_weight(FontWeight(670.))
                                    .child(live(format!("{:.0}", m.pipeline_latency_ms))),
                            )
                            .when(active, |line| {
                                line.child(div().text_color(rgb(p.muted)).child("ms"))
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .border_t_1()
                    .border_color(rgb(p.line))
                    .pt(px(6.))
                    .flex()
                    .flex_col()
                    .justify_around()
                    .children(rows.into_iter().map(|(label, value)| {
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .text_size(px(if compact { 12. } else { 13. }))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(p.muted))
                                    .child(fixture_evidence::text(self.tr(label))),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight(610.))
                                    .child(fixture_evidence::text(value)),
                            )
                    })),
            );
        let top = div()
            .flex_none()
            .flex()
            .gap(px(16.))
            .h(px(if self.layout.short { 268. } else { 304. }))
            .child(self.scope(status))
            .child(fixture_evidence::anchor(
                "views.monitor.snapshotTitle",
                snapshot,
            ));
        let route = status.active_route.as_ref();
        let route_empty = self.tr(if route.is_some() {
            "routing.notInUse"
        } else {
            "engineOutputs.inactive"
        });
        let render = self.endpoint_name(
            status,
            route.and_then(|r| r.render_endpoint_id.as_deref()),
            &route_empty,
        );
        let output = self.endpoint_name(
            status,
            route.map(|r| r.output_endpoint_id.as_str()),
            &self.tr("engineOutputs.inactive"),
        );
        let route_map = div()
            .min_w_0()
            .px(px(16.))
            .py(px(13.))
            .flex()
            .items_center()
            .gap(px(self.route_gap()))
            .child(self.route_node(
                "mic-2",
                "views.monitor.captureSource",
                self.applied_capture_label(status),
                p.accent,
                p,
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .w(px(14.))
                    .text_center()
                    .text_size(px(17.))
                    .text_color(rgb(p.muted))
                    .child("+"),
            )
            .child(self.route_node(
                "speaker",
                "views.monitor.renderSource",
                render,
                p.amber,
                p,
                cx,
            ))
            .child(self.icon("arrow-right", 16., p.muted))
            .child(self.route_node(
                "audio-waveform",
                "views.monitor.processor",
                self.applied_dsp_label(status),
                p.accent,
                p,
                cx,
            ))
            .child(self.icon("arrow-right", 16., p.muted))
            .child(self.route_node(
                "cable",
                "views.monitor.outputDestination",
                output,
                p.cyan,
                p,
                cx,
            ));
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
        let section_title = |key: &str| {
            div()
                .text_size(px(16.))
                .line_height(px(23.))
                .font_weight(FontWeight(670.))
                .child(fixture_evidence::text(self.tr(key)))
        };
        let quick = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_title("views.monitor.chainTitle"))
                    .child(
                        self.control("edit-chain", Action::Nav(2), p, cx)
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_color(rgb(p.accent))
                            .font_weight(FontWeight(600.))
                            .text_size(px(12.))
                            .child(fixture_evidence::text(self.tr("navigation.processing")))
                            .child(self.icon("arrow-right", 14., p.accent)),
                    ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(5)
                    .gap(px(if compact { 9. } else { 14. }))
                    .children(
                        MODULES
                            .into_iter()
                            .map(|(key, name)| self.quick_control(key, name, p, cx)),
                    ),
            );
        let route_panel = div()
            .w_full()
            .rounded(px(16.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.line))
            .child(route_map);
        div()
            .flex()
            .flex_col()
            .gap(px(if self.layout.short { 16. } else { 20. }))
            .child(top)
            .child(fixture_evidence::anchor("views.monitor.chainTitle", quick))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_title("views.monitor.activeRoute"))
                            .child(
                                self.control("edit-route", Action::Nav(1), p, cx)
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_color(rgb(p.accent))
                                    .font_weight(FontWeight(600.))
                                    .text_size(px(12.))
                                    .child(fixture_evidence::text(self.tr("navigation.routing")))
                                    .child(self.icon("arrow-right", 14., p.accent)),
                            ),
                    )
                    .child(fixture_evidence::anchor(
                        "views.monitor.activeRoute",
                        route_panel,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(section_title("views.monitor.healthTitle"))
                    .child(fixture_evidence::anchor(
                        "views.monitor.healthTitle",
                        div()
                            .rounded(px(16.))
                            .border_1()
                            .border_color(rgb(p.line))
                            .bg(rgb(p.surface))
                            .child(health),
                    )),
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
            ConfigurationIssue::VirtualDeviceRequired { reason } => {
                let (Some(settings), Some(snapshot)) = (&self.draft.settings, &self.snapshot)
                else {
                    return "virtual-mode-vbCable".into();
                };
                let endpoints = &snapshot.engine.endpoints;
                let available =
                    |id: &Option<String>| endpoints.iter().any(|e| Some(&e.id) == id.as_ref());
                if effective_virtual_mode(settings, endpoints) == VirtualDeviceMode::VbCable {
                    "virtual-mode-vbCable"
                } else if settings.virtual_device_mode != Some(VirtualDeviceMode::Custom)
                    || !available(&settings.output_endpoint_id)
                {
                    "select-/outputEndpointId"
                } else if !available(&settings.virtual_capture_endpoint_id) {
                    "select-/virtualCaptureEndpointId"
                } else if *reason == VirtualDeviceIssueReason::CustomPairUnconfirmed {
                    "trust-custom-pair"
                } else {
                    "select-/outputEndpointId"
                }
            }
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
                    .child(self.switch_track(checked, p))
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
        // Give wrapped text and actions the same width during measurement
        // and painting (panel insets, notice insets, then icon and gap).
        let text_width = self.panel_width("views.routing.virtualBridge") - 32. - 22. - 28.;
        let mut body = div()
            .w(px(text_width))
            .flex_none()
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
        let mut actions = div()
            .w(px(text_width))
            .mt(px(3.))
            .flex()
            .flex_wrap()
            .gap(px(6.));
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
    pub(super) fn routing(&mut self, p: Palette, cx: &Context<Self>) -> AnyElement {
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
        let virtual_modes = div()
            .w_full()
            .p(px(4.))
            .gap(px(4.))
            .rounded(px(11.))
            .bg(rgb(p.bg))
            .flex()
            .children(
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
                        (self.panel_width("views.routing.virtualBridge") - 44.) / 2. - 20.;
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
                        (self.text_width(&first_line, 13., 650., false, cx) + 1.)
                            .min(available_width)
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
                    .rounded(px(8.))
                    .when(active, |button| button.bg(rgba(p.nav_active_bg)))
                    .text_color(rgb(if active { p.accent } else { p.secondary }))
                    .font_weight(FontWeight(650.))
                    .text_size(px(13.))
                    .line_height(px(17.))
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
        // Keep every row in the same non-shrinking stack. In particular, the
        // wrapped cable installation notice must contribute its full height.
        let stack = div()
            .w(px(self.layout.content_width))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(ROUTING_GAP));
        let stack = if self.layout.narrow_content() {
            stack
                .child(physical)
                .child(virtual_panel)
                .child(safety)
                .child(lifecycle)
        } else {
            let row = || {
                div()
                    .w(px(self.layout.content_width))
                    .flex_none()
                    .flex()
                    .gap(px(ROUTING_GAP))
            };
            stack
                .child(row().child(physical).child(virtual_panel))
                .child(row().child(safety).child(lifecycle))
        };
        let stack = stack.child(self.page_panel(
            "network",
            "views.routing.active",
            "views.routing.activeSubtitle",
            lines.into_any_element(),
            None,
            p,
            cx,
        ));
        let Some(target) = self.pending_control_scroll.take() else {
            return stack.into_any_element();
        };
        stack
            .on_children_prepainted(cx.processor(
                move |s, rows: Vec<Bounds<Pixels>>, window, cx| {
                    let Some(control) = s.control_bounds.borrow().get(&target).copied() else {
                        return;
                    };
                    let Some(offset) = route_scroll_offset(
                        &rows,
                        control,
                        s.scroll.bounds().size.height,
                        px(s.layout.page_top),
                    ) else {
                        return;
                    };
                    let focus = s.focuses.borrow().get(&target).cloned();
                    cx.on_next_frame(window, move |s, window, cx| {
                        if s.page != 1 {
                            return;
                        }
                        let y = offset.clamp(px(0.), s.scroll.max_offset().height);
                        s.scroll.set_offset(point(px(0.), -y));
                        if let Some(focus) = focus {
                            focus.focus(window);
                        }
                        cx.notify();
                    });
                },
            ))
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
            "missing-cable" => {
                snapshot
                    .engine
                    .endpoints
                    .retain(|e| e.id != "fixture-out" && e.id != "fixture-virtual");
                snapshot.engine.desired_enabled = false;
                snapshot
                    .engine
                    .transition_to_inactive(EngineState::Off, None);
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
            "custom" | "custom-incomplete" | "trusted" | "trusted-offline" => {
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
                if scenario == "custom-incomplete" {
                    settings.virtual_capture_endpoint_id = None;
                } else if scenario != "custom" {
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

#[cfg(test)]
mod tests {
    use super::{Language, UI_FONT, route_scroll_offset, route_tile_value_style};
    use gpui::{Bounds, FontWeight, Pixels, font, point, px, size};

    fn rect(y: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(y)), size(px(700.), px(height)))
    }

    #[test]
    fn route_jump_keeps_card_heading_despite_previous_scroll_and_reveal_motion() {
        for origin in [-600., 0., 7.] {
            let rows = [rect(origin, 328.), rect(origin + 342., 600.)];
            let offset = |y| route_scroll_offset(&rows, rect(origin + y, 34.), px(576.), px(22.));
            assert_eq!(offset(140.), Some(px(0.)));
            assert_eq!(offset(342. + 390.), Some(px(342.)));
            assert_eq!(offset(960.), None);
        }
    }

    #[test]
    fn short_route_jump_centers_field_or_stops_at_card_end() {
        let rows = [rect(100., 600.)];
        let offset = |y: f32| route_scroll_offset(&rows, rect(100. + y, 34.), px(328.), px(14.));
        assert_eq!(offset(370.), Some(px(237.)));
        assert_eq!(offset(530.), Some(px(300.)));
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
