use super::*;
use std::collections::HashSet;

pub(super) struct WindowState {
    pub(super) should_be_open: bool,
    pub(super) error: Option<String>,
    pub(super) focus_requested: bool,
    pub(super) child: Option<std::process::Child>,
    pub(super) spawned_at: Option<std::time::Instant>,
    pub(super) last_snapshot_fingerprint: Option<u64>,
    pub(super) last_snapshot_at: std::time::Instant,
}

impl WindowState {
    pub(super) fn new(should_be_open: bool) -> Self {
        Self {
            should_be_open,
            error: None,
            focus_requested: should_be_open,
            child: None,
            spawned_at: None,
            last_snapshot_fingerprint: None,
            last_snapshot_at: std::time::Instant::now(),
        }
    }
}

impl Drop for WindowState {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

pub(super) const MAIN_WINDOW_MIN_INNER_SIZE: egui::Vec2 = egui::vec2(960.0, 640.0);

pub(super) const MAIN_MSAA_SAMPLES: u16 = 4;

pub(super) const MAIN_WINDOW_INNER_SIZE: [f32; 2] = [1300.0, 835.0];

pub(super) const SNAPSHOT_SOFT_LIMIT: usize = 12 * 1024 * 1024;

/// Reads `OPENLESS_UI_SNAPSHOT_LIMIT` in bytes, defaulting to `SNAPSHOT_SOFT_LIMIT`.
fn snapshot_soft_limit() -> usize {
    std::env::var("OPENLESS_UI_SNAPSHOT_LIMIT")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(SNAPSHOT_SOFT_LIMIT)
}

pub(super) const FIRST_PAGE_LADDER: [usize; 5] = [200, 100, 40, 10, 0];

/// 把某个集合的第一页缩到 `keep` 条。返回是否真的裁了。
fn trim_page<T>(list: &mut Vec<T>, keep: usize) -> bool {
    if list.len() <= keep {
        return false;
    }
    list.truncate(keep);
    true
}

/// Computes an FNV-1a 64-bit fingerprint of the serialized view-model payload.
pub(super) fn snapshot_fingerprint(payload: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in payload {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl OpenLessEguiApp {
    /// Host tick (every 50ms): drains native events, tray commands, update checks, and heartbeats.
    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        self.drain_tray(ctx);
        self.log_pump_heartbeat(ctx);
    }

    pub(super) fn request_main_window(&mut self) {
        self.window.should_be_open = true;
        self.window.focus_requested = true;
    }

    pub(super) fn focus_main_window(&mut self, bridge: &mut UiBridgeHost) {
        if self.window.focus_requested && bridge.is_connected() {
            bridge.send(HostToWindow::FocusMain);
            self.window.focus_requested = false;
            log::info!("[ui-host] focus request delivered; compositor decides activation");
        }
    }

    /// UI 窗口进程是否还活着（顺带回收已经退出的子进程）。
    pub(super) fn ui_window_alive(&mut self) -> bool {
        let Some(child) = self.window.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                if !status.success() {
                    self.window.error = Some(format!("UI window process failed: {status}"));
                }
                log::info!("[ui-host] UI window process exited ({status}); host keeps running");
                self.window.child = None;
                false
            }
            Err(error) => {
                self.window.error = Some(format!("UI window process wait failed: {error}"));
                log::warn!("[ui-host] UI window process wait failed: {error}");
                self.window.child = None;
                false
            }
        }
    }

