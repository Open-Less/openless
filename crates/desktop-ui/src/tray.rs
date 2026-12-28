use crate::shell::Workspace;
use gpui::Context;

#[cfg(target_os = "linux")]
impl Workspace {
    pub fn install_tray(&mut self, _: tokio::sync::mpsc::UnboundedSender<crate::HostMessage>, _: &mut Context<Self>) -> bool {
        // The Linux host owns its StatusNotifierItem independently of GPUI.
        false
    }
    pub fn tray_action(&mut self, _: &str, _: &mut Context<Self>) {}
    pub fn sync_tray(&self) {}
    pub fn refresh_tray_devices(&mut self, _: &mut Context<Self>) {}
}

#[cfg(any(windows, target_os = "macos"))]
pub(crate) use desktop::Tray;

#[cfg(any(windows, target_os = "macos", test))]
use crate::settings::microphone::{MicEmptyState, classify_mic_empty_state};
#[cfg(any(windows, target_os = "macos", test))]
use openless_core::PermissionState;

#[cfg(any(windows, target_os = "macos", test))]
#[derive(Default)]
struct TrayRefreshState {
    scanning: bool,
    scanned: bool,
    pending: bool,
    load_failed: bool,
}

#[cfg(any(windows, target_os = "macos", test))]
impl TrayRefreshState {
    fn request(&mut self, has_icon: bool) -> bool {
        if !has_icon {
            return false;
        }
        if self.scanning {
            self.pending = true;
            return false;
        }
        self.scanning = true;
        self.pending = false;
        true
    }

    fn finish(&mut self, ok: bool) -> bool {
        self.scanning = false;
        self.scanned = true;
        self.load_failed = !ok;
        std::mem::take(&mut self.pending)
    }
}

#[cfg(any(windows, target_os = "macos", test))]
fn clear_tray_devices_on_error<T>(
    devices: &mut Vec<T>,
    permission: &mut Option<PermissionState>,
) -> bool {
    let had_state = !devices.is_empty() || permission.is_some();
    devices.clear();
    *permission = None;
    had_state
}

