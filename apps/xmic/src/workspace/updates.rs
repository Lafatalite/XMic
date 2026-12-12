//! Official checks, independent direct-file downloads, and explicit transactional installation.
use super::*;
use std::sync::atomic::Ordering;
use xmic_app_runtime::updater::{AvailableUpdate, UpdaterPreferences, UpdaterSnapshot};

impl UpdateAddress {
    pub(super) const ALL: [Self; 3] = [Self::Download, Self::Manifest, Self::Proxy];

    fn index(self) -> usize {
        match self {
            Self::Download => 0,
            Self::Manifest => 1,
            Self::Proxy => 2,
        }
    }

    pub(super) fn input_id(self) -> &'static str {
        match self {
            Self::Download => "updater-download-input",
            Self::Manifest => "updater-source-input",
            Self::Proxy => "updater-proxy-input",
        }
    }

    pub(super) fn placeholder(self) -> &'static str {
        match self {
            Self::Download => "https://example.com/download?file=XMic.exe",
            Self::Manifest => xmic_app_runtime::updater::DEFAULT_MANIFEST_URL,
            Self::Proxy => "http://127.0.0.1:7890",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Download => "download",
            Self::Manifest => "source",
            Self::Proxy => "proxy",
        }
    }

    fn saved(self, preferences: &UpdaterPreferences) -> &Option<String> {
        match self {
            Self::Download => &preferences.direct_url,
            Self::Manifest => &preferences.manifest_url,
            Self::Proxy => &preferences.proxy.address,
        }
    }

    fn set(self, preferences: &mut UpdaterPreferences, value: Option<String>) {
        match self {
            Self::Download => preferences.direct_url = value,
            Self::Manifest => preferences.manifest_url = value,
            Self::Proxy => preferences.proxy.address = value,
        }
    }
}

fn status_key(updater: &UpdaterSnapshot) -> &'static str {
    if updater.check.in_flight {
        "updater.checking"
    } else if updater.check.error.is_some() {
        "updater.checkFailed"
    } else if updater.available(env!("CARGO_PKG_VERSION")).is_some() {
        "updater.updateAvailable"
    } else if updater.check.completed {
        "updater.upToDate"
    } else {
        "updater.notChecked"
    }
}

fn should_offer_banner(visible: bool, eligible: bool, allowance: bool, seen: bool) -> bool {
    visible && eligible && allowance && !seen
}

fn window_visible(window: &Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, IsWindowVisible},
    };
    HasWindowHandle::window_handle(window)
        .ok()
        .is_some_and(|handle| match handle.as_raw() {
            RawWindowHandle::Win32(handle) => unsafe {
                let hwnd = HWND(handle.hwnd.get() as *mut _);
                IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
            },
            _ => false,
        })
}

impl Workspace {
    pub(super) fn available_update(&self) -> Option<&AvailableUpdate> {
        self.snapshot
            .as_ref()?
            .updater
            .available(env!("CARGO_PKG_VERSION"))
    }

