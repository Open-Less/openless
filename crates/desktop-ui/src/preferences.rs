use crate::shell::Workspace;
use crate::ui::ToastTone;
use gpui::Context;
use openless_core::settings::patch::{PreferenceEdits, PreferencePatch};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Edits {
    quit_after_save: bool,
    debounce: Option<gpui::Task<()>>,
    preferences: PreferenceEdits,
}

impl Workspace {
    pub fn saving(&self) -> bool {
        self.guide.writing
            || self.channel_dirty()
            || self.edits.preferences.has_changes()
            || self.settings.appearance.saving()
    }
    pub(crate) fn can_restart(&self) -> bool {
        if self.saving() || self.guide_open() || self.overlay.selection_active() {
            return false;
        }
        self.desktop.core.snapshot().can_restart_after_dictation()
    }
    pub(crate) fn request_restart(&mut self, cx: &mut Context<Self>) {
        if !self.can_restart() || self.has_dialog() {
            self.toast_status(self.t("desktop.updateBusy"), ToastTone::Error, cx);
            return;
        }
        cx.restart();
    }

    pub fn request_quit(&mut self, cx: &mut Context<Self>) {
        if self.guard_dialog_quit(cx) || self.guard_style_quit(cx) {
            return;
        }
        if self.before_channel_change(crate::settings::ChannelDestination::Quit, cx) {
            return;
        }
        if self.saving() {
            self.edits.quit_after_save = true;
        } else {
            cx.quit();
        }
    }
    pub fn finish_save(&self, cx: &mut Context<Self>) {
        if self.edits.quit_after_save && !self.saving() {
            cx.quit();
        }
    }
    pub fn edit(&mut self, key: &str, value: impl Into<Value>, cx: &mut Context<Self>) {
        self.edit_many([(key, value.into())], cx);
    }
    pub fn edit_many<const N: usize>(&mut self, edits: [(&str, Value); N], cx: &mut Context<Self>) {
        let patch = edits
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<BTreeMap<_, _>>();
        self.edit_patch(patch, cx);
    }
    pub(crate) fn edit_patch(&mut self, patch: PreferencePatch, cx: &mut Context<Self>) {
        match self.stage_edits(patch) {
            Ok(()) => {
                self.commit_edits(cx);
                cx.notify();
            }
            Err(e) => self.problem(e.to_string(), cx),
        }
    }

    fn stage_edits(&mut self, patch: PreferencePatch) -> Result<(), openless_core::BackendError> {
        self.prefs = self.edits.preferences.stage(
            &self.prefs,
            patch,
            self.desktop.core.platform_profile(),
        )?;
        Ok(())
    }

    pub(crate) fn slide(&mut self, key: String, value: i32, cx: &mut Context<Self>) {
        match self.stage_edits(BTreeMap::from([(key, value.into())])) {
            Ok(()) => {
                self.edits.debounce = Some(cx.spawn(async move |view, cx| {
                    gpui::Timer::after(std::time::Duration::from_millis(145)).await;
                    let _ = view.update(cx, |s, cx| s.commit_edits(cx));
                }));
                cx.notify()
            }
            Err(e) => self.toast_status(e.to_string(), ToastTone::Error, cx),
        }
    }

    pub fn refresh_preferences(&mut self) {
        let core = &self.desktop.core;
        self.prefs = self
            .edits
            .preferences
            .preview(core.get_preferences(), core.platform_profile());
    }

    fn commit_edits(&mut self, cx: &mut Context<Self>) {
        let Some(patch) = self.edits.preferences.begin_save() else {
            return;
        };
        let suspension = self.take_shortcut_suspension();
        let desktop = self.desktop.clone();
        let retry_patch = patch.clone();
        self.work(
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let outcome = desktop.core.commit_preference_patch(
                        &patch,
                        openless_core::SettingsUpdateOptions::STRICT,
                        desktop.platform.as_ref(),
                    )?;
                    desktop.platform.preferences_changed();
                    Ok(outcome)
                })
                .await?
            },
            move |s, result, cx| {
                s.edits.preferences.finish_save();
                drop(suspension);
                match result {
                    Ok(_) => s.resolve_notification("prefs-save-failed", cx),
                    Err(e) => {
                        let patch = retry_patch;
                        let spec = crate::notifications::NotificationSpec::new(
                            s.t("desktop.saveFailed"),
                            e.to_string(),
                            crate::notifications::NotifKind::Error,
                        )
                        .key("prefs-save-failed")
                        .action(
                            crate::notifications::NotifAction::primary(
                                s.t("emptyStates.tryAgain"),
                                std::rc::Rc::new(move |s, _, cx| {
                                    s.edit_patch((*patch).clone(), cx);
                                }),
                            ),
                        );
                        s.notify(spec, cx);
                    }
                }
                s.refresh_preferences();
                s.channel_settings_changed(cx);
                s.commit_edits(cx);
                s.sync_tray();
                s.finish_save(cx);
            },
        );
    }
}
