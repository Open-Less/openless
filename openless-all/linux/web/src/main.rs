//! Linux 后端 + HTTP 命令桥。**不渲染任何界面**：窗口由 Qt 宿主
//! （`linux-qt`）或任何浏览器提供。
//!
//! 三种宿主共用同一条协议：
//!   `POST /api/invoke {id,command,args}` → `{ok,value|error}`
//!   `GET  /api/events`（SSE，事件与 GTK/Qt 同一套映射）
//!
//! 静态资源用一个只在 127.0.0.1 上监听的小 HTTP 服务提供（Chromium 拒绝
//! file:// 下的 ES module / fetch）。
mod ctl;
mod events;
mod local_asr;
mod recording_events;
mod voice_edit;
mod ask;
mod host;
mod hotkeys;
mod shortcut_capture;
mod lifecycle;
mod system;
mod typography;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use serde_json::{json, Value};

struct Host {
    headless: bool,
    shutdown: std::sync::Arc<lifecycle::Shutdown>,
    backend: Option<std::sync::Arc<openless_core::OpenLessBackend>>,
    runtime: Option<std::sync::Arc<tokio::runtime::Runtime>>,
    settings_runtime: Option<std::sync::Arc<dyn openless_core::SettingsRuntime>>,
    /// 胶囊/QA 的窗口级状态：这些不属于后端，属于宿主展示层。
    qa_expanded: std::sync::Mutex<bool>,
    /// 云同步状态的短缓存（250ms）：界面高频轮询时不必每次重新序列化。
    cloud_sync_status_cache: std::sync::Mutex<Option<(std::time::Instant, Value)>>,
    capsule_transcript_visible: std::sync::Mutex<bool>,
    capsule_language_menu: std::sync::Mutex<bool>,
    shortcut_recording_active: std::sync::Arc<shortcut_capture::Control>,
    /// 托盘命令（显示窗口 / 退出）走这条广播，SSE 把它和 Core 事件一起推给渲染宿主。
    /// 宿主侧事件（托盘命令、core 的 host action）共用的广播通道。
    host_events: tokio::sync::broadcast::Sender<(String, String)>,
    /// core 处在「润色预览」模式时为 true；`get_selection_polish_preview` 用它做门禁。
    selection_preview_pending: std::sync::atomic::AtomicBool,
    ask: Option<std::sync::Arc<ask::AskHost>>,
    voice_edit: std::sync::Arc<voice_edit::VoiceEdit>,
    text_access: std::sync::Arc<openless_linux_host::TextAccess>,
    global_shortcuts: std::sync::Arc<openless_linux_host::GlobalShortcuts>,
    x11_hotkeys_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    mic_monitor: hotkeys::MicMonitorSlot,
    /// core 的 host action 队列（窗口显隐、打开外链、重启…）。
    host_actions: Option<std::sync::Arc<openless_linux_host::LinuxHostActions>>,
    /// action pump 的唤醒端：core 推一个 action 就 send 一次，线程立刻 drain。
    action_wake_rx: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

/// 恢复（云端同步还原）之后要在宿主编生效的效果。
///
/// Tauri 那边会重建热键监听、改代理、刷新托盘；Linux 这边的热键由 fcitx5 插件
/// 与监听线程自行跟随偏好变化，所以这里做两件必须做的事：校验快捷键不冲突、
/// 同步代理开关。失败要如实返回，让恢复流程回滚而不是假装成功。
struct LinuxRestoreEffects;

impl openless_core::config::RestoreRuntimeEffects for LinuxRestoreEffects {
    fn apply_target(
        &self,
        target: openless_core::UserPreferences,
    ) -> futures_util::future::BoxFuture<'static, Result<(), openless_core::BackendError>> {
        Box::pin(async move {
            // 快捷键冲突**不阻断恢复**：云端偏好是本机自己同步上去的，
            // 冲突通常来自两台机器的默认值差异。Linux 的热键由 fcitx5 插件
            // 与监听线程按偏好生效，冲突项会被忽略，不影响其余配置落地。
            // （Tauri 在这里直接返回 Err 是因为它的桌面路径不支持 Linux，
            //   那条分支我们是唯一实现者，不能照抄。）
            if let Err(reason) = openless_core::reject_hotkey_collisions(&target) {
                eprintln!("[linux-web] 恢复的快捷键有冲突，保留本机设置继续：{reason}");
            }
            openless_core::net::set_use_system_proxy(target.use_system_proxy);
            Ok(())
        })
    }
}

/// 极简日志桥：把 core 的 `log` 输出转到 stderr（→ journal）。
/// 不引依赖，但能让我们看到 `[e2ee-token]` / `[core]` 这类关键诊断。
struct StderrLogger;

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--ask-pdf-worker") {
        std::process::exit(ask::pdf_worker());
    }
    if args.get(1).map(String::as_str) == Some("--ctl") {
        std::process::exit(ctl::run_cli(&args[2..]));
    }
    let cli_headless = host::headless_mode(&args, std::env::var("OPENLESS_EDITION").ok().as_deref()
        .or(option_env!("OPENLESS_EDITION")));

    // 单实例必须在读数据目录之前抢到：两个后端同时跑会互相覆盖历史/凭据。
    let _instance_guard = match host::claim_single_instance(&data_dir()) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("[linux-web] backend ownership refused: {error}");
            std::process::exit(if error.kind() == std::io::ErrorKind::AddrInUse { 0 } else { 1 });
        }
    };
    // Keep file creation/rotation after ownership, but before any backend startup.
    initialize_logging(&data_dir());
    let host = std::sync::Arc::new(init_host(cli_headless));
    lifecycle::watch_login(host.clone());
    let lifecycle_runtime = host.runtime.clone().unwrap_or_else(|| std::sync::Arc::new(tokio::runtime::Runtime::new().expect("lifecycle runtime")));
    let signals = {
        let _entered = lifecycle_runtime.enter();
        lifecycle::Signals::install().ok()
    };
    let dist = resolve_dist();
    if cli_headless {
        println!("[linux-web] CLI-only mode: HTTP listener disabled; use the private same-user control socket");
    } else {
    let session_token = request_origin::SessionToken::generate();
    match serve_dir(dist.clone(), host.clone(), session_token.clone()) {
        Ok(port) => {
            let mut url = format!("http://127.0.0.1:{port}/index.html");
            // 排障对照：OPENLESS_NO_TRANSITION=1 时页面走 reduced-motion 路径（无过渡动画），
            // 用来区分「抖动来自动画」还是「抖动来自布局/滚动条」。
            if std::env::var("OPENLESS_NO_TRANSITION").ok().as_deref() == Some("1") {
                url.push_str("?noTransition=1");
            }
            // 对照：OPENLESS_PAGE_FADE=1 恢复淡入过渡（默认 GTK 宿主是瞬时切换）。
            if std::env::var("OPENLESS_PAGE_FADE").ok().as_deref() == Some("1") {
                url.push_str(if url.contains('?') { "&pageTransition=fade" } else { "?pageTransition=fade" });
            }
            // 宿主传进来的桥 socket：窗口层后续通过它订阅事件（目前只记录，便于排障）。
            if let Some(index) = args.iter().position(|arg| arg == "--host-socket") {
                if let Some(socket) = args.get(index + 1) {
                    println!("[linux-web] 宿主桥 socket: {socket}");
                }
            }
            // The window layer only needs the port: whether to hide on launch is decided
            // by the autostart entry (`--minimized`), never by a preference, so a stale
            // setting cannot make a manual launch look like a failed start.
            // Private child-to-host pipe only; never include the token in logs or URLs.
            println!("OPENLESS_READY={port} {}", session_token.as_str());
            println!("[linux-web] serving {} at {}", dist.display(), url);
        }
        Err(error) => {
            eprintln!("[linux-web] 静态资源目录不可用（{}）：{error}", dist.display());
            std::process::exit(1);
        }
    }

    }
    // CLI-only startup exposes no loopback HTTP API to other login users.
    // 再无头 GUI 分支：窗口渲染由 Qt/GTK 宿主负责，这里只提供 /api、ctl 控制面与静态资源。
    println!("[linux-web] 后端就绪，等待宿主或终端连接");
    let control_lease = ctl::spawn_server(host.clone());
    // 自动接入已运行的 AT-SPI2 辅助功能总线（仅监听焦点元数据，不弹窗、不读文档、不激活服务），
    // 让非 Fcitx5 插入与全字段语音编辑开箱即用，无需用户手动到设置页找开关。
    if !cli_headless {
        let text_access = host.text_access.clone();
        let shutdown = host.shutdown.clone();
        std::thread::Builder::new()
            .name("openless-atspi-auto".into())
            .spawn(move || {
                if shutdown.is_requested() { return; }
                if text_access.enable().is_ok() {
                    if shutdown.is_requested() { text_access.disable(); }
                    else { println!("[linux-web] AT-SPI2 文本目标已自动启用"); }
                }
            })
            .ok();
    }
    // 无头模式仍要挂热键监听：快捷键 → 听写/QA → 事件推给渲染宿主。
    // 之前漏了这步，所以「按快捷键没反应」。
    if let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.clone()) {
        hotkeys::spawn_headless(
            backend,
            runtime,
            host.voice_edit.clone(),
            host.host_events.clone(),
            host.mic_monitor.clone(),
            host.global_shortcuts.clone(),
            host.x11_hotkeys_active.clone(),
            host.shortcut_recording_active.clone(),
            if host.headless { None } else { host.ask.clone() },
        );
    }
    // 托盘由这里负责（StatusNotifierItem），而不是渲染宿主：菜单项、本地化
    // （8 种语言）与命令语义因此与 macOS/Windows 完全一致。
    // 纯无头终端模式且无 D-Bus 会话时跳过托盘注册。
    if !cli_headless {
        spawn_tray(host.clone());
    }
    if let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.as_ref()) {
        runtime.spawn(async move {
            let prefs = backend.get_preferences();
            if !prefs.auto_update_check { return; }
            let beta = if prefs.update_channel_explicit {
                prefs.update_channel == openless_core::shared_types::UpdateChannel::Beta
            } else {
                openless_linux_host::update_check::app_version().to_ascii_lowercase().contains("beta")
            };
            use openless_linux_host::update_check::UpdateChannel;
            if let Ok(Some(update)) = fetch_update_manifest(if beta { UpdateChannel::Beta } else { UpdateChannel::Stable }).await {
                if update["newer"] == true {
                    if let Some(version) = update["version"].as_str() {
                        // Startup checks are silent: a version-only desktop popup
                        // looks like an unsolicited launch/error notification.
                        log::info!("Linux update available: {version}");
                    }
                }
            }
        });
    }
    let wake_rx = host
        .action_wake_rx
        .lock()
        .expect("action wake lock poisoned")
        .take();
    if !cli_headless {
        if let Some(wake_rx) = wake_rx {
            spawn_host_actions(host.clone(), wake_rx);
        }
    }
    spawn_device_watcher(host.clone());
    let clean = lifecycle_runtime.block_on(lifecycle::wait_and_shutdown(host.clone(), signals));
    if let Some(lease) = control_lease { lease.cleanup(); }
    drop(_instance_guard);
    if !clean { std::process::exit(1); }
}

fn initialize_logging(dir: &Path) {
    if let Err(error) = openless_linux_host::init_file_logger(dir) {
        eprintln!("[linux-web] file logger unavailable: {error}");
        static LOGGER: StderrLogger = StderrLogger;
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
    }
}

fn resolve_dist() -> PathBuf {
    if let Ok(dir) = std::env::var("OPENLESS_DIST") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            // 包内布局：二进制在 `/usr/lib/openless/`，页面在 `web/dist`（或 `dist`）。
            // 也兼容二进制被放在 `/usr/bin` 的老布局。
            let candidates = [
                dir.join("web/dist"),
                dir.join("dist"),
                dir.join("../lib/openless/web/dist"),
                dir.join("../../lib/openless/web/dist"),
                dir.join("../../share/openless/web/dist"),
            ];
            for candidate in candidates {
                if candidate.join("index.html").is_file() {
                    return candidate;
                }
            }
        }
    }
    // 开发期直接 `cargo run`：源码树里的 dist。
    // 注意这个路径是**编译期**写死的，装到用户机器上并不存在，所以只在它真的有页面时用。
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist");
    if dev.join("index.html").is_file() {
        return dev;
    }
    dev
}

/// 托盘：菜单与 macOS/Windows 对齐（显示主窗口 / 输出风格 / 选择麦克风 / 退出），
/// 文案用 Rust 侧同一份 8 语言目录。
///
/// 窗口与退出属于渲染宿主的职责，所以通过 `tray:command` 事件转交（Qt 宿主在
/// `/api/events` 上接收）；风格与麦克风直接改后端偏好。
fn spawn_tray(host: std::sync::Arc<Host>) {
    std::thread::Builder::new()
        .name("openless-tray".into())
        .spawn(move || {
            let tray = match openless_linux_host::LinuxTray::start() {
                Ok(tray) => tray,
                Err(error) => {
                    eprintln!("[linux-web] 托盘注册失败：{error}");
                    return;
                }
            };
            println!("[linux-web] 托盘已注册");
            let lang = openless_linux_host::LocalePref::from_tag("system").resolve();
            let _ = tray.set_lang(lang);
            let mut logged_styles = false;
            let mut devices_rx = host.host_events.subscribe();
            let mut devices_dirty = true;
            loop {
                // 托盘和设置页消费同一个麦克风变化事件。
                while let Ok((name, _)) = devices_rx.try_recv() {
                    if name == "microphone:devices-changed" {
                        devices_dirty = true;
                    }
                }
                let Some(backend) = host.backend.clone() else {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    continue;
                };
                // 麦克风列表随插拔刷新；风格列表只拉一次（改动走偏好事件）。
                if devices_dirty {
                    if let Some(runtime) = host.runtime.clone() {
                        if let Ok(devices) =
                            runtime.block_on(backend.services().platform.microphone_devices())
                        {
                            let selected = backend.get_preferences().microphone_device_name;
                            let mics = devices
                                .into_iter()
                                .map(|device| openless_linux_host::TrayMicrophone {
                                    is_default: device.is_default,
                                    name: device.name.clone(),
                                    selected: selected == device.name,
                                })
                                .collect::<Vec<_>>();
                            let _ = tray.set_microphones(mics);
                        }
                        devices_dirty = false;
                    }
                }
                if !logged_styles {
                    // 输出风格子菜单：与 macOS/Windows 的「输出风格」一致。
                    let active = backend.get_preferences().active_style_pack_id;
                    if let Ok(packs) = backend.list_style_packs(&active) {
                        let styles = packs
                            .into_iter()
                            .map(|pack| openless_linux_host::TrayStyle {
                                active: pack.id == active,
                                id: pack.id.clone(),
                                name: pack.name.clone(),
                            })
                            .collect::<Vec<_>>();
                        let _ = tray.set_styles(styles);
                    }
                    logged_styles = true;
                }
                tray.drain(|command| match command {
                    openless_linux_host::TrayCommand::ShowMain => {
                        let _ = host.host_events.send(("tray:command".into(), "\"show\"".into()));
                    }
                    openless_linux_host::TrayCommand::Quit => {
                        host.shutdown.request();
                    }
                    openless_linux_host::TrayCommand::ActivatePreviousStyle => {
                        let _ = backend.activate_previous_style_pack();
                    }
                    openless_linux_host::TrayCommand::SelectStyle(id) => {
                        if let Err(error) = backend.activate_style_pack(&id) {
                            eprintln!("[linux-web] 托盘切换风格失败：{error}");
                        }
                    }
                    openless_linux_host::TrayCommand::SelectMicrophone(device) => {
                        if let Err(error) = backend.select_microphone_device(device) {
                            eprintln!("[linux-web] 托盘切换麦克风失败：{error}");
                        }
                    }
                });
                if let Some(error) = tray.take_error() {
                    eprintln!("[linux-web] 托盘出错：{error}");
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        })
        .ok();
}

/// core 的 host action（窗口显隐 / 打开外链 / 重启 / 通知）→ 渲染宿主。
///
/// 这些 action 以前没人 drain，等于全部被丢掉：所以「润色预览」窗口不弹、
/// 从热键打开 QA 面板也没反应。
///
/// 取值方式**事件驱动**：`LinuxHostActions::set_wake` 注入一个回调，
/// core 每推一个 action 就通过 channel 叫醒这个线程立刻 drain —— 不做定时轮询。
fn spawn_host_actions(host: std::sync::Arc<Host>, wake: std::sync::mpsc::Receiver<()>) {
    std::thread::Builder::new()
        .name("openless-host-actions".into())
        .spawn(move || {
            loop {
                // 阻塞等待唤醒；超时兜底只为处理「唤醒丢失」的极端情况。
                let _ = wake.recv_timeout(std::time::Duration::from_secs(30));
                let Some(actions) = host.host_actions.clone() else {
                    continue;
                };
                actions.drain(|action| {
                    use openless_core::HostAction as A;
                    let event: Option<(&str, Value)> = match action {
                        A::ShowSelectionPreview => {
                            host.selection_preview_pending
                                .store(true, std::sync::atomic::Ordering::SeqCst);
                            let _ = host.host_events.send((
                                "selection-polish-preview:shown".into(),
                                "{}".into(),
                            ));
                            Some(("host:action", json!({ "action": "showQa" })))
                        }
                        A::HideSelectionPreview => {
                            host.selection_preview_pending
                                .store(false, std::sync::atomic::Ordering::SeqCst);
                            let _ = host.host_events.send((
                                "selection-polish-preview:hide".into(),
                                "{}".into(),
                            ));
                            None
                        }
                        A::ShowQa => Some(("host:action", json!({ "action": "showQa" }))),
                        A::HideQa => Some(("host:action", json!({ "action": "hideQa" }))),
                        A::ShowMain | A::FocusMain => {
                            Some(("host:action", json!({ "action": "showMain" })))
                        }
                        A::OpenExternalUrl(url) => {
                            Some(("host:action", json!({ "action": "openUrl", "url": url })))
                        }
                        A::OpenSystemSettings(target) => Some((
                            "host:action",
                            json!({ "action": "openSystemSettings", "target": target }),
                        )),
                        A::RequestRestart => {
                            Some(("host:action", json!({ "action": "restart" })))
                        }
                        A::Notify(text) => {
                            Some(("host:action", json!({ "action": "notify", "text": text })))
                        }
                        // 听写浮层由胶囊自己的事件流驱动；Less Computer 未在 Linux 提供。
                        A::ShowDictationFeedback | A::HideDictationFeedback | A::ShowLessComputer => {
                            None
                        }
                    };
                    if let Some((name, payload)) = event {
                        let _ = host.host_events.send((name.to_string(), payload.to_string()));
                    }
                });
            }
        })
        .ok();
}

/// 麦克风热插拔：用 inotify 监视 `/dev/snd`，设备节点增删时立刻刷新。
///
/// 不轮询：`/dev/snd/controlC*` 一出现/消失就说明声卡变了（USB、蓝牙、HDMI 都走这里），
/// 内核直接通知我们。inotify 初始化失败时才退回 5 秒轮询——那种情况基本只出现在
/// 容器里没有 /dev/snd 的环境。
fn spawn_device_watcher(host: std::sync::Arc<Host>) {
    std::thread::Builder::new()
        .name("openless-devices".into())
        .spawn(move || {
            let mut signature: Option<Vec<String>> = None;
            let mut refresh = |host: &std::sync::Arc<Host>, first: bool| {
                let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.clone())
                else {
                    return;
                };
                let Ok(devices) = runtime.block_on(backend.services().platform.microphone_devices())
                else {
                    return;
                };
                let mut names = devices
                    .iter()
                    .map(|device| format!("{}|{}", device.name, device.is_default))
                    .collect::<Vec<_>>();
                names.sort();
                if signature.as_ref() != Some(&names) {
                    if !first && signature.is_some() {
                        println!("[linux-web] 麦克风设备变化：{} 个", names.len());
                        let _ = host.host_events.send((
                            "microphone:devices-changed".into(),
                            json!({ "count": names.len() }).to_string(),
                        ));
                    }
                    signature = Some(names);
                }
            };

            refresh(&host, true);

            // inotify 钩子。`IN_CREATE|IN_DELETE|IN_ATTRIB` 覆盖声卡节点增删与权限变化。
            const IN_CREATE: u32 = 0x0000_0100;
            const IN_DELETE: u32 = 0x0000_0200;
            const IN_ATTRIB: u32 = 0x0000_0004;
            const IN_NONBLOCK: i32 = 0o4000;
            unsafe {
                let fd = libc::inotify_init1(IN_NONBLOCK);
                if fd >= 0 {
                    let dir = std::ffi::CString::new("/dev/snd").unwrap_or_default();
                    let watch = libc::inotify_add_watch(
                        fd,
                        dir.as_ptr(),
                        IN_CREATE | IN_DELETE | IN_ATTRIB,
                    );
                    if watch >= 0 {
                        let mut buffer = [0u8; 4096];
                        loop {
                            // 阻塞读：没有事件时内核把线程挂住，等价于 hook。
                            let mut pollfd = libc::pollfd {
                                fd,
                                events: libc::POLLIN,
                                revents: 0,
                            };
                            // /dev/snd does not change when a PipeWire virtual
                            // source, default source, Bluetooth profile, or
                            // WirePlumber policy changes. Keep the kernel hook,
                            // but wake periodically for a bounded reconciliation.
                            let ready = libc::poll(&mut pollfd, 1, 5_000);
                            if ready < 0 {
                                continue;
                            }
                            if ready == 0 {
                                refresh(&host, false);
                                continue;
                            }
                            let read = libc::read(
                                fd,
                                buffer.as_mut_ptr() as *mut libc::c_void,
                                buffer.len(),
                            );
                            if read <= 0 {
                                continue;
                            }
                            // 内核可能一次给多个事件；合并去抖后刷一次。
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            while libc::read(
                                fd,
                                buffer.as_mut_ptr() as *mut libc::c_void,
                                buffer.len(),
                            ) > 0 {}
                            refresh(&host, false);
                        }
                    }
                    libc::close(fd);
                }
            }

            // 兜底：拿不到 inotify 时（无 /dev/snd 的容器）才用低频轮询。
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                refresh(&host, false);
            }
        })
        .ok();
}

fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OPENLESS_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share"));
    home.join("OpenLess")
}

fn read_json(path: &Path) -> Option<Value> {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok())
}

fn init_host(headless: bool) -> Host {
    let (host_events, _) = tokio::sync::broadcast::channel::<(String, String)>(64);
    let engine_events = host_events.clone();
    openless_linux_host::local_asr::listen_engine_progress(move |payload| {
        let _ = engine_events.send(("sherpa-engine-progress".into(), payload.to_string()));
    });
    let text_access = std::sync::Arc::new(openless_linux_host::TextAccess::default());
    let mut host = Host {
        headless,
        shutdown: Default::default(),
        backend: None,
        ask: None,
        runtime: None,
        settings_runtime: None,
        capsule_transcript_visible: std::sync::Mutex::new(false),
        capsule_language_menu: std::sync::Mutex::new(false),
        shortcut_recording_active: Default::default(),
        qa_expanded: std::sync::Mutex::new(false),
        cloud_sync_status_cache: std::sync::Mutex::new(None),
        host_events,
        selection_preview_pending: std::sync::atomic::AtomicBool::new(false),
        voice_edit: std::sync::Arc::new(voice_edit::VoiceEdit::with_text_access(
            std::sync::Arc::clone(&text_access),
        )),
        text_access,
        global_shortcuts: Default::default(),
        x11_hotkeys_active: Default::default(),
        mic_monitor: Default::default(),
        host_actions: None,
        action_wake_rx: std::sync::Mutex::new(None),
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => std::sync::Arc::new(runtime),
        Err(error) => {
            eprintln!("[linux-web] tokio 运行时创建失败：{error}");
            return host;
        }
    };
    let home_dir = std::env::var("HOME").ok().map(PathBuf::from);
    let profile = if headless {
        openless_linux_host::default_linux_platform_profile()
    } else {
        openless_linux_host::linux_platform_profile(
            openless_linux_host::LinuxCapabilitySnapshot::detect(true).capabilities,
        )
    };
    let config = openless_core::BackendConfig {
        data_dir: data_dir(),
        home_dir,
        ..openless_core::BackendConfig::for_profile(profile)
    };
    // host action 队列由这里创建，并注入一个唤醒回调：core 一推 action 就
    // 通过 channel 叫醒 pump 线程，不需要轮询。
    let (wake_tx, wake_rx) = std::sync::mpsc::channel::<()>();
    host.action_wake_rx = std::sync::Mutex::new(Some(wake_rx));
    let host_actions = std::sync::Arc::new(if headless {
        openless_linux_host::LinuxHostActions::headless()
    } else {
        openless_linux_host::LinuxHostActions::new(Some(std::sync::Arc::new(move || {
            let _ = wake_tx.send(());
        })))
    });
    let _guard = runtime.enter();
    let usage_events = host.host_events.clone();
    match openless_linux_host::LinuxBackendBuilder::from_shared_providers_with_usage_listener(config, move || {
        let _ = usage_events.send(("service-usage:changed".into(), "{}".into()));
    })
        .and_then(|builder| builder.with_host_actions(host_actions.clone())
            .with_text_inserter(std::sync::Arc::new(openless_linux_host::LinuxTextInserter::new(host.text_access.clone())))
            .build())
    {
        Ok(runtime_parts) => {
            println!("[linux-web] 后端就绪（openless-core 已装配）");
            // 必须在 start() **之前**绑定恢复效果：启动流程里的
            // `recover_registered()` 会用它在崩溃/中断后完成上一次恢复的收尾，
            // 晚绑定会让状态卡在 recovery_required，之后所有设置改动都被拒绝。
            if let Err(error) = runtime_parts
                .backend
                .bind_restore_runtime_effects(std::sync::Arc::new(LinuxRestoreEffects))
            {
                eprintln!("[linux-web] 恢复效果绑定失败：{error}");
            }
            // 必须显式 `start()`：core 的 `running` 标志不置位时，
            // 所有会改状态的命令（start_dictation 等）都会返回
            // "backend is not started" —— 表现就是「按快捷键没反应」。
            match runtime.block_on(runtime_parts.backend.start()) {
                Ok(_) => println!("[linux-web] 后端已启动"),
                Err(error) => log::error!("{}", startup_failure_log(&error)),
            }
            // E2EE 云同步的会话只在「真正连一次」之后才会恢复：纯 `status()`
            // 在冷启动永远是 signed_out（界面据此提示「请重新登录」）。
            // 这里启动后连一次（未启用同步时只是握手，不会上传），
            // 让状态、账号、hasCloudSnapshot 等字段从一开始就是真实的。
            // 与 Tauri 对齐：启动后只做 ensure_runtime_ready（恢复围栏检查）
            // 和 remote_input 配置；**不主动 sync_now**。
            match runtime_parts.backend.ensure_runtime_ready() {
                Ok(()) => {}
                Err(error) => eprintln!("[linux-web] 运行时就绪检查未通过：{error}"),
            }
            {
                let backend = runtime_parts.backend.clone();
                let mut events = backend.subscribe();
                runtime.spawn(async move {
                    let mut last = None;
                    loop {
                        let prefs = backend.get_preferences();
                        let config = openless_core::RemoteInputConfig { enabled: prefs.remote_input_enabled, port: prefs.remote_input_port };
                        if last.as_ref() != Some(&config) {
                            last = Some(config.clone());
                            if let Err(error) = backend.services().remote_input.configure(config).await {
                                log::warn!("[linux-web] remote input configuration failed: {error}");
                            }
                        }
                        loop {
                            match events.recv().await {
                                Ok(event) if matches!(event.kind, openless_core::BackendEventKind::PreferencesChanged(_)) => break,
                                Err(openless_core::EventRecvError::Closed) => return,
                                Err(openless_core::EventRecvError::Lagged(_)) => break,
                                _ => {}
                            }
                        }
                    }
                });
            }
            if !headless {
                let mut notification_events = runtime_parts.backend.subscribe();
                runtime.spawn(async move {
                    loop {
                        match notification_events.recv().await {
                            Ok(event) => { if let Some(notice) = openless_linux_host::notifications::from_backend_event(&event) { openless_linux_host::notifications::publish(notice); } },
                            Err(openless_core::EventRecvError::Lagged(_) | openless_core::EventRecvError::Empty) => continue,
                            Err(openless_core::EventRecvError::Closed) => break,
                        }
                    }
                });
            }
            let ask = std::sync::Arc::new(ask::AskHost::new(runtime_parts.backend.clone(), data_dir(), host.text_access.clone(), runtime.handle().clone()));
            let mut desktop_events = ask.desktop.subscribe();
            let desktop_sink = host.host_events.clone();
            runtime.spawn(async move {
                loop {
                    match desktop_events.recv().await {
                        Ok(event) => { let _ = desktop_sink.send(event); },
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            let mut ask_events = ask.subscribe();
            let sink = host.host_events.clone();
            runtime.spawn(async move {
                loop {
                    match ask_events.recv().await {
                        Ok(event) => { let _ = sink.send(("ask:event".into(), ask::public_event(&event).to_string())); }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            let ask_policy = ask.clone();
            let backend_policy = runtime_parts.backend.clone();
            let mut policy_events = backend_policy.subscribe();
            runtime.spawn(async move {
                let mut keep = backend_policy.get_preferences().qa_save_history;
                loop {
                    match policy_events.recv().await {
                        Ok(event) if matches!(event.kind, openless_core::BackendEventKind::PreferencesChanged(_)) => {},
                        Err(openless_core::EventRecvError::Lagged(_)) => {},
                        Err(openless_core::EventRecvError::Closed) => break,
                        _ => continue,
                    }
                    let next = backend_policy.get_preferences().qa_save_history;
                    if keep && !next { ask_policy.revoke(); }
                    keep = next;
                }
            });
            host.ask = Some(ask);
            host.backend = Some(runtime_parts.backend);
            host.settings_runtime = Some(runtime_parts.settings_runtime);
            host.host_actions = Some(runtime_parts.host_actions);
        }
        Err(error) => eprintln!("[linux-web] 后端装配失败：{error}"),
    }
    host.runtime = Some(runtime);
    host
}


/// 读偏好 → 改一个字段 → 用 core 的 update_settings 写回（revision 冲突检测）。
fn persist_preferences(
    host: &Host,
    backend: &openless_core::OpenLessBackend,
    mutate: impl FnOnce(&mut openless_core::UserPreferences),
) -> Result<(), String> {
    let runtime_settings = host
        .settings_runtime
        .as_deref()
        .ok_or_else(|| "设置运行时未就绪".to_string())?;
    let (mut draft, revision) = backend.settings_snapshot();
    mutate(&mut draft);
    backend
        .update_settings(
            draft,
            openless_core::SettingsUpdateOptions {
                expected_preferences_revision: Some(revision),
                ..openless_core::SettingsUpdateOptions::STRICT
            },
            runtime_settings,
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Core permission state → the camelCase strings the settings page expects.
fn permission_status(state: openless_core::PermissionState) -> &'static str {
    match state {
        openless_core::PermissionState::Granted => "granted",
        openless_core::PermissionState::Denied => "denied",
        openless_core::PermissionState::Restricted => "restricted",
        openless_core::PermissionState::NoDevice => "noDevice",
        openless_core::PermissionState::Unsupported => "notApplicable",
        openless_core::PermissionState::Unknown => "notDetermined",
    }
}

/// Parse a UUID command argument into a Core session id.
fn parse_session_arg(args: &Value, key: &str) -> Result<openless_core::SessionId, String> {
    let raw = required_str(args, key)?;
    let uuid = uuid::Uuid::parse_str(raw).map_err(|error| error.to_string())?;
    Ok(openless_core::SessionId::from_uuid(uuid))
}

fn shortcut_arg(args: &Value, optional: bool) -> Result<Option<openless_core::shared_types::ShortcutBinding>, String> {
    let raw = args.get("binding").cloned().unwrap_or(Value::Null);
    if raw.is_null() {
        return if optional {
            Ok(None)
        } else {
            Err("缺少参数 binding".to_string())
        };
    }
    let binding: openless_core::shared_types::ShortcutBinding =
        serde_json::from_value(raw).map_err(|error| error.to_string())?;
    openless_core::validate_shortcut_binding(&binding)
        .map_err(|error| format!("{error:?}"))?;
    Ok(Some(binding))
}

// Linux records directly under recordings; migrated notes may use the second root.
// Never traverse the user's data tree (including export/model directories).
fn recording_files(dir: &Path, id: &str) -> Result<Vec<PathBuf>, String> {
    let canonical = openless_linux_host::recording_path(dir, id).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for folder in [
        dir.join("recordings"),
        dir.join("quick-notes").join("recordings"),
    ] {
        // Do not follow a symlink at either component of the archive directory.
        if folder
            .ancestors()
            .take_while(|path| *path != dir)
            .any(|path| path.is_symlink())
        {
            continue;
        }
        files.push(folder.join(canonical.file_name().expect("validated recording basename")));
    }
    Ok(files)
}

fn find_recording(dir: &Path, id: &str) -> Option<PathBuf> {
    recording_files(dir, id)
        .ok()?
        .into_iter()
        .find(|path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()))
}

fn remove_recording_files(dir: &Path, id: &str) -> Result<(), String> {
    for wav in recording_files(dir, id)? {
        for path in [wav.with_extension("raw.wav"), wav] {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    Ok(())
}

fn finish_retranscription(
    backend: &openless_core::OpenLessBackend,
    entry: &openless_core::DictationSession,
    result: openless_core::RetranscriptionResult,
    elapsed_ms: u64,
) -> Result<Value, String> {
    if result.text.trim().is_empty() {
        return Err("重新转录仍未识别到语音".into());
    }
    let updated = if entry.can_apply_retranscription() {
        Some(
            backend
                .apply_history_retranscription(
                    &entry.id,
                    result.text.clone(),
                    &result.asr,
                    elapsed_ms,
                )
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    Ok(json!({ "text": result.text, "updatedEntry": updated }))
}

/// 不引入 base64 crate：录音回放只需要标准字母表 + padding。
fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// 解析 `set_combo_hotkey` / `validate_combo_hotkey` 的 binding 参数。
fn combo_binding(
    args: &Value,
) -> Result<openless_core::shared_types::ComboBinding, String> {
    serde_json::from_value(args.get("binding").cloned().unwrap_or(Value::Null))
        .map_err(|error| error.to_string())
}

/// 组合键校验：规则来自 `openless_core::validate_shortcut_binding`（与设置页、
/// Tauri 侧同一套），这里额外拒绝「只有修饰键」的组合——那是修饰键触发的领域，
/// 不该作为组合键保存。
fn validate_combo(
    binding: &openless_core::shared_types::ComboBinding,
) -> Result<(), String> {
    const MODIFIERS: [&str; 8] = [
        "shift", "ctrl", "control", "alt", "option", "super", "meta", "win",
    ];
    let primary = binding.primary.trim();
    if primary.is_empty() {
        return Err("组合键缺少主键".to_string());
    }
    if MODIFIERS.iter().any(|name| primary.eq_ignore_ascii_case(name)) {
        return Err(format!("「{primary}」是修饰键，需要再配一个主键"));
    }
    let shortcut = openless_core::shared_types::ShortcutBinding {
        primary: binding.primary.clone(),
        modifiers: binding.modifiers.clone(),
    };
    // 与 Tauri 的 `validate_combo_hotkey` 同序：先拒绝裸 Shift（那是修饰键触发的
    // 领域），再走 core 的通用校验。
    openless_core::reject_bare_shift_dictation_shortcut(&shortcut)
        .map_err(|error| error.to_string())?;
    openless_core::validate_shortcut_binding(&shortcut).map_err(|error| error.to_string())
}

fn arg_bool(args: &Value, key: &str) -> Result<bool, String> {
    args.get(key)
        .and_then(|value| value.as_bool())
        .ok_or_else(|| format!("缺少参数 {key}"))
}

/// `PolishMode` 的 serde 名字（raw / light / structured / formal）。
fn polish_mode(args: &Value) -> Result<openless_core::PolishMode, String> {
    let raw = args
        .get("mode")
        .cloned()
        .ok_or_else(|| "缺少参数 mode".to_string())?;
    serde_json::from_value(raw).map_err(|error| format!("未知的润色模式：{error}"))
}

/// 从 CDN 拉取更新清单（与 Tauri updater 同一份数据源）。
///
/// 返回给前端的形状贴近 Tauri 的 `Update`：`version` / `notes` / `pubDate` / `url`，
/// 外加 `currentVersion` 与 `newer`（前端据此决定是否提示）。
async fn fetch_update_manifest(
    channel: openless_linux_host::update_check::UpdateChannel,
) -> Result<Option<Value>, String> {
    let (path, suffix) = match channel {
        openless_linux_host::update_check::UpdateChannel::Stable => ("stable", ""),
        openless_linux_host::update_check::UpdateChannel::Beta => ("beta", "-beta"),
    };
    let url = format!(
        "https://dl.aeoform.com/updates/{path}/latest-linux-x86_64{suffix}.json"
    );
    let response = openless_core::net::send_with_retry(|| {
        openless_core::net::http()
            .get(&url)
            .timeout(std::time::Duration::from_secs(15))
    })
    .await
    .map_err(|error| error.to_string())?;
    if response.status().as_u16() == 404 {
        // deb/rpm builds may not have an updater manifest. Report the public
        // release version without promising an installable package.
        return openless_linux_host::update_check::check(channel).await.map(|result| {
            result.map(|release| json!({
                "version": release.latest.version,
                "url": release.latest.url,
                "currentVersion": release.current,
                "newer": release.newer,
            }))
        });
    }
    if !response.status().is_success() {
        return Err(format!("更新清单: HTTP {}", response.status()));
    }
    let body: Value = response.json().await.map_err(|error| error.to_string())?;
    let Some(version) = body.get("version").and_then(|value| value.as_str()) else {
        return Ok(None);
    };
    let current = openless_linux_host::update_check::app_version();
    Ok(Some(json!({
        "version": version,
        "notes": body.get("notes").cloned().unwrap_or(Value::Null),
        "pubDate": body.get("pub_date").cloned().unwrap_or(Value::Null),
        "url": format!("https://github.com/Open-Less/openless/releases/tag/v{version}"),
        "currentVersion": current,
        "newer": openless_linux_host::update_check::is_newer(current, version),
    })))
}

/// QA 面板形态切换：宿主只记录，窗口层（layer-shell）按它调整尺寸。
fn set_qa_expanded(host: &Host, expanded: bool) {
    *host.qa_expanded.lock().unwrap() = expanded;
}

impl Host {
    /// 云同步状态：250ms 内的重复请求直接返回缓存。
    fn cloud_sync_status_cached(&self, backend: &openless_core::OpenLessBackend) -> Value {
        const TTL: std::time::Duration = std::time::Duration::from_millis(250);
        let mut slot = self
            .cloud_sync_status_cache
            .lock()
            .expect("cloud sync status cache lock poisoned");
        if let Some((at, value)) = slot.as_ref() {
            if at.elapsed() < TTL {
                return value.clone();
            }
        }
        let value = match backend.cloud_sync_e2ee_status() {
            Ok(status) => json_value(status),
            Err(error) => json!({ "error": error.to_string() }),
        };
        *slot = Some((std::time::Instant::now(), value.clone()));
        value
    }
}

/// 把键盘焦点交回主窗口。
fn focus_main_window(_host: &Host) {
    // 窗口归 Qt 宿主所有；前端要「回到主窗口」时由宿主自行处理。
}

fn json_value<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(|value| value.as_str())
        .ok_or_else(|| format!("缺少参数 {key}"))
}

fn channel_kind(kind: Option<&str>) -> Option<openless_core::ChannelKind> {
    match kind {
        Some("asr") => Some(openless_core::ChannelKind::Asr),
        Some("llm") => Some(openless_core::ChannelKind::Llm),
        _ => None,
    }
}

mod siwc_api;

fn control_error(error: openless_core::BackendError) -> Value {
    json!({"ok":false,"error":error.message,"errorCode":error.code,"retryable":error.retryable})
}

/// Commands with native write effects retain Core's error classification across
/// both transports. In particular, an unknown outcome is never a retry hint.
fn dispatch_control(host: &Host, command: &str, args: &Value) -> Result<Value, openless_core::BackendError> {
    use openless_core::{BackendError, BackendErrorCode};
    let invalid = |message: &str| BackendError::new(BackendErrorCode::InvalidState, message);
    if host.shutdown.is_requested() { return Err(invalid("Backend is shutting down")); }
    if let Some(result) = ask::dispatch(host, command, args) { return result; }
    let backend = || host.backend.as_deref().ok_or_else(|| invalid("Backend unavailable"));
    let runtime = || host.runtime.as_ref().ok_or_else(|| invalid("Runtime unavailable"));
    match command {
        "copy_text_to_clipboard" => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
            if !text.is_empty() {
                let destination = openless_linux_host::copy_to_system_clipboard(text)?;
                log::info!("Copied {} characters to {}", text.chars().count(), destination.as_str());
            }
            Ok(json!({"copied":!text.is_empty()}))
        }
        "stop_dictation" | "cancel_dictation" if host.ask.as_ref().is_some_and(|ask| ask.desktop.capsule_action(args.get("sessionId").and_then(Value::as_str), command == "cancel_dictation")) => {
            Ok(Value::Null)
        }
        "stop_dictation" | "cancel_dictation" => {
            let session: Option<openless_core::SessionId> = args.get("sessionId").map(|id| serde_json::from_value(id.clone()))
                .transpose().map_err(|_| BackendError::new(BackendErrorCode::InvalidArgument,"Invalid recording session ID"))?;
            if command == "cancel_dictation" {
                runtime()?.block_on(backend()?.cancel_dictation(session))?;
                Ok(json!({"cancelled":true}))
            } else {
                if let Some(session) = session { runtime()?.block_on(backend()?.stop_dictation_session(session))?; }
                else { runtime()?.block_on(backend()?.stop_dictation())?; }
                Ok(json!({"stopped":true}))
            }
        }
        "finalize_voice_edit_dictation" | "start_voice_edit_instruction" | "stop_voice_edit_instruction"
        | "finalize_voice_edit_instruction" | "commit_voice_edit" | "commit_voice_edit_session" | "cancel_voice_edit_session" | "revert_voice_edit" => {
            let runtime = runtime()?;
            let Some(id) = args.get("sessionId").and_then(Value::as_str) else {
                if command == "cancel_voice_edit_session" && runtime.block_on(host.voice_edit.snapshot()).is_none() {
                    runtime.block_on(host.voice_edit.revoke(backend()?));
                    return Ok(Value::Null);
                }
                return Err(BackendError::new(BackendErrorCode::InvalidArgument, "Missing voice edit session ID"));
            };
            if command == "start_voice_edit_instruction" { hotkeys::stop_monitor(&host.mic_monitor); }
            if openless_linux_host::session_lifecycle::capture_blocked() && command != "cancel_voice_edit_session" {
                return Err(invalid("Login session is suspended"));
            }
            let result = runtime.block_on(host.voice_edit.action(host.backend.as_ref().ok_or_else(||invalid("Backend unavailable"))?, command, id));
            let snapshot = runtime.block_on(host.voice_edit.snapshot());
            let _ = host.host_events.send(("voice-edit:state".into(), json_value(snapshot).to_string()));
            result.map(json_value)
        }
        "confirm_selection_polish_preview" | "revert_selection_voice_preview" => {
            let runtime = runtime()?;
            let selection = &backend()?.services().selection;
            let session_id = runtime.block_on(selection.snapshot())?.session_id
                .ok_or_else(|| invalid("selection preview is not active"))?;
            if command == "confirm_selection_polish_preview" {
                host.selection_preview_pending.store(false, std::sync::atomic::Ordering::SeqCst);
                let text = required_str(args, "text").map_err(|message| BackendError::new(BackendErrorCode::InvalidArgument, message))?;
                runtime.block_on(selection.confirm(session_id, Some(text.to_owned())))?;
                Ok(json!({"confirmed":true}))
            } else {
                runtime.block_on(selection.revert(session_id))?;
                Ok(json!({"reverted":true}))
            }
        }
        _ => dispatch(host, command, args).map_err(|message| BackendError::new(BackendErrorCode::Platform, message)),
    }
}

fn dispatch(host: &Host, command: &str, _args: &Value) -> Result<Value, String> {
    if host.shutdown.is_requested() { return Err("Backend is shutting down; no new operation was accepted".into()); }
    if let Some(result) = ask::dispatch(host, command, _args) { return result.map_err(|error| error.to_string()); }
    if let Some(result) = siwc_api::dispatch(host, command, _args) { return result; }
    if let Some(result) = local_asr::dispatch(host, command, _args) { return result; }
    let dir = data_dir();
    let backend = host.backend.as_deref();
    if let Some(result) = system::dispatch(host, command, _args) { return result; }
    match command {
        "desktop_ready" => Ok(json!({
            "requested": !host.headless && openless_linux_host::linux_access::request_desktop_unlock()
        })),
        "get_startup_snapshot" => Ok(json!({
            "contractVersion": "2.0.0",
            "backend": { "running": backend.is_some() }
        })),
        "get_active_app" => Ok(if host.headless { Value::Null } else {
            json_value(openless_linux_host::active_app_metadata(&host.text_access))
        }),
        "get_platform_capabilities" => {
            let backend = backend.ok_or("Backend is not ready")?;
            let runtime = host.runtime.as_ref().ok_or("Backend runtime is not ready")?;
            let capabilities = runtime.block_on(backend.services().platform.capabilities())
                .map_err(|error| error.to_string())?;
            serde_json::to_value(capabilities).map_err(|error| error.to_string())
        }
        "get_settings" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(serde_json::to_value(backend.get_preferences()).unwrap_or(Value::Null))
        }
        "get_settings_snapshot" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let (preferences, revision) = backend.settings_snapshot();
            Ok(json!({
                "preferences": serde_json::to_value(preferences).unwrap_or(Value::Null),
                "revision": revision,
            }))
        }
        "get_credentials" => {
            let (backend, runtime) = match (backend, host.runtime.as_ref()) {
                (Some(backend), Some(runtime)) => (backend, runtime),
                _ => return Err("后端未就绪".to_string()),
            };
            let status = runtime
                .block_on(backend.get_credentials_status())
                .map_err(|error| error.to_string())?;
            Ok(serde_json::to_value(status).unwrap_or(Value::Null))
        }
        // 设置写回：走 core 的 update_settings（带 revision 冲突检测），
        // 运行时效果（开机自启 / 热键 / 渠道切换）由 LinuxSettingsRuntime 负责。
        "set_settings" | "save_settings" | "update_setting_fields" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host
                .settings_runtime
                .as_deref()
                .ok_or_else(|| "设置运行时未就绪".to_string())?;
            let edits: std::collections::BTreeMap<String, Value> = _args
                .get("edits")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default();
            let (previous, revision) = backend.settings_snapshot();
            let draft = openless_core::preference_patch::patch_preferences_with_profile(
                &previous,
                &edits,
                backend.platform_profile(),
            )
                .map_err(|error| error.to_string())?;
            backend
                .update_settings(
                    draft,
                    openless_core::SettingsUpdateOptions {
                        expected_preferences_revision: Some(revision),
                        ..openless_core::SettingsUpdateOptions::STRICT
                    },
                    runtime,
                )
                .map_err(|error| error.to_string())?;
            let updated = backend.get_preferences();
            // "启动时最小化" only affects the login entry on Linux: manual
            // launches must always show the window, otherwise clicking the app
            // icon looks like a failed start. Re-sync on every save so enabling
            // autostart while the toggle is off writes a visible-window entry.
            if let Ok(manager) = openless_linux_host::AutostartManager::detect_gui() {
                if manager.is_enabled().unwrap_or(false) {
                    if let Err(error) = manager.sync_minimized(updated.start_minimized) {
                        log::warn!("[linux-web] update autostart minimized flag failed: {error}");
                    }
                }
            }
            Ok(json!({
                "preferences": serde_json::to_value(updated).unwrap_or(Value::Null),
                "revision": backend.snapshot().preferences_revision,
            }))
        }
        "get_linux_typography" => {
            let dir = backend.ok_or("Backend unavailable")?.data_dir();
            Ok(json!(typography::get(dir)?))
        }
        "set_linux_typography" => {
            let dir = backend.ok_or("Backend unavailable")?.data_dir();
            let saved = typography::set(dir, &_args["typography"])?;
            let _ = host.host_events.send(("linux:typography-changed".into(), json!(saved).to_string()));
            Ok(json!(saved))
        }
        "list_history" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let entries = backend.list_history().map_err(|error| error.to_string())?;
            serde_json::to_value(entries).map_err(|error| error.to_string())
        }
        "get_activity_stats" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let days = backend
                .list_activity()
                .map_err(|error| error.to_string())?;
            serde_json::to_value(days).map_err(|error| error.to_string())
        }
        // Overview heatmap's per-app breakdown. Without this the Linux page
        // silently fell back to "unsupported" while the same data existed.
        "get_activity_apps" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let year = _args.get("year").and_then(Value::as_u64).unwrap_or(0) as u32;
            let apps = backend
                .list_activity_apps(year)
                .map_err(|error| error.to_string())?;
            serde_json::to_value(apps).map_err(|error| error.to_string())
        }
        // ── QA 面板：停止本轮录音 / 取消本轮 ─────────────────────────────
        "qa_stop_recording" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().qa.snapshot())
                .map_err(|error| error.to_string())?;
            // Only this generation: toggling again could start or stop a newer turn.
            if snapshot.phase == openless_core::QaPhase::Recording {
                if let Some(session_id) = snapshot.session_id {
                    runtime
                        .block_on(backend.services().qa.stop_recording(session_id))
                        .map_err(|error| error.to_string())?;
                }
            }
            Ok(Value::Null)
        }
        "qa_cancel_turn" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().qa.cancel(None))
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        // ── 选区语音（QA 编辑预览 / 意图选择）──────────────────────────
        "get_selection_voice_intent_prompt" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().selection_voice.snapshot())
                .map_err(|error| error.to_string())?;
            Ok(snapshot.intent_prompt.map_or(Value::Null, |prompt| {
                json!({ "instruction": prompt.instruction, "sourceText": prompt.source_text })
            }))
        }
        "confirm_selection_voice_intent_prompt" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let intent = required_str(_args, "intent")?.to_string();
            let service = &backend.services().selection_voice;
            let snapshot = runtime
                .block_on(service.snapshot())
                .map_err(|error| error.to_string())?;
            let session_id = snapshot
                .intent_prompt
                .map(|prompt| prompt.session_id)
                .ok_or_else(|| "selectionVoiceIntentPromptUnavailable".to_string())?;
            let disposition = runtime
                .block_on(service.confirm_intent(session_id, intent))
                .map_err(|error| error.message)?;
            let route = runtime
                .block_on(service.route_disposition(disposition))
                .map_err(|error| error.message)?;
            if let openless_core::SelectionVoiceRoute::ReadyToApply { preview } = route {
                // Auto-apply mode: replace the selection directly, then settle
                // the preview ticket so revert/undo keeps working.
                let ticket = service
                    .begin_preview_apply(Some(session_id), preview.text.clone())
                    .map_err(|error| error.message)?;
                let target = ticket.session_id.to_string();
                match openless_linux_host::apply_selection_voice_target(
                    &target,
                    &ticket.source_text,
                    &ticket.replacement_text,
                ) {
                    Ok(()) => {
                        runtime
                            .block_on(service.finish_preview_apply(
                                ticket.ticket_id,
                                openless_core::SelectionVoiceApplyOutcome::Inserted,
                            ))
                            .map_err(|error| error.message)?;
                    }
                    Err(error) => {
                        let _ = runtime.block_on(service.finish_preview_apply(
                            ticket.ticket_id,
                            openless_core::SelectionVoiceApplyOutcome::Failed,
                        ));
                        return Err(error.message);
                    }
                }
            }
            Ok(Value::Null)
        }
        "cancel_selection_voice_intent_prompt" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let service = &backend.services().selection_voice;
            let session_id = runtime
                .block_on(service.snapshot())
                .map_err(|error| error.to_string())?
                .session_id;
            if let Some(session_id) = session_id {
                runtime
                    .block_on(service.cancel(Some(session_id)))
                    .map_err(|error| error.message)?;
            }
            Ok(Value::Null)
        }
        "get_selection_voice_preview" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let qa_turn = parse_session_arg(_args, "qaSessionId")?;
            let qa = runtime
                .block_on(backend.services().qa.snapshot())
                .map_err(|error| error.to_string())?;
            if qa.session_id != Some(qa_turn) {
                return Err("selectionVoicePreviewUnavailable".into());
            }
            let owner = qa
                .conversation_id
                .ok_or_else(|| "selectionVoicePreviewUnavailable".to_string())?;
            let preview = runtime
                .block_on(backend.services().selection_voice.preview(Some(owner)))
                .map_err(|error| error.message)?;
            Ok(preview.map_or(Value::Null, |preview| {
                json!({
                    "text": preview.text,
                    "sourceText": preview.source_text,
                    "summary": preview.summary,
                })
            }))
        }
        "confirm_selection_voice_preview" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let text = required_str(_args, "text")?.to_string();
            let qa_turn = parse_session_arg(_args, "qaSessionId")?;
            let qa = backend.services().qa.as_ref();
            let ticket = runtime
                .block_on(qa.begin_edit_preview_apply(qa_turn, text))
                .map_err(|error| error.message)?;
            let outcome = match openless_linux_host::apply_selection_voice_target(
                &ticket.session_id.to_string(),
                &ticket.source_text,
                &ticket.replacement_text,
            ) {
                Ok(()) => openless_core::SelectionVoiceApplyOutcome::Inserted,
                Err(error) => {
                    let _ = runtime.block_on(backend.services().selection_voice.finish_preview_apply(
                        ticket.ticket_id,
                        openless_core::SelectionVoiceApplyOutcome::Failed,
                    ));
                    return Err(error.message);
                }
            };
            runtime
                .block_on(backend.services().selection_voice.finish_preview_apply(ticket.ticket_id, outcome))
                .map_err(|error| error.message)?;
            if let Err(error) = runtime.block_on(qa.dismiss_session(qa_turn)) {
                if error.code != openless_core::BackendErrorCode::Cancelled {
                    return Err(error.message);
                }
            }
            serde_json::to_value(outcome).map_err(|error| error.to_string())
        }
        "list_provider_descriptors" => {
            let kind = match _args.get("kind").and_then(|value| value.as_str()) {
                Some("asr") => openless_core::ProviderKind::Asr,
                Some("llm") => openless_core::ProviderKind::Llm,
                Some("omni") => openless_core::ProviderKind::Omni,
                _ => return Err("kind 必须是 asr / llm".to_string()),
            };
            serde_json::to_value(openless_core::provider_rules::provider_descriptors(kind))
                .map_err(|error| error.to_string())
        }
        // ── 渠道 ───────────────────────────────────────────────────────
        "list_channels" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let channels = runtime
                .block_on(backend.list_channels(kind))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(channels).map_err(|error| error.to_string())
        }
        "create_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let name = _args
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or("新渠道")
                .to_string();
            let provider_type = _args
                .get("providerType")
                .or_else(|| _args.get("provider_type"))
                .and_then(|value| value.as_str())
                .unwrap_or("custom")
                .to_string();
            let channel = runtime
                .block_on(backend.create_channel(kind, provider_type, name))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(channel).map_err(|error| error.to_string())
        }
        "delete_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let id = _args
                .get("id")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 id".to_string())?
                .to_string();
            runtime
                .block_on(backend.delete_channel(kind, id))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "deleted": true }))
        }
        "set_channel_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone();
            let runtime = runtime.ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let id = _args
                .get("id")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 id".to_string())?
                .to_string();
            let enabled = _args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            runtime
                .block_on(backend.set_channel_enabled(kind, id, enabled))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        // ── 凭据读写（映射表在 core: credential_accounts::credential_key）──
        "read_credential" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let account = _args
                .get("account")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 account".to_string())?;
            let provider = _args
                .get("provider")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let key = openless_core::credential_accounts::credential_key(account, provider)
                .map_err(|error| error.to_string())?;
            let value = runtime
                .block_on(backend.read_credential(key))
                .map_err(|error| error.to_string())?;
            Ok(json!(value.map(|secret| secret.into_exposed())))
        }
        "set_credential" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let account = _args
                .get("account")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "缺少 account".to_string())?;
            let provider = _args
                .get("provider")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let value = _args
                .get("value")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();
            let key = openless_core::credential_accounts::credential_key(account, provider)
                .map_err(|error| error.to_string())?;
            runtime
                .block_on(backend.set_credential(
                    key,
                    openless_core::SecretValue::new(value),
                ))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "saved": true }))
        }
        "validate_provider_credentials" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = _args
                .get("kind")
                .and_then(|value| value.as_str())
                .and_then(|kind| match kind {
                    "asr" => Some(openless_core::ProviderKind::Asr),
                    "llm" => Some(openless_core::ProviderKind::Llm),
                    "omni" => Some(openless_core::ProviderKind::Omni),
                    _ => None,
                })
                .ok_or_else(|| "kind 必须是 asr / llm / omni".to_string())?;
            let channel_id = _args
                .get("channelId")
                .or_else(|| _args.get("channel_id"))
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let thinking_enabled = backend.get_preferences().llm_thinking_enabled;
            let result = runtime
                .block_on(backend.services().provider.validate(openless_core::ProviderRequest {
                    kind,
                    channel_id,
                    thinking_enabled,
                }))
                .map_err(|error| {
                    error
                        .details
                        .as_ref()
                        .and_then(|details| details.get("siwc"))
                        .map(|details| format!("siwc:{details}"))
                        .unwrap_or(error.message)
                })?;
            serde_json::to_value(result).map_err(|error| error.to_string())
        }
        // ── 词库 / 纠错规则（core 全是同步接口）────────────────────────
        "list_vocab_groups" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(backend.vocabulary_groups().map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())
        }
        "set_active_vocab_group" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id: Option<String> = serde_json::from_value(_args.get("id").cloned().unwrap_or(Value::Null))
                .map_err(|error| error.to_string())?;
            backend.set_active_vocabulary_group(id.as_deref()).map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "write_vocab_group" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let expected = serde_json::from_value(_args.get("expected").cloned().unwrap_or(Value::Null))
                .map_err(|error| error.to_string())?;
            let draft = serde_json::from_value(_args.get("draft").cloned().unwrap_or(Value::Null))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(backend.write_vocabulary_group(expected, draft).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())
        }
        "append_vocab_phrases" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let group_id: Option<String> = serde_json::from_value(_args.get("groupId").cloned().unwrap_or(Value::Null))
                .map_err(|error| error.to_string())?;
            let phrases = serde_json::from_value(_args.get("phrases").cloned().unwrap_or(Value::Null))
                .map_err(|error| error.to_string())?;
            serde_json::to_value(backend.append_vocabulary_phrases(group_id.as_deref(), phrases).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())
        }
        "list_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(backend.list_vocabulary().map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())
        }
        "add_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let phrase = required_str(_args, "phrase")?;
            let note = _args.get("note").and_then(|value| value.as_str()).map(str::to_string);
            serde_json::to_value(
                backend.add_vocabulary(phrase.to_string(), note).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "remove_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .remove_vocabulary(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "removed": true }))
        }
        "update_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .update_vocabulary_phrase(
                    required_str(_args, "id")?,
                    required_str(_args, "phrase")?.to_string(),
                )
                .map_err(|error| error.to_string())?;
            Ok(json!({ "updated": true }))
        }
        "list_vocab_presets" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend.list_vocabulary_presets().map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "save_vocab_presets" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let store: openless_core::VocabPresetStore =
                serde_json::from_value(_args.get("store").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            backend
                .save_vocabulary_presets(&store)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "saved": true }))
        }
        "list_correction_rules" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend.list_correction_rules().map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "add_correction_rule" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let rule = backend
                .add_correction_rule(
                    required_str(_args, "pattern")?.to_string(),
                    required_str(_args, "replacement")?.to_string(),
                )
                .map_err(|error| error.to_string())?;
            serde_json::to_value(rule).map_err(|error| error.to_string())
        }
        "remove_correction_rule" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .remove_correction_rule(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "removed": true }))
        }
        "set_correction_rule_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let enabled = _args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            backend
                .set_correction_rule_enabled(required_str(_args, "id")?, enabled)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "accept_pending_correction" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .accept_pending_correction(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "accepted": true }))
        }
        "reject_pending_correction" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend.reject_pending_correction(required_str(_args, "id")?);
            Ok(json!({ "rejected": true }))
        }
        "dismiss_vocab_suggestions" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend.dismiss_pending_corrections();
            Ok(json!({ "dismissed": true }))
        }
        // ── 风格包 ─────────────────────────────────────────────────────
        "list_style_packs" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let active = backend.get_preferences().active_style_pack_id;
            serde_json::to_value(
                backend
                    .list_style_packs(&active)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "save_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let pack: openless_core::StylePack =
                serde_json::from_value(_args.get("stylePack").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            serde_json::to_value(
                backend
                    .update_style_pack(pack)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "delete_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .remove_style_pack(required_str(_args, "id")?)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "removed": true }))
        }
        "set_style_pack_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let enabled = _args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            serde_json::to_value(
                backend
                    .set_style_pack_enabled(required_str(_args, "id")?, enabled)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "reset_builtin_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            serde_json::to_value(
                backend
                    .reset_builtin_style_pack(required_str(_args, "id")?)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "preview_style_pack_runtime" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let pack: openless_core::StylePack =
                serde_json::from_value(_args.get("stylePack").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            serde_json::to_value(backend.preview_style_pack_runtime(&pack))
                .map_err(|error| error.to_string())
        }
        "get_default_style_system_prompts" => {
            serde_json::to_value(openless_core::StyleSystemPrompts::default())
                .map_err(|error| error.to_string())
        }
        "import_style_pack_from_zip" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let path = std::path::PathBuf::from(required_str(_args, "zipPath")?);
            serde_json::to_value(
                backend
                    .import_style_pack_path(&path)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())
        }
        "export_style_pack_to_zip" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let path = std::path::PathBuf::from(required_str(_args, "targetPath")?);
            backend
                .export_style_pack_path(required_str(_args, "id")?, &path)
                .map_err(|error| error.to_string())?;
            Ok(json!(path.to_string_lossy()))
        }
        "set_style_pack_hotkeys" => {
            // 与 Tauri 一致：写回偏好里的 style_pack_hotkeys（冲突检测由 core 负责）。
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime_settings = host
                .settings_runtime
                .as_deref()
                .ok_or_else(|| "设置运行时未就绪".to_string())?;
            let hotkeys: Vec<openless_core::shared_types::StylePackHotkey> =
                serde_json::from_value(_args.get("hotkeys").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            let (mut draft, revision) = backend.settings_snapshot();
            draft.style_pack_hotkeys = hotkeys;
            backend
                .update_settings(
                    draft,
                    openless_core::SettingsUpdateOptions {
                        expected_preferences_revision: Some(revision),
                        ..openless_core::SettingsUpdateOptions::STRICT
                    },
                    runtime_settings,
                )
                .map_err(|error| error.to_string())?;
            Ok(json!({ "saved": true }))
        }
        // ── 听写 / 录音 ────────────────────────────────────────────────
        "start_dictation" => {
            hotkeys::stop_monitor(&host.mic_monitor);
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.start_dictation())
                .map_err(|error| error.to_string())?;
            Ok(json!({ "started": true }))
        }
        "cancel_dictation" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let session = backend.snapshot().dictation.session_id;
            runtime
                .block_on(backend.cancel_dictation(session))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "cancelled": true }))
        }
        "list_microphone_devices" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let devices = runtime
                .block_on(backend.services().platform.microphone_devices())
                .map_err(|error| error.to_string())?;
            serde_json::to_value(devices).map_err(|error| error.to_string())
        }
        "record_channel_test" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|v| v.as_str()))
                .ok_or_else(|| "kind 必须是 asr / llm".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let ok = _args.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            let latency_ms = _args
                .get("latencyMs")
                .or_else(|| _args.get("latency_ms"))
                .and_then(|v| v.as_u64())
                .map(|value| value as u32);
            let error = _args
                .get("error")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            host.runtime
                .clone()
                .ok_or_else(|| "运行时未就绪".to_string())?
                .block_on(backend.record_channel_test(kind, id, ok, latency_ms, error))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "recorded": true }))
        }
        // ── 热键 ──────────────────────────────────────────────────────
        "set_dictation_hotkey" | "set_qa_hotkey" | "set_quick_note_hotkey"
        | "set_selection_polish_hotkey" | "set_translation_hotkey"
        | "set_switch_style_hotkey" | "set_skip_auto_style_hotkey" | "set_open_app_hotkey" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            // Only dictation is mandatory. Null clears every other shortcut,
            // including translation, exactly as the desktop command contract does.
            let optional = command != "set_dictation_hotkey";
            let binding = shortcut_arg(_args, optional)?;
            persist_preferences(host, backend, |prefs| match command {
                "set_dictation_hotkey" => {
                    if let Some(binding) = binding.clone() {
                        prefs.dictation_hotkey = binding;
                    }
                }
                "set_qa_hotkey" => prefs.qa_hotkey = binding.clone(),
                "set_quick_note_hotkey" => prefs.quick_note_hotkey = binding.clone(),
                "set_selection_polish_hotkey" => prefs.selection_polish_hotkey = binding.clone(),
                "set_translation_hotkey" => {
                    prefs.translation_hotkey = binding.clone().unwrap_or_else(openless_core::shared_types::ShortcutBinding::unassigned);
                }
                "set_skip_auto_style_hotkey" => prefs.skip_auto_style_hotkey = binding.clone().unwrap_or_else(openless_core::shared_types::ShortcutBinding::unassigned),
                "set_switch_style_hotkey" => prefs.switch_style_hotkey = binding.clone(),
                "set_open_app_hotkey" => prefs.open_app_hotkey = binding.clone(),
                _ => {}
            })?;
            Ok(json!({ "saved": true }))
        }
        "cloud_sync_e2ee_refresh_backup_metadata" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_refresh_backup_metadata())
                    .map_err(|error| error.to_string())?,
            ))
        }
        // ── 原生文件选择（kdialog，KDE 桌面自带）─────────────────────
        "pick_style_pack_zip" => Ok(json!(system::pick(system::Picker::OpenZip)?)),
        "pick_style_pack_zip_target" => {
            let file_name = _args
                .get("fileName")
                .and_then(Value::as_str)
                .unwrap_or("style-pack.zip");
            Ok(json!(system::pick(system::Picker::Save {
                file_name, filter: "Style Pack ZIP (*.zip)",
            })?))
        }
        // ── 云同步（sync / async 混用：同步直接调，async 用 block_on）─────
        "cloud_sync_e2ee_status" => {
            // 只读缓存 + 250ms 去重：界面会高频轮询这个命令（实测 12 分钟
            // 1.8 万次），既不做网络调用，也不重复序列化。
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(host.cloud_sync_status_cached(backend))
        }
        "cloud_sync_e2ee_cancel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(
                backend
                    .cloud_sync_e2ee_cancel(required_str(_args, "taskId")?.to_string())
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_claim_setup_prompt"
        | "cloud_sync_e2ee_lock"
        | "cloud_sync_e2ee_sync_now"
        | "cloud_sync_e2ee_sign_out"
        | "cloud_sync_e2ee_sign_in_with_token"
        | "cloud_sync_e2ee_begin_sign_in"
        | "cloud_sync_e2ee_get_ui_preferences"
        | "cloud_sync_e2ee_get_ui_preferences_snapshot"
        | "cloud_sync_status"
        | "cloud_sync_restore" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            match command {
                "cloud_sync_e2ee_claim_setup_prompt" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_claim_setup_prompt())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_lock" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_lock())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_sync_now" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_sync_now())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_sign_out" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_sign_out())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_sign_in_with_token" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_sign_in_with_token())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_begin_sign_in" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_begin_sign_in())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_get_ui_preferences" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_get_ui_preferences())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_e2ee_get_ui_preferences_snapshot" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_get_ui_preferences_snapshot())
                        .map_err(|error| error.to_string())?,
                )),
                "cloud_sync_status" => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_status())
                        .map_err(|error| error.to_string())?,
                )),
                _ => Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_restore())
                        .map_err(|error| error.to_string())?,
                )),
            }
        }
        "cloud_sync_e2ee_prepare_enable" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let consent = required_str(_args, "consentVersion")?.to_string();
            let expected_scope = serde_json::from_value(
                _args.get("expectedScope").cloned().unwrap_or(Value::Null),
            )
            .map_err(|error| error.to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_prepare_enable(consent, expected_scope))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_create" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let password = required_str(_args, "password")?.to_string();
            let confirmation = required_str(_args, "passwordConfirmation")?.to_string();
            let remember = _args.get("rememberKey").and_then(|v| v.as_bool()).unwrap_or(false);
            let consent = required_str(_args, "consentVersion")?.to_string();
            let observed_revision = required_str(_args, "observedRevision")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_create(
                        password,
                        confirmation,
                        remember,
                        consent,
                        observed_revision,
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_unlock" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let password = required_str(_args, "password")?.to_string();
            let remember = _args.get("rememberKey").and_then(|v| v.as_bool()).unwrap_or(false);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_unlock(password, remember))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_set_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let enabled = _args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| "缺少参数 enabled".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_set_enabled(enabled))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_preview_restore" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let revision = required_str(_args, "observedRevision")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_preview_restore(revision))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_change_password" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let current = required_str(_args, "currentPassword")?.to_string();
            let next = required_str(_args, "newPassword")?.to_string();
            let confirmation = required_str(_args, "confirmation")?.to_string();
            let remember = _args.get("rememberKey").and_then(|v| v.as_bool()).unwrap_or(false);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_change_password(
                        current,
                        next,
                        confirmation,
                        remember,
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_delete_remote" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let vault = required_str(_args, "expectedVaultId")?.to_string();
            let revision = required_str(_args, "observedRevision")?.to_string();
            let confirmed = _args.get("confirmed").and_then(|v| v.as_bool()).unwrap_or(false);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_delete_remote(vault, revision, confirmed))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_configure_server" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let origin = _args.get("origin").and_then(|v| v.as_str()).map(str::to_string);
            let token = required_str(_args, "token")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_configure_server(origin, token))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_e2ee_poll_sign_in" | "cloud_sync_e2ee_cancel_sign_in" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let session = required_str(_args, "authorizationSessionId")?.to_string();
            if command == "cloud_sync_e2ee_poll_sign_in" {
                Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_poll_sign_in(session))
                        .map_err(|error| error.to_string())?,
                ))
            } else {
                Ok(json_value(
                    runtime
                        .block_on(backend.cloud_sync_e2ee_cancel_sign_in(session))
                        .map_err(|error| error.to_string())?,
                ))
            }
        }
        "cloud_sync_e2ee_set_ui_preferences_checked" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let locale = required_str(_args, "locale")?.to_string();
            let font_scale = required_str(_args, "fontScale")?.to_string();
            let expected = _args
                .get("expectedRevision")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_e2ee_set_ui_preferences_checked(
                        locale,
                        font_scale,
                        expected,
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "cloud_sync_delete" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let revision = _args
                .get("baseRevision")
                .and_then(|value| value.as_u64())
                .ok_or_else(|| "缺少参数 baseRevision".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_delete(revision))
                    .map_err(|error| error.to_string())?,
            ))
        }
        // ── 杂项：剪贴板 / 网络 / 本地 IP / 日志 / 重启 ────────────────
        "check_network" => {
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let (state, latency) =
                runtime.block_on(openless_linux_host::linux_access::probe_network());
            Ok(json!({
                "online": matches!(state, openless_linux_host::linux_access::CheckState::Ready),
                "latencyMs": latency,
            }))
        }
        "list_local_ips" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let ips = runtime
                .block_on(backend.services().remote_input.list_local_ips())
                .map_err(|error| error.message)?;
            Ok(json_value(ips))
        }
        // 诊断页的两个按钮：导出日志 + 探测光标上下文。
        "export_error_log" => {
            // 宿主没有原生保存对话框：文件名给后端，直接落到 ~/Downloads。
            let mut file_name = required_str(_args, "fileName")?.to_string();
            file_name.retain(|c| c != '/' && c != '\\');
            if file_name.trim().is_empty() {
                file_name = String::from("openless.log");
            }
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            let downloads = PathBuf::from(home).join("Downloads");
            std::fs::create_dir_all(&downloads)
                .map_err(|error| format!("创建 Downloads 目录失败：{error}"))?;
            let destination = downloads.join(file_name);
            let dir = data_dir();
            openless_linux_host::export_error_logs(&dir, &destination)
                .map_err(|error| format!("{error}"))?;
            Ok(json!({ "written": destination.display().to_string() }))
        }
        "debug_read_cursor_context" => {
            // 用 fcitx5 的 surrounding text 探一下焦点应用能不能读到文本。
            let started = std::time::Instant::now();
            match openless_linux_host::fcitx5_surrounding_text() {
                Ok(Some(surrounding)) => Ok(json!({
                    "status": "ok",
                    "reason": null,
                    "window": {
                        "text": surrounding.text,
                        "cursor": surrounding.cursor,
                    },
                    "appName": surrounding.program,
                    "bundleId": null,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                })),
                Ok(None) => Ok(json!({
                    "status": "unsupported",
                    "reason": "应用没有提供光标上下文（fcitx5 surrounding text 不可用）",
                    "window": null,
                    "appName": null,
                    "bundleId": null,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                })),
                Err(error) => Ok(json!({
                    "status": "unavailable",
                    "reason": error.to_string(),
                    "window": null,
                    "appName": null,
                    "bundleId": null,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                })),
            }
        }
        "log_client_error" => {
            // 页面报错只进日志，不回传任何用户内容。
            let message = _args
                .get("message")
                .and_then(|value| value.as_str())
                .unwrap_or("(no message)");
            eprintln!("[linux-web][client] {message}");
            Ok(Value::Null)
        }
        "is_wayland_cli_mode" => Ok(json!(
            std::env::var_os("WAYLAND_DISPLAY").is_some()
        )),
        "restart_app" => {
            // The active Qt/GTK shell owns restart and must release its lock and
            // reap its own backend before spawning a replacement.
            host.host_events.send(("host:action".into(), json!({ "action": "restart" }).to_string()))
                .map_err(|_| "No desktop shell is connected".to_string())?;
            Ok(Value::Null)
        }
        // ── 录音回放 / 重新转录 ───────────────────────────────────────
        "read_audio_recording" => {
            let session_id = required_str(_args, "sessionId")?.to_string();
            let path = find_recording(backend.ok_or("Backend unavailable")?.data_dir(), &session_id)
                .ok_or_else(|| "找不到这次录音".to_string())?;
            let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
            Ok(json!(format!(
                "data:audio/wav;base64,{}",
                base64_encode(&bytes)
            )))
        }
        "retranscribe_recording" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let session_id = required_str(_args, "sessionId")?.to_string();
            let entry = backend
                .list_history()
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|entry| entry.id == session_id)
                .ok_or_else(|| "history entry not found".to_string())?;
            let dictation = backend.snapshot().dictation;
            if dictation.session_id.is_some_and(|active| active.to_string() == session_id)
                && matches!(dictation.phase, openless_core::DictationPhase::Starting
                    | openless_core::DictationPhase::Recording
                    | openless_core::DictationPhase::Transcribing
                    | openless_core::DictationPhase::Polishing
                    | openless_core::DictationPhase::Inserting)
            {
                return Err("录音还在进行，先停掉再重新转录".to_string());
            }
            if entry.has_audio_recording != Some(true) {
                return Err("这条历史没有归档录音".to_string());
            }
            let path = find_recording(backend.data_dir(), &session_id)
                .ok_or_else(|| "找不到这次录音".to_string())?;
            let wav = std::fs::read(&path).map_err(|error| error.to_string())?;
            let pcm = openless_linux_host::recording_pcm(&wav).map_err(|e| e.to_string())?.to_vec();
            let started = std::time::Instant::now();
            let retranscription = runtime
                .block_on(backend.services().auxiliary.retranscribe_pcm(pcm))
                .map_err(|error| error.into_message())?;
            finish_retranscription(backend, &entry, retranscription, started.elapsed().as_millis() as u64)
        }
        // ── 服务用量 ──────────────────────────────────────────────────
        "get_service_usage" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let recorder = backend
                .services()
                .usage_recorder
                .clone()
                .ok_or_else(|| "服务用量不可用".to_string())?;
            let (records, dropped) = recorder.snapshot().map_err(|error| error.to_string())?;
            Ok(json!({ "records": records, "droppedOrFailed": dropped }))
        }
        "clear_service_usage" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let recorder = backend
                .services()
                .usage_recorder
                .clone()
                .ok_or_else(|| "服务用量不可用".to_string())?;
            recorder.clear().map_err(|error| error.to_string())?;
            Ok(json!({ "cleared": true }))
        }
        // ── 自定义组合键（校验规则在 Tauri 侧，Linux 先只落盘）─────────
        "set_combo_hotkey" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let binding = combo_binding(_args)?;
            validate_combo(&binding)?;
            let binding = Some(binding);
            persist_preferences(host, backend, |prefs| {
                prefs.custom_combo_hotkey = binding;
            })?;
            Ok(json!({ "saved": true }))
        }
        // ── 风格包激活（Tauri 里还会刷托盘菜单，这里同样刷一次）─────
        "set_active_style_pack" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let pack = backend
                .activate_style_pack(&id)
                .map_err(|error| error.to_string())?;
            // 托盘菜单不缓存「当前风格包」（`LinuxTray` 在下一次风格/麦克风/语言
            // 变更时重建），所以这里不需要额外刷新调用。
            Ok(json_value(pack))
        }
        "read_style_pack_icon" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            Ok(json_value(
                backend
                    .read_style_pack_icon(&id)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "reset_accessibility_permission_and_restart_app" => {
            // Linux 没有辅助功能授权这个概念（Tauri 那条是 macOS 专用的
            // TCC 重置）。这里明确返回「不适用」，而不是假装成功。
            Err("Linux 没有辅助功能授权流程".to_string())
        }
        // ── 组合键校验（规则在 core 的 validate_shortcut_binding）──────
        "validate_combo_hotkey" => {
            let binding = combo_binding(_args)?;
            validate_combo(&binding)?;
            Ok(json!({ "valid": true }))
        }
        "cloud_sync_e2ee_apply_restore" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let preview_id = required_str(_args, "previewId")?.to_string();
            let mode: openless_core::cloud_sync_e2ee::RestoreMode =
                serde_json::from_value(_args.get("mode").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            let choices: Vec<openless_core::cloud_sync_e2ee::SyncConflictChoice> =
                serde_json::from_value(
                    _args.get("conflictChoices").cloned().unwrap_or_else(|| json!([])),
                )
                .map_err(|error| error.to_string())?;
            Ok(json_value(
                runtime
                    .block_on(
                        backend.cloud_sync_e2ee_apply_restore(preview_id, mode, choices),
                    )
                    .map_err(|error| error.to_string())?,
            ))
        }
        // ── 历史 / 词表 / 风格包 / 频道的变更命令 ─────────────────────
        "clear_history" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            if backend.snapshot().dictation.session_id.is_some() {
                return Err("录音进行中，先停止再清空历史".to_string());
            }
            let entries = backend.list_history().map_err(|error| error.to_string())?;
            backend.clear_history().map_err(|error| error.to_string())?;
            // 归档录音一并删掉，否则数据目录会留下无主 wav。
            for entry in entries {
                if entry.source != openless_core::HistorySource::QuickNote {
                    remove_recording_files(backend.data_dir(), &entry.id)?;
                }
            }
            Ok(json!({ "cleared": true }))
        }
        "delete_history_entry" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            if backend
                .snapshot()
                .dictation
                .session_id
                .is_some_and(|active| active.to_string() == id)
            {
                return Err("这条正在录音，先停止或取消再删除".to_string());
            }
            openless_linux_host::recording_path(backend.data_dir(), &id).map_err(|e| e.to_string())?;
            backend.delete_history(&id).map_err(|error| error.to_string())?;
            remove_recording_files(backend.data_dir(), &id)?;
            Ok(json!({ "deleted": true }))
        }
        "set_vocab_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let enabled = arg_bool(_args, "enabled")?;
            backend
                .set_vocabulary_enabled(&id, enabled)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "set_style_enabled" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let mode = polish_mode(_args)?;
            let enabled = arg_bool(_args, "enabled")?;
            let pack_id = openless_core::style_packs::builtin_style_pack_id(mode);
            backend
                .set_style_pack_enabled(pack_id, enabled)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "set_default_polish_mode" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let mode = polish_mode(_args)?;
            let pack_id = openless_core::style_packs::builtin_style_pack_id(mode);
            let pack = backend
                .activate_style_pack(pack_id)
                .map_err(|error| error.to_string())?;
            Ok(json_value(pack))
        }
        "set_style_pack_icon" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let id = required_str(_args, "id")?.to_string();
            let png: Option<Vec<u8>> = match _args.get("png") {
                None | Some(Value::Null) => None,
                Some(value) => Some(
                    serde_json::from_value(value.clone())
                        .map_err(|error| format!("png 参数不是字节数组：{error}"))?,
                ),
            };
            Ok(json_value(
                backend
                    .set_style_pack_icon(&id, png.as_deref())
                    .map_err(|error| error.to_string())?,
            ))
        }
        "rename_channel" | "reorder_channels" | "set_channel_provider_type" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|value| value.as_str()))
                .ok_or_else(|| "未知的频道类型".to_string())?;
            let result = match command {
                "rename_channel" => runtime.block_on(backend.rename_channel(
                    kind,
                    required_str(_args, "id")?.to_string(),
                    required_str(_args, "name")?.to_string(),
                )),
                "reorder_channels" => runtime.block_on(backend.reorder_channels(
                    kind,
                    serde_json::from_value(
                        _args.get("ids").cloned().unwrap_or_else(|| json!([])),
                    )
                    .map_err(|error| error.to_string())?,
                )),
                _ => runtime.block_on(backend.set_channel_provider_type(
                    kind,
                    required_str(_args, "id")?.to_string(),
                    required_str(_args, "providerType")?.to_string(),
                )),
            };
            result.map_err(|error| error.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "list_provider_models" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let kind: openless_core::ProviderKind = match required_str(_args, "kind")? {
                "asr" => openless_core::ProviderKind::Asr,
                "llm" => openless_core::ProviderKind::Llm,
                "omni" => openless_core::ProviderKind::Omni,
                other => return Err(format!("未知的供应商类型：{other}")),
            };
            let thinking_enabled = backend.get_preferences().llm_thinking_enabled;
            Ok(json_value(
                runtime
                    .block_on(backend.services().provider.list_models(
                        openless_core::ProviderRequest {
                            kind,
                            thinking_enabled,
                            channel_id: _args
                                .get("channelId")
                                .and_then(|value| value.as_str())
                                .map(str::to_string),
                        },
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "validate_shortcut_binding" => {
            let binding = shortcut_arg(_args, false)?
                .ok_or_else(|| "缺少 binding".to_string())?;
            openless_core::validate_shortcut_binding(&binding)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "valid": true }))
        }
        // ── 偏好类小命令 + 少数纯搬运 ────────────────────────────────
        "get_qa_hotkey_label" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let prefs = backend.get_preferences();
            if prefs.qa_companion_key.is_empty() {
                return Ok(json!(""));
            }
            Ok(json!(format!(
                "{} + {}",
                prefs.dictation_hotkey.display_label(),
                prefs.qa_companion_key
            )))
        }
        "get_update_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let prefs = backend.get_preferences();
            // 与 Tauri 的 effective_update_channel 同规则：没显式设过时，
            // 版本号带 `-`（例如 2.0.2-Beta.3）就走 beta。
            let channel = if prefs.update_channel_explicit {
                prefs.update_channel
            } else if env!("CARGO_PKG_VERSION").contains('-') {
                openless_core::shared_types::UpdateChannel::Beta
            } else {
                openless_core::shared_types::UpdateChannel::Stable
            };
            Ok(json_value(channel))
        }
        "set_update_channel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let channel: openless_core::shared_types::UpdateChannel =
                serde_json::from_value(_args.get("channel").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("未知的更新通道：{error}"))?;
            persist_preferences(host, backend, |prefs| {
                prefs.update_channel = channel;
                prefs.update_channel_explicit = true;
            })?;
            Ok(json_value(channel))
        }
        "open_system_settings" => {
            // Linux 没有 macOS 那种按面板直达的 URL 方案；能用的是桌面的设置入口。
            // 拿不到就静默失败（前端只是打开设置，不该因此报错打断流程）。
            let pane = _args.get("pane").and_then(|value| value.as_str()).unwrap_or("");
            let program = if pane == "microphone" { "pavucontrol" } else { "systemsettings" };
            let _ = std::process::Command::new(program)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            Ok(json!({ "opened": program }))
        }
        "delete_channel_if_blank" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let kind = channel_kind(_args.get("kind").and_then(|value| value.as_str()))
                .ok_or_else(|| "未知的频道类型".to_string())?;
            let deleted = runtime
                .block_on(backend.delete_channel_if_blank(
                    kind,
                    required_str(_args, "id")?.to_string(),
                ))
                .map_err(|error| error.to_string())?;
            Ok(json!(deleted))
        }
        "create_style_pack_from_template" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let template: openless_core::StylePack =
                serde_json::from_value(_args.get("template").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json_value(
                backend
                    .create_style_pack(template)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "get_expression_profile" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(
                backend
                    .expression_profile_directions()
                    .map_err(|error| error.to_string())?,
            ))
        }
        "clear_expression_profile" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            backend
                .clear_expression_profile()
                .map_err(|error| error.to_string())?;
            Ok(json!({ "cleared": true }))
        }
        "get_dictation_style_target" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(backend.dictation_style_target()))
        }
        "update_dictation_style" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session = uuid::Uuid::parse_str(required_str(_args, "sessionId")?)
                .map(openless_core::SessionId::from_uuid).map_err(|error| error.to_string())?;
            let selection = serde_json::from_value(_args.get("selection").cloned().ok_or("缺少 selection")?)
                .map_err(|error| error.to_string())?;
            Ok(json_value(backend.update_dictation_style(session, selection).map_err(|error| error.to_string())?))
        }
        "set_capsule_style_menu" => {
            // The Linux overlay reserves headroom at creation; React/native hit
            // regions own popup geometry. Still reject events from stale sessions.
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session = required_str(_args, "sessionId")?;
            let open = arg_bool(_args, "open")?;
            if open && !backend.dictation_style_target().is_some_and(|target| target.session_id.to_string() == session) {
                return Err("recording_style_required".into());
            }
            Ok(json!({ "open": open }))
        }
        "get_dictation_translation_target" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json_value(backend.dictation_translation_target()))
        }
        "select_dictation_translation_target" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session = required_str(_args, "sessionId")?;
            let session = uuid::Uuid::parse_str(session)
                .map(openless_core::SessionId::from_uuid)
                .map_err(|error| format!("session id 不合法：{error}"))?;
            let target = required_str(_args, "targetLanguage")?.to_string();
            Ok(json_value(
                backend
                    .select_dictation_translation_target(session, target)
                    .map_err(|error| error.to_string())?,
            ))
        }
        // ── 云同步上传 / 学习词 / 麦克风权限 / 远程输入 ────────────────
        "cloud_sync_upload" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let base_revision = _args
                .get("baseRevision")
                .and_then(|value| value.as_u64())
                .ok_or_else(|| "缺少参数 baseRevision".to_string())?;
            let ui_preferences: openless_core::CloudSyncUiPreferences =
                serde_json::from_value(_args.get("uiPreferences").cloned().unwrap_or(Value::Null))
                    .map_err(|error| error.to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.cloud_sync_upload(base_revision, ui_preferences))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "add_learned_vocab" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let phrase = required_str(_args, "phrase")?.to_string();
            backend
                .add_learned_vocabulary(phrase)
                .map_err(|error| error.to_string())?;
            Ok(json!({ "added": true }))
        }
        "check_microphone_permission" | "request_microphone_permission" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let platform = &backend.services().platform;
            if command == "request_microphone_permission" {
                // Linux 没有系统级授权弹窗：申请即尝试打开一次采集设备。
                let _ = runtime.block_on(platform.request_microphone_permission());
            }
            // Linux has no grant prompt: whichever device PipeWire exposes is
            // usable. Report presence rather than the adapter's "unknown",
            // which the diagnostics row would show as an unanswered request.
            match runtime.block_on(platform.microphone_devices()) {
                Ok(devices) if devices.is_empty() => Ok(json!("noDevice")),
                Ok(_) => Ok(json!("granted")),
                Err(_) => Ok(json!(permission_status(
                    runtime
                        .block_on(platform.microphone_permission())
                        .map_err(|error| error.to_string())?
                        .microphone
                ))),
            }
        }
        "get_remote_input_status" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let remote = &backend.services().remote_input;
            let status = remote.status().map_err(|error| error.message)?;
            let pin = runtime
                .block_on(remote.read_pairing_pin())
                .map_err(|error| error.message)?;
            // The shared settings UI expects one flat status object, not the
            // legacy { status, pairingPin } envelope. A nested snapshot makes
            // running/port/pin undefined and leaves the phone page unusable.
            let mut snapshot = json_value(status);
            snapshot["pin"] = json!(pin.expose_secret());
            Ok(snapshot)
        }
        "set_remote_locale" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let locale = required_str(_args, "locale")?.to_string();
            runtime
                .block_on(backend.services().remote_input.set_locale(locale))
                .map_err(|error| error.message)?;
            Ok(json!({ "ok": true }))
        }
        "regenerate_remote_pin" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let remote = &backend.services().remote_input;
            runtime
                .block_on(remote.regenerate_pairing_pin())
                .map_err(|error| error.message)?;
            let pin = runtime
                .block_on(remote.read_pairing_pin())
                .map_err(|error| error.message)?;
            Ok(json!(pin.expose_secret()))
        }
        // ── 当前频道选择 / 更新检查 ──────────────────────────────────
        "set_active_asr_provider" | "set_active_llm_provider" | "set_active_omni_provider" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let slot = if command == "set_active_asr_provider" {
                openless_core::ProviderSlot::Asr
            } else if command == "set_active_llm_provider" {
                openless_core::ProviderSlot::Llm
            } else {
                openless_core::ProviderSlot::Omni
            };
            // 前端参数名是 `provider`（不是 id）。
            let provider = required_str(_args, "provider")?.to_string();
            Ok(json_value(
                runtime
                    .block_on(backend.set_active_provider(slot, provider))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "app_check_update_with_channel" | "fetch_latest_beta_release" => {
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let channel = if command == "fetch_latest_beta_release" {
                openless_linux_host::update_check::UpdateChannel::Beta
            } else {
                match _args.get("channel").and_then(|value| value.as_str()) {
                    Some("beta") => openless_linux_host::update_check::UpdateChannel::Beta,
                    Some("stable") | None => {
                        openless_linux_host::update_check::UpdateChannel::Stable
                    }
                    Some(other) => return Err(format!("未知的更新通道：{other}")),
                }
            };
            // 走 CDN 清单（`dl.aeoform.com/updates/...`），不再读 GitHub atom：
            // 上游把 updater 清单搬到了 CDN，atom 那条只剩发布说明的含义。
            let manifest = runtime
                .block_on(fetch_update_manifest(channel))
                .map_err(|error| error.to_string())?;
            Ok(json_value(manifest))
        }
        // ── 重新润色 / 麦克风电平监视 / 热键状态 ─────────────────────
        "repolish" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let raw_text = required_str(_args, "rawText")?.to_string();
            let mode = polish_mode(_args)?;
            let style_pack_id = _args
                .get("stylePackId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let _ = mode; // 显式 style_pack_id 优先，与 Tauri 一致（mode 只为兼容老调用方）
            Ok(json_value(
                runtime
                    .block_on(backend.services().auxiliary.repolish(
                        openless_core::RepolishRequest {
                            raw_text,
                            style_pack_id,
                            // Linux 没有「取最前窗口」的端口（Tauri 用平台 API），
                            // 这里如实留空，不编造上下文。
                            front_app: None,
                        },
                    ))
                    .map_err(|error| error.to_string())?,
            ))
        }
        // ── 选区润色的预览 / 确认 / 取消 / 撤销 ───────────────────────────
        // 与 Tauri 的 `*_selection_polish_preview` 同一套语义：预览模式下面板
        // 拉一次负载，用户确认后把（可能改过的）文本替换回选区。
        "voice_edit_window_open" => {
            let backend = backend.ok_or("Backend unavailable")?;
            let prefs = backend.get_preferences();
            if openless_linux_host::session_lifecycle::capture_blocked() { return Err("Login session is suspended".into()); }
            if !prefs.voice_edit_enabled { return Err("Enable voice editing first".into()); }
            if host.text_access.status()["enabled"] == true {
                let _ = host.host_events.send(("voice-edit:show".into(), "{}".into()));
                return Ok(Value::Null);
            }
            if prefs.selection_polish_hotkey.is_none() { return Err("Enable accessibility text capture or configure the selection polish shortcut first".into()); }
            host.voice_edit.arm();
            Ok(Value::Null)
        }
        "get_voice_edit_state" | "voice_edit_window_close" => {
            let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
            let snapshot = runtime.block_on(host.voice_edit.snapshot());
            if command == "get_voice_edit_state" { return Ok(json_value(snapshot)); }
            if snapshot.as_ref().is_some_and(|s| !voice_edit::terminal(s.phase)) {
                return Err("Finish or cancel voice editing before closing".into());
            }
            if snapshot.is_none() { runtime.block_on(host.voice_edit.revoke(backend.ok_or("Backend unavailable")?)); }
            let _ = host.host_events.send(("voice-edit:hide".into(), "{}".into()));
            Ok(Value::Null)
        }
        "start_voice_edit_session" | "capture_voice_edit_field" => {
            let backend = host.backend.as_ref().ok_or("Backend unavailable")?;
            let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
            hotkeys::stop_monitor(&host.mic_monitor);
            if openless_linux_host::session_lifecycle::capture_blocked() { return Err("Login session is suspended".into()); }
            let snapshot = runtime.block_on(host.voice_edit.start_full_field(backend, host.text_access.clone(), command == "start_voice_edit_session"))?;
            let _ = host.host_events.send(("voice-edit:show".into(), "{}".into()));
            Ok(json_value(snapshot))
        }
        "get_selection_polish_preview" => {
            if !host
                .selection_preview_pending
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                // 没有待处理的润色请求：不要把残留快照当成新请求。
                return Ok(Value::Null);
            }
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let snapshot = runtime
                .block_on(backend.services().selection.snapshot())
                .map_err(|error| error.to_string())?;
            match (snapshot.preview_text, snapshot.source_text) {
                (Some(text), Some(source_text)) => {
                    Ok(json!({ "text": text, "sourceText": source_text }))
                }
                _ => Ok(Value::Null),
            }
        }
        "cancel_selection_polish_preview" => {
            host.selection_preview_pending
                .store(false, std::sync::atomic::Ordering::SeqCst);
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().selection.cancel(None))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "cancelled": true }))
        }
        "apply_quick_note_repolish" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let session_id = required_str(_args, "sessionId")?.to_string();
            let text = required_str(_args, "text")?.to_string();
            let style_pack_id = _args
                .get("stylePackId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            Ok(json_value(
                backend
                    .apply_history_repolish(&session_id, text, style_pack_id)
                    .map_err(|error| error.to_string())?,
            ))
        }
        "plugin:autostart|is_enabled" | "plugin:autostart|enable" | "plugin:autostart|disable" => {
            let manager = openless_linux_host::AutostartManager::detect_gui()
                .map_err(|error| error.to_string())?;
            if command == "plugin:autostart|is_enabled" {
                return manager.is_enabled().map(json_value).map_err(|error| error.to_string());
            }
            manager.set_enabled(command == "plugin:autostart|enable")
                .map_err(|error| error.to_string())?;
            Ok(Value::Null)
        }
        "renew_microphone_level_monitor" => Ok(json!(host.mic_monitor.lock().unwrap().as_ref().is_some_and(|monitor|monitor.renew()))),
        "start_microphone_level_monitor" => {
            let backend = backend.ok_or("Backend unavailable")?;
            let mut slot = host.mic_monitor.lock().unwrap();
            if backend.snapshot().dictation.session_id.is_some() || host.ask.as_ref().is_some_and(|ask|ask.desktop.capsule().is_some()) {
                return Err("Microphone is already recording".into());
            }
            drop(slot.take());
            let device = _args.get("deviceName").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_owned);
            let events = host.host_events.clone();
            *slot = Some(openless_linux_host::MicrophoneMonitor::start(device, move |level| {
                let _ = events.send(("microphone:level".into(), json!({ "level": level }).to_string()));
            }).map_err(|error| error.to_string())?);
            Ok(Value::Null)
        }
        "stop_microphone_level_monitor" => {
            hotkeys::stop_monitor(&host.mic_monitor);
            Ok(Value::Null)
        },
        "set_linux_portal_context" => {
            let token=_args.get("nativeToken").and_then(Value::as_str).unwrap_or_default();
            if !std::env::var("OPENLESS_QT_NATIVE_TOKEN").ok().filter(|token|!token.is_empty()).is_some_and(|expected|expected==token){return Err("Native window identity required".into());}
            Ok(json!(openless_linux_host::portal_context::update(_args.get("sequence").and_then(Value::as_u64).unwrap_or(0),_args.get("parent").and_then(Value::as_str).unwrap_or_default(),_args.get("activationToken").and_then(Value::as_str))))
        }
        "get_linux_capability_matrix" => Ok(openless_linux_host::capability_matrix(&host.text_access,&host.global_shortcuts)),
        "get_linux_global_shortcuts_status" => {
            if let Some(backend) = backend { host.global_shortcuts.check_preferences(&backend.get_preferences()); }
            Ok(host.global_shortcuts.status())
        }
        "enable_linux_global_shortcuts" => {
            let backend = backend.ok_or("Backend unavailable")?;
            let idle = || matches!(backend.snapshot().dictation.phase, openless_core::DictationPhase::Idle | openless_core::DictationPhase::Completed | openless_core::DictationPhase::Failed | openless_core::DictationPhase::Cancelled);
            if !idle() { return Err("Stop recording before authorizing desktop shortcuts".into()); }
            host.global_shortcuts.enable(&backend.get_preferences()).map_err(|error| error.to_string())?;
            if !idle() { host.global_shortcuts.disable(); return Err("Recording started during authorization; desktop shortcuts were not enabled".into()); }
            Ok(host.global_shortcuts.status())
        }
        "disable_linux_global_shortcuts" => { host.global_shortcuts.disable(); Ok(host.global_shortcuts.status()) }
        "get_linux_remote_desktop_status" => Ok(openless_linux_host::remote_desktop::status()),
        "enable_linux_remote_desktop" => {
            let backend=backend.ok_or("Backend unavailable")?;
            if backend.snapshot().dictation.session_id.is_some() || host.ask.as_ref().is_some_and(|ask|ask.desktop.capsule().is_some()) { return Err("Stop recording before authorizing keyboard access".into()); }
            openless_linux_host::remote_desktop::enable().map_err(|error|error.to_string())
        },
        "disable_linux_remote_desktop" => { openless_linux_host::remote_desktop::disable().map_err(|error|error.to_string())?; Ok(Value::Null) },
        "get_linux_ibus_status" => Ok(openless_linux_host::ibus::status()),
        "enable_linux_ibus" => openless_linux_host::ibus::enable().map_err(|error|error.to_string()),
        "disable_linux_ibus" => { openless_linux_host::ibus::disable(); Ok(Value::Null) },
        "get_linux_window_inventory" => Ok(json_value(openless_linux_host::window_inventory())),
        "get_linux_text_access_status" => Ok(host.text_access.status()),
        "enable_linux_text_access" => {
            host.text_access.enable().map_err(|error| error.to_string())?;
            Ok(host.text_access.status())
        }
        "disable_linux_text_access" => { host.text_access.disable(); Ok(host.text_access.status()) }
        "get_linux_runtime_status" => ctl::runtime_status(host),
        "get_linux_input_plugin_status" => Ok(openless_linux_host::plugin_diagnostics()),
        "get_hotkey_status" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let status = runtime
                .block_on(backend.services().platform.hotkey_status())
                .map_err(|error| error.to_string())?;
            Ok(json_value(status))
        }
        "get_desktop_onboarding_state" => {
            let finished = read_json(&data_dir().join("desktop-onboarding.json"))
                .and_then(|value| value.get("finished").and_then(Value::as_bool)).unwrap_or(false);
            Ok(json!({ "finished": finished }))
        }
        "set_desktop_onboarding_finished" => {
            // 引导完成状态落在偏好里（Tauri 用单独的状态文件；Linux 没有那次
            // 迁移历史，选项就是偏好，少一个文件少一处不同步）。
            let finished = arg_bool(_args, "finished")?;
            // 与 Tauri 落同一个文件（`desktop-onboarding.json`，camelCase 字段），
            // 这样迁移/共享数据目录时两边读到的是同一份状态。
            let path = data_dir().join("desktop-onboarding.json");
            let payload = serde_json::to_vec_pretty(&json!({ "finished": finished }))
                .map_err(|error| error.to_string())?;
            let temp = path.with_extension("json.tmp");
            std::fs::write(&temp, payload).map_err(|error| error.to_string())?;
            std::fs::rename(&temp, &path).map_err(|error| error.to_string())?;
            Ok(json!({ "finished": finished }))
        }
        // ── QA / 胶囊窗口级命令 ──────────────────────────────────────
        "qa_get_snapshot" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            Ok(json_value(
                runtime
                    .block_on(backend.services().qa.snapshot())
                    .map_err(|error| error.to_string())?,
            ))
        }
        "qa_toggle_recording" => {
            hotkeys::stop_monitor(&host.mic_monitor);
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().qa.toggle_recording())
                .map_err(|error| error.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "qa_window_dismiss" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            runtime
                .block_on(backend.services().qa.dismiss())
                .map_err(|error| error.to_string())?;
            Ok(json!({ "dismissed": true }))
        }
        "qa_set_edit_instruction_mode" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let enabled = arg_bool(_args, "enabled")?;
            runtime
                .block_on(backend.services().qa.set_edit_instruction_mode(enabled))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "enabled": enabled }))
        }
        "qa_submit_text" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let text = required_str(_args, "text")?.to_string();
            let expected = match _args.get("expectedSessionId").and_then(|value| value.as_str()) {
                Some(raw) => Some(
                    uuid::Uuid::parse_str(raw)
                        .map(openless_core::SessionId::from_uuid)
                        .map_err(|error| format!("session id 不合法：{error}"))?,
                ),
                None => None,
            };
            // 带上下文提交：避免把回答贴到已经换掉的会话里。
            runtime
                .block_on(backend.services().qa.submit_text_in_context(text, expected))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "ok": true }))
        }
        "qa_window_set_expanded" => {
            let expanded = arg_bool(_args, "expanded")?;
            // 窗口尺寸由宿主决定（与 Tauri 同语义：只改变展示形态，不动会话状态）。
            set_qa_expanded(host, expanded);
            Ok(json!({ "expanded": expanded }))
        }
        "main_caption_trace_enabled" => Ok(json!(false)),
        "get_capsule_auxiliary_snapshot" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            Ok(json!({
                "suggestions": backend.pending_corrections(),
                "fallback": null,
                "processing": backend.snapshot().processing_dictations,
            }))
        }
        "get_capsule_snapshot" => {
            if let Some(payload) = host.ask.as_ref().and_then(|ask| ask.desktop.capsule()) { return Ok(payload); }
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let replay = backend.replay_events_after(0);
            let dictation = backend.snapshot().dictation;
            let mut transcript = openless_core::TranscriptAccumulator::default();
            for event in replay.events {
                if dictation.session_id.is_some() && event.session_id == dictation.session_id {
                    if let openless_core::BackendEventKind::TranscriptDelta(delta) = &event.kind {
                        let _ = transcript.apply(delta);
                    }
                }
            }
            let mut payload = events::capsule_payload(&dictation, backend.get_preferences().capsule_style);
            payload["sequence"] = json!(replay.latest_sequence);
            payload["revision"] = json!(replay.latest_sequence);
            payload["payloadRevision"] = json!(replay.latest_sequence);
            payload["transcript"] = json!(transcript.text());
            payload["phase"] = json_value(dictation.phase);
            payload["transcriptVisible"] = json!(*host.capsule_transcript_visible.lock().unwrap());
            Ok(payload)
        }
        "set_capsule_transcript_visible" => {
            let visible = arg_bool(_args, "visible")?;
            *host.capsule_transcript_visible.lock().unwrap() = visible;
            Ok(json!({ "transcriptVisible": visible }))
        }
        "set_capsule_language_menu" => {
            // 语言菜单是胶囊内的临时浮层；宿主只记录开合状态供快照查询。
            let open = arg_bool(_args, "open")?;
            *host.capsule_language_menu.lock().unwrap() = open;
            Ok(json!({ "open": open }))
        }
        "chat_panel_focus_keyboard" => {
            // 把键盘焦点交回主窗口（页面里的聊天面板需要输入）。
            focus_main_window(host);
            Ok(json!({ "focused": true }))
        }
        "set_shortcut_recording_active" => {
            let active = arg_bool(_args, "active")?;
            let owner = uuid::Uuid::parse_str(required_str(_args, "owner")?).map_err(|_| "Invalid shortcut editor id")?;
            host.shortcut_recording_active.set(active, owner)?;
            Ok(json!({ "active": active }))
        }
        "dismiss_insert_fallback_card" | "report_insert_fallback_card_height" => {
            // 插入兜底卡片在 Linux 宿主里不存在（没有那条插入链路），
            // 这几条只用于页面内部状态同步，这里如实记为无操作。
            Ok(json!(null))
        }
        // ── 钥匙串（云同步的 E2EE 密钥就存在这里）─────────────────────
        "keyring_state" => {
            let (keyring, input) = openless_linux_host::linux_access::probe_session();
            Ok(json!({
                "keyring": json_value(keyring),
                "input": json_value(input),
            }))
        }
        "unlock_keyring" => {
            // 只由用户动作触发解锁（会自动弹 kwallet 对话框）；
            // 自动启动路径永远不解锁，避免启动时弹窗。
            let timeout = openless_linux_host::linux_access::VAULT_UNLOCK_TIMEOUT;
            let runtime = host.runtime.as_ref().ok_or("Backend runtime is not ready")?;
            match runtime.block_on(openless_linux_host::linux_access::unlock_default_vault_async(timeout)) {
                Ok(()) => Ok(json!({ "unlocked": true })),
                Err(error) => Err(error.to_string()),
            }
        }
        // Linux 没有 macOS 的辅助功能授权，也没有 Windows 的 IME 状态：
        // 返回「已授权 / 非 Windows」而不是报错，否则设置页会显示成故障。
        "check_accessibility_permission" | "request_accessibility_permission" => {
            // Text insertion goes through fcitx5, so there is nothing to grant.
            Ok(json!("notApplicable"))
        }
        // 输入法后端状态（Linux 版）：前端用的还是 `WindowsImeStatus` 那个结构，
        // 但 Linux 上「后端」指的是 fcitx5 插件，所以这里给的是真实的三项：
        // 插件是否装了、守护进程在不在、D-Bus 服务是否有 owner。
        "get_ime_backend_status" => {
            let status = openless_linux_host::plugin_diagnostics();
            let plugin_installed = status["installed"].as_bool().unwrap_or(false);
            let daemon_running = status["daemonRunning"].as_bool().unwrap_or(false);
            Ok(json!({
                "backend": "fcitx5",
                "pluginInstalled": plugin_installed,
                "daemonRunning": daemon_running,
                "ready": status["insertionReady"] == true && status["hotkeysReady"] == true,
            }))
        }
        // Linux 没有 TSF：结构必须和前端的 `WindowsImeStatus` 完全一致，
        // 少了 `state` 会让设置页的 `state !== 'notWindows'` 恒真，白白显示一行
        // 「Windows 输入法后端：undefined」。
        "get_windows_ime_status" => Ok(json!({
            "state": "notWindows",
            "usingTsfBackend": false,
            "message": null,
            "dllPath": null,
        })),
        "get_hotkey_capability" => {
            // Linux 的能力描述 core 里已经写好了（adapter=Fcitx5 + 各触发键 +
            // evdev 权限提示），宿主不要再拼一份，否则两边会漂。
            Ok(json_value(openless_core::shared_types::HotkeyCapability::current()))
        }
        // ── 风格市场 + GitHub 设备码登录（全部走 core 的 MarketplaceApi）──
        "marketplace_list" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            // 三个字段都可选，所以缺省就是「不带过滤」，不需要 Default 实现。
            let query = openless_core::MarketplaceQuery {
                query: _args.get("query").and_then(|v| v.as_str()).map(str::to_string),
                sort: _args.get("sort").and_then(|v| v.as_str()).map(str::to_string),
                limit: _args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32),
            };
            Ok(json_value(
                runtime
                    .block_on(backend.services().marketplace.list(query))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "marketplace_detail" | "marketplace_install" | "marketplace_like"
        | "marketplace_delete" | "marketplace_my_likes" | "marketplace_my_packs"
        | "marketplace_auth_status" | "marketplace_logout"
        | "github_device_flow_start" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let api = &backend.services().marketplace;
            let pack_id = _args
                .get("packId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            let outcome = match command {
                "marketplace_detail" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    json_value(runtime.block_on(api.detail(id)).map_err(|e| e.to_string())?)
                }
                "marketplace_install" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    json_value(runtime.block_on(api.install(id)).map_err(|e| e.to_string())?)
                }
                "marketplace_like" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    json_value(
                        runtime.block_on(api.toggle_like(id)).map_err(|e| e.to_string())?,
                    )
                }
                "marketplace_delete" => {
                    let id = pack_id.ok_or_else(|| "缺少 packId".to_string())?;
                    runtime.block_on(api.delete(id)).map_err(|e| e.to_string())?;
                    Value::Null
                }
                "marketplace_my_likes" => json_value(
                    runtime.block_on(api.my_likes()).map_err(|e| e.to_string())?,
                ),
                "marketplace_my_packs" => json_value(
                    runtime.block_on(api.my_packs()).map_err(|e| e.to_string())?,
                ),
                "marketplace_auth_status" => json_value(
                    runtime.block_on(api.auth_status()).map_err(|e| e.to_string())?,
                ),
                "marketplace_logout" => {
                    runtime.block_on(api.logout()).map_err(|e| e.to_string())?;
                    Value::Null
                }
                // 字段名必须和前端 `GithubDeviceStartResponse` 一致：
                // core 给的是 `intervalSecs` / `expiresInSecs`，前端读的是
                // `interval` / `expiresIn`。名字对不上时 expiresAt 会变成 NaN，
                // 轮询间隔退化成 0 —— 实测 15 分钟里打了 7752 次 poll。
                _ => {
                    let start = |runtime: &std::sync::Arc<tokio::runtime::Runtime>| {
                        runtime.block_on(api.start_device_flow())
                    };
                    // 上一次登录被取消后，core 会拒绝立刻重新发起；先清一下再重试。
                    let flow = match start(&runtime) {
                        Ok(flow) => flow,
                        Err(error) => {
                            let message = error.to_string();
                            if message.contains("取消") || message.contains("cancel") {
                                let _ = runtime.block_on(api.cancel_device_flow(None));
                                start(&runtime).map_err(|retry| retry.to_string())?
                            } else {
                                return Err(message);
                            }
                        }
                    };
                    json!({
                        "flowId": flow.flow_id,
                        "userCode": flow.user_code,
                        "verificationUri": flow.verification_uri,
                        "interval": flow.interval_secs,
                        "expiresIn": flow.expires_in_secs,
                    })
                }
            };
            Ok(outcome)
        }
        "marketplace_download" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let pack_id = required_str(_args, "packId")?.to_string();
            let target = required_str(_args, "targetPath")?.to_string();
            let bytes = runtime
                .block_on(backend.services().marketplace.download_archive(pack_id))
                .map_err(|error| error.to_string())?;
            if let Some(parent) = PathBuf::from(&target).parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::write(&target, &bytes).map_err(|error| error.to_string())?;
            Ok(json!({ "written": target, "bytes": bytes.len() }))
        }
        "marketplace_upload" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let pack_id = required_str(_args, "packId")?.to_string();
            let origin = _args
                .get("originPackId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            Ok(json_value(
                runtime
                    .block_on(backend.services().marketplace.upload(pack_id, origin))
                    .map_err(|error| error.to_string())?,
            ))
        }
        "github_device_flow_poll" | "github_device_flow_cancel" => {
            let backend = backend.ok_or_else(|| "后端未就绪".to_string())?;
            let runtime = host.runtime.clone().ok_or_else(|| "运行时未就绪".to_string())?;
            let api = &backend.services().marketplace;
            // 前端 `githubDeviceFlowCancel(undefined)` 会传 `flowId: null`，
            // 语义是「取消当前流程」，所以这里是可选参数。
            let flow_id = _args
                .get("flowId")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            if command == "github_device_flow_poll" {
                let flow_id = flow_id.ok_or_else(|| "缺少参数 flowId".to_string())?;
                let polled = runtime
                    .block_on(api.poll_device_flow(flow_id))
                    .map_err(|error| error.to_string())?;
                // 刚完成授权：云同步缓存的是**旧 token**，清掉会话让它用新
                // token 重连，否则界面会一直显示「请重新登录」。
                if matches!(polled, openless_core::OAuthPollResult::Authorized { .. }) {
                    // spawn 需要 'static 所有权，这里拿一份 Arc。
                    if let Some(arc) = host.backend.as_ref().map(std::sync::Arc::clone) {
                        runtime.spawn(async move {
                            // **不要**在这里调 `cloud_sync_e2ee_sign_out()`：
                            // core 的 sign_out 会把 Marketplace 的 GitHub token
                            // 一起删掉并打 tombstone —— 等于刚登录就立刻登出，
                            // 界面于是永远提示「请重新登录」。
                            // `sync_now` 自己会发现连接里的 token 与当前
                            // marketplace token 不一致，从而强制重连。
                            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                            match arc.cloud_sync_e2ee_sync_now().await {
                                Ok(status) => println!(
                                    "[linux-web] 登录后云同步已重连：auth={:?} account={:?}",
                                    status.auth_state, status.account
                                ),
                                Err(error) => {
                                    println!("[linux-web] 登录后云同步重连失败：{error}")
                                }
                            }
                        });
                    }
                }
                Ok(json_value(polled))
            } else {
                runtime
                    .block_on(api.cancel_device_flow(flow_id))
                    .map_err(|error| error.to_string())?;
                Ok(json!(null))
            }
        }
        "get_history" | "history_list" => {
            let history = read_json(&dir.join("history.json")).unwrap_or_else(|| json!([]));
            Ok(json!({ "entries": history, "revision": 0 }))
        }
        other => Err(format!("未实现的命令：{other}")),
    }
}

