//! Native XMic workspace. All audio operations are dispatched to ApplicationService.
use gpui::{div, prelude::*, *};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};
use xmic_app_runtime::{
    preferences::{Language, ThemePreference, UiPreferences},
    service::{ApplicationCommand, ApplicationService, ApplicationSnapshot},
    ui_model::SettingsDraft,
};
use xmic_engine_protocol::{
    AecPreset, DelayCalibrationState, EngineSettings, EngineState, EngineStatus, NreeStatus,
    TrustedVirtualAudioPair,
};
use xmic_platform_api::DataFlow;

pub type Service = Arc<Mutex<Option<ApplicationService>>>;
type ControlBounds =
    std::rc::Rc<std::cell::RefCell<std::collections::HashMap<SharedString, Bounds<Pixels>>>>;
#[derive(Clone, Copy)]
pub enum StartupOption {
    LaunchAtLogin,
    StartInTray,
    StartEngineOnLaunch,
}

#[derive(Clone, Copy)]
pub enum UpdateAddress {
    Download,
    Manifest,
    Proxy,
}

#[derive(Clone)]
pub enum Action {
    Quit,
    Set(String, Value),
    Select(String),
    OpenStage(String),
    Stage(String),
    Apply,
    Discard,
    Toggle,
    Ui(UiPreferences),
    Startup(StartupOption, bool),
    Trust(bool),
    RevokePair(String, String),
    ExpandDiagnostics,
    Debug,
    ClearDebug,
    Copy,
    CopyDevices,
    Notice(String),
    CloseNotice,
    CopyNotice,
    Link(&'static str),
    AboutLink(&'static str),
    Edit(String),
    Nudge(String, f64),
    Nav(usize),
    Help(String),
    Slider(String),
    FocusRoute(String),
    Refresh,
    ExpandTrusted,
    UpdateCheck,
    UpdateCancel,
    UpdateAdvanced,
    UpdateStartup(bool),
    UpdateSaveAddress(UpdateAddress),
    UpdateResetAddress(UpdateAddress),
    UpdateDismiss,
    UpdateDownload,
    UpdateOfficialDownload,
    UpdatePause,
    UpdateResume,
    UpdateDiscard,
    UpdateAcknowledgeNotice,
    UpdateInstall,
    UpdateProxyMode(xmic_app_runtime::update_task::ProxyMode),
    UpdateSaveProxy,
    DismissOverride,
}
#[derive(serde::Deserialize, Clone)]
struct Numeric {
    #[serde(default)]
    slider: bool,
    path: String,
    label: String,
    help: String,
    minimum: f64,
    maximum: Option<f64>,
    step: f64,
    suffix: String,
}

impl Numeric {
    fn upper_bound(&self, settings: &Value) -> f64 {
        self.maximum.unwrap_or_else(|| {
            settings
                .pointer("/dsp/agc2/maxGainDb")
                .and_then(Value::as_f64)
                .unwrap_or(50.)
        })
    }
    fn display_value(&self, value: f64) -> f64 {
        if self.path == "/dsp/rnnoise/mix" {
            value * 100.
        } else {
            value
        }
    }
    fn stored_value(&self, value: f64) -> f64 {
        if self.path == "/dsp/rnnoise/mix" {
            value / 100.
        } else {
            value
        }
    }
}

mod about;
mod design;
mod fixture_evidence;
mod monitor_routing;
mod notice_input;
mod notice_selection;
mod notice_text;
mod numeric_edit;
mod numeric_input;
mod numeric_text;
mod route_presentation;
mod select_popup;
mod updates;
mod url_input;
#[cfg(test)]
mod widget_tests;
use design::{MONO_FONT, NoticeTone, Palette, ShellLayout, UI_FONT, heading_font};
use notice_selection::{NoticeRow, NoticeSelection, notice_rows};
use notice_text::{NoticeBody, NoticeLayouts, NoticeText};
use numeric_edit::NumericEdit;
use numeric_text::{NumericLayouts, NumericText};

fn aec_help_bounds(
    trigger: Bounds<Pixels>,
    viewport: Size<Pixels>,
    measured: Size<Pixels>,
) -> Option<Bounds<Pixels>> {
    let margin = px(12.);
    let gap = px(7.);
    let right = viewport.width - margin;
    let bottom = viewport.height - margin;
    let width = measured.width.min(px(260.)).min(right - margin);
    let below_top = trigger.bottom() + gap;
    let below_space = (bottom - below_top).max(px(0.));
    let above_bottom = trigger.top() - gap;
    let above_space = (above_bottom - margin).max(px(0.));
    let height = measured.height.min(below_space.max(above_space));
    if width <= px(2.) || height <= px(2.) {
        return None;
    }
    let left = if trigger.left() + width <= right {
        trigger.left()
    } else {
        trigger.right() - width
    }
    .clamp(margin, right - width);
    let top = if below_space >= height {
        below_top
    } else {
        above_bottom - height
    }
    .clamp(margin, bottom - height);
    Some(Bounds::new(point(left, top), size(width, height)))
}

struct HelpTooltip {
    text: SharedString,
    p: Palette,
}
impl Render for HelpTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(260.))
            .px(px(10.))
            .py(px(9.))
            .bg(rgb(self.p.popover))
            .text_color(rgb(self.p.text))
            .text_size(px(12.))
            .line_height(px(17.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(self.p.line_strong))
            .shadow(vec![self.p.popover_shadow()])
            .child(self.text.clone())
    }
}

pub struct Workspace {
    fixture: bool,
    fixture_scroll: Option<f32>,
    fixture_trace_frozen: bool,
    #[cfg(test)]
    widget_fixture: Option<widget_tests::NativeFixture>,
    pub rendered: bool,
    service: Service,
    pub snapshot: Option<ApplicationSnapshot>,
    draft: SettingsDraft<EngineSettings>,
    ui: UiPreferences,
    pending_scroll: Option<usize>,
    pending_control_scroll: Option<SharedString>,
    trusted_expanded: bool,
    override_warning: bool,
    scroll: ScrollHandle,
    focuses: std::cell::RefCell<std::collections::HashMap<SharedString, FocusHandle>>,
    control_bounds: ControlBounds,
    focus: FocusHandle,
    stage: String,
    popup: Option<String>,
    popup_index: Option<usize>,
    popup_scroll: ScrollHandle,
    help: Option<String>,
    layout: ShellLayout,
    copied: Option<(String, Instant)>,
    editing: Option<NumericEdit>,
    numeric_layouts: NumericLayouts,
    numeric_activation: Option<Subscription>,
    error: Option<String>,
    about_action_error: Option<String>,
    about_visited: bool,
    updater_inputs: [Entity<url_input::UrlInput>; 3],
    _updater_input_subscriptions: Vec<Subscription>,
    updater_addresses_seen: Option<[Option<String>; 3]>,
    updater_advanced: bool,
    updater_pending: Option<u64>,
    updater_banner_receipt: Option<u64>,
    updater_error: Option<String>,
    update_banner_open: bool,
    update_banner_seen: bool,
    update_banner_painted: Arc<std::sync::atomic::AtomicBool>,
    pending: Option<(u64, bool)>,
    started: Instant,
    trace: xmic_app_runtime::debug_trace::DebugTrace,
    telemetry: VecDeque<(f32, f32, bool)>,
    last_blocks: Option<u64>,
    dragging: Option<(Numeric, Bounds<Pixels>)>,
    notice_rows: Arc<Vec<NoticeRow>>,
    notice_selection: NoticeSelection,
    notice_reveal: Option<usize>,
    notice_layouts: NoticeLayouts,
    notice_list: ListState,
    notice_return_focus: Option<FocusHandle>,
    notice_needs_focus: bool,
    notice: Option<(String, String)>,
    notice_error: bool,
    dictionary: Value,
    diagnostics_expanded: bool,
    numbers: Vec<Numeric>,
    pub quitting: bool,
}

fn processing_stage_name(stage: &str) -> &'static str {
    match stage {
        "aec" => "AEC3",
        "rnnoise" => "RNNoise",
        "agc2" => "AGC2",
        "vadGate" => "VAD Gate",
        _ => "Safety Limiter",
    }
}

fn processing_stage_icon(stage: &str) -> &'static str {
    match stage {
        "aec" => "waves",
        "rnnoise" => "audio-lines",
        "agc2" => "gauge",
        "vadGate" => "mic-2",
        _ => "shield-check",
    }
}

fn processing_stage_copy_key(stage: &str) -> &'static str {
    match stage {
        "aec" => "aec",
        "rnnoise" => "rnnoise",
        "agc2" => "agc2",
        "vadGate" => "vad",
        _ => "limiter",
    }
}

fn processing_optional_f32(value: Option<f32>, suffix: &str, digits: usize) -> String {
    let Some(value) = value else {
        return "--".into();
    };
    let text = match digits {
        0 => format!("{value:.0}"),
        1 => format!("{value:.1}"),
        _ => format!("{value:.2}"),
    };
    if suffix.is_empty() {
        text
    } else {
        format!("{text} {suffix}")
    }
}

fn processing_optional_i32(value: Option<i32>, suffix: &str) -> String {
    value
        .map(|value| {
            if suffix.is_empty() {
                value.to_string()
            } else {
                format!("{value} {suffix}")
            }
        })
        .unwrap_or_else(|| "--".into())
}

fn processing_boolean(value: Option<bool>, positive: String, negative: String) -> String {
    value
        .map(|value| if value { positive } else { negative })
        .unwrap_or_else(|| "--".into())
}

fn processing_grouped(value: u64) -> String {
    let text = value.to_string();
    text.chars()
        .enumerate()
        .flat_map(|(index, ch)| {
            if index > 0 && (text.len() - index).is_multiple_of(3) {
                vec![',', ch]
            } else {
                vec![ch]
            }
        })
        .collect()
}

