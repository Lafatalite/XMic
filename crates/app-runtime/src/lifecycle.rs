use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
};

use serde::{Deserialize, Serialize};
use xmic_engine_protocol::ConfigurationIssue;
use xmic_platform_api::SystemLifecycleEvent;

use crate::{
    engine::EngineStartError,
    engine_client::EngineController,
    preferences::{Language, ThemePreference, UiPreferences},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct LifecyclePreferences {
    pub launch_at_login: bool,
    pub start_in_tray: bool,
    pub start_engine_on_launch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LifecycleStatus {
    pub launch_at_login: bool,
    pub start_in_tray: bool,
    pub start_engine_on_launch: bool,
    pub session_available: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct StoredPreferences {
    start_in_tray: bool,
    start_engine_on_launch: bool,
    language: Language,
    theme: ThemePreference,
}

pub struct LifecyclePreferencesStore {
    path: PathBuf,
}

impl LifecyclePreferencesStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn load(&self) -> StoredPreferences {
        load_preferences(&self.path).unwrap_or_default()
    }

    fn save(&self, preferences: StoredPreferences) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "lifecycle preferences path has no parent directory".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| {
            format!(
                "create lifecycle preferences directory {}: {error}",
                parent.display()
            )
        })?;
        let contents = serde_json::to_string_pretty(&preferences)
            .map_err(|error| format!("serialize lifecycle preferences: {error}"))?;
        static NEXT_WRITE: AtomicU64 = AtomicU64::new(0);
        let temporary = parent.join(format!(
            ".xmic-preferences-{}-{}.tmp",
            std::process::id(),
            NEXT_WRITE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::File::create_new(&temporary)
            .map_err(|error| format!("create preferences staging file: {error}"))?;
        let result = (|| {
            file.write_all(contents.as_bytes())?;
            file.sync_all()?;
            drop(file);
            xmic_platform_windows::atomic_replace(&temporary, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.map_err(|error| {
            format!(
                "write lifecycle preferences {}: {error}",
                self.path.display()
            )
        })
    }
}

fn load_preferences(path: &Path) -> Option<StoredPreferences> {
    let contents = fs::read_to_string(path).ok()?;
    serde_json::from_str(&contents).ok()
}

pub struct LifecycleController {
    event_order: Mutex<()>,
    operation: Mutex<()>,
    state: Mutex<LifecycleState>,
    store: LifecyclePreferencesStore,
}

#[derive(Debug)]
struct LifecycleState {
    preferences: StoredPreferences,
    pause_reasons: u8,
    monitor_error: Option<String>,
    last_error: Option<String>,
    configuration_issue: Option<ConfigurationIssue>,
    exiting: bool,
}

impl LifecycleState {
    fn new(preferences: StoredPreferences) -> Self {
        Self {
            preferences,
            pause_reasons: 0,
            monitor_error: None,
            last_error: None,
            configuration_issue: None,
            exiting: false,
        }
    }

    fn pause(&mut self, reason: PauseReason) -> bool {
        let was_available = self.session_available();
        self.pause_reasons |= reason.mask();
        was_available && !self.session_available()
    }

    fn resume(&mut self, reason: PauseReason) {
        self.pause_reasons &= !reason.mask();
    }

    fn session_available(&self) -> bool {
        self.pause_reasons == 0 && !self.exiting
    }

    fn synchronize_engine_state(
        &mut self,
        running: bool,
        configuration_issue: Option<ConfigurationIssue>,
    ) -> bool {
        if let Some(issue) = configuration_issue {
            return self.block_for_configuration(issue);
        }
        let mut changed = self.configuration_issue.take().is_some();
        if running && self.last_error.take().is_some() {
            changed = true;
        }
        changed
    }

    /// Records an audio route XMic cannot use right now while EngineController retains the user's
    /// desired intent and owns all recovery scheduling.
    fn block_for_configuration(&mut self, issue: ConfigurationIssue) -> bool {
        let changed =
            self.configuration_issue.as_ref() != Some(&issue) || self.last_error.is_some();
        self.configuration_issue = Some(issue);
        self.last_error = None;
        changed
    }
}

#[derive(Debug, Clone, Copy)]
enum PauseReason {
    SessionLocked,
    SessionDisconnected,
    SystemSuspended,
    SessionLoggedOff,
    MonitorFailed,
}

impl PauseReason {
    const fn mask(self) -> u8 {
        match self {
            Self::SessionLocked => 1 << 0,
            Self::SessionDisconnected => 1 << 1,
            Self::SystemSuspended => 1 << 2,
            Self::SessionLoggedOff => 1 << 3,
            Self::MonitorFailed => 1 << 4,
        }
    }
}

impl LifecycleController {
    pub fn new(store: LifecyclePreferencesStore) -> Self {
        let preferences = store.load();
        Self {
            event_order: Mutex::new(()),
            operation: Mutex::new(()),
            state: Mutex::new(LifecycleState::new(preferences)),
            store,
        }
    }

    pub fn status(&self, launch_at_login: bool) -> LifecycleStatus {
        let state = lock_unpoisoned(&self.state);
        LifecycleStatus {
            launch_at_login,
            start_in_tray: state.preferences.start_in_tray,
            start_engine_on_launch: state.preferences.start_engine_on_launch,
            session_available: state.session_available(),
            last_error: state
                .monitor_error
                .as_ref()
                .or(state.last_error.as_ref())
                .cloned(),
        }
    }

    pub fn start_engine_on_launch(&self) -> bool {
        lock_unpoisoned(&self.state)
            .preferences
            .start_engine_on_launch
    }

    pub fn start_in_tray(&self) -> bool {
        lock_unpoisoned(&self.state).preferences.start_in_tray
    }

    pub fn set_startup_preferences(
        &self,
        start_in_tray: bool,
        start_engine_on_launch: bool,
    ) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        let preferences = StoredPreferences {
            start_in_tray,
            start_engine_on_launch,
            ..state.preferences
        };
        if state.preferences == preferences {
            return Ok(());
        }
        self.store.save(preferences)?;
        state.preferences = preferences;
        Ok(())
    }

    pub fn ui_preferences(&self) -> UiPreferences {
        let state = lock_unpoisoned(&self.state);
        UiPreferences {
            language: state.preferences.language,
            theme: state.preferences.theme,
        }
    }

    pub fn set_ui_preferences(&self, ui: UiPreferences) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        let preferences = StoredPreferences {
            language: ui.language,
            theme: ui.theme,
            ..state.preferences
        };
        if state.preferences != preferences {
            self.store.save(preferences)?;
            state.preferences = preferences;
        }
        Ok(())
    }

    pub fn is_session_available(&self) -> bool {
        lock_unpoisoned(&self.state).session_available()
    }

    /// Publishes Windows session availability to the sole EngineController scheduler. The temporary
    /// Off-only notification probe additionally requires a route without a known safety conflict.
    pub fn refresh_engine_availability(&self, engine: &EngineController) {
        let state = lock_unpoisoned(&self.state);
        let session_available = state.session_available();
        let probe_allowed = session_available && state.configuration_issue.is_none();
        engine.set_session_available(session_available);
        engine.set_notification_probe_allowed(probe_allowed);
    }

    pub fn configuration_issue(&self) -> Option<ConfigurationIssue> {
        lock_unpoisoned(&self.state).configuration_issue.clone()
    }

    pub fn synchronize_configuration_issue(&self, issue: Option<ConfigurationIssue>) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        match issue {
            Some(issue) => state.block_for_configuration(issue),
            None => state.configuration_issue.take().is_some(),
        }
    }

    pub fn clear_last_error(&self) {
        self.clear_error();
    }

    pub fn start_manually(&self, engine: &EngineController) -> Result<(), String> {
        let _operation = lock_unpoisoned(&self.operation);
        {
            let state = lock_unpoisoned(&self.state);
            if state.exiting {
                return Err("XMic is exiting".to_owned());
            }
            if !state.session_available() {
                return Err(
                    "Windows session is unavailable; processing will remain stopped".to_owned(),
                );
            }
        }
        match engine.start() {
            Ok(()) => {
                self.clear_start_state();
                Ok(())
            }
            Err(EngineStartError::ConfigurationRequired(issue)) => {
                lock_unpoisoned(&self.state).block_for_configuration(issue);
                Err("audio device configuration is required".to_owned())
            }
            Err(EngineStartError::Runtime(error)) => {
                lock_unpoisoned(&self.state).last_error = Some(format!("启动处理失败：{error}"));
                Err(error)
            }
        }
    }

    pub fn stop_manually(&self, engine: &EngineController) -> Result<(), String> {
        let _operation = lock_unpoisoned(&self.operation);
        match engine.stop() {
            Ok(()) => {
                if self.is_session_available() {
                    self.clear_error();
                }
                Ok(())
            }
            Err(error) => {
                self.set_error(format!("停止处理失败：{error}"));
                Err(error)
            }
        }
    }

    pub fn synchronize_engine_state(
        &self,
        running: bool,
        configuration_issue: Option<ConfigurationIssue>,
    ) -> bool {
        lock_unpoisoned(&self.state).synchronize_engine_state(running, configuration_issue)
    }

    pub fn handle_system_event(&self, event: SystemLifecycleEvent, engine: &EngineController) {
        let _event_order = lock_unpoisoned(&self.event_order);
        match event {
            SystemLifecycleEvent::SessionLocked => {
                self.pause_event(PauseReason::SessionLocked, engine)
            }
            SystemLifecycleEvent::SessionDisconnected => {
                self.pause_event(PauseReason::SessionDisconnected, engine)
            }
            SystemLifecycleEvent::SessionLoggedOff => {
                self.pause_event(PauseReason::SessionLoggedOff, engine)
            }
            SystemLifecycleEvent::Suspending => {
                self.pause_event(PauseReason::SystemSuspended, engine)
            }
            SystemLifecycleEvent::SessionUnlocked => {
                let _operation = lock_unpoisoned(&self.operation);
                self.resume(PauseReason::SessionLocked, engine);
            }
            SystemLifecycleEvent::SessionConnected => {
                let _operation = lock_unpoisoned(&self.operation);
                self.resume(PauseReason::SessionDisconnected, engine);
            }
            SystemLifecycleEvent::Resumed => {
                let _operation = lock_unpoisoned(&self.operation);
                self.resume(PauseReason::SystemSuspended, engine);
            }
        }
    }

    pub fn monitor_failed(&self, engine: &EngineController, error: String) {
        let _event_order = lock_unpoisoned(&self.event_order);
        self.pause_event(PauseReason::MonitorFailed, engine);
        lock_unpoisoned(&self.state).monitor_error =
            Some(format!("Windows 会话监听暂时不可用，正在重试：{error}"));
    }

    /// The listener has registered and replayed the current lock and connection states.
    /// Other causes of pause, including suspend and logoff, remain in force.
    pub(crate) fn monitor_restored(&self, engine: &EngineController) {
        let _event_order = lock_unpoisoned(&self.event_order);
        let _operation = lock_unpoisoned(&self.operation);
        lock_unpoisoned(&self.state).monitor_error = None;
        self.resume(PauseReason::MonitorFailed, engine);
    }

    pub fn shutdown(&self, engine: &EngineController) {
        let _event_order = lock_unpoisoned(&self.event_order);
        {
            let mut state = lock_unpoisoned(&self.state);
            state.exiting = true;
            engine.set_session_available(false);
            engine.set_notification_probe_allowed(false);
        }
        let _operation = lock_unpoisoned(&self.operation);
        let _ = engine.stop();
    }

    fn pause_event(&self, reason: PauseReason, engine: &EngineController) {
        let should_stop = self.publish_pause(reason, engine);
        let _operation = lock_unpoisoned(&self.operation);
        if should_stop {
            if let Err(error) = engine.pause() {
                self.set_error(format!("暂停处理失败：{error}"));
            }
        }
    }

    fn publish_pause(&self, reason: PauseReason, engine: &EngineController) -> bool {
        let mut state = lock_unpoisoned(&self.state);
        let should_stop = state.pause(reason);
        let session_available = state.session_available();
        let probe_allowed = session_available && state.configuration_issue.is_none();
        engine.set_session_available(session_available);
        engine.set_notification_probe_allowed(probe_allowed);
        should_stop
    }

    fn resume(&self, reason: PauseReason, engine: &EngineController) {
        lock_unpoisoned(&self.state).resume(reason);
        // Availability is enough. EngineController owns retry timing and observes the preserved
        // desiredEnabled intent on the next lifecycle poll.
        self.refresh_engine_availability(engine);
    }

    fn clear_error(&self) {
        lock_unpoisoned(&self.state).last_error = None;
    }

    fn clear_start_state(&self) {
        let mut state = lock_unpoisoned(&self.state);
        state.last_error = None;
        state.configuration_issue = None;
    }

    fn set_error(&self, error: String) {
        lock_unpoisoned(&self.state).last_error = Some(error);
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn monitor_recovery_respects_session_state_and_independent_pause_reasons() {
        use SystemLifecycleEvent::*;
        let engine = EngineController::with_test_idle_status_polls(0);
        let lifecycle = LifecycleController::new(LifecyclePreferencesStore::new(PathBuf::new()));
        lifecycle.monitor_failed(&engine, "registration failed".into());
        lifecycle.handle_system_event(SessionConnected, &engine);
        lifecycle.handle_system_event(SessionLocked, &engine);
        lifecycle.monitor_restored(&engine);
        assert!(lifecycle.status(false).last_error.is_none());
        assert!(!engine.session_available_for_test());
        lifecycle.handle_system_event(SessionUnlocked, &engine);
        assert!(engine.session_available_for_test());

        lifecycle.handle_system_event(SessionDisconnected, &engine);
        lifecycle.monitor_failed(&engine, "monitor stopped".into());
        lifecycle.handle_system_event(SessionConnected, &engine);
        lifecycle.handle_system_event(SessionUnlocked, &engine);
        lifecycle.refresh_engine_availability(&engine);
        assert!(!engine.session_available_for_test());
        assert!(!engine.notification_probe_allowed_for_test());
        assert!(lifecycle.status(false).last_error.is_some());
        lifecycle.monitor_restored(&engine);
        assert!(engine.session_available_for_test());
        assert!(engine.notification_probe_allowed_for_test());

        lifecycle.handle_system_event(Suspending, &engine);
        lifecycle.monitor_failed(&engine, "connection lost".into());
        lifecycle.handle_system_event(SessionConnected, &engine);
        lifecycle.handle_system_event(SessionUnlocked, &engine);
        lifecycle.monitor_restored(&engine);
        assert!(!engine.session_available_for_test());
        lifecycle.handle_system_event(Resumed, &engine);
        assert!(engine.session_available_for_test());
        lifecycle.handle_system_event(SessionLoggedOff, &engine);
        lifecycle.monitor_failed(&engine, "monitor stopped".into());
        lifecycle.monitor_restored(&engine);
        assert!(!engine.session_available_for_test());
    }

    #[test]
    fn overlapping_pause_reasons_restore_availability_only_after_all_clear() {
        let mut state = LifecycleState::new(StoredPreferences::default());

        assert!(state.pause(PauseReason::SessionLocked));
        assert!(!state.session_available());
        assert!(!state.pause(PauseReason::SystemSuspended));
        state.resume(PauseReason::SessionLocked);
        assert!(!state.session_available());
        state.resume(PauseReason::SystemSuspended);
        assert!(state.session_available());
    }

    #[test]
    fn pause_and_periodic_refresh_remain_unavailable_while_operation_is_blocked() {
        let lifecycle = std::sync::Arc::new(LifecycleController::new(
            LifecyclePreferencesStore::new(PathBuf::new()),
        ));
        let engine = std::sync::Arc::new(EngineController::with_test_idle_status_polls(0));
        let operation = lock_unpoisoned(&lifecycle.operation);
        let lifecycle_worker = lifecycle.clone();
        let engine_worker = engine.clone();
        let worker = std::thread::spawn(move || {
            lifecycle_worker
                .handle_system_event(SystemLifecycleEvent::SessionLocked, &engine_worker);
        });

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while lifecycle.is_session_available() || engine.session_available_for_test() {
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::yield_now();
        }
        let pause_published =
            !lifecycle.is_session_available() && !engine.session_available_for_test();
        let reason_published = lock_unpoisoned(&lifecycle.state).pause_reasons != 0;
        let probe_disabled = !engine.notification_probe_allowed_for_test();
        // A periodic poll must observe the recorded pause, even before pause can take operation.
        lifecycle.refresh_engine_availability(&engine);
        let refresh_stayed_unavailable =
            !engine.session_available_for_test() && !engine.notification_probe_allowed_for_test();

        drop(operation);
        worker.join().unwrap();
        assert!(
            pause_published,
            "pause did not publish unavailability while operation was blocked"
        );
        assert!(
            reason_published,
            "pause reason was not recorded before operation unlock"
        );
        assert!(
            probe_disabled,
            "notification probe was not disabled before operation unlock"
        );
        assert!(refresh_stayed_unavailable);
        assert!(!lifecycle.is_session_available());
        lifecycle.refresh_engine_availability(&engine);
        assert!(!engine.session_available_for_test());
        assert!(!engine.notification_probe_allowed_for_test());
    }

    #[test]
    fn engine_recovery_does_not_create_lifecycle_pending_state() {
        let mut state = LifecycleState::new(StoredPreferences::default());
        state.last_error = Some("start failed".to_owned());

        assert!(!state.synchronize_engine_state(false, None));
        assert!(state.last_error.is_some());
        assert!(state.synchronize_engine_state(true, None));
        assert!(state.last_error.is_none());
    }

    #[test]
    fn repeated_configuration_blocker_is_idempotent() {
        let mut state = LifecycleState::new(StoredPreferences::default());
        state.last_error = Some("route unavailable".to_owned());
        let issue = physical_capture_required();

        assert!(state.block_for_configuration(issue.clone()));
        assert!(state.last_error.is_none());
        assert!(!state.block_for_configuration(issue));
    }

    #[test]
    fn transient_configuration_issue_does_not_change_session_availability() {
        let mut state = LifecycleState::new(StoredPreferences::default());

        assert!(state.synchronize_engine_state(false, Some(physical_capture_required())));
        assert!(state.configuration_issue.is_some());
        assert!(state.session_available());

        assert!(state.synchronize_engine_state(false, None));
        assert!(state.configuration_issue.is_none());
        assert!(state.session_available());
    }

    #[test]
    fn preferences_round_trip() {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "xmic-lifecycle-{}-{}.json",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let store = LifecyclePreferencesStore::new(path.clone());
        let preferences = StoredPreferences {
            start_in_tray: false,
            start_engine_on_launch: true,
            ..Default::default()
        };

        store.save(preferences).unwrap();

        assert_eq!(store.load(), preferences);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn removed_lifecycle_state_fields_are_not_loaded() {
        let value: Result<StoredPreferences, _> =
            serde_json::from_str(r#"{"resumePending":true,"startEngineOnLaunch":true}"#);
        assert!(value.is_err());
    }

    #[test]
    fn invalid_preferences_show_the_main_window_by_default() {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "xmic-lifecycle-invalid-{}-{}.json",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, r#"{"startEngineOnLaunch":true}"#).unwrap();

        let preferences = LifecyclePreferencesStore::new(path.clone()).load();

        assert!(!preferences.start_in_tray);
        assert!(preferences.start_engine_on_launch);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn ui_and_startup_preferences_preserve_each_other() {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "xmic-ui-preferences-{}-{}.json",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, r#"{"startInTray":true,"startEngineOnLaunch":true}"#).unwrap();
        let controller = LifecycleController::new(LifecyclePreferencesStore::new(path.clone()));
        assert_eq!(controller.ui_preferences(), UiPreferences::default());
        let ui = UiPreferences {
            language: Language::English,
            theme: ThemePreference::Dark,
        };
        controller.set_ui_preferences(ui).unwrap();
        assert!(controller.start_in_tray());
        assert!(controller.start_engine_on_launch());
        controller.set_startup_preferences(false, false).unwrap();
        assert_eq!(controller.ui_preferences(), ui);
        let reopened = LifecycleController::new(LifecyclePreferencesStore::new(path.clone()));
        assert_eq!(reopened.ui_preferences(), ui);
        assert!(!reopened.start_in_tray());
        assert!(!reopened.start_engine_on_launch());
        let _ = fs::remove_file(path);
    }

    fn physical_capture_required() -> ConfigurationIssue {
        ConfigurationIssue::PhysicalCaptureRequired {
            virtual_capture_endpoint_id: Some("cable-output".to_owned()),
        }
    }
}