#[cfg(any(windows, target_os = "macos", test))]
fn tray_mic_empty_key(permission: Option<PermissionState>, refresh: &TrayRefreshState) -> &'static str {
    match classify_mic_empty_state(
        permission,
        refresh.scanning,
        refresh.scanned,
        refresh.load_failed,
    ) {
        MicEmptyState::Checking => "emptyStates.noAccess.micCheckingTitle",
        MicEmptyState::Denied => "emptyStates.noAccess.micDeniedTitle",
        MicEmptyState::MissingDevice => "emptyStates.noAccess.micMissingTitle",
        MicEmptyState::Unknown => "settings.permissions.indeterminate",
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod desktop {
    use super::*;
    use crate::HostMessage;
    use openless_core::{HostAction, MicrophoneDevice};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, Submenu},
    };

    #[derive(Default)]
    pub(crate) struct Tray {
        icon: Option<TrayIcon>,
        refresh: TrayRefreshState,
        permission: Option<PermissionState>,
        devices: Vec<MicrophoneDevice>,
    }
    impl Workspace {
        pub fn install_tray(
            &mut self,
            commands: tokio::sync::mpsc::UnboundedSender<HostMessage>,
            cx: &mut Context<Self>,
        ) -> bool {
            let build = || -> anyhow::Result<TrayIcon> {
                #[cfg(target_os = "macos")]
                let bytes: &[u8] = include_bytes!("../../../shared/assets/desktop/tray-template.png");
                #[cfg(not(target_os = "macos"))]
                let bytes: &[u8] = include_bytes!("../../../shared/assets/desktop/32x32.png");
                let pixels = image::load_from_memory(bytes)?.into_rgba8();
                let (width, height) = pixels.dimensions();
                let icon = Icon::from_rgba(pixels.into_raw(), width, height)?;
                let builder = TrayIconBuilder::new()
                    .with_icon(icon)
                    .with_tooltip("OpenLess")
                    .with_menu_on_left_click(false)
                    .with_menu(Box::new(self.tray_menu()?));
                #[cfg(target_os = "macos")]
                let builder = builder.with_icon_as_template(true);
                Ok(builder.build()?)
            };
            match build() {
                Ok(icon) => self.tray.icon = Some(icon),
                Err(error) => {
                    log::warn!("Status icon: {error}");
                    return false;
                }
            }
            let sender = commands.clone();
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                let msg = match event.id.as_ref() {
                    "show" => HostMessage::Action(HostAction::ShowMain),
                    "quit" => HostMessage::Quit,
                    "settings" => HostMessage::Settings,
                    _ => HostMessage::Tray(event.id.0),
                };
                let _ = sender.send(msg);
            }));
            let sender = commands;
            TrayIconEvent::set_event_handler(Some(move |event| {
                let message = match event {
                    TrayIconEvent::Enter { .. } => HostMessage::Tray("devices".into()),
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } => HostMessage::Action(HostAction::ShowMain),
                    _ => return,
                };
                let _ = sender.send(message);
            }));
            self.refresh_tray_devices(cx);
            true
        }
        fn tray_menu(&self) -> anyhow::Result<Menu> {
            let menu = Menu::new();
            let styles = Submenu::new(self.t("desktop.trayStyle"), true);
            let mut any = false;
            for pack in self.styles.iter().filter(|p| p.enabled) {
                any = true;
                styles.append(&CheckMenuItem::with_id(
                    format!("style/{}", pack.id),
                    self.style_label(pack),
                    true,
                    self.prefs.active_style_pack_id == pack.id,
                    None,
                ))?;
            }
            if any {
                menu.append(&styles)?
            }
            menu.append(&MenuItem::with_id(
                "show",
                self.t("desktop.showMain"),
                true,
                None,
            ))?;
            let devices = Submenu::new(self.t("desktop.trayMic"), true);
            let selected = &self.prefs.microphone_device_name;
            let missing = !self.tray.devices.iter().any(|d| &d.name == selected);
            devices.append(&CheckMenuItem::with_id(
                "mic/",
                self.t("settings.recording.microphoneDefault"),
                true,
                missing,
                None,
            ))?;
            if self.tray.devices.is_empty() {
                let key = tray_mic_empty_key(self.tray.permission, &self.tray.refresh);
                devices.append(&MenuItem::with_id("mic/empty", self.t(key), false, None))?;
            }
            for device in &self.tray.devices {
                let label = if device.is_default {
                    format!(
                        "{} ({})",
                        device.name,
                        self.t("settings.recording.microphoneSystemDefault")
                    )
                } else {
                    device.name.clone()
                };
                devices.append(&CheckMenuItem::with_id(
                    format!("mic/{}", device.id),
                    label,
                    true,
                    &device.name == selected,
                    None,
                ))?;
            }
            menu.append(&devices)?;
            menu.append(&MenuItem::with_id(
                "settings",
                self.t("shell.footer.settings"),
                true,
                None,
            ))?;
            menu.append(&MenuItem::with_id(
                "quit",
                self.t("desktop.quit"),
                true,
                None,
            ))?;
            Ok(menu)
        }
        pub fn sync_tray(&self) {
            if let Some(icon) = &self.tray.icon {
                match self.tray_menu() {
                    Ok(menu) => icon.set_menu(Some(Box::new(menu))),
                    Err(error) => log::warn!("Status menu: {error}"),
                }
            }
        }
        pub fn refresh_tray_devices(&mut self, cx: &mut Context<Self>) {
            if !self.tray.refresh.request(self.tray.icon.is_some()) {
                return;
            }
            let core = self.desktop.core.clone();
            self.work(
                cx,
                async move {
                    let api = &core.services().platform;
                    let permission = api.permission_snapshot().await?.microphone;
                    if !matches!(
                        permission,
                        PermissionState::Granted | PermissionState::Unsupported
                    ) {
                        return Ok((permission, vec![]));
                    }
                    Ok((permission, api.microphone_devices().await?))
                },
                |s, result, cx| {
                    let prev_failed = s.tray.refresh.load_failed;
                    let prev_scanned = s.tray.refresh.scanned;
                    let rerun = s.tray.refresh.finish(result.is_ok());
                    match result {
                        Ok((permission, devices)) => {
                            if s.tray.devices != devices
                                || s.tray.permission != Some(permission)
                                || !prev_scanned
                                || prev_failed
                            {
                                s.tray.permission = Some(permission);
                                s.tray.devices = devices;
                                s.sync_tray();
                            }
                        }
                        Err(_) => {
                            let cleared = clear_tray_devices_on_error(
                                &mut s.tray.devices,
                                &mut s.tray.permission,
                            );
                            if cleared || !prev_failed || !prev_scanned {
                                s.sync_tray();
                            }
                        }
                    }
                    if rerun {
                        s.refresh_tray_devices(cx);
                    }
                },
            );
        }
        pub fn tray_action(&mut self, id: &str, cx: &mut Context<Self>) {
            if id == "devices" {
                self.refresh_tray_devices(cx)
            }
            if let Some(id) = id.strip_prefix("style/")
                && self.styles.iter().any(|p| p.enabled && p.id == id)
            {
                let core = self.desktop.core.clone();
                let id = id.to_owned();
                self.work(
                    cx,
                    async move { Ok(core.activate_style_pack(&id)?) },
                    |s, result, cx| {
                        if let Err(error) = result {
                            let body = crate::error_map::map_toast(
                                &s.lang,
                                crate::error_map::ErrorScope::Generic,
                                &error.to_string(),
                            );
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("desktop.trayStyle"),
                                body,
                                crate::notifications::NotifKind::Error,
                            );
                            s.notify(spec, cx);
                        }
                        s.sync_tray();
                    },
                );
            }
            if let Some(device) = id.strip_prefix("mic/") {
                let name = if device.is_empty() {
                    String::new()
                } else if let Some(found) = self.tray.devices.iter().find(|d| d.id == device) {
                    found.name.clone()
                } else {
                    self.sync_tray();
                    return;
                };
                self.edit("/microphoneDeviceName", name, cx);
                self.sync_tray()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PermissionState, TrayRefreshState, clear_tray_devices_on_error, tray_mic_empty_key,
    };

    #[test]
    fn tray_refresh_queues_requests_arriving_in_flight() {
        let mut state = TrayRefreshState::default();
        assert!(!state.request(false));
        assert!(!state.pending);
        assert!(state.request(true));
        assert!(state.scanning);
        // Concurrent device/permission events coalesce into one follow-up refresh.
        assert!(!state.request(true));
        assert!(!state.request(true));
        assert!(state.pending);
        assert!(state.finish(true));
        assert!(!state.scanning);
        assert!(state.scanned);
        assert!(!state.pending);
        // Follow-up refresh completes cleanly without looping.
        assert!(state.request(true));
        assert!(!state.finish(false));
        assert!(state.load_failed);
    }

    #[test]
    fn tray_mic_empty_key_aligns_with_microphone_settings_on_unknown_and_errors() {
        let mut state = TrayRefreshState::default();
        assert_eq!(
            tray_mic_empty_key(None, &state),
            "emptyStates.noAccess.micCheckingTitle"
        );
        state.request(true);
        assert_eq!(
            tray_mic_empty_key(None, &state),
            "emptyStates.noAccess.micCheckingTitle"
        );
        state.finish(true);
        assert_eq!(
            tray_mic_empty_key(Some(PermissionState::Unknown), &state),
            "settings.permissions.indeterminate"
        );
        assert_eq!(
            tray_mic_empty_key(Some(PermissionState::Denied), &state),
            "emptyStates.noAccess.micDeniedTitle"
        );
        assert_eq!(
            tray_mic_empty_key(Some(PermissionState::NoDevice), &state),
            "emptyStates.noAccess.micMissingTitle"
        );
        state.finish(false);
        assert_eq!(
            tray_mic_empty_key(None, &state),
            "settings.permissions.indeterminate"
        );

        // Regression: a successful non-empty scan followed by a scan failure must
        // clear stale devices and permission so tray matches microphone settings.
        let mut devices = vec!["Built-in Mic"];
        let mut permission = Some(PermissionState::Granted);
        state.request(true);
        state.finish(true);
        state.request(true);
        state.finish(false);
        assert!(clear_tray_devices_on_error(&mut devices, &mut permission));
        assert!(devices.is_empty());
        assert_eq!(permission, None);
        assert_eq!(
            tray_mic_empty_key(permission, &state),
            "settings.permissions.indeterminate"
        );
    }
}