    pub(super) fn spawn_ui_window(&mut self, socket: &std::path::Path) -> Result<(), String> {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut command = std::process::Command::new(executable);
        command
            .arg(UI_CLIENT_FLAG)
            .arg(UI_SOCKET_FLAG)
            .arg(socket)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit());
        let child = command.spawn().map_err(|error| error.to_string())?;
        log::info!(
            "[ui-host] spawned UI window process pid={} socket={}",
            child.id(),
            socket.display()
        );
        self.window.child = Some(child);
        self.window.spawned_at = Some(std::time::Instant::now());
        Ok(())
    }

    pub(super) fn should_spawn_ui_window(&mut self) -> bool {
        let alive = self.ui_window_alive();
        if !self.window.should_be_open || alive || self.window.error.is_some() {
            return false;
        }
        if let Some(spawned_at) = self.window.spawned_at {
            if spawned_at.elapsed() < Duration::from_millis(800) {
                return false;
            }
        }
        true
    }

    /// Processes messages and disconnect events from the UI child process.
    pub(super) fn apply_window_messages(
        &mut self,
        messages: Vec<WindowToHost>,
        tray_available: bool,
    ) {
        for message in messages {
            match message {
                WindowToHost::Hello { version } => {
                    if version != UI_BRIDGE_VERSION {
                        log::warn!(
                                "[ui-host] UI window speaks protocol {version}, host speaks {UI_BRIDGE_VERSION}"
                            );
                    } else {
                        log::info!("[ui-host] UI window handshake ok (protocol {version})");
                    }
                    self.hotkeys_sent = None;
                    self.window.last_snapshot_fingerprint = None;
                }
                WindowToHost::Action { sequence, action } => {
                    log::debug!("[ui-host] UI action #{sequence}: {action:?}");
                    self.pending_ui_actions.push(*action);
                }
                WindowToHost::Hotkey { sequence, edge } => {
                    log::debug!("[hotkey] local edge from the UI window #{sequence}: {edge:?}");
                    self.pending_local_hotkeys
                        .push((std::time::Instant::now(), edge));
                }
                WindowToHost::Ping { sequence } => {
                    self.pending_ui_pongs.push(sequence);
                }
                WindowToHost::Bye => {
                    log::info!("[ui-host] UI window said goodbye; host keeps running");
                    self.window.should_be_open = false;
                }
            }
        }
        if !self.window.should_be_open && !tray_available {
            log::info!("[ui-host] no tray to reopen the window; exiting with it");
            self.exit_requested = true;
        }
    }

    /// 把当前视图模型发给 UI 进程：内容变过、或距上次超过 2s（保活）才发。
    pub(super) fn publish_view_model(&mut self, bridge: &mut UiBridgeHost) {
        if !bridge.is_connected() {
            self.window.last_snapshot_fingerprint = None;
            return;
        }
        let Some(payload) = encode_view_model(
            &mut self.frontend_vm,
            snapshot_soft_limit(),
            &FIRST_PAGE_LADDER,
        ) else {
            log::warn!("[ui-host] view model serialization failed");
            return;
        };
        let fingerprint = snapshot_fingerprint(&payload);
        let keepalive = self.window.last_snapshot_at.elapsed() >= Duration::from_secs(2);
        if Some(fingerprint) == self.window.last_snapshot_fingerprint && !keepalive {
            return;
        }
        self.window.last_snapshot_fingerprint = Some(fingerprint);
        self.window.last_snapshot_at = std::time::Instant::now();
        bridge.send_snapshot_encoded(&payload);
    }
}

/// Serializes the view model, trimming collection first pages via `ladder` to fit `soft_limit`.
fn encode_view_model(
    view_model: &mut FrontendViewModel,
    soft_limit: usize,
    ladder: &[usize],
) -> Option<Vec<u8>> {
    let mut payload = serde_json::to_vec(view_model).ok()?;
    if payload.len() <= soft_limit {
        return Some(payload);
    }
    for keep in ladder.iter().copied() {
        let mut trimmed = trim_page(&mut view_model.history_entries, keep);
        trimmed |= trim_page(&mut view_model.vocab_entries, keep);
        trimmed |= trim_page(&mut view_model.vocab_rules, keep);
        trimmed |= trim_page(&mut view_model.marketplace_packs, keep);
        trimmed |= trim_page(&mut view_model.style_packs, keep);
        if !trimmed {
            continue;
        }
        if view_model.history_selected >= view_model.history_entries.len() {
            view_model.history_selected = 0;
        }
        log::warn!(
            "[ui-host] snapshot is over {soft_limit} bytes; first pages cut to {keep} entries"
        );
        payload = serde_json::to_vec(view_model).ok()?;
        if payload.len() <= soft_limit {
            return Some(payload);
        }
    }
    Some(payload)
}

pub(super) fn vulkan_options(mut options: eframe::NativeOptions) -> eframe::NativeOptions {
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = eframe::egui_wgpu::wgpu::Backends::VULKAN;
        setup.device_descriptor =
            std::sync::Arc::new(|_adapter| openless_linux_egui::wgpu_device::device_descriptor());
    }
    options
}