// ── 静态资源 ────────────────────────────────────────────────────────────────

mod static_assets;

fn serve_dir(root: PathBuf, host: std::sync::Arc<Host>, token: request_origin::SessionToken) -> std::io::Result<u16> {
    let root = std::sync::Arc::new(static_assets::StaticAssets::load(&root)?);
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        let slots = std::sync::Arc::new(HttpClientSlots::new(MAX_HTTP_CLIENTS));
        for stream in listener.incoming().flatten() {
            // No waiting queue or extra thread for rejected clients. SSE clients
            // retain their slot for the entire lifetime of their connection.
            let Some(slot) = slots.try_acquire() else { continue; };
            let root = root.clone();
            let host = host.clone();
            let token = token.clone();
            let _ = std::thread::Builder::new().name("legacy-http-client".into()).spawn(move || {
                let _slot = slot;
                let _ = handle_request(stream, &root, &host, &token);
            });
        }
    });
    Ok(port)
}

/// 静态文件 + 命令桥。
///
/// 除了把 `dist/` 发出去，还提供两个接口，让**任何**渲染宿主（Qt/CEF/浏览器）
/// 都能驱动同一个 Rust 后端，而不必各自实现一遍 135 条命令：
///
/// - `POST /api/invoke`  `{id,command,args}` → `{ok,value|error}`
/// - `GET  /api/events`  SSE，推 `{name,payload}`（映射与 GTK 宿主同一份）
mod request_origin;

