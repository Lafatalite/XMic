//! Product identity, updates, runtime diagnostics, signal trace and licenses.
use super::*;
use xmic_app_runtime::debug_trace::DebugTrace;

const NOTICES: [(&str, &str); 5] = [
    ("XMic MIT", "xmic"),
    ("Third-party", "thirdParty"),
    ("Cargo", "cargo"),
    ("Lucide", "lucide"),
    ("WebRTC", "webrtc"),
];

fn renderer_identity() -> String {
    format!("GPUI {}", env!("XMIC_GPUI_VERSION"))
}

fn notice_text(id: &str) -> Option<&'static str> {
    match id {
        "XMic MIT" => Some(include_str!("../../../../LICENSE")),
        "Cargo" => Some(include_str!(concat!(env!("OUT_DIR"), "/cargo-notices.txt"))),
        "Lucide" => Some(include_str!(
            "../../../../third-party/licenses/lucide-ISC.txt"
        )),
        "WebRTC" => Some(include_str!(
            "../../../../artifacts/webrtc/win-x64/WEBRTC_THIRD_PARTY_NOTICES.txt"
        )),
        "Third-party" => Some(include_str!("../../../../THIRD_PARTY_NOTICES.md")),
        _ => None,
    }
}

fn validation_state(diagnostics: &Value) -> (&'static str, Option<&str>) {
    let error = diagnostics["dspValidationError"]
        .as_str()
        .filter(|text| !text.is_empty())
        .or_else(|| {
            diagnostics["dspSelectionGuardError"]
                .as_str()
                .filter(|text| !text.is_empty())
        });
    let actual = diagnostics["actualDspAbi"].as_u64();
    let expected = diagnostics["expectedDspAbi"].as_u64();
    if error.is_some() || actual.is_some() && actual != expected {
        ("about.validationFailed", error)
    } else if actual.is_none() {
        ("about.validationPending", None)
    } else {
        ("about.validationValid", None)
    }
}

fn stream_format(
    rate: Option<u32>,
    channels: Option<u16>,
    extra: Option<String>,
    fallback: String,
) -> String {
    let Some(rate) = rate else {
        return fallback;
    };
    let base = format!(
        "{rate} Hz · {}ch",
        channels
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".into())
    );
    extra
        .map(|extra| format!("{base} · {extra}"))
        .unwrap_or(base)
}

fn number(value: Option<f32>, digits: usize) -> String {
    value
        .filter(|n| n.is_finite())
        .map(|n| format!("{n:.digits$}"))
        .unwrap_or_else(|| "--".into())
}

fn drift(value: Option<f32>) -> String {
    value
        .filter(|n| n.is_finite())
        .map(|n| format!("{n:+.1} ppm"))
        .unwrap_or_else(|| "--".into())
}

fn event_summary(kind: &str, delta: u64) -> String {
    let name = match kind {
        "delayReset" => "hostDelayReset",
        "discontinuity" => "deviceDiscontinuity",
        other => other,
    };
    format!("{name} +{delta}")
}