pub(super) fn run_ui_client(socket: std::path::PathBuf) -> Result<(), String> {
    if let Ok(data_dir) = openless_data_dir() {
        if let Err(error) = openless_linux_egui::init_file_logger(&data_dir) {
            eprintln!("OpenLess UI window logger unavailable: {error}");
        }
    }
    let client = UiBridgeClient::connect(&socket)?;
    log::info!(
        "[ui-client] connected to the host bridge at {}",
        socket.display()
    );
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OpenLess")
            .with_inner_size(MAIN_WINDOW_INNER_SIZE)
            .with_min_inner_size(MAIN_WINDOW_MIN_INNER_SIZE)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(true)
            .with_visible(true),
        renderer: eframe::Renderer::Wgpu,
        multisampling: MAIN_MSAA_SAMPLES,
        ..Default::default()
    };
    let options = vulkan_options(options);
    eframe::run_native(
        "OpenLess",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx, openless_linux_egui::typography::load().font);
            cc.egui_ctx
                .set_zoom_factor(openless_linux_egui::typography::load().scale.factor());
            if let Some(state) = cc.wgpu_render_state.as_ref() {
                crate::ui::frontend::siri_wgpu::install_wgpu(state, MAIN_MSAA_SAMPLES.into());
            }
            Ok(Box::new(UiClientApp::new(
                client,
                cc.wgpu_render_state.as_ref(),
            )))
        }),
    )
    .map_err(|error| error.to_string())
}

/// Enables pointer and action logging in the UI process when `OPENLESS_UI_DEBUG=1`.
pub(super) fn ui_debug_enabled() -> bool {
    std::env::var("OPENLESS_UI_DEBUG").is_ok_and(|value| value == "1")
}

pub(super) fn snapshot_supersedes(last_sequence: u64, sequence: u64) -> bool {
    sequence > last_sequence
}

/// Three-way merges `incoming` over `base`, preserving unmodified local edits in `local`.
pub(super) fn merge_local_edits(
    local: &serde_json::Value,
    base: &serde_json::Value,
    incoming: &serde_json::Value,
) -> serde_json::Value {
    if let serde_json::Value::Object(incoming_fields) = incoming {
        let mut merged = serde_json::Map::new();
        for (key, incoming_value) in incoming_fields {
            let base_value = base.get(key).unwrap_or(&serde_json::Value::Null);
            let value = match local.get(key) {
                Some(local_value) => merge_local_edits(local_value, base_value, incoming_value),
                None => incoming_value.clone(),
            };
            merged.insert(key.clone(), value);
        }
        serde_json::Value::Object(merged)
    } else if incoming == base {
        local.clone()
    } else {
        incoming.clone()
    }
}

/// UI 进程侧的 eframe 应用：收快照 → 渲染 → 把动作发回宿主。
pub(super) struct UiClientApp {
    client: UiBridgeClient,
    connecting_since: std::time::Instant,
    connection_error: Option<String>,
    pub(super) view_model: FrontendViewModel,
    last_sequence: u64,
    applied_typography: Option<openless_linux_egui::typography::Typography>,
    last_adopted: Option<serde_json::Value>,
    action_sequence: u64,
    ping_sequence: u64,
    ping_sent_at: Option<std::time::Instant>,
    last_ping_at: std::time::Instant,
    latency_samples: Vec<u128>,
    exited: bool,
    hotkeys: Option<openless_core::HotkeyRuntimeTarget>,
    hotkey_matcher: crate::ui::local_hotkeys::LocalHotkeyMatcher,
    hotkey_sequence: u64,
    pending_collection_pages: HashSet<(frontend::paging::Collection, usize)>,
    backdrop: Option<crate::ui::backdrop::BackdropBlur>,
}

impl UiClientApp {
    pub(super) fn new(
        client: UiBridgeClient,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
    ) -> Self {
        let mut view_model = FrontendViewModel {
            typography: openless_linux_egui::typography::load(),
            ..Default::default()
        };
        view_model.settings_open |= openless_linux_egui::frame_stats::settings_open_on_start();
        Self {
            client,
            connecting_since: std::time::Instant::now(),
            connection_error: None,
            backdrop: render_state.map(|state| {
                crate::ui::backdrop::BackdropBlur::new(state, MAIN_MSAA_SAMPLES.into())
            }),
            view_model,
            last_sequence: 0,
            applied_typography: None,
            last_adopted: None,
            action_sequence: 0,
            ping_sequence: 0,
            ping_sent_at: None,
            last_ping_at: std::time::Instant::now(),
            latency_samples: Vec::new(),
            exited: false,
            hotkeys: None,
            hotkey_matcher: crate::ui::local_hotkeys::LocalHotkeyMatcher::default(),
            hotkey_sequence: 0,
            pending_collection_pages: HashSet::new(),
        }
    }

