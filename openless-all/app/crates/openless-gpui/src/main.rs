#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod app_menu;
mod assets;
#[path = "../../../hosts/ask_attachments.rs"]
mod attachments;
mod desktop;
#[path = "../../../hosts/filesystem.rs"]
mod filesystem;
#[cfg(target_os = "linux")]
mod linux;
mod locale;
#[cfg(not(target_os = "linux"))]
mod native;
mod platform_capsule;
mod platform_login;
mod platform_voice_edit;
mod preferences;
mod profile_copy;
mod service;
#[cfg(target_os="linux")]
use openless_linux_host::update_check;
#[cfg(not(target_os="linux"))]
#[path="../../../../linux/host/src/update_check.rs"]
mod update_check;

use anyhow::Result;
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;
use openless_core::{BackendEvent, ports::HostAction};
use service::Data;
use std::sync::Arc;

enum Message {
    RestartWithCopy,
    SuiteSaved(gpui::EntityId),
    StyleSaved(gpui::EntityId),
    AskChanged,
    AskVoice(openless_core::SessionId, String),
    Core(Box<BackendEvent>),
    Resync,
    Loaded(u64, Result<Data>),
    Finished(u64, Result<()>),
    PlaybackEnded(Arc<std::sync::atomic::AtomicBool>, Result<()>),
    HistoryPreview(String, String),
    ModelTest(Box<openless_core::LocalAsrTestResult>),
    Sync(u64, Box<desktop::SyncEvent>),
    Failure(String),
    Host(HostAction),
    #[cfg(not(target_os = "linux"))]
    Settings,
    ActivateStyle(String),
    Microphone(String),
    PreviousStyle,
    Quit,
}

