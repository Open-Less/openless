use super::*;
use crate::desktop::components::{ButtonSize, ButtonVariant};

impl Desktop {
    pub(super) fn privacy_settings(&self, p: &UserPreferences, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let data = self
            .settings_section()
            .child(self.section_title(self.t("settings.dataStorage.title")))
            .child(
                div()
                    .pb(px(10. * s))
                    .text_size(px(12.5 * s))
                    .text_color(self.colors.ink_3)
                    .child(self.t("settings.dataStorage.desc")),
            )
            .child(self.number_control(
                "settings.recording.historyRetentionLabel",
                p.history_retention_days as i32,
                0..=3650,
                1,
                cx,
                |p, v| p.history_retention_days = v as u32,
            ))
            .child(self.number_control(
                "settings.recording.historyMaxEntriesLabel",
                p.history_max_entries.unwrap_or(200) as i32,
                5..=200,
                5,
                cx,
                |p, v| p.history_max_entries = Some(v as u32),
            ))
            .child(self.number_control(
                "settings.recording.polishContextWindowLabel",
                p.polish_context_window_minutes as i32,
                0..=120,
                1,
                cx,
                |p, v| p.polish_context_window_minutes = v as u32,
            ))
            .child(
                div()
                    .pt(px(14. * s))
                    .border_t(px(0.5))
                    .border_color(self.colors.line_soft)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8. * s))
                    .child(self.ol_button(
                        "privacy-defaults",
                        self.t("settings.recording.comboResetBtn"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            let defaults = UserPreferences::default_for_profile(
                                view.backend.platform_profile(),
                            );
                            view.update_setting(cx, move |p| {
                                p.history_max_entries = None;
                                p.history_retention_days = defaults.history_retention_days;
                                p.polish_context_window_minutes =
                                    defaults.polish_context_window_minutes;
                            });
                        },
                    ))
                    .child(self.ol_button_icon(
                        "data-dir",
                        "archive",
                        self.backend.data_dir().display().to_string(),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| cx.open_with_system(view.backend.data_dir()),
                    )),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(self.settings_section().child(self.permission_controls(cx)))
            .child(data)
            .when(
                crate::profile_copy::available(self.backend.data_dir()),
                |body| {
                    body.child(
                        self.settings_section().child(
                            self.row()
                                .flex_wrap()
                                .gap(px(8. * s))
                                .child(self.import_button(cx))
                                .child(self.import_providers_button(cx)),
                        ),
                    )
                },
            )
    }
}