    fn adopt_latest_snapshot(&mut self) {
        while let Some((sequence, view_model)) = self.client.take_snapshot() {
            if snapshot_supersedes(self.last_sequence, sequence) {
                self.adopt_snapshot(sequence, *view_model);
            } else {
                log::debug!("[ui-client] dropped stale snapshot #{sequence}");
            }
        }
    }

    pub(super) fn adopt_snapshot(&mut self, sequence: u64, incoming: FrontendViewModel) {
        self.last_sequence = sequence;
        let incoming_json = serde_json::to_value(&incoming).ok();
        let adopted = match (&self.last_adopted, &incoming_json) {
            (Some(base), Some(incoming_json)) => serde_json::to_value(&self.view_model)
                .ok()
                .and_then(|local| {
                    serde_json::from_value(merge_local_edits(&local, base, incoming_json)).ok()
                })
                .unwrap_or(incoming),
            _ => incoming,
        };
        self.view_model = adopted;
        self.last_adopted = incoming_json;
    }

    fn apply_typography(&mut self, ctx: &egui::Context) {
        let typography = self.view_model.typography;
        if self
            .applied_typography
            .is_none_or(|previous| previous.font != typography.font)
        {
            theme::install(ctx, typography.font);
        }
        if self
            .applied_typography
            .is_none_or(|previous| previous.scale != typography.scale)
        {
            ctx.set_zoom_factor(typography.scale.factor());
        }
        self.applied_typography = Some(typography);
    }

    /// Drains host messages and adopts the latest snapshot, exiting on `Shutdown` or disconnect.
    pub(super) fn drain_host(&mut self, ctx: &egui::Context) {
        self.adopt_latest_snapshot();
        loop {
            match self.client.try_recv() {
                Ok(HostToWindow::Ready { version }) => {
                    log::info!("[ui-client] host ready (protocol {version})");
                }
                Ok(HostToWindow::FocusMain) => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Ok(HostToWindow::Rejected { reason }) => {
                    self.connection_error = Some(reason);
                    self.client.shutdown();
                    break;
                }
                Ok(HostToWindow::Hotkeys { bindings, .. }) => {
                    log::info!("[ui-client] local hotkey bindings received");
                    self.hotkeys = Some(*bindings);
                }
                Ok(HostToWindow::CollectionPage {
                    collection,
                    offset,
                    total,
                    items,
                    ..
                }) => {
                    self.pending_collection_pages.remove(&(collection, offset));
                    if self
                        .view_model
                        .apply_page(collection, offset, total, *items)
                    {
                        log::debug!(
                            "[ui-client] {} page at {offset} applied ({} loaded)",
                            collection.tag(),
                            collection.loaded(&self.view_model)
                        );
                    }
                }
                Ok(HostToWindow::Snapshot {
                    sequence,
                    view_model,
                }) => {
                    if snapshot_supersedes(self.last_sequence, sequence) {
                        self.adopt_snapshot(sequence, *view_model);
                    }
                }
                Ok(HostToWindow::Pong { sequence }) => {
                    if let Some(sent_at) = self.ping_sent_at.take() {
                        let rtt = sent_at.elapsed().as_millis();
                        self.latency_samples.push(rtt);
                        if self.latency_samples.len() >= 20 {
                            let count = self.latency_samples.len();
                            let max = self.latency_samples.iter().copied().max().unwrap_or(0);
                            let sum: u128 = self.latency_samples.iter().sum();
                            log::debug!(
                                    "[ui-client] ipc round-trip avg={}ms max={max}ms over {count} probes (last #{sequence})",
                                    sum / count as u128
                                );
                            self.latency_samples.clear();
                        }
                    }
                }
                Ok(HostToWindow::Shutdown) => {
                    log::info!("[ui-client] host asked to shut down; closing the window");
                    self.exited = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    log::warn!("[ui-client] host connection lost; closing the window");
                    self.exited = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    break;
                }
            }
        }
    }

