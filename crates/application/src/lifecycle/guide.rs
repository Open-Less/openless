use super::*;
use openless_domain_providers::{Route, Stage};

fn context<'a>(
    startup: &'a StartupSnapshot,
    channels: &ProviderConfiguration,
    hotkey_failed: bool,
    o: &'a LaunchOptions,
) -> GuideContext<'a> {
    GuideContext {
        access: &startup.access,
        pipeline: channels.pipeline,
        configured: Route::new(channels, Stage::Recognize).is_ok(),
        hotkey_failed,
        shortcut_assigned: startup
            .preferences
            .settings
            .capture
            .shortcuts
            .iter()
            .any(|(a, _)| *a == HotkeyAction::Dictation),
        tutorial: None,
        app_version: &o.version,
    }
}
impl Lifecycle {
    pub(super) fn open(&mut self, o: &LaunchOptions) {
        self.guide_visible = matches!(
            self.guide.open(
                &context(&self.startup, &self.channels, self.hotkey_failed, o),
                true
            ),
            Presentation::Show(_)
        );
    }
    pub(super) fn adapt(&mut self, o: &LaunchOptions) {
        self.guide.adapt(&context(
            &self.startup,
            &self.channels,
            self.hotkey_failed,
            o,
        ));
    }
    pub(super) fn guide_state(&self, o: &LaunchOptions) -> GuideState {
        let action = self.guide.action(&context(
            &self.startup,
            &self.channels,
            self.hotkey_failed,
            o,
        ));
        let steps = self.guide.steps(&context(
            &self.startup,
            &self.channels,
            self.hotkey_failed,
            o,
        ));
        let done = steps
            .iter()
            .copied()
            .filter(|step| self.guide.done(*step))
            .collect();
        let service_channel = if let GuideAction::Check(service) = action {
            Route::new(
                &self.channels,
                if service == SetupService::Polish {
                    Stage::Generate
                } else {
                    Stage::Recognize
                },
            )
            .ok()
            .map(|r| r.current().id)
        } else {
            None
        };
        GuideState {
            dismissed: self.guide.dismissed(),
            service_channel,
            steps,
            done,
            step: self.guide_visible.then(|| self.guide.step()),
            name: self.guide.name().to_owned(),
            pending: self.guide.pending(),
            action,
        }
    }
    pub(super) async fn guide(
        &mut self,
        core: &Core,
        job: &Job,
        command: LifecycleCommand,
    ) -> ResultOf {
        use LifecycleCommand::*;
        let ctx = context(
            &self.startup,
            &self.channels,
            self.hotkey_failed,
            &core.options,
        );
        let prior = self.guide.checkpoint();
        let mut visible = self.guide_visible;
        match command {
            ReopenGuide => {
                self.guide.reopen();
                visible = true
            }
            DismissGuide => {
                self.guide.leave(false, &ctx);
                visible = false
            }
            SetGuideName(name) if visible => self.guide.set_name(&name),
            AdvanceOnboarding | NavigateGuide(_) if visible => {
                let movement = if let NavigateGuide(m) = command {
                    m
                } else {
                    GuideMove::Done
                };
                if movement == GuideMove::Done {
                    match self.guide.action(&ctx) {
                        GuideAction::Finish => {
                            self.guide.leave(true, &ctx);
                            visible = false;
                        }
                        GuideAction::Authorize(permission) => {
                            self.startup
                                .access
                                .request(core, permission)
                                .await
                                .map_err(Host)?;
                        }
                        GuideAction::Check(service) => {
                            let stage = if service == SetupService::Polish {
                                Stage::Generate
                            } else {
                                Stage::Recognize
                            };
                            let route = Route::new(&self.channels, stage)
                                .map_err(OperationError::Provider)?;
                            job.wait(core.probe(route.current())).await??;
                        }
                        GuideAction::Blocked => return Err(InvalidInput),
                        GuideAction::Continue => {}
                    }
                }
                let ctx = context(
                    &self.startup,
                    &self.channels,
                    self.hotkey_failed,
                    &core.options,
                );
                if visible && !self.guide.navigate(movement, &ctx) {
                    return Err(InvalidInput);
                }
            }
            _ => return Err(InvalidInput),
        }
        let mut settings = self.startup.preferences.settings.clone();
        settings.onboarding = self.guide.stage();
        let checkpoint = self.guide.checkpoint();
        if prior != checkpoint || settings != self.startup.preferences.settings {
            let result = match job.commit() {
                Ok(()) => core
                    .ports
                    .storage
                    .preferences
                    .save_guide(
                        self.startup.preferences.revision,
                        settings.clone(),
                        checkpoint,
                    )
                    .await
                    .map_err(preference),
                Err(e) => Err(e),
            };
            match result {
                Ok(revision) => {
                    self.startup.preferences = SavedPreferences { revision, settings };
                    self.plan = None
                }
                Err(e) => {
                    self.guide =
                        Guide::restore(self.startup.preferences.settings.onboarding, &prior)
                            .map_err(preference)?;
                    self.open(&core.options);
                    return Err(e);
                }
            }
        }
        if visible != self.guide_visible {
            self.guide_visible = visible;
            core.window(
                Window::Onboarding,
                if visible {
                    WindowAction::Show
                } else {
                    WindowAction::Hide
                },
            )
            .await?;
        }
        Ok(())
    }
}
