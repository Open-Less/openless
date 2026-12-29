use super::*;
use std::time::Duration;

impl Workspace {
    fn notify_sync_attention(&mut self, body: SharedString, cx: &mut Context<Self>) {
        let spec = crate::notifications::NotificationSpec::new(
            self.t("desktop.syncNeedsAttentionTitle"),
            body,
            crate::notifications::NotifKind::Sync,
        )
        .key("cloud-sync-attention")
        .decision()
        .action(crate::notifications::NotifAction::primary(
            self.t("desktop.openCloudSync"),
            std::rc::Rc::new(|s, _, cx| s.open_settings("cloudServices", "", cx)),
        ));
        self.notify(spec, cx);
    }
}

pub(super) fn can_sync(status: &SyncStatus) -> bool {
    status.mode != SyncMode::Disabled
        && status.device_id.is_some()
        && status.remote_pin.is_some()
        && matches!(
            status.state,
            SyncState::Ready | SyncState::Conflict | SyncState::Error
        )
}

pub(super) fn attention_cleared(status: &SyncStatus) -> bool {
    matches!(status.state, SyncState::Ready | SyncState::Unconfigured)
        && status.conflict_count == 0
        && status.error_code.is_none()
        && !matches!(
            status.warning_code.as_deref(),
            Some("cleanup_pending" | "session_revocation_unconfirmed")
        )
}

impl Workspace {
    pub(in crate::settings) fn cloud_on_focus(&mut self, cx: &mut Context<Self>) {
        self.refresh_preferences();
        self.refresh_cloud(cx);
        self.load_trusted_devices(cx);
    }

    pub(super) fn load_trusted_devices(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Settings
            && !self.has_dialog()
            && self.settings.section == "cloudServices"
            && self.desktop.core.sync_status().is_ok_and(|s| {
                matches!(s.state, SyncState::Ready | SyncState::Conflict)
                    && self.settings.cloud.screen(&s) == Screen::Manage
            })
        {
            self.run_sync_command(Command::Devices, cx);
        }
    }

    pub fn refresh_cloud(&mut self, cx: &mut Context<Self>) {
        self.refresh_local_recovery(cx);
        let core = self.desktop.core.clone();
        let state = &mut self.settings.cloud;
        state.epoch += 1;
        let epoch = state.epoch;
        state.market_loading = true;
        self.work(
            cx,
            async move { Ok(core.github_auth_status().await?.signed_in) },
            move |s, result, _| {
                if s.settings.cloud.epoch == epoch {
                    s.settings.cloud.market_loading = false;
                    s.settings.cloud.marketplace = result.ok();
                }
            },
        );
    }

    pub(crate) fn schedule_sync(&mut self, cx: &mut Context<Self>) {
        self.defer_sync(Duration::from_millis(900), cx);
    }

    pub(super) fn retry_sync_later(&mut self, cx: &mut Context<Self>) {
        self.defer_sync(Duration::from_secs(30), cx);
    }

    fn defer_sync(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if self.settings.cloud.created.is_some()
            || !self
                .desktop
                .core
                .sync_status()
                .is_ok_and(|s| can_sync(&s) || s.state == SyncState::Syncing)
        {
            return;
        }
        self.settings.cloud.pending_sync = Some(cx.spawn(async move |weak, cx| {
            Timer::after(delay).await;
            let _ = weak.update(cx, |s, cx| {
                if s.settings.cloud.busy || s.has_dialog() {
                    s.schedule_sync(cx);
                } else if s.desktop.core.sync_status().is_ok_and(|v| can_sync(&v)) {
                    s.run_sync_command(Command::Sync, cx);
                }
            });
        }));
    }

    pub fn sync_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        let visible = self.page == Page::Settings && self.settings.section == "cloudServices";
        match event {
            Event::PreferencesChanged(_)
            | Event::CredentialsChanged(_)
            | Event::HistoryChanged(_)
            | Event::VocabularyChanged(_)
            | Event::StylePacksChanged(_) => self.schedule_sync(cx),
            Event::SyncConflictsChanged(count) => {
                self.settings.cloud.conflicts.clear();
                if *count > 0 && !visible {
                    self.notify_sync_attention(self.t("desktop.syncConflictBody"), cx);
                } else if *count == 0
                    && self
                        .desktop
                        .core
                        .sync_status()
                        .is_ok_and(|status| attention_cleared(&status))
                {
                    self.resolve_notification("cloud-sync-attention", cx);
                }
                cx.notify();
            }
            Event::SyncStateChanged(status) => {
                if matches!(
                    status.state,
                    SyncState::Locked | SyncState::Revoked | SyncState::NeedsRecovery
                ) || status.mode == SyncMode::Disabled
                {
                    self.settings.cloud.clear_view();
                    if status.mode == SyncMode::Disabled {
                        self.settings.cloud.custom_origin = None;
                    }
                }
                if status.state != SyncState::Syncing
                    && self.settings.cloud.last_sync != status.last_synced_at
                {
                    self.settings.cloud.last_sync = status.last_synced_at;
                    if status.last_synced_at.is_some() {
                        self.desktop.platform.preferences_changed();
                        self.reload(cx);
                        self.refresh_channels(cx);
                        self.refresh_tray_devices(cx);
                        if matches!(self.page, Page::Vocab | Page::Corrections) {
                            self.refresh_vocabulary(cx);
                        }
                        if visible {
                            self.refresh_local_recovery(cx);
                        }
                    }
                }
                match status.state {
                    _ if attention_cleared(status) => {
                        self.resolve_notification("cloud-sync-attention", cx)
                    }
                    SyncState::Locked if !visible => {
                        self.notify_sync_attention(self.t("desktop.syncUnlockRequiredBody"), cx)
                    }
                    SyncState::Conflict if !visible => {
                        self.notify_sync_attention(self.t("desktop.syncConflictBody"), cx)
                    }
                    SyncState::Error | SyncState::Revoked | SyncState::NeedsRecovery
                        if !visible =>
                    {
                        self.notify_sync_attention(self.t("desktop.syncFailedBody"), cx)
                    }
                    _ => {}
                }
                cx.notify();
            }
            _ => {}
        }
    }
}