fn main() -> Result<()> {
    filesystem::install();
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--ask-pdf-worker")) {
        std::process::exit(attachments::pdf_worker());
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = openless_linux_control::native_control::terminal_entry(
        &std::env::args().collect::<Vec<_>>(),
        env!("CARGO_PKG_VERSION"),
    ) {
        std::process::exit(code);
    }
    let executor = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("openless")
            .build()?,
    );
    let _entered = executor.enter();
    let (send, receive) = async_channel::bounded(128);
    #[cfg(target_os = "linux")]
    let dir = linux::data_dir()?;
    #[cfg(not(target_os = "linux"))]
    let dir = native::data_dir()?;
    #[cfg(not(target_os = "linux"))]
    let Some(_instance) = native::acquire(&dir, send.clone())? else {
        return Ok(());
    };
    #[cfg(target_os = "linux")]
    let Some(host) = linux::Host::open(&dir, &executor)? else {
        return Ok(());
    };
    #[cfg(target_os = "linux")]
    let backend = host.backend.clone();
    #[cfg(not(target_os = "linux"))]
    profile_copy::activate(&dir)?;
    #[cfg(not(target_os = "linux"))]
    let backend = native::open(&dir, Arc::new(native::WindowActions(send.clone())))?;
    #[cfg(not(target_os = "linux"))]
    backend.bind_restore_runtime_effects(Arc::new(RestoreEffects))?;
    #[cfg(not(target_os = "linux"))]
    executor.block_on(backend.start())?;
    let mut settings = preferences::load(&dir).map_err(anyhow::Error::msg)?;
    platform_login::install(&dir, &mut settings, backend.clone(), send.clone());
    let mut events = backend.subscribe();
    let updates = send.clone();
    #[cfg(windows)]
    let capture_changed = {
        let errors = send.clone();
        openless_gpui_native::capture_settings_worker(backend.clone(), move |error| {
            let errors = errors.clone();
            tokio::spawn(async move {
                let _ = errors.send(Message::Failure(error)).await;
            });
        })
    };
    let listener = executor.spawn(async move {
        loop {
            let message = match events.recv().await {
                Ok(event) => {
                    #[cfg(windows)]
                    if matches!(
                        &event.kind,
                        openless_core::BackendEventKind::PreferencesChanged(_)
                    ) {
                        let _ = capture_changed.send(());
                    }
                    Message::Core(Box::new(event))
                }
                Err(openless_core::EventRecvError::Lagged(_)) => {
                    #[cfg(windows)]
                    let _ = capture_changed.send(());
                    Message::Resync
                }
                Err(openless_core::EventRecvError::Closed) => break,
                Err(openless_core::EventRecvError::Empty) => continue,
            };
            if updates.send(message).await.is_err() {
                break;
            }
        }
    });
    #[cfg(target_os = "linux")]
    let has_tray = host.tray_available();
    #[cfg(target_os = "linux")]
    let worker = host.serve(send.clone(), executor.handle().clone());
    let app_backend = Arc::clone(&backend);
    let notify = send.clone();
    let application = Application::new().with_assets(assets::Assets);
    #[cfg(target_os = "macos")]
    {
        let reopen = send.clone();
        application.on_reopen(move |_| {
            let _ = reopen.try_send(Message::Host(HostAction::ShowMain));
        });
    }
    application.run(move |cx: &mut App| {
        // AppKit can terminate inside the run loop. Drain before GPUI starts
        // its time-limited wait for asynchronous quit handlers.
        cx.on_app_quit(|_| {
            preferences::flush_saves();
            async {}
        })
        .detach();
        gpui_component::init(cx);
        #[cfg(target_os = "macos")]
        app_menu::install(&locale::Catalog::new(&settings.locale), notify.clone(), cx);
        #[cfg(not(target_os = "linux"))]
        let has_tray = match native::tray(
            &app_backend,
            &locale::Catalog::new(&settings.locale),
            notify.clone(),
        ) {
            Ok(tray) => {
                native::watch_tray(app_backend.clone(), cx);
                let mut tray = Some(tray);
                cx.on_app_quit(move |_| {
                    tray.take();
                    async {}
                })
                .detach();
                true
            }
            Err(error) => {
                let _ = notify.try_send(Message::Failure(error.to_string()));
                false
            }
        };
        let minimized = platform_login::minimized(&settings, &app_backend, has_tray);
        let mut dimensions = if cfg!(target_os = "macos") {
            size(px(1400.), px(900.))
        } else {
            size(px(1240.), px(800.))
        };
        if let Some(display) = cx.primary_display() {
            let available = display.bounds().size;
            let inset = if cfg!(windows) { px(96.) } else { px(68.) };
            dimensions.width = dimensions.width.min(available.width);
            dimensions.height = dimensions.height.min(available.height - inset);
        }
        let bounds = Bounds::centered(None, dimensions, cx);
        let options = WindowOptions {
            show: !minimized,
            focus: !minimized,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(
                px(980.).min(dimensions.width),
                px(640.).min(dimensions.height),
            )),
            titlebar: Some(TitlebarOptions {
                title: Some(env!("OPENLESS_DATA_DIR_NAME").into()),
                appears_transparent: cfg!(target_os = "macos"),
                traffic_light_position: cfg!(target_os = "macos")
                    .then(|| gpui::point(px(16.), px(16.))),
            }),
            app_id: Some(env!("OPENLESS_APP_ID").into()),
            ..Default::default()
        };
        if let Err(error) = cx.open_window(options, move |window, cx| {
            if has_tray {
                window.on_window_should_close(cx, |window, _| {
                    #[cfg(target_os = "macos")]
                    native::hide_main(window);
                    #[cfg(not(target_os = "macos"))]
                    window.minimize_window();
                    false
                });
            }
            #[cfg(target_os = "linux")]
            if minimized {
                // GPUI 0.2.2 maps Linux windows unconditionally. Wait for initial configure.
                window.on_next_frame(|window, _| window.minimize_window());
            }
            #[cfg(target_os = "macos")]
            if !minimized {
                window.on_next_frame(|window, cx| {
                    cx.activate(true);
                    window.activate_window();
                    window.refresh();
                });
            }
            let view = cx.new(|cx| {
                desktop::Desktop::new(app_backend, settings, notify, receive, window, cx)
            });
            cx.new(|cx| Root::new(view, window, cx))
        }) {
            eprintln!("OpenLess window: {error}");
            cx.quit();
            return;
        }
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        if !minimized {
            cx.activate(true);
        }
    });
    preferences::flush_saves();
    send.close();
    listener.abort();
    #[cfg(target_os = "linux")]
    {
        worker.thread().unpark();
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("Linux desktop worker panicked"))?;
    }
    #[cfg(not(target_os = "linux"))]
    executor.block_on(backend.shutdown())?;
    Ok(())
}

struct RestoreEffects;

impl openless_core::config::RestoreRuntimeEffects for RestoreEffects {
    fn apply_target(
        &self,
        target: openless_core::UserPreferences,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), openless_core::BackendError>> + Send>>
    {
        Box::pin(async move {
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            Ok(())
        })
    }
}