fn timeline_preview(trace: &DebugTrace) -> String {
    let mut lines = Vec::new();
    if !trace.events.is_empty() {
        lines.push("Events:".into());
        for event in trace
            .events
            .iter()
            .skip(trace.events.len().saturating_sub(12))
        {
            lines.push(format!(
                "  [+{}s] {}",
                event.elapsed_sec,
                event_summary(event.kind, event.delta)
            ));
        }
        lines.push(String::new());
    }
    lines.push("t     | state/out              | R / In / AEC / Out dBFS     | H/Skew/AEC ms | ERL / ERLE / Res  | VAD / Gate".into());
    for sample in trace
        .samples
        .iter()
        .skip(trace.samples.len().saturating_sub(30))
    {
        let enum_name = |value: Value| value.as_str().unwrap_or("--").to_owned();
        let reason = sample
            .reason
            .map(|reason| format!("({})", enum_name(json!(reason))))
            .unwrap_or_default();
        let state = format!(
            "{}/{}{reason}",
            enum_name(json!(sample.state)),
            enum_name(json!(sample.output))
        );
        let m = &sample.metrics;
        let fmt = |value: Option<f32>, digits| format!("{:>5}", number(value, digits));
        let levels = [
            m.render_peak_dbfs,
            m.input_peak_dbfs,
            m.aec_output_peak_dbfs,
            m.output_peak_dbfs,
        ]
        .map(|v| fmt(v, 1))
        .join("/");
        let delays = format!(
            "{}/{}/{}",
            fmt(m.host_delay_ms.map(|v| v as f32), 0),
            fmt(m.host_delay_raw_skew_ms, 1),
            fmt(m.aec_estimated_delay_ms.map(|v| v as f32), 0)
        );
        let echo = format!(
            "{}/{}/{}",
            fmt(m.aec_echo_return_loss_db, 1),
            fmt(m.aec_echo_return_loss_enhancement_db, 1),
            fmt(m.aec_residual_echo_likelihood, 2)
        );
        let gate = m
            .vad_gate_open
            .map(|open| if open { "open" } else { "shut" })
            .unwrap_or("-");
        lines.push(format!(
            "+{:>3}s | {state:<22} | {levels} | {delays} | {echo} | {} {gate}",
            sample.elapsed_sec,
            fmt(m.vad_probability, 2)
        ));
    }
    lines.join("\n")
}

impl Workspace {
    pub(super) fn about_line_count(
        &self,
        text: &str,
        width: f32,
        size: f32,
        mono: bool,
        cx: &Context<Self>,
    ) -> usize {
        text.split('\n')
            .map(|line| {
                let fragments = [LineFragment::text(line)];
                1 + cx
                    .text_system()
                    .line_wrapper(font(if mono { MONO_FONT } else { UI_FONT }), px(size))
                    .wrap_line(&fragments, px(width.max(1.)))
                    .count()
            })
            .sum()
    }

    fn about_path(&self, text: String, width: f32, cx: &Context<Self>) -> String {
        if self.text_width(&text, 12., 400., true, cx) <= width {
            return text;
        }
        let mut wrapped = String::new();
        let mut used = 0.;
        for ch in text.chars() {
            let advance = self.text_width(&ch.to_string(), 12., 400., true, cx);
            if used > 0. && used + advance > width.max(1.) {
                wrapped.push('\n');
                used = 0.;
            }
            wrapped.push(ch);
            used += advance;
        }
        wrapped
    }

