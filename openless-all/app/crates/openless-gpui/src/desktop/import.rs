use super::Desktop;
use super::components::{ButtonSize, ButtonVariant};
use crate::{Message, profile_copy};
use gpui::{Context, Div, ParentElement, PromptButton, PromptLevel, div};

impl Desktop {
    pub(super) fn import_button(&self, cx: &Context<Self>) -> Div {
        let dir = &self.backend.config().data_dir;
        if !profile_copy::available(dir) {
            return div();
        }
        div().child(self.ol_button_icon(
            "import-profile",
            "download",
            self.t("profileCopy.title"),
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            |view, window, cx| {
                if view.pending {
                    return;
                }
                let reply = window.prompt(
                    PromptLevel::Info,
                    &view.t("profileCopy.title"),
                    Some(&view.t("profileCopy.detail")),
                    &[
                        PromptButton::ok(view.t("profileCopy.apply")),
                        PromptButton::cancel(view.t("common.cancel")),
                    ],
                    cx,
                );
                let dir = view.backend.config().data_dir.clone();
                let sender = view.sender.clone();
                view.perform(cx, async move {
                    if reply.await? == 0 {
                        #[cfg(target_os = "macos")]
                        {
                            // Propagate Keychain access denials instead of silently restarting with 0 keys.
                            tokio::task::spawn_blocking(crate::native::import_official_credentials)
                                .await??;
                        }
                        tokio::task::spawn_blocking(move || profile_copy::stage(&dir)).await??;
                        let _ = sender.send(Message::RestartWithCopy).await;
                    }
                    Ok(())
                });
            },
        ))
    }

    pub(super) fn import_providers_button(&self, cx: &Context<Self>) -> Div {
        let dir = &self.backend.config().data_dir;
        if !cfg!(target_os = "macos") || !profile_copy::available(dir) {
            return div();
        }
        let label = if self.language() == "zh" {
            "从正式版导入服务商与密钥"
        } else {
            "Import providers from OpenLess"
        };
        div().child(self.ol_button_icon(
            "import-official-providers",
            "download",
            label,
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            |view, _, cx| {
                if view.pending {
                    return;
                }
                let backend = view.backend.clone();
                let saved_msg = if view.language() == "zh" {
                    "已从正式版导入服务商配置"
                } else {
                    "Imported providers from OpenLess"
                };
                let empty_msg = if view.language() == "zh" {
                    "未在正式版钥匙串中找到可导入的服务商配置"
                } else {
                    "No provider credentials found in OpenLess Keychain"
                };
                view.pending_toast = Some(saved_msg.to_owned());
                view.perform(cx, async move {
                    #[cfg(target_os = "macos")]
                    {
                        let count =
                            tokio::task::spawn_blocking(crate::native::import_official_credentials)
                                .await??;
                        anyhow::ensure!(count > 0, "{empty_msg}");
                        backend.refresh_and_publish_credentials().await?;
                    }
                    #[cfg(not(target_os = "macos"))]
                    let _ = (backend, empty_msg);
                    Ok(())
                });
            },
        ))
    }
}
