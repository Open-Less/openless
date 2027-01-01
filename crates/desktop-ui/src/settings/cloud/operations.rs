use super::*;

impl Workspace {
    pub(crate) fn configure_official(&mut self, cx: &mut Context<Self>) {
        self.settings.cloud.epoch += 1;
        self.settings.cloud.market_loading = false;
        self.settings.cloud.marketplace = Some(true);
        self.run_sync_command(Command::Official, cx);
    }

    pub(super) fn run_sync_command(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.settings.cloud.busy || self.settings.cloud.created.is_some() {
            return;
        }
        let background = matches!(command, Command::Sync);
        let official = matches!(command, Command::Official);
        let resolving = matches!(command, Command::Resolve(..));
        let probe = matches!(command, Command::Probe(_));
        let follow_up = command.follow_up();
        let modal = (!background && self.has_dialog()).then(|| self.modal_id());
        if modal.is_some() {
            self.begin_dialog_work();
        }
        if let Command::Scopes(scopes) = &command {
            self.settings.cloud.pending_scopes = Some(scopes.clone());
        }
        self.settings.cloud.busy = true;
        self.settings.cloud.error = None;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(command.run(&core).await?) },
            move |s, result, cx| {
                s.settings.cloud.busy = false;
                s.settings.cloud.pending_scopes = None;
                let owner = modal.is_some_and(|id| s.has_dialog() && id == s.modal_id());
                match result {
                    Ok(outcome) => {
                        if owner {
                            s.confirmed(cx);
                        }
                        if (!probe && !matches!(outcome, Outcome::Restart(Some(_)))) || owner {
                            s.settings.cloud.apply(outcome);
                        }
                        if follow_up.joined {
                            s.history.clear_saved_state();
                        }
                        if follow_up.schedule_sync {
                            s.schedule_sync(cx);
                        }
                        if follow_up.refresh_devices {
                            s.load_trusted_devices(cx);
                        }
                    }
                    Err(err) => {
                        let reason = error_reason(&err);
                        if reason == "cleanup_pending" {
                            s.problem(s.t("vaultSync.cleanupPending"), cx);
                            return;
                        }
                        let official_mode = official
                            || s.desktop
                                .core
                                .sync_status()
                                .is_ok_and(|status| status.mode == SyncMode::OfficialWebDav);
                        s.settings
                            .cloud
                            .clear_stale_official_sign_in(reason, official_mode);
                        let label = if probe {
                            s.t("vaultSync.davError")
                        } else {
                            error_message(s.lang, reason)
                        };
                        if owner {
                            s.problem(label, cx);
                        } else {
                            s.settings.cloud.error = Some(label);
                        }
                        if resolving {
                            s.settings.cloud.conflicts.clear();
                            if reason == "busy"
                                && s.page == Page::Settings
                                && s.settings.section == "cloudServices"
                            {
                                s.run_sync_command(Command::Conflicts, cx);
                            }
                        }
                        if background && workflow::retryable_failure(reason) {
                            s.retry_sync_later(cx);
                        }
                    }
                }
            },
        );
        cx.notify();
    }
}