fn format_numeric_value(value: f64) -> String {
    if value == 0. {
        "0".into()
    } else {
        value.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SliderDragUpdate {
    Idle,
    Continue,
    Ended,
}

fn slider_drag_update<T>(dragging: &mut Option<T>, event: &MouseMoveEvent) -> SliderDragUpdate {
    if dragging.is_none() {
        SliderDragUpdate::Idle
    } else if event.dragging() {
        SliderDragUpdate::Continue
    } else {
        dragging.take();
        SliderDragUpdate::Ended
    }
}

fn stop_slider_drag<T>(dragging: &mut Option<T>) -> bool {
    dragging.take().is_some()
}

fn estimated_processing_latency_ms(settings: &EngineSettings) -> u32 {
    let confirmation_frames = (settings.dsp.vad_gate.confirmation_ms as f32 / 10.).ceil() as u32;
    let echo_guard_enabled = settings.dsp.aec.enabled
        && settings.dsp.vad_gate.enabled
        && matches!(settings.dsp.aec.preset, AecPreset::Strong);
    let gate_frames = if settings.dsp.vad_gate.enabled {
        confirmation_frames.saturating_sub(1) + 4 + if echo_guard_enabled { 6 - 1 + 2 } else { 0 }
    } else {
        0
    };
    (u32::from(settings.dsp.rnnoise.enabled) + gate_frames) * 10
}

impl Workspace {
    pub fn new(service: Service, initial_ui: UiPreferences, cx: &mut Context<Self>) -> Self {
        let dictionary = json!({"zh-CN":serde_json::from_str::<Value>(include_str!("../assets/zh-CN.json")).unwrap(),"en":serde_json::from_str::<Value>(include_str!("../assets/en.json")).unwrap()});
        let mut numbers: Vec<Numeric> =
            serde_json::from_str(include_str!("../assets/controls.json")).unwrap();
        numbers.push(Numeric {
            path: "/dsp/rnnoise/mix".into(),
            label: "dsp.rnnoise.mix".into(),
            help: "dsp.rnnoise.mixHelp".into(),
            minimum: 0.,
            maximum: Some(1.),
            step: 0.05,
            suffix: "%".into(),
            slider: true,
        });
        numbers.push(Numeric {
            path: "/dsp/limiter/gainDb".into(),
            label: "dsp.limiter.gain".into(),
            help: "dsp.limiter.gainHelp".into(),
            minimum: -12.,
            maximum: Some(30.),
            step: 0.5,
            suffix: "dB".into(),
            slider: true,
        });
        let control_bounds: ControlBounds = Default::default();
        let updater_inputs = UpdateAddress::ALL.map(|address| {
            cx.new(|cx| {
                url_input::UrlInput::new(
                    address.input_id(),
                    address.placeholder(),
                    control_bounds.clone(),
                    cx,
                )
            })
        });
        let mut focuses = std::collections::HashMap::new();
        for (address, input) in UpdateAddress::ALL.into_iter().zip(&updater_inputs) {
            focuses.insert(address.input_id().into(), input.read(cx).focus.clone());
        }
        let updater_input_subscriptions = updater_inputs
            .iter()
            .map(|input| cx.observe(input, |_, _, cx| cx.notify()))
            .collect();
        Self {
            fixture: false,
            fixture_scroll: None,
            fixture_trace_frozen: false,
            #[cfg(test)]
            widget_fixture: None,
            rendered: false,
            service,
            snapshot: None,
            draft: SettingsDraft::new(None),
            ui: initial_ui,
            pending_scroll: None,
            pending_control_scroll: None,
            trusted_expanded: false,
            override_warning: false,
            scroll: ScrollHandle::new(),
            focuses: std::cell::RefCell::new(focuses),
            control_bounds,
            focus: cx.focus_handle(),
            stage: "aec".into(),
            popup: None,
            popup_index: None,
            popup_scroll: ScrollHandle::new(),
            help: None,
            layout: ShellLayout::new(800., 600.),
            copied: None,
            editing: None,
            numeric_layouts: Default::default(),
            numeric_activation: None,
            error: None,
            about_action_error: None,
            about_visited: false,
            updater_inputs,
            _updater_input_subscriptions: updater_input_subscriptions,
            updater_addresses_seen: None,
            updater_advanced: false,
            updater_pending: None,
            updater_banner_receipt: None,
            updater_error: None,
            update_banner_open: false,
            update_banner_seen: false,
            update_banner_painted: Default::default(),
            pending: None,
            started: Instant::now(),
            trace: Default::default(),
            telemetry: VecDeque::new(),
            last_blocks: None,
            dragging: None,
            notice_rows: Arc::new(Vec::new()),
            notice_selection: NoticeSelection::default(),
            notice_reveal: None,
            notice_layouts: Default::default(),
            notice_list: ListState::new(0, ListAlignment::Top, px(170.)),
            notice_return_focus: None,
            notice_needs_focus: false,
            notice: None,
            notice_error: false,
            dictionary,
            diagnostics_expanded: false,
            numbers,
            quitting: false,
        }
    }
    pub fn use_fixture(&mut self) {
        self.fixture = true;
        let endpoint = |id: &str, name: &str, flow| xmic_platform_api::EndpointDescriptor {
            platform: "windows".into(),
            id: id.into(),
            group_id: None,
            friendly_name: name.into(),
            flow,
            default_roles: vec![],
        };
        let mut engine = EngineStatus::bootstrap(vec![
            endpoint("fixture-render", "Speakers · 播放参考", DataFlow::Render),
            endpoint(
                "fixture-mic",
                "USB Microphone · 物理麦克风",
                DataFlow::Capture,
            ),
            endpoint(
                "fixture-out",
                "CABLE Input (VB-Audio Virtual Cable)",
                DataFlow::Render,
            ),
            endpoint(
                "fixture-virtual",
                "CABLE Output (VB-Audio Virtual Cable)",
                DataFlow::Capture,
            ),
        ]);
        engine.state = EngineState::Processing;
        engine.output = xmic_engine_protocol::EngineOutput::Processed;
        engine.desired_enabled = true;
        engine.primary_reason = None;
        engine.dsp_validation.actual_abi = Some(engine.dsp_validation.expected_abi);
        engine.settings.capture_endpoint_id = Some("fixture-mic".into());
        engine.settings.output_endpoint_id = Some("fixture-out".into());
        engine.settings.virtual_capture_endpoint_id = Some("fixture-virtual".into());
        engine.active_route = Some(xmic_engine_protocol::ActiveRoute {
            render_endpoint_id: Some("fixture-render".into()),
            capture_endpoint_id: Some("fixture-mic".into()),
            output_endpoint_id: "fixture-out".into(),
        });
        engine.metrics.processed_blocks = 12000;
        engine.metrics.render_peak_dbfs = Some(-14.);
        engine.metrics.input_peak_dbfs = Some(-24.);
        engine.metrics.aec_output_peak_dbfs = Some(-48.);
        engine.metrics.output_peak_dbfs = Some(-30.);
        engine.metrics.vad_probability = Some(0.86);
        engine.metrics.vad_gate_open = Some(true);
        engine.metrics.nree_status = NreeStatus::ModelLoaded;
        engine.metrics.pipeline_latency_ms = 100.;
        engine.metrics.aec_echo_return_loss_enhancement_db = Some(18.);
        self.draft.replace(engine.settings.clone());
        self.telemetry = (0..72)
            .map(|i| {
                let phase = i as f32 * 0.23;
                (
                    (phase.sin() * 0.3 + 0.5).clamp(0., 1.),
                    phase.cos() * 8. + 20.,
                    i % 12 < 8,
                )
            })
            .collect();
        self.snapshot = Some(ApplicationSnapshot {
            diagnostics: json!({"mode":"standard","dataDirectory":"<fixture>/data","runtimeDirectory":"<fixture>/runtime","dspSource":"embedded","dspLibraryPath":"<fixture>/xmic_webrtc_dsp.dll","expectedDspAbi":2,"actualDspAbi":2}),
            engine,
            lifecycle: xmic_app_runtime::lifecycle::LifecycleStatus {
                launch_at_login: false,
                start_in_tray: false,
                start_engine_on_launch: false,
                session_available: true,
                last_error: None,
            },
            ui: self.ui,
            completed_command: 0,
            service_error: None,
            command_error: None,
            command_results: Default::default(),
            speech_notice_pending: false,
            updater: xmic_app_runtime::updater::UpdaterSnapshot::default(),
        });
        self.fixture_scenario();
        self.about_fixture_scenario();
        self.update_fixture_scenario();
    }
    pub fn fixture_view(&mut self, view: &str, stage: &str) {
        let index = match view {
            "routing" => 1,
            "processing" => 2,
            "about" => 3,
            _ => 0,
        };
        if ["aec", "rnnoise", "agc2", "vadGate", "limiter"].contains(&stage) {
            self.stage = stage.into();
        }
        self.about_visited = index == 3;
        self.pending_scroll = Some(index);
    }
    pub fn focus_root(&self, window: &mut Window) {
        self.focus.focus(window);
    }
    pub fn tray_presentation(&self) -> xmic_platform_windows::TrayPresentation {
        let english = self.ui.language == Language::English;
        let desired = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.engine.desired_enabled);
        let output = self
            .snapshot
            .as_ref()
            .map(|s| {
                self.tr(&format!(
                    "engineOutputs.{}",
                    serde_json::to_value(s.engine.output)
                        .unwrap()
                        .as_str()
                        .unwrap()
                ))
            })
            .unwrap_or_else(|| "…".into());
        xmic_platform_windows::TrayPresentation {
            show: if english { "Show XMic" } else { "显示 XMic" }.into(),
            toggle: if desired {
                if english {
                    "Stop processing"
                } else {
                    "停止处理"
                }
            } else if english {
                "Start processing"
            } else {
                "开启处理"
            }
            .into(),
            quit: if english { "Quit" } else { "退出" }.into(),
            tooltip: format!("XMic · {output}"),
            processed: self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.engine.output == xmic_engine_protocol::EngineOutput::Processed),
            toggle_enabled: self.pending.is_none()
                && self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.lifecycle.session_available),
        }
    }
    pub fn backend_failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = Some(error);
        self.pending = None;
        cx.notify();
    }
    pub fn warn_override(&mut self, cx: &mut Context<Self>) {
        self.override_warning = true;
        cx.notify();
    }
    fn tr(&self, key: &str) -> String {
        let lang = if self.ui.language == Language::English {
            "en"
        } else {
            "zh-CN"
        };
        let mut v = &self.dictionary[lang];
        for part in key.split('.') {
            v = &v[part];
        }
        v.as_str().unwrap_or(key).into()
    }
    fn dark(&self, window: &Window) -> bool {
        self.ui.theme.is_dark(matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ))
    }
    fn send(&mut self, command: ApplicationCommand, apply: bool) {
        #[cfg(test)]
        if let Some(fixture) = &mut self.widget_fixture {
            let id = fixture.dispatch(command);
            self.pending = Some((id, apply));
            self.error = None;
            return;
        }
        let result = self
            .service
            .lock()
            .unwrap()
            .as_ref()
            .ok_or_else(|| "Application is unavailable".to_owned())
            .and_then(|s| s.dispatch(command));
        match result {
            Ok(id) => {
                self.pending = Some((id, apply));
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
    pub fn tick(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.pending_scroll.is_none()
            && let Some(id) = self.pending_control_scroll.take()
            && let Some(bounds) = self.control_bounds.borrow().get(&id).copied()
        {
            let delta = self.scroll.bounds().origin.y + px(14.) - bounds.origin.y;
            let target = (self.scroll.offset().y + delta)
                .max(-self.scroll.max_offset().height)
                .min(px(0.));
            self.scroll.set_offset(point(px(0.), target));
        }
        if let Some(index) = self.pending_scroll {
            if index == 0 {
                self.scroll
                    .set_offset(point(px(0.), px((14. - self.layout.page_top).min(0.))));
                self.pending_scroll = None;
            } else if let Some(bounds) = self.scroll.bounds_for_item(index) {
                let target = (self.scroll.bounds().origin.y
                    + px(14. - self.layout.section_padding - 1.)
                    - bounds.origin.y)
                    .max(-self.scroll.max_offset().height)
                    .min(px(0.));
                self.scroll.set_offset(point(px(0.), target));
                self.pending_scroll = None;
            }
            if visible {
                cx.notify();
            }
        }
        if self.fixture {
            #[cfg(test)]
            if let Some(snapshot) = self
                .widget_fixture
                .as_mut()
                .and_then(|fixture| fixture.poll(self.snapshot.as_ref().expect("fixture snapshot")))
            {
                self.accept_service_snapshot(snapshot);
            }
            if self.pending_scroll.is_none()
                && self.scroll.max_offset().height > px(0.)
                && let Some(offset) = self.fixture_scroll.take()
            {
                self.scroll.set_offset(point(
                    px(0.),
                    (self.scroll.offset().y - px(offset)).max(-self.scroll.max_offset().height),
                ));
            }
            if !self.fixture_trace_frozen
                && let Some(snapshot) = &self.snapshot
            {
                self.trace
                    .observe(&snapshot.engine, self.started.elapsed().as_secs());
            }
            self.sync_updates(visible, cx);
            if visible {
                cx.notify();
            }
            return;
        }
        let (snapshot, failure) = {
            let mut guard = self.service.lock().unwrap();
            if let Some(service) = guard.as_mut() {
                let mut snapshot = service.snapshot();
                let failure = if service.is_finished() {
                    let error = service.shutdown().err();
                    if let Some(snapshot) = &mut snapshot {
                        snapshot.engine.transition_to_inactive(
                            EngineState::Degraded,
                            Some(xmic_engine_protocol::PrimaryReason::new(
                                xmic_engine_protocol::PrimaryReasonCode::HelperUnavailable,
                            )),
                        );
                    }
                    error
                } else {
                    None
                };
                (snapshot, failure)
            } else {
                (None, None)
            }
        };
        if let Some(error) = failure {
            self.error = Some(error);
            if visible {
                cx.notify();
            }
        }
        if let Some(snapshot) = snapshot {
            self.accept_service_snapshot(snapshot);
            if visible {
                cx.notify();
            }
        }
        self.sync_updates(visible, cx);
    }
    fn accept_service_snapshot(&mut self, snapshot: ApplicationSnapshot) {
        if self.snapshot.is_none() && self.pending.is_none() {
            self.ui = snapshot.ui;
        }
        if let Some((id, apply)) = self.pending
            && snapshot.completed_command >= id
        {
            self.error = snapshot.command_results.iter().find(|result|result.id==id)
                .map(|result|result.error.clone()).unwrap_or_else(||Some("The command result is no longer available; refresh the applied settings before retrying.".into()));
            if apply && self.error.is_none() {
                self.draft.replace(snapshot.engine.settings.clone());
            }
            self.ui = snapshot.ui;
            self.pending = None;
        }
        self.draft
            .accept_snapshot(snapshot.engine.settings.clone(), false);
        let m = &snapshot.engine.metrics;
        if snapshot.engine.session_active() {
            if self.last_blocks != Some(m.processed_blocks) {
                self.telemetry.push_back((
                    m.vad_probability.unwrap_or(0.),
                    m.aec_attenuation_db.unwrap_or(0.),
                    m.vad_gate_open.unwrap_or(false),
                ));
                if self.telemetry.len() > 72 {
                    self.telemetry.pop_front();
                }
                self.last_blocks = Some(m.processed_blocks);
            }
        } else {
            self.telemetry.clear();
            self.last_blocks = None;
        }
        let elapsed = self.started.elapsed().as_secs();
        self.trace.observe(&snapshot.engine, elapsed);
        self.snapshot = Some(snapshot);
    }
    fn settings_value(&self) -> Value {
        serde_json::to_value(self.draft.settings.clone().unwrap_or_default()).unwrap()
    }
    fn editable_path(&self, path: &str) -> bool {
        let Some(rest) = path.strip_prefix("/dsp/") else {
            return !matches!(path, "/followDefaultRender" | "/renderEndpointId")
                || self
                    .draft
                    .settings
                    .as_ref()
                    .is_some_and(|s| s.dsp.aec.enabled);
        };
        let Some((stage, key)) = rest.split_once('/') else {
            return false;
        };
        let Some(settings) = &self.draft.settings else {
            return false;
        };
        if key == "enabled" {
            return match stage {
                "rnnoise" => !settings.dsp.vad_gate.enabled,
                "vadGate" => settings.dsp.rnnoise.enabled,
                _ => true,
            };
        }
        match stage {
            "aec" => settings.dsp.aec.enabled,
            "rnnoise" => settings.dsp.rnnoise.enabled,
            "agc2" => settings.dsp.agc2.enabled,
            "vadGate" => settings.dsp.vad_gate.enabled,
            "limiter" => true,
            _ => false,
        }
    }
    fn set(&mut self, path: &str, value: Value) {
        if self.pending.is_some() || !self.editable_path(path) {
            return;
        }
        if matches!(
            path,
            "/followDefaultRender"
                | "/virtualDeviceMode"
                | "/outputEndpointId"
                | "/virtualCaptureEndpointId"
        ) {
            if let (Some(settings), Some(snapshot)) = (&mut self.draft.settings, &self.snapshot) {
                let endpoints = &snapshot.engine.endpoints;
                match path {
                    "/followDefaultRender" => route_presentation::select_follow_default(
                        settings,
                        endpoints,
                        value.as_bool().unwrap_or(true),
                    ),
                    "/virtualDeviceMode" => route_presentation::select_virtual_mode(
                        settings,
                        endpoints,
                        if value == "vbCable" {
                            xmic_engine_protocol::VirtualDeviceMode::VbCable
                        } else {
                            xmic_engine_protocol::VirtualDeviceMode::Custom
                        },
                    ),
                    "/virtualCaptureEndpointId" => route_presentation::select_custom_capture(
                        settings,
                        value.as_str().map(str::to_owned),
                    ),
                    _ => route_presentation::select_custom_render(
                        settings,
                        endpoints,
                        value.as_str().map(str::to_owned),
                    ),
                }
                self.draft.dirty = true;
                self.error = None;
            }
            return;
        }
        let mut settings = self.settings_value();
        if path == "/dsp/rnnoise/enabled"
            && value == false
            && settings["dsp"]["vadGate"]["enabled"] == true
        {
            self.error = Some(self.tr("views.monitor.rnnoiseRequiredByVad"));
            return;
        }
        if path == "/dsp/vadGate/enabled"
            && value == true
            && settings["dsp"]["rnnoise"]["enabled"] == false
        {
            self.error = Some(self.tr("views.monitor.vadRequiresRnnoise"));
            return;
        }
        if let Some(slot) = settings.pointer_mut(path) {
            *slot = if slot.as_u64().is_some() && value.as_f64().is_some() {
                json!(value.as_f64().unwrap().max(0.).round() as u64)
            } else {
                value
            };
        }
        if path == "/dsp/agc2/enabled"
            && settings["dsp"]["agc2"]["enabled"] == true
            && settings["dsp"]["agc2"]["adaptiveDigitalEnabled"] == false
            && settings["dsp"]["agc2"]["fixedGainDb"]
                .as_f64()
                .unwrap_or(0.)
                <= 0.
        {
            settings["dsp"]["agc2"]["adaptiveDigitalEnabled"] = json!(true);
        }
        match serde_json::from_value(settings) {
            Ok(settings) => {
                self.draft.settings = Some(settings);
                self.draft.dirty = true;
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn write_clipboard(&mut self, text: String, cx: &mut Context<Self>) {
        #[cfg(test)]
        if let Some(fixture) = &mut self.widget_fixture {
            fixture.clipboard.write(text);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
    fn read_clipboard(&mut self, cx: &mut Context<Self>) -> Option<String> {
        #[cfg(test)]
        if let Some(fixture) = &mut self.widget_fixture {
            return fixture.clipboard.read();
        }
        cx.read_from_clipboard().and_then(|item| item.text())
    }
    fn report(&self) -> String {
        let Some(s) = &self.snapshot else {
            return "XMic diagnostics pending".into();
        };
        xmic_app_runtime::debug_trace::redacted_application_report(
            &s.engine,
            &self.trace,
            &s.diagnostics,
        )
    }

    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.notice.is_some()
            && !matches!(
                action,
                Action::CloseNotice | Action::CopyNotice | Action::Notice(_)
            )
        {
            return;
        }
        if self.action_disabled(&action) {
            return;
        }
        if self.pending.is_some()
            && matches!(
                action,
                Action::Apply
                    | Action::Toggle
                    | Action::Discard
                    | Action::Ui(_)
                    | Action::Startup(_, _)
                    | Action::Trust(_)
                    | Action::RevokePair(_, _)
                    | Action::Edit(_)
                    | Action::Select(_)
                    | Action::Nudge(_, _)
                    | Action::Set(_, _)
                    | Action::Slider(_)
            )
        {
            return;
        }
        let path = match &action {
            Action::Set(path, _)
            | Action::Edit(path)
            | Action::Nudge(path, _)
            | Action::Select(path)
            | Action::Slider(path) => Some(path.as_str()),
            _ => None,
        };
        if path.is_some_and(|path| !self.editable_path(path)) {
            return;
        }
        if matches!(&action, Action::Set(path, value)
            if path == "/captureEndpointId"
                && self.popup.as_deref() == Some(path.as_str())
                && self.settings_value().pointer(path) == Some(value))
        {
            // A controlled select does not edit the draft when its value is unchanged.
            self.popup = None;
            self.popup_index = None;
            if let Some(focus) = self
                .focuses
                .borrow()
                .get(&SharedString::from("select-/captureEndpointId"))
            {
                focus.focus(window);
            }
            cx.notify();
            return;
        }
        if !matches!(
            action,
            Action::Edit(_) | Action::Discard | Action::Copy | Action::CopyNotice
        ) {
            self.commit_edit();
        }
        match action {
            Action::Quit => self.quitting = true,
            Action::Set(path, value) => {
                let return_to_select = self.popup.as_deref() == Some(&path);
                self.set(&path, value);
                self.popup = None;
                self.popup_index = None;
                if return_to_select
                    && let Some(focus) = self
                        .focuses
                        .borrow()
                        .get(&SharedString::from(format!("select-{path}")))
                {
                    focus.focus(window);
                }
            }
            Action::Select(path) => {
                self.popup = if self.popup.as_ref() == Some(&path) {
                    None
                } else {
                    self.popup_scroll.set_offset(Point::default());
                    Some(path)
                };
                self.popup_index = None;
            }
            Action::OpenStage(stage) => {
                self.stage = stage;
                self.pending_scroll = Some(2);
            }
            Action::Stage(stage) => self.stage = stage,
            Action::Apply => {
                self.commit_edit();
                if let Some(settings) = &self.draft.settings {
                    match settings.validate() {
                        Ok(()) => {
                            self.send(ApplicationCommand::Apply(Box::new(settings.clone())), true)
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            }
            Action::Discard => {
                if let Some(s) = &self.snapshot {
                    self.draft.replace(s.engine.settings.clone());
                }
                self.editing = None;
                self.error = None;
            }
            Action::Toggle => {
                if self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| !s.engine.desired_enabled)
                    && let Some(issue) = self.configuration_issue()
                {
                    self.act(
                        Action::FocusRoute(self.configuration_target(&issue)),
                        window,
                        cx,
                    );
                    return;
                }
                if let Some(s) = &self.snapshot {
                    if s.engine.desired_enabled {
                        self.send(ApplicationCommand::Stop, false);
                    } else {
                        self.send(ApplicationCommand::Start, false);
                    }
                }
            }
            Action::Ui(ui) => {
                self.ui = ui;
                if self.fixture {
                    if let Some(snapshot) = &mut self.snapshot {
                        snapshot.ui = ui;
                    }
                } else {
                    self.send(ApplicationCommand::SetUiPreferences(ui), false);
                }
            }
            Action::Startup(option, value) => {
                if let Some(s) = &self.snapshot {
                    let c = match option {
                        StartupOption::LaunchAtLogin => ApplicationCommand::SetLaunchAtLogin(value),
                        StartupOption::StartInTray => ApplicationCommand::SetStartupPreferences {
                            start_in_tray: value,
                            start_engine_on_launch: s.lifecycle.start_engine_on_launch,
                        },
                        StartupOption::StartEngineOnLaunch => {
                            ApplicationCommand::SetStartupPreferences {
                                start_in_tray: s.lifecycle.start_in_tray,
                                start_engine_on_launch: value,
                            }
                        }
                    };
                    self.send(c, false);
                }
            }
            Action::Trust(add) => {
                if let (Some(settings), Some(s)) = (&mut self.draft.settings, &self.snapshot)
                    && let (Some(render_id), Some(capture_id)) = (
                        &settings.output_endpoint_id,
                        &settings.virtual_capture_endpoint_id,
                    )
                {
                    if add {
                        let render = s.engine.endpoints.iter().find(|e| &e.id == render_id);
                        let capture = s.engine.endpoints.iter().find(|e| &e.id == capture_id);
                        if let (Some(r), Some(c)) = (render, capture) {
                            settings.trusted_virtual_audio_pairs.retain(|p| {
                                p.render_endpoint_id != r.id || p.capture_endpoint_id != c.id
                            });
                            settings
                                .trusted_virtual_audio_pairs
                                .push(TrustedVirtualAudioPair {
                                    render_endpoint_id: r.id.clone(),
                                    capture_endpoint_id: c.id.clone(),
                                    render_name: r.friendly_name.clone(),
                                    capture_name: c.friendly_name.clone(),
                                });
                            let overflow = settings
                                .trusted_virtual_audio_pairs
                                .len()
                                .saturating_sub(32);
                            settings.trusted_virtual_audio_pairs.drain(..overflow);
                            self.draft.dirty = true;
                        }
                    } else {
                        settings.trusted_virtual_audio_pairs.retain(|p| {
                            &p.render_endpoint_id != render_id
                                || &p.capture_endpoint_id != capture_id
                        });
                        self.draft.dirty = true;
                    }
                }
            }
            Action::RevokePair(render, capture) => {
                if let Some(settings) = &mut self.draft.settings {
                    settings.trusted_virtual_audio_pairs.retain(|p| {
                        p.render_endpoint_id != render || p.capture_endpoint_id != capture
                    });
                    self.draft.dirty = true;
                }
            }
            Action::ExpandDiagnostics => self.diagnostics_expanded = !self.diagnostics_expanded,
            Action::Debug => {
                self.fixture_trace_frozen = false;
                if !self.trace.enabled && self.trace.samples.is_empty() {
                    self.started = Instant::now();
                }
                self.trace.enabled = !self.trace.enabled;
            }
            Action::ClearDebug => {
                self.fixture_trace_frozen = false;
                self.trace.clear();
                self.started = Instant::now();
            }
            Action::Copy => {
                self.about_action_error = None;
                self.write_clipboard(self.report(), cx);
                self.copied = Some(("copy".into(), Instant::now()));
            }
            Action::CopyDevices => {
                if let Some(s) = &self.snapshot {
                    self.write_clipboard(
                        xmic_app_runtime::debug_trace::device_report_with_context(
                            &s.engine,
                            self.draft.settings.as_ref().unwrap_or(&s.engine.settings),
                            self.configuration_issue().as_ref(),
                            self.error.is_some(),
                            s.lifecycle.last_error.is_some(),
                        ),
                        cx,
                    );
                    self.copied = Some(("copy-devices".into(), Instant::now()));
                }
            }
            Action::Notice(id) => {
                let return_focus = if self.notice.is_none() {
                    self.focuses
                        .borrow()
                        .values()
                        .find(|focus| focus.is_focused(window))
                        .cloned()
                } else {
                    self.notice_return_focus.clone()
                };
                self.load_notice(id);
                if return_focus.is_some() {
                    self.notice_return_focus = return_focus;
                }
                self.focus.focus(window);
            }
            Action::CloseNotice => {
                self.notice = None;
                self.notice_rows = Arc::new(Vec::new());
                self.notice_list.reset(0);
                self.notice_selection = NoticeSelection::default();
                self.notice_reveal = None;
                self.notice_layouts.borrow_mut().invalidate();
                self.notice_needs_focus = false;
                if let Some(focus) = self.notice_return_focus.take() {
                    focus.focus(window);
                }
            }
            Action::CopyNotice => {
                if let Some((_, text)) = &self.notice {
                    self.write_clipboard(text.clone(), cx);
                    self.copied = Some(("notice-copy".into(), Instant::now()));
                }
            }
            Action::AboutLink(url) => {
                self.about_action_error = crate::shell::open_link(url).err();
            }
            Action::Link(url) => {
                if let Err(e) = crate::shell::open_link(url) {
                    self.error = Some(e);
                }
            }
            Action::Edit(path) => {
                self.commit_edit();
                let raw = self
                    .settings_value()
                    .pointer(&path)
                    .and_then(Value::as_f64)
                    .unwrap_or(0.);
                let displayed = self
                    .numbers
                    .iter()
                    .find(|s| s.path == path)
                    .map(|s| s.display_value(raw))
                    .unwrap_or(raw);
                self.editing = Some(NumericEdit::new(
                    path.clone(),
                    format_numeric_value(displayed),
                ));
                if let Some(focus) = self
                    .focuses
                    .borrow()
                    .get(&SharedString::from(format!("number{path}")))
                {
                    focus.focus(window);
                }
            }
            Action::Nudge(path, delta) => {
                self.commit_edit();
                if let Some(spec) = self.numbers.iter().find(|s| s.path == path) {
                    let min = spec.minimum;
                    let max = spec.upper_bound(&self.settings_value());
                    let value = (self
                        .settings_value()
                        .pointer(&path)
                        .and_then(Value::as_f64)
                        .unwrap_or(0.)
                        + delta)
                        .clamp(min, max);
                    self.set(&path, json!((value * 1000.).round() / 1000.));
                }
            }
            Action::Nav(index) => {
                self.about_visited |= index == 3;
                self.pending_scroll = Some(index);
                self.popup = None;
            }
            Action::Help(id) => {
                self.help = if self.help.as_ref() == Some(&id) {
                    None
                } else {
                    Some(id)
                };
            }
            Action::Slider(_) => {}
            Action::FocusRoute(id) => {
                self.pending_scroll = Some(1);
                self.pending_control_scroll = Some(id.clone().into());
                self.popup = None;
                if let Some(focus) = self.focuses.borrow().get(&SharedString::from(id)) {
                    focus.focus(window);
                }
            }
            Action::Refresh => self.send(ApplicationCommand::Refresh, false),
            Action::ExpandTrusted => self.trusted_expanded = !self.trusted_expanded,
            action @ (Action::UpdateCheck
            | Action::UpdateCancel
            | Action::UpdateAdvanced
            | Action::UpdateStartup(_)
            | Action::UpdateSaveAddress(_)
            | Action::UpdateResetAddress(_)
            | Action::UpdateProxyMode(_)
            | Action::UpdateSaveProxy
            | Action::UpdateDownload
            | Action::UpdateOfficialDownload
            | Action::UpdatePause
            | Action::UpdateResume
            | Action::UpdateDiscard
            | Action::UpdateAcknowledgeNotice
            | Action::UpdateInstall
            | Action::UpdateDismiss) => self.update_action(action, cx),
            Action::DismissOverride => self.override_warning = false,
        }
        cx.notify();
    }
    fn begin_numeric_selection(
        &mut self,
        path: String,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notice.is_some() || self.action_disabled(&Action::Edit(path.clone())) {
            return;
        }
        if self.editing.as_ref().is_none_or(|edit| edit.path != path) {
            self.act(Action::Edit(path.clone()), window, cx);
        }
        if let Some(edit) = self.editing.as_mut().filter(|edit| edit.path == path)
            && let Some(index) =
                self.numeric_layouts.borrow().get(&path).and_then(|layout| {
                    layout.index_for_position(&edit.display_text(), event.position)
                })
        {
            let index = edit.committed_index_for_display_byte(index);
            edit.begin_selection(index, event.modifiers.shift);
            cx.notify();
        }
    }
    fn stop_numeric_selection(&mut self) -> bool {
        if let Some(edit) = &mut self.editing
            && edit.is_selecting()
        {
            edit.end_selection();
            return true;
        }
        false
    }
    fn drag_numeric_selection(&mut self, position: Point<Pixels>, window: &Window) -> bool {
        let Some(edit) = self.editing.as_ref().filter(|edit| edit.is_selecting()) else {
            return false;
        };
        let focused = self
            .focuses
            .borrow()
            .get(&SharedString::from(format!("number{}", edit.path)))
            .is_some_and(|focus| focus.is_focused(window));
        let index = (focused
            && window.is_window_active()
            && self.notice.is_none()
            && !self.action_disabled(&Action::Edit(edit.path.clone())))
        .then(|| {
            self.numeric_layouts
                .borrow()
                .get(&edit.path)
                .and_then(|layout| layout.index_for_position(&edit.text, position))
        })
        .flatten();
        if let (Some(edit), Some(index)) = (&mut self.editing, index) {
            edit.drag_selection(index);
            true
        } else {
            self.stop_numeric_selection()
        }
    }
    fn commit_edit(&mut self) {
        if let Some(edit) = self.editing.take()
            && let Ok(value) = edit.text.parse::<f64>()
            && value.is_finite()
        {
            let path = edit.path;
            let spec = self.numbers.iter().find(|s| s.path == path);
            let min = spec.map(|s| s.minimum).unwrap_or(-100.);
            let max = spec
                .map(|s| s.upper_bound(&self.settings_value()))
                .unwrap_or(50.);
            let value = spec.map(|s| s.stored_value(value)).unwrap_or(value);
            self.set(&path, json!(value.clamp(min, max)));
        }
    }
    fn eyebrow(&self, text: String, color: u32, mono: bool, line_height: f32) -> AnyElement {
        // GPUI has no letter-spacing style; keep the historical .06em spacing explicitly.
        div()
            .flex()
            .gap(px(0.66))
            .text_size(px(11.))
            .line_height(px(line_height))
            .font_weight(FontWeight(700.))
            .text_color(rgb(color))
            .when(mono, |label| label.font_family(MONO_FONT))
            .children(text.chars().map(|ch| {
                div()
                    .flex_none()
                    .child(fixture_evidence::text(ch.to_string()))
            }))
            .into_any_element()
    }
    fn icon(&self, name: &str, size: f32, color: u32) -> fixture_evidence::Icon {
        fixture_evidence::icon(name, size, color)
    }
    fn action_disabled(&self, action: &Action) -> bool {
        let update_mutation = matches!(
            action,
            Action::UpdateCheck
                | Action::UpdateCancel
                | Action::UpdateStartup(_)
                | Action::UpdateSaveAddress(_)
                | Action::UpdateResetAddress(_)
                | Action::UpdateProxyMode(_)
                | Action::UpdateSaveProxy
                | Action::UpdateDownload
                | Action::UpdateOfficialDownload
                | Action::UpdatePause
                | Action::UpdateResume
                | Action::UpdateDiscard
                | Action::UpdateAcknowledgeNotice
                | Action::UpdateInstall
        );
        if update_mutation && (self.updater_pending.is_some() || self.snapshot.is_none()) {
            return true;
        }
        let task_phase = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.updater.transfer.task.as_ref())
            .map(|task| task.phase);
        if (matches!(
            action,
            Action::UpdateDownload | Action::UpdateOfficialDownload
        ) && matches!(
            task_phase,
            Some(
                xmic_app_runtime::update_task::TransferPhase::Downloading
                    | xmic_app_runtime::update_task::TransferPhase::Inspecting
                    | xmic_app_runtime::update_task::TransferPhase::Installing
                    | xmic_app_runtime::update_task::TransferPhase::Ready
            )
        )) || matches!(action, Action::UpdateOfficialDownload)
            && self.available_update().is_none()
            || matches!(action, Action::UpdatePause)
                && !matches!(
                    task_phase,
                    Some(
                        xmic_app_runtime::update_task::TransferPhase::Downloading
                            | xmic_app_runtime::update_task::TransferPhase::Inspecting
                    )
                )
            || matches!(action, Action::UpdateResume)
                && !matches!(
                    task_phase,
                    Some(
                        xmic_app_runtime::update_task::TransferPhase::Paused
                            | xmic_app_runtime::update_task::TransferPhase::Failed
                    )
                )
            || matches!(action, Action::UpdateInstall)
                && task_phase != Some(xmic_app_runtime::update_task::TransferPhase::Ready)
            || matches!(action, Action::UpdateDiscard)
                && matches!(
                    task_phase,
                    None | Some(
                        xmic_app_runtime::update_task::TransferPhase::Downloading
                            | xmic_app_runtime::update_task::TransferPhase::Inspecting
                            | xmic_app_runtime::update_task::TransferPhase::Installing
                    )
                )
        {
            return true;
        }
        let checking = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.updater.check.in_flight);
        if matches!(action, Action::UpdateCheck) && checking
            || matches!(action, Action::UpdateCancel) && !checking
        {
            return true;
        }
        let data_path = match action {
            Action::Set(path, _)
            | Action::Select(path)
            | Action::Edit(path)
            | Action::Nudge(path, _)
            | Action::Slider(path) => Some(path.as_str()),
            _ => None,
        };
        let mutation = matches!(
            action,
            Action::Apply
                | Action::Refresh
                | Action::Toggle
                | Action::Discard
                | Action::Ui(_)
                | Action::Startup(_, _)
                | Action::Trust(_)
                | Action::RevokePair(_, _)
                | Action::Set(_, _)
                | Action::Select(_)
                | Action::Edit(_)
                | Action::Nudge(_, _)
                | Action::Slider(_)
        );
        self.pending.is_some() && mutation
            || matches!(action, Action::Copy)
                && (!self.about_visited
                    || self
                        .snapshot
                        .as_ref()
                        .is_none_or(|s| !s.diagnostics.is_object()))
            || matches!(action, Action::CopyNotice) && self.notice_error
            || data_path.is_some_and(|path| !self.editable_path(path))
            || matches!(
                action,
                Action::Set(path, value)
                    if path == "/dsp/agc2/adaptiveDigitalEnabled"
                        && value == &Value::Bool(false)
                        && self.draft.settings.as_ref().is_some_and(|settings| {
                            settings.dsp.agc2.adaptive_digital_enabled
                                && settings.dsp.agc2.fixed_gain_db <= 0.
                        })
            )
            || matches!(action, Action::Set(path, value) if self.select_option_disabled(path, value))
            || matches!(action, Action::Set(path, value) if path == "/virtualDeviceMode" && value == "vbCable" && self.snapshot.as_ref().is_none_or(|s| xmic_app_runtime::route_validation::standard_vb_cable_pair(&s.engine.endpoints).is_none()))
            || matches!(action, Action::Trust(_))
                && self.draft.settings.as_ref().is_none_or(|s| {
                    s.output_endpoint_id.is_none() || s.virtual_capture_endpoint_id.is_none()
                })
            || matches!(
                action,
                Action::Startup(StartupOption::StartEngineOnLaunch, true)
            ) && (self.configuration_issue().is_some() || self.settings_reset_pending())
            || matches!(action, Action::Startup(_, _)) && self.snapshot.is_none()
            || matches!(action, Action::Toggle)
                && self.snapshot.as_ref().is_none_or(|s| {
                    !s.lifecycle.session_available
                        || (!s.engine.desired_enabled
                            && (self.draft.dirty || self.settings_reset_pending()))
                })
    }
    fn control(
        &self,
        id: impl Into<SharedString>,
        action: Action,
        p: Palette,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let disabled = self.action_disabled(&action);
        let focus = self
            .focuses
            .borrow_mut()
            .entry(id.clone())
            .or_insert_with(|| cx.focus_handle())
            .clone()
            .tab_stop(!disabled && (self.notice.is_none() || id.as_ref().starts_with("notice-")));
        let measured = self.control_bounds.clone();
        let measured_id = id.clone();
        let evidence_id = id.clone();
        let evidence = match &action {
            Action::Set(path, value) => {
                json!({"path":path,"value":value,"current":self.settings_value().pointer(path),"selected":self.settings_value().pointer(path)==Some(value)})
            }
            Action::Select(path) | Action::Edit(path) | Action::Slider(path) => {
                json!({"path":path,"current":self.settings_value().pointer(path)})
            }
            Action::Stage(stage) => json!({"stage":stage,"selected":self.stage==*stage}),
            _ => Value::Null,
        };
        let mouse_focus = focus.clone();
        let mouse_action = action.clone();
        div()
            .id(id)
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| {
                        measured.borrow_mut().insert(measured_id.clone(), bounds);
                    },
                    move |bounds, _, window, _| {
                        fixture_evidence::control(
                            &evidence_id,
                            disabled,
                            evidence.clone(),
                            bounds,
                            window,
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
            .track_focus(&focus)
            .when(self.fixture, |control| {
                control
                    .capture_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                        let focus = s
                            .focuses
                            .borrow()
                            .iter()
                            .find(|(_, focus)| focus.is_focused(w))
                            .map(|(id, _)| id.to_string());
                        fixture_evidence::key("Down", &event.keystroke, focus);
                        cx.notify();
                    }))
                    .capture_key_up(cx.listener(|s, event: &gpui::KeyUpEvent, w, cx| {
                        let focus = s
                            .focuses
                            .borrow()
                            .iter()
                            .find(|(_, focus)| focus.is_focused(w))
                            .map(|(id, _)| id.to_string());
                        fixture_evidence::key("Up", &event.keystroke, focus);
                        cx.notify();
                    }))
            })
            .opacity(if disabled { 0.45 } else { 1. })
            .text_size(px(13.))
            .line_height(px(18.))
            .cursor(if disabled {
                CursorStyle::OperationNotAllowed
            } else {
                CursorStyle::PointingHand
            })
            .focus(move |style| {
                style.shadow(vec![
                    BoxShadow {
                        color: rgb(p.bg).into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                    },
                    BoxShadow {
                        color: rgb(p.accent).into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(4.),
                    },
                ])
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, event: &MouseDownEvent, window, cx| {
                    if !disabled {
                        mouse_focus.focus(window);
                        if let Action::Edit(path) = &mouse_action {
                            s.begin_numeric_selection(path.clone(), event, window, cx);
                        }
                    }
                }),
            )
            .on_click(cx.listener(move |s, event: &ClickEvent, window, cx| {
                if !disabled {
                    if matches!(&action, Action::Edit(_))
                        || (matches!(&action, Action::Select(_))
                            && matches!(event, ClickEvent::Keyboard(_)))
                    {
                        return;
                    }
                    s.act(action.clone(), window, cx);
                }
            }))
    }
    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: Action,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = id.into();
        let label = label.into();
        let checked = match &action {
            Action::Set(_, Value::Bool(next))
            | Action::Startup(_, next)
            | Action::UpdateStartup(next) => Some(!next),
            _ => None,
        };
        if let Some(checked) = checked {
            return self
                .control(id, action, p, cx)
                .min_h(px(18.))
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(rgb(p.secondary))
                .child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(31.))
                        .h(px(17.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(rgb(if checked { p.accent } else { p.line_strong }))
                        .bg(rgb(if checked { p.switch_on } else { p.raised }))
                        .child(
                            div()
                                .absolute()
                                .left(px(if checked { 16. } else { 2. }))
                                .top(px(2.))
                                .size(px(11.))
                                .rounded_full()
                                .bg(rgb(if checked { 0xffffff } else { p.muted })),
                        ),
                )
                .child(
                    label
                        .as_ref()
                        .trim_start_matches(['●', '○', ' '])
                        .to_owned(),
                )
                .into_any_element();
        }
        let show_copied = self.copied.as_ref().is_some_and(|(target, time)| {
            target == id.as_ref() && time.elapsed().as_secs_f32() < 1.6
        });
        let icon = match id.as_ref() {
            "apply" => Some("save"),
            "discard" => Some("rotate-ccw"),
            "copy" | "copy-devices" | "notice-copy" => {
                Some(if show_copied { "check" } else { "copy" })
            }
            "notice-close" => Some("x"),
            "project" | "cable" => Some("external-link"),
            _ => None,
        };
        let copy_label = if id.as_ref() == "copy-devices" {
            self.tr("routing.diagnosticsCopied")
        } else {
            self.tr("about.copied")
        };
        let disabled = self.action_disabled(&action);
        let accent = id.as_ref() == "apply";
        let icon_only = id.as_ref() == "notice-close";
        let mut button = self
            .control(id.clone(), action, p, cx)
            .h(px(if icon_only { 29. } else { 34. }))
            .flex_none()
            .px(px(if icon_only { 0. } else { 12. }))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if accent { p.accent } else { p.line_strong }))
            .bg(rgb(if accent {
                p.accent
            } else if id.as_ref() == "discard" {
                p.surface
            } else {
                p.raised
            }))
            .text_color(rgb(if accent { p.accent_ink } else { p.text }))
            .font_weight(FontWeight(650.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.));
        button = button.when(!disabled, |button| {
            button.hover(move |style| {
                style
                    .border_color(rgb(if accent {
                        p.accent_strong
                    } else {
                        p.accent_border
                    }))
                    .bg(rgb(if accent { p.accent_strong } else { p.strong }))
            })
        });
        if icon_only {
            button = button.w(px(29.));
        }
        if let Some(name) = icon {
            button = button.child(self.icon(
                name,
                if icon_only { 14. } else { 15. },
                if accent { p.accent_ink } else { p.muted },
            ));
        }
        if !icon_only {
            button = button.child(if show_copied {
                SharedString::from(copy_label)
            } else {
                label
            });
        }
        button.into_any_element()
    }
    fn toggle(&self, path: &str, label: String, p: Palette, cx: &Context<Self>) -> AnyElement {
        let checked = self
            .settings_value()
            .pointer(path)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let help = match path {
            "/dsp/aec/highPassFilterEnabled" => Some("dsp.aec.highPassHelp".into()),
            "/dsp/aec/nreeEnabled" => Some("dsp.aec.nreeHelp".into()),
            "/dsp/agc2/adaptiveDigitalEnabled" => Some("dsp.agc2.adaptiveHelp".into()),
            "/followDefaultRender" => Some("routing.followDefaultRenderHelp".into()),
            _ => path
                .strip_prefix("/dsp/")
                .and_then(|path| path.strip_suffix("/enabled"))
                .map(|stage| {
                    format!(
                        "dsp.{}.enabledHelp",
                        if stage == "vadGate" { "vad" } else { stage }
                    )
                }),
        };
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(self.button(
                format!("toggle-{path}"),
                label,
                Action::Set(path.into(), json!(!checked)),
                p,
                cx,
            ))
            .children(help.map(|key| self.help_tip(path, self.tr(&key), p, cx)))
            .into_any_element()
    }
    fn select_option_disabled(&self, path: &str, value: &Value) -> bool {
        if path != "/captureEndpointId" || !value.is_null() {
            return false;
        }
        let (Some(settings), Some(snapshot)) = (&self.draft.settings, &self.snapshot) else {
            return true;
        };
        let mut settings = settings.clone();
        settings.capture_endpoint_id = None;
        matches!(
            xmic_app_runtime::route_validation::configuration_issue(
                &settings,
                &snapshot.engine.endpoints
            ),
            Some(xmic_engine_protocol::ConfigurationIssue::PhysicalCaptureRequired { .. })
        )
    }
    fn select(
        &self,
        path: &str,
        label: String,
        options: Vec<(Value, String)>,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let current = self
            .settings_value()
            .pointer(path)
            .cloned()
            .unwrap_or(Value::Null);
        let selected = options
            .iter()
            .position(|(value, _)| value == &current)
            .unwrap_or(0);
        let text = options
            .iter()
            .find(|(value, _)| value == &current)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| self.tr("status.endpointUnavailable"));
        let open = self.popup.as_deref() == Some(path);
        let capture_endpoint = path == "/captureEndpointId";
        let dark_capture_popup = capture_endpoint && p.dark;
        let disabled = self.action_disabled(&Action::Select(path.into()));
        let invalid = match self.configuration_issue() {
            Some(xmic_engine_protocol::ConfigurationIssue::PhysicalCaptureRequired { .. }) => {
                path == "/captureEndpointId"
            }
            Some(xmic_engine_protocol::ConfigurationIssue::VirtualDeviceRequired {
                reason: xmic_engine_protocol::VirtualDeviceIssueReason::CustomPairIncomplete,
            }) => matches!(path, "/outputEndpointId" | "/virtualCaptureEndpointId"),
            _ => false,
        };
        let keyboard_options = options.clone();
        let keyboard_path = path.to_owned();
        let help_key = match path {
            "/renderEndpointId" => "routing.renderReferenceHelp",
            "/captureEndpointId" => "routing.captureInputHelp",
            "/captureChannel" => "routing.captureChannelHelp",
            "/virtualDeviceMode" => "routing.virtualDeviceModeHelp",
            "/outputEndpointId" => "routing.customVirtualRenderHelp",
            "/virtualCaptureEndpointId" => "routing.customVirtualCaptureHelp",
            "/degradedOutput" => "routing.degradedOutputHelp",
            _ => "",
        };
        let field = div().min_w_0().flex().flex_col().gap(px(6.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(13.))
                .line_height(px(17.))
                .text_color(rgb(p.muted))
                .child(fixture_evidence::text(label))
                .children(
                    (!help_key.is_empty()).then(|| self.help_tip(path, self.tr(help_key), p, cx)),
                ),
        );
        let trigger = self
            .control(format!("select-{path}"), Action::Select(path.into()), p, cx)
            .h(px(36.))
            .w_full()
            .pl(px(10.))
            .pr(px(9.))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if invalid {
                p.notice_colors(NoticeTone::Danger).1
            } else if open {
                p.accent
            } else {
                p.line_strong
            }))
            .bg(rgb(p.bg))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    // Match the measured vertical center of the legacy 36px select caption.
                    .relative()
                    .top(px(2.))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(fixture_evidence::text(text.clone())),
            )
            .child(self.icon("chevron-down", 15., p.muted))
            .when(capture_endpoint && open, |trigger| {
                // The legacy select has a 2px outline, 2px outside its 1px border.
                trigger.focus(|style| style.shadow_none()).child(
                    div()
                        .absolute()
                        .inset(px(-5.))
                        .rounded(px(11.))
                        .border_2()
                        .border_color(rgb(p.accent)),
                )
            })
            .tooltip(move |_, cx| {
                cx.new(|_| HelpTooltip {
                    text: text.clone().into(),
                    p,
                })
                .into()
            })
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
                if disabled || keyboard_options.is_empty() {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let is_open = s.popup.as_deref() == Some(&keyboard_path);
                let index = s
                    .popup_index
                    .filter(|&index| is_open && index < keyboard_options.len())
                    .unwrap_or(selected);
                if matches!(key, "up" | "down" | "home" | "end") {
                    let enabled = |index: usize| {
                        !s.action_disabled(&Action::Set(
                            keyboard_path.clone(),
                            keyboard_options[index].0.clone(),
                        ))
                    };
                    let index = match key {
                        "home" => (0..keyboard_options.len())
                            .find(|i| enabled(*i))
                            .unwrap_or(index),
                        "end" => (0..keyboard_options.len())
                            .rev()
                            .find(|i| enabled(*i))
                            .unwrap_or(index),
                        "up" => (0..index).rev().find(|i| enabled(*i)).unwrap_or(index),
                        _ => (index + 1..keyboard_options.len())
                            .find(|i| enabled(*i))
                            .unwrap_or(index),
                    };
                    if !is_open {
                        s.popup_scroll.set_offset(Point::default());
                    }
                    s.popup_index = Some(index);
                    s.popup_scroll.scroll_to_item(index);
                    s.popup = Some(keyboard_path.clone());
                } else if matches!(key, "enter" | "space") {
                    // GPUI dispatches the matching click on key-up. This handler owns
                    // select navigation and activation, so suppress that second click.
                    window.prevent_default();
                    if is_open {
                        s.act(
                            Action::Set(keyboard_path.clone(), keyboard_options[index].0.clone()),
                            window,
                            cx,
                        );
                    } else {
                        s.popup = Some(keyboard_path.clone());
                        s.popup_index = Some(selected);
                        s.popup_scroll.set_offset(Point::default());
                        s.popup_scroll.scroll_to_item(selected);
                    }
                } else if key == "escape" {
                    s.popup = None;
                    s.popup_index = None;
                } else {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let mut trigger_box = div().relative().child(trigger);
        if open && !options.is_empty() {
            let count = options.len();
            let index = self
                .popup_index
                .filter(|&index| index < count)
                .unwrap_or(selected);
            let popup_path = path.to_owned();
            let workspace = cx.weak_entity();
            let popup = div()
                .id(SharedString::from(format!("select-popup-{path}")))
                .overflow_y_scroll()
                .track_scroll(&self.popup_scroll)
                .occlude()
                .bg(rgb(p.raised))
                .border_1()
                // The original dark endpoint list has square, unshadowed popup chrome.
                .when(dark_capture_popup, |popup| {
                    popup.border_color(rgb(0x616161))
                })
                .when(!dark_capture_popup, |popup| {
                    popup
                        .border_color(rgb(p.line_strong))
                        .rounded(px(7.))
                        .shadow(vec![p.popover_shadow()])
                })
                .flex()
                .flex_col()
                .children(options.into_iter().enumerate().map(|(i, (value, label))| {
                    let action = Action::Set(path.into(), value);
                    let enabled = !self.action_disabled(&action);
                    let highlighted = index == i && enabled;
                    self.control(format!("choice-{path}-{i}"), action, p, cx)
                        .when(!enabled, |row| {
                            // Suppress GPUI's automatic tracked focus on disabled rows.
                            row.on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default();
                            })
                        })
                        .h(select_popup::ROW_HEIGHT)
                        .flex_none()
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .when(highlighted, |row| {
                            if dark_capture_popup {
                                row.bg(rgb(0xc3c3c3)).text_color(rgb(0x101010))
                            } else {
                                row.bg(rgb(p.strong))
                            }
                        })
                        .when(enabled && !(dark_capture_popup && highlighted), |row| {
                            row.hover(|style| style.bg(rgb(p.strong)))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(fixture_evidence::text(label)),
                        )
                }));
            trigger_box = trigger_box.child(
                canvas(
                    move |trigger, window, cx| {
                        let Some(bounds) = select_popup::bounds(
                            trigger,
                            window.viewport_size(),
                            count,
                            capture_endpoint,
                        ) else {
                            return;
                        };
                        let mut popup = popup
                            .w(bounds.size.width)
                            .h(bounds.size.height)
                            .on_mouse_down_out(move |event, _, cx| {
                                if !trigger.contains(&event.position) {
                                    let _ = workspace.update(cx, |s, cx| {
                                        if s.popup.as_deref() == Some(popup_path.as_str()) {
                                            s.popup = None;
                                            s.popup_index = None;
                                            cx.notify();
                                        }
                                    });
                                }
                            })
                            .into_any_element();
                        // Layout at the measured trigger width without affecting the field layout.
                        popup.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                        window.defer_draw(popup, bounds.origin, 10);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        field.child(trigger_box).into_any_element()
    }
    fn help_tip(&self, id: &str, text: String, p: Palette, cx: &Context<Self>) -> AnyElement {
        let id = SharedString::from(format!("help-{id}"));
        let hover_id = id.clone();
        let is_aec_enabled_help = id.as_ref() == "help-/dsp/aec/enabled";
        let is_active_aec_help = is_aec_enabled_help && self.help.as_deref() == Some(id.as_ref());
        let icon_color = if is_active_aec_help {
            p.accent
        } else {
            p.muted
        };
        let mut help = self
            .control(id.clone(), Action::Help(id.to_string()), p, cx)
            .relative()
            .size(px(18.))
            .flex_none()
            .rounded_full()
            .text_color(rgb(p.muted))
            .flex()
            .items_center()
            .justify_center()
            .hover(|style| style.bg(rgba(p.nav_active_bg)).text_color(rgb(p.accent)))
            .child(self.icon("circle-help", 14., icon_color))
            .on_hover(cx.listener(move |s, hovered, window, cx| {
                if *hovered {
                    s.help = Some(hover_id.to_string());
                } else if s.help.as_deref() == Some(&hover_id)
                    && !s
                        .focuses
                        .borrow()
                        .get(&hover_id)
                        .is_some_and(|focus| focus.is_focused(window))
                {
                    s.help = None;
                }
                cx.notify();
            }));
        if self.help.as_deref() == Some(&id) {
            let bubble = div()
                .w(px(260.))
                .px(px(10.))
                .py(px(9.))
                .border_1()
                .border_color(rgb(p.line_strong))
                .rounded(px(6.))
                .bg(rgb(p.popover))
                .shadow(vec![p.popover_shadow()])
                .text_color(rgb(p.text))
                .text_size(px(12.))
                .line_height(px(17.))
                .when(is_aec_enabled_help, |bubble| {
                    bubble.font_weight(FontWeight(400.))
                })
                .child(fixture_evidence::text(text));
            if id.as_ref() == "help-/dsp/aec/enabled" {
                help = help.child(
                    canvas(
                        move |trigger, window, cx| {
                            let viewport = window.viewport_size();
                            let Some(available) =
                                aec_help_bounds(trigger, viewport, size(px(260.), Pixels::MAX))
                            else {
                                return;
                            };
                            let mut bubble = bubble
                                .id("aec-enabled-help-bubble")
                                .w(available.size.width)
                                .max_h(available.size.height)
                                .overflow_y_scroll()
                                .into_any_element();
                            let measured = bubble.layout_as_root(
                                available.size.map(AvailableSpace::Definite),
                                window,
                                cx,
                            );
                            if let Some(bounds) = aec_help_bounds(trigger, viewport, measured) {
                                window.defer_draw(bubble, bounds.origin, 15);
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            } else {
                help = help.child(
                    deferred(
                        anchored()
                            .position_mode(AnchoredPositionMode::Local)
                            .position(point(px(0.), px(25.)))
                            .snap_to_window_with_margin(px(12.))
                            .child(bubble),
                    )
                    .with_priority(15),
                );
            }
        }
        help.into_any_element()
    }
    fn numeric(&self, spec: &Numeric, p: Palette, cx: &Context<Self>) -> AnyElement {
        self.numeric_at_width(spec, None, p, cx)
    }
    fn numeric_at_width(
        &self,
        spec: &Numeric,
        width: Option<f32>,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label_width = width.map(|width| ((width - 72.) * 0.85 / 2.2).max(110.));
        let value = self
            .settings_value()
            .pointer(&spec.path)
            .and_then(Value::as_f64)
            .unwrap_or(0.);
        let text = self
            .editing
            .as_ref()
            .filter(|edit| edit.path == spec.path)
            .map(|edit| edit.text.clone())
            .unwrap_or_else(|| format_numeric_value(spec.display_value(value)));
        let label_text = self.tr(&spec.label);
        let cjk_caption_width = label_width
            .filter(|width| {
                self.ui.language == Language::Chinese
                    && self.text_width(&label_text, 13., 400., false, cx) > width - 23.
            })
            .and_then(|_| label_text.split_once('（').map(|(prefix, _)| prefix))
            .map(|prefix| self.text_width(prefix, 13., 400., false, cx) + 1.);
        let mut label_content = div().min_w_0();
        if let Some(caption_width) = cjk_caption_width {
            label_content = label_content.w(px(caption_width)).flex_none();
        }
        label_content = label_content.child(fixture_evidence::text(label_text));
        let label = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(rgb(p.muted))
            .child(
                div()
                    .min_w_0()
                    .when_some(label_width, |label, width| {
                        label.w(px(width - 23.)).flex_none()
                    })
                    .child(label_content),
            )
            .child(self.help_tip(&spec.path, self.tr(&spec.help), p, cx));
        let disabled = self.action_disabled(&Action::Edit(spec.path.clone()));
        if spec.slider {
            let hit = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
            let measured = hit.clone();
            let descriptor = spec.clone();
            let keyboard_spec = spec.clone();
            let progress = ((value - spec.minimum)
                / (spec.upper_bound(&self.settings_value()) - spec.minimum))
                .clamp(0., 1.) as f32;
            let slider = self
                .control(
                    format!("slider-{}", spec.path),
                    Action::Slider(spec.path.clone()),
                    p,
                    cx,
                )
                .h(px(18.))
                .flex_1()
                .min_w_0()
                .child(
                    canvas(
                        move |bounds, _, _| {
                            measured.set(bounds);
                        },
                        move |bounds, _, window, _| {
                            let bar = Bounds::new(
                                point(bounds.origin.x, bounds.origin.y + px(7.)),
                                size(bounds.size.width, px(4.)),
                            );
                            window.paint_quad(quad(
                                bar,
                                px(2.),
                                rgb(p.line_strong),
                                px(0.),
                                rgb(p.line_strong),
                                BorderStyle::Solid,
                            ));
                            window.paint_quad(quad(
                                Bounds::new(
                                    bar.origin,
                                    size(bar.size.width * progress, bar.size.height),
                                ),
                                px(2.),
                                rgb(p.accent),
                                px(0.),
                                rgb(p.accent),
                                BorderStyle::Solid,
                            ));
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(
                                        bar.origin.x + (bar.size.width - px(13.)) * progress
                                            - px(1.),
                                        bounds.origin.y + px(1.5),
                                    ),
                                    size(px(15.), px(15.)),
                                ),
                                px(7.5),
                                rgb(p.accent),
                                px(0.),
                                rgb(p.accent),
                                BorderStyle::Solid,
                            ));
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(
                                        bar.origin.x + (bar.size.width - px(13.)) * progress,
                                        bounds.origin.y + px(2.5),
                                    ),
                                    size(px(13.), px(13.)),
                                ),
                                px(6.5),
                                rgb(p.accent),
                                px(2.),
                                rgb(p.bg),
                                BorderStyle::Solid,
                            ));
                        },
                    )
                    .size_full(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, event: &MouseDownEvent, _, cx| {
                        if !disabled {
                            s.dragging = Some((descriptor.clone(), hit.get()));
                            s.drag_slider(event.position.x);
                            cx.notify();
                        }
                    }),
                )
                .on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
                    if disabled {
                        return;
                    }
                    let action = match event.keystroke.key.as_str() {
                        "left" | "down" => {
                            Action::Nudge(keyboard_spec.path.clone(), -keyboard_spec.step)
                        }
                        "right" | "up" => {
                            Action::Nudge(keyboard_spec.path.clone(), keyboard_spec.step)
                        }
                        "home" => {
                            Action::Set(keyboard_spec.path.clone(), json!(keyboard_spec.minimum))
                        }
                        "end" => Action::Set(
                            keyboard_spec.path.clone(),
                            json!(keyboard_spec.upper_bound(&s.settings_value())),
                        ),
                        _ => return,
                    };
                    s.act(action, window, cx);
                    cx.stop_propagation();
                }));
            return div()
                .flex()
                .items_center()
                .gap(px(12.))
                .when_some(width, |row, width| row.w(px(width)).flex_none())
                .child(
                    div()
                        .w(relative(0.33))
                        .min_w(px(110.))
                        .when_some(label_width, |label, width| label.w(px(width)).flex_none())
                        .child(label),
                )
                .child(slider)
                .child(
                    div()
                        .w(px(48.))
                        .flex_none()
                        .text_right()
                        .font_family(MONO_FONT)
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .child(fixture_evidence::text(format!(
                            "{text}{}{}",
                            if spec.suffix == "%" { "" } else { " " },
                            spec.suffix
                        ))),
                )
                .into_any_element();
        }
        let keyboard_spec = spec.clone();
        let editing = self
            .editing
            .as_ref()
            .is_some_and(|edit| edit.path == spec.path);
        let number_control = self.control(
            format!("number{}", spec.path),
            Action::Edit(spec.path.clone()),
            p,
            cx,
        );
        let input = (!disabled && self.notice.is_none()).then(|| {
            let focus =
                self.focuses.borrow()[&SharedString::from(format!("number{}", spec.path))].clone();
            (cx.entity(), focus)
        });
        let number_text = NumericText::new(
            spec.path.clone(),
            text,
            self.editing.as_ref().filter(|edit| edit.path == spec.path),
            self.numeric_layouts.clone(),
            input,
            p,
        );
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().child(label))
            .child(
                number_control
                    .w(px(96.))
                    .h(px(34.))
                    // The source disables the input, while its wrapper and unit stay opaque.
                    .opacity(1.)
                    .flex_none()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if editing { p.accent } else { p.line_strong }))
                    .bg(rgb(p.bg))
                    .flex()
                    .items_center()
                    .font_family(MONO_FONT)
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(8.))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .cursor(if disabled {
                                CursorStyle::OperationNotAllowed
                            } else {
                                CursorStyle::IBeam
                            })
                            .opacity(if disabled { 0.45 } else { 1. })
                            .child(number_text),
                    )
                    .child(
                        div()
                            .pr(px(8.))
                            .text_color(rgb(p.muted))
                            .text_size(px(11.))
                            .child(fixture_evidence::text(spec.suffix.clone())),
                    )
                    .on_key_down(cx.listener(move |s, event: &KeyDownEvent, window, cx| {
                        if disabled || s.editing.as_ref().is_some_and(NumericEdit::is_composing) {
                            return;
                        }
                        let delta = match event.keystroke.key.as_str() {
                            "up" => keyboard_spec.step,
                            "down" => -keyboard_spec.step,
                            _ => return,
                        };
                        s.act(Action::Nudge(keyboard_spec.path.clone(), delta), window, cx);
                        cx.stop_propagation();
                    })),
            )
            .into_any_element()
    }
    fn drag_slider(&mut self, x: Pixels) {
        if let Some((spec, bounds)) = self.dragging.clone() {
            if bounds.size.width <= px(0.) {
                return;
            }
            let fraction = ((x - bounds.origin.x) / bounds.size.width).clamp(0., 1.) as f64;
            let value =
                spec.minimum + fraction * (spec.upper_bound(&self.settings_value()) - spec.minimum);
            let value = ((value - spec.minimum) / spec.step).round() * spec.step + spec.minimum;
            self.set(&spec.path, json!((value * 1000.).round() / 1000.));
        }
    }

    fn navigation_label(&self, label: &str, width: f32, cx: &Context<Self>) -> SharedString {
        let style = TextStyle {
            font_family: UI_FONT.into(),
            font_size: px(13.).into(),
            font_weight: FontWeight(620.),
            ..Default::default()
        };
        let mut runs = vec![style.to_run(label.len())];
        // Resolve the fixed navigation width before GPUI caches a nowrap text measurement.
        cx.text_system()
            .line_wrapper(style.font(), px(13.))
            .truncate_line(
                SharedString::from(label.to_owned()),
                px(width),
                "…",
                &mut runs,
            )
    }
    fn sidebar(&self, active_index: usize, p: Palette, cx: &Context<Self>) -> Div {
        let l = self.layout;
        let side_padding = if l.compact {
            7.
        } else if l.sidebar_width == 172. {
            10.
        } else {
            12.
        };
        let mut sidebar = div()
            .w(px(l.sidebar_width))
            .h_full()
            .flex_none()
            .bg(rgb(p.sidebar))
            .border_r_1()
            .border_color(rgb(p.line))
            .px(px(side_padding))
            .pt(px(if l.short || l.compact {
                10.
            } else if l.sidebar_width == 172. {
                12.
            } else {
                16.
            }))
            .pb(px(if l.short || l.compact {
                8.
            } else if l.sidebar_width == 172. {
                10.
            } else {
                12.
            }))
            .flex()
            .flex_col();
        let mut brand = div()
            .min_h(px(if l.short { 34. } else { 42. }))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.));
        if !l.compact {
            brand = brand.px(px(7.));
        } else {
            brand = brand.justify_center();
        }
        brand = brand.child(
            div()
                .size(px(36.))
                .flex_none()
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(p.accent))
                .bg(rgb(p.accent))
                .flex()
                .items_center()
                .justify_center()
                .child(self.icon("brand-audio-waveform", 22., p.accent_ink)),
        );
        if !l.compact {
            brand = brand.child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(18.))
                            .line_height(px(20.))
                            .font_weight(FontWeight(740.))
                            .child(fixture_evidence::text("XMic")),
                    )
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .border_1()
                            .border_color(rgb(p.line_strong))
                            .rounded(px(4.))
                            .bg(rgb(p.surface))
                            .font_family(MONO_FONT)
                            .text_size(px(10.5))
                            .line_height(px(14.))
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(format!(
                                "v{}",
                                env!("CARGO_PKG_VERSION")
                            ))),
                    ),
            );
        }
        sidebar = sidebar.child(fixture_evidence::anchor("brand", brand));
        let mut nav = div()
            .mt(px(if l.short {
                8.
            } else if l.compact {
                14.
            } else {
                20.
            }))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(if l.short {
                2.
            } else if l.compact {
                4.
            } else {
                5.
            }));
        if !l.compact {
            nav = nav.child(
                div()
                    .px(px(9.))
                    .pb(px(6.))
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .font_weight(FontWeight(700.))
                    .text_color(rgb(p.muted))
                    .child(self.eyebrow(
                        self.tr("navigation.workspace").to_uppercase(),
                        p.muted,
                        false,
                        15.,
                    )),
            );
        }
        for (index, (name, icon)) in [
            ("monitor", "layout-dashboard"),
            ("routing", "route"),
            ("processing", "sliders-horizontal"),
            ("about", "info"),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = active_index == index;
            let label = self.tr(&format!("navigation.{name}"));
            let mut button = self
                .control(format!("nav-{index}"), Action::Nav(index), p, cx)
                .relative()
                .flex_none()
                .h(px(if l.short {
                    32.
                } else if l.compact {
                    38.
                } else {
                    40.
                }))
                .border_1()
                .border_color(if selected {
                    rgba(p.nav_active_border)
                } else {
                    rgba(0)
                })
                .rounded(px(7.))
                .bg(if selected {
                    rgba(p.nav_active_bg)
                } else {
                    rgba(0)
                })
                .text_color(rgb(if selected { p.text } else { p.muted }))
                .font_weight(FontWeight(620.))
                .flex()
                .items_center()
                .gap(px(if l.sidebar_width == 172. { 6. } else { 8. }));
            if l.compact {
                button = button.w(px(44.)).mx_auto().justify_center();
            } else {
                button = button.px(px(if l.sidebar_width == 172. { 8. } else { 10. }));
            }
            if !selected {
                button = button.hover(|style| style.bg(rgb(p.raised)).text_color(rgb(p.secondary)));
            }
            button = button.child(
                div()
                    .w(px(if l.compact {
                        22.
                    } else if l.sidebar_width == 172. {
                        20.
                    } else {
                        22.
                    }))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon(icon, 17., if selected { p.accent } else { p.muted })),
            );
            if !l.compact {
                button = button
                    .child(
                        div()
                            .w(px(if l.sidebar_width == 172. { 89. } else { 113. }))
                            .flex_none()
                            .truncate()
                            .child(fixture_evidence::text(self.navigation_label(
                                &label,
                                if l.sidebar_width == 172. { 89. } else { 113. },
                                cx,
                            ))),
                    )
                    .child(
                        div()
                            .w(px(if l.sidebar_width == 172. { 12. } else { 14. }))
                            .flex_none()
                            .child(self.icon("chevron-right", 14., p.muted).opacity(0.55)),
                    );
            }
            if selected {
                button = button.child(
                    div()
                        .absolute()
                        .left(px(if l.compact { -9. } else { -12. }))
                        .top(px(if l.short { 4. } else { 8. }))
                        .w(px(3.))
                        .h(px(22.))
                        .rounded_r(px(2.))
                        .bg(rgb(p.accent)),
                );
            }
            if index == 3 && self.available_update().is_some() {
                button = button.child(fixture_evidence::anchor(
                    "update-red-dot",
                    div()
                        .absolute()
                        .right(px(if l.compact { 5. } else { 8. }))
                        .top(px(5.))
                        .size(px(7.))
                        .rounded_full()
                        .bg(rgb(p.danger)),
                ));
            }
            nav = nav.child(button.tooltip(move |_, cx| {
                cx.new(|_| HelpTooltip {
                    text: label.clone().into(),
                    p,
                })
                .into()
            }));
        }
        sidebar = sidebar
            .child(fixture_evidence::anchor("navigation", nav))
            .child(div().flex_1().min_h(px(if l.short { 4. } else { 12. })));
        if let Some(s) = &self.snapshot {
            let active = matches!(
                s.engine.state,
                EngineState::Processing | EngineState::Degraded
            );
            let vad = if active {
                s.engine
                    .metrics
                    .vad_probability
                    .map(|v| format!("{:.0}%", v * 100.))
                    .unwrap_or_else(|| "--".into())
            } else {
                "--".into()
            };
            let mut meters = div()
                .flex_none()
                .mb(px(if l.short { 5. } else { 8. }))
                .px(px(if l.compact {
                    6.
                } else if l.short {
                    7.
                } else {
                    10.
                }))
                .py(px(if l.compact {
                    6.
                } else if l.short {
                    5.
                } else {
                    8.
                }))
                .rounded(px(9.))
                .border_1()
                .border_color(rgb(p.line))
                .bg(rgb(p.surface))
                .flex()
                .flex_col()
                .gap(px(if l.compact {
                    4.
                } else if l.short {
                    3.
                } else {
                    5.
                }))
                .font_family(MONO_FONT)
                .text_size(px(11.))
                .line_height(px(12.));
            if l.compact {
                meters = meters.w(px(48.)).mx_auto();
            }
            let mut head = div().flex().items_center().justify_between().h(px(12.));
            if !l.compact {
                head = head.child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(fixture_evidence::text(self.tr("common.liveIoMeter"))),
                );
            } else {
                head = head.justify_center();
            }
            meters = meters.child(
                head.child(
                    div()
                        .font_weight(FontWeight(700.))
                        .text_color(rgb(p.accent))
                        .child(vad),
                ),
            );
            for (key, peak, color) in [
                (
                    "common.inputShort",
                    s.engine.metrics.input_peak_dbfs,
                    p.accent,
                ),
                (
                    "common.outputShort",
                    s.engine.metrics.output_peak_dbfs,
                    p.cyan,
                ),
            ] {
                let fill = xmic_app_runtime::ui_model::meter_fill_percent(peak, active) / 100.;
                let mut row =
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(if l.compact { 5. } else { 15. }));
                if !l.compact {
                    row = row.child(
                        div()
                            .w(px(26.))
                            .flex_none()
                            .text_color(rgb(p.secondary))
                            .child(fixture_evidence::text(self.tr(key))),
                    );
                }
                row = row.child(
                    div()
                        .h(px(5.))
                        .flex_1()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(rgb(p.line))
                        .bg(rgb(p.bg))
                        .overflow_hidden()
                        .child(div().h_full().w(relative(fill)).bg(rgb(color))),
                );
                if !l.compact {
                    row = row.child(
                        div()
                            .w(px(44.))
                            .flex_none()
                            .text_right()
                            .text_color(rgb(p.secondary))
                            .child(if active {
                                peak.map(|v| format!("{v:.1}"))
                                    .unwrap_or_else(|| "--".into())
                            } else {
                                "--".into()
                            }),
                    );
                }
                meters = meters.child(row);
            }
            sidebar = sidebar.child(fixture_evidence::anchor("live-meters", meters));
        }
        let engine = self.snapshot.as_ref().map(|s| &s.engine);
        let state = engine.map(|e| e.state).unwrap_or(EngineState::Off);
        let desired = engine.is_some_and(|e| e.desired_enabled);
        let state_color = match state {
            EngineState::Processing => p.accent,
            EngineState::Degraded => p.amber,
            EngineState::Blocked => p.danger,
            _ => p.muted,
        };
        let mut engine_box = div()
            .flex_none()
            .p(px(if l.compact || l.short { 6. } else { 10. }))
            .border_1()
            .border_color(rgb(p.line))
            .rounded(px(9.))
            .bg(rgb(p.surface))
            .flex()
            .flex_col();
        if l.compact {
            engine_box = engine_box.w(px(48.)).mx_auto();
        }
        let mut status = div().flex().items_center().gap(px(9.));
        if l.compact {
            status = status.justify_center();
        }
        status = status.child(
            div()
                .size(px(29.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(rgb(if state_color == p.muted {
                    p.line_strong
                } else {
                    state_color
                }))
                .bg(rgb(p.bg))
                .flex()
                .items_center()
                .justify_center()
                .child(self.icon("activity", 15., state_color)),
        );
        if !l.compact {
            let state_label = self.tr(&format!(
                "engineStates.{}",
                serde_json::to_value(state).unwrap().as_str().unwrap()
            ));
            status = status.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(self.tr("status.title"))),
                    )
                    .child(
                        div()
                            .font_family(heading_font(&state_label))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .font_weight(FontWeight(660.))
                            .truncate()
                            .child(fixture_evidence::text(state_label)),
                    ),
            );
        }
        engine_box = engine_box.child(status);
        let disabled = self.action_disabled(&Action::Toggle);
        let power_label = if desired {
            self.tr("common.stop")
        } else {
            self.tr("common.start")
        };
        let mut power = self
            .control("power", Action::Toggle, p, cx)
            .mt(px(if l.short {
                5.
            } else if l.compact {
                6.
            } else {
                9.
            }))
            .h(px(if l.short {
                26.
            } else if l.compact {
                30.
            } else {
                34.
            }))
            .flex_none()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if desired {
                p.danger_button_border
            } else {
                p.accent
            }))
            .bg(rgb(if desired {
                p.danger_button_surface
            } else {
                p.accent
            }))
            .text_color(rgb(if desired {
                p.danger_button_text
            } else {
                p.accent_ink
            }))
            .font_weight(FontWeight(700.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .child(self.icon(
                if desired { "square" } else { "play" },
                if desired { 15. } else { 16. },
                if desired {
                    p.danger_button_text
                } else {
                    p.accent_ink
                },
            ));
        if l.compact {
            power = power.w(px(34.));
        } else {
            power = power.child(fixture_evidence::text(power_label.clone()));
        }
        if !disabled {
            power = power.hover(move |style| {
                style
                    .border_color(rgb(if desired {
                        p.danger_button_hover_border
                    } else {
                        p.accent_strong
                    }))
                    .bg(rgb(if desired {
                        p.danger_button_hover_surface
                    } else {
                        p.accent_strong
                    }))
                    .text_color(rgb(if desired {
                        p.danger_button_hover_text
                    } else {
                        p.accent_ink
                    }))
            });
        }
        sidebar = sidebar.child(engine_box.child(power.tooltip(move |_, cx| {
            cx.new(|_| HelpTooltip {
                text: power_label.clone().into(),
                p,
            })
            .into()
        })));
        for theme_group in [true, false] {
            let mut group = div()
                .flex_none()
                .mx(px(2.))
                .mt(px(if l.compact {
                    6.
                } else if l.short {
                    5.
                } else {
                    8.
                }))
                .p(px(if l.short { 2. } else { 3. }))
                .border_1()
                .border_color(rgb(p.line))
                .rounded(px(7.))
                .bg(rgb(p.bg))
                .flex()
                .items_center()
                .gap(px(2.));
            if l.compact {
                group = group.w(px(48.)).mx_auto().flex_col();
            } else {
                group = group.h(px(if l.short { 26. } else { 32. })).child(
                    div()
                        .w(px(if theme_group { 20. } else { 22. }))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .child(self.icon(
                            if theme_group { "sun-moon" } else { "languages" },
                            if theme_group { 14. } else { 15. },
                            p.muted,
                        )),
                );
            }
            let options: Vec<(&str, String, Action, bool)> = if theme_group {
                [
                    ("system", ThemePreference::System, "common.themeSystem"),
                    ("light", ThemePreference::Light, "common.themeLight"),
                    ("dark", ThemePreference::Dark, "common.themeDark"),
                ]
                .into_iter()
                .map(|(id, theme, key)| {
                    (
                        id,
                        self.tr(key),
                        Action::Ui(UiPreferences { theme, ..self.ui }),
                        self.ui.theme == theme,
                    )
                })
                .collect()
            } else {
                [
                    ("zh-CN", Language::Chinese, "中文"),
                    ("en", Language::English, "EN"),
                ]
                .into_iter()
                .map(|(id, language, label)| {
                    (
                        id,
                        label.into(),
                        Action::Ui(UiPreferences {
                            language,
                            ..self.ui
                        }),
                        self.ui.language == language,
                    )
                })
                .collect()
            };
            for (id, label, action, selected) in options {
                let mut button = self
                    .control(
                        format!("{}-{id}", if theme_group { "theme" } else { "language" }),
                        action,
                        p,
                        cx,
                    )
                    .min_w_0()
                    .h(px(if l.compact {
                        if theme_group { 18. } else { 19. }
                    } else if l.short {
                        20.
                    } else {
                        24.
                    }))
                    .rounded(px(7.))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .font_weight(FontWeight(700.))
                    .text_color(rgb(if selected { p.text } else { p.muted }))
                    .bg(if selected { rgb(p.strong) } else { rgb(p.bg) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(fixture_evidence::text(label));
                if l.compact {
                    button = button.w(px(40.)).flex_none();
                } else {
                    button = button.flex_1();
                }
                if self.pending.is_none() {
                    button = button.hover(|style| style.bg(rgb(p.raised)).text_color(rgb(p.text)));
                }
                group = group.child(button);
            }
            sidebar = sidebar.child(fixture_evidence::anchor(
                if theme_group {
                    "theme-group"
                } else {
                    "language-group"
                },
                group,
            ));
        }
        fixture_evidence::anchor("sidebar", sidebar)
    }
    fn segments(
        &self,
        id: &str,
        choices: Vec<(String, Action, bool)>,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let count = choices.len();
        div()
            .flex()
            .children(
                choices
                    .into_iter()
                    .enumerate()
                    .map(|(index, (label, action, selected))| {
                        let disabled = self.action_disabled(&action);
                        self.control(format!("{id}-{index}"), action, p, cx)
                            .flex_1()
                            .min_w_0()
                            .h(px(34.))
                            .px(px(10.))
                            .border_1()
                            .border_color(rgb(if selected { p.accent } else { p.line_strong }))
                            .bg(rgb(if selected { p.accent } else { p.raised }))
                            .text_color(rgb(if selected { p.accent_ink } else { p.muted }))
                            .font_weight(FontWeight(650.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(index > 0, |button| button.ml(px(-1.)))
                            .when(index == 0, |button| button.rounded_l(px(7.)))
                            .when(index + 1 == count, |button| button.rounded_r(px(7.)))
                            .when(!disabled, |button| {
                                button.hover(move |style| {
                                    style
                                        .border_color(rgb(p.accent_border))
                                        .bg(rgb(if selected { p.accent_strong } else { p.strong }))
                                })
                            })
                            .child(fixture_evidence::text(label))
                    }),
            )
            .into_any_element()
    }
    fn stage_tabs(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let stages = [
            ("aec", "AEC3", "waves"),
            ("rnnoise", "RNNoise", "audio-lines"),
            ("agc2", "AGC2", "gauge"),
            ("vadGate", "VAD Gate", "mic-2"),
            ("limiter", "Limiter", "shield-check"),
        ];
        let settings = self.settings_value();
        let mut tabs = div()
            .relative()
            .child(fixture_evidence::marker("processing-tabs"))
            .w_full()
            .grid()
            .grid_cols(5)
            .border_1()
            .border_color(rgb(p.line))
            .rounded(px(12.))
            .bg(rgb(p.surface))
            .overflow_hidden();
        for (index, (id, label, icon)) in stages.iter().enumerate() {
            let selected = self.stage == *id;
            let enabled = *id == "limiter" || settings["dsp"][*id]["enabled"] == true;
            let mut tab = self
                .control(format!("stage-{id}"), Action::Stage((*id).into()), p, cx)
                .relative()
                .flex_1()
                .min_w_0()
                .min_h(px(if self.layout.medium_content() {
                    50.
                } else {
                    64.
                }))
                .px(px(if self.layout.narrow_content() {
                    4.
                } else if self.layout.medium_content() {
                    8.
                } else {
                    10.
                }))
                .py(px(if self.layout.narrow_content() {
                    6.
                } else if self.layout.medium_content() {
                    7.
                } else {
                    9.
                }))
                .bg(rgb(if selected { p.strong } else { p.surface }))
                .text_color(rgb(if selected { p.text } else { p.muted }))
                .flex()
                .items_center()
                .gap(px(if self.layout.narrow_content() {
                    3.
                } else if self.layout.medium_content() {
                    6.
                } else {
                    7.
                }))
                .when(index > 0, |tab| tab.border_l_1().border_color(rgb(p.line)))
                .when(index == 0, |tab| tab.rounded_l(px(11.)))
                .when(index == 4, |tab| tab.rounded_r(px(11.)))
                .when(self.layout.narrow_content(), |tab| {
                    tab.flex_col().justify_center()
                })
                .when(!selected, |tab| {
                    tab.hover(|style| style.bg(rgb(p.raised)).text_color(rgb(p.secondary)))
                })
                .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                    let next = match event.keystroke.key.as_str() {
                        "left" => (index + 4) % 5,
                        "right" => (index + 1) % 5,
                        "home" => 0,
                        "end" => 4,
                        _ => return,
                    };
                    s.act(Action::Stage(stages[next].0.into()), w, cx);
                    if let Some(focus) = s
                        .focuses
                        .borrow()
                        .get(&SharedString::from(format!("stage-{}", stages[next].0)))
                    {
                        focus.focus(w);
                    }
                    cx.stop_propagation();
                }));
            if !self.layout.medium_content() {
                tab = tab.child(
                    div()
                        .text_color(rgb(p.muted))
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .opacity(0.7)
                        .child(fixture_evidence::text(format!("{:02}", index + 1))),
                );
            }
            tab = tab.child(
                div()
                    .w(px(
                        if self.layout.medium_content() && !self.layout.narrow_content() {
                            20.
                        } else {
                            22.
                        },
                    ))
                    .h(px(22.))
                    .flex_none()
                    // The 22px icon box overflows the source's 20px medium grid track.
                    .child(
                        div()
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.icon(icon, 17., if enabled { p.accent } else { p.muted })),
                    ),
            );
            let mut copy = div().min_w_0().flex().flex_col().gap(px(1.)).child(
                div()
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(17.))
                    .font_weight(FontWeight(660.))
                    .child(fixture_evidence::text(*label)),
            );
            if !self.layout.medium_content() {
                let key = if *id == "vadGate" { "vad" } else { id };
                copy = copy.child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .line_height(px(15.))
                        .text_color(rgb(p.muted))
                        .child(fixture_evidence::text(
                            self.tr(&format!("dsp.{key}Subtitle")),
                        )),
                );
            }
            tab = tab.child(copy).child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(if enabled { p.accent } else { p.line_strong })),
            );
            if selected {
                tab = tab.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .right(px(8.))
                        .bottom_0()
                        .h(px(2.))
                        .bg(rgb(p.accent)),
                );
            }
            tabs = tabs.child(tab);
        }
        tabs.into_any_element()
    }
    fn processing_control_label(
        &self,
        id: &str,
        label_key: &str,
        help_key: &str,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(rgb(p.muted))
            .child(fixture_evidence::text(self.tr(label_key)))
            .child(self.help_tip(id, self.tr(help_key), p, cx))
    }

    fn processing_nree_control(&self, p: Palette, cx: &Context<Self>) -> Div {
        let status = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.engine.metrics.nree_status)
            .unwrap_or_default();
        let (key, tone) = match status {
            NreeStatus::Inactive => ("dsp.aec.nreeStatus.inactive", None),
            NreeStatus::Disabled => ("dsp.aec.nreeStatus.disabled", None),
            NreeStatus::LibraryUnsupported => ("dsp.aec.nreeStatus.libraryUnsupported", None),
            NreeStatus::ModelMissing => ("dsp.aec.nreeStatus.modelMissing", None),
            NreeStatus::ModelRejected => (
                "dsp.aec.nreeStatus.modelRejected",
                Some(NoticeTone::Warning),
            ),
            NreeStatus::ModelLoaded => ("dsp.aec.nreeStatus.modelLoaded", Some(NoticeTone::Info)),
            NreeStatus::Running => ("dsp.aec.nreeStatus.running", Some(NoticeTone::Success)),
        };
        let (surface, border, ink) = tone.map_or((p.raised, p.line, p.secondary), |tone| {
            let (surface, border, ink, _) = p.notice_colors(tone);
            (surface, border, ink)
        });
        div()
            .mt(px(12.))
            .min_h(px(52.))
            .px(px(15.))
            .py(px(12.))
            .rounded(px(12.))
            .bg(rgb(p.raised))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(14.))
            .gap_y(px(7.))
            .child(self.toggle("/dsp/aec/nreeEnabled", self.tr("dsp.aec.nree"), p, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr("dsp.aec.nreeAppliedStatus")))
                    .child(
                        div()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(border))
                            .bg(rgb(surface))
                            .text_color(rgb(ink))
                            .child(fixture_evidence::text(self.tr(key))),
                    ),
            )
    }

    fn processing_diagnostic_cell(
        &self,
        label: String,
        value: String,
        help: String,
        p: Palette,
        _cx: &Context<Self>,
    ) -> Div {
        let _ = help;
        div()
            .min_w_0()
            .min_h(px(54.))
            .px(px(10.))
            .py(px(8.))
            .border_r_1()
            .border_b_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.bg))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(2.))
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(label)),
            )
            .child(
                div()
                    .truncate()
                    .font_family(MONO_FONT)
                    .text_size(px(14.))
                    .line_height(px(18.))
                    .font_weight(FontWeight(660.))
                    .child(fixture_evidence::text(value)),
            )
    }

    fn processing_diagnostics_grid(&self, cells: Vec<Div>, p: Palette) -> Div {
        let columns = if self.layout.narrow_content() {
            2
        } else if self.layout.medium_content() {
            3
        } else {
            4
        };
        let count = cells.len();
        let mut grid = div()
            .grid()
            .grid_cols(columns)
            .border_t_1()
            .border_l_1()
            .border_color(rgb(p.line));
        for (index, cell) in cells.into_iter().enumerate() {
            let span = if index + 1 == count
                && ((columns == 3 && count % 3 == 2) || (columns == 2 && count % 2 == 1))
            {
                2
            } else {
                1
            };
            grid = grid.child(if span == 2 { cell.col_span(2) } else { cell });
        }
        grid
    }

    fn processing_diagnostics(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let metrics = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.engine.metrics)
            .unwrap_or_default();
        let cell = |label: &str, value: String, help: &str| {
            self.processing_diagnostic_cell(self.tr(label), value, self.tr(help), p, cx)
        };
        let group = |index: usize, label: &str| {
            div()
                .mt(px(if index == 1 { 4. } else { 10. }))
                .px(px(10.))
                .py(px(7.))
                .border_1()
                .border_b_0()
                .border_color(rgb(p.line))
                .bg(rgb(p.raised))
                .font_family(MONO_FONT)
                .text_size(px(11.))
                .font_weight(FontWeight(700.))
                .child(fixture_evidence::text(format!(
                    "{index:02} · {}",
                    self.tr(label)
                )))
        };
        let mut result = div().flex().flex_col();
        result = result
            .child(group(1, "dsp.diagnostics.groupLatency"))
            .child(self.processing_diagnostics_grid(
                vec![
                    cell(
                        "dsp.diagnostics.pipelineLatency",
                        processing_optional_f32(Some(metrics.pipeline_latency_ms), "ms", 0),
                        "dsp.diagnostics.pipelineLatencyHelp",
                    ),
                    cell(
                        "dsp.diagnostics.captureLatency",
                        processing_optional_f32(Some(metrics.capture_latency_ms), "ms", 1),
                        "dsp.diagnostics.captureLatencyHelp",
                    ),
                    cell(
                        "dsp.diagnostics.dspLatency",
                        processing_optional_f32(Some(metrics.dsp_latency_ms), "ms", 0),
                        "dsp.diagnostics.dspLatencyHelp",
                    ),
                    cell(
                        "dsp.diagnostics.outputLatency",
                        processing_optional_f32(Some(metrics.output_latency_ms), "ms", 1),
                        "dsp.diagnostics.outputLatencyHelp",
                    ),
                ],
                p,
            ))
            .child(group(2, "dsp.diagnostics.groupCalibration"))
            .child(self.processing_diagnostics_grid(
                vec![
                    cell(
                        "dsp.diagnostics.hostDelay",
                        processing_optional_i32(metrics.host_delay_ms, "ms"),
                        "dsp.diagnostics.hostDelayHelp",
                    ),
                    cell(
                        "dsp.diagnostics.rawSkew",
                        processing_optional_f32(metrics.host_delay_raw_skew_ms, "ms", 1),
                        "dsp.diagnostics.rawSkewHelp",
                    ),
                    cell(
                        "dsp.diagnostics.hostJitter",
                        processing_optional_f32(metrics.host_delay_jitter_ms, "ms", 1),
                        "dsp.diagnostics.hostJitterHelp",
                    ),
                    cell(
                        "dsp.diagnostics.calibration",
                        self.tr(match metrics.host_delay_calibration_state {
                            DelayCalibrationState::Calibrated => "dsp.diagnostics.calibrated",
                            DelayCalibrationState::WarmingUp => "dsp.diagnostics.warming",
                            DelayCalibrationState::Uncalibrated => "dsp.diagnostics.waiting",
                        }),
                        "dsp.diagnostics.calibrationHelp",
                    ),
                    cell(
                        "dsp.diagnostics.delayResets",
                        processing_grouped(metrics.host_delay_reset_events),
                        "dsp.diagnostics.delayResetsHelp",
                    ),
                    cell(
                        "dsp.diagnostics.aecDelay",
                        processing_optional_i32(metrics.aec_estimated_delay_ms, "ms"),
                        "dsp.diagnostics.aecDelayHelp",
                    ),
                    cell(
                        "dsp.diagnostics.erl",
                        processing_optional_f32(metrics.aec_echo_return_loss_db, "dB", 1),
                        "dsp.diagnostics.erlHelp",
                    ),
                    cell(
                        "dsp.diagnostics.erle",
                        processing_optional_f32(
                            metrics.aec_echo_return_loss_enhancement_db,
                            "dB",
                            1,
                        ),
                        "dsp.diagnostics.erleHelp",
                    ),
                ],
                p,
            ))
            .child(group(3, "dsp.diagnostics.groupEchoAndGate"))
            .child(self.processing_diagnostics_grid(
                vec![
                    cell(
                        "dsp.diagnostics.residualEcho",
                        processing_optional_f32(metrics.aec_residual_echo_likelihood, "", 2),
                        "dsp.diagnostics.residualEchoHelp",
                    ),
                    cell(
                        "dsp.diagnostics.attenuation",
                        processing_optional_f32(metrics.aec_attenuation_db, "dB", 1),
                        "dsp.diagnostics.attenuationHelp",
                    ),
                    cell(
                        "dsp.diagnostics.inputPeak",
                        processing_optional_f32(metrics.input_peak_dbfs, "dBFS", 1),
                        "dsp.diagnostics.inputPeakHelp",
                    ),
                    cell(
                        "dsp.diagnostics.outputPeak",
                        processing_optional_f32(metrics.output_peak_dbfs, "dBFS", 1),
                        "dsp.diagnostics.outputPeakHelp",
                    ),
                    cell(
                        "dsp.diagnostics.inputClipping",
                        processing_grouped(metrics.input_clipped_samples),
                        "dsp.diagnostics.inputClippingHelp",
                    ),
                    cell(
                        "dsp.diagnostics.limiterSamples",
                        processing_grouped(metrics.limiter_limited_samples),
                        "dsp.diagnostics.limiterSamplesHelp",
                    ),
                    cell(
                        "dsp.diagnostics.rnnoiseVad",
                        processing_optional_f32(metrics.vad_probability, "", 2),
                        "dsp.diagnostics.rnnoiseVadHelp",
                    ),
                    cell(
                        "dsp.diagnostics.speechVad",
                        processing_boolean(
                            metrics.speech_vad_active,
                            self.tr("dsp.diagnostics.speech"),
                            self.tr("dsp.diagnostics.noise"),
                        ),
                        "dsp.diagnostics.speechVadHelp",
                    ),
                    cell(
                        "dsp.diagnostics.gateState",
                        processing_boolean(
                            metrics.vad_gate_open,
                            self.tr("dsp.diagnostics.open"),
                            self.tr("dsp.diagnostics.closed"),
                        ),
                        "dsp.diagnostics.gateStateHelp",
                    ),
                    cell(
                        "dsp.diagnostics.gateEvents",
                        processing_grouped(metrics.vad_gate_open_events),
                        "dsp.diagnostics.gateEventsHelp",
                    ),
                    cell(
                        "dsp.diagnostics.echoGuardState",
                        processing_boolean(
                            metrics.echo_guard_active,
                            self.tr("dsp.diagnostics.active"),
                            self.tr("dsp.diagnostics.idle"),
                        ),
                        "dsp.diagnostics.echoGuardStateHelp",
                    ),
                    cell(
                        "dsp.diagnostics.echoGuardEvents",
                        processing_grouped(metrics.echo_guard_active_events),
                        "dsp.diagnostics.echoGuardEventsHelp",
                    ),
                    cell(
                        "dsp.diagnostics.nearendCandidates",
                        processing_grouped(metrics.echo_guard_nearend_candidate_events),
                        "dsp.diagnostics.nearendCandidatesHelp",
                    ),
                    cell(
                        "dsp.diagnostics.echoGuardReleases",
                        processing_grouped(metrics.echo_guard_release_events),
                        "dsp.diagnostics.echoGuardReleasesHelp",
                    ),
                ],
                p,
            ));
        result.into_any_element()
    }

    fn processing_parameter_grid(
        &self,
        stage: &str,
        bordered: bool,
        p: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let mut grid = div()
            .grid()
            .grid_cols(if self.layout.narrow_content() { 1 } else { 2 })
            .gap_x(px(18.))
            .gap_y(px(12.));
        if bordered {
            grid = grid
                .mt(px(14.))
                .pt(px(14.))
                .border_t_1()
                .border_color(rgb(p.line));
        }
        for spec in self.numbers.iter().filter(|spec| {
            spec.path.starts_with(&format!("/dsp/{stage}/"))
                && !(stage == "vadGate" && spec.path.ends_with("/threshold"))
                && !(stage == "limiter" && spec.path.ends_with("/gainDb"))
        }) {
            grid = grid.child(self.numeric(spec, p, cx));
        }
        grid
    }

    fn processing_page(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let stage = self.stage.as_str();
        let stage_index = ["aec", "rnnoise", "agc2", "vadGate", "limiter"]
            .iter()
            .position(|candidate| *candidate == stage)
            .map(|index| index + 1)
            .unwrap_or(1);
        let copy_key = processing_stage_copy_key(stage);
        let master = if stage == "limiter" {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight(650.))
                .text_color(rgb(p.accent))
                .child(self.icon("shield-check", 14., p.accent))
                .child(fixture_evidence::text(self.tr("views.processing.alwaysOn")))
                .into_any_element()
        } else {
            self.toggle(
                &format!("/dsp/{stage}/enabled"),
                self.tr(&format!("dsp.{copy_key}.enabled")),
                p,
                cx,
            )
        };
        let mut heading = div()
            .min_h(px(70.))
            .px(px(16.))
            .py(px(12.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(rgb(p.line))
            .child(
                div()
                    .w(px(if self.layout.narrow_content() {
                        26.
                    } else {
                        32.
                    }))
                    .flex_none()
                    .font_family(MONO_FONT)
                    .text_size(px(13.))
                    .font_weight(FontWeight(700.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(format!("{stage_index:02}"))),
            )
            .child(
                div()
                    .size(px(if self.layout.narrow_content() {
                        34.
                    } else {
                        36.
                    }))
                    .flex_none()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.line_strong))
                    .bg(rgb(p.bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon(processing_stage_icon(stage), 19., p.accent)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(
                                self.tr("views.processing.editorLabel").to_uppercase(),
                            )),
                    )
                    .child(
                        div()
                            .mt(px(1.))
                            .text_size(px(17.))
                            .line_height(px(21.))
                            .font_weight(FontWeight(700.))
                            .child(fixture_evidence::text(processing_stage_name(stage))),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(
                                self.tr(&format!("dsp.{copy_key}Subtitle")),
                            )),
                    ),
            );
        let mut master_wrap = div().min_w_0().child(master);
        if self.layout.narrow_content() {
            master_wrap = master_wrap
                .w_full()
                .pt(px(8.))
                .border_t_1()
                .border_color(rgb(p.line));
        } else {
            master_wrap = master_wrap.flex_none();
        }
        heading = heading.child(master_wrap);

        heading = fixture_evidence::anchor("processing-editor-heading", heading);
        let mut body = div().p(px(16.)).flex().flex_col();
        if stage == "aec" {
            let selected = self.settings_value()["dsp"]["aec"]["preset"]
                .as_str()
                .unwrap_or("natural")
                .to_owned();
            let preset = self.segments(
                "preset",
                [
                    ("natural", "Natural"),
                    ("balanced", "Balanced"),
                    ("strong", "Strong"),
                ]
                .into_iter()
                .map(|(value, label)| {
                    (
                        label.into(),
                        Action::Set("/dsp/aec/preset".into(), json!(value)),
                        selected == value,
                    )
                })
                .collect(),
                p,
                cx,
            );
            let preset_field = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(self.processing_control_label(
                    "aec-preset",
                    "dsp.aec.preset",
                    "dsp.aec.presetHelp",
                    p,
                    cx,
                ))
                .child(preset);
            let high_pass = div()
                .min_h(px(36.))
                .px(px(11.))
                .py(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(p.line))
                .bg(rgb(p.bg))
                .flex()
                .items_center()
                .child(self.toggle(
                    "/dsp/aec/highPassFilterEnabled",
                    self.tr("dsp.aec.highPass"),
                    p,
                    cx,
                ));
            let control_grid = if self.layout.narrow_content() {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(preset_field)
                    .child(high_pass)
            } else {
                let inner_width = (self.layout.content_width - 2. - 32.).max(0.);
                let available = (inner_width - 18.).max(0.);
                let preset_width = available * 1.15 / 2.;
                div()
                    .flex()
                    .items_end()
                    .gap(px(18.))
                    .child(preset_field.w(px(preset_width)).flex_none())
                    .child(high_pass.flex_1())
            };
            body = body
                .child(fixture_evidence::anchor("aec-control-grid", control_grid))
                .child(fixture_evidence::anchor(
                    "aec-nree-control",
                    self.processing_nree_control(p, cx),
                ));
            let summary = self
                .control("expand-aec", Action::ExpandDiagnostics, p, cx)
                .mt(px(16.))
                .min_h(px(46.))
                .px(px(4.))
                .py(px(8.))
                .border_t_1()
                .border_color(rgb(p.line))
                .text_color(rgb(p.secondary))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(26.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.icon("activity", 15., p.cyan)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(18.))
                                .font_weight(FontWeight(650.))
                                .child(fixture_evidence::text(
                                    self.tr("views.processing.diagnostics"),
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(rgb(p.muted))
                                .child(fixture_evidence::text(
                                    self.tr("views.processing.diagnosticsSubtitle"),
                                )),
                        ),
                )
                .child(
                    div()
                        .w(px(18.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .child(self.icon(
                            if self.diagnostics_expanded {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            15.,
                            p.muted,
                        )),
                );
            body = body.child(summary);
            if self.diagnostics_expanded {
                body = body.child(self.processing_diagnostics(p, cx));
            }
        } else if stage == "rnnoise" {
            if let Some(spec) = self
                .numbers
                .iter()
                .find(|spec| spec.path == "/dsp/rnnoise/mix")
            {
                body = body.child(
                    div()
                        .p(px(16.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(p.line))
                        .bg(rgb(p.bg))
                        .child(self.numeric(spec, p, cx)),
                );
            }
        } else if stage == "agc2" {
            body = body.child(
                div()
                    .min_h(px(36.))
                    .px(px(11.))
                    .py(px(8.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.line))
                    .bg(rgb(p.bg))
                    .flex()
                    .items_center()
                    .child(self.toggle(
                        "/dsp/agc2/adaptiveDigitalEnabled",
                        self.tr("dsp.agc2.adaptive"),
                        p,
                        cx,
                    )),
            );
            body = body.child(self.processing_parameter_grid("agc2", true, p, cx));
        } else if stage == "vadGate" {
            let latency = self
                .draft
                .settings
                .as_ref()
                .map(estimated_processing_latency_ms)
                .unwrap_or_default();
            body = body.child(
                div()
                    .mb(px(14.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(p.line))
                    .bg(rgb(p.bg))
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(px(10.))
                    .gap_y(px(4.))
                    .child(
                        div()
                            .flex()
                            .gap(px(0.44))
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .font_weight(FontWeight(700.))
                            .text_color(rgb(p.muted))
                            .children(
                                self.tr("dsp.vad.latencyEstimate")
                                    .to_uppercase()
                                    .chars()
                                    .map(|ch| {
                                        div()
                                            .flex_none()
                                            .child(fixture_evidence::text(ch.to_string()))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight(700.))
                            .text_color(rgb(p.accent))
                            .child(fixture_evidence::text(format!("{latency} ms"))),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(rgb(p.muted))
                            .child(fixture_evidence::text(
                                self.tr("dsp.vad.latencyEstimateHelp"),
                            )),
                    ),
            );
            if let Some(spec) = self
                .numbers
                .iter()
                .find(|spec| spec.path == "/dsp/vadGate/threshold")
            {
                body = body.child(
                    div()
                        .p(px(16.))
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(p.line))
                        .bg(rgb(p.bg))
                        .child(self.numeric(spec, p, cx)),
                );
            }
            body = body.child(self.processing_parameter_grid("vadGate", true, p, cx));
        } else {
            let mut gain = div()
                .p(px(16.))
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(p.line))
                .bg(rgb(p.bg))
                .flex()
                .flex_col()
                .gap(px(8.));
            if let Some(spec) = self
                .numbers
                .iter()
                .find(|spec| spec.path == "/dsp/limiter/gainDb")
            {
                gain = gain.child(self.numeric(spec, p, cx));
            }
            let value = self
                .settings_value()
                .pointer("/dsp/limiter/gainDb")
                .and_then(Value::as_f64)
                .unwrap_or(0.);
            let mut presets = div()
                .grid()
                .grid_cols(4)
                .gap(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight(600.));
            for preset in [0_i32, 10, 20, 30] {
                let selected = (value - f64::from(preset)).abs() < f64::EPSILON;
                let action = Action::Set("/dsp/limiter/gainDb".into(), json!(preset));
                let disabled = self.action_disabled(&action);
                let mut button = self
                    .control(format!("gain-preset-{preset}"), action, p, cx)
                    .min_h(px(28.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if selected { p.accent } else { p.line }))
                    .bg(rgb(if selected { p.accent } else { p.raised }))
                    .text_color(rgb(if selected { p.accent_ink } else { p.secondary }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if preset == 0 {
                        "0 dB".to_owned()
                    } else {
                        format!("+{preset} dB")
                    });
                if !disabled {
                    button = button.hover(|style| {
                        style
                            .border_color(rgb(p.line_strong))
                            .text_color(rgb(p.text))
                    });
                }
                presets = presets.child(button);
            }
            body = body.child(gain.child(presets));
            body = body.child(self.processing_parameter_grid("limiter", true, p, cx));
        }

        let editor = div()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(p.line))
            .bg(rgb(p.surface))
            .shadow(vec![p.surface_shadow()])
            .flex()
            .flex_col()
            .child(heading)
            .child(body);
        let editor = fixture_evidence::anchor("processing-editor", editor);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.stage_tabs(p, cx))
            .child(editor)
            .into_any_element()
    }
}
impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rendered = true;
        self.sync_updates(false, cx);
        self.numeric_layouts.borrow_mut().clear();
        let notice_generation = self.notice_layouts.borrow_mut().invalidate();
        if !self.notice_can_select(window) {
            self.notice_selection.stop();
            self.notice_reveal = None;
        }
        if self.numeric_activation.is_none() {
            self.numeric_activation =
                Some(cx.observe_window_activation(window, |s, window, cx| {
                    if !window.is_window_active() {
                        let stopped = s.stop_numeric_selection();
                        let cancelled = s
                            .editing
                            .as_mut()
                            .is_some_and(NumericEdit::cancel_composition);
                        let notice_stopped = s.notice_selection.stop();
                        s.notice_reveal = None;
                        if stopped || cancelled || notice_stopped {
                            cx.notify();
                        }
                    }
                }));
        }
        if self.editing.as_ref().is_some_and(|edit| {
            (edit.is_selecting() || edit.is_composing())
                && (self.notice.is_some()
                    || !window.is_window_active()
                    || self.action_disabled(&Action::Edit(edit.path.clone()))
                    || self
                        .focuses
                        .borrow()
                        .get(&SharedString::from(format!("number{}", edit.path)))
                        .is_none_or(|focus| !focus.is_focused(window)))
        }) {
            self.stop_numeric_selection();
            if let Some(edit) = &mut self.editing {
                edit.cancel_composition();
            }
        }
        if self.fixture {
            fixture_evidence::begin(
                true,
                json!({
                    "language":format!("{:?}",self.ui.language),"view":std::env::args().find_map(|a| a.strip_prefix("--view=").map(str::to_owned)),"stage":self.stage,
                    "dirty":self.draft.dirty,"settings":self.settings_value(),"popup":self.popup,"popupIndex":self.popup_index,
                    "error":self.error,"configurationIssue":format!("{:?}",self.configuration_issue()),
                    "focus":self.focuses.borrow().iter().find(|(_, focus)|focus.is_focused(window)).map(|(id, _)|id.to_string()),
                    "help":self.help,"notice":self.notice,"diagnosticsExpanded":self.diagnostics_expanded,
                    "scrollOffset":{"x":f32::from(self.scroll.offset().x),"y":f32::from(self.scroll.offset().y)},
                    "controls":self.control_bounds.borrow().iter().map(|(id,b)|json!({"id":id.as_ref(),
                        "bounds":{"x":f32::from(b.origin.x),"y":f32::from(b.origin.y),"width":f32::from(b.size.width),"height":f32::from(b.size.height)}})).collect::<Vec<_>>()
                }),
                window,
            );
        } else {
            fixture_evidence::begin(false, Value::Null, window);
        }
        #[cfg(test)]
        self.record_widget_fixture_frame(window);
        let p = Palette::new(self.dark(window));
        let updater_disabled = self.updater_pending.is_some() || self.notice.is_some();
        for input in &self.updater_inputs {
            input.update(cx, |input, cx| {
                input.set_palette(p, cx);
                if input.disabled != updater_disabled {
                    input.disabled = updater_disabled;
                    cx.notify();
                }
            });
        }
        self.layout = ShellLayout::new(
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let layout = self.layout;
        if self.snapshot.is_none() {
            return div()
                .size_full()
                .bg(rgb(p.bg))
                .text_color(rgb(p.text))
                .flex()
                .flex_col()
                .gap_4()
                .items_center()
                .justify_center()
                .child(
                    self.error
                        .clone()
                        .unwrap_or_else(|| self.tr("common.loading")),
                )
                .child(self.button("startup-quit", "退出 / Quit", Action::Quit, p, cx));
        }
        let titles = [
            ("monitor", "views.monitor.title"),
            ("routing", "views.routing.title"),
            ("processing", "views.processing.title"),
            ("about", "views.about.title"),
        ];
        let content = vec![
            self.monitor(p, cx),
            self.routing(p, cx),
            self.processing_page(p, cx),
            self.about(p, cx),
        ];
        let mut sections = vec![];
        for (index, ((id, title), body)) in titles.into_iter().zip(content).enumerate() {
            let title = self.tr(title);
            sections.push(
                div()
                    .id(SharedString::from(format!("view-{id}")))
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(1180.))
                    .mx_auto()
                    .flex_none()
                    .when(index > 0, |section| {
                        section
                            .mt(px(layout.section_gap))
                            .pt(px(layout.section_padding))
                            .border_t_1()
                            .border_color(rgb(p.line))
                    })
                    .when(index == 3, |section| {
                        section.min_h(window.viewport_size().height - px(36.))
                    })
                    .child(
                        div()
                            .relative()
                            .child(fixture_evidence::marker(format!("view-heading-{id}")))
                            .h(px(47.))
                            .mb(px(12.))
                            .pt(px(2.))
                            .pb(px(6.))
                            .px(px(2.))
                            .flex()
                            .items_center()
                            .gap(px(11.))
                            .child(
                                div().w(px(38.)).flex_none().child(
                                    div()
                                        .size(px(36.))
                                        .rounded(px(9.))
                                        .border_1()
                                        .border_color(rgb(p.line_strong))
                                        .bg(rgb(p.surface))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(self.icon(
                                            [
                                                "layout-dashboard",
                                                "route",
                                                "sliders-horizontal",
                                                "info",
                                            ][index],
                                            18.,
                                            p.accent,
                                        )),
                                ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.))
                                            .line_height(px(14.))
                                            .font_weight(FontWeight(700.))
                                            .text_color(rgb(p.accent))
                                            .child(self.eyebrow(
                                                self.tr(&format!("views.{id}.eyebrow")),
                                                p.accent,
                                                true,
                                                14.,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .font_family(heading_font(&title))
                                            .text_size(px(18.))
                                            .line_height(px(23.))
                                            .font_weight(FontWeight(720.))
                                            .child(fixture_evidence::text(title)),
                                    ),
                            ),
                    )
                    .child(body)
                    .into_any_element(),
            );
        }
        let scroll_bounds = self.scroll.bounds();
        let tops: Vec<f32> = (0..4)
            .map(|index| {
                self.scroll
                    .bounds_for_item(index)
                    .map(|b| f32::from(b.origin.y - scroll_bounds.origin.y))
                    .unwrap_or(f32::NAN)
            })
            .collect();
        let active = xmic_app_runtime::ui_model::active_view_at(
            -f32::from(self.scroll.offset().y),
            xmic_app_runtime::ui_model::marker_offset(f32::from(scroll_bounds.size.height)),
            &tops,
        );
        let active_index = xmic_app_runtime::ui_model::VIEWS
            .iter()
            .position(|v| *v == active)
            .unwrap_or(0);
        if active_index == 3 && !self.about_visited {
            self.about_visited = true;
            cx.notify();
        }
        let sidebar = self.sidebar(active_index, p, cx);
        let mut main = div().flex_1().h_full().flex().flex_col().min_w_0().child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .child(self.update_banner(p, cx))
                .child(self.banners(p, cx)),
        );
        main = main.child(
            div()
                .id("page-content")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                .pl(px(layout.page_padding))
                .pr(px(layout.page_padding + 9.))
                .pt(px(layout.page_top))
                .pb(px(layout.page_bottom))
                .flex()
                .flex_col()
                .children(sections),
        );
        if self.draft.dirty || self.settings_reset_pending() {
            main = main.child(self.apply_dock(p, cx));
        }
        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .bg(rgb(p.bg))
            .text_color(rgb(p.text))
            .font_family(UI_FONT)
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, event: &MouseDownEvent, _, cx| {
                    let clicked_edit = s
                        .editing
                        .as_ref()
                        .and_then(|edit| {
                            s.control_bounds
                                .borrow()
                                .get(&SharedString::from(format!("number{}", edit.path)))
                                .copied()
                        })
                        .is_some_and(|bounds| bounds.contains(&event.position));
                    if !clicked_edit {
                        s.commit_edit();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(
                |s, event: &MouseMoveEvent, _, cx| match slider_drag_update(&mut s.dragging, event)
                {
                    SliderDragUpdate::Continue => {
                        s.drag_slider(event.position.x);
                        cx.notify();
                    }
                    SliderDragUpdate::Ended => cx.notify(),
                    SliderDragUpdate::Idle => {}
                },
            ))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if stop_slider_drag(&mut s.dragging) {
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                s.stop_numeric_selection();
                if s.notice_key_down(event, w, cx) {
                    return;
                }
                let key = event.keystroke.key.as_str();
                // Composition keystrokes belong to the platform's input method.
                if key != "tab" && s.editing.as_ref().is_some_and(NumericEdit::is_composing) {
                    return;
                }
                if key == "tab" {
                    s.commit_edit();
                    s.popup = None;
                    s.popup_index = None;
                    if event.keystroke.modifiers.shift {
                        w.focus_prev();
                    } else {
                        w.focus_next();
                    }
                    let focused = s
                        .focuses
                        .borrow()
                        .iter()
                        .find(|(_, focus)| focus.is_focused(w))
                        .map(|(id, _)| id.to_string());
                    if s.notice.is_none()
                        && let Some(bounds) = focused.as_ref().and_then(|id| {
                            s.control_bounds
                                .borrow()
                                .get(&SharedString::from(id.clone()))
                                .copied()
                        })
                    {
                        let viewport = s.scroll.bounds();
                        if bounds.origin.x >= px(s.layout.sidebar_width) {
                            let delta = if bounds.origin.y < viewport.origin.y + px(8.) {
                                viewport.origin.y + px(8.) - bounds.origin.y
                            } else if bounds.bottom() > viewport.bottom() - px(8.) {
                                viewport.bottom() - px(8.) - bounds.bottom()
                            } else {
                                px(0.)
                            };
                            let y = (s.scroll.offset().y + delta)
                                .max(-s.scroll.max_offset().height)
                                .min(px(0.));
                            s.scroll.set_offset(point(px(0.), y));
                        }
                    }
                    s.help = focused
                        .as_ref()
                        .filter(|id| id.starts_with("help-"))
                        .cloned();
                    if let Some(path) = focused.as_deref().and_then(|id| id.strip_prefix("number"))
                    {
                        s.act(Action::Edit(path.into()), w, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if key == "escape" {
                    if s.editing.is_some() {
                        cx.stop_propagation();
                    }
                    s.editing = None;
                    s.popup = None;
                    s.popup_index = None;
                    s.help = None;
                    if s.notice.is_some() {
                        s.act(Action::CloseNotice, w, cx);
                    }
                } else if key == "enter" {
                    if s.editing.is_some() {
                        w.prevent_default();
                        cx.stop_propagation();
                        s.commit_edit();
                    } else {
                        let path = s
                            .focuses
                            .borrow()
                            .iter()
                            .find(|(_, focus)| focus.is_focused(w))
                            .and_then(|(id, _)| id.strip_prefix("number").map(str::to_owned));
                        if let Some(path) = path {
                            w.prevent_default();
                            cx.stop_propagation();
                            s.act(Action::Edit(path), w, cx);
                        }
                    }
                } else {
                    if s.editing.is_none() {
                        let path = s
                            .focuses
                            .borrow()
                            .iter()
                            .find(|(_, focus)| focus.is_focused(w))
                            .and_then(|(id, _)| id.strip_prefix("number").map(str::to_owned));
                        if let Some(path) = path {
                            s.act(Action::Edit(path), w, cx);
                        }
                    }
                    let modifiers = event.keystroke.modifiers;
                    if s.native_numeric_path(w).is_some()
                        && !modifiers.alt
                        && !modifiers.platform
                        && !modifiers.function
                    {
                        if modifiers.control && s.editing.is_some() {
                            match key {
                                "a" => {
                                    if let Some(edit) = &mut s.editing {
                                        edit.select_all();
                                    }
                                }
                                "c" | "x" => {
                                    let text = s.editing.as_mut().and_then(|edit| {
                                        if key == "x" {
                                            edit.cut()
                                        } else {
                                            edit.selected_text().map(str::to_owned)
                                        }
                                    });
                                    if let Some(text) = text {
                                        s.write_clipboard(text, cx);
                                    }
                                }
                                "v" => {
                                    let text = s.read_clipboard(cx);
                                    if let (Some(edit), Some(text)) = (&mut s.editing, text) {
                                        edit.insert(&text);
                                    }
                                }
                                _ => {}
                            }
                            if matches!(key, "a" | "c" | "x" | "v") {
                                cx.stop_propagation();
                            }
                        } else if !modifiers.control
                            && let Some(edit) = &mut s.editing
                        {
                            // Printable characters belong exclusively to native input callbacks.
                            if matches!(
                                key,
                                "backspace" | "delete" | "left" | "right" | "home" | "end"
                            ) {
                                edit.key_down(key, None, modifiers.shift);
                                cx.stop_propagation();
                            }
                        }
                    }
                }
                let _ = w;
                cx.notify();
            }))
            .child(sidebar)
            .child(main);
        if let Some((id, _)) = &self.notice {
            let title = self.notice_title(id);
            let dialog_width = (f32::from(window.viewport_size().width) - 32.).min(760.);
            let dialog_height = (f32::from(window.viewport_size().height) * 0.78).min(680.);
            let mut body_lines = 0;
            for row in self.notice_rows.iter() {
                body_lines += self.about_line_count(&row.text, dialog_width - 30., 11.5, true, cx);
                // Virtualized Cargo notices can contain megabytes. Once the source height
                // cap is reached, later rows cannot change the dialog's extent.
                if body_lines as f32 * 17. + 28. >= dialog_height - 49. {
                    break;
                }
            }
            let body_height = (body_lines as f32 * 17. + 28.).clamp(120., dialog_height - 49.);
            let notice_rows = self.notice_rows.clone();
            let notice_layouts = self.notice_layouts.clone();
            let notice_list = self.notice_list.clone();
            let notice_selection = self.notice_selection.range();
            let notice_focus = self.notice_body_focus(cx);
            let scroll_layouts = self.notice_layouts.clone();
            let scroll_view = cx.weak_entity();
            self.notice_list.set_scroll_handler(move |_, _, cx| {
                scroll_layouts.borrow_mut().invalidate();
                if let Some(view) = scroll_view.upgrade() {
                    view.update(cx, |s, cx| {
                        s.notice_reveal = None;
                        cx.notify();
                    });
                }
            });
            root = root.child(
                deferred(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x000000a8))
                        .flex()
                        .items_center()
                        .justify_center()
                        .occlude()
                        .child(
                            div()
                                .relative()
                                .child(fixture_evidence::marker("notice-dialog"))
                                .w(px(dialog_width))
                                .max_h(px(dialog_height))
                                .border_1()
                                .border_color(rgb(p.line_strong))
                                .rounded(px(8.))
                                .bg(rgb(p.surface))
                                .overflow_hidden()
                                .shadow(vec![BoxShadow {
                                    color: rgba(0x00000094).into(),
                                    offset: point(px(0.), px(18.)),
                                    blur_radius: px(56.),
                                    spread_radius: px(0.),
                                }])
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(48.))
                                        .flex_none()
                                        .pl(px(13.))
                                        .pr(px(10.))
                                        .py(px(8.))
                                        .bg(rgb(p.raised))
                                        .border_b_1()
                                        .border_color(rgb(p.line))
                                        .flex()
                                        .items_center()
                                        .gap(px(12.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .child(self.icon("file-text", 16., p.accent))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(13.))
                                                        .line_height(px(18.))
                                                        .font_weight(FontWeight(700.))
                                                        .child(fixture_evidence::text(title)),
                                                ),
                                        )
                                        .child(self.button(
                                            "notice-copy",
                                            self.tr("about.copyAll"),
                                            Action::CopyNotice,
                                            p,
                                            cx,
                                        ))
                                        .child(self.button(
                                            "notice-close",
                                            self.tr("about.close"),
                                            Action::CloseNotice,
                                            p,
                                            cx,
                                        )),
                                )
                                .child(if self.notice_error {
                                    div()
                                        .h(px(120.))
                                        .p(px(14.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(10.))
                                                .text_size(px(12.))
                                                .line_height(px(17.))
                                                .text_color(rgb(p.danger))
                                                .child(fixture_evidence::text(
                                                    self.tr("about.noticeFailed"),
                                                ))
                                                .child(
                                                    self.control(
                                                        "notice-retry",
                                                        Action::Notice(id.clone()),
                                                        p,
                                                        cx,
                                                    )
                                                    .min_h(px(32.))
                                                    .flex_none()
                                                    .px(px(10.))
                                                    .py(px(5.))
                                                    .border_1()
                                                    .border_color(rgb(p.danger_button_border))
                                                    .rounded(px(7.))
                                                    .bg(rgb(p.danger_button_surface))
                                                    .text_color(rgb(p.danger_button_text))
                                                    .text_size(px(12.))
                                                    .line_height(px(16.))
                                                    .font_weight(FontWeight(650.))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.))
                                                    .child(self.icon(
                                                        "refresh-cw",
                                                        13.,
                                                        p.danger_button_text,
                                                    ))
                                                    .child(fixture_evidence::text(
                                                        self.tr("about.retry"),
                                                    )),
                                                ),
                                        )
                                        .into_any_element()
                                } else {
                                    div()
                                        .id("notice-body")
                                        .h(px(body_height))
                                        .w_full()
                                        .flex_none()
                                        .track_focus(&notice_focus)
                                        .cursor(CursorStyle::IBeam)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|s, event, window, cx| {
                                                s.begin_notice_selection(event, window, cx);
                                            }),
                                        )
                                        .child(NoticeBody {
                                            list: list(
                                                self.notice_list.clone(),
                                                move |index, _, _| {
                                                    div()
                                                        .w_full()
                                                        .px(px(14.))
                                                        .min_h(px(17.))
                                                        .font_family(MONO_FONT)
                                                        .text_size(px(11.5))
                                                        .line_height(px(17.))
                                                        .text_color(rgb(p.secondary))
                                                        .child(NoticeText::new(
                                                            index,
                                                            notice_rows[index].clone(),
                                                            notice_selection.clone(),
                                                            notice_layouts.clone(),
                                                            notice_list.clone(),
                                                            notice_generation,
                                                            p,
                                                        ))
                                                        .into_any_element()
                                                },
                                            )
                                            .h(px(body_height))
                                            .w_full()
                                            .p(px(14.)),
                                            layouts: self.notice_layouts.clone(),
                                            state: self.notice_list.clone(),
                                            generation: notice_generation,
                                            view: cx.weak_entity(),
                                            dragging: self.notice_selection.is_dragging(),
                                            cursor: self.notice_selection.cursor(),
                                            row_count: self.notice_rows.len(),
                                            reveal: self.notice_reveal,
                                        })
                                        .into_any_element()
                                }),
                        ),
                )
                .with_priority(20),
            );
        }
        if self.notice_needs_focus {
            if let Some(focus) = self
                .focuses
                .borrow()
                .get(&SharedString::from("notice-close"))
            {
                focus.focus(window);
            }
            self.notice_needs_focus = false;
        }
        let pointer_view = cx.weak_entity();
        root = root.child(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let view = pointer_view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && let Some(view) = view.upgrade()
                        {
                            view.update(cx, |s, cx| {
                                let numeric_changed = if event.dragging() {
                                    s.drag_numeric_selection(event.position, window)
                                } else {
                                    s.stop_numeric_selection()
                                };
                                let notice_changed = if event.dragging() {
                                    s.drag_notice_selection(event.position, window)
                                } else {
                                    s.notice_selection.stop()
                                };
                                if numeric_changed || notice_changed {
                                    cx.notify();
                                }
                            });
                        }
                    });
                    let view = pointer_view.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && event.button == MouseButton::Left
                            && let Some(view) = view.upgrade()
                        {
                            view.update(cx, |s, cx| {
                                let changed = s.drag_numeric_selection(event.position, window);
                                let notice_changed =
                                    s.drag_notice_selection(event.position, window);
                                let stopped = s.stop_numeric_selection();
                                let notice_stopped = s.notice_selection.stop();
                                let slider_stopped = stop_slider_drag(&mut s.dragging);
                                if stopped
                                    || notice_stopped
                                    || slider_stopped
                                    || changed
                                    || notice_changed
                                {
                                    cx.notify();
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        );
        root.child(
            deferred(
                canvas(|_, _, _| {}, |_, _, _, _| fixture_evidence::finish())
                    .absolute()
                    .inset_0(),
            )
            .with_priority(100),
        )
    }
}

#[cfg(test)]
mod numeric_and_slider_regression_tests {
    use super::{SliderDragUpdate, format_numeric_value, slider_drag_update, stop_slider_drag};
    use gpui::{MouseButton, MouseMoveEvent};

    #[test]
    fn numeric_text_preserves_fractional_settings_beyond_the_nudge_step() {
        let text = format_numeric_value(1.25);
        assert_eq!(text, "1.25");
        assert_eq!(text.parse::<f64>().unwrap(), 1.25);
        assert_eq!(format_numeric_value(-0.), "0");
    }

    #[test]
    fn slider_drag_ends_on_unpressed_move_and_mouse_up() {
        let mut dragging = Some(());
        let held_left = MouseMoveEvent {
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        };

        assert_eq!(
            slider_drag_update(&mut dragging, &held_left),
            SliderDragUpdate::Continue
        );
        assert!(dragging.is_some());
        assert_eq!(
            slider_drag_update(&mut dragging, &MouseMoveEvent::default()),
            SliderDragUpdate::Ended
        );
        assert!(dragging.is_none());
        assert_eq!(
            slider_drag_update(&mut dragging, &MouseMoveEvent::default()),
            SliderDragUpdate::Idle
        );

        dragging = Some(());
        assert!(stop_slider_drag(&mut dragging));
        assert!(dragging.is_none());
        assert!(!stop_slider_drag(&mut dragging));
    }
}

#[cfg(test)]
mod aec_help_geometry_tests {
    use super::aec_help_bounds;
    use gpui::{Bounds, Pixels, point, px, size};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn enabled_help_matches_original_below_trigger_gap_and_right_alignment() {
        assert_eq!(
            aec_help_bounds(
                rect(742., 168., 18., 18.),
                size(px(800.), px(600.)),
                size(px(260.), px(88.)),
            ),
            Some(rect(500., 193., 260., 88.)),
        );
    }

    #[test]
    fn enabled_help_prefers_left_and_below_until_it_must_flip() {
        let viewport = size(px(720.), px(520.));
        assert_eq!(
            aec_help_bounds(
                rect(100., 100., 18., 18.),
                viewport,
                size(px(260.), px(88.)),
            ),
            Some(rect(100., 125., 260., 88.)),
        );
        assert_eq!(
            aec_help_bounds(
                rect(662., 450., 18., 18.),
                viewport,
                size(px(260.), px(88.)),
            ),
            Some(rect(420., 355., 260., 88.)),
        );
    }

    #[test]
    fn enabled_help_constrains_small_viewports_and_keeps_trigger_gap() {
        assert_eq!(
            aec_help_bounds(
                rect(190., 80., 18., 18.),
                size(px(220.), px(150.)),
                size(px(260.), px(200.)),
            ),
            Some(rect(12., 12., 196., 61.)),
        );
        assert_eq!(
            aec_help_bounds(
                rect(2., 2., 18., 18.),
                size(px(24.), px(24.)),
                size(px(260.), px(88.)),
            ),
            None,
        );
    }
}