const MAX_HTTP_CLIENTS: usize = 32;

struct HttpClientSlots {
    active: std::sync::atomic::AtomicUsize,
    limit: usize,
}

impl HttpClientSlots {
    fn new(limit: usize) -> Self {
        Self { active: std::sync::atomic::AtomicUsize::new(0), limit }
    }

    fn try_acquire(self: &std::sync::Arc<Self>) -> Option<HttpClientSlot> {
        use std::sync::atomic::Ordering;
        self.active.try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
            (active < self.limit).then_some(active + 1)
        }).ok()?;
        Some(HttpClientSlot(self.clone()))
    }
}

struct HttpClientSlot(std::sync::Arc<HttpClientSlots>);

impl Drop for HttpClientSlot {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

const MAX_HTTP_LINE_BYTES: usize = 16 * 1024;
const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;

fn read_http_line(reader: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut bytes = Vec::new();
    // Limit the read itself, not just the resulting allocation. The extra
    // byte distinguishes an exactly-at-limit line from an oversized one.
    let count = reader.take((MAX_HTTP_LINE_BYTES + 1) as u64).read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.len() > MAX_HTTP_LINE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "HTTP request line or header is too large",
        ));
    }
    if !bytes.ends_with(b"\n") {
        return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "unterminated HTTP line"));
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}


