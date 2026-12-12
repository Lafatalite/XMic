//! Serialized application commands and cached snapshots for native UI hosts.
//! User commands and telemetry run off the UI thread. Windows lifecycle events have an independent listener.
use crate::{
    endpoint_cache::EndpointCache,
    engine_client::EngineController,
    lifecycle::{LifecycleController, LifecyclePreferencesStore, LifecycleStatus},
    preferences::UiPreferences,
    runtime::{prepare_runtime, AppMode, RuntimePaths, RuntimeSession},
    updater::{
        Distribution, UpdateCheckState, UpdateManifest, UpdaterPreferences, UpdaterSnapshot,
        UpdaterStore,
    },
    updater_client::RequestControl,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use xmic_engine_protocol::{EngineSettings, EngineStatus};
use xmic_platform_windows::{start_system_lifecycle_monitor, SystemLifecycleMonitor};

#[derive(Clone)]
pub struct CommandResult {
    pub id: u64,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct ApplicationSnapshot {
    pub command_results: std::collections::VecDeque<CommandResult>,
    pub diagnostics: serde_json::Value,
    pub engine: EngineStatus,
    pub lifecycle: LifecycleStatus,
    pub ui: UiPreferences,
    pub completed_command: u64,
    pub service_error: Option<String>,
    pub command_error: Option<String>,
    pub speech_notice_pending: bool,
    pub updater: UpdaterSnapshot,
}

pub enum ApplicationCommand {
    Start,
    Stop,
    Refresh,
    Apply(Box<EngineSettings>),
    SetUiPreferences(UiPreferences),
    SetLaunchAtLogin(bool),
    SetStartupPreferences {
        start_in_tray: bool,
        start_engine_on_launch: bool,
    },
    AcknowledgeSpeechNotice,
    CheckForUpdates,
    CancelUpdateCheck,
    AcknowledgeUpdateBanner,
    SetUpdaterPreferences(UpdaterPreferences),
    SetUpdaterState(Box<crate::updater::UpdaterState>),
    DownloadFromUrl(String),
    DownloadOfficialUpdate,
    PauseFileUpdate,
    ResumeFileUpdate,
    DiscardFileUpdate,
    AcknowledgeTransferNotice,
    InstallFileUpdate,
}

pub struct ApplicationService {
    commands: SyncSender<(u64, ApplicationCommand)>,
    next_command: Mutex<u64>,
    snapshot: Arc<Mutex<Option<ApplicationSnapshot>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<(), String>>>,
}

impl ApplicationService {
    pub fn start(paths: RuntimePaths, dsp_override: Option<PathBuf>) -> Result<Self, String> {
        let (commands, receiver) = mpsc::sync_channel(16);
        let snapshot = Arc::new(Mutex::new(None));
        let shared = snapshot.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker = thread::Builder::new()
            .name("xmic-application".into())
            .spawn(move || {
                let result = Worker::new(paths, dsp_override);
                let mut worker = match result {
                    Ok(worker) => worker,
                    Err(error) => return Err(error),
                };
                worker.publish(&shared);
                let mut next_poll = Instant::now();
                while !worker_stop.load(Ordering::Acquire) {
                    if Instant::now() >= next_poll {
                        worker.refresh_and_publish(&shared);
                        next_poll = Instant::now() + Duration::from_secs(1);
                    }
                    let wait = next_poll
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(100));
                    match receiver.recv_timeout(wait) {
                        Ok((id, command)) => worker.apply_and_publish(id, command, &shared),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                worker.shutdown();
                Ok(())
            })
            .map_err(|e| format!("start application worker: {e}"))?;
        Ok(Self {
            next_command: Mutex::new(1),
            commands,
            snapshot,
            stop,
            worker: Some(worker),
        })
    }

    /// A cheap cached read; `None` means startup is still in progress.
    pub fn snapshot(&self) -> Option<ApplicationSnapshot> {
        self.snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn dispatch(&self, command: ApplicationCommand) -> Result<u64, String> {
        let mut next = self.next_command.lock().unwrap_or_else(|e| e.into_inner());
        let id = *next;
        self.commands
            .try_send((id, command))
            .map_err(|error| match error {
                TrySendError::Full(_) => "application command queue is full".to_owned(),
                TrySendError::Disconnected(_) => "application worker has stopped".to_owned(),
            })?;
        *next += 1;
        Ok(id)
    }

    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn shutdown(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker
                .join()
                .map_err(|_| "application worker panicked".to_owned())??;
        }
        Ok(())
    }
}

impl Drop for ApplicationService {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

struct UpdateCheckTask {
    source_url: String,
    control: RequestControl,
    receiver: Receiver<Result<UpdateManifest, String>>,
    worker: JoinHandle<()>,
}

impl UpdateCheckTask {
    fn retire(self) {
        Self::retire_thread(self.control, self.worker);
    }

    fn retire_thread(control: RequestControl, worker: JoinHandle<()>) {
        control.cancel();
        if worker.is_finished() {
            let _ = worker.join();
            return;
        }
        // The network worker owns synchronous WinHTTP handles. Retain its JoinHandle without
        // blocking application shutdown or closing an in-use handle from another thread.
        static REAPER: OnceLock<Option<mpsc::Sender<JoinHandle<()>>>> = OnceLock::new();
        static RETAINED: OnceLock<Mutex<Vec<JoinHandle<()>>>> = OnceLock::new();
        let sender = REAPER.get_or_init(|| {
            let (sender, receiver) = mpsc::channel::<JoinHandle<()>>();
            thread::Builder::new()
                .name("xmic-update-reaper".into())
                .spawn(move || {
                    for worker in receiver {
                        let _ = worker.join();
                    }
                })
                .ok()
                .map(|_| sender)
        });
        let worker = match sender {
            Some(sender) => match sender.send(worker) {
                Ok(()) => return,
                Err(error) => error.0,
            },
            None => worker,
        };
        RETAINED
            .get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(worker);
    }
}

fn update_distribution(paths: &RuntimePaths) -> Result<Distribution, String> {
    if paths.mode == AppMode::Portable {
        return Ok(Distribution::Portable);
    }
    xmic_platform_windows::is_registered_install(&paths.executable).map(|installed| {
        if installed {
            Distribution::Installer
        } else {
            Distribution::Standalone
        }
    })
}

fn migrate_update_access(
    preferences: &mut UpdaterPreferences,
    config: &std::path::Path,
) -> Result<Option<String>, String> {
    use crate::updater::UpdateAccessMode;
    if preferences.access_mode == UpdateAccessMode::Default
        && preferences.download_url.is_none()
        && preferences.mirror_prefix.is_none()
    {
        return Ok(None);
    }
    let settings = config.join(crate::updater::SETTINGS_FILE_NAME);
    let backup = config.join("updater-settings.before-direct-files.json");
    if settings.exists() && !backup.exists() {
        std::fs::copy(&settings, &backup).map_err(|e| format!("back up update settings: {e}"))?;
    }
    let effective = preferences.effective_manifest_url();
    if preferences.access_mode == UpdateAccessMode::Mirror {
        preferences.manifest_url = Some(effective);
    }
    if preferences.direct_url.is_none() {
        preferences.direct_url = preferences
            .download_url
            .as_ref()
            .filter(|url| !url.contains(['{', '}']))
            .cloned();
    }
    preferences.access_mode = UpdateAccessMode::Default;
    preferences.download_url = None;
    preferences.mirror_prefix = None;
    Ok(Some("Update settings migrated: use From link for executable URLs and Advanced options for a network proxy. URL templates and mirror prefixes are no longer applied.".into()))
}

struct FileUpdateWorker {
    id: String,
    control: RequestControl,
    receiver: Receiver<crate::update_task::FileUpdateTask>,
    worker: JoinHandle<()>,
}

struct Worker {
    engine: Arc<EngineController>,
    lifecycle: Arc<LifecycleController>,
    endpoints: EndpointCache,
    monitor: Option<LifecycleListener>,
    runtime: RuntimeSession,
    updater_store: UpdaterStore,
    updater: UpdaterSnapshot,
    update_check: Option<UpdateCheckTask>,
    file_update: Option<FileUpdateWorker>,
    snapshot: ApplicationSnapshot,
    stopped: bool,
    #[cfg(test)]
    test_launch_at_login: Option<bool>,
}

impl Worker {
    fn new(paths: RuntimePaths, dsp_override: Option<PathBuf>) -> Result<Self, String> {
        let runtime = prepare_runtime(paths, dsp_override)?;
        let updater_store = UpdaterStore::new(runtime.paths.config_dir.clone());
        let mut updater = updater_store.load();
        let migration = migrate_update_access(&mut updater.preferences, &runtime.paths.config_dir)?;
        if migration.is_some() {
            updater_store.save_preferences(&updater.preferences)?;
        }
        updater.transfer = crate::update_task::TransferStore::new(runtime.paths.config_dir.clone())
            .load(env!("CARGO_PKG_VERSION"));
        if let Some(message) = migration {
            updater.transfer.notice = Some(message);
        }
        match update_distribution(&runtime.paths) {
            Ok(distribution) => updater.distribution = distribution,
            Err(error) => {
                updater.state.available = None;
                updater.state.download = None;
                updater.load_error = Some(error);
            }
        }
        if updater.reconcile(env!("CARGO_PKG_VERSION")) {
            if let Err(error) = updater_store.save_state(&updater.state) {
                updater.load_error = Some(error);
            }
        }
        let lifecycle = Arc::new(LifecycleController::new(LifecyclePreferencesStore::new(
            runtime.paths.config_dir.join("app-preferences.json"),
        )));
        let engine = Arc::new(EngineController::new(
            runtime.helper_executable.clone(),
            runtime.selection.path.clone(),
            runtime.selection_guard_error(),
            runtime.paths.config_dir.clone(),
            lifecycle.start_engine_on_launch(),
        )?);
        let monitor = match LifecycleListener::start(engine.clone(), lifecycle.clone()) {
            Ok(listener) => Some(listener),
            Err(error) => {
                lifecycle.monitor_failed(&engine, error);
                None
            }
        };
        lifecycle.refresh_engine_availability(&engine);
        let startup = xmic_platform_windows::launch_at_login_enabled();
        let (launch_at_login, service_error) = match startup {
            Ok(value) => (value, None),
            Err(error) => (false, Some(error)),
        };
        let snapshot = ApplicationSnapshot {
            command_results: Default::default(),
            diagnostics: serde_json::to_value(crate::diagnostics::application_diagnostics(
                &runtime,
                engine.cached_status().dsp_validation,
            ))
            .map_err(|e| e.to_string())?,
            engine: engine.cached_status(),
            lifecycle: lifecycle.status(launch_at_login),
            ui: lifecycle.ui_preferences(),
            completed_command: 0,
            service_error,
            command_error: None,
            speech_notice_pending: false,
            updater: updater.clone(),
        };
        let mut worker = Self {
            engine,
            lifecycle,
            endpoints: EndpointCache::new(),
            monitor,
            runtime,
            updater_store,
            updater,
            update_check: None,
            file_update: None,
            snapshot,
            stopped: false,
            #[cfg(test)]
            test_launch_at_login: None,
        };
        if worker.updater.preferences.check_on_startup {
            if let Err(error) = worker.start_update_check() {
                worker.updater.check.error = Some(error);
                worker.snapshot.updater = worker.updater.clone();
            }
        }
        Ok(worker)
    }

    fn start_update_check(&mut self) -> Result<(), String> {
        if self.update_check.is_some() {
            return Err("update check is already running".to_owned());
        }
        self.updater.distribution = update_distribution(&self.runtime.paths)?;
        self.updater.preferences.validate()?;
        let source_url = self.updater.preferences.effective_manifest_url();
        let request_source = source_url.clone();
        let control = RequestControl::new();
        let request_control = control.clone();
        let (sender, receiver) = mpsc::channel();
        let proxy = self.updater.preferences.proxy.clone();
        let worker = thread::Builder::new()
            .name("xmic-update-check".into())
            .spawn(move || {
                let _ = sender.send(crate::updater_client::fetch_manifest_with_proxy(
                    &request_source,
                    &proxy,
                    &request_control,
                ));
            })
            .map_err(|error| format!("start update check: {error}"))?;
        self.update_check = Some(UpdateCheckTask {
            source_url,
            control,
            receiver,
            worker,
        });
        self.updater.check = UpdateCheckState {
            in_flight: true,
            completed: false,
            error: None,
        };
        self.snapshot.updater = self.updater.clone();
        Ok(())
    }

    fn cancel_update_check(&mut self) {
        if let Some(task) = self.update_check.take() {
            task.retire();
        }
        self.updater.check = UpdateCheckState::default();
        self.snapshot.updater = self.updater.clone();
    }

    fn poll_update_check(&mut self) {
        let result = {
            let Some(task) = self.update_check.as_ref() else {
                return;
            };
            match task.receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => task.control.check().err().map(Err),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("update check worker stopped unexpectedly".to_owned()))
                }
            }
        };
        let Some(result) = result else {
            return;
        };
        let task = self.update_check.take().unwrap();
        let source_url = task.source_url.clone();
        task.retire();
        self.updater.check.in_flight = false;
        self.updater.check.completed = true;
        if source_url != self.updater.preferences.effective_manifest_url() {
            self.snapshot.updater = self.updater.clone();
            return;
        }
        match result {
            Ok(manifest) => {
                match manifest.candidate(
                    &source_url,
                    env!("CARGO_PKG_VERSION"),
                    self.updater.distribution,
                    &self.updater.state,
                ) {
                    Ok(candidate) => {
                        let mut updater = self.updater.clone();
                        updater.state.available = candidate.map(Into::into);
                        updater.reconcile(env!("CARGO_PKG_VERSION"));
                        match self.updater_store.save_state(&updater.state) {
                            Ok(()) => {
                                self.updater.state = updater.state;
                                self.updater.check.error = None;
                            }
                            Err(error) => self.updater.check.error = Some(error),
                        }
                    }
                    Err(error) => self.updater.check.error = Some(error),
                }
            }
            Err(error) => self.updater.check.error = Some(error),
        }
        self.snapshot.updater = self.updater.clone();
    }
    fn begin_file_update(
        &mut self,
        origin: crate::update_task::UpdateOrigin,
    ) -> Result<(), String> {
        if self.file_update.is_some() || self.updater.transfer.task.is_some() {
            return Err("discard the current file update before starting another download".into());
        }
        if crate::update_install::pending(&self.runtime.paths.config_dir)? {
            return Err("an update installation is already in progress".into());
        }
        let task = crate::update_task::FileUpdateTask::new(origin)?;
        if let crate::update_task::UpdateOrigin::DirectFile { url } = &task.origin {
            let preferences = UpdaterPreferences {
                direct_url: Some(url.clone()),
                ..self.updater.preferences.clone()
            };
            self.updater_store.save_preferences(&preferences)?;
            self.updater.preferences = preferences;
        }
        self.start_file_worker(task)
    }

    fn start_file_worker(
        &mut self,
        mut task: crate::update_task::FileUpdateTask,
    ) -> Result<(), String> {
        task.phase = crate::update_task::TransferPhase::Downloading;
        task.error = None;
        let store = crate::update_task::TransferStore::new(self.runtime.paths.config_dir.clone());
        store.save(&task)?;
        let control = RequestControl::download();
        let request_control = control.clone();
        let (sender, receiver) = mpsc::channel();
        let id = task.id.clone();
        let requested = task.clone();
        let proxy = self.updater.preferences.proxy.clone();
        let worker = thread::Builder::new()
            .name("xmic-file-download".into())
            .spawn(move || {
                crate::update_download::run(
                    requested,
                    store,
                    proxy,
                    env!("CARGO_PKG_VERSION").into(),
                    request_control,
                    sender,
                );
            })
            .map_err(|e| format!("start file download: {e}"))?;
        self.file_update = Some(FileUpdateWorker {
            id,
            control,
            receiver,
            worker,
        });
        self.updater.transfer.task = Some(task);
        self.updater.transfer.worker_running = true;
        self.updater.transfer.notice = None;
        self.snapshot.updater = self.updater.clone();
        Ok(())
    }

    fn poll_file_update(&mut self) {
        use crate::update_task::TransferPhase;
        let Some(worker) = self.file_update.take() else {
            return;
        };
        let mut finished = false;
        loop {
            match worker.receiver.try_recv() {
                Ok(task) => {
                    if task.id != worker.id
                        || self
                            .updater
                            .transfer
                            .task
                            .as_ref()
                            .is_none_or(|current| current.id != worker.id)
                    {
                        continue;
                    }
                    if worker.control.cancelled() && task.active() {
                        continue;
                    }
                    finished = !matches!(
                        task.phase,
                        TransferPhase::Downloading | TransferPhase::Inspecting
                    );
                    self.updater.transfer.task = Some(task);
                    if finished {
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished = true;
                    if let Some(task) = &mut self.updater.transfer.task {
                        if task.active() {
                            task.phase = TransferPhase::Failed;
                            task.error = Some("file download worker stopped unexpectedly".into());
                        }
                    }
                    break;
                }
            }
        }
        if finished {
            UpdateCheckTask::retire_thread(worker.control, worker.worker);
            self.updater.transfer.worker_running = false;
            if let Some(task) = &self.updater.transfer.task {
                if let Err(error) =
                    crate::update_task::TransferStore::new(self.runtime.paths.config_dir.clone())
                        .save(task)
                {
                    self.updater.transfer.notice = Some(error);
                }
            }
        } else {
            self.file_update = Some(worker);
        }
        self.snapshot.updater = self.updater.clone();
    }

    fn resume_file_update(&mut self) -> Result<(), String> {
        if self.file_update.is_some() {
            return Err("wait for the current download request to stop".into());
        }
        let mut task = self
            .updater
            .transfer
            .task
            .clone()
            .ok_or("there is no paused file update")?;
        if !matches!(
            task.phase,
            crate::update_task::TransferPhase::Paused | crate::update_task::TransferPhase::Failed
        ) {
            return Err("this update cannot be resumed".into());
        }
        task.inspected = None;
        self.start_file_worker(task)
    }

    fn discard_file_update(&mut self) -> Result<(), String> {
        if self.file_update.is_some() || self.updater.transfer.install_request.is_some() {
            return Err("stop the current operation first".into());
        }
        let store = crate::update_task::TransferStore::new(self.runtime.paths.config_dir.clone());
        store.clear()?;
        if let Some(task) = &self.updater.transfer.task {
            let cache = store.cache_dir(&task.id)?;
            if cache.exists() {
                std::fs::remove_dir_all(cache)
                    .map_err(|e| format!("remove cached file update: {e}"))?;
            }
        }
        self.updater.transfer.task = None;
        self.updater.transfer.notice = None;
        self.snapshot.updater = self.updater.clone();
        Ok(())
    }

    fn prepare_file_install(&mut self) -> Result<(), String> {
        if self.file_update.is_some() {
            return Err("wait for file inspection to finish".into());
        }
        let task = self
            .updater
            .transfer
            .task
            .as_ref()
            .ok_or("download an update first")?;
        let directory =
            crate::update_install::prepare(&self.runtime.paths, task, self.updater.distribution)?;
        let mut task = task.clone();
        task.phase = crate::update_task::TransferPhase::Installing;
        if let Err(error) =
            crate::update_task::TransferStore::new(self.runtime.paths.config_dir.clone())
                .save(&task)
        {
            let _ = crate::update_install::cancel_prepared(&directory);
            return Err(error);
        }
        if let Err(error) = crate::update_install::launch_prepared(&directory) {
            let _ = crate::update_install::cancel_prepared(&directory);
            let mut ready = task;
            ready.phase = crate::update_task::TransferPhase::Ready;
            let _ = crate::update_task::TransferStore::new(self.runtime.paths.config_dir.clone())
                .save(&ready);
            self.updater.transfer.task = Some(ready);
            self.snapshot.updater = self.updater.clone();
            return Err(error);
        }
        self.updater.transfer.task = Some(task);
        self.updater.transfer.install_request = Some(directory);
        self.snapshot.updater = self.updater.clone();
        Ok(())
    }

    fn read_launch_at_login(&self) -> Result<bool, String> {
        #[cfg(test)]
        if let Some(enabled) = self.test_launch_at_login {
            return Ok(enabled);
        }
        xmic_platform_windows::launch_at_login_enabled()
    }

    fn refresh(&mut self) {
        self.poll_update_check();
        self.poll_file_update();
        self.snapshot.service_error = None;
        let engine = &self.snapshot.engine;
        let waiting_for_devices = engine.desired_enabled
            && engine.state != xmic_engine_protocol::EngineState::Processing
            && (!crate::route_validation::processing_route_ready(
                &engine.settings,
                &engine.endpoints,
            ) || engine.primary_reason.as_ref().is_some_and(|reason| {
                use xmic_engine_protocol::PrimaryReasonCode::*;
                matches!(
                    reason.code,
                    WaitingForCapture
                        | WaitingForPlayback
                        | WaitingForVirtualOutput
                        | AudioDeviceFailure
                )
            }));
        match self.endpoints.poll(waiting_for_devices) {
            Ok(endpoints) => {
                let status = self.engine.status(endpoints.as_ref().clone());
                self.lifecycle.synchronize_engine_state(
                    status.session_active(),
                    status.configuration_issue().cloned(),
                );
                self.snapshot.engine = status;
            }
            Err(error) => self.snapshot.service_error = Some(error),
        }
        self.lifecycle.refresh_engine_availability(&self.engine);
        let launch_at_login = match self.read_launch_at_login() {
            Ok(value) => value,
            Err(error) => {
                self.snapshot.service_error = Some(error);
                self.snapshot.lifecycle.launch_at_login
            }
        };
        self.snapshot.lifecycle = self.lifecycle.status(launch_at_login);
        self.snapshot.diagnostics =
            serde_json::to_value(crate::diagnostics::application_diagnostics(
                &self.runtime,
                self.snapshot.engine.dsp_validation.clone(),
            ))
            .unwrap_or(serde_json::Value::Null);
        self.snapshot.ui = self.lifecycle.ui_preferences();
        self.snapshot.speech_notice_pending |= self.engine.take_notification_probe_notice();
    }

    fn refresh_and_publish(&mut self, shared: &Mutex<Option<ApplicationSnapshot>>) {
        self.refresh();
        self.publish(shared);
    }

    fn apply_and_publish(
        &mut self,
        id: u64,
        command: ApplicationCommand,
        shared: &Mutex<Option<ApplicationSnapshot>>,
    ) {
        let refresh_requested = matches!(command, ApplicationCommand::Refresh);
        // Start and Apply check WASAPI directly. Don't follow either with a stale route snapshot.
        if matches!(
            command,
            ApplicationCommand::Refresh | ApplicationCommand::Start | ApplicationCommand::Apply(_)
        ) {
            self.endpoints.invalidate();
        }
        let result = match command {
            ApplicationCommand::Start => self.lifecycle.start_manually(&self.engine),
            ApplicationCommand::Stop => self.lifecycle.stop_manually(&self.engine),
            ApplicationCommand::Refresh => {
                self.refresh();
                self.snapshot.service_error.clone().map_or(Ok(()), Err)
            }
            ApplicationCommand::Apply(settings) => self
                .engine
                .update_settings(*settings)
                .map(|()| self.lifecycle.clear_last_error()),
            ApplicationCommand::SetUiPreferences(ui) => self.lifecycle.set_ui_preferences(ui),
            ApplicationCommand::SetLaunchAtLogin(enabled) => {
                xmic_platform_windows::set_launch_at_login(&self.runtime.paths.executable, enabled)
            }
            ApplicationCommand::SetStartupPreferences {
                start_in_tray,
                start_engine_on_launch,
            } => self
                .lifecycle
                .set_startup_preferences(start_in_tray, start_engine_on_launch),
            ApplicationCommand::AcknowledgeSpeechNotice => {
                self.snapshot.speech_notice_pending = false;
                Ok(())
            }
            ApplicationCommand::CheckForUpdates => self.start_update_check(),
            ApplicationCommand::CancelUpdateCheck => {
                self.cancel_update_check();
                Ok(())
            }
            ApplicationCommand::AcknowledgeUpdateBanner => {
                if self
                    .updater
                    .state
                    .should_show_banner(env!("CARGO_PKG_VERSION"))
                {
                    let mut state = self.updater.state.clone();
                    state.mark_banner_shown(env!("CARGO_PKG_VERSION"));
                    self.updater_store.save_state(&state).map(|()| {
                        self.updater.state = state;
                        self.snapshot.updater = self.updater.clone();
                    })
                } else {
                    Ok(())
                }
            }
            ApplicationCommand::SetUpdaterPreferences(preferences) => self
                .updater_store
                .save_preferences(&preferences)
                .and_then(|()| {
                    if self.updater.preferences.effective_manifest_url()
                        != preferences.effective_manifest_url()
                        || self.updater.preferences.proxy != preferences.proxy
                    {
                        self.cancel_update_check();
                    }
                    self.updater.preferences = preferences;
                    self.updater.load_error = None;
                    let result = if self.updater.reconcile(env!("CARGO_PKG_VERSION")) {
                        self.updater_store.save_state(&self.updater.state)
                    } else {
                        Ok(())
                    };
                    if let Err(error) = &result {
                        self.updater.load_error = Some(error.clone());
                    }
                    self.snapshot.updater = self.updater.clone();
                    result
                }),
            ApplicationCommand::DownloadFromUrl(url) => {
                self.begin_file_update(crate::update_task::UpdateOrigin::DirectFile { url })
            }
            ApplicationCommand::DownloadOfficialUpdate => {
                match self.updater.available(env!("CARGO_PKG_VERSION")).cloned() {
                    Some(available) => (|| {
                        let package = self
                            .updater
                            .download_package(env!("CARGO_PKG_VERSION"))?
                            .ok_or("the selected official update is no longer available")?;
                        let official = self.updater.preferences.access_mode
                            == crate::updater::UpdateAccessMode::Default
                            && self.updater.preferences.manifest_url.is_none()
                            && available.source_url == crate::updater::DEFAULT_MANIFEST_URL;
                        self.begin_file_update(crate::update_task::UpdateOrigin::Manifest {
                            source_url: available.source_url,
                            version: available.version,
                            distribution: available.package.distribution,
                            package_url: package.url,
                            official,
                        })
                    })(),
                    None => Err("check for an official update first".into()),
                }
            }
            ApplicationCommand::PauseFileUpdate => {
                if let Some(worker) = &self.file_update {
                    worker.control.cancel();
                }
                Ok(())
            }
            ApplicationCommand::ResumeFileUpdate => self.resume_file_update(),
            ApplicationCommand::DiscardFileUpdate => self.discard_file_update(),
            ApplicationCommand::AcknowledgeTransferNotice => {
                crate::update_task::TransferStore::new(self.runtime.paths.config_dir.clone())
                    .clear_notice()
                    .map(|()| {
                        self.updater.transfer.notice = None;
                        self.snapshot.updater = self.updater.clone();
                    })
            }
            ApplicationCommand::InstallFileUpdate => self.prepare_file_install(),
            ApplicationCommand::SetUpdaterState(state) => {
                match self.updater_store.save_state(&state) {
                    Ok(()) => {
                        self.updater.state = *state;
                        self.updater.load_error = None;
                        self.snapshot.updater = self.updater.clone();
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            }
        };
        self.snapshot.completed_command = id;
        self.snapshot.command_error = result.err();
        self.snapshot.command_results.push_back(CommandResult {
            id,
            error: self.snapshot.command_error.clone(),
        });
        while self.snapshot.command_results.len() > 32 {
            self.snapshot.command_results.pop_front();
        }
        if !refresh_requested {
            self.refresh();
        }
        self.publish(shared);
    }

    fn publish(&self, shared: &Mutex<Option<ApplicationSnapshot>>) {
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.snapshot.clone());
    }

    fn shutdown(&mut self) {
        if !self.stopped {
            self.stopped = true;
            if let Some(mut monitor) = self.monitor.take() {
                monitor.shutdown();
            }
            self.lifecycle.shutdown(&self.engine);
            self.engine.shutdown();
            self.runtime.cleanup();
            self.cancel_update_check();
            if let Some(task) = self.file_update.take() {
                task.control.cancel();
                UpdateCheckTask::retire_thread(task.control, task.worker);
                if let Some(record) = &mut self.updater.transfer.task {
                    record.phase = crate::update_task::TransferPhase::Paused;
                    let _ = crate::update_task::TransferStore::new(
                        self.runtime.paths.config_dir.clone(),
                    )
                    .save(record);
                }
                self.updater.transfer.worker_running = false;
                self.snapshot.updater = self.updater.clone();
            }
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct LifecycleListener {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl LifecycleListener {
    fn connect(
        engine: &EngineController,
        lifecycle: &LifecycleController,
    ) -> Option<SystemLifecycleMonitor> {
        let result = start_system_lifecycle_monitor().and_then(|monitor| {
            // On reconnect, MonitorFailed keeps processing and the speech probe paused
            // until both the snapshot and any events queued during the query are applied.
            for event in monitor.current_session_events()? {
                lifecycle.handle_system_event(event, engine);
            }
            while let Some(event) = monitor.recv_timeout(Duration::ZERO)? {
                lifecycle.handle_system_event(event, engine);
            }
            lifecycle.monitor_restored(engine);
            Ok(monitor)
        });
        match result {
            Ok(monitor) => Some(monitor),
            Err(error) => {
                lifecycle.monitor_failed(engine, error.to_string());
                None
            }
        }
    }

    fn start(
        engine: Arc<EngineController>,
        lifecycle: Arc<LifecycleController>,
    ) -> Result<Self, String> {
        // Establish availability before the first endpoint-aware engine poll.
        let mut monitor = Self::connect(&engine, &lifecycle);
        let stop = Arc::new(AtomicBool::new(false));
        let requested = stop.clone();
        let worker = thread::Builder::new()
            .name("xmic-lifecycle-events".into())
            .spawn(move || {
                while !requested.load(Ordering::Acquire) {
                    let Some(active) = &monitor else {
                        thread::park_timeout(Duration::from_secs(3));
                        if !requested.load(Ordering::Acquire) {
                            monitor = Self::connect(&engine, &lifecycle);
                        }
                        continue;
                    };
                    match active.recv_timeout(Duration::from_millis(100)) {
                        Ok(Some(event)) => lifecycle.handle_system_event(event, &engine),
                        Ok(None) => {}
                        Err(error) => {
                            if !requested.load(Ordering::Acquire) {
                                lifecycle.monitor_failed(&engine, error.to_string());
                            }
                            monitor = None;
                        }
                    }
                }
            })
            .map_err(|e| format!("start lifecycle listener: {e}"))?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}
impl Drop for LifecycleListener {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{runtime::discover_runtime_paths, updater::UpdateAccessMode};
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };
    use xmic_platform_api::{DataFlow, EndpointDescriptor};

    struct TestDirectory(PathBuf);

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    enum WorkerStep {
        Poll,
        Command,
    }

    fn synthetic_render(id: &str) -> Vec<EndpointDescriptor> {
        vec![EndpointDescriptor {
            platform: "windows".into(),
            id: id.into(),
            group_id: None,
            friendly_name: "Synthetic render".into(),
            flow: DataFlow::Render,
            default_roles: vec![],
        }]
    }

    fn receipts(snapshot: &ApplicationSnapshot) -> Vec<(u64, Option<&str>)> {
        snapshot
            .command_results
            .iter()
            .map(|receipt| (receipt.id, receipt.error.as_deref()))
            .collect()
    }

    fn updater_worker(name: &str) -> (TestDirectory, Worker) {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = TestDirectory(std::env::temp_dir().join(format!(
            "xmic-updater-service-{}-{name}-{timestamp}",
            std::process::id()
        )));
        fs::create_dir(&root.0).unwrap();
        let executable = root.0.join("test-executable");
        fs::write(&executable, b"test fixture, not an executable").unwrap();
        let paths = discover_runtime_paths(executable, Some(&root.0), Some(&root.0)).unwrap();
        let runtime = prepare_runtime(paths, None).unwrap();
        let engine = Arc::new(EngineController::with_test_idle_status_polls(8));
        let lifecycle = Arc::new(LifecycleController::new(LifecyclePreferencesStore::new(
            runtime.paths.config_dir.join("app-preferences.json"),
        )));
        let updater = UpdaterSnapshot::default();
        let worker = Worker {
            snapshot: ApplicationSnapshot {
                command_results: Default::default(),
                diagnostics: serde_json::Value::Null,
                engine: engine.cached_status(),
                lifecycle: lifecycle.status(false),
                ui: lifecycle.ui_preferences(),
                completed_command: 0,
                service_error: None,
                command_error: None,
                speech_notice_pending: false,
                updater: updater.clone(),
            },
            engine,
            lifecycle,
            endpoints: EndpointCache::with_test_results((0..8).map(|_| Ok(vec![]))),
            monitor: None,
            runtime,
            updater_store: UpdaterStore::new(root.0.join("updater-config")),
            updater,
            update_check: None,
            file_update: None,
            stopped: false,
            test_launch_at_login: Some(false),
        };
        (root, worker)
    }

    #[test]
    fn legacy_mirror_and_fixed_file_settings_migrate_to_independent_destinations() {
        let (root, _worker) = updater_worker("legacy-access-migration");
        let config = root.0.join("updater-config");
        fs::create_dir_all(&config).unwrap();
        let store = UpdaterStore::new(config.clone());
        let legacy = UpdaterPreferences {
            access_mode: UpdateAccessMode::Mirror,
            manifest_url: Some("https://metadata.example.test/stable.json".into()),
            download_url: Some("https://cdn.example.test/XMic.exe".into()),
            mirror_prefix: Some("https://mirror.example.test/".into()),
            ..Default::default()
        };
        store.save_preferences(&legacy).unwrap();
        let mut loaded = store.load().preferences;
        let notice = migrate_update_access(&mut loaded, &config).unwrap();

        assert!(notice.is_some());
        assert!(config
            .join("updater-settings.before-direct-files.json")
            .is_file());
        assert_eq!(
            loaded.manifest_url.as_deref(),
            Some("https://mirror.example.test/https://metadata.example.test/stable.json")
        );
        assert_eq!(
            loaded.direct_url.as_deref(),
            Some("https://cdn.example.test/XMic.exe")
        );
        assert_eq!(loaded.proxy.mode, crate::update_task::ProxyMode::System);
        assert_eq!(loaded.proxy.address, None);
        assert_eq!(loaded.access_mode, UpdateAccessMode::Default);
        assert_eq!(loaded.download_url, None);
        assert_eq!(loaded.mirror_prefix, None);
        loaded.validate().unwrap();
    }

    #[test]
    fn legacy_templates_are_not_migrated_to_downloadable_direct_links() {
        let (root, _worker) = updater_worker("legacy-template-migration");
        let config = root.0.join("updater-config");
        fs::create_dir_all(&config).unwrap();
        let mut loaded = UpdaterPreferences {
            access_mode: UpdateAccessMode::CustomFile,
            download_url: Some("https://cdn.example.test/v{version}/XMic.exe".into()),
            ..Default::default()
        };
        let notice = migrate_update_access(&mut loaded, &config).unwrap();
        assert!(notice.is_some());
        assert!(loaded.direct_url.is_none());
        assert!(loaded.download_url.is_none());
        assert_eq!(loaded.access_mode, UpdateAccessMode::Default);
        loaded.validate().unwrap();
    }

    fn update_manifest() -> UpdateManifest {
        use crate::updater::{AppVersion, UpdateChannel, UpdatePackage, MANIFEST_SCHEMA_VERSION};
        UpdateManifest {
            schema_version: MANIFEST_SCHEMA_VERSION,
            version: format!(
                "{}.0.0",
                AppVersion::parse(env!("CARGO_PKG_VERSION")).unwrap().major + 1
            ),
            channel: UpdateChannel::Stable,
            published_at: "2026-01-01T00:00:00Z".into(),
            release_notes: "Synthetic update".into(),
            packages: Distribution::ALL
                .into_iter()
                .map(|distribution| UpdatePackage {
                    distribution,
                    url: format!("https://updates.example.test/{distribution}"),
                    sha256: "a".repeat(64),
                    size: 10,
                })
                .collect(),
        }
    }

    fn pending_update(worker: &mut Worker) -> mpsc::Sender<Result<UpdateManifest, String>> {
        let (sender, receiver) = mpsc::channel();
        worker.update_check = Some(UpdateCheckTask {
            source_url: worker.updater.preferences.effective_manifest_url(),
            control: RequestControl::new(),
            receiver,
            worker: thread::spawn(|| {}),
        });
        worker.updater.check = UpdateCheckState {
            in_flight: true,
            completed: false,
            error: None,
        };
        worker.snapshot.updater = worker.updater.clone();
        sender
    }

    #[test]
    fn update_check_waits_without_blocking_and_rejects_overlap() {
        let (_root, mut worker) = updater_worker("pending");
        let sender = pending_update(&mut worker);
        worker.poll_update_check();
        assert!(worker.updater.check.in_flight);
        assert!(worker
            .start_update_check()
            .unwrap_err()
            .contains("already running"));
        drop(sender);
        worker.poll_update_check();
        assert!(!worker.updater.check.in_flight);
        assert!(worker
            .updater
            .check
            .error
            .as_deref()
            .unwrap()
            .contains("unexpectedly"));
        assert!(worker.update_check.is_none());
    }

    #[test]
    fn update_check_persists_matching_candidate_and_clears_current_version() {
        let (_root, mut worker) = updater_worker("success");
        let manifest = update_manifest();
        let sender = pending_update(&mut worker);
        sender.send(Ok(manifest.clone())).unwrap();
        worker.poll_update_check();
        let available = worker.updater.state.available.as_ref().unwrap();
        assert_eq!(available.version, manifest.version);
        assert_eq!(available.package.distribution, Distribution::Standalone);
        assert_eq!(
            available.source_url,
            worker.updater.preferences.effective_manifest_url()
        );
        assert_eq!(worker.updater_store.load().state, worker.updater.state);
        assert!(!worker.snapshot.updater.check.in_flight);
        assert!(worker.snapshot.updater.check.error.is_none());

        let sender = pending_update(&mut worker);
        sender
            .send(Ok(UpdateManifest {
                version: env!("CARGO_PKG_VERSION").into(),
                ..manifest
            }))
            .unwrap();
        worker.poll_update_check();
        assert!(worker.updater.state.available.is_none());
        assert!(worker.updater_store.load().state.available.is_none());
    }

    #[test]
    fn direct_link_preferences_do_not_change_official_check_routing_or_results() {
        let (_root, mut worker) = updater_worker("direct-link-independent");
        let sender = pending_update(&mut worker);
        let shared = Mutex::new(None);
        let direct_url = "https://cdn.example.test/releases/current-XMic.exe?token=fixture";
        let preferences = UpdaterPreferences {
            direct_url: Some(direct_url.into()),
            ..Default::default()
        };
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(worker.updater.check.in_flight);
        assert_eq!(worker.updater_store.load().preferences, preferences);

        let manifest = update_manifest();
        sender.send(Ok(manifest.clone())).unwrap();
        worker.poll_update_check();
        assert_eq!(
            worker.updater.state.available.as_ref().unwrap().version,
            manifest.version
        );
        assert_eq!(
            worker
                .updater
                .download_package(env!("CARGO_PKG_VERSION"))
                .unwrap()
                .unwrap()
                .url,
            "https://updates.example.test/standalone"
        );
        assert_eq!(
            worker.updater.preferences.direct_url.as_deref(),
            Some(direct_url)
        );
        assert!(worker.snapshot.updater.check.error.is_none());
    }

    #[test]
    fn official_check_failure_does_not_clear_a_paused_direct_file_task() {
        let (_root, mut worker) = updater_worker("direct-task-survives-check-failure");
        let mut direct =
            crate::update_task::FileUpdateTask::new(crate::update_task::UpdateOrigin::DirectFile {
                url: "https://cdn.example.test/releases/current-XMic.exe".into(),
            })
            .unwrap();
        direct.phase = crate::update_task::TransferPhase::Paused;
        worker.updater.transfer.task = Some(direct.clone());
        let sender = pending_update(&mut worker);
        sender
            .send(Err("synthetic official source failure".into()))
            .unwrap();
        worker.poll_update_check();

        assert_eq!(worker.updater.transfer.task.as_ref(), Some(&direct));
        assert_eq!(
            worker.snapshot.updater.check.error.as_deref(),
            Some("synthetic official source failure")
        );
    }

    #[test]
    fn failed_update_check_keeps_custom_source_and_known_candidate() {
        let (_root, mut worker) = updater_worker("failure");
        let source = "https://mirror.example.test/updates";
        worker.updater.preferences.manifest_url = Some(source.into());
        let sender = pending_update(&mut worker);
        sender.send(Ok(update_manifest())).unwrap();
        worker.poll_update_check();
        let state = worker.updater.state.clone();
        let sender = pending_update(&mut worker);
        sender
            .send(Err("synthetic network failure".into()))
            .unwrap();
        worker.poll_update_check();
        assert_eq!(worker.updater.preferences.effective_manifest_url(), source);
        assert_eq!(worker.updater.state, state);
        assert_eq!(worker.updater_store.load().state, state);
        assert_eq!(
            worker.snapshot.updater.check.error.as_deref(),
            Some("synthetic network failure")
        );
        assert!(worker.update_check.is_none());
    }

    #[test]
    fn changing_download_url_keeps_the_current_metadata_request_and_uses_the_saved_cdn() {
        let (_root, mut worker) = updater_worker("cdn-during-check");
        let sender = pending_update(&mut worker);
        let shared = Mutex::new(None);
        let preferences = UpdaterPreferences {
            access_mode: UpdateAccessMode::CustomFile,
            download_url: Some("https://cdn.example.test/v{version}/{filename}".into()),
            ..Default::default()
        };
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(worker.updater.check.in_flight);
        assert_eq!(worker.updater_store.load().preferences, preferences);
        let manifest = update_manifest();
        sender.send(Ok(manifest.clone())).unwrap();
        worker.poll_update_check();
        let available = worker.updater.available(env!("CARGO_PKG_VERSION")).unwrap();
        let resolved = worker
            .updater
            .download_package(env!("CARGO_PKG_VERSION"))
            .unwrap()
            .unwrap();
        assert_eq!(
            resolved.url,
            format!("https://cdn.example.test/v{}/standalone", manifest.version)
        );
        assert_eq!(resolved.sha256, available.package.sha256);
        assert_eq!(resolved.size, available.package.size);
        assert_eq!(
            available.package.url,
            "https://updates.example.test/standalone"
        );
        assert!(worker.snapshot.updater.check.error.is_none());
    }

    #[test]
    fn inactive_access_addresses_leave_in_flight_checks_and_package_urls_unchanged() {
        let (_root, mut worker) = updater_worker("inactive-addresses");
        let sender = pending_update(&mut worker);
        let shared = Mutex::new(None);
        let preferences = UpdaterPreferences {
            access_mode: UpdateAccessMode::Default,
            download_url: Some("https://cdn.example.test/{filename}".into()),
            mirror_prefix: Some("https://proxy.example.test/".into()),
            ..Default::default()
        };
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(worker.updater.check.in_flight);
        assert_eq!(worker.updater_store.load().preferences, preferences);
        sender.send(Ok(update_manifest())).unwrap();
        worker.poll_update_check();
        let available = worker.updater.available(env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(
            worker
                .updater
                .download_package(env!("CARGO_PKG_VERSION"))
                .unwrap(),
            Some(available.package.clone())
        );
        let state = worker.updater.state.clone();
        worker.apply_and_publish(
            2,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                access_mode: UpdateAccessMode::CustomFile,
                ..preferences
            }),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert_eq!(worker.updater.state, state);
        assert_eq!(
            worker
                .updater
                .download_package(env!("CARGO_PKG_VERSION"))
                .unwrap()
                .unwrap()
                .url,
            "https://cdn.example.test/standalone"
        );
    }

    #[test]
    fn returning_to_mirror_mode_never_accepts_a_previous_check_result() {
        let (_root, mut worker) = updater_worker("mode-switch-back");
        worker.updater.preferences = UpdaterPreferences {
            access_mode: UpdateAccessMode::Mirror,
            mirror_prefix: Some("https://proxy.example.test/".into()),
            ..Default::default()
        };
        let sender = pending_update(&mut worker);
        let preferences = worker.updater.preferences.clone();
        let shared = Mutex::new(None);
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                access_mode: UpdateAccessMode::Default,
                ..preferences.clone()
            }),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(!worker.updater.check.in_flight);
        worker.apply_and_publish(
            2,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(sender.send(Err("obsolete mirror failure".into())).is_err());
        worker.poll_update_check();
        assert_eq!(worker.updater.preferences, preferences);
        assert!(worker.updater.check.error.is_none());
        assert!(worker.updater.state.available.is_none());
    }

    #[test]
    fn changing_mirror_cancels_the_old_request_and_caches_only_the_new_source() {
        let (_root, mut worker) = updater_worker("mirror-change");
        let old = pending_update(&mut worker);
        let shared = Mutex::new(None);
        let preferences = UpdaterPreferences {
            access_mode: UpdateAccessMode::Mirror,
            mirror_prefix: Some("https://proxy.example.test/".into()),
            ..Default::default()
        };
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(!worker.updater.check.in_flight);
        assert!(old.send(Ok(update_manifest())).is_err());
        let current = pending_update(&mut worker);
        current.send(Ok(update_manifest())).unwrap();
        worker.poll_update_check();
        assert_eq!(
            worker.updater.state.available.as_ref().unwrap().source_url,
            preferences.effective_manifest_url()
        );
        assert!(worker
            .updater
            .download_package(env!("CARGO_PKG_VERSION"))
            .unwrap()
            .unwrap()
            .url
            .starts_with("https://proxy.example.test/https://updates.example.test/"));
        assert_eq!(worker.updater_store.load().state, worker.updater.state);
    }

    #[test]
    fn invalid_download_and_mirror_settings_do_not_replace_saved_preferences() {
        let (_root, mut worker) = updater_worker("invalid-routing");
        let shared = Mutex::new(None);
        let preferences = UpdaterPreferences {
            access_mode: UpdateAccessMode::CustomFile,
            download_url: Some("https://cdn.example.test/XMic.exe".into()),
            ..Default::default()
        };
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        for invalid in [
            UpdaterPreferences {
                download_url: Some("http://cdn.example.test/XMic.exe".into()),
                ..preferences.clone()
            },
            UpdaterPreferences {
                download_url: Some("https://cdn.example.test/{typo}".into()),
                ..preferences.clone()
            },
            UpdaterPreferences {
                access_mode: UpdateAccessMode::Mirror,
                ..preferences.clone()
            },
            UpdaterPreferences {
                access_mode: UpdateAccessMode::CustomFile,
                download_url: None,
                ..preferences.clone()
            },
            UpdaterPreferences {
                mirror_prefix: Some("https://proxy.example.test/?url=".into()),
                ..preferences.clone()
            },
        ] {
            worker.apply_and_publish(
                2,
                ApplicationCommand::SetUpdaterPreferences(invalid),
                &shared,
            );
            assert!(worker.snapshot.command_error.is_some());
            assert_eq!(worker.updater.preferences, preferences);
            assert_eq!(worker.updater_store.load().preferences, preferences);
        }
    }

    #[test]
    fn changing_update_source_discards_old_response() {
        let (_root, mut worker) = updater_worker("source-change");
        let sender = pending_update(&mut worker);
        let shared = Mutex::new(None);
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                manifest_url: Some("https://mirror.example.test/updates".into()),
                ..Default::default()
            }),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert!(sender.send(Ok(update_manifest())).is_err());
        worker.poll_update_check();
        assert!(worker.updater.state.available.is_none());
        assert!(worker.updater_store.load().state.available.is_none());
        assert!(!worker.snapshot.updater.check.in_flight);
        assert!(worker.snapshot.updater.check.error.is_none());
    }

    #[test]
    fn changing_update_source_back_still_discards_old_failure() {
        let (_root, mut worker) = updater_worker("source-change-back");
        let sender = pending_update(&mut worker);
        let shared = Mutex::new(None);
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                manifest_url: Some("https://mirror.example.test/updates".into()),
                ..Default::default()
            }),
            &shared,
        );
        worker.apply_and_publish(
            2,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences::default()),
            &shared,
        );
        assert!(sender.send(Err("obsolete failure".into())).is_err());
        worker.poll_update_check();
        assert!(worker.snapshot.updater.check.error.is_none());
        assert!(!worker.snapshot.updater.check.in_flight);
    }

    #[test]
    fn updater_preferences_command_persists_and_rejects_invalid_source() {
        let (_root, mut worker) = updater_worker("preferences");
        let shared = Mutex::new(None);
        let preferences = UpdaterPreferences {
            check_on_startup: false,
            manifest_url: Some("https://mirror.example.test/updates".into()),
            ..Default::default()
        };
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(preferences.clone()),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_none());
        assert_eq!(worker.updater_store.load().preferences, preferences);
        assert!(!worker.snapshot.updater.preferences.check_on_startup);
        worker.apply_and_publish(
            2,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                manifest_url: Some("http://mirror.example.test/updates".into()),
                ..preferences.clone()
            }),
            &shared,
        );
        assert!(worker.snapshot.command_error.is_some());
        assert_eq!(worker.updater.preferences, preferences);
        assert_eq!(worker.updater_store.load().preferences, preferences);
    }

    #[test]
    fn shutdown_cancels_a_stalled_check_without_waiting_for_its_network_worker() {
        let (_root, mut worker) = updater_worker("cancel-stalled");
        let (release, wait) = mpsc::channel();
        let (exited, exit) = mpsc::channel();
        let (_sender, receiver) = mpsc::channel();
        let control = RequestControl::new();
        worker.update_check = Some(UpdateCheckTask {
            source_url: worker.updater.preferences.effective_manifest_url(),
            control: control.clone(),
            receiver,
            worker: thread::spawn(move || {
                wait.recv().unwrap();
                exited.send(()).unwrap();
            }),
        });
        let start = Instant::now();
        worker.shutdown();
        let elapsed = start.elapsed();
        release.send(()).unwrap();
        exit.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(elapsed < Duration::from_secs(1));
        assert!(control.check().unwrap_err().contains("cancelled"));
        assert!(!worker.updater.check.in_flight);
        assert!(worker.update_check.is_none());
    }

    #[test]
    fn source_changes_clear_persisted_candidates_and_banner_allowance_stays_consumed() {
        let (_root, mut worker) = updater_worker("cached-source");
        let sender = pending_update(&mut worker);
        sender.send(Ok(update_manifest())).unwrap();
        worker.poll_update_check();
        let shared = Mutex::new(None);
        worker.apply_and_publish(1, ApplicationCommand::AcknowledgeUpdateBanner, &shared);
        assert!(!worker
            .updater_store
            .load()
            .state
            .should_show_banner(env!("CARGO_PKG_VERSION")));
        worker.apply_and_publish(
            2,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                manifest_url: Some("https://mirror.example.test/feed".into()),
                ..Default::default()
            }),
            &shared,
        );
        assert!(worker.updater.state.available.is_none());
        assert!(worker.updater_store.load().state.available.is_none());
        assert!(!worker
            .updater
            .state
            .should_show_banner(env!("CARGO_PKG_VERSION")));
        assert!(!worker.updater.check.completed);
    }

    #[test]
    fn paint_receipt_consumes_allowance_after_a_source_change() {
        let (_root, mut worker) = updater_worker("delayed-banner-ack");
        let shared = Mutex::new(None);
        worker.apply_and_publish(
            1,
            ApplicationCommand::SetUpdaterPreferences(UpdaterPreferences {
                manifest_url: Some("https://mirror.example.test/feed".into()),
                ..Default::default()
            }),
            &shared,
        );
        assert!(worker.updater.state.available.is_none());
        worker.apply_and_publish(2, ApplicationCommand::AcknowledgeUpdateBanner, &shared);
        assert!(!worker
            .updater_store
            .load()
            .state
            .should_show_banner(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn acknowledging_transfer_notice_removes_only_the_update_result_receipt() {
        let (_root, mut worker) = updater_worker("acknowledge-transfer-notice");
        let config = worker.runtime.paths.config_dir.clone();
        let result = config.join("update-result.json");
        let task = config.join("file-update.json");
        fs::write(&result, b"one-shot result receipt").unwrap();
        fs::write(&task, b"durable transfer state").unwrap();
        worker.updater.transfer.notice = Some("The previous update was rolled back".into());
        worker.snapshot.updater = worker.updater.clone();
        let shared = Mutex::new(None);

        worker.apply_and_publish(1, ApplicationCommand::AcknowledgeTransferNotice, &shared);

        assert!(worker.snapshot.command_error.is_none());
        assert!(worker.updater.transfer.notice.is_none());
        assert!(!result.exists());
        assert_eq!(fs::read(task).unwrap(), b"durable transfer state");
    }

    #[test]
    fn portable_mode_has_priority_over_installed_metadata() {
        let (_root, mut worker) = updater_worker("portable-identity");
        worker.runtime.paths.mode = AppMode::Portable;
        assert_eq!(
            update_distribution(&worker.runtime.paths).unwrap(),
            Distribution::Portable
        );
    }

    #[test]
    fn async_refresh_reports_endpoint_failure_then_recovers() {
        const FAILURE: &str = "synthetic endpoint failure";
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("xmic-refresh-{}-{timestamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let root = TestDirectory(root);
        let executable = root.0.join("test-executable");
        fs::write(&executable, b"test fixture, not an executable").unwrap();
        let paths = discover_runtime_paths(executable, Some(&root.0), Some(&root.0)).unwrap();
        let runtime = prepare_runtime(paths, None).unwrap();
        let engine = Arc::new(EngineController::with_test_idle_status_polls(3));
        let lifecycle = Arc::new(LifecycleController::new(LifecyclePreferencesStore::new(
            runtime.paths.config_dir.join("app-preferences.json"),
        )));
        let baseline_endpoints = synthetic_render("test-render-baseline");
        let periodic_endpoints = synthetic_render("test-render-periodic");
        let recovered_endpoints = synthetic_render("test-render-recovered");
        let mut worker = Worker {
            snapshot: ApplicationSnapshot {
                command_results: Default::default(),
                diagnostics: serde_json::Value::Null,
                engine: engine.cached_status(),
                lifecycle: lifecycle.status(false),
                ui: lifecycle.ui_preferences(),
                completed_command: 0,
                service_error: None,
                command_error: None,
                speech_notice_pending: false,
                updater: UpdaterSnapshot::default(),
            },
            engine,
            lifecycle,
            endpoints: EndpointCache::with_test_results([
                Ok(baseline_endpoints.clone()),
                Err(FAILURE.to_owned()),
                Ok(periodic_endpoints.clone()),
                Ok(recovered_endpoints.clone()),
            ]),
            monitor: None,
            runtime,
            updater_store: UpdaterStore::new(root.0.join("updater-config")),
            updater: UpdaterSnapshot::default(),
            update_check: None,
            file_update: None,
            stopped: false,
            test_launch_at_login: Some(false),
        };

        let (commands, receiver) = mpsc::sync_channel(16);
        let mut service = ApplicationService {
            next_command: Mutex::new(1),
            commands,
            snapshot: Arc::new(Mutex::new(None)),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        };
        // Drive the worker's two branches explicitly so the periodic poll cannot race the receipt.
        let (steps, next_step) = mpsc::channel();
        let (published, next_publication) = mpsc::channel();
        let shared = Arc::clone(&service.snapshot);
        service.worker = Some(thread::spawn(move || {
            for step in next_step {
                match step {
                    WorkerStep::Poll => worker.refresh_and_publish(&shared),
                    WorkerStep::Command => {
                        let (id, command) = receiver.try_recv().unwrap();
                        worker.apply_and_publish(id, command, &shared);
                    }
                }
                if published.send(()).is_err() {
                    break;
                }
            }
            Ok(())
        }));
        let advance = |step| {
            steps.send(step).unwrap();
            next_publication
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
            service.snapshot().unwrap()
        };

        let baseline = advance(WorkerStep::Poll);
        assert_eq!(baseline.engine.endpoints, baseline_endpoints);
        assert!(baseline.service_error.is_none());
        assert!(receipts(&baseline).is_empty());

        let failed_id = service.dispatch(ApplicationCommand::Refresh).unwrap();
        let pending = service.snapshot().unwrap();
        assert_eq!(pending.completed_command, 0);
        assert!(receipts(&pending).is_empty());
        let failed = advance(WorkerStep::Command);
        assert_eq!(failed.completed_command, failed_id);
        assert_eq!(failed.service_error.as_deref(), Some(FAILURE));
        assert_eq!(failed.command_error, failed.service_error);
        assert_eq!(receipts(&failed), [(failed_id, Some(FAILURE))]);
        assert_eq!(failed.engine, baseline.engine);

        let periodic = advance(WorkerStep::Poll);
        assert_eq!(periodic.engine.endpoints, periodic_endpoints);
        assert!(periodic.service_error.is_none());
        assert_eq!(periodic.completed_command, failed_id);
        assert_eq!(periodic.command_error, failed.command_error);
        assert_eq!(receipts(&periodic), [(failed_id, Some(FAILURE))]);

        let recovered_id = service.dispatch(ApplicationCommand::Refresh).unwrap();
        assert!(recovered_id > failed_id);
        let recovered = advance(WorkerStep::Command);
        assert_eq!(recovered.completed_command, recovered_id);
        assert_eq!(recovered.engine.endpoints, recovered_endpoints);
        assert!(recovered.service_error.is_none());
        assert!(recovered.command_error.is_none());
        assert_eq!(
            receipts(&recovered),
            [(failed_id, Some(FAILURE)), (recovered_id, None)]
        );

        drop(steps);
        service.shutdown().unwrap();
    }
}
