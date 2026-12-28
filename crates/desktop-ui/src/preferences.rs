use crate::shell::Workspace;
use gpui::Context;
use openless_core::{SettingsUpdateOptions, preference_patch};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Edits {
    quit_after_save: bool,
    debounce: Option<gpui::Task<()>>,
    next: BTreeMap<String, Value>,
    writing: BTreeMap<String, Value>,
}

impl Workspace {
    pub fn saving(&self) -> bool {
        self.guide.writing
            || self.channel_dirty()
            || !self.edits.next.is_empty()
            || !self.edits.writing.is_empty()
            || self.settings.appearance.saving()
    }
    pub(crate) fn can_restart(&self) -> bool {
        if self.saving() || self.guide_open() || self.overlay.selection_active() {
            return false;
        }
        let state = self.desktop.core.snapshot();
        use openless_core::DictationPhase::*;
        matches!(state.dictation.phase, Idle | Failed | Completed | Cancelled)
            && state.processing_dictations.is_empty()
    }
    pub(crate) fn request_restart(&mut self, cx: &mut Context<Self>) {
        if !self.can_restart() || self.has_dialog() {
            self.toast(self.t("desktop.updateBusy"), true, cx);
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
    pub(crate) fn edit_patch(&mut self, patch: BTreeMap<String, Value>, cx: &mut Context<Self>) {
        let result = preference_patch::patch_preferences(
            &self.prefs,
            &patch,
            self.desktop.core.platform_profile(),
        );
        match result {
            Ok(prefs) => {
                self.prefs = prefs;
                for key in patch.keys() {
                    self.edits.next.retain(|old, _| {
                        !old.strip_prefix(key.as_str())
                            .is_some_and(|tail| tail.starts_with('/'))
                    });
                }
                self.edits.next.extend(patch);
                self.commit_edits(cx);
                cx.notify();
            }
            Err(e) => self.problem(e.to_string(), cx),
        }
    }
    pub(crate) fn slide(&mut self, key: String, value: i32, cx: &mut Context<Self>) {
        let patch = BTreeMap::from([(key, value.into())]);
        match preference_patch::patch_preferences(
            &self.prefs,
            &patch,
            self.desktop.core.platform_profile(),
        ) {
            Ok(prefs) => {
                self.prefs = prefs;
                for key in patch.keys() {
                    self.edits.next.retain(|old, _| {
                        !old.strip_prefix(key.as_str())
                            .is_some_and(|tail| tail.starts_with('/'))
                    });
                }
                self.edits.next.extend(patch);
                self.edits.debounce = Some(cx.spawn(async move |view, cx| {
                    gpui::Timer::after(std::time::Duration::from_millis(145)).await;
                    let _ = view.update(cx, |s, cx| s.commit_edits(cx));
                }));
                cx.notify()
            }
            Err(e) => self.toast(e.to_string(), true, cx),
        }
    }
    pub fn refresh_preferences(&mut self) {
        let core = &self.desktop.core;
        let mut prefs = core.get_preferences();
        for changes in [&self.edits.writing, &self.edits.next] {
            if !changes.is_empty()
                && let Ok(updated) =
                    preference_patch::patch_preferences(&prefs, changes, core.platform_profile())
            {
                prefs = updated;
            }
        }
        self.prefs = prefs;
    }
    fn commit_edits(&mut self, cx: &mut Context<Self>) {
        if !self.edits.writing.is_empty() || self.edits.next.is_empty() {
            return;
        }
        self.edits.writing = std::mem::take(&mut self.edits.next);
        let suspension = self.take_shortcut_suspension();
        let patch = self.edits.writing.clone();
        let desktop = self.desktop.clone();
        let retry_patch = patch.clone();
        self.work(
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let core = &desktop.core;
                    let outcome = preference_patch::update_fields(
                        &patch,
                        || {
                            let (prefs, rev) = core.settings_snapshot();
                            (rev, prefs)
                        },
                        |prefs, revision| {
                            core.update_settings(
                                prefs,
                                SettingsUpdateOptions::STRICT.at_revision(revision),
                                desktop.platform.as_ref(),
                            )
                        },
                        core.platform_profile(),
                    )?;
                    desktop.platform.preferences_changed();
                    Ok(outcome)
                })
                .await?
            },
            move |s, result, cx| {
                s.edits.writing.clear();
                drop(suspension);
                match result {
                    Ok(_) => s.resolve_notification("prefs-save-failed", cx),
                    Err(e) => {
                        let patch = retry_patch.clone();
                        let spec = crate::notifications::NotificationSpec::new(
                            s.t("desktop.saveFailed"),
                            e.to_string(),
                            crate::notifications::NotifKind::Error,
                        )
                        .key("prefs-save-failed")
                        .action(crate::notifications::NotifAction::primary(
                            s.t("emptyStates.tryAgain"),
                            std::rc::Rc::new(move |s, _, cx| {
                                s.edit_patch(patch.clone(), cx);
                            }),
                        ));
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