fn handle_request(mut stream: TcpStream, root: &static_assets::StaticAssets, host: &Host, token: &request_origin::SessionToken) -> std::io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let request_line = read_http_line(&mut reader)?.unwrap_or_default();
    let mut header_bytes = request_line.len();
    let mut content_length = 0usize;
    let mut origin = None;
    let mut fetch_site = None;
    let mut caller_token = None;
    let mut referer = None;
    while let Some(header) = read_http_line(&mut reader)? {
        header_bytes = header_bytes.saturating_add(header.len());
        if header_bytes > MAX_HTTP_HEADER_BYTES {
            return stream.write_all(b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        if header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("origin") { origin = Some(value.trim().to_string()); }
            if name.eq_ignore_ascii_case("referer") { referer = Some(value.trim().to_string()); }
            if name.eq_ignore_ascii_case("x-openless-token") { caller_token = Some(value.trim().to_string()); }
            if name.eq_ignore_ascii_case("sec-fetch-site") { fetch_site = Some(value.trim().to_string()); }
        }
        if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
            content_length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();

    if path.starts_with("/api/") && !token.authenticated(caller_token.as_deref(), &target) {
        return stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");
    }
    if path.starts_with("/api/") && !request_origin::allowed(origin.as_deref(), referer.as_deref(), fetch_site.as_deref(), stream.local_addr()?) {
        let body = b"{\"ok\":false,\"error\":\"untrusted browser origin\"}";
        write!(stream, "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
        return stream.write_all(body);
    }
    if content_length > 8 * 1024 * 1024 {
        return stream.write_all(b"HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
    if path == "/api/events" {
        return stream_events(stream, host);
    }
    if path == "/api/invoke" && method == "POST" {
        let mut body = vec![0u8; content_length];
        reader.read_exact(&mut body)?;
        let reply = (|| -> Result<Value, openless_core::BackendError> {
            let invalid = |message| openless_core::BackendError::new(openless_core::BackendErrorCode::InvalidArgument, message);
            let message: Value = serde_json::from_slice(&body)
                .map_err(|error| invalid(format!("请求体不是 JSON：{error}")))?;
            let command = message
                .get("command")
                .and_then(|value| value.as_str())
                .ok_or_else(|| invalid("缺少 command".into()))?;
            let args = message.get("args").cloned().unwrap_or_else(|| json!({}));
            dispatch_control(host, command, &args)
        })();
        // 全量命令日志：前端只显示友好文案，排障必须能看到到底调了什么。
        if !matches!(message_command(&body).as_str(), "ask_native_focus" | "ask_sync_editor") {
            println!("[cmd] {}", message_command(&body));
        }
        let payload = match reply {
            Ok(value) => json!({ "ok": true, "value": value }),
            Err(error) if message_command(&body).starts_with("ask_") => {
                // Provider errors can contain prompts/URLs/credentials; share
                // Tauri's redaction policy, including a stable symbolic reason.
                let quiet = message_command(&body) == "ask_native_focus" && error.code == openless_core::BackendErrorCode::InvalidState;
                let public = ask::public_error(error);
                if !quiet { log::warn!("[ask] command rejected: {}", public["code"]); }
                json!({"ok":false,"error":public["message"],"errorCode":public["code"],"reason":public["reason"],"retryable":false})
            }
            Err(error) => {
                log::warn!("{}", command_failure_log(&body, &error));
                control_error(error)
            }
        };
        let bytes = serde_json::to_vec(&payload).unwrap_or_default();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(&bytes)?;
        return Ok(());
    }
    if path == "/api/ping" {
        let bytes = serde_json::to_vec(&json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
            .unwrap_or_default();
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        stream.write_all(header.as_bytes())?;
        stream.write_all(&bytes)?;
        return Ok(());
    }

    let (status, mime, body) = match root.get(&path) {
        Some((body, name)) => ("200 OK", mime_for(Path::new(name)), body),
        None => ("404 Not Found", "text/plain", &[][..]),
    };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    Ok(())
}

// BackendError's free-form message/details can contain provider credentials,
// URLs or echoed arguments. Only the typed code is safe for diagnostic logs.
fn startup_failure_log(error: &openless_core::BackendError) -> String {
    format!("[linux-web] backend startup failed: stage=backend.start code={:?}", error.code)
}

fn command_failure_log(body: &[u8], error: &openless_core::BackendError) -> String {
    format!("[cmd] command={} failed: code={:?}", message_command(body), error.code)
}

/// Extract only a bounded command identifier, never arguments or malformed input.
fn message_command(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| value.get("command").and_then(|c| c.as_str()).map(str::to_string))
        .filter(|command| !command.is_empty() && command.len() <= 96
            && command.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'))
        .unwrap_or_else(|| "<invalid>".into())
}

fn stream_events(mut stream: TcpStream, host: &Host) -> std::io::Result<()> {
    let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.clone()) else {
        let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    };
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
    )?;
    stream.write_all(b": connected\n\n")?;
    stream.flush()?;
    let mut subscription = backend.subscribe();
    let mut host_events = host.host_events.subscribe();
    let mut last_cloud_sync: Option<String> = None;
    loop {
        // 托盘命令与 host action 也走这条流：渲染宿主不需要第二种传输。
        let host_event = runtime.block_on(async {
            tokio::select! {
                event = subscription.recv() => Ok(event),
                forwarded = host_events.recv() => Err(forwarded),
            }
        });
        if let Err(forwarded) = host_event {
            let Ok((name, payload)) = forwarded else { continue };
            let line = json!({ "name": name, "payload": payload });
            if write!(stream, "data: {line}\n\n").is_err() || stream.flush().is_err() {
                break;
            }
            continue;
        }
        let event = match host_event.expect("checked above") {
            Ok(event) => event,
            Err(_) => {
                // 滞后：让页面重新拉快照。
                if stream
                    .write_all(b"data: {\"name\":\"resync\",\"payload\":\"{}\"}\n\n")
                    .is_err()
                {
                    break;
                }
                let _ = stream.flush();
                continue;
            }
        };
        let canonical = json!({ "name": "backend:event", "payload": json_value(&event).to_string() });
        write!(stream, "data: {canonical}\n\n")?;
        let frontend_event = match &event.kind {
            openless_core::BackendEventKind::PreferencesChanged(_) => {
                Some(("prefs:changed", json_value(backend.get_preferences())))
            }
            openless_core::BackendEventKind::DictationStateChanged(state) => {
                Some(("capsule:state", events::capsule_payload(state, backend.get_preferences().capsule_style)))
            }
            _ => None,
        };
        if let Some((name, payload)) = frontend_event {
            let line = json!({ "name": name, "payload": payload.to_string() });
            write!(stream, "data: {line}\n\n")?;
        }
        stream.flush()?;
        let Some((name, payload)) = events::map_event(&event) else {
            continue;
        };
        let payload_text = payload.to_string();
        if name.starts_with("cloud-sync-e2ee:") {
            // 内容没变就不重发：前端收到 state 事件会重新拉 status，
            // 重复事件会把它变成自激循环（实测能打到每秒几十次）。
            if last_cloud_sync.as_deref() == Some(payload_text.as_str()) {
                continue;
            }
            last_cloud_sync = Some(payload_text.clone());
        }
        let line = json!({ "name": name, "payload": payload_text });
        if write!(stream, "data: {line}\n\n").is_err() || stream.flush().is_err() {
            break;
        }
    }
    Ok(())
}

fn mime_for(path: &Path) -> &'static str {
    match path.extension().and_then(|ext| ext.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod http_resource_tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::{Arc, Barrier};

    fn test_host(dir: &Path) -> Host {
        let backend = openless_core::OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: dir.to_owned(),
                ..openless_core::BackendConfig::for_profile(openless_linux_host::default_linux_platform_profile())
            },
            openless_core::BackendDependencies::unsupported(),
        ).unwrap();
        let (host_events, _) = tokio::sync::broadcast::channel(16);
        Host {
            headless: true, shutdown: Default::default(), backend: Some(Arc::new(backend)),
            runtime: None, settings_runtime: None, qa_expanded: Default::default(),
            cloud_sync_status_cache: Default::default(), capsule_transcript_visible: Default::default(),
            capsule_language_menu: Default::default(), shortcut_recording_active: Default::default(),
            host_events, selection_preview_pending: Default::default(), ask: None, voice_edit: Default::default(),
            text_access: Default::default(), global_shortcuts: Default::default(),
            x11_hotkeys_active: Default::default(), mic_monitor: Default::default(),
            host_actions: None, action_wake_rx: Default::default(),
        }
    }

    #[test]
    fn cli_and_gui_share_local_preferences_without_cloud_or_wallet() {
        let dir = std::env::temp_dir().join(format!("openless-local-config-{}", uuid::Uuid::new_v4()));
        let mut host = test_host(&dir);
        host.runtime = Some(Arc::new(tokio::runtime::Runtime::new().unwrap()));
        host.settings_runtime = Some(Arc::new(openless_core::NoopSettingsRuntime));
        let before = ctl::handle_request(&host, &json!({"cmd":"config_get"}));
        assert_eq!(before["ok"], true);
        assert_eq!(before["result"], dispatch(&host, "get_settings_snapshot", &json!({})).unwrap());
        let enabled = !before["result"]["preferences"]["autoUpdateCheck"].as_bool().unwrap();
        let written = ctl::handle_request(&host, &json!({"cmd":"config_set", "edits":{"/autoUpdateCheck":enabled}}));
        assert_eq!(written["ok"], true, "{written}");
        let after = dispatch(&host, "get_settings_snapshot", &json!({})).unwrap();
        assert_eq!(after["preferences"]["autoUpdateCheck"], enabled);
        assert_ne!(after["revision"], before["result"]["revision"]);
        assert_eq!(dispatch(&host, "desktop_ready", &json!({})).unwrap(), json!({"requested":false}),
            "headless/CLI requests cannot trigger a desktop unlock");
        drop(host);
        let reopened = test_host(&dir);
        assert_eq!(dispatch(&reopened, "get_settings_snapshot", &json!({})).unwrap()["preferences"], after["preferences"],
            "CLI edits must persist in the same standard local preferences GUI reads (revisions are process-local)");
        drop(reopened);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn channel_creation_preserves_provider_and_name_at_dispatch() {
        let dir = std::env::temp_dir().join(format!("openless-channel-{}", uuid::Uuid::new_v4()));
        let mut host = test_host(&dir);
        let deps = openless_core::BackendDependencies {
            credential_store: Arc::new(openless_core::InMemoryCredentialStore::default()),
            ..openless_core::BackendDependencies::unsupported()
        };
        host.backend = Some(Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: dir.clone(),
                    ..openless_core::BackendConfig::for_profile(openless_linux_host::default_linux_platform_profile())
                },
                deps,
            )
            .unwrap(),
        ));
        host.runtime = Some(Arc::new(tokio::runtime::Runtime::new().unwrap()));
        for kind in ["asr", "llm"] {
            for name in ["", "My provider"] {
                let id = dispatch(
                    &host,
                    "create_channel",
                    &json!({"kind":kind,"name":name,"providerType":"custom"}),
                )
                .unwrap();
                let channels = dispatch(&host, "list_channels", &json!({"kind":kind})).unwrap();
                let item = channels
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["id"] == id)
                    .unwrap();
                assert_eq!(item["providerType"], "custom");
                assert_eq!(item["name"], name);
                assert_eq!(
                    dispatch(
                        &host,
                        "delete_channel_if_blank",
                        &json!({"kind":kind,"id":id})
                    )
                    .unwrap(),
                    json!(name.is_empty())
                );
            }
        }
        drop(host);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_actions_repair_only_eligible_entries_and_preserve_note_audio() {
        let dir = std::env::temp_dir().join(format!("openless-history-{}", uuid::Uuid::new_v4()));
        let host = test_host(&dir);
        let backend = host.backend.as_ref().unwrap();
        let mut ids = Vec::new();
        for (source, error) in [
            ("voice", Some("transcribeFailed")),
            ("voice", None),
            ("quick_note", None),
        ] {
            let id = uuid::Uuid::new_v4().to_string();
            let entry: openless_core::DictationSession = serde_json::from_value(json!({"id":id,"source":source,
                "createdAt":"2026-01-01T00:00:00Z","rawTranscript":"before","finalText":"before","mode":"raw",
                "insertStatus":"notRequested","errorCode":error,"hasAudioRecording":true})).unwrap();
            backend.append_history(entry.clone(), 0, None).unwrap();
            for wav in recording_files(&dir, &id).unwrap() {
                std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
                std::fs::write(wav.with_extension("raw.wav"), b"raw").unwrap();
                std::fs::write(
                    wav,
                    openless_core::audio::encode_dictation_wav(&[0, 0]).unwrap(),
                )
                .unwrap();
            }
            if source == "voice" {
                let result = |text: &str| openless_core::RetranscriptionResult {
                    text: text.into(),
                    duration_ms: 8,
                    asr: openless_core::AsrCallLabel::new("provider", Some("model".into())),
                };
                assert!(finish_retranscription(backend, &entry, result(" "), 25).is_err());
                let reply = finish_retranscription(backend, &entry, result("new text"), 25).unwrap();
                assert_eq!(reply["text"], "new text");
                let saved = backend
                    .list_history()
                    .unwrap()
                    .into_iter()
                    .find(|item| item.id == id)
                    .unwrap();
                if error.is_some() {
                    assert_eq!(reply["updatedEntry"], json!(saved));
                    assert_eq!(saved.final_text, "new text");
                    assert_eq!(saved.error_code, None);
                    assert_eq!(saved.asr_ms, Some(25));
                } else {
                    assert!(reply["updatedEntry"].is_null());
                    assert_eq!(saved, entry);
                }
            }
            ids.push(id);
        }
        dispatch(&host, "clear_history", &json!({})).unwrap();
        assert_eq!(backend.list_history().unwrap()[0].id, ids[2]);
        for (idx, id) in ids.iter().enumerate() {
            for wav in recording_files(&dir, id).unwrap() {
                assert_eq!(wav.exists(), idx == 2);
                assert_eq!(wav.with_extension("raw.wav").exists(), idx == 2);
            }
        }
        let play = dispatch(&host, "read_audio_recording", &json!({"sessionId":ids[2]})).unwrap();
        assert!(play
            .as_str()
            .unwrap()
            .starts_with("data:audio/wav;base64,UklGR"));
        dispatch(&host, "delete_history_entry", &json!({"id":ids[2]})).unwrap();
        for wav in recording_files(&dir, &ids[2]).unwrap() {
            assert!(!wav.exists() && !wav.with_extension("raw.wav").exists());
        }
        drop(host);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn typography_is_local_and_an_invalid_write_cannot_replace_a_saved_choice() {
        let dir = std::env::temp_dir().join(format!("openless-type-{}", uuid::Uuid::new_v4()));
        let host = test_host(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let value = json!({"version":1,"width":"wide","fonts":{"ui":"cjk","body":"serif","title":"song","code":"menlo","numbers":"mono"}});
        assert_eq!(
            dispatch(&host, "get_linux_typography", &Value::Null).unwrap(),
            Value::Null
        );
        dispatch(&host, "set_linux_typography", &json!({"typography":value})).unwrap();
        let mut bad = value.clone();
        bad["fonts"]["body"] = json!("unknown");
        assert!(dispatch(&host, "set_linux_typography", &json!({"typography":bad})).is_err());
        drop(host);
        assert_eq!(
            dispatch(&test_host(&dir), "get_linux_typography", &Value::Null).unwrap(),
            value
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn vocabulary_group_commands_match_tauri_payloads() {
        let dir = std::env::temp_dir().join(format!("openless-vocab-http-{}", uuid::Uuid::new_v4()));
        let host = test_host(&dir);
        let call = |command: &str, args: Value| dispatch(&host, command, &args).unwrap();
        assert_eq!(call("list_vocab_groups", json!({})), json!([null, []]));
        let id = "user-0123456789abcdef0123456789abcdef";
        let draft = json!({"id":id, "name":"Work", "phrases":["OpenLess"]});
        let saved = call("write_vocab_group", json!({"expected":null,"draft":draft}));
        assert_eq!(saved, draft);
        assert_eq!(call("set_active_vocab_group", json!({"id":id})), Value::Null);
        assert_eq!(call("list_vocab_groups", json!({})), json!([id, [draft]]));
        assert_eq!(call("append_vocab_phrases", json!({"groupId":id,"phrases":["OpenLess","Qt"]})), json!(1));
        // Stale optimistic updates must fail, not overwrite an import.
        let mut stale_draft = draft.clone();
        stale_draft["name"] = json!("Renamed");
        assert!(dispatch(&host, "write_vocab_group", &json!({"expected":draft,"draft":stale_draft})).is_err());
        let current = call("list_vocab_groups", json!({}))[1][0].clone();
        let mut renamed = current.clone();
        renamed["name"] = json!("Renamed");
        assert_eq!(call("write_vocab_group", json!({"expected":current,"draft":renamed})), renamed);
        assert_eq!(call("set_active_vocab_group", json!({"id":null})), Value::Null);
        assert_eq!(call("append_vocab_phrases", json!({"groupId":null,"phrases":["Default word"]})), json!(1));
        assert_eq!(call("list_vocab", json!({}))[0]["phrase"], json!("Default word"));
        // deleteVocabGroup uses precisely these existing Tauri commands.
        let mut store = call("list_vocab_presets", json!({}));
        store["custom"] = json!([]);
        call("save_vocab_presets", json!({"store":store}));
        assert_eq!(call("list_vocab_groups", json!({})), json!([null, []]));
        assert!(dispatch(&host, "append_vocab_phrases", &json!({"groupId":17,"phrases":[]})).is_err());
        assert!(dispatch(&host, "write_vocab_group", &json!({})).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn http_requires_session_auth_for_commands_and_events() {
        let dir = std::env::temp_dir().join(format!("openless-http-auth-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "public shell").unwrap();
        let root = static_assets::StaticAssets::load(&dir).unwrap();
        let host = test_host(&dir);
        let token = request_origin::SessionToken::generate();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let request = |target: &str, headers: &str, body: &str| {
            let mut client = TcpStream::connect(address).unwrap();
            let (server, _) = listener.accept().unwrap();
            write!(client, "POST {target} HTTP/1.1\r\nHost: {address}\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            handle_request(server, &root, &host, &token).unwrap();
            let mut response = String::new();
            if let Err(error) = client.read_to_string(&mut response) {
                // Early rejection deliberately leaves the untrusted body unread.
                assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
                assert!(!response.is_empty());
            }
            response
        };
        let origin = format!("Origin: http://{address}\r\n");
        let auth = format!("X-OpenLess-Token: {}\r\n", token.as_str());
        let body = r#"{"command":"list_vocab_groups"}"#;
        for path in ["/api/invoke", "/api/events", "/api/ping"] {
            for headers in ["", origin.as_str(), "Origin: https://evil.example\r\n", "X-OpenLess-Token: wrong\r\n"] {
                assert!(request(path, headers, body).starts_with("HTTP/1.1 401"));
            }
        }
        for headers in [auth.clone(), format!("{auth}{origin}")] {
            let response = request("/api/invoke", &headers, body);
            assert!(response.starts_with("HTTP/1.1 200"), "{response}");
            assert!(response.contains(r#""value":[null,[]]"#), "{response}");
            assert!(request("/api/ping", &headers, "").starts_with("HTTP/1.1 200"));
        }
        assert!(request("/api/invoke", &format!("{auth}Origin: null\r\n"), body).starts_with("HTTP/1.1 403"));
        assert!(request("/api/events", &format!("{auth}Referer: https://evil.example/\r\n"), "").starts_with("HTTP/1.1 403"));
        // Authorization passes for native SSE and EventSource query transport;
        // this fixture deliberately has no runtime, so the stream returns 503.
        assert!(request("/api/events", &auth, "").starts_with("HTTP/1.1 503"));
        assert!(request(&format!("/api/events?token={}", token.as_str()), &origin, "").starts_with("HTTP/1.1 503"));
        let public = request("/index.html", "", "");
        assert!(!public.contains(token.as_str()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn sensitive_error() -> openless_core::BackendError {
        let mut error = openless_core::BackendError::new(
            openless_core::BackendErrorCode::Provider,
            "https://user:message-secret@example.com?token=message-secret",
        );
        error.details = Some(json!({"apiKey": "details-secret"}));
        error
    }

    #[test]
    fn failure_logs_omit_free_form_errors_and_request_arguments() {
        let error = sensitive_error();
        assert_eq!(startup_failure_log(&error),
            "[linux-web] backend startup failed: stage=backend.start code=Provider");
        assert_eq!(command_failure_log(
            br#"{"command":"save_credentials","args":{"apiKey":"request-secret","text":"private text"}}"#, &error),
            "[cmd] command=save_credentials failed: code=Provider");
        for body in [
            br#"{"command":"save_credentials\nforged log token=secret"}"#.as_slice(),
            br#"{"command":"https://user:secret@example.com"}"#,
            br#"{"args":{"apiKey":"secret"}}"#,
            b"not JSON secret",
        ] {
            assert_eq!(command_failure_log(body, &error),
                "[cmd] command=<invalid> failed: code=Provider");
        }
        assert_eq!(message_command(br#"{"command":"get_cloud_sync_e2ee_status"}"#),
            "get_cloud_sync_e2ee_status");
        let oversized = serde_json::to_vec(&json!({"command": "a".repeat(97)})).unwrap();
        assert_eq!(message_command(&oversized), "<invalid>");
    }

    #[test]
    fn fresh_web_logger_creates_exportable_runtime_logs() {
        const CHILD: &str = "OPENLESS_WEB_LOG_TEST";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "http_resource_tests::fresh_web_logger_creates_exportable_runtime_logs", "--nocapture"])
                .env(CHILD, "1").env_remove("OPENLESS_LOG").env_remove("RUST_LOG").output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }
        let dir = std::env::temp_dir().join(format!("openless-web-log-{}", uuid::Uuid::new_v4()));
        initialize_logging(&dir);
        log::info!("web-runtime-log-probe");
        let error = sensitive_error();
        log::error!("{}", startup_failure_log(&error));
        log::warn!("{}", command_failure_log(br#"{"command":"save_credentials","args":{"apiKey":"request-secret"}}"#, &error));
        log::logger().flush();
        assert!(openless_linux_host::log_path(&dir).is_file());
        let destination = dir.join("export.log");
        openless_linux_host::export_error_logs(&dir, &destination).unwrap();
        let exported = std::fs::read_to_string(destination).unwrap();
        assert!(exported.contains("web-runtime-log-probe"));
        assert!(exported.contains("backend startup failed: stage=backend.start code=Provider"));
        assert!(exported.contains("command=save_credentials failed: code=Provider"));
        for secret in ["message-secret", "details-secret", "request-secret", "apiKey"] {
            assert!(!exported.contains(secret), "leaked {secret}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn oversized_unterminated_headers_and_request_lines_are_bounded() {
        // An infinite unterminated header must stop after limit + 1 bytes,
        // without waiting for EOF or allocating in proportion to peer input.
        let mut reader = BufReader::new(std::io::repeat(b'x'));
        assert_eq!(read_http_line(&mut reader).unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        let mut reader = Cursor::new(vec![b'x'; MAX_HTTP_LINE_BYTES * 8]);
        assert!(read_http_line(&mut reader).is_err());
        assert_eq!(reader.position(), (MAX_HTTP_LINE_BYTES + 1) as u64);
    }

    #[test]
    fn http_line_boundaries_and_pipelining() {
        let mut line = vec![b'x'; MAX_HTTP_LINE_BYTES - 1];
        line.extend_from_slice(b"\nNext: header\r\n");
        let mut reader = Cursor::new(line);
        assert_eq!(read_http_line(&mut reader).unwrap().unwrap().len(), MAX_HTTP_LINE_BYTES);
        assert_eq!(read_http_line(&mut reader).unwrap().as_deref(), Some("Next: header\r\n"));
        assert!(read_http_line(&mut reader).unwrap().is_none());
        assert_eq!(read_http_line(&mut Cursor::new(b"short but unfinished")).unwrap_err().kind(), std::io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn client_slots_bound_concurrent_admission_and_release() {
        let slots = Arc::new(HttpClientSlots::new(4));
        let start = Arc::new(Barrier::new(17));
        let admitted = Arc::new(Barrier::new(17));
        let threads: Vec<_> = (0..16).map(|_| {
            let (slots, start, admitted) = (slots.clone(), start.clone(), admitted.clone());
            std::thread::spawn(move || {
                start.wait();
                let slot = slots.try_acquire();
                admitted.wait(); // Keep every admitted slot alive until inspection.
                slot.is_some()
            })
        }).collect();
        start.wait();
        // Main also joins the barrier so all attempts finish before release.
        admitted.wait();
        assert_eq!(threads.into_iter().map(|thread| thread.join().unwrap() as usize).sum::<usize>(), 4);
        let held: Vec<_> = (0..4).map(|_| slots.try_acquire().unwrap()).collect();
        assert!(slots.try_acquire().is_none());
        drop(held);
        assert!(slots.try_acquire().is_some());
    }
}
