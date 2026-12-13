use super::Desktop;
use crate::{Message, profile_copy};
use gpui::{Context, Div, PromptButton, PromptLevel, div, prelude::*};

impl Desktop {
    pub(super) fn import_button(&self, cx: &Context<Self>) -> Div {
        let dir = &self.backend.config().data_dir;
        if !profile_copy::available(dir) {
            return div();
        }
        div().child(
            self.button(
                "import-profile",
                self.t("profileCopy.title"),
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
                            tokio::task::spawn_blocking(move || profile_copy::stage(&dir))
                                .await??;
                            let _ = sender.send(Message::RestartWithCopy).await;
                        }
                        Ok(())
                    });
                },
            )
            .child(crate::assets::icon("download")),
        )
    }
}