    fn dispatch_update(
        &mut self,
        command: ApplicationCommand,
        banner_receipt: bool,
        cx: &mut Context<Self>,
    ) {
        if self.fixture {
            if let Some(snapshot) = &mut self.snapshot {
                let updater = &mut snapshot.updater;
                match command {
                    ApplicationCommand::CheckForUpdates => {
                        updater.check.in_flight = false;
                        updater.check.completed = true;
                        updater.check.error = None;
                    }
                    ApplicationCommand::CancelUpdateCheck => updater.check = Default::default(),
                    ApplicationCommand::AcknowledgeTransferNotice => {
                        updater.transfer.notice = None;
                    }
                    ApplicationCommand::SetUpdaterPreferences(preferences) => {
                        if updater.preferences.effective_manifest_url()
                            != preferences.effective_manifest_url()
                        {
                            updater.check = Default::default();
                        }
                        updater.preferences = preferences;
                        updater.reconcile(env!("CARGO_PKG_VERSION"));
                    }
                    ApplicationCommand::AcknowledgeUpdateBanner => {
                        updater.state.mark_banner_shown(env!("CARGO_PKG_VERSION"))
                    }
                    _ => {}
                }
            }
            cx.notify();
            return;
        }
        let result = self
            .service
            .lock()
            .unwrap()
            .as_ref()
            .ok_or_else(|| "Application is unavailable".to_owned())
            .and_then(|service| service.dispatch(command));
        match result {
            Ok(id) => {
                if banner_receipt {
                    self.updater_banner_receipt = Some(id);
                } else {
                    self.updater_pending = Some(id);
                    self.updater_error = None;
                }
            }
            Err(error) => self.updater_error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn sync_updates(&mut self, visible: bool, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        for pending in [&mut self.updater_pending, &mut self.updater_banner_receipt] {
            if let Some(id) = *pending {
                if let Some(receipt) = snapshot
                    .command_results
                    .iter()
                    .find(|receipt| receipt.id == id)
                {
                    if let Some(error) = &receipt.error {
                        self.updater_error = Some(error.clone());
                    }
                    *pending = None;
                } else if snapshot.completed_command >= id {
                    self.updater_error =
                        Some("Update command result expired; retry the action".into());
                    *pending = None;
                }
            }
        }
        let addresses =
            UpdateAddress::ALL.map(|address| address.saved(&snapshot.updater.preferences).clone());
        for (index, saved) in addresses.iter().enumerate() {
            if self
                .updater_addresses_seen
                .as_ref()
                .map(|seen| &seen[index])
                != Some(saved)
            {
                self.updater_inputs[index]
                    .update(cx, |input, cx| input.set_saved(saved.as_deref(), cx));
            }
        }
        self.updater_addresses_seen = Some(addresses);
        let eligible = self.available_update().is_some();
        let allowance = self
            .snapshot
            .as_ref()
            .unwrap()
            .updater
            .state
            .should_show_banner(env!("CARGO_PKG_VERSION"));
        if !eligible {
            self.update_banner_open = false;
        }
        if self.update_banner_painted.swap(false, Ordering::AcqRel) && !self.update_banner_seen {
            self.update_banner_seen = true;
            self.dispatch_update(ApplicationCommand::AcknowledgeUpdateBanner, true, cx);
        }
        if should_offer_banner(visible, eligible, allowance, self.update_banner_seen) {
            self.update_banner_open = true;
        }
    }

    pub(super) fn update_action(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::UpdateCheck => {
                self.dispatch_update(ApplicationCommand::CheckForUpdates, false, cx)
            }
            Action::UpdateCancel => {
                self.dispatch_update(ApplicationCommand::CancelUpdateCheck, false, cx)
            }
            Action::UpdateAdvanced => self.updater_advanced = !self.updater_advanced,
            Action::UpdateDismiss => self.update_banner_open = false,
            Action::UpdateDownload => {
                let url = self.updater_inputs[UpdateAddress::Download.index()]
                    .read(cx)
                    .value();
                if url.trim().is_empty() {
                    self.updater_error = Some(self.tr("updater.enterDownloadUrl"));
                } else {
                    self.dispatch_update(ApplicationCommand::DownloadFromUrl(url), false, cx);
                }
            }
            Action::UpdateOfficialDownload => {
                self.dispatch_update(ApplicationCommand::DownloadOfficialUpdate, false, cx)
            }
            Action::UpdatePause => {
                self.dispatch_update(ApplicationCommand::PauseFileUpdate, false, cx)
            }
            Action::UpdateResume => {
                self.dispatch_update(ApplicationCommand::ResumeFileUpdate, false, cx)
            }
            Action::UpdateInstall => {
                self.dispatch_update(ApplicationCommand::InstallFileUpdate, false, cx)
            }
            Action::UpdateDiscard => {
                self.dispatch_update(ApplicationCommand::DiscardFileUpdate, false, cx)
            }
            Action::UpdateAcknowledgeNotice => {
                self.dispatch_update(ApplicationCommand::AcknowledgeTransferNotice, false, cx)
            }
            Action::UpdateProxyMode(mode) => {
                if let Some(snapshot) = &self.snapshot {
                    let mut preferences = snapshot.updater.preferences.clone();
                    preferences.proxy.mode = mode;
                    if mode == xmic_app_runtime::update_task::ProxyMode::Http
                        && preferences.proxy.address.is_none()
                    {
                        preferences.proxy.address = Some("http://127.0.0.1:7890".into());
                    }
                    match preferences.validate() {
                        Ok(()) => self.dispatch_update(
                            ApplicationCommand::SetUpdaterPreferences(preferences),
                            false,
                            cx,
                        ),
                        Err(error) => self.updater_error = Some(error),
                    }
                }
            }
            Action::UpdateSaveProxy => {
                if let Some(snapshot) = &self.snapshot {
                    let mut preferences = snapshot.updater.preferences.clone();
                    let address = self.updater_inputs[UpdateAddress::Proxy.index()]
                        .read(cx)
                        .value();
                    preferences.proxy.address = if address.trim().is_empty() {
                        None
                    } else {
                        Some(address)
                    };
                    match preferences.validate() {
                        Ok(()) => self.dispatch_update(
                            ApplicationCommand::SetUpdaterPreferences(preferences),
                            false,
                            cx,
                        ),
                        Err(error) => self.updater_error = Some(error),
                    }
                }
            }
            Action::UpdateStartup(enabled) => {
                if let Some(snapshot) = &self.snapshot {
                    let preferences = UpdaterPreferences {
                        check_on_startup: enabled,
                        ..snapshot.updater.preferences.clone()
                    };
                    self.dispatch_update(
                        ApplicationCommand::SetUpdaterPreferences(preferences),
                        false,
                        cx,
                    );
                }
            }
            Action::UpdateSaveAddress(address) | Action::UpdateResetAddress(address) => {
                if let Some(snapshot) = &self.snapshot {
                    let reset = matches!(action, Action::UpdateResetAddress(_));
                    let text = if reset {
                        String::new()
                    } else {
                        self.updater_inputs[address.index()].read(cx).value()
                    };
                    let mut preferences = snapshot.updater.preferences.clone();
                    address.set(&mut preferences, (!text.is_empty()).then_some(text));
                    if let Err(error) = preferences.validate() {
                        self.updater_error = Some(error);
                        return;
                    }
                    if reset {
                        self.updater_inputs[address.index()]
                            .update(cx, |input, cx| input.set_saved(None, cx));
                    }
                    self.dispatch_update(
                        ApplicationCommand::SetUpdaterPreferences(preferences),
                        false,
                        cx,
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn update_banner(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let Some(available) = self.available_update().filter(|_| self.update_banner_open) else {
            return div().into_any_element();
        };
        let painted = Arc::clone(&self.update_banner_painted);
        let (background, border, title, _) = p.notice_colors(NoticeTone::Info);
        div()
            .id("update-banner")
            .flex_none()
            .px(px(14.))
            .py(px(9.))
            .bg(rgb(background))
            .border_b_1()
            .border_color(rgb(border))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_color(rgb(title))
                    .child(fixture_evidence::text(format!(
                        "{} · v{}",
                        self.tr("updater.bannerAvailable"),
                        available.version
                    ))),
            )
            .child(self.button(
                "update-banner-details",
                self.tr("updater.viewDetails"),
                Action::Nav(3),
                p,
                cx,
            ))
            .child(self.button(
                "update-banner-dismiss",
                self.tr("updater.dismiss"),
                Action::UpdateDismiss,
                p,
                cx,
            ))
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        if window_visible(window) {
                            painted.store(true, Ordering::Release);
                        }
                    },
                )
                .absolute()
                .size(px(1.)),
            )
            .into_any_element()
    }

    fn update_address_editor(&self, address: UpdateAddress, p: Palette, cx: &Context<Self>) -> Div {
        let (label, help) = match address {
            UpdateAddress::Download => ("updater.downloadLabel", "updater.downloadHelp"),
            UpdateAddress::Manifest => ("updater.sourceLabel", "updater.sourceHelp"),
            UpdateAddress::Proxy => ("updater.proxyAddress", "updater.proxyHelp"),
        };
        let mut editor = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight(600.))
                    .child(fixture_evidence::text(self.tr(label))),
            )
            .child(self.updater_inputs[address.index()].clone())
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr(help))),
            );
        if matches!(address, UpdateAddress::Manifest) {
            let preferences = &self.snapshot.as_ref().unwrap().updater.preferences;
            editor = editor
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(self.button(
                            format!("updater-save-{}", address.key()),
                            self.tr("updater.saveAddress"),
                            Action::UpdateSaveAddress(address),
                            p,
                            cx,
                        ))
                        .child(self.button(
                            format!("updater-reset-{}", address.key()),
                            self.tr("updater.restoreAddress"),
                            Action::UpdateResetAddress(address),
                            p,
                            cx,
                        )),
                )
                .child(div().text_size(px(11.)).text_color(rgb(p.secondary)).child(
                    fixture_evidence::text(self.tr(if preferences.manifest_url.is_some() {
                        "updater.customSource"
                    } else {
                        "updater.defaultSource"
                    })),
                ));
        }
        editor
    }

    fn direct_file_editor(&self, p: Palette, cx: &Context<Self>) -> Div {
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight(600.))
                    .child(fixture_evidence::text(self.tr("updater.downloadLabel"))),
            )
            .child(self.updater_inputs[UpdateAddress::Download.index()].clone())
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr("updater.downloadHelp"))),
            )
            .child(self.button(
                "updater-download",
                self.tr("updater.download"),
                Action::UpdateDownload,
                p,
                cx,
            ))
    }

    fn file_update_editor(&self, p: Palette, cx: &Context<Self>) -> Div {
        use xmic_app_runtime::update_task::{TransferPhase, UpdateOrigin};
        let Some(task) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.updater.transfer.task.as_ref())
        else {
            return div();
        };
        let version = task.inspected.as_ref().map(|file| file.version.as_str());
        let origin = match &task.origin {
            UpdateOrigin::DirectFile { .. } => self.tr("updater.directOrigin"),
            UpdateOrigin::Manifest { official: true, .. } => self.tr("updater.officialOrigin"),
            UpdateOrigin::Manifest { .. } => self.tr("updater.manifestOrigin"),
        };
        let mut panel = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(7.))
            .p(px(10.))
            .rounded(px(6.))
            .bg(rgb(p.raised))
            .child(
                div()
                    .font_weight(FontWeight(650.))
                    .child(fixture_evidence::text(format!(
                        "{} · {origin}",
                        self.tr("updater.fileTask")
                    ))),
            );
        if let Some(source) = task.source_origin() {
            panel = panel.child(div().text_size(px(11.)).text_color(rgb(p.muted)).child(
                fixture_evidence::text(format!("{}: {source}", self.tr("updater.downloadSource"))),
            ));
        }
        let phase = match task.phase {
            TransferPhase::Downloading => "updater.phaseDownloading",
            TransferPhase::Paused => "updater.phasePaused",
            TransferPhase::Inspecting => "updater.phaseInspecting",
            TransferPhase::Ready => "updater.phaseReady",
            TransferPhase::Installing => "updater.phaseInstalling",
            TransferPhase::Committed => "updater.phaseCommitted",
            TransferPhase::Failed => "updater.phaseFailed",
        };
        panel = panel.child(
            div()
                .text_size(px(12.))
                .child(fixture_evidence::text(self.tr(phase))),
        );
        if let Some(version) = version {
            panel = panel.child(
                div()
                    .text_size(px(12.))
                    .child(fixture_evidence::text(format!(
                        "{}: v{version}",
                        self.tr("updater.availableVersion")
                    ))),
            );
        }
        if matches!(
            task.phase,
            TransferPhase::Downloading | TransferPhase::Paused
        ) {
            let total = task
                .total
                .map(|total| total.to_string())
                .unwrap_or_else(|| self.tr("updater.unknownSize"));
            panel = panel.child(div().text_size(px(11.)).text_color(rgb(p.muted)).child(
                fixture_evidence::text(format!(
                    "{}: {} / {} bytes",
                    self.tr("updater.downloaded"),
                    task.downloaded,
                    total
                )),
            ));
        }
        if let Some(file) = &task.inspected {
            let trust = if task.official_hash_verified() {
                self.tr("updater.manifestHashMatched")
            } else if file.signed {
                self.tr("updater.signatureValidPublisherUnverified")
            } else {
                self.tr("updater.customSourcePublisherUnverified")
            };
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(trust)),
            );
            panel = panel.child(div().text_size(px(11.)).text_color(rgb(p.muted)).child(
                fixture_evidence::text(format!("Windows x64 · {} bytes", file.size)),
            ));
            panel = panel.child(div().text_size(px(10.)).text_color(rgb(p.muted)).child(
                fixture_evidence::text(format!(
                    "SHA-256: {}\n{}",
                    &file.sha256[..32],
                    &file.sha256[32..]
                )),
            ));
        }
        if let Some(error) = &task.error {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.danger))
                    .child(fixture_evidence::text(error.clone())),
            );
        }
        let controls = match task.phase {
            TransferPhase::Downloading | TransferPhase::Inspecting => Some(self.button(
                "updater-pause",
                self.tr("updater.pause"),
                Action::UpdatePause,
                p,
                cx,
            )),
            TransferPhase::Paused | TransferPhase::Failed => Some(self.button(
                "updater-resume",
                self.tr("updater.resume"),
                Action::UpdateResume,
                p,
                cx,
            )),
            TransferPhase::Ready => Some(self.button(
                "updater-restart-install",
                self.tr("updater.restartInstall"),
                Action::UpdateInstall,
                p,
                cx,
            )),
            TransferPhase::Installing => None,
            TransferPhase::Committed => None,
        };
        if task.phase == TransferPhase::Ready {
            panel = panel.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr("updater.installRecovery"))),
            );
        }
        if let Some(control) = controls {
            panel = panel.child(control);
        }
        if !matches!(
            task.phase,
            TransferPhase::Downloading | TransferPhase::Inspecting | TransferPhase::Installing
        ) {
            panel = panel.child(self.button(
                "updater-discard",
                self.tr("updater.discard"),
                Action::UpdateDiscard,
                p,
                cx,
            ));
        }
        panel
    }

    fn update_proxy_editor(&self, p: Palette, cx: &Context<Self>) -> Div {
        let proxy = &self.snapshot.as_ref().unwrap().updater.preferences.proxy;
        let mut editor = div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight(600.))
                    .child(fixture_evidence::text(self.tr("updater.proxyMode"))),
            )
            .child(
                self.segments(
                    "updater-proxy-mode",
                    xmic_app_runtime::update_task::ProxyMode::ALL
                        .into_iter()
                        .map(|mode| {
                            let key = match mode {
                                xmic_app_runtime::update_task::ProxyMode::System => {
                                    "updater.proxySystem"
                                }
                                xmic_app_runtime::update_task::ProxyMode::Direct => {
                                    "updater.proxyDirect"
                                }
                                xmic_app_runtime::update_task::ProxyMode::Http => {
                                    "updater.proxyHttp"
                                }
                            };
                            (
                                self.tr(key),
                                Action::UpdateProxyMode(mode),
                                proxy.mode == mode,
                            )
                        })
                        .collect(),
                    p,
                    cx,
                ),
            );
        if proxy.mode == xmic_app_runtime::update_task::ProxyMode::Http {
            editor = editor
                .child(self.update_address_editor(UpdateAddress::Proxy, p, cx))
                .child(self.button(
                    "updater-save-proxy",
                    self.tr("updater.saveAddress"),
                    Action::UpdateSaveProxy,
                    p,
                    cx,
                ));
        }
        editor
    }

    pub(super) fn about_updates(&self, p: Palette, cx: &Context<Self>) -> Div {
        let Some(snapshot) = &self.snapshot else {
            return div();
        };
        let updater = &snapshot.updater;
        let available = self.available_update();
        let mut body = div()
            .w_full()
            .flex_none()
            .border_t_1()
            .border_color(rgb(p.line))
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(20.))
            .py(px(16.));
        let details = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight(670.))
                    .child(fixture_evidence::text(self.tr("updater.title"))),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(rgb(if updater.check.error.is_some() {
                        p.danger
                    } else {
                        p.muted
                    }))
                    .child(fixture_evidence::text(self.tr(status_key(updater)))),
            );
        let check = if updater.check.in_flight {
            self.button(
                "updater-cancel",
                self.tr("updater.cancel"),
                Action::UpdateCancel,
                p,
                cx,
            )
        } else {
            self.button(
                "updater-check",
                self.tr("updater.check"),
                Action::UpdateCheck,
                p,
                cx,
            )
        };
        body = body.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .size(px(34.))
                        .rounded(px(10.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgba(p.nav_active_bg))
                        .child(self.icon("refresh-cw", 17., p.accent)),
                )
                .child(details)
                .child(self.button(
                    "updater-advanced",
                    format!(
                        "{} {}",
                        if self.updater_advanced { "−" } else { "+" },
                        self.tr("updater.advanced")
                    ),
                    Action::UpdateAdvanced,
                    p,
                    cx,
                ))
                .child(check),
        );
        if let Some(available) = available {
            let notes: String = available.release_notes.chars().take(2400).collect();
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .p(px(10.))
                    .rounded(px(6.))
                    .bg(rgb(p.raised))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .font_weight(FontWeight(650.))
                            .text_color(rgb(p.accent))
                            .child(fixture_evidence::text(format!(
                                "{}: v{}",
                                self.tr("updater.availableVersion"),
                                available.version
                            ))),
                    )
                    .child(div().text_size(px(12.)).line_height(px(18.)).child(
                        fixture_evidence::text(if notes.trim().is_empty() {
                            self.tr("updater.notesEmpty")
                        } else {
                            notes
                        }),
                    ))
                    .child(self.button(
                        "updater-download-official",
                        self.tr("updater.downloadOfficial"),
                        Action::UpdateOfficialDownload,
                        p,
                        cx,
                    )),
            );
        }
        if let Some(notice) = updater.transfer.notice.as_deref() {
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .p(px(9.))
                    .rounded(px(6.))
                    .bg(rgb(p.raised))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(rgb(p.secondary))
                            .child(fixture_evidence::text(notice.to_owned())),
                    )
                    .child(self.button(
                        "updater-notice-dismiss",
                        self.tr("updater.dismissNotice"),
                        Action::UpdateAcknowledgeNotice,
                        p,
                        cx,
                    )),
            );
        }
        for error in [
            self.updater_error.as_deref(),
            updater.check.error.as_deref(),
            updater.load_error.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            body = body.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(px(12.))
                    .text_color(rgb(p.danger))
                    .child(fixture_evidence::text(error.to_owned())),
            );
        }
        if !updater.state.failed_targets.is_empty() {
            body = body.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(fixture_evidence::text(self.tr("updater.failedTargets"))),
            );
        }
        if updater.transfer.task.is_some() {
            body = body.child(self.file_update_editor(p, cx));
        }
        if self.updater_advanced {
            body = body.child(
                self.reveal(
                    div()
                        .border_t_1()
                        .border_color(rgb(p.line))
                        .pt(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(self.direct_file_editor(p, cx))
                        .child(self.button(
                            "updater-automatic",
                            self.tr("updater.automatic"),
                            Action::UpdateStartup(!updater.preferences.check_on_startup),
                            p,
                            cx,
                        ))
                        .child(self.update_address_editor(UpdateAddress::Manifest, p, cx))
                        .child(self.update_proxy_editor(p, cx)),
                    "update-advanced-options",
                ),
            );
        }
        fixture_evidence::anchor("about-updates", body)
    }

    pub fn update_confirmation_result(&mut self, success: bool, cx: &mut Context<Self>) {
        let message = self.tr("updater.confirmationFailed");
        if success {
            if self.updater_error.as_deref() == Some(message.as_str()) {
                self.updater_error = None;
            }
        } else {
            self.updater_error = Some(message);
        }
        cx.notify();
    }

    pub(super) fn update_fixture_scenario(&mut self) {
        use xmic_app_runtime::updater::{AvailableUpdate, Distribution, UpdatePackage};
        let scenario = std::env::var("XMIC_UI_FIXTURE_SCENARIO").unwrap_or_default();
        if !scenario.starts_with("update-") {
            return;
        }
        let updater = &mut self.snapshot.as_mut().unwrap().updater;
        updater.check.completed = true;
        if matches!(scenario.as_str(), "update-direct" | "update-ready") {
            updater.preferences.direct_url =
                Some("https://updates.example.test/XMic.exe?channel=stable".into());
        }
        if scenario == "update-ready" {
            use xmic_app_runtime::{
                update_file::InspectedFile,
                update_task::{FileUpdateTask, TransferPhase, UpdateOrigin},
            };
            let mut task = FileUpdateTask::new(UpdateOrigin::DirectFile {
                url: updater.preferences.direct_url.clone().unwrap(),
            })
            .unwrap();
            task.phase = TransferPhase::Ready;
            task.downloaded = 17_000_000;
            task.total = Some(task.downloaded);
            task.inspected = Some(InspectedFile {
                version: "99.0.0".into(),
                size: task.downloaded,
                sha256: "a".repeat(64),
                update_protocol: Some(xmic_app_runtime::update_file::UPDATE_PROTOCOL.into()),
                signed: false,
            });
            updater.transfer.task = Some(task);
        }
        if matches!(
            scenario.as_str(),
            "update-available" | "update-advanced" | "update-banner" | "update-direct"
        ) {
            updater.state.available = Some(AvailableUpdate {
                source_url: updater.preferences.effective_manifest_url(), version: "99.0.0".into(),
                release_notes: "A synthetic stable release for checking the update interface.\n用于验证更新界面的模拟稳定版本。".into(),
                package: UpdatePackage { distribution: Distribution::Standalone, url: "https://updates.example.test/XMic.exe".into(), sha256: "a".repeat(64), size: 10 },
            });
        }
        if scenario == "update-advanced" {
            self.updater_advanced = true;
        }
        if scenario == "update-checking" {
            updater.check.in_flight = true;
        }
        if scenario == "update-error" {
            updater.check.error = Some("Synthetic update source error (HTTP 503)".into());
            self.updater_advanced = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{UpdateAddress, should_offer_banner, status_key};
    use xmic_app_runtime::updater::UpdaterSnapshot;

    #[test]
    fn address_editors_have_unique_ids_and_preserve_independent_preferences() {
        let mut ids = std::collections::HashSet::new();
        let mut preferences = xmic_app_runtime::updater::UpdaterPreferences::default();
        for address in UpdateAddress::ALL {
            assert!(ids.insert(address.input_id()));
            address.set(
                &mut preferences,
                Some(match address {
                    UpdateAddress::Download => "https://updates.example.test/XMic.exe".into(),
                    UpdateAddress::Manifest => "https://updates.example.test/update.json".into(),
                    UpdateAddress::Proxy => "http://127.0.0.1:7890".into(),
                }),
            );
        }
        let manifest = preferences.manifest_url.clone();
        let proxy = preferences.proxy.address.clone();
        UpdateAddress::Download.set(&mut preferences, None);
        assert!(preferences.direct_url.is_none());
        assert_eq!(preferences.manifest_url, manifest);
        assert_eq!(preferences.proxy.address, proxy);
        assert_eq!(UpdateAddress::Manifest.saved(&preferences), &manifest);
        assert_eq!(UpdateAddress::Proxy.saved(&preferences), &proxy);
    }

    #[test]
    fn direct_link_editor_is_independent_from_official_manifest_settings() {
        let mut preferences = xmic_app_runtime::updater::UpdaterPreferences {
            manifest_url: Some("https://updates.example.test/update.json".into()),
            direct_url: Some("https://updates.example.test/old.exe".into()),
            ..Default::default()
        };
        let manifest = preferences.manifest_url.clone();
        UpdateAddress::Download.set(
            &mut preferences,
            Some("https://updates.example.test/new.exe".into()),
        );
        assert_eq!(preferences.manifest_url, manifest);
        assert_eq!(
            preferences.direct_url.as_deref(),
            Some("https://updates.example.test/new.exe")
        );
    }

    #[test]
    fn hidden_windows_and_consumed_allowances_never_offer_a_banner() {
        assert!(should_offer_banner(true, true, true, false));
        assert!(!should_offer_banner(false, true, true, false));
        assert!(!should_offer_banner(true, false, true, false));
        assert!(!should_offer_banner(true, true, false, false));
        assert!(!should_offer_banner(true, true, true, true));
    }

    #[test]
    fn update_status_distinguishes_unchecked_checking_errors_and_completed_checks() {
        let mut updater = UpdaterSnapshot::default();
        assert_eq!(status_key(&updater), "updater.notChecked");
        updater.check.completed = true;
        assert_eq!(status_key(&updater), "updater.upToDate");
        updater.check.error = Some("fixture".into());
        assert_eq!(status_key(&updater), "updater.checkFailed");
        updater.check.in_flight = true;
        assert_eq!(status_key(&updater), "updater.checking");
    }
}