    /// Polls `InputState` for local hotkeys and sends edges to the host (skipped while recording shortcuts).
    pub(super) fn poll_local_hotkeys(&mut self, ctx: &egui::Context) {
        let Some(bindings) = self.hotkeys.as_ref() else {
            return;
        };
        if self.view_model.shortcut_recording.is_some() {
            return;
        }
        let Some(edge) = self.hotkey_matcher.poll(ctx, bindings) else {
            return;
        };
        self.hotkey_sequence += 1;
        if let Err(error) = self.client.send(WindowToHost::Hotkey {
            sequence: self.hotkey_sequence,
            edge,
        }) {
            log::warn!("[ui-client] cannot forward a local hotkey to the host: {error}");
        }
    }

    pub(super) fn ping_if_due(&mut self) {
        if self.last_ping_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_ping_at = std::time::Instant::now();
        self.ping_sequence += 1;
        self.ping_sent_at = Some(std::time::Instant::now());
        let _ = self.client.send(WindowToHost::Ping {
            sequence: self.ping_sequence,
        });
    }

    pub(super) fn request_exit(&mut self, ctx: &egui::Context, reason: &str) {
        if self.exited {
            return;
        }
        log::info!("[ui-client] {reason}: exiting the window process (host keeps running)");
        self.exited = true;
        let _ = self.client.send(WindowToHost::Bye);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(super) fn dispatch(
        &mut self,
        actions: Vec<frontend::view_model::FrontendAction>,
        ctx: &egui::Context,
    ) {
        for action in actions {
            match action {
                frontend::view_model::FrontendAction::WindowClose => {
                    self.request_exit(ctx, "close button");
                }
                frontend::view_model::FrontendAction::WindowMinimize => {
                    self.request_exit(ctx, "minimize button");
                }
                frontend::view_model::FrontendAction::WindowMaximize => {
                    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                other => {
                    if let frontend::view_model::FrontendAction::LoadMore { collection, offset } =
                        &other
                    {
                        if !self.pending_collection_pages.insert((*collection, *offset)) {
                            continue;
                        }
                    }
                    self.action_sequence += 1;
                    if let Err(error) = self.client.send(WindowToHost::Action {
                        sequence: self.action_sequence,
                        action: Box::new(other),
                    }) {
                        log::warn!("[ui-client] cannot forward action to the host: {error}");
                    }
                }
            }
        }
    }
}

impl Drop for UiClientApp {
    fn drop(&mut self) {
        let _ = self.client.send(WindowToHost::Bye);
        self.client.shutdown();
    }
}

impl eframe::App for UiClientApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Color32::TRANSPARENT.to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        frontend::layout::route_pointer_before_pass(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        openless_linux_egui::frame_stats::tick("ui-client");
        let ctx = ui.ctx().clone();
        if self.connection_error.is_none() {
            self.drain_host(&ctx);
        }
        self.apply_typography(&ctx);
        if openless_linux_egui::frame_stats::settings_open_on_start() {
            self.view_model.settings_open = true;
        }
        if !self.client.is_ready() || self.connection_error.is_some() {
            if self.connection_error.is_none()
                && self.connecting_since.elapsed() >= bridge::UI_CLIENT_CONNECT_TIMEOUT
            {
                self.connection_error =
                    Some("UI handshake timed out; restart the complete application".into());
                self.client.shutdown();
            }
            ui.label(
                self.connection_error
                    .as_deref()
                    .unwrap_or_else(|| tr_l10n(self.view_model.lang, "startup.connecting")),
            );
            if ui
                .button(tr_l10n(self.view_model.lang, "common.close"))
                .clicked()
            {
                self.request_exit(&ctx, "connection dialog close");
            }
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        self.poll_local_hotkeys(&ctx);
        theme::apply_visuals(&ctx, self.view_model.theme_mode);
        if ctx.input(|input| input.viewport().close_requested()) {
            self.request_exit(&ctx, "window manager close request");
        }
        if self.exited {
            return;
        }
        if ui_debug_enabled() {
            let (pointer, clicked) =
                ctx.input(|input| (input.pointer.interact_pos(), input.pointer.any_click()));
            if clicked {
                log::info!("[ui-client] pointer click at {pointer:?}");
            }
        }
        {
            let open = self.view_model.settings_open
                || self.view_model.style_editor_open
                || self.view_model.marketplace_selected.is_some()
                || self.view_model.marketplace_mine_open
                || self.view_model.marketplace_upload_open
                || self.view_model.marketplace_confirm_withdraw.is_some()
                || self.view_model.history_confirm.is_some()
                || (self.view_model.active_page == frontend::view_model::Page::Vocab
                    && frontend::vocab::new_word_overlay_open(&ctx));
            let texture = self
                .backdrop
                .as_mut()
                .and_then(|backdrop| backdrop.prepare(&ctx, open));
            crate::ui::backdrop::publish(&ctx, texture);
        }
        let mut actions = Vec::new();
        frontend::render(&ctx, &mut self.view_model, &mut actions);
        let modal_open = self.view_model.settings_open
            || self.view_model.style_editor_open
            || self.view_model.marketplace_selected.is_some()
            || self.view_model.marketplace_mine_open
            || self.view_model.marketplace_upload_open
            || self.view_model.marketplace_confirm_withdraw.is_some()
            || self.view_model.history_confirm.is_some()
            || (self.view_model.active_page == frontend::view_model::Page::Vocab
                && frontend::vocab::new_word_overlay_open(&ctx));
        if modal_open {
            if let Some(backdrop) = self.backdrop.as_mut() {
                backdrop.render_page(&ctx);
            }
        }
        if ui_debug_enabled() && !actions.is_empty() {
            log::debug!("[ui-client] actions from the renderer: {actions:?}");
        }
        self.dispatch(actions, &ctx);
        self.ping_if_due();
        let repaint_ms = if self.view_model.shortcut_recording.is_some() {
            12
        } else {
            30
        };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::frontend::view_model::{FrontendViewModel, HistoryEntry, VocabEntry};

    fn fake_entry(index: usize) -> HistoryEntry {
        HistoryEntry {
            id: format!("entry-{index}"),
            raw_transcript: "transcript ".repeat(300),
            final_text: "polished draft ".repeat(300),
            ..Default::default()
        }
    }

    fn view_model_with(entries: usize) -> FrontendViewModel {
        FrontendViewModel {
            history_entries: (0..entries).map(fake_entry).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_snapshot_that_fits_is_sent_whole() {
        let mut view_model = view_model_with(4);
        let payload = encode_view_model(&mut view_model, usize::MAX, &FIRST_PAGE_LADDER).unwrap();
        assert_eq!(
            view_model.history_entries.len(),
            4,
            "nothing may be dropped"
        );
        assert!(!payload.is_empty());
    }

    #[test]
    fn an_oversized_snapshot_cuts_the_first_pages_but_keeps_the_totals() {
        let empty = serde_json::to_vec(&FrontendViewModel::default())
            .unwrap()
            .len();
        let one_entry = serde_json::to_vec(&fake_entry(0)).unwrap().len();
        let soft_limit = empty + one_entry * 8;
        let mut view_model = view_model_with(30);
        view_model.history_list_total = 30;
        view_model.history_selected = 29;

        let payload = encode_view_model(&mut view_model, soft_limit, &[25, 5, 0]).unwrap();

        assert!(
            payload.len() <= soft_limit,
            "a cut snapshot must fit the soft limit"
        );
        assert_eq!(
            view_model.history_entries.len(),
            5,
            "the first ladder step that fits wins"
        );
        assert_eq!(view_model.history_list_total, 30);
        assert_eq!(view_model.history_entries[0].id, "entry-0");
        assert_eq!(view_model.history_entries[4].id, "entry-4");
        assert_eq!(view_model.history_selected, 0);
    }

    #[test]
    fn every_collection_shares_the_same_ladder_step() {
        let mut view_model = view_model_with(30);
        view_model.vocab_entries = (0..30)
            .map(|index| VocabEntry {
                phrase: "x".repeat(2_000),
                hits: index,
                enabled: true,
                learned: false,
            })
            .collect();
        view_model.vocab_total = 30;
        let empty = serde_json::to_vec(&FrontendViewModel::default())
            .unwrap()
            .len();
        let soft_limit = empty + 80_000;

        let payload = encode_view_model(&mut view_model, soft_limit, &[25, 5, 0]).unwrap();

        assert!(payload.len() <= soft_limit);
        assert_eq!(view_model.history_entries.len(), 5);
        assert_eq!(view_model.vocab_entries.len(), 5);
        assert_eq!(view_model.history_list_total, 0);
        assert_eq!(view_model.vocab_total, 30);
    }

    #[test]
    fn an_exactly_full_first_page_continues_past_the_unchanged_first_step() {
        let mut view_model = view_model_with(200);
        for entry in &mut view_model.history_entries {
            entry.final_text = "x".repeat(100 * 1024);
        }
        view_model.history_list_total = 1_000;
        assert!(serde_json::to_vec(&view_model).unwrap().len() >= 20 * 1024 * 1024);

        let payload =
            encode_view_model(&mut view_model, SNAPSHOT_SOFT_LIMIT, &FIRST_PAGE_LADDER).unwrap();
        assert!(payload.len() <= SNAPSHOT_SOFT_LIMIT);
        assert_eq!(view_model.history_entries.len(), 100);
        let received: FrontendViewModel = serde_json::from_slice(&payload).unwrap();
        assert_eq!(received.history_entries.len(), 100);
        assert_eq!(received.history_list_total, 1_000);
        assert_eq!(received.history_entries[0].id, "entry-0");
        assert_eq!(received.history_entries[99].id, "entry-99");
    }

    #[test]
    fn a_short_first_page_skips_unchanged_steps_until_it_fits() {
        let mut view_model = view_model_with(20);
        for entry in &mut view_model.history_entries {
            entry.final_text = "x".repeat(1024 * 1024);
        }
        view_model.history_list_total = 700;

        let payload =
            encode_view_model(&mut view_model, SNAPSHOT_SOFT_LIMIT, &FIRST_PAGE_LADDER).unwrap();
        assert!(payload.len() <= SNAPSHOT_SOFT_LIMIT);
        assert_eq!(view_model.history_entries.len(), 10);
        let received: FrontendViewModel = serde_json::from_slice(&payload).unwrap();
        assert_eq!(received.history_entries.len(), 10);
        assert_eq!(received.history_list_total, 700);
    }

    #[test]
    fn one_huge_entry_reaches_the_empty_page_step_without_losing_totals() {
        let mut view_model = view_model_with(1);
        view_model.history_entries[0].final_text = "x".repeat(20 * 1024 * 1024);
        view_model.history_list_total = 700;
        view_model.vocab_total = 800;
        view_model.correction_rule_total = 900;
        view_model.marketplace_total = 1_000;
        view_model.style_pack_total = 1_100;

        let payload =
            encode_view_model(&mut view_model, SNAPSHOT_SOFT_LIMIT, &FIRST_PAGE_LADDER).unwrap();
        assert!(payload.len() <= SNAPSHOT_SOFT_LIMIT);
        let received: FrontendViewModel = serde_json::from_slice(&payload).unwrap();
        assert!(received.history_entries.is_empty());
        assert_eq!(received.history_list_total, 700);
        assert_eq!(received.vocab_total, 800);
        assert_eq!(received.correction_rule_total, 900);
        assert_eq!(received.marketplace_total, 1_000);
        assert_eq!(received.style_pack_total, 1_100);
    }

    #[test]
    fn adopted_typography_updates_the_real_ui_context_even_with_a_save_error() {
        use openless_linux_egui::typography::{FontScale, Typography};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ui.sock");
        let mut host = UiBridgeHost::bind(path.clone()).unwrap();
        let client = UiBridgeClient::connect(&path).unwrap();
        host.accept_pending();
        let mut app = UiClientApp::new(client, None);
        app.applied_typography = Some(Typography::default());
        let ctx = egui::Context::default();

        for (sequence, scale) in [(1, FontScale::Large), (2, FontScale::Small)] {
            let typography = Typography {
                scale,
                ..Default::default()
            };
            app.adopt_snapshot(
                sequence,
                FrontendViewModel {
                    typography,
                    settings_save_error: Some("Local save failed".into()),
                    ..Default::default()
                },
            );
            app.apply_typography(&ctx);
            ctx.run_ui(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            assert_eq!(ctx.zoom_factor(), scale.factor());
            assert_eq!(app.applied_typography, Some(typography));
            assert_eq!(
                app.view_model.settings_save_error.as_deref(),
                Some("Local save failed")
            );
        }
    }
}
