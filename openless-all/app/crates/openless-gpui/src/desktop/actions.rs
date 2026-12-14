use super::{Desktop, Dialog, Page, UiPreferences};
use gpui::{Context, Window};
use openless_core::{SettingsUpdateOptions, UserPreferences, settings::NoopSettingsRuntime};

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
            || !matches!(self.page, Page::Corrections | Page::Translation | Page::Ask)
        {
            return;
        }
        let backend = self.backend.clone();
        let page = self.page;
        if page == Page::Ask {
            self.submit_ask(raw, cx);
            return;
        }
        self.clear_on_success = Some((page, raw, secondary.clone()));
        self.perform(cx, async move {
            match page {
                Page::Corrections => {
                    backend.add_correction_rule(text, secondary)?;
                }
                Page::Translation => {
                    backend.add_translation_target(text)?;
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
            Dialog::Selection(id, _) => self.perform(cx, async move {
                backend
                    .services()
                    .selection
                    .confirm(id, Some(value))
                    .await?;
                Ok(())
            }),
            Dialog::Delete(page, id) => self.perform(cx, async move {
                match page {
                    Page::History | Page::QuickNote => {
                        backend.delete_history(&id)?;
                        openless_core::history_retranscription::remove_recording_files(
                            backend.data_dir(),
                            &id,
                        )?;
                    }
                    Page::Vocabulary => backend.remove_vocabulary(&id)?,
                    Page::Corrections => backend.remove_correction_rule(&id)?,
                    _ => anyhow::bail!("Unsupported deletion"),
                }
                Ok(())
            }),
            Dialog::ClearHistory => self.perform(cx, async move {
                for id in backend.clear_history_with_removed_ids()? {
                    openless_core::history_retranscription::remove_recording_files(
                        backend.data_dir(),
                        &id,
                    )?;
                }
                Ok(())
            }),
            Dialog::DeleteImage(id, sequence, _) => self.perform(cx, async move {
                backend.delete_history_reference_image(&id, sequence)?;
                Ok(())
            }),
            Dialog::Learn => self.review_learning(value, window, cx),
            Dialog::Dictionary(editor) => self.save_dictionary(editor, value, cx),
            Dialog::EditRecord(original) => {
                let changed = self.t("common.operationFailed");
                self.perform(cx, async move {
                    let current = backend
                        .list_history()?
                        .into_iter()
                        .find(|e| e.id == original.id);
                    anyhow::ensure!(
                        current.as_ref() == Some(&original) && !value.trim().is_empty(),
                        "{changed}"
                    );
                    let mut entry = original;
                    entry.final_text = value;
                    anyhow::ensure!(backend.update_history_entry(entry)?, "{changed}");
                    Ok(())
                });
            }
            Dialog::EditStyle(id) => self.perform(cx, async move {
                let mut pack = backend.get_style_pack(&id)?;
                pack.prompt = value;
                backend.update_style_pack(pack)?;
                Ok(())
            }),
            Dialog::Channel(kind, id) => self.save_channel(kind, id, value, cx),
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
        let sender = self.sender.clone();
        if let Err(error) = crate::preferences::save_background(
            &self.backend.config().data_dir,
            &candidate,
            move |error| {
                let _ = sender.try_send(crate::Message::Failure(error));
            },
        ) {
            self.notice = Some(error);
            cx.notify();
            return false;
        }
        if candidate.locale != self.settings.locale {
            self.catalog = crate::locale::Catalog::new(&candidate.locale);
            if matches!(
                self.page,
                Page::Settings | Page::Models | Page::Sync | Page::Services
            ) {
                let hint = self.t("modal.searchPlaceholder");
                self.input
                    .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
            }
            #[cfg(target_os = "macos")]
            crate::app_menu::update(&self.catalog, cx);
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
            let options = SettingsUpdateOptions::STRICT.at_revision(revision);
            let proxy = preferences.use_system_proxy;
            #[cfg(target_os = "linux")]
            if openless_linux_host::fcitx5_available() {
                let runtime = openless_linux_host::LinuxSettingsRuntime::hotkeys_only();
                backend.update_settings(preferences, options, &runtime)?;
            } else {
                backend.update_settings(preferences, options, &NoopSettingsRuntime)?;
            }
            #[cfg(not(target_os = "linux"))]
            backend.update_settings(preferences, options, &NoopSettingsRuntime)?;
            openless_core::net::set_use_system_proxy(proxy);
            Ok(())
        });
    }
}
