use super::{Desktop, Dialog, Page, UiPreferences};
use gpui::{Context, Window};
use openless_core::{
    ChannelKind, CredentialKey, CredentialNamespace, SecretValue, SettingsUpdateOptions,
    UserPreferences, settings::NoopSettingsRuntime,
};

impl Desktop {
    pub(super) fn item_label(&self, page: Page, id: &str) -> String {
        match page {
            Page::History | Page::QuickNote => self
                .data
                .history
                .iter()
                .find(|item| item.id == id)
                .map(|item| item.final_text.clone()),
            Page::Vocabulary => self
                .data
                .words
                .iter()
                .find(|item| item.id == id)
                .map(|item| item.phrase.clone()),
            Page::Corrections => self
                .data
                .rules
                .iter()
                .find(|item| item.id == id)
                .map(|item| format!("{} → {}", item.pattern, item.replacement)),
            _ => None,
        }
        .unwrap_or_default()
    }

    pub(super) fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        if self.page == Page::Marketplace {
            self.reload(cx);
            return;
        }
        let raw = self.input.read(cx).value().to_string();
        let text = raw.trim().to_owned();
        let secondary = self.secondary.read(cx).value().to_string();
        if text.is_empty()
            || !matches!(
                self.page,
                Page::Vocabulary | Page::Corrections | Page::Translation | Page::Ask
            )
        {
            return;
        }
        let backend = self.backend.clone();
        let page = self.page;
        let session = self
            .data
            .conversation
            .as_ref()
            .and_then(|snapshot| snapshot.session_id);
        self.clear_on_success = Some((page, raw, secondary.clone()));
        self.perform(cx, async move {
            match page {
                Page::Vocabulary => {
                    backend.add_vocabulary(text, None)?;
                }
                Page::Corrections => {
                    backend.add_correction_rule(text, secondary)?;
                }
                Page::Translation => {
                    backend.add_translation_target(text)?;
                }
                Page::Ask => {
                    backend
                        .services()
                        .qa
                        .submit_text_in_context(text, session)
                        .await?;
                }
                _ => unreachable!(),
            }
            Ok(())
        });
    }

    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        let value = self
            .dialog_field
            .as_ref()
            .unwrap()
            .read(cx)
            .value()
            .to_string();
        let backend = self.backend.clone();
        match dialog {
            Dialog::Welcome => {
                if self.preference(window, cx, |prefs| prefs.onboarding_completed = true) {
                    self.dismiss(window, cx);
                    self.navigate(Page::Services, window, cx);
                }
            }
            Dialog::Delete(page, id) => self.perform(cx, async move {
                match page {
                    Page::History | Page::QuickNote => backend.delete_history(&id)?,
                    Page::Vocabulary => backend.remove_vocabulary(&id)?,
                    Page::Corrections => backend.remove_correction_rule(&id)?,
                    _ => anyhow::bail!("Unsupported deletion"),
                }
                Ok(())
            }),
            Dialog::EditWord(id) => self.perform(cx, async move {
                backend.update_vocabulary_phrase(&id, value)?;
                Ok(())
            }),
            Dialog::EditStyle(id) => self.perform(cx, async move {
                let mut pack = backend.get_style_pack(&id)?;
                pack.prompt = value;
                backend.update_style_pack(pack)?;
                Ok(())
            }),
            Dialog::Channel(kind, id) => self.perform(cx, async move {
                anyhow::ensure!(!value.trim().is_empty(), "API key required");
                let (namespace, account) = match kind {
                    ChannelKind::Asr => (CredentialNamespace::Asr, "asr.api_key"),
                    ChannelKind::Llm => (CredentialNamespace::Llm, "ark.api_key"),
                };
                let key = CredentialKey::new(namespace, Some(id), account)?;
                backend.set_credential(key, SecretValue::new(value)).await?;
                Ok(())
            }),
        }
    }

    pub(super) fn preference(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut UiPreferences),
    ) -> bool {
        let mut candidate = self.settings.clone();
        edit(&mut candidate);
        if let Err(error) = candidate.save(&self.backend.config().data_dir) {
            self.notice = Some(error);
            cx.notify();
            return false;
        }
        if candidate.locale != self.settings.locale {
            self.catalog = crate::locale::Catalog::new(&candidate.locale);
        }
        self.settings = candidate;
        self.apply_theme(window, cx);
        true
    }

    pub(super) fn update_setting(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut UserPreferences) + Send + 'static,
    ) {
        let backend = self.backend.clone();
        self.perform(cx, async move {
            let (mut preferences, revision) = backend.settings_snapshot();
            edit(&mut preferences);
            backend.update_settings(
                preferences,
                SettingsUpdateOptions::STRICT.at_revision(revision),
                &NoopSettingsRuntime,
            )?;
            Ok(())
        });
    }
}
