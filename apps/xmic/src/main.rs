#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod assets;
mod shell;
mod workspace;
use gpui::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{IsIconic, IsWindowVisible, SW_HIDE, ShowWindow},
};
use xmic_app_runtime::{
    runtime::{discover_runtime_paths_from_environment, parse_ui_arguments},
    service::ApplicationService,
};
use xmic_platform_windows::{DesktopTray, TrayCommand, TrayPresentation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartupConfirmationRequest {
    Ready,
    NormalExit,
}

struct StartupConfirmationWriter {
    requests: mpsc::Sender<StartupConfirmationRequest>,
    results: mpsc::Receiver<(StartupConfirmationRequest, Result<(), String>)>,
}
impl StartupConfirmationWriter {
    fn spawn(
        mut confirmation: xmic_app_runtime::update_install::StartupConfirmation,
    ) -> Result<Self, String> {
        let (request_sender, request_receiver) = mpsc::channel();
        let (result_sender, result_receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("xmic-update-confirmation".into())
            .spawn(move || {
                while let Ok(request) = request_receiver.recv() {
                    let result = match request {
                        StartupConfirmationRequest::Ready => confirmation.ready(),
                        StartupConfirmationRequest::NormalExit => confirmation.normal_exit(),
                    };
                    if result_sender.send((request, result)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|error| format!("start update confirmation worker: {error}"))?;
        Ok(Self {
            requests: request_sender,
            results: result_receiver,
        })
    }

    fn request(&self, request: StartupConfirmationRequest) -> Result<(), String> {
        self.requests
            .send(request)
            .map_err(|_| "update confirmation worker stopped".to_owned())
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let mode = args.get(1).and_then(|arg| arg.to_str()).unwrap_or_default();
    let silent = matches!(
        mode,
        "--audio-engine"
            | "--runtime-self-test"
            | "--ui-self-test"
            | "--update-helper"
            | "--update-admin"
    );

    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_|Err("XMic could not initialize the native interface. Check the display driver and Windows graphics support.".into()));
    if let Err(error) = result {
        if silent {
            eprintln!("{error}");
        } else {
            shell::error(&error);
        }
        std::process::exit(1);
    }
}
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    match args.get(1).and_then(|arg| arg.to_str()) {
        Some("--update-helper") => return xmic_app_runtime::update_install::run_helper(&args),
        Some("--update-admin") => return xmic_app_runtime::update_install::run_admin(&args),
        _ => {}
    }

    match args.get(1).and_then(|s| s.to_str()) {
        Some("--audio-engine") => return xmic_app_runtime::engine_process::run_from_environment(),
        Some("--runtime-self-test") => {
            return xmic_app_runtime::diagnostics::run_runtime_self_test(std::path::Path::new(
                args.get(2).ok_or("missing report path")?,
            ));
        }
        _ => {}
    }
    unsafe {
        windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(windows::core::w!(
            "com.mengshouer.xmic"
        ))
    }
    .map_err(|e| e.to_string())?;
    let mock = args.get(1).is_some_and(|s| s == "--ui-self-test");
    let parsed = parse_ui_arguments(
        args.iter().skip(1).cloned(),
        &std::env::current_dir().map_err(|e| e.to_string())?,
    )?;
    let paths = if mock {
        None
    } else {
        Some(discover_runtime_paths_from_environment()?)
    };

    let mock_success = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mock_result = mock_success.clone();
    let mock_ticks = args
        .iter()
        .filter_map(|a| {
            a.to_str()
                .and_then(|a| a.strip_prefix("--hold-ms="))
                .and_then(|v| v.parse::<u64>().ok())
        })
        .next()
        .unwrap_or(2000)
        .clamp(2000, 60000)
        / 250;
    let _instance = if mock {
        None
    } else {
        match shell::primary_instance(
            xmic_app_runtime::runtime::invocation_requests_dsp_override(
                &args
                    .iter()
                    .map(|s| s.to_string_lossy().into_owned())
                    .collect::<Vec<_>>(),
            ),
            args.iter().any(|arg| arg == "--autostart"),
        )? {
            Some(guard) => Some(guard),
            None => return Ok(()),
        }
    };
    if let Some(paths) = &paths {
        let is_update_start = args.iter().any(|arg| arg == "--update-start");
        if xmic_app_runtime::update_install::recover_before_start(paths, is_update_start)? {
            return Ok(());
        }
    }
    let startup_confirmation = paths
        .as_ref()
        .map(|paths| {
            xmic_app_runtime::update_install::StartupConfirmation::from_arguments(&args, paths)
        })
        .transpose()?
        .flatten()
        .map(StartupConfirmationWriter::spawn)
        .transpose()?;
    let (mut initial_ui, start_in_tray) = paths
        .as_ref()
        .map(|paths| {
            let lifecycle = xmic_app_runtime::lifecycle::LifecycleController::new(
                xmic_app_runtime::lifecycle::LifecyclePreferencesStore::new(
                    paths.config_dir.join("app-preferences.json"),
                ),
            );
            (lifecycle.ui_preferences(), lifecycle.start_in_tray())
        })
        .unwrap_or_default();
    if mock {
        if args.iter().any(|a| a == "--locale=en") {
            initial_ui.language = xmic_app_runtime::preferences::Language::English;
        }
        if args.iter().any(|a| a == "--theme=light") {
            initial_ui.theme = xmic_app_runtime::preferences::ThemePreference::Light;
        }
    }
    if mock && args.iter().any(|a| a == "--theme=dark") {
        initial_ui.theme = xmic_app_runtime::preferences::ThemePreference::Dark;
    }
    let fixture_view = args
        .iter()
        .filter_map(|a| a.to_str().and_then(|s| s.strip_prefix("--view=")))
        .next()
        .unwrap_or("monitor")
        .to_owned();
    let fixture_stage = args
        .iter()
        .filter_map(|a| a.to_str().and_then(|s| s.strip_prefix("--stage=")))
        .next()
        .unwrap_or("aec")
        .to_owned();
    let startup = paths.map(|paths| (paths, parsed.dsp_library));
    let service: workspace::Service = Arc::new(Mutex::new(None));
    let tray = Arc::new(Mutex::new(Some(
        DesktopTray::start(TrayPresentation {
            show: "显示 XMic / Show XMic".into(),
            toggle: "开启处理 / Start processing".into(),
            quit: "退出 / Quit".into(),
            tooltip: "XMic".into(),
            processed: false,
            toggle_enabled: !mock,
        })
        .map_err(|e| e.to_string())?,
    )));
    let app_service = service.clone();
    let app_tray = tray.clone();
    Application::new()
        .with_assets(assets::Assets)
        .run(move |cx| {
            let mut confirmation_writer = startup_confirmation;
            let mut workspace_size = size(px(1120.), px(760.));
            if let Some(display) = cx.primary_display() {
                let screen = display.bounds().size;
                workspace_size.width = workspace_size.width.min(screen.width - px(48.)).max(px(720.));
                workspace_size.height = workspace_size.height.min(screen.height - px(100.)).max(px(520.));
            }
            let window = cx
                .open_window(
                    WindowOptions {
                        show:!start_in_tray,
                    titlebar: Some(TitlebarOptions {
                            title: Some(if mock{"XMic UI self-test"}else{"XMic"}.into()),
                            ..Default::default()
                        }),
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None,
                            workspace_size,
                            cx,
                        ))),
                        window_min_size: Some(size(px(720.), px(520.))),
                        ..Default::default()
                    },
                    |window, cx| {
                        window.on_window_should_close(cx, |window, _| {
                            if let Ok(handle) = window.window_handle()
                                && let RawWindowHandle::Win32(handle) = handle.as_raw()
                            {
                                unsafe {
                                    let _ = ShowWindow(HWND(handle.hwnd.get() as *mut _), SW_HIDE);
                                }
                            }
                            false
                        });
                        let view=cx.new(|cx|{let mut view=workspace::Workspace::new(app_service.clone(),initial_ui,cx);if mock{view.use_fixture();view.fixture_view(&fixture_view,&fixture_stage);}view});
                        view.read(cx).focus_root(window);
                        view
                    },
                )
                .expect("create XMic window");
            if let Some((paths,dsp_override))=startup {
                match ApplicationService::start(paths,dsp_override) {
                    Ok(service)=>*app_service.lock().unwrap()=Some(service),
                    Err(error)=>{let _=window.update(cx,|view,_,cx|view.backend_failed(error,cx));},
                }
            }
            cx.spawn(async move |cx| {
                let mut shutdown = None;
                let mut shutdown_completed = false;
                let mut confirmation_pending = false;
                let mut confirmation_ready = false;
                let mut normal_exit_finished = false;
                let mut retry_confirmation_at = Instant::now();
                let mut ticks = 0;
                let mut speech_notice_shown=false;
                loop {
                    Timer::after(Duration::from_millis(250)).await;
                    ticks += 1;
                    if let Some(writer) = confirmation_writer.as_ref() {
                        let mut disconnected = false;
                        loop {
                            match writer.results.try_recv() {
                                Ok((StartupConfirmationRequest::Ready, result)) => {
                                    confirmation_pending = false;
                                    if result.is_ok() {
                                        confirmation_ready = true;
                                        let _ = window.update(cx, |view, _, cx| {
                                            view.update_confirmation_result(true, cx)
                                        });
                                    } else {
                                        retry_confirmation_at =
                                            Instant::now() + Duration::from_secs(1);
                                        let _ = window.update(cx, |view, _, cx| {
                                            view.update_confirmation_result(false, cx)
                                        });
                                    }
                                }
                                Ok((StartupConfirmationRequest::NormalExit, _)) => {
                                    normal_exit_finished = true;
                                }
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }
                        if disconnected {
                            confirmation_writer = None;
                            confirmation_pending = false;
                            normal_exit_finished = shutdown_completed;
                        }
                    }
                    let command = app_tray
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(DesktopTray::try_recv);
                    if matches!(
                        command,
                        Some(TrayCommand::Show | TrayCommand::OverrideWarning)
                    ) {
                        let _ = window.update(cx, |_, w, _| shell::show_main_window(w));
                    }
                    if shutdown.is_none() && matches!(command, Some(TrayCommand::ToggleProcessing)) {
                        let guard = app_service.lock().unwrap();
                        if let Some(s) = guard.as_ref()
                            && let Some(state) = s.snapshot()
                        {
                            let c = if state.engine.desired_enabled {
                                xmic_app_runtime::service::ApplicationCommand::Stop
                            } else {
                                xmic_app_runtime::service::ApplicationCommand::Start
                            };
                            let _ = s.dispatch(c);
                        }
                    }
                    let ready = window
                        .update(cx, |view, window, cx| {
                            if shutdown.is_none() {
                                let visible=window.window_handle().ok().is_some_and(|handle|match handle.as_raw(){RawWindowHandle::Win32(handle)=>unsafe{let hwnd=HWND(handle.hwnd.get() as *mut _);IsWindowVisible(hwnd).as_bool()&&!IsIconic(hwnd).as_bool()},_=>false});
                                view.tick(visible,cx);
                            }
                            if matches!(command,Some(TrayCommand::OverrideWarning)){view.warn_override(cx);}
                            if mock&&ticks>=mock_ticks{mock_result.store(view.rendered,std::sync::atomic::Ordering::Release);}
                            let install_requested = view.snapshot.as_ref().is_some_and(|snapshot| snapshot.updater.transfer.install_request.is_some());
                            if install_requested || matches!(command, Some(TrayCommand::Quit)) || mock && ticks >= mock_ticks {
                                view.quitting = true;
                            }
                            view.rendered && view.snapshot.is_some() && !view.quitting
                        })
                        .unwrap_or(false);
                    let quitting = window
                        .update(cx, |view, _, _| view.quitting)
                        .unwrap_or(true);
                    if ready
                        && !quitting
                        && shutdown.is_none()
                        && !confirmation_ready
                        && !confirmation_pending
                        && Instant::now() >= retry_confirmation_at
                        && let Some(writer) = confirmation_writer.as_ref()
                    {
                        if writer
                            .request(StartupConfirmationRequest::Ready)
                            .is_ok()
                        {
                            confirmation_pending = true;
                        } else {
                            let _ = window.update(cx, |view, _, cx| {
                                view.update_confirmation_result(false, cx)
                            });
                            confirmation_writer = None;
                        }
                    }
                    if shutdown.is_none()
                        && let Ok((presentation,notice))=window.update(cx,|view,_,_|(view.tray_presentation(),view.snapshot.as_ref().is_some_and(|s|s.speech_notice_pending)))
                            && let Some(tray)=app_tray.lock().unwrap().as_ref(){
                                tray.update(presentation);
                                if notice&&!speech_notice_shown {tray.notify("XMic", "XMic 当前已关闭 / XMic is Off. 开启处理后再进行通话 / Turn on processing before your call.");speech_notice_shown=true;}
                                if matches!(command,Some(TrayCommand::OverrideWarning)){tray.notify("DSP 覆盖未应用 / DSP override not applied","请完全退出 XMic 后重试 / Fully exit XMic and retry with --dsp-library.");}
                            }
                    if !shutdown_completed && shutdown.is_none() && quitting {
                        let service = app_service.clone();
                        shutdown = Some(std::thread::spawn(move || {
                            if let Some(s) = service.lock().unwrap().as_mut() {
                                s.shutdown()
                            } else {
                                Ok(())
                            }
                        }));
                    }
                    if !shutdown_completed
                        && let Some(task) = &shutdown
                        && task.is_finished()
                    {
                        if let Some(task) = shutdown.take() {
                            let _ = task.join();
                        }
                        shutdown_completed = true;
                        if let Some(writer) = confirmation_writer.as_ref() {
                            if writer
                                .request(StartupConfirmationRequest::NormalExit)
                                .is_ok()
                            {
                                // This write is best-effort: process exit with code zero remains
                                // sufficient to classify a normal pre-confirmation quit.
                                normal_exit_finished = false;
                            } else {
                                confirmation_writer = None;
                                normal_exit_finished = true;
                            }
                        } else {
                            normal_exit_finished = true;
                        }
                    }
                    if shutdown_completed && normal_exit_finished {
                        let _ = cx.update(|cx| cx.quit());
                        break;
                    }
                }
            })
            .detach();
        });
    if let Some(service) = service.lock().unwrap().as_mut() {
        service.shutdown()?;
    }
    if let Some(tray) = tray.lock().unwrap().take() {
        tray.stop().map_err(|e| e.to_string())?;
    }
    if mock && !mock_success.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Native UI did not complete its render probe".into());
    }
    if mock && let Some(path) = args.get(2) {
        std::fs::write(path, r#"{"nativeUi":true,"completed":true}"#).map_err(|e| e.to_string())?;
    }
    Ok(())
}
