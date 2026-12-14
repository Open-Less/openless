use super::*;
use crate::desktop::components::SelectOption;

impl Desktop {
    pub(super) fn appearance_settings(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let prefs = self.backend.get_preferences();

        let mut theme_track = self.segmented_track();
        for theme in ["system", "light", "dark"] {
            theme_track = theme_track.child(self.segmented_option(
                theme,
                self.t(&format!("settings.theme.{theme}")),
                None,
                self.settings.theme == theme,
                false,
                cx,
                move |view, window, cx| {
                    if view.preference(window, cx, |prefs| prefs.theme = theme.into()) {
                        let mode = match theme {
                            "light" => openless_core::shared_types::ThemeMode::Light,
                            "dark" => openless_core::shared_types::ThemeMode::Dark,
                            _ => openless_core::shared_types::ThemeMode::System,
                        };
                        view.update_setting(cx, move |p| p.theme_mode = mode);
                    }
                },
            ));
        }

        let appearance_section = self
            .settings_section()
            .child(self.section_title(self.t("settings.theme.title")))
            .child(self.setting_row_2col(self.t("settings.theme.label"), None, true, theme_track))
            .child(self.setting_row_2col(
                self.t("settings.theme.activityHeatmapLabel"),
                None,
                false,
                self.ol_switch(
                    "settings.theme.activityHeatmapLabel",
                    prefs.show_overview_activity_heatmap,
                    false,
                    self.pending,
                    cx,
                    |view, next, _, cx| {
                        view.update_setting(cx, move |p| p.show_overview_activity_heatmap = next);
                    },
                ),
            ));

        let font_catalog: [(&str, String); 7] = [
            ("system", self.t("uiRefinement.native")),
            ("humanist", "Avenir Next · Aptos".into()),
            ("cjk", "PingFang · 微软雅黑".into()),
            ("serif", "New York · Georgia".into()),
            ("song", "Songti · 宋体".into()),
            ("mono", "SF Mono · Cascadia Code".into()),
            ("menlo", "Menlo · Consolas".into()),
        ];
        let current_font = self
            .settings
            .typography
            .fonts
            .get("ui")
            .map(String::as_str)
            .unwrap_or("system");
        let current_font_label = font_catalog
            .iter()
            .find(|(id, _)| *id == current_font)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| self.t("uiRefinement.native"));
        let font_options: Vec<SelectOption> = font_catalog
            .iter()
            .map(|(id, name)| SelectOption::new(*id, name.clone()))
            .collect();
        let font_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-font",
            current_font_label,
            current_font.to_owned(),
            font_options,
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |settings| {
                    for role in ["ui", "body", "title", "numbers"] {
                        settings.typography.fonts.insert(role.into(), val.clone());
                    }
                    settings.recent_fonts.retain(|v| v != &val);
                    settings.recent_fonts.insert(0, val);
                    settings.recent_fonts.truncate(5);
                });
            },
        ));

        let scale_options = [
            ("small", "90%"),
            ("medium", "100%"),
            ("large", "110%"),
        ];
        let current_scale_label = scale_options
            .iter()
            .find(|(id, _)| *id == self.settings.font_scale.as_str())
            .map(|(_, label)| (*label).to_owned())
            .unwrap_or_else(|| "100%".into());
        let scale_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-scale",
            current_scale_label,
            self.settings.font_scale.clone(),
            scale_options
                .iter()
                .map(|(id, label)| SelectOption::new(*id, *label))
                .collect(),
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |prefs| prefs.font_scale = val);
            },
        ));

        let width_options = ["narrow", "comfortable", "wide"];
        let current_width_label = self.t(&format!("uiRefinement.{}", self.settings.typography.width));
        let width_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-width",
            current_width_label,
            self.settings.typography.width.clone(),
            width_options
                .iter()
                .map(|id| SelectOption::new(*id, self.t(&format!("uiRefinement.{id}"))))
                .collect(),
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |settings| settings.typography.width = val);
            },
        ));

        let typography_section = self
            .settings_section()
            .child(self.section_title(self.t("uiRefinement.typography")))
            .child(self.setting_row_2col(
                self.t("uiRefinement.family"),
                self.t_opt("uiRefinement.fontHint").map(Into::into),
                true,
                font_picker,
            ))
            .child(self.setting_row_2col(
                self.t("uiRefinement.fontSize"),
                None,
                false,
                scale_picker,
            ))
            .child(self.setting_row_2col(
                self.t("uiRefinement.width"),
                None,
                false,
                width_picker,
            ));

        let mut locale_options = Vec::with_capacity(LANGUAGES.len() + 1);
        locale_options.push(SelectOption::new(
            "system",
            self.t("settings.language.followSystem"),
        ));
        for (code, label) in LANGUAGES {
            locale_options.push(SelectOption::new(code, label));
        }
        let current_locale_label = locale_options
            .iter()
            .find(|opt| opt.value == self.settings.locale)
            .map(|opt| opt.label.clone())
            .unwrap_or_else(|| self.t("settings.language.followSystem"));
        let locale_picker = div().w(px(280. * s)).max_w_full().child(self.ol_select(
            "appearance-locale",
            current_locale_label,
            self.settings.locale.clone(),
            locale_options,
            Corner::TopLeft,
            Some(c.surface_2),
            280.0,
            cx,
            |view, val, window, cx| {
                view.preference(window, cx, |prefs| prefs.locale = val);
            },
        ));

        let language_section = self
            .settings_section()
            .child(self.section_title(self.t("settings.language.title")))
            .child(self.setting_row_2col(
                self.t("settings.language.label"),
                None,
                true,
                locale_picker,
            ));

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8. * s))
            .child(appearance_section)
            .child(typography_section)
            .child(language_section)
    }
}