    fn about_button(
        &self,
        id: &str,
        key: &str,
        action: Action,
        icon: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let copied = matches!(action, Action::Copy)
            && self.copied.as_ref().is_some_and(|(target, time)| {
                target == "copy" && time.elapsed().as_secs_f32() < 1.8
            });
        let label = self.tr(if copied { "about.copied" } else { key });
        let disabled = self.action_disabled(&action);
        let danger = id == "about-retry";
        let foreground = if danger { p.danger_button_text } else { p.text };
        self.control(id.to_owned(), action, p, cx)
            .h(px(34.))
            .flex_none()
            .px(px(12.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(if danger {
                p.danger_button_border
            } else {
                p.line_strong
            }))
            .bg(rgb(if danger {
                p.danger_button_surface
            } else {
                p.raised
            }))
            .text_color(rgb(foreground))
            .text_size(px(12.))
            .line_height(px(16.))
            .font_weight(FontWeight(650.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .when(!disabled, |button| {
                button.hover(|style| {
                    style
                        .border_color(rgb(if danger {
                            p.danger_button_hover_border
                        } else {
                            p.accent_border
                        }))
                        .bg(rgb(if danger {
                            p.danger_button_hover_surface
                        } else {
                            p.strong
                        }))
                        .text_color(rgb(if danger {
                            p.danger_button_hover_text
                        } else {
                            p.text
                        }))
                })
            })
            .whitespace_nowrap()
            .child(self.icon(if copied { "check" } else { icon }, 14., foreground))
            .child(fixture_evidence::text(label))
            .into_any_element()
    }

    fn about_heading(
        &self,
        icon: &str,
        title: &str,
        subtitle: &str,
        actions: Option<AnyElement>,
        p: Palette,
    ) -> Div {
        let stacked = self.layout.medium_content() && title == "about.debug.title";
        let title = self.tr(title);
        div()
            .flex_none()
            .px(px(20.))
            .py(px(16.))
            .flex()
            .when(stacked, |row| row.flex_col().items_start())
            .when(!stacked, |row| row.items_center())
            .gap(px(12.))
            .child(
                div()
                    .min_w_0()
                    .when(!stacked, |copy| copy.flex_1())
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(34.))
                            .flex_none()
                            .rounded(px(10.))
                            .bg(rgba(p.nav_active_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.icon(icon, 18., p.accent)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .font_family(heading_font(&title))
                                    .text_size(px(16.))
                                    .line_height(px(21.))
                                    .font_weight(FontWeight(680.))
                                    .child(fixture_evidence::text(title)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(rgb(p.muted))
                                    .child(fixture_evidence::text(self.tr(subtitle))),
                            ),
                    ),
            )
            .children(actions)
    }

    fn about_panel(&self, p: Palette) -> Div {
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.surface))
            .shadow(vec![p.surface_shadow()])
            .flex()
            .flex_col()
    }

    fn about_diagnostic(&self, label: &str, value: String, color: u32, p: Palette) -> Div {
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr(label))),
            )
            .child(
                div()
                    .min_w_0()
                    .font_family(MONO_FONT)
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight(550.))
                    .text_color(rgb(color))
                    .child(fixture_evidence::text(value)),
            )
    }

    fn about_warning(&self, title: Option<String>, body: String, healthy: bool, p: Palette) -> Div {
        let finding = title.is_none();
        let (surface, border, text, _) = p.notice_colors(NoticeTone::Warning);
        div()
            .px(px(10.))
            .py(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if healthy { p.line_strong } else { border }))
            .bg(rgb(if healthy { p.bg } else { surface }))
            .text_color(rgb(if healthy { p.accent } else { text }))
            .flex()
            .items_start()
            .gap(px(8.))
            .child(self.icon(
                if title.is_some() {
                    "shield-alert"
                } else {
                    "info"
                },
                if title.is_some() { 17. } else { 15. },
                if healthy { p.accent } else { text },
            ))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(title.map(|title| {
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .font_weight(FontWeight(700.))
                            .child(fixture_evidence::text(title))
                    }))
                    .child(
                        div()
                            .text_size(px(if finding { 12. } else { 11. }))
                            .line_height(px(if finding { 17. } else { 16. }))
                            .child(body),
                    ),
            )
    }

    fn about_diagnostics(&self, p: Palette, cx: &Context<Self>) -> Div {
        let heading = self.about_heading(
            "folder-cog",
            "about.diagnosticsTitle",
            "about.diagnosticsSubtitle",
            Some(self.about_button(
                "about-copy",
                "about.copyDiagnostics",
                Action::Copy,
                "copy",
                p,
                cx,
            )),
            p,
        );
        let mut body = div().px(px(20.)).pb(px(18.)).flex().flex_col().gap(px(14.));
        let data = self
            .snapshot
            .as_ref()
            .filter(|_| self.about_visited)
            .map(|snapshot| &snapshot.diagnostics);
        match data {
            None | Some(Value::Null) => {
                body = body.child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(fixture_evidence::text(self.tr("about.diagnosticsLoading"))),
                );
            }
            Some(d) if d.is_object() => {
                let value = |key: &str| match &d[key] {
                    Value::Null => self.tr("about.unavailable"),
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                let (validation_key, detail) = validation_state(d);
                let validation_color = match validation_key {
                    "about.validationFailed" => p.danger,
                    "about.validationValid" => p.cyan,
                    _ => p.amber,
                };
                let summary = [
                    (
                        "about.mode",
                        self.tr(&format!("about.modes.{}", value("mode"))),
                    ),
                    ("about.renderer", renderer_identity()),
                    (
                        "about.dspSource",
                        self.tr(&format!("about.sources.{}", value("dspSource"))),
                    ),
                    ("about.expectedAbi", value("expectedDspAbi")),
                    ("about.actualAbi", value("actualDspAbi")),
                    ("about.validation", self.tr(validation_key)),
                ];
                body = body.child(
                    div()
                        .grid()
                        .grid_cols(3)
                        .gap(px(16.))
                        .p(px(15.))
                        .rounded(px(11.))
                        .bg(rgb(p.raised))
                        .children(summary.into_iter().map(|(label, value)| {
                            let color = if label == "about.validation" {
                                validation_color
                            } else {
                                p.text
                            };
                            let cell = self.about_diagnostic(label, value, color, p);
                            if label == "about.renderer" {
                                fixture_evidence::anchor("about-renderer", cell)
                            } else {
                                cell
                            }
                        })),
                );
                if let Some(message) = detail {
                    body = body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.danger))
                            .child(fixture_evidence::text(message.to_owned())),
                    );
                }
                if d["dspCustom"] == true {
                    body = body.child(self.about_warning(
                        Some(self.tr("about.customDspTitle")),
                        self.tr("about.customDspBody"),
                        false,
                        p,
                    ));
                }
                // Reserve one consistent label column so long DLL paths can use the rest.
                let path_width = self.layout.content_width - 42. - 138. - 12.;
                for (key, label) in [
                    ("dataDirectory", "about.dataDirectory"),
                    ("runtimeDirectory", "about.runtimeDirectory"),
                    ("dspLibraryPath", "about.dspLibrary"),
                ] {
                    body = body.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(12.))
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .child(
                                div()
                                    .w(px(138.))
                                    .flex_none()
                                    .text_color(rgb(p.muted))
                                    .child(fixture_evidence::text(self.tr(label))),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .font_family(MONO_FONT)
                                    .text_color(rgb(p.secondary))
                                    .child(fixture_evidence::text(self.about_path(
                                        value(key),
                                        path_width,
                                        cx,
                                    ))),
                            ),
                    );
                }
            }
            Some(_) => {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .text_color(rgb(p.danger))
                        .child(fixture_evidence::text(self.tr("about.diagnosticsFailed")))
                        .child(self.about_button(
                            "about-retry",
                            "about.retry",
                            Action::Refresh,
                            "refresh-cw",
                            p,
                            cx,
                        )),
                );
            }
        }
        fixture_evidence::anchor(
            "about-diagnostics",
            self.about_panel(p).child(heading).child(body),
        )
    }

    fn about_overview(&self, p: Palette, cx: &Context<Self>) -> Div {
        let distribution = self
            .snapshot
            .as_ref()
            .map(|snapshot| {
                self.tr(&format!(
                    "updater.distributions.{}",
                    snapshot.updater.distribution
                ))
            })
            .unwrap_or_else(|| self.tr("about.unavailable"));
        let version = format!("v{} · {distribution}", env!("CARGO_PKG_VERSION"));
        let identity = div()
            .flex()
            .items_center()
            .gap(px(14.))
            .child(
                div()
                    .size(px(54.))
                    .flex_none()
                    .rounded(px(16.))
                    .bg(linear_gradient(
                        140.,
                        linear_color_stop(rgb(0x9981ff), 0.),
                        linear_color_stop(rgb(0x5540d8), 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon("brand-audio-waveform", 34., 0xffffff)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(24.))
                            .line_height(px(29.))
                            .font_weight(FontWeight(760.))
                            .child(fixture_evidence::text("XMic")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.secondary))
                            .child(fixture_evidence::text(version)),
                    ),
            );
        let links = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(self.about_button(
                "project",
                "about.openProject",
                Action::AboutLink("https://github.com/mengshouer/XMic"),
                "external-link",
                p,
                cx,
            ))
            .child(self.about_button(
                "about-mit-license",
                "about.openMitLicense",
                Action::Notice("XMic MIT".into()),
                "file-text",
                p,
                cx,
            ))
            .child(self.about_button(
                "about-cargo-notices",
                "about.openCargoNotices",
                Action::Notice("Cargo".into()),
                "book-open-text",
                p,
                cx,
            ));
        fixture_evidence::anchor(
            "about-overview",
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(14.))
                .p(px(20.))
                .rounded_t(px(15.))
                .bg(linear_gradient(
                    105.,
                    linear_color_stop(rgb(if p.dark { 0x302949 } else { 0xedeaff }), 0.),
                    linear_color_stop(rgb(p.surface), 1.),
                ))
                .child(identity)
                .child(links),
        )
    }

    fn about_debug(&self, p: Palette, cx: &Context<Self>) -> Div {
        let badge = if self.trace.enabled {
            format!(
                "{} · {}s",
                self.tr("about.debug.recordingBadge"),
                self.trace.samples.len()
            )
        } else {
            self.tr("about.debug.idleBadge")
        };
        let toggle_key = if self.trace.enabled {
            "about.debug.disable"
        } else {
            "about.debug.enable"
        };
        let mut actions = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .mr(px(4.))
                    .text_color(rgb(if self.trace.enabled {
                        p.danger
                    } else {
                        p.muted
                    }))
                    .text_size(px(12.))
                    .child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .bg(rgb(if self.trace.enabled {
                                p.danger
                            } else {
                                p.muted
                            })),
                    )
                    .child(fixture_evidence::text(badge)),
            )
            .child(self.about_button(
                "debug",
                toggle_key,
                Action::Debug,
                if self.trace.enabled { "square" } else { "play" },
                p,
                cx,
            ));
        if !self.trace.samples.is_empty() {
            actions = actions.child(self.about_button(
                "clear",
                "about.debug.clear",
                Action::ClearDebug,
                "trash-2",
                p,
                cx,
            ));
        }
        actions = actions.child(self.about_button(
            "debug-copy",
            "about.debug.copyReport",
            Action::Copy,
            "copy",
            p,
            cx,
        ));
        let heading = self.about_heading(
            "activity",
            "about.debug.title",
            "about.debug.subtitle",
            Some(actions.into_any_element()),
            p,
        );
        let mut body = div().px(px(20.)).pb(px(18.));
        if let Some(snapshot) = &self.snapshot {
            let m = &snapshot.engine.metrics;
            let db = |n: Option<f32>| {
                if n.is_some_and(f32::is_finite) {
                    format!("{} dBFS", number(n, 1))
                } else {
                    "--".into()
                }
            };
            let fields = [
                ("about.debug.renderPeak", db(m.render_peak_dbfs)),
                ("about.debug.inputPeak", db(m.input_peak_dbfs)),
                ("about.debug.aecPeak", db(m.aec_output_peak_dbfs)),
                ("about.debug.outputPeak", db(m.output_peak_dbfs)),
                (
                    "about.debug.renderStream",
                    stream_format(
                        m.render_sample_rate_hz,
                        m.render_channels,
                        m.render_keepalive_active.map(|on| {
                            self.tr(if on {
                                "about.debug.keepaliveOn"
                            } else {
                                "about.debug.keepaliveOff"
                            })
                        }),
                        self.tr("about.unavailable"),
                    ),
                ),
                (
                    "about.debug.captureStream",
                    stream_format(
                        m.capture_sample_rate_hz,
                        m.capture_channels,
                        None,
                        self.tr("about.unavailable"),
                    ),
                ),
                (
                    "about.debug.clockDrift",
                    format!(
                        "{} / {}",
                        drift(m.render_drift_ppm),
                        drift(m.capture_drift_ppm)
                    ),
                ),
                (
                    "about.debug.queueAndTimeouts",
                    format!(
                        "Q {}/{} · T {}/{}",
                        m.render_queue_blocks,
                        m.capture_queue_blocks,
                        m.render_wait_timeouts,
                        m.capture_wait_timeouts
                    ),
                ),
            ];
            body = body.child(
                div()
                    .grid()
                    .grid_cols(4)
                    .gap(px(16.))
                    .p(px(15.))
                    .rounded(px(11.))
                    .bg(rgb(p.raised))
                    .children(
                        fields
                            .into_iter()
                            .enumerate()
                            .map(|(index, (label, value))| {
                                let color = match index {
                                    1 => p.accent,
                                    3 => p.cyan,
                                    _ => p.text,
                                };
                                self.about_diagnostic(label, value, color, p)
                                    .when(index >= 4, |cell| cell.col_span(2))
                            }),
                    ),
            );
        }
        if self.trace.samples.len() >= 3 {
            body = body.child(div().mt(px(10.)).flex().flex_col().gap(px(6.)).children(
                self.trace.findings().into_iter().map(|finding| {
                    self.about_warning(
                        None,
                        self.tr(&format!("about.debug.findings.{finding}")),
                        finding == "healthy",
                        p,
                    )
                }),
            ));
        }
        if self.trace.samples.is_empty() {
            body = body.child(
                div()
                    .mt(px(10.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr("about.debug.emptyHint"))),
            );
        } else {
            let text = timeline_preview(&self.trace);
            let rows = text
                .lines()
                .map(|line| SharedString::from(line.to_owned()))
                .collect::<Vec<_>>();
            body = body.child(
                div()
                    .id("about-debug-log")
                    .mt(px(10.))
                    .max_h(px(220.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.line))
                    .bg(rgb(p.bg))
                    .overflow_scroll()
                    .font_family(MONO_FONT)
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(rgb(p.secondary))
                    .flex()
                    .flex_col()
                    .children(rows.into_iter().map(|line| {
                        div()
                            .flex_none()
                            .h(px(16.))
                            .whitespace_nowrap()
                            .child(fixture_evidence::text(line))
                    })),
            );
        }
        fixture_evidence::anchor(
            "about-debug",
            self.about_panel(p).child(heading).child(body),
        )
    }

    pub(super) fn notice_title(&self, id: &str) -> String {
        NOTICES
            .iter()
            .find(|(notice, _)| *notice == id)
            .map(|(_, key)| self.tr(&format!("about.notices.{key}.title")))
            .unwrap_or_else(|| id.to_owned())
    }

    pub(super) fn load_notice(&mut self, id: String) {
        let text = notice_text(&id);
        self.notice_error = text.is_none();
        let text = text.unwrap_or_default();
        self.notice_rows = Arc::new(notice_rows(text));
        self.notice_selection = NoticeSelection::default();
        self.notice_reveal = None;
        self.notice_layouts.borrow_mut().invalidate();
        self.notice_list.reset(self.notice_rows.len());
        self.notice_return_focus = self
            .focuses
            .borrow()
            .get(&SharedString::from(format!("license-{id}")))
            .cloned();
        self.popup = None;
        self.help = None;
        self.notice = Some((id, text.into()));
        self.notice_needs_focus = true;
    }

    pub(super) fn about(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let heading = self.about_heading(
            "book-open-text",
            "about.noticesTitle",
            "about.noticesSubtitle",
            None,
            p,
        );
        let list =
            div()
                .px(px(12.))
                .pb(px(12.))
                .flex()
                .flex_col()
                .children(NOTICES.into_iter().map(|(id, key)| {
                    let title = self.tr(&format!("about.notices.{key}.title"));
                    let description = self.tr(&format!("about.notices.{key}.description"));
                    self.control(format!("license-{id}"), Action::Notice(id.into()), p, cx)
                        .min_w_0()
                        .min_h(px(58.))
                        .px(px(10.))
                        .py(px(10.))
                        .rounded(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .hover(|style| style.bg(rgb(p.raised)))
                        .child(div().w(px(18.)).flex_none().child(self.icon(
                            "file-text",
                            15.,
                            p.accent,
                        )))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.))
                                        .line_height(px(17.))
                                        .font_weight(FontWeight(650.))
                                        .child(fixture_evidence::text(title)),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(16.))
                                        .text_color(rgb(p.muted))
                                        .child(fixture_evidence::text(description)),
                                ),
                        )
                        .child(div().w(px(14.)).flex_none().child(self.icon(
                            "chevron-right",
                            14.,
                            p.muted,
                        )))
                }));
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                self.about_panel(p)
                    .overflow_hidden()
                    .child(self.about_overview(p, cx))
                    .child(self.about_updates(p, cx)),
            )
            .children(self.about_action_error.clone().map(|error| {
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(p.danger))
                    .child(fixture_evidence::text(format!(
                        "{}: {error}",
                        self.tr("about.actionFailed")
                    )))
            }))
            .child(self.about_diagnostics(p, cx))
            .child(self.about_debug(p, cx))
            .child(fixture_evidence::anchor(
                "about-notices",
                self.about_panel(p).child(heading).child(list),
            ))
            .into_any_element()
    }

    pub(super) fn about_fixture_scenario(&mut self) {
        let scenario = std::env::var("XMIC_UI_FIXTURE_SCENARIO").unwrap_or_default();
        match scenario.as_str() {
            "about-debug" | "about-stopped" | "about-events" => {
                self.trace.enabled = true;
                let mut engine = self
                    .snapshot
                    .as_ref()
                    .expect("fixture snapshot")
                    .engine
                    .clone();
                for second in 0..5 {
                    if scenario == "about-events" {
                        engine.metrics.host_delay_reset_events = u64::from(second >= 2);
                        engine.metrics.device_discontinuities = if second >= 3 { 2 } else { 0 };
                        engine.metrics.device_restarts = u64::from(second >= 4);
                    }
                    self.trace.observe(&engine, second);
                }
                self.trace.enabled = scenario != "about-stopped";
                self.fixture_trace_frozen = true;
            }
            "about-copied" => self.copied = Some(("copy".into(), Instant::now())),
            "about-license" => self.load_notice("XMic MIT".into()),
            "about-license-error" => {
                self.load_notice("Cargo".into());
                self.notice_error = true;
                self.notice_rows = Arc::new(Vec::new());
                self.notice_selection = NoticeSelection::default();
                self.notice_reveal = None;
                self.notice_layouts.borrow_mut().invalidate();
                self.notice_list.reset(0);
            }
            "about-link-error" => self.about_action_error = Some("Synthetic link failure".into()),
            "about-loading" => self.snapshot.as_mut().unwrap().diagnostics = Value::Null,
            "about-diagnostics-error" => {
                self.snapshot.as_mut().unwrap().diagnostics = json!("Synthetic diagnostics failure")
            }
            "about-validation-failed" => {
                let d = &mut self.snapshot.as_mut().unwrap().diagnostics;
                d["actualDspAbi"] = json!(1);
                d["dspValidationError"] = json!("Synthetic ABI mismatch");
                d["dspCustom"] = json!(true);
                d["dspSource"] = json!("commandLine");
            }
            "about-pending" => {
                self.snapshot.as_mut().unwrap().diagnostics["actualDspAbi"] = Value::Null
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NOTICES, drift, notice_text, number, renderer_identity, stream_format, timeline_preview,
        validation_state,
    };
    use serde_json::json;
    use xmic_app_runtime::debug_trace::DebugTrace;
    use xmic_engine_protocol::{EngineState, EngineStatus};

    #[test]
    fn renderer_identity_uses_the_pinned_product_dependency() {
        let version = env!("XMIC_GPUI_VERSION");
        assert_eq!(renderer_identity(), format!("GPUI {version}"));
        assert!(
            include_str!("../../Cargo.toml")
                .contains(&format!("gpui = {{ version = \"={version}\""))
        );
        let lock_lines = include_str!("../../../../Cargo.lock")
            .lines()
            .collect::<Vec<_>>();
        assert!(lock_lines.windows(2).any(|package| {
            package[0] == "name = \"gpui\"" && package[1] == format!("version = \"{version}\"")
        }));
    }

    #[test]
    fn native_legal_viewers_load_the_actual_applicable_resources() {
        assert_eq!(
            notice_text("XMic MIT"),
            Some(include_str!("../../../../LICENSE"))
        );
        let cargo = notice_text("Cargo").expect("embedded Cargo notices");
        assert!(cargo.starts_with("XMic Rust dependency notices"));
        assert!(cargo.contains(&format!("Package: gpui {}", env!("XMIC_GPUI_VERSION"))));
        assert_eq!(
            notice_text("Lucide"),
            Some(include_str!(
                "../../../../third-party/licenses/lucide-ISC.txt"
            ))
        );
        assert!(notice_text("Lucide").unwrap().contains("ISC License"));
        assert_eq!(NOTICES[3], ("Lucide", "lucide"));
        assert_eq!(NOTICES[4], ("WebRTC", "webrtc"));
        assert_eq!(notice_text("mpl"), None);
        assert_eq!(notice_text("mplSources"), None);
        assert_eq!(notice_text("npm"), None);
    }

    #[test]
    fn validation_preserves_pending_mismatch_and_selection_guard_states() {
        assert_eq!(
            validation_state(&json!({"expectedDspAbi":2,"actualDspAbi":null})).0,
            "about.validationPending"
        );
        assert_eq!(
            validation_state(&json!({"expectedDspAbi":2,"actualDspAbi":2})).0,
            "about.validationValid"
        );
        assert_eq!(
            validation_state(&json!({"expectedDspAbi":2,"actualDspAbi":1})).0,
            "about.validationFailed"
        );
        let guarded = json!({"expectedDspAbi":2,"actualDspAbi":2,"dspSelectionGuardError":"Selected library changed"});
        assert_eq!(
            validation_state(&guarded),
            ("about.validationFailed", Some("Selected library changed"))
        );
    }

    #[test]
    fn missing_levels_and_streams_remain_unknown() {
        assert_eq!(number(None, 1), "--");
        assert_eq!(number(Some(f32::NAN), 1), "--");
        assert_eq!(drift(Some(0.25)), "+0.2 ppm");
        assert_eq!(
            stream_format(None, Some(2), None, "Unavailable".into()),
            "Unavailable"
        );
        assert_eq!(
            stream_format(
                Some(48000),
                Some(2),
                Some("Keepalive ON".into()),
                "Unavailable".into()
            ),
            "48000 Hz · 2ch · Keepalive ON"
        );
    }

    #[test]
    fn timeline_is_chronological_bounded_and_has_no_endpoint_identifiers() {
        let mut trace = DebugTrace {
            enabled: true,
            ..Default::default()
        };
        let mut status = EngineStatus::bootstrap(vec![]);
        status.state = EngineState::Processing;
        status.output = xmic_engine_protocol::EngineOutput::Processed;
        status.metrics.input_peak_dbfs = Some(-24.);
        status.metrics.host_delay_reset_events = 0;
        for second in 0..45 {
            status.metrics.host_delay_reset_events += 1;
            trace.observe(&status, second);
        }
        let text = timeline_preview(&trace);
        assert!(text.contains("[+44s] hostDelayReset +1"));
        assert!(!text.contains("#"));
        assert!(!text.contains("rawSkew="));
        assert!(!text.contains("[+31s]"));
        assert!(text.contains("+ 15s | processing/processed"));
        assert!(!text.contains("+ 14s |"));
        assert!(text.find("+ 15s |").unwrap() < text.find("+ 44s |").unwrap());
        assert!(!text.contains("endpoint"));
        assert!(!text.contains("-120"));
    }
}
