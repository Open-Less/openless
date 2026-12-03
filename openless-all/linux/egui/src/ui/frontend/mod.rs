mod audio_dsp;
pub mod capsule_motion;
pub mod cloud_sync;
pub mod corrections;
pub mod format;
pub mod history;
pub mod icons;
pub mod layout;
pub mod marketplace;
pub mod overview;
pub mod pages;
pub mod paging;
pub mod popups;
pub mod selection_ask;
pub mod settings;
mod transcript_motion;
pub use openless_linux_egui::siri_wgpu;
pub mod style;
pub mod translation;
pub mod view_model;
pub mod vocab;

use eframe::egui;
use openless_linux_egui::tr_l10n;
use view_model::{FrontendAction, FrontendViewModel, Page};

pub use super::theme;

/// Render the complete egui frontend for one frame from `vm` and collect `actions`.
pub fn render(ctx: &egui::Context, vm: &mut FrontendViewModel, actions: &mut Vec<FrontendAction>) {
    layout::paint_window_background(ctx);

    layout::titlebar(ctx, actions);

    layout::sidebar(ctx, vm, actions);

    layout::resize_handles(ctx);

    layout::content_panel(ctx, |ui| {
        let body = layout::body_rect(ctx);

        match vm.active_page {
            Page::Overview => overview::page(ui, vm, actions),
            Page::Style => style::page(ui, vm, actions),
            Page::History => history::page(ui, vm, actions, false),
            Page::QuickNote => history::page(ui, vm, actions, true),
            Page::Vocab => vocab::page(ui, vm, actions),
            page => {
                let scroll_output = egui::ScrollArea::vertical()
                    .id_salt(("openless-main-scroll", page))
                    .max_height(
                        (body.height() - layout::PAGE_TOP_PADDING - layout::PAGE_BOTTOM_PADDING)
                            .max(1.0),
                    )
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let content_width =
                            openless_linux_egui::typography::load().width.max_width();
                        if ui.available_width() > content_width {
                            let margin = (ui.available_width() - content_width) / 2.0;
                            ui.horizontal(|ui| {
                                ui.add_space(margin);
                                ui.vertical(|ui| {
                                    ui.set_max_width(content_width);
                                    page_content(ui, vm, actions, page, body);
                                });
                            });
                        } else {
                            page_content(ui, vm, actions, page, body);
                        }
                        ui.add_space(32.0);
                    });
                #[cfg(test)]
                ctx.data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique("main-scroll-measure"),
                        (
                            scroll_output.content_size.y,
                            scroll_output.inner_rect.height(),
                            scroll_output.state.clamped_offset().y,
                        ),
                    )
                });
                #[cfg(not(test))]
                let _ = scroll_output;
            }
        }

        if vm.settings_open {
            settings::settings_page(ctx, vm, actions, body);
            cloud_sync::cloud_sync_overlay(ctx, body, vm, actions);
        } else if vm.settings_saving || vm.settings_save_error.is_some() {
            egui::Area::new(egui::Id::unique("preference-save-state"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-20.0, 52.0))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_max_width(420.0);
                        settings::save_state(ui, vm, actions);
                    });
                });
        }
    });

    if vm.shortcut_recording.is_some() {
        let id = egui::Id::unique("openless-shortcut-recording");
        let state = ctx.data(|data| data.get_temp::<(egui::Rect, bool)>(id));
        let pressed = ctx.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.interact_pos())
                .flatten()
        });
        match state {
            None => {}
            Some((rect, armed)) => {
                if !armed {
                    ctx.data_mut(|data| data.insert_temp(id, (rect, true)));
                } else if pressed.is_some_and(|pos| !rect.contains(pos)) {
                    actions.push(FrontendAction::ShortcutRecording(None));
                }
            }
        }
    } else {
        ctx.data_mut(|data| {
            data.remove::<(egui::Rect, bool)>(egui::Id::unique("openless-shortcut-recording"))
        });
    }

    if vm.runtime_warning.is_some() {
        runtime_warning_overlay(ctx, vm, actions);
    }
}

fn page_content(
    ui: &mut egui::Ui,
    vm: &mut FrontendViewModel,
    actions: &mut Vec<FrontendAction>,
    page: Page,
    body: egui::Rect,
) {
    match page {
        Page::Marketplace => marketplace::marketplace_page(ui, vm, actions, body),
        Page::SelectionAsk => selection_ask::page(ui, vm, actions),
        Page::Translation => translation::page(ui, vm, actions),
        Page::Corrections => corrections::page(ui, vm, actions),
        Page::Overview
        | Page::History
        | Page::QuickNote
        | Page::Style
        | Page::Vocab
        | Page::Settings => {
        }
    }
}

fn runtime_warning_overlay(
    ctx: &egui::Context,
    vm: &mut FrontendViewModel,
    actions: &mut Vec<FrontendAction>,
) {
    let Some(warning) = vm.runtime_warning.as_deref() else {
        return;
    };
    let screen = ctx.input(|input| input.viewport_rect());
    let card_width = screen.width().clamp(280.0, 600.0);
    let card_height = screen.height().clamp(220.0, 360.0);
    let card = egui::Rect::from_center_size(screen.center(), egui::vec2(card_width, card_height));

    egui::Area::new(egui::Id::unique("openless-runtime-warning-overlay"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.set_max_size(screen.size());
            let _ = ui.allocate_rect(screen, egui::Sense::click());
            ui.painter().rect_filled(
                screen,
                egui::CornerRadius::ZERO,
                egui::Color32::from_black_alpha(150),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(egui::Stroke::new(1.0, theme::LINE))
                    .corner_radius(egui::CornerRadius::same(14))
                    .shadow(egui::Shadow {
                        offset: [0, 10],
                        blur: 24,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(48),
                    })
                    .show(ui, |ui| {
                        ui.set_min_size(card.size());
                        ui.set_max_size(card.size());
                        ui.vertical_centered(|ui| {
                            ui.add_space(28.0);
                            ui.heading(tr_l10n(vm.lang, "startup.input_method_unavailable_title"));
                            ui.add_space(16.0);
                            ui.label(warning);
                            ui.add_space(20.0);
                            if ui.button(tr_l10n(vm.lang, "common.close")).clicked() {
                                actions.push(FrontendAction::DismissRuntimeWarning);
                            }
                        });
                    });
            });
        });
}

/// 运行一帧测试渲染并清空 `TexturesDelta`。
#[cfg(test)]
pub(crate) fn run_pass(
    ctx: &egui::Context,
    input: egui::RawInput,
    body: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, body);
    output.textures_delta.clear();
    output
}

#[cfg(test)]
pub(crate) fn end_pass(ctx: &egui::Context) -> egui::FullOutput {
    let mut output = ctx.end_pass();
    output.textures_delta.clear();
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 800.0))
    }

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<FrontendAction> {
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            events,
            ..Default::default()
        });
        let mut vm = FrontendViewModel::default();
        let mut actions = Vec::new();
        render(ctx, &mut vm, &mut actions);
        let _ = crate::ui::frontend::end_pass(ctx);
        actions
    }

    #[test]
    fn failed_preference_saves_offer_retry_without_opening_settings() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::En,
            active_page: Page::Translation,
            settings_save_error: Some("fixture registration failed".into()),
            ..Default::default()
        };
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut Vec::new());
            let _ = end_pass(&ctx);
        }
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        render(&ctx, &mut vm, &mut Vec::new());
        let text = painted_text(&end_pass(&ctx));
        for expected in ["Unsaved", "Retry", "fixture registration failed"] {
            assert!(text.contains(expected), "{text}");
        }
    }

    #[test]
    fn unavailable_input_method_renders_a_localized_dismissible_overlay() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::En,
            runtime_warning: Some("fixture input method error".into()),
            ..Default::default()
        };
        let mut actions = Vec::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut actions);
            let _ = end_pass(&ctx);
        }
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        render(&ctx, &mut vm, &mut actions);
        let painted = painted_text(&end_pass(&ctx));
        assert!(
            painted.contains(tr_l10n(vm.lang, "startup.input_method_unavailable_title")),
            "painted output: {painted}"
        );
        assert!(painted.contains("fixture input method error"));
        assert!(painted.contains(tr_l10n(vm.lang, "common.close")));
        assert!(actions.is_empty(), "the overlay only dismisses on a click");
    }

    #[test]
    fn overview_page_renders_populated_dashboard_without_panicking() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            overview_loading: false,
            ..Default::default()
        };
        vm.settings.activity_heatmap = true;
        let heatmap = (0..365)
            .map(|index| super::view_model::OverviewHeatmapDay {
                date: format!("2026-{:02}-{:02}", index / 31 + 1, index % 31 + 1),
                count: (index % 4) as u32,
            })
            .collect();
        let activity_daily = (0..30)
            .map(|index| super::view_model::OverviewActivityDay {
                date: format!("2026-01-{:02}", index + 1),
                count: index as u32,
                chars: (index * 12) as u64,
                duration_ms: (index * 900) as u64,
            })
            .collect();
        vm.overview = Some(super::view_model::OverviewSummary {
            asr_provider: "volcengine".into(),
            llm_provider: "ark".into(),
            asr_configured: true,
            llm_configured: true,
            chars_today: 1234,
            segments_today: 7,
            duration_ms_today: 45_000,
            avg_latency_ms: 6_400,
            history_total: 9,
            recent: (0..5)
                .map(|index| super::view_model::OverviewRecentEntry {
                    created_at: "2026-01-15T12:34:00+00:00".into(),
                    final_text: format!("recent item {index}"),
                    raw_transcript: "raw transcript".into(),
                    mode: super::view_model::OverviewMode::Raw,
                    duration_ms: Some(3_100),
                })
                .collect(),
            activity_daily,
            heatmap_year: 2026,
            heatmap,
        });

        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }

        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        let mut actions = Vec::new();
        render(&ctx, &mut vm, &mut actions);
        let output = crate::ui::frontend::end_pass(&ctx);
        let painted = painted_text(&output);
        for key in [
            "overview.title",
            "overview.refresh",
            "overview.stats_title",
            "overview.metric_chars",
            "overview.metric_duration",
            "overview.metric_avg",
            "overview.metric_total",
            "overview.period_last7",
            "overview.period_last30",
            "overview.metric_count",
            "overview.metric_chars_name",
            "overview.metric_duration_name",
            "overview.recent_title",
            "overview.recent_all",
            "overview.activity_title",
            "overview.mode_raw",
            "nav.overview",
            "nav.history",
            "nav.vocab",
            "nav.group_style",
            "nav.group_tools",
            "nav.translation",
            "nav.corrections",
            "nav.settings",
        ] {
            let expected = openless_linux_egui::tr_l10n(openless_linux_egui::Lang::ZhCn, key);
            assert!(
                painted.contains(expected),
                "expected the overview dashboard to paint {key} ({expected:?})"
            );
        }
        let ask_label =
            openless_linux_egui::tr_l10n(openless_linux_egui::Lang::ZhCn, "nav.selection_ask");
        assert_eq!(
            painted.contains(ask_label),
            openless_linux_egui::ASK_ANYTHING_AVAILABLE
        );
        let heatmap: egui::Rect = ctx.data(|data| {
            data.get_temp(egui::Id::unique("openless-overview-heatmap-rect"))
                .expect("populated overview should show the heatmap")
        });
        let content_bottom = layout::body_rect(&ctx).bottom() - layout::PAGE_BOTTOM_PADDING;
        assert!(heatmap.bottom() <= content_bottom + 0.5,
            "heatmap must not be obscured by the white bottom gutter: {heatmap:?}, content bottom={content_bottom}");

        vm.overview.as_mut().unwrap().asr_configured = false;
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 800.0),
            )),
            ..Default::default()
        });
        render(&ctx, &mut vm, &mut Vec::new());
        let _ = end_pass(&ctx);
        let (content, visible, _): (f32, f32, f32) = ctx.data(|data| {
            data.get_temp(egui::Id::unique("overview-scroll-measure"))
                .expect("provider cards plus heatmap must enable page scrolling")
        });
        assert!(
            content > visible,
            "overview did not offer scrolling: {content}/{visible}"
        );
    }

    fn painted_text(output: &egui::FullOutput) -> String {
        fn collect(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = String::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut out);
        }
        out
    }

    #[test]
    fn history_page_renders_populated_state_without_panicking() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::History,
            history_loading: false,
            ..Default::default()
        };
        vm.history_entries = vec![
            super::view_model::HistoryEntry {
                id: "a".into(),
                quick_note: false,
                error_code: None,
                created_at: "2026-01-15T12:34:00+00:00".into(),
                mode: super::view_model::OverviewMode::Raw,
                style_label: "raw".into(),
                raw_transcript: "raw transcript of the first entry".into(),
                final_text: String::new(),
                duration_ms: Some(3_100),
                has_audio: true,
                asr_provider: Some("zhipu".into()),
                asr_model: Some("glm-asr-2512".into()),
                asr_ms: Some(465),
                llm_provider: None,
                app_name: Some("OpenLess".into()),
                dictionary_count: Some(2),
            },
            super::view_model::HistoryEntry {
                id: "b".into(),
                created_at: "2026-01-15T11:00:00+00:00".into(),
                mode: super::view_model::OverviewMode::Light,
                style_label: "light".into(),
                raw_transcript: "second raw".into(),
                final_text: "second polished text".into(),
                duration_ms: Some(2_400),
                has_audio: false,
                ..Default::default()
            },
        ];

        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        let mut actions = Vec::new();
        render(&ctx, &mut vm, &mut actions);
        let output = crate::ui::frontend::end_pass(&ctx);
        let painted = painted_text(&output);
        let tr = |key: &'static str| openless_linux_egui::tr_l10n(zh, key);
        for key in [
            "history.title",
            "history.desc",
            "common.refresh",
            "common.clear",
            "history.step_asr",
            "history.step_polish",
            "history.show_raw",
            "common.copy",
        ] {
            let expected = tr(key);
            assert!(
                painted.contains(expected),
                "expected the history page to paint {key} ({expected:?})"
            );
        }
        for key in [
            "history.play",
            "history.export",
            "history.retranscribe",
            "common.delete",
        ] {
            let unexpected = tr(key);
            assert!(
                !painted.contains(unexpected),
                "the collapsed action menu must not paint {key} ({unexpected:?})"
            );
        }
        assert!(
            !painted.contains(tr("history.step_insert")),
            "the insert step row must be gone"
        );
        let placeholder =
            openless_linux_egui::fmt_l10n(zh, "history.search_placeholder", &[&"Ctrl+K"]);
        assert!(painted.contains(&placeholder), "expected {placeholder:?}");
        let ms = openless_linux_egui::fmt_l10n(zh, "dur.ms", &[&465]);
        assert!(painted.contains(&ms), "expected {ms:?}");

        vm.history_confirm = Some(super::view_model::HistoryConfirm::Clear);
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        let mut actions = Vec::new();
        render(&ctx, &mut vm, &mut actions);
        let _ = crate::ui::frontend::end_pass(&ctx);
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        let mut actions = Vec::new();
        render(&ctx, &mut vm, &mut actions);
        let output = crate::ui::frontend::end_pass(&ctx);
        let painted = painted_text(&output);
        let confirm_msg = openless_linux_egui::fmt_l10n(
            zh,
            "history.confirm_clear",
            &[&vm.history_entries.len()],
        );
        assert!(painted.contains(&confirm_msg), "expected {confirm_msg:?}");
        assert!(painted.contains(tr("common.cancel")));
        assert!(painted.contains(tr("common.confirm")));
    }

    #[test]
    fn text_inputs_keep_and_show_what_the_user_types() {
        let zh = openless_linux_egui::Lang::ZhCn;

        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Marketplace,
            ..Default::default()
        };
        let id = egui::Id::unique("openless-marketplace-search");
        for _ in 0..3 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        for step in ["a", "b", "c"] {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                events: vec![egui::Event::Text(step.into())],
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        assert_eq!(
            vm.marketplace_query, "abc",
            "the marketplace search field must keep typed characters"
        );

        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Privacy,
            ..Default::default()
        };
        let label =
            openless_linux_egui::tr_l10n(zh, "settings.recording.history_max_entries_label");
        let id = egui::Id::unique(("openless-settings-text", label));
        let tall = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 1600.0));
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(tall),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        let mut painted = String::new();
        for step in ["7", "7"] {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(tall),
                events: vec![egui::Event::Text(step.into())],
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
        }
        assert_eq!(
            vm.settings.history_max_entries, "77",
            "settings text rows must keep typed characters"
        );
        assert!(
            painted.contains("77"),
            "the typed value must actually be painted"
        );

        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Services,
            services_view: 1,
            provider_editor: Some(super::view_model::SettingsProviderEditor {
                siwc: None,
                channel_id: "channel".to_string(),
                is_asr: false,
                is_draft: true,
                provider: "DeepSeek".to_string(),
                provider_type: "deepseek".to_string(),
                endpoint_presets: Vec::new(),
                api_key_optional: false,
                default_endpoint: String::new(),
                name: String::new(),
                endpoint: String::new(),
                model: String::new(),
                resource_id: String::new(),
                auth_mode: String::new(),
                auth: super::view_model::SettingsProviderAuth::ApiKey,
                primary_secret: String::new(),
                secondary_secret: String::new(),
                models: Vec::new(),
                models_loading: false,
                static_models: Vec::new(),
                default_model: String::new(),
                has_models_url: false,
                custom_model: false,
                protocol: Default::default(),
                busy: false,
            }),
            ..Default::default()
        };
        let id = egui::Id::unique((
            "openless-settings-provider-field",
            "channel",
            "Name".to_string(),
        ));
        let mut painted = String::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
        }
        for step in ["m", "y"] {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                events: vec![egui::Event::Text(step.into())],
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
            for action in actions {
                if let super::view_model::FrontendAction::SettingsProviderField(
                    super::view_model::SettingsProviderField::Name,
                    value,
                ) = action
                {
                    if let Some(editor) = vm.provider_editor.as_mut() {
                        editor.name = value;
                    }
                }
            }
        }
        assert_eq!(
            vm.provider_editor
                .as_ref()
                .map(|editor| editor.name.clone()),
            Some("my".to_string()),
            "the channel editor must accept typed characters"
        );
        assert!(
            painted.contains("my"),
            "the channel editor must paint what was typed"
        );
    }

    #[test]
    fn the_channel_editor_never_covers_other_settings_sections() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let editor = || {
            Some(super::view_model::SettingsProviderEditor {
                siwc: None,
                channel_id: "channel".to_string(),
                is_asr: false,
                is_draft: false,
                provider: "DeepSeek".to_string(),
                provider_type: "deepseek".to_string(),
                endpoint_presets: Vec::new(),
                api_key_optional: false,
                default_endpoint: String::new(),
                name: "DeepSeek".to_string(),
                endpoint: String::new(),
                model: "deepseek-v4-flash".to_string(),
                resource_id: String::new(),
                auth_mode: String::new(),
                auth: super::view_model::SettingsProviderAuth::ApiKey,
                primary_secret: String::new(),
                secondary_secret: String::new(),
                models: Vec::new(),
                models_loading: false,
                static_models: Vec::new(),
                default_model: String::new(),
                has_models_url: false,
                custom_model: false,
                protocol: Default::default(),
                busy: false,
            })
        };
        for section in [
            super::view_model::SettingsSection::General,
            super::view_model::SettingsSection::Appearance,
            super::view_model::SettingsSection::About,
        ] {
            let mut vm = FrontendViewModel {
                lang: zh,
                active_page: Page::Settings,
                settings_open: true,
                settings_section: section,
                provider_editor: editor(),
                ..Default::default()
            };
            let mut painted = String::new();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport()),
                    ..Default::default()
                });
                let mut actions = Vec::new();
                render(&ctx, &mut vm, &mut actions);
                painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
            }
            assert!(
                !painted.contains(openless_linux_egui::tr_l10n(
                    zh,
                    "settings.channels.edit_title"
                )),
                "an open channel editor must not cover the {section:?} section"
            );
        }
    }

    #[test]
    fn sidebar_settings_row_stays_reachable_in_a_short_window() {
        let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 520.0));
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            ..Default::default()
        };
        let mut painted: Vec<(String, egui::Rect)> = Vec::new();
        for _ in 0..3 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(small),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let output = crate::ui::frontend::end_pass(&ctx);
            painted.clear();
            for clipped in &output.shapes {
                if let egui::Shape::Text(text) = &clipped.shape {
                    painted.push((
                        text.galley.text().to_string(),
                        text.visual_bounding_rect().intersect(clipped.clip_rect),
                    ));
                }
            }
        }
        let settings =
            openless_linux_egui::tr_l10n(openless_linux_egui::Lang::ZhCn, "nav.settings");
        let (_, rect) = painted
            .iter()
            .find(|(text, _)| text == settings)
            .expect("the sidebar must paint the settings row");
        assert!(
            rect.height() > 0.0 && rect.bottom() <= small.bottom(),
            "the settings row must be visible inside the window: {rect:?}"
        );
    }

    fn painted_settings_lines(
        section: super::view_model::SettingsSection,
        vm: &mut FrontendViewModel,
    ) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut lines = Vec::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            vm.lang = openless_linux_egui::Lang::ZhCn;
            vm.active_page = Page::Settings;
            vm.settings_open = true;
            vm.settings_section = section;
            render(&ctx, vm, &mut actions);
            lines = painted_text(&crate::ui::frontend::end_pass(&ctx))
                .lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect();
        }
        lines
    }

    #[test]
    fn the_pipeline_mode_row_is_available_in_both_modes() {
        let zh = openless_linux_egui::Lang::ZhCn;
        for multimodal in [false, true] {
            let mut vm = FrontendViewModel {
                multimodal_view: multimodal,
                pipeline_multimodal: multimodal,
                ..Default::default()
            };
            let lines =
                painted_settings_lines(super::view_model::SettingsSection::Services, &mut vm);
            for key in [
                "settings.providers.pipeline_mode_label",
                "settings.providers.pipeline_mode_traditional",
                "settings.providers.pipeline_mode_multimodal",
                "settings.providers.pipeline_isolation_notice",
            ] {
                let text = openless_linux_egui::tr_l10n(zh, key);
                assert!(
                    lines.iter().any(|line| line == text),
                    "{key} must remain available, multimodal={multimodal}: {lines:?}"
                );
            }
        }
    }

    #[test]
    fn a_failed_channel_card_explains_the_failure_and_the_stale_result() {
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            channels: vec![super::view_model::SettingsChannel {
                id: "deepseek-1".into(),
                name: "DeepSeek".into(),
                provider: "DeepSeek".into(),
                provider_type: "deepseek".into(),
                model: "deepseek-v4-flash".into(),
                is_active: true,
                enabled: true,
                last_ok: Some(false),
                last_error: Some("-401".into()),
                last_latency_ms: None,
                last_check_age_seconds: Some(25 * 60 * 60),
            }],
            ..Default::default()
        };
        let lines = painted_settings_lines(super::view_model::SettingsSection::Services, &mut vm);
        let painted = |text: &str| lines.iter().any(|line| line.contains(text));
        for text in [
            openless_linux_egui::tr_l10n(zh, "settings.channels.last_check"),
            &openless_linux_egui::fmt_l10n(zh, "settings.channels.failed", &[&"-401"]),
            openless_linux_egui::tr_l10n(zh, "settings.channels.failure_keeps_enabled"),
            openless_linux_egui::tr_l10n(zh, "settings.channels.reverify"),
            &openless_linux_egui::fmt_l10n(zh, "settings.channels.days_ago", &[&1]),
            openless_linux_egui::tr_l10n(zh, "settings.channels.stale_result"),
        ] {
            assert!(painted(text), "{text:?} must be painted: {lines:?}");
        }
        assert!(
            !lines
                .iter()
                .any(|line| line.trim()
                    == openless_linux_egui::tr_l10n(zh, "settings.channels.verify")),
            "a channel with a past result offers a re-check, not a first check"
        );

        vm.channels[0].last_ok = None;
        vm.channels[0].last_error = None;
        vm.channels[0].last_check_age_seconds = None;
        let fresh = painted_settings_lines(super::view_model::SettingsSection::Services, &mut vm);
        let painted = |text: &str| fresh.iter().any(|line| line.contains(text));
        assert!(painted(openless_linux_egui::tr_l10n(
            zh,
            "settings.channels.not_verified"
        )));
        assert!(!painted(openless_linux_egui::tr_l10n(
            zh,
            "settings.channels.stale_result"
        )));
        assert!(!painted(openless_linux_egui::tr_l10n(
            zh,
            "settings.channels.reverify"
        )));
    }

    #[test]
    fn shortcut_recorder_hugs_the_right_edge() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Shortcuts,
            ..Default::default()
        };
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1321.0, 856.0));
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut Vec::new());
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        let dictation = openless_linux_egui::tr_l10n(
            openless_linux_egui::Lang::ZhCn,
            "settings.shortcuts.start_stop",
        );
        let (row, recorder) = ctx
            .data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique((
                    "shortcut-row-rects",
                    dictation,
                )))
            })
            .expect("the dictation row must publish its rects");
        assert!(
            (recorder.right() - row.right()).abs() <= 1.0,
            "the recorder must hug the right edge: row={row:?} recorder={recorder:?}"
        );
        assert!(
            (recorder.width() - 260.0).abs() <= 1.0,
            "the recorder column must cap at 260: {recorder:?}"
        );
    }

    #[test]
    fn no_settings_section_paints_a_raw_i18n_key() {
        fn looks_like_key(text: &str) -> bool {
            let Some((head, tail)) = text.split_once('.') else {
                return false;
            };
            !head.is_empty()
                && head.chars().all(|c| c.is_ascii_alphanumeric())
                && tail.chars().any(|c| c.is_ascii_uppercase())
                && tail
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
        }
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().trim().to_string()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, out);
                    }
                }
                _ => {}
            }
        }
        let sections = [
            super::view_model::SettingsSection::General,
            super::view_model::SettingsSection::Shortcuts,
            super::view_model::SettingsSection::Services,
            super::view_model::SettingsSection::Appearance,
            super::view_model::SettingsSection::Privacy,
            super::view_model::SettingsSection::Advanced,
            super::view_model::SettingsSection::About,
        ];
        for section in sections {
            let ctx = egui::Context::default();
            let mut vm = FrontendViewModel {
                lang: openless_linux_egui::Lang::ZhCn,
                active_page: Page::Settings,
                settings_open: true,
                settings_section: section,
                ..Default::default()
            };
            let mut actions = Vec::new();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1321.0, 4000.0),
                    )),
                    ..Default::default()
                });
                render(&ctx, &mut vm, &mut actions);
                let output = crate::ui::frontend::end_pass(&ctx);
                let mut lines = Vec::new();
                for clipped in &output.shapes {
                    collect(&clipped.shape, &mut lines);
                }
                let raw: Vec<&String> = lines.iter().filter(|line| looks_like_key(line)).collect();
                assert!(raw.is_empty(), "{section:?} painted raw i18n keys: {raw:?}");
            }
        }
    }

    #[test]
    fn selection_assistant_rows_follow_the_voice_edit_toggle() {
        use openless_linux_egui::{tr_l10n, Lang};
        let ctx = egui::Context::default();
        let render_section = |voice: bool, auto_intent: bool| -> String {
            let mut vm = FrontendViewModel {
                lang: Lang::ZhCn,
                active_page: Page::Settings,
                settings_open: true,
                settings_section: super::view_model::SettingsSection::General,
                ..Default::default()
            };
            vm.settings.selection_voice_enabled = voice;
            vm.settings.selection_voice_auto_intent = auto_intent;
            let mut out = String::new();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1321.0, 4000.0),
                    )),
                    ..Default::default()
                });
                render(&ctx, &mut vm, &mut Vec::new());
                let output = crate::ui::frontend::end_pass(&ctx);
                fn collect(shape: &egui::Shape, out: &mut String) {
                    match shape {
                        egui::Shape::Text(text) => {
                            out.push_str(text.galley.text());
                            out.push('\n');
                        }
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                collect(shape, out);
                            }
                        }
                        _ => {}
                    }
                }
                if voice {
                }
                let mut text = String::new();
                for clipped in &output.shapes {
                    collect(&clipped.shape, &mut text);
                }
                out = text;
            }
            out
        };
        let auto_intent = tr_l10n(Lang::ZhCn, "settings.selection_workspace.auto_intent");
        let plan_format = tr_l10n(Lang::ZhCn, "settings.selection_workspace.edit_plan_format");
        let keywords = tr_l10n(Lang::ZhCn, "settings.selection_workspace.edit_keywords");
        let prompt = tr_l10n(
            Lang::ZhCn,
            "settings.selection_workspace.edit_system_prompt",
        );
        let voice_enable = tr_l10n(Lang::ZhCn, "settings.selection_workspace.voice_enable");

        let off = render_section(false, false);
        assert!(
            off.contains(voice_enable),
            "the voice-edit toggle must always be visible: {off}"
        );
        assert!(
            !off.contains(auto_intent),
            "auto-intent must stay hidden while voice edit is off: {off}"
        );
        assert!(
            !off.contains(plan_format),
            "edit plan format must stay hidden while voice edit is off"
        );
        assert!(
            !off.contains(prompt),
            "the system prompt must stay hidden while voice edit is off"
        );

        let on = render_section(true, false);
        assert!(
            on.contains(auto_intent),
            "auto-intent must appear once voice edit is on"
        );
        assert!(
            on.contains(keywords),
            "keyword cues must appear while auto-intent is off"
        );
        assert!(
            on.contains(plan_format),
            "edit plan format must appear once voice edit is on"
        );
        assert!(
            on.contains(prompt),
            "the system prompt must appear once voice edit is on"
        );

        let auto = render_section(true, true);
        assert!(
            !auto.contains(keywords),
            "keyword cues must hide once auto-intent is on"
        );
    }

    #[test]
    fn provider_editor_fields_reseed_when_the_channel_config_arrives() {
        let ctx = egui::Context::default();
        let render_services = |vm: &mut FrontendViewModel| -> String {
            let mut text = String::new();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1321.0, 1400.0),
                    )),
                    ..Default::default()
                });
                render(&ctx, vm, &mut Vec::new());
                let output = crate::ui::frontend::end_pass(&ctx);
                fn collect(shape: &egui::Shape, out: &mut String) {
                    match shape {
                        egui::Shape::Text(text) => {
                            out.push_str(text.galley.text());
                            out.push('\n');
                        }
                        egui::Shape::Vec(shapes) => {
                            for shape in shapes {
                                collect(shape, out);
                            }
                        }
                        _ => {}
                    }
                }
                text.clear();
                for clipped in &output.shapes {
                    collect(&clipped.shape, &mut text);
                }
            }
            text
        };
        let base = || FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Services,
            services_view: 0,
            ..Default::default()
        };
        let editor = |channel_id: &str, endpoint: &str, model: &str| {
            super::view_model::SettingsProviderEditor {
                siwc: None,
                channel_id: channel_id.to_string(),
                is_asr: false,
                is_draft: false,
                provider: "DeepSeek".into(),
                provider_type: "deepseek".into(),
                endpoint_presets: Vec::new(),
                api_key_optional: false,
                default_endpoint: String::new(),
                name: channel_id.to_string(),
                endpoint: endpoint.to_string(),
                model: model.to_string(),
                resource_id: String::new(),
                auth_mode: String::new(),
                auth: super::view_model::SettingsProviderAuth::ApiKey,
                primary_secret: String::new(),
                secondary_secret: String::new(),
                models: Vec::new(),
                models_loading: false,
                static_models: Vec::new(),
                default_model: String::new(),
                has_models_url: false,
                custom_model: true,
                protocol: Default::default(),
                busy: false,
            }
        };

        let mut vm = base();
        let mut draft = editor("new-channel", "", "");
        draft.is_draft = true;
        vm.provider_editor = Some(draft);
        let painted = render_services(&mut vm);
        assert!(painted.contains("new-channel") || painted.contains("DeepSeek"));
        vm.provider_editor = None;
        let _ = render_services(&mut vm);

        vm.provider_editor = Some(editor(
            "deepseek",
            "https://api.deepseek.com/v1",
            "deepseek-chat",
        ));
        let painted = render_services(&mut vm);
        assert!(
            painted.contains("https://api.deepseek.com/v1"),
            "the saved endpoint must be painted:\n{painted}"
        );
        assert!(
            painted.contains("deepseek-chat"),
            "the saved model must be painted:\n{painted}"
        );

        vm.provider_editor = Some(editor(
            "ark",
            "https://ark.cn-beijing.volces.com/api/v3",
            "ep-2024",
        ));
        let painted = render_services(&mut vm);
        assert!(painted.contains("https://ark.cn-beijing.volces.com/api/v3"));
        assert!(
            !painted.contains("https://api.deepseek.com/v1"),
            "the previous channel's endpoint must not leak into the next one"
        );
    }

    #[test]
    fn privacy_page_lists_permissions_before_storage_and_sync() {
        use openless_linux_egui::Lang;
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: Lang::ZhCn,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Privacy,
            ..Default::default()
        };
        let mut text = String::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1321.0, 4000.0),
                )),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut Vec::new());
            let output = crate::ui::frontend::end_pass(&ctx);
            fn collect(shape: &egui::Shape, out: &mut String) {
                match shape {
                    egui::Shape::Text(text) => {
                        out.push_str(text.galley.text());
                        out.push('\n');
                    }
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            collect(shape, out);
                        }
                    }
                    _ => {}
                }
            }
            text.clear();
            for clipped in &output.shapes {
                collect(&clipped.shape, &mut text);
            }
        }
        fn position(text: &str, key: &'static str) -> Option<usize> {
            text.find(openless_linux_egui::tr_l10n(
                openless_linux_egui::Lang::ZhCn,
                key,
            ))
        }
        let permissions = position(&text, "settings.permissions.title")
            .unwrap_or_else(|| panic!("permissions card missing:\n{text}"));
        let storage = position(&text, "settings.data_storage.title")
            .unwrap_or_else(|| panic!("storage card missing:\n{text}"));
        let sync = position(&text, "cloudSyncE2ee.title")
            .unwrap_or_else(|| panic!("cloud sync card missing:\n{text}"));
        assert!(
            permissions < storage && storage < sync,
            "permissions ({permissions}) then storage ({storage}) then sync ({sync})"
        );
        let network = position(&text, "settings.permissions.network_label")
            .unwrap_or_else(|| panic!("network row missing:\n{text}"));
        let retention = position(&text, "settings.recording.history_retention_label")
            .unwrap_or_else(|| panic!("retention row missing:\n{text}"));
        assert!(network < retention, "network status must precede retention");
    }

    #[test]
    fn clicking_outside_the_recording_panel_stops_recording() {
        use super::view_model::{FrontendAction, ShortcutField};
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Shortcuts,
            shortcut_recording: Some(ShortcutField::Qa),
            ..Default::default()
        };
        let mut actions = Vec::new();
        for _ in 0..2 {
            actions.clear();
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        let cancels = |actions: &Vec<FrontendAction>| {
            actions
                .iter()
                .any(|action| matches!(action, FrontendAction::ShortcutRecording(None)))
        };
        assert!(
            !cancels(&actions),
            "a plain frame must not cancel recording"
        );
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            events: vec![egui::Event::PointerButton {
                pos: egui::pos2(40.0, 60.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
            ..Default::default()
        });
        actions.clear();
        render(&ctx, &mut vm, &mut actions);
        let _ = crate::ui::frontend::end_pass(&ctx);
        assert!(
            cancels(&actions),
            "clicking outside must stop recording: {} actions",
            actions.len()
        );
    }

    #[test]
    fn shortcut_filters_switch_and_return_to_all() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Shortcuts,
            ..Default::default()
        };
        let click = |ctx: &egui::Context, vm: &mut FrontendViewModel, group: &str, label: &str| {
            let key = (group.to_string(), label.to_string());
            let rect = ctx
                .data(|data| {
                    data.get_temp::<std::collections::BTreeMap<(String, String), egui::Rect>>(
                        egui::Id::unique("shortcut-filter-rects"),
                    )
                })
                .and_then(|rects| rects.get(&key).copied());
            let rect = rect.unwrap_or_else(|| panic!("no rect painted for {group}/{label}"));
            let pos = rect.center();
            for events in [
                vec![egui::Event::PointerMoved(pos)],
                vec![
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
            ] {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport()),
                    events,
                    ..Default::default()
                });
                render(ctx, vm, &mut Vec::new());
                let _ = crate::ui::frontend::end_pass(ctx);
            }
        };
        let lines = |ctx: &egui::Context, vm: &mut FrontendViewModel| -> Vec<String> {
            let mut out = Vec::new();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport()),
                    ..Default::default()
                });
                render(ctx, vm, &mut Vec::new());
                out = painted_text(&crate::ui::frontend::end_pass(ctx))
                    .lines()
                    .map(|line| line.trim().to_string())
                    .filter(|line| !line.is_empty())
                    .collect();
            }
            out
        };
        let all_rows = lines(&ctx, &mut vm);
        assert!(all_rows.iter().any(|line| line == "翻译修饰键"));

        click(&ctx, &mut vm, "分类", "风格");
        let filtered = lines(&ctx, &mut vm);
        assert!(
            !filtered.iter().any(|line| line == "翻译修饰键"),
            "风格分类不该包含翻译行: {filtered:?}"
        );

        click(&ctx, &mut vm, "分类", "全部");
        let back = lines(&ctx, &mut vm);
        assert!(
            back.iter().any(|line| line == "翻译修饰键"),
            "点『全部』必须恢复完整列表: {back:?}"
        );
    }

    #[test]
    fn every_shortcut_row_has_inline_reset_and_clear() {
        use super::view_model::ShortcutField;
        let mut vm = FrontendViewModel {
            dictation_hotkey: "Alt+Z".to_string(),
            ..Default::default()
        };
        let lines = painted_settings_lines(super::view_model::SettingsSection::Shortcuts, &mut vm);
        let record = openless_linux_egui::tr_l10n(
            openless_linux_egui::Lang::ZhCn,
            "settings.recording.combo_record_btn",
        );
        assert!(!lines.iter().any(|line| line == record));
        vm.shortcut_recording = Some(ShortcutField::Qa);
        let recording =
            painted_settings_lines(super::view_model::SettingsSection::Shortcuts, &mut vm);
        assert!(
            recording.iter().any(|line| line.contains("Esc")),
            "the recording panel must offer Esc to cancel: {recording:?}"
        );
    }

    #[test]
    fn shortcut_rows_follow_the_video_order() {
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            dictation_hotkey: "Alt+Z".to_string(),
            ..Default::default()
        };
        let lines = painted_settings_lines(super::view_model::SettingsSection::Shortcuts, &mut vm);
        let index_of = |key: &'static str| {
            let label = openless_linux_egui::tr_l10n(zh, key);
            lines
                .iter()
                .position(|line| line == label)
                .unwrap_or_else(|| panic!("{key} ({label:?}) not painted in {lines:?}"))
        };
        let start = index_of("settings.shortcuts.start_stop");
        let translation = index_of("hotkey.translation");
        let qa = index_of(if openless_linux_egui::ASK_ANYTHING_AVAILABLE {
            "selection_ask.hotkey_title"
        } else {
            "qa.edit_instruction_mode"
        });
        let polish = index_of("settings.selection_workspace.polish_hotkey");
        let switch_style = index_of("settings.shortcuts.switch_style");
        let open_app = index_of("settings.shortcuts.open_app");
        let cancel = index_of("settings.shortcuts.cancel");
        assert!(
            start < translation
                && translation < qa
                && qa < polish
                && polish < switch_style
                && switch_style < open_app
                && open_app < cancel,
            "shortcut rows must keep the Tauri order, painted: {lines:?}"
        );
        let add = openless_linux_egui::tr_l10n(zh, "settings.shortcuts.style_pack_add");
        assert!(
            lines.iter().any(|line| line.contains(add)),
            "the add-style-shortcut action must be painted: {lines:?}"
        );
    }

    #[test]
    fn recording_captures_a_bare_modifier_after_release() {
        use super::view_model::{FrontendAction, ShortcutField};
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Shortcuts,
            shortcut_recording: Some(ShortcutField::OpenApp),
            ..Default::default()
        };
        let held = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let mut captured = Vec::new();
        for modifiers in [held, held, egui::Modifiers::default()] {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            ctx.input_mut(|i| i.modifiers = modifiers);
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
            for action in actions {
                if let FrontendAction::ShortcutCaptured(field, primary, modifiers) = action {
                    captured.push((field, primary, modifiers));
                }
            }
        }
        assert_eq!(captured.len(), 1, "exactly one capture after the release");
        assert_eq!(captured[0].0, ShortcutField::OpenApp);
        assert_eq!(captured[0].1, "LeftControl");
        assert!(captured[0].2.is_empty(), "a bare modifier carries no tags");
    }

    #[test]
    fn recording_ignores_a_modifier_combination_without_a_key() {
        use super::view_model::{FrontendAction, ShortcutField};
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Shortcuts,
            shortcut_recording: Some(ShortcutField::Qa),
            ..Default::default()
        };
        let both = egui::Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Default::default()
        };
        let mut captured = Vec::new();
        for modifiers in [both, both, egui::Modifiers::default()] {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            ctx.input_mut(|i| i.modifiers = modifiers);
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
            captured.extend(actions.into_iter().filter_map(|action| match action {
                FrontendAction::ShortcutCaptured(..) => Some(()),
                _ => None,
            }));
        }
        assert!(captured.is_empty(), "no capture for a modifier chord");
    }

    #[test]
    fn recording_captures_the_pressed_combination() {
        use super::view_model::{FrontendAction, ShortcutField};
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            settings_section: super::view_model::SettingsSection::Shortcuts,
            shortcut_recording: Some(ShortcutField::Qa),
            ..Default::default()
        };
        let mut captured = None;
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                events: vec![egui::Event::Key {
                    key: egui::Key::K,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers {
                        ctrl: true,
                        shift: true,
                        ..Default::default()
                    },
                }],
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
            for action in actions {
                if let FrontendAction::ShortcutCaptured(field, primary, modifiers) = action {
                    captured = Some((field, primary, modifiers));
                }
            }
        }
        let (field, primary, modifiers) = captured.expect("a captured binding");
        assert_eq!(field, ShortcutField::Qa);
        assert_eq!(primary, "K");
        assert!(modifiers.contains(&"ctrl".to_string()));
        assert!(modifiers.contains(&"shift".to_string()));
    }

    #[test]
    fn style_pack_hotkey_rows_render_their_pack_and_keycaps() {
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            style_packs: vec![
                super::view_model::StylePack {
                    icon_path: None,
                    icon_data_url: None,
                    base_mode: "light".into(),
                    id: "builtin-polish".into(),
                    name: "Polish".into(),
                    description: String::new(),
                    tags: Vec::new(),
                    is_builtin: true,
                    enabled: true,
                    is_active: true,
                    selection_active: false,
                },
                super::view_model::StylePack {
                    icon_path: None,
                    icon_data_url: None,
                    base_mode: "formal".into(),
                    id: "custom-legal".into(),
                    name: "Legal".into(),
                    description: String::new(),
                    tags: Vec::new(),
                    is_builtin: false,
                    enabled: false,
                    is_active: false,
                    selection_active: false,
                },
            ],
            ..Default::default()
        };
        vm.settings.style_pack_hotkeys = vec![super::view_model::StylePackHotkeyRow {
            pack_id: "custom-legal".into(),
            name: "Legal".into(),
            hotkey: "Ctrl+Shift+L".into(),
        }];
        let lines = painted_settings_lines(super::view_model::SettingsSection::Shortcuts, &mut vm);
        let disabled = format!(
            "Legal{}",
            openless_linux_egui::tr_l10n(zh, "settings.shortcuts.style_pack_disabled_suffix")
        );
        assert!(
            lines.iter().any(|line| line == &disabled),
            "disabled pack suffix must be shown, painted: {lines:?}"
        );
        assert!(lines.iter().any(|line| line == "Ctrl"), "modifier keycap");
        assert!(lines.iter().any(|line| line == "Shift"), "modifier keycap");
        assert!(lines.iter().any(|line| line == "L"), "primary keycap");
    }

    #[test]
    fn style_pack_add_button_opens_the_draft_row() {
        use super::view_model::SettingsSection;
        let zh = openless_linux_egui::Lang::ZhCn;
        let add = format!(
            "+ {}",
            openless_linux_egui::tr_l10n(zh, "settings.shortcuts.style_pack_add")
        );
        let mut vm = FrontendViewModel::default();
        let closed = painted_settings_lines(SettingsSection::Shortcuts, &mut vm);
        assert!(closed.iter().any(|line| line == &add), "add button shows");
        vm.style_hotkey_draft_open = true;
        let open = painted_settings_lines(SettingsSection::Shortcuts, &mut vm);
        assert!(
            !open.iter().any(|line| line == &add),
            "add button hides while drafting"
        );
    }

    #[test]
    fn ai_service_tabs_follow_the_host_capabilities() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let models = openless_linux_egui::tr_l10n(zh, "modal.service_views.models");
        for (supported, expected) in [(false, false), (true, true)] {
            let mut vm = FrontendViewModel {
                lang: zh,
                active_page: Page::Settings,
                settings_open: true,
                settings_section: super::view_model::SettingsSection::Services,
                supports_local_asr: supported,
                ..Default::default()
            };
            let mut painted = String::new();
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport()),
                    ..Default::default()
                });
                let mut actions = Vec::new();
                render(&ctx, &mut vm, &mut actions);
                painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
            }
            assert_eq!(
                painted.lines().any(|line| line.trim() == models),
                expected,
                "local-model tab visibility must follow supports_local_asr"
            );
        }
    }

    #[test]
    fn empty_library_pages_render_their_empty_state_not_unsupported() {
        let zh = openless_linux_egui::Lang::ZhCn;
        let unsupported = openless_linux_egui::tr_l10n(zh, "common.unsupported_title");
        for (label, page, empty_key) in [
            ("vocab", Page::Vocab, "vocab.empty"),
            ("corrections", Page::Corrections, "vocab.corrections_empty"),
        ] {
            let ctx = egui::Context::default();
            let mut vm = FrontendViewModel {
                lang: zh,
                active_page: page,
                vocab_unsupported: false,
                ..Default::default()
            };
            let mut painted = String::new();
            for _ in 0..3 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport()),
                    ..Default::default()
                });
                let mut actions = Vec::new();
                render(&ctx, &mut vm, &mut actions);
                let output = crate::ui::frontend::end_pass(&ctx);
                painted = painted_text(&output);
            }
            assert!(
                !painted.contains(unsupported),
                "{label} must not show the unsupported placeholder for an empty store"
            );
            let empty = openless_linux_egui::tr_l10n(zh, empty_key);
            assert!(
                painted.contains(empty),
                "{label} must show its empty-state hint ({empty:?})"
            );
        }
    }

    #[test]
    fn overlays_stay_inside_a_small_window() {
        let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 620.0));
        let long_prompt = "line\n".repeat(120);

        let cases: [(&str, FrontendViewModel); 2] = [
            (
                "style editor",
                FrontendViewModel {
                    lang: openless_linux_egui::Lang::ZhCn,
                    active_page: Page::Style,
                    style_editor_open: true,
                    style_prompt: long_prompt.clone(),
                    ..Default::default()
                },
            ),
            (
                "settings overlay",
                FrontendViewModel {
                    lang: openless_linux_egui::Lang::ZhCn,
                    active_page: Page::Settings,
                    settings_open: true,
                    ..Default::default()
                },
            ),
        ];

        for (label, mut vm) in cases {
            let ctx = egui::Context::default();
            let mut output = None;
            for _ in 0..3 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(small),
                    ..Default::default()
                });
                let mut actions = Vec::new();
                render(&ctx, &mut vm, &mut actions);
                output = Some(crate::ui::frontend::end_pass(&ctx));
            }
            let output = output.expect("a frame was rendered");
            for clipped in &output.shapes {
                let bounds = clipped
                    .shape
                    .visual_bounding_rect()
                    .intersect(clipped.clip_rect);
                if !bounds.is_finite() || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
                    continue;
                }
                assert!(
                    bounds.bottom() <= small.bottom() + 2.0,
                    "{label} painted below the window: {bounds:?} (window {small:?})"
                );
                assert!(
                    bounds.right() <= small.right() + 2.0,
                    "{label} painted right of the window: {bounds:?} (window {small:?})"
                );
            }
        }
    }

    #[test]
    fn the_settings_page_paints_no_backdrop_any_more() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            settings_open: true,
            ..Default::default()
        };
        for frame in 0..4 {
            crate::ui::backdrop::publish(&ctx, Some(egui::TextureId::User(9)));
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 640.0),
                )),
                time: Some(frame as f64 * 0.1),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut Vec::new());
            let layer = egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("openless-settings-page"),
            );
            let paints_backdrop = ctx.graphics(|graphics| {
                graphics.get(layer).is_some_and(|list| {
                    list.all_entries().any(|entry| match &entry.shape {
                        egui::Shape::Rect(rect) => {
                            rect.fill_texture_id() == egui::TextureId::User(9)
                                || rect.fill == theme::OVERLAY
                        }
                        _ => false,
                    })
                })
            });
            assert!(
                !paints_backdrop,
                "the settings page must not paint a modal backdrop"
            );
            let card = ctx
                .data(|data| {
                    data.get_temp::<egui::Rect>(egui::Id::unique("openless-settings-card-rect"))
                })
                .expect("the settings page still publishes its surface rect");
            assert_eq!(card, layout::body_rect(&ctx));
            let _ = end_pass(&ctx);
        }
    }

    #[test]
    fn shrinking_without_clicking_rebuilds_the_content_viewport_immediately() {
        for page in [
            Page::Overview,
            Page::History,
            Page::QuickNote,
            Page::Translation,
        ] {
            let ctx = egui::Context::default();
            let mut vm = FrontendViewModel {
                active_page: page,
                ..Default::default()
            };
            for (width, height) in [(1500.0, 950.0), (960.0, 640.0)] {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    ..Default::default()
                });
                render(&ctx, &mut vm, &mut Vec::new());
                let available: egui::Vec2 = ctx.data(|data| {
                    data.get_temp(egui::Id::unique("content-available-size"))
                        .unwrap()
                });
                let expected = layout::body_rect(&ctx).size()
                    - egui::vec2(
                        layout::SIDEBAR_WIDTH + 30.0,
                        layout::PAGE_TOP_PADDING + layout::PAGE_BOTTOM_PADDING,
                    );
                assert!((available.x - expected.x).abs() < 1.0,
                    "{page:?} still uses old width after resize: {available:?}, expected {expected:?}");
                assert!((available.y - expected.y).abs() < 1.0,
                    "{page:?} still uses old height after resize: {available:?}, expected {expected:?}");
                let _ = end_pass(&ctx);
            }
        }
    }

    #[test]
    fn history_and_quick_note_remain_side_by_side_at_the_window_minimum() {
        for page in [Page::History, Page::QuickNote] {
            let ctx = egui::Context::default();
            let mut vm = FrontendViewModel {
                active_page: page,
                ..Default::default()
            };
            for size in [egui::vec2(1300.0, 835.0), egui::vec2(960.0, 640.0)] {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                });
                render(&ctx, &mut vm, &mut Vec::new());
                let _ = end_pass(&ctx);
            }
            let (list, detail): (egui::Rect, egui::Rect) = ctx.data(|data| {
                data.get_temp(egui::Id::unique("history-column-rects"))
                    .unwrap()
            });
            assert!(
                detail.left() >= list.right(),
                "{page:?} stacked at minimum: {list:?} / {detail:?}"
            );
            assert!(
                detail.right() <= layout::body_rect(&ctx).right(),
                "{page:?} detail clipped: {detail:?}"
            );
            let visible_bottom = layout::body_rect(&ctx).bottom() - layout::PAGE_BOTTOM_PADDING;
            assert!(
                detail.bottom() <= visible_bottom + 1.0,
                "{page:?} detail extends under bottom gutter: {detail:?}, bottom={visible_bottom}"
            );
        }
    }

    #[test]
    fn history_and_quick_note_scroll_both_columns_at_minimum_window_height() {
        for page in [Page::History, Page::QuickNote] {
            for (pointer, measure) in [
                (egui::pos2(360.0, 400.0), "history-list-scroll-measure"),
                (egui::pos2(670.0, 400.0), "history-detail-scroll-measure"),
            ] {
                let ctx = egui::Context::default();
                let mut vm = FrontendViewModel {
                    active_page: page,
                    quick_note_shortcut_hidden: true,
                    history_loading: false,
                    history_entries: (0..25)
                        .map(|n| super::view_model::HistoryEntry {
                            id: n.to_string(),
                            quick_note: page == Page::QuickNote,
                            created_at: "2026-01-15T12:34:00+00:00".into(),
                            raw_transcript: "long sentence for scroll testing ".repeat(90),
                            final_text: "final paragraph ".repeat(60),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                };
                for frame in 0..6 {
                    let size = if frame == 0 {
                        egui::vec2(1300.0, 835.0)
                    } else {
                        egui::vec2(960.0, 640.0)
                    };
                    let mut events = vec![egui::Event::PointerMoved(pointer)];
                    if frame >= 2 {
                        events.push(egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -180.0),
                            phase: egui::TouchPhase::Move,
                            modifiers: egui::Modifiers::NONE,
                            source: egui::MouseWheelSource::Wheel,
                        });
                    }
                    ctx.begin_pass(egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    });
                    render(&ctx, &mut vm, &mut Vec::new());
                    let _ = end_pass(&ctx);
                }
                let (content, visible, offset): (f32, f32, f32) =
                    ctx.data(|data| data.get_temp(egui::Id::unique(measure)).unwrap());
                assert!(
                    content > visible + 10.0,
                    "{page:?} {measure} no scroll extent: {content}/{visible}"
                );
                assert!(
                    offset > 10.0,
                    "{page:?} {measure} did not scroll: {content}/{visible}, offset={offset}"
                );
            }
        }
    }

    #[test]
    fn a_stale_pointer_must_not_swallow_the_page_wheel() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            active_page: Page::Translation,
            translation_unsupported: false,
            ..Default::default()
        };
        for frame in 0..12 {
            let mut events = Vec::new();
            if frame < 2 {
                events.push(egui::Event::PointerMoved(egui::pos2(550.0, 390.0)));
            }
            if frame == 2 {
                events.push(egui::Event::PointerMoved(egui::pos2(400.0, 18.0)));
                events.push(egui::Event::PointerButton {
                    pos: egui::pos2(400.0, 18.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            if frame >= 3 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -180.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            frame_with_pointer_routing(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(viewport()),
                    events,
                    time: Some(frame as f64 / 10.0),
                    ..Default::default()
                },
                &mut vm,
            );
        }
        let (content, visible, offset): (f32, f32, f32) = ctx.data(|data| {
            data.get_temp(egui::Id::unique("main-scroll-measure"))
                .expect("the translation page must have a scroll container")
        });
        assert!(
            content > visible,
            "the page must be scrollable: {content} / {visible}"
        );
        assert!(
            offset > 10.0,
            "a stale pointer swallowed the wheel: {content} / {visible}, offset={offset}"
        );
    }

    fn frame_with_pointer_routing(
        ctx: &egui::Context,
        mut raw_input: egui::RawInput,
        vm: &mut FrontendViewModel,
    ) {
        layout::route_pointer_before_pass(ctx, &mut raw_input);
        ctx.begin_pass(raw_input);
        render(ctx, vm, &mut Vec::new());
        let _ = end_pass(ctx);
    }

    #[test]
    fn resizing_from_the_corner_does_not_leave_the_page_unscrollable() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            active_page: Page::Overview,
            overview_loading: false,
            ..Default::default()
        };
        vm.settings.activity_heatmap = true;
        vm.overview = Some(super::view_model::OverviewSummary {
            asr_provider: "asr".into(),
            llm_provider: "llm".into(),
            asr_configured: true,
            llm_configured: true,
            chars_today: 42,
            segments_today: 3,
            duration_ms_today: 12_000,
            avg_latency_ms: 1200,
            history_total: 20,
            recent: Vec::new(),
            activity_daily: Vec::new(),
            heatmap_year: 2026,
            heatmap: (0..365)
                .map(|day| super::view_model::OverviewHeatmapDay {
                    date: format!("2026-01-{day}"),
                    count: 1,
                })
                .collect(),
        });
        let large = egui::vec2(1240.0, 800.0);
        let small = egui::vec2(960.0, 640.0);
        let grip = egui::pos2(large.x - 15.0, large.y - 15.0);
        for frame in 0..18 {
            let mut events = Vec::new();
            if frame < 3 {
                events.push(egui::Event::PointerMoved(grip));
            }
            if frame == 3 {
                events.push(egui::Event::PointerButton {
                    pos: grip,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            if frame >= 4 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -180.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            let size = if frame >= 4 { small } else { large };
            frame_with_pointer_routing(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    time: Some(frame as f64 / 10.0),
                    ..Default::default()
                },
                &mut vm,
            );
        }
        let (content, visible, offset): (f32, f32, f32) = ctx.data(|data| {
            data.get_temp(egui::Id::unique("overview-scroll-measure"))
                .expect("the overview must offer page scrolling at the minimum size")
        });
        assert!(
            content > visible,
            "overview did not offer scrolling: {content}/{visible}"
        );
        assert!(
            offset > 10.0,
            "a corner resize swallowed the wheel: {content}/{visible}, offset={offset}"
        );
    }

    #[test]
    fn pointer_routing_only_guesses_when_the_pointer_is_not_in_the_body() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            events: vec![egui::Event::PointerMoved(egui::pos2(600.0, 400.0))],
            ..Default::default()
        });
        let _ = end_pass(&ctx);
        let mut raw = egui::RawInput {
            screen_rect: Some(viewport()),
            events: vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -120.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            }],
            ..Default::default()
        };
        layout::route_pointer_before_pass(&ctx, &mut raw);
        assert!(
            !raw.events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerMoved(_))),
            "a pointer inside the body must be left alone"
        );

        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            events: vec![egui::Event::PointerMoved(egui::pos2(400.0, 18.0))],
            ..Default::default()
        });
        let _ = end_pass(&ctx);
        let mut raw = egui::RawInput {
            screen_rect: Some(viewport()),
            events: vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -120.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            }],
            ..Default::default()
        };
        layout::route_pointer_before_pass(&ctx, &mut raw);
        let guessed = raw.events.iter().find_map(|event| match event {
            egui::Event::PointerMoved(pos) => Some(*pos),
            _ => None,
        });
        let body = layout::body_rect(&ctx);
        assert!(
            guessed.is_some_and(|pos| body.contains(pos)),
            "a stale pointer must be moved into the body: {guessed:?}"
        );
    }

    #[test]
    fn an_orphaned_press_is_released_once_the_window_manager_keeps_it() {
        let ctx = egui::Context::default();
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            time: Some(1.0),
            events: vec![
                egui::Event::PointerMoved(egui::pos2(400.0, 18.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(400.0, 18.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        });
        layout::note_window_gesture_handoff(&ctx);
        let _ = end_pass(&ctx);
        assert!(ctx.input(|input| input.pointer.any_down()));

        let mut early = egui::RawInput {
            screen_rect: Some(viewport()),
            time: Some(1.1),
            ..Default::default()
        };
        layout::route_pointer_before_pass(&ctx, &mut early);
        assert!(!early
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { pressed: false, .. })));

        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            time: Some(2.0),
            ..Default::default()
        });
        let _ = end_pass(&ctx);
        let mut late = egui::RawInput {
            screen_rect: Some(viewport()),
            time: Some(2.1),
            ..Default::default()
        };
        layout::route_pointer_before_pass(&ctx, &mut late);
        assert!(late
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::PointerButton { pressed: false, .. })));
    }

    #[test]
    fn overview_and_translation_scroll_at_minimum_window_height() {
        for page in [Page::Overview, Page::Translation] {
            let ctx = egui::Context::default();
            let mut vm = FrontendViewModel {
                active_page: page,
                translation_unsupported: false,
                overview_loading: false,
                ..Default::default()
            };
            if page == Page::Overview {
                vm.settings.activity_heatmap = true;
                vm.overview = Some(super::view_model::OverviewSummary {
                    asr_provider: "asr".into(),
                    llm_provider: "llm".into(),
                    asr_configured: true,
                    llm_configured: true,
                    chars_today: 42,
                    segments_today: 3,
                    duration_ms_today: 12_000,
                    avg_latency_ms: 1200,
                    history_total: 20,
                    recent: Vec::new(),
                    activity_daily: Vec::new(),
                    heatmap_year: 2026,
                    heatmap: (0..365)
                        .map(|day| super::view_model::OverviewHeatmapDay {
                            date: format!("2026-01-{day}"),
                            count: 1,
                        })
                        .collect(),
                });
            }
            let large = egui::vec2(1300.0, 835.0);
            let small = egui::vec2(960.0, 640.0);
            for frame in 0..6 {
                let size = if frame == 0 { large } else { small };
                let events = if frame >= 2 {
                    vec![
                        egui::Event::PointerMoved(egui::pos2(550.0, 390.0)),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -180.0),
                            phase: egui::TouchPhase::Move,
                            modifiers: egui::Modifiers::NONE,
                            source: egui::MouseWheelSource::Wheel,
                        },
                    ]
                } else {
                    vec![egui::Event::PointerMoved(egui::pos2(550.0, 390.0))]
                };
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                });
                render(&ctx, &mut vm, &mut Vec::new());
                let _ = end_pass(&ctx);
                if frame == 5 {
                    let id = if page == Page::Overview {
                        "overview-scroll-measure"
                    } else {
                        "main-scroll-measure"
                    };
                    let (content, visible, offset): (f32, f32, f32) = ctx.data(|data| {
                        data.get_temp(egui::Id::unique(id))
                            .expect("scroll container must exist")
                    });
                    assert!(
                        content > visible + 10.0,
                        "{page:?} has no scroll extent: {content} / {visible}"
                    );
                    assert!(
                        offset > 10.0,
                        "{page:?} did not scroll: {content} / {visible}, offset={offset}"
                    );
                }
            }
        }
    }

    #[test]
    fn translation_scroll_position_is_not_shared_with_other_pages() {
        fn paint(ctx: &egui::Context, vm: &mut FrontendViewModel, events: Vec<egui::Event>) -> f32 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 640.0),
                )),
                events,
                ..Default::default()
            });
            render(ctx, vm, &mut Vec::new());
            let _ = end_pass(ctx);
            ctx.data(|data| {
                data.get_temp::<(f32, f32, f32)>(egui::Id::unique("main-scroll-measure"))
                    .unwrap()
                    .2
            })
        }
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            active_page: Page::Translation,
            translation_unsupported: false,
            ..Default::default()
        };
        paint(
            &ctx,
            &mut vm,
            vec![egui::Event::PointerMoved(egui::pos2(530.0, 360.0))],
        );
        let mut scrolled = 0.0;
        for _ in 0..3 {
            scrolled = paint(
                &ctx,
                &mut vm,
                vec![
                    egui::Event::PointerMoved(egui::pos2(530.0, 360.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -130.0),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                        source: egui::MouseWheelSource::Wheel,
                    },
                ],
            );
        }
        assert!(scrolled > 1.0);
        vm.active_page = Page::Marketplace;
        paint(&ctx, &mut vm, Vec::new());
        let other = paint(&ctx, &mut vm, Vec::new());
        assert!(
            other < 1.0,
            "marketplace inherited translation scroll offset: {other}"
        );
        vm.active_page = Page::Translation;
        let restored = paint(&ctx, &mut vm, Vec::new());
        assert!(
            restored > 10.0,
            "translation lost its scroll position after switching pages: {scrolled} -> {restored}"
        );
    }

    #[test]
    fn translation_page_stays_inside_its_viewport_and_scrolls_after_a_shrink() {
        use openless_linux_egui::Lang;
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: Lang::ZhCn,
            active_page: Page::Translation,
            translation_unsupported: false,
            ..Default::default()
        };

        let mut scroll_needed = false;
        for (index, screen) in [
            egui::vec2(1400.0, 900.0),
            egui::vec2(1080.0, 700.0),
            egui::vec2(900.0, 520.0),
        ]
        .into_iter()
        .enumerate()
        {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
                ..Default::default()
            });
            let viewport = egui::Rect::from_min_size(
                egui::pos2(220.0, 56.0),
                egui::vec2((screen.x - 250.0).max(80.0), (screen.y - 80.0).max(80.0)),
            );
            let mut measured = None;
            egui::Area::new(egui::Id::unique(("translation-layout", index)))
                .fixed_pos(viewport.min)
                .show(&ctx, |ui| {
                    ui.set_min_size(viewport.size());
                    ui.set_max_size(viewport.size());
                    let output = egui::ScrollArea::vertical()
                        .id_salt("translation-layout-scroll")
                        .max_height(viewport.height())
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            translation::page(ui, &mut vm, &mut Vec::new());
                            ui.add_space(32.0);
                        });
                    measured = Some((output.content_size, output.inner_rect));
                });
            let (content, inner) = measured.expect("the page rendered into the area");
            let badge: egui::Rect = ctx.data(|data| {
                data.get_temp(egui::Id::unique("translation-style-badge"))
                    .expect("translation style has a badge")
            });
            assert!(
                badge.width() <= 180.0 && badge.height() <= 24.0,
                "badge stretched: {badge:?}"
            );
            assert!(
                badge.right() <= viewport.right() && badge.left() >= viewport.left(),
                "badge must remain inside the resized viewport: {badge:?} / {viewport:?}"
            );
            assert!(
                content.x <= inner.width() + 1.0,
                "the page must not exceed its viewport: content {content:?}, inner {inner:?}"
            );
            if content.y > inner.height() {
                scroll_needed = true;
            }
        }
        assert!(
            scroll_needed,
            "at the smallest window the page must be taller than the viewport so the \
             usage guide stays reachable by scrolling"
        );
    }

    #[test]
    fn quick_note_header_has_refresh_but_no_start_or_finish_recording_button() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            quick_note_recording: true,
            ..Default::default()
        };
        let output = run_pass(
            &ctx,
            egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            },
            |ui| history::page(ui, &mut vm, &mut Vec::new(), true),
        );
        let text = painted_text(&output);
        assert!(text.contains(openless_linux_egui::tr_l10n(vm.lang, "common.refresh")));
        assert!(!text.contains(openless_linux_egui::tr_l10n(vm.lang, "quickNote.start")));
        assert!(!text.contains(openless_linux_egui::tr_l10n(vm.lang, "quickNote.finish")));
        assert!(!text.contains(openless_linux_egui::tr_l10n(vm.lang, "common.clear")));
    }

    #[test]
    fn fixed_ui_keeps_the_parent_cursor_in_place() {
        let ctx = egui::Context::default();
        let _ = crate::ui::frontend::run_pass(
            &ctx,
            egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            },
            |ui| {
                ui.allocate_exact_size(egui::vec2(100.0, 10.0), egui::Sense::hover());
                let before = ui.next_widget_position();
                let rect = egui::Rect::from_min_size(before, egui::vec2(240.0, 120.0));
                layout::fixed_ui(ui, rect, "test-card", |ui| {
                    ui.label("card body");
                });
                assert_eq!(
                    ui.next_widget_position(),
                    before,
                    "fixed_ui must leave the parent layout cursor untouched"
                );
            },
        );
    }

    #[test]
    fn shell_paints_a_gray_sidebar_over_white_content_and_a_tinted_titlebar() {
        let ctx = egui::Context::default();
        frame(&ctx, Vec::new());
        frame(&ctx, Vec::new());
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        let mut vm = FrontendViewModel::default();
        let mut actions = Vec::new();
        render(&ctx, &mut vm, &mut actions);
        let output = crate::ui::frontend::end_pass(&ctx);

        let mut fills: Vec<(egui::Rect, egui::Color32)> = Vec::new();
        for clipped in &output.shapes {
            collect_rect_fills(&clipped.shape, &mut fills);
        }
        let window = layout::window_rect(&ctx);
        let body = layout::body_rect(&ctx);
        let sidebar_rect =
            egui::Rect::from_min_size(body.min, egui::vec2(layout::SIDEBAR_WIDTH, body.height()));
        let titlebar_rect = egui::Rect::from_min_max(
            window.min,
            egui::pos2(window.max.x, window.min.y + layout::TITLEBAR_HEIGHT),
        );
        let painted_with = |rect: egui::Rect, color: egui::Color32| {
            let [want_r, want_g, want_b, _] = color.to_srgba_unmultiplied();
            fills.iter().any(|(painted, fill)| {
                if *painted != rect {
                    return false;
                }
                let [r, g, b, _] = fill.to_srgba_unmultiplied();
                (r as i32 - want_r as i32).abs() <= 3
                    && (g as i32 - want_g as i32).abs() <= 3
                    && (b as i32 - want_b as i32).abs() <= 3
            })
        };
        assert!(
            painted_with(sidebar_rect, theme::SIDEBAR),
            "the sidebar column must be painted with the gray sidebar surface"
        );
        assert!(
            painted_with(body, theme::SURFACE),
            "the body must be painted white (content area), not canvas gray"
        );
        assert!(
            painted_with(titlebar_rect, theme::TITLEBAR),
            "the titlebar strip must use the tinted titlebar surface"
        );
        assert_ne!(theme::TITLEBAR, theme::SURFACE);
        assert_ne!(theme::SIDEBAR, theme::SURFACE);
    }

    fn collect_rect_fills(shape: &egui::Shape, out: &mut Vec<(egui::Rect, egui::Color32)>) {
        match shape {
            egui::Shape::Rect(rect) => out.push((rect.rect, rect.fill)),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect_rect_fills(shape, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn sidebar_navigation_receives_pointer_clicks_above_window_layers() {
        let ctx = egui::Context::default();

        frame(&ctx, Vec::new());
        frame(&ctx, Vec::new());

        let mut navigated = false;
        let mut y = 80.0;
        while y <= 320.0 && !navigated {
            let pointer = egui::pos2(50.0, y);
            if y == 80.0 {
                assert_eq!(
                    ctx.layer_id_at(pointer),
                    Some(egui::LayerId::new(
                        egui::Order::Middle,
                        egui::Id::unique("openless-sidebar"),
                    )),
                    "the sidebar must be the top input layer over its own column"
                );
            }
            frame(
                &ctx,
                vec![
                    egui::Event::PointerMoved(pointer),
                    egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let actions = frame(
                &ctx,
                vec![egui::Event::PointerButton {
                    pos: pointer,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            navigated = actions
                .iter()
                .any(|action| matches!(action, FrontendAction::Navigate(_)));
            y += 4.0;
        }
        assert!(
            navigated,
            "the foreground resize layer must not consume sidebar clicks"
        );
    }

    #[test]
    fn titlebar_close_control_receives_pointer_clicks() {
        let ctx = egui::Context::default();
        frame(&ctx, Vec::new());
        frame(&ctx, Vec::new());

        let pointer = egui::pos2(1214.0, 20.0);
        frame(
            &ctx,
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let actions = frame(
            &ctx,
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );

        assert!(
            actions
                .iter()
                .any(|action| matches!(action, FrontendAction::WindowClose)),
            "the titlebar container must not consume the close button click"
        );
    }

    #[test]
    fn style_cards_put_the_icon_picker_on_the_right_and_localize_builtin_copy() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Style,
            style_unsupported: false,
            ..Default::default()
        };
        vm.style_packs = [
            openless_core::PolishMode::Light,
            openless_core::PolishMode::Structured,
            openless_core::PolishMode::Formal,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, mode)| {
            let shipped = openless_core::builtin_style_pack_for_mode(mode);
            super::view_model::StylePack {
                id: shipped.id.clone(),
                icon_path: None,
                icon_data_url: None,
                base_mode: match mode {
                    openless_core::PolishMode::Raw => "raw",
                    openless_core::PolishMode::Light => "light",
                    openless_core::PolishMode::Structured => "structured",
                    openless_core::PolishMode::Formal => "formal",
                }
                .into(),
                name: shipped.name.clone(),
                description: shipped.description.clone(),
                tags: shipped.tags.clone(),
                is_builtin: true,
                enabled: true,
                is_active: index == 0,
                selection_active: false,
            }
        })
        .collect();

        let mut painted = String::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let output = crate::ui::frontend::end_pass(&ctx);
            painted = painted_text(&output);
        }

        let light_desc = openless_linux_egui::tr_l10n(zh, "style.modes.light.desc");
        assert!(
            painted.contains(light_desc),
            "the builtin card must show the localized mode description {light_desc:?}"
        );
        let shipped_light =
            openless_core::builtin_style_pack_for_mode(openless_core::PolishMode::Light);
        assert!(
            !painted.contains(&shipped_light.description),
            "the raw Core description must not be painted for a pristine builtin pack"
        );
        vm.lang = openless_linux_egui::Lang::En;
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let output = crate::ui::frontend::end_pass(&ctx);
            painted = painted_text(&output);
        }
        let en = openless_linux_egui::Lang::En;
        for key in [
            "style.modes.structured.desc",
            "style.pack.builtinTags.aiCoding",
            "style.pack.builtinTags.technicalStructure",
        ] {
            let expected = openless_linux_egui::tr_l10n(en, key);
            assert!(
                painted.contains(expected),
                "the card must paint the localized {key} ({expected:?})"
            );
        }
        let shipped_structured =
            openless_core::builtin_style_pack_for_mode(openless_core::PolishMode::Structured);
        assert!(
            !painted.contains(&shipped_structured.description),
            "the raw Core description must not survive translation"
        );
        assert!(
            !painted.contains(&shipped_structured.tags[0]),
            "the raw Core tag must not survive translation"
        );

        let published: Vec<(usize, egui::Rect, egui::Rect, String)> = ctx
            .data(|data| data.get_temp(egui::Id::unique("openless-style-card-icon-rects")))
            .expect("the style cards must publish their icon tiles");
        assert_eq!(
            published.len(),
            3,
            "every pack card must publish a tile: {published:?}"
        );
        for (index, icon, inner, name) in published {
            assert_eq!(icon.size(), egui::vec2(40.0, 40.0), "card {index} ({name})");
            assert_eq!(
                icon.right(),
                inner.right(),
                "card {index} ({name}) must pin the tile to the right edge"
            );
            assert_eq!(icon.top(), inner.top(), "card {index} ({name})");
        }
    }

    #[test]
    fn style_page_marks_only_the_active_pack_as_current() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let pack = |name: &str, is_active: bool| super::view_model::StylePack {
            icon_path: None,
            icon_data_url: None,
            base_mode: "light".into(),
            id: format!("pack-{name}"),
            enabled: true,
            name: name.to_string(),
            description: "sample description".to_string(),
            tags: vec!["light".to_string()],
            is_builtin: true,
            is_active,
            selection_active: false,
        };
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Style,
            style_unsupported: false,
            ..Default::default()
        };
        vm.style_packs = vec![
            pack("first", false),
            pack("second", true),
            pack("third", false),
        ];
        vm.style_selected = 0;

        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            let _ = crate::ui::frontend::end_pass(&ctx);
        }
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            ..Default::default()
        });
        let mut actions = Vec::new();
        render(&ctx, &mut vm, &mut actions);
        let output = crate::ui::frontend::end_pass(&ctx);
        let painted = painted_text(&output);

        let current = openless_linux_egui::tr_l10n(zh, "style.pack.current");
        let activate = openless_linux_egui::tr_l10n(zh, "style.pack.activate");
        assert_eq!(
            painted.matches(current).count(),
            2,
            "exactly one pack (badge + primary button) may read as current"
        );
        assert_eq!(
            painted.matches(activate).count(),
            2,
            "the two other packs offer an activate button"
        );
        assert!(
            painted.contains("first") && painted.contains("second") && painted.contains("third")
        );
    }

    #[test]
    fn the_settings_page_fills_the_content_area_across_resizes() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            ..Default::default()
        };
        for (width, height) in [
            (1240.0, 800.0),
            (900.0, 620.0),
            (1600.0, 1000.0),
            (1100.0, 900.0),
        ] {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                });
                let mut actions = Vec::new();
                render(&ctx, &mut vm, &mut actions);
                let _ = crate::ui::frontend::end_pass(&ctx);
            }
            let body = layout::body_rect(&ctx);
            let page = ctx
                .data(|data| {
                    data.get_temp::<egui::Rect>(egui::Id::unique("openless-settings-card-rect"))
                })
                .expect("the settings page must publish its surface rect");
            let expected = body;
            assert!(
                (page.min - expected.min).length() <= 1.5,
                "the settings sheet must start at the content origin at {width}x{height}: page={page:?} body={body:?}"
            );
            assert!(
                (page.size() - expected.size()).length() <= 1.5,
                "the settings sheet must fill the content area at {width}x{height}: page={page:?} body={body:?}"
            );
        }
    }

    fn overlay_frame(
        ctx: &egui::Context,
        vm: &mut FrontendViewModel,
        events: Vec<egui::Event>,
    ) -> Vec<FrontendAction> {
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(viewport()),
            events,
            ..Default::default()
        });
        let mut actions = Vec::new();
        render(ctx, vm, &mut actions);
        let _ = crate::ui::frontend::end_pass(ctx);
        actions
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CardPlacement {
        Centred,
        RightDocked,
    }

    fn assert_overlay_keeps_the_card_on_top(
        ctx: &egui::Context,
        vm: &mut FrontendViewModel,
        area_id: &str,
        card_rect_key: &str,
        placement: CardPlacement,
    ) {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique(area_id));
        for _ in 0..2 {
            overlay_frame(ctx, vm, Vec::new());
        }
        let body = layout::body_rect(ctx);
        let overlay = ctx
            .memory(|mem| mem.area_rect(egui::Id::unique(area_id)))
            .unwrap_or_else(|| panic!("{area_id} must exist while the overlay is open"));
        let card = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(card_rect_key)))
            .unwrap_or_else(|| {
                panic!("{card_rect_key} must be published while the overlay is open")
            });
        assert!(card.width() > 0.0 && card.height() > 0.0, "{card:?}");
        assert!(
            body.contains_rect(overlay),
            "the mask {overlay:?} must stay inside the content area {body:?}"
        );
        assert!(
            overlay.contains_rect(card),
            "the card {card:?} must sit inside its mask {overlay:?}"
        );
        match placement {
            CardPlacement::Centred => {
                assert!(
                    (card.center().x - overlay.center().x).abs() <= 1.5,
                    "card must be horizontally centred: {card:?} in {overlay:?}"
                );
                assert!(
                    (card.center().y - overlay.center().y).abs() <= 1.5,
                    "card must be vertically centred: {card:?} in {overlay:?}"
                );
            }
            CardPlacement::RightDocked => {
                assert!(
                    (card.right() - (overlay.right() - 16.0)).abs() <= 1.5,
                    "the drawer must dock 16px from the right edge: {card:?} in {overlay:?}"
                );
                assert!(
                    (card.left() - (overlay.right() - 16.0 - 760.0)).abs() <= 1.5,
                    "the drawer must be min(760px, …) wide: {card:?} in {overlay:?}"
                );
                assert!(
                    (card.top() - (overlay.top() + 16.0)).abs() <= 1.5
                        && (card.bottom() - (overlay.bottom() - 16.0)).abs() <= 1.5,
                    "the drawer must keep a 16px inset vertically: {card:?} in {overlay:?}"
                );
            }
        }
        assert_eq!(
            ctx.layer_id_at(card.center()),
            Some(layer),
            "{area_id}: the card must live in the modal's own layer"
        );
        let mask = match placement {
            CardPlacement::Centred => egui::pos2(overlay.center().x, overlay.top() + 6.0),
            CardPlacement::RightDocked => egui::pos2(overlay.left() + 20.0, overlay.center().y),
        };
        assert!(
            !card.contains(mask) && overlay.contains(mask),
            "probe {mask:?} must be on the mask, not on the card {card:?}"
        );
        assert_eq!(
            ctx.layer_id_at(mask),
            Some(layer),
            "{area_id}: the mask must swallow input instead of letting it reach the page below"
        );
        overlay_frame(
            ctx,
            vm,
            vec![
                egui::Event::PointerMoved(mask),
                egui::Event::PointerButton {
                    pos: mask,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        overlay_frame(
            ctx,
            vm,
            vec![egui::Event::PointerButton {
                pos: mask,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let after = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(card_rect_key)))
            .unwrap_or_else(|| panic!("{card_rect_key} must stay published"));
        assert_eq!(
            after, card,
            "{area_id}: clicking the mask must not move the card"
        );
        assert_eq!(
            ctx.layer_id_at(card.center()),
            Some(layer),
            "{area_id}: clicking the mask must not raise it above the card"
        );
    }

    #[test]
    fn marketplace_detail_overlay_is_one_layer() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Marketplace,
            marketplace_loading: false,
            marketplace_unsupported: false,
            ..Default::default()
        };
        vm.marketplace_packs = vec![super::view_model::MarketplacePack {
            id: "overlay-fixture-id".to_string(),
            name: "overlay-fixture".to_string(),
            version: "1.0.0".to_string(),
            description: "fixture for the marketplace detail overlay test".to_string(),
            mode: "dictation".to_string(),
            author: "tester".to_string(),
            origin_author_login: None,
            tags: Vec::new(),
            likes: 1,
            downloads: 2,
            liked: false,
        }];
        vm.marketplace_selected = Some(0);
        assert_overlay_keeps_the_card_on_top(
            &ctx,
            &mut vm,
            "openless-marketplace-detail-modal",
            "openless-marketplace-detail-card-rect",
            CardPlacement::Centred,
        );
    }

    #[test]
    fn marketplace_mine_modal_matches_the_tauri_header_geometry() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Marketplace,
            marketplace_loading: false,
            marketplace_unsupported: false,
            marketplace_mine_open: true,
            marketplace_mine_loading: false,
            marketplace_signed_in: false,
            ..Default::default()
        };
        for _ in 0..2 {
            overlay_frame(&ctx, &mut vm, Vec::new());
        }
        let body = layout::body_rect(&ctx);
        let card = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::unique("openless-marketplace-mine-card-rect"))
            })
            .expect("the my-packs card rect must be published while open");
        assert!(body.contains_rect(card), "card={card:?} body={body:?}");
        assert!((card.width() - 560.0).abs() <= 2.0);
        assert!((card.height() - 300.0).abs() <= 2.0);
        assert_eq!(
            ctx.layer_id_at(card.center()),
            Some(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("openless-marketplace-mine-modal"),
            ))
        );
    }

    #[test]
    fn style_editor_overlay_is_one_layer() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::Style,
            style_unsupported: false,
            style_editor_open: true,
            ..Default::default()
        };
        assert_overlay_keeps_the_card_on_top(
            &ctx,
            &mut vm,
            "openless-style-editor-modal",
            "openless-style-editor-card-rect",
            CardPlacement::RightDocked,
        );
    }

    #[test]
    fn style_editor_uses_the_published_live_blur_under_its_tint() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            active_page: Page::Style,
            style_unsupported: false,
            style_editor_open: true,
            ..Default::default()
        };
        let mut output = None;
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            crate::ui::backdrop::publish(&ctx, Some(egui::TextureId::User(42)));
            render(&ctx, &mut vm, &mut Vec::new());
            output = Some(end_pass(&ctx));
        }
        let output = output.unwrap();
        let body = layout::body_rect(&ctx);
        fn collect_textured(shape: &egui::Shape, out: &mut Vec<(egui::Rect, egui::TextureId)>) {
            match shape {
                egui::Shape::Rect(rect) => {
                    if let Some(brush) = &rect.brush {
                        out.push((rect.rect, brush.fill_texture_id));
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect_textured(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut textured = Vec::new();
        for clipped in &output.shapes {
            collect_textured(&clipped.shape, &mut textured);
        }
        assert!(
            textured.iter().any(|(rect, texture)| {
                *texture == egui::TextureId::User(42)
                    && *rect
                        == egui::Rect::from_min_max(
                            egui::pos2(body.left() + layout::SIDEBAR_WIDTH, body.top()),
                            body.max,
                        )
            }),
            "style editor should draw the current-frame blurred backdrop: {textured:?}"
        );
    }

    #[test]
    fn style_editor_form_starts_below_header_and_inside_drawer() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            active_page: Page::Style,
            style_unsupported: false,
            style_editor_open: true,
            style_name: "GEOMETRY_NAME_SENTINEL".into(),
            ..Default::default()
        };
        let mut output = None;
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut Vec::new());
            output = Some(end_pass(&ctx));
        }
        let output = output.unwrap();
        let card: egui::Rect = ctx.data(|data| {
            data.get_temp(egui::Id::unique("openless-style-editor-card-rect"))
                .unwrap()
        });
        let scroll: egui::Rect = ctx.data(|data| {
            data.get_temp(egui::Id::unique("style-editor-scroll-rect"))
                .unwrap()
        });
        assert!(
            scroll.top() >= card.top() + 78.0 - 1.0,
            "form overlaps the fixed header: {scroll:?}, {card:?}"
        );
        assert!(
            scroll.bottom() <= card.bottom() + 1.0,
            "form extends beyond drawer: {scroll:?}, {card:?}"
        );
        fn collect(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(text) => out.push((text.galley.text().to_string(), text.pos)),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut text = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut text);
        }
        let label = |key| openless_linux_egui::tr_l10n(vm.lang, key);
        let name = label("style.pack.fieldName");
        let description = label("style.pack.fieldDescription");
        let prompt = label("style.pack.dictation_prompt_title");
        let targets = [
            name,
            label("style.pack.fieldAuthor"),
            label("style.pack.fieldVersion"),
            label("style.pack.fieldTags"),
            description,
            label("style.pack.fieldModel"),
            prompt,
            "GEOMETRY_NAME_SENTINEL",
        ];
        let positions: Vec<_> = text
            .iter()
            .filter(|(s, _)| targets.contains(&s.as_str()))
            .collect();
        assert!(positions.len() >= 7, "missing editor fields: {positions:?}");
        assert!(
            positions
                .iter()
                .all(|(_, p)| p.x >= card.left() + 16.0 && p.y >= scroll.top()),
            "fields escape inset or overlap header: {positions:?}; {card:?}, {scroll:?}"
        );
        let position = |label: &str| positions.iter().find(|(s, _)| s == label).unwrap().1;
        assert!(position(name).y < scroll.top() + 120.0);
        assert!((position(name).y - position(label("style.pack.fieldAuthor")).y).abs() < 2.0);
        assert!((position(name).y - position(label("style.pack.fieldVersion")).y).abs() < 2.0);
        assert!(position(label("style.pack.fieldTags")).y > position(name).y + 40.0);
        assert!(position(description).y < scroll.top() + 290.0);
        assert!(
            position(prompt).y < scroll.bottom(),
            "prompt should be visible without scrolling past a blank header"
        );
        fn collect_inputs(shape: &egui::Shape, borders: &mut Vec<(egui::Rect, egui::Stroke)>) {
            match shape {
                egui::Shape::Rect(rect)
                    if rect.rect.width() > 180.0 && rect.rect.height() >= 30.0 =>
                {
                    borders.push((rect.rect, rect.stroke));
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect_inputs(shape, borders);
                    }
                }
                _ => {}
            }
        }
        let mut borders = Vec::new();
        for clipped in &output.shapes {
            collect_inputs(&clipped.shape, &mut borders);
        }
        let editor_borders: Vec<_> = borders
            .iter()
            .filter(|(rect, stroke)| {
                rect.left() >= card.left() + 16.0
                    && rect.width() < card.width() - 20.0
                    && card.contains(rect.center())
                    && stroke.width >= 0.5
                    && stroke.color.a() >= 50
            })
            .collect();
        assert!(
            editor_borders.len() >= 7,
            "editor inputs and textareas need visible outlines, got {borders:?}"
        );
        assert!(
            editor_borders
                .iter()
                .all(|(rect, _)| rect.right() <= card.right() + 1.0),
            "editor content must keep a right inset: {editor_borders:?}, card={card:?}"
        );
    }

    #[test]
    fn style_editor_long_text_scrolls_within_fixed_height_inputs() {
        fn measure(selection: bool, long: bool) -> (f32, Vec<(f32, f32, f32)>) {
            let ctx = egui::Context::default();
            let paragraphs = (0..100)
                .map(|i| format!("paragraph {i}: some long text to wrap across the field width\n"))
                .collect::<String>();
            let mut vm = FrontendViewModel {
                active_page: Page::Style,
                style_unsupported: false,
                style_editor_open: true,
                style_selection_workflow: selection,
                style_description: if long {
                    paragraphs.clone()
                } else {
                    String::new()
                },
                style_prompt: if long {
                    paragraphs.clone()
                } else {
                    String::new()
                },
                style_selection_prompt: if long {
                    paragraphs.clone()
                } else {
                    String::new()
                },
                style_voice_edit_prompt: if long { paragraphs } else { String::new() },
                ..Default::default()
            };
            for _ in 0..2 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(viewport()),
                    ..Default::default()
                });
                render(&ctx, &mut vm, &mut Vec::new());
                let _ = end_pass(&ctx);
            }
            let content = ctx.data(|data| {
                data.get_temp::<f32>(egui::Id::unique("style-editor-scroll-content-height"))
                    .unwrap()
            });
            let fields = if selection {
                ["description", "selection-prompt", "voice-edit-prompt"].to_vec()
            } else {
                ["description", "dictation-prompt"].to_vec()
            };
            let measures = fields
                .iter()
                .map(|id| {
                    ctx.data(|data| {
                        data.get_temp::<(f32, f32, f32)>(egui::Id::unique((
                            "style-editor-textarea-measure",
                            id,
                        )))
                        .unwrap()
                    })
                })
                .collect();
            (content, measures)
        }
        for selection in [false, true] {
            let (empty_height, empty) = measure(selection, false);
            let (long_height, long) = measure(selection, true);
            assert!(
                (long_height - empty_height).abs() < 10.0,
                "long text stretched the drawer: {empty_height} -> {long_height}"
            );
            let expected = if selection {
                vec![64.0, 128.0, 128.0]
            } else {
                vec![64.0, 188.0]
            };
            for ((empty_field, long_field), expected_height) in
                empty.iter().zip(&long).zip(expected)
            {
                assert!(
                    (long_field.1 - expected_height).abs() < 2.0,
                    "wrong fixed field viewport: {long_field:?}"
                );
                assert!((empty_field.1 - long_field.1).abs() < 1.0);
                assert!(
                    long_field.0 > long_field.1 + 100.0,
                    "long text must remain scrollable inside input: {long_field:?}"
                );
            }
        }
    }

    #[test]
    fn style_editor_wheel_over_long_prompt_scrolls_input_not_drawer() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            active_page: Page::Style,
            style_unsupported: false,
            style_editor_open: true,
            style_prompt: "long prompt line\n".repeat(100),
            ..Default::default()
        };
        for frame in 0..6 {
            let rect: egui::Rect = ctx
                .data(|data| {
                    data.get_temp(egui::Id::unique((
                        "style-editor-textarea-rect",
                        "dictation-prompt",
                    )))
                })
                .unwrap_or(egui::Rect::from_min_size(
                    egui::pos2(750.0, 650.0),
                    egui::vec2(200.0, 100.0),
                ));
            let events = if frame >= 2 {
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -100.0),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                        source: egui::MouseWheelSource::Wheel,
                    },
                ]
            } else {
                Vec::new()
            };
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                events,
                ..Default::default()
            });
            render(&ctx, &mut vm, &mut Vec::new());
            let _ = end_pass(&ctx);
        }
        let (_, visible, offset): (f32, f32, f32) = ctx.data(|data| {
            data.get_temp(egui::Id::unique((
                "style-editor-textarea-measure",
                "dictation-prompt",
            )))
            .unwrap()
        });
        assert!(
            offset > 20.0,
            "wheel did not scroll the bounded prompt: visible={visible}, offset={offset}"
        );
        let outer: f32 = ctx.data(|data| {
            data.get_temp(egui::Id::unique("style-editor-scroll-offset"))
                .unwrap()
        });
        assert!(
            outer < 2.0,
            "wheel over the prompt scrolled the drawer: {outer}"
        );
    }

    #[test]
    fn style_editor_drawer_follows_the_workflow_and_the_pack_kind() {
        let zh = openless_linux_egui::Lang::ZhCn;
        let ctx = egui::Context::default();

        let mut dictation = FrontendViewModel {
            lang: zh,
            active_page: Page::Style,
            style_unsupported: false,
            style_editor_open: true,
            style_editor_id: "builtin-light".to_string(),
            style_editor_builtin: true,
            style_editor_dirty: true,
            ..Default::default()
        };
        let mut lines = Vec::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut dictation, &mut actions);
            lines = painted_text(&crate::ui::frontend::end_pass(&ctx))
                .lines()
                .map(|line| line.trim().to_string())
                .collect();
        }
        let has = |key: &'static str| {
            let label = openless_linux_egui::tr_l10n(zh, key);
            assert!(
                lines.iter().any(|line| line == label),
                "{key} ({label:?}) must be painted in {lines:?}"
            );
        };
        has("style.pack.editorTitle");
        has("style.pack.dictationPromptEditorDesc");
        has("style.pack.dictation_prompt_title");
        has("style.pack.resetBuiltin");
        has("style.pack.unsaved");
        assert!(
            !lines.iter().any(|line| {
                line == openless_linux_egui::tr_l10n(zh, "style.pack.voiceEditPromptTitle")
            }),
            "the dictation workflow must not show the selection-voice prompt"
        );
        assert!(
            !lines.iter().any(|line| {
                line == openless_linux_egui::tr_l10n(zh, "style.pack.deleteImported")
            }),
            "a built-in pack is reset, never deleted"
        );

        let mut selection = FrontendViewModel {
            lang: zh,
            active_page: Page::Style,
            style_unsupported: false,
            style_editor_open: true,
            style_editor_id: "custom-legal".to_string(),
            style_editor_builtin: false,
            style_selection_workflow: true,
            ..Default::default()
        };
        let mut selection_lines = Vec::new();
        for frame in 0..6 {
            let events = if frame >= 2 {
                vec![
                    egui::Event::PointerMoved(egui::pos2(1000.0, 550.0)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -220.0),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                        source: egui::MouseWheelSource::Wheel,
                    },
                ]
            } else {
                Vec::new()
            };
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                events,
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut selection, &mut actions);
            selection_lines.extend(
                painted_text(&crate::ui::frontend::end_pass(&ctx))
                    .lines()
                    .map(|line| line.trim().to_string()),
            );
        }
        lines = selection_lines;
        let has_selection = |key: &'static str| {
            let label = openless_linux_egui::tr_l10n(zh, key);
            assert!(
                lines.iter().any(|line| line == label),
                "{key} ({label:?}) must be painted in {lines:?}"
            );
        };
        has_selection("style.pack.selectionPromptEditorDesc");
        has_selection("style.pack.selectionPromptTitle");
        has_selection("style.pack.voiceEditPromptTitle");
        has_selection("style.pack.deleteImported");
        assert!(
            !lines.iter().any(|line| {
                line == openless_linux_egui::tr_l10n(zh, "style.pack.resetBuiltin")
            }),
            "an imported pack is deleted, never reset"
        );
    }

    #[test]
    fn history_confirm_overlay_is_one_layer() {
        let ctx = egui::Context::default();
        let mut vm = FrontendViewModel {
            lang: openless_linux_egui::Lang::ZhCn,
            active_page: Page::History,
            ..Default::default()
        };
        vm.history_confirm = Some(super::view_model::HistoryConfirm::Clear);
        assert_overlay_keeps_the_card_on_top(
            &ctx,
            &mut vm,
            "openless-history-confirm",
            "openless-history-confirm-card-rect",
            CardPlacement::Centred,
        );
    }

    #[test]
    fn the_window_edges_show_a_resize_cursor_on_hover() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 800.0));
        let window = screen.shrink(6.0);
        let probes = [
            (
                egui::pos2(window.left() + 2.0, window.center().y),
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                egui::pos2(window.center().x, window.bottom() - 2.0),
                egui::CursorIcon::ResizeVertical,
            ),
            (
                egui::pos2(window.right() - 4.0, window.bottom() - 4.0),
                egui::CursorIcon::ResizeNwSe,
            ),
            (
                egui::pos2(window.right() - 4.0, window.top() + 4.0),
                egui::CursorIcon::ResizeNeSw,
            ),
        ];
        for (position, expected) in probes {
            let mut icon = egui::CursorIcon::Default;
            for _ in 0..3 {
                ctx.begin_pass(egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(position)],
                    ..Default::default()
                });
                layout::resize_handles(&ctx);
                icon = crate::ui::frontend::end_pass(&ctx)
                    .platform_output
                    .cursor_icon;
            }
            assert_eq!(
                icon, expected,
                "hovering {position:?} must show {expected:?}, got {icon:?}"
            );
        }
    }

    #[test]
    fn the_settings_overlay_has_no_separate_title_bar() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let settings_label = openless_linux_egui::tr_l10n(zh, "nav.settings");
        let auto_save = openless_linux_egui::tr_l10n(zh, "modal.auto_save_hint");
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            ..Default::default()
        };
        let mut painted = String::new();
        for _ in 0..2 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
        }
        let standalone_titles = painted
            .lines()
            .filter(|line| line.trim() == settings_label)
            .count();
        assert_eq!(
            standalone_titles, 1,
            "the overlay must not draw its own settings title (only the sidebar entry may say it): {painted}"
        );
        assert!(
            painted.contains(openless_linux_egui::tr_l10n(zh, "modal.sections.general")),
            "the content pane still owns the section title: {painted}"
        );
        assert!(
            painted.contains(auto_save),
            "the auto-save hint belongs to the content pane's own header row: {painted}"
        );
    }

    #[test]
    fn the_recording_section_renders_the_rows_the_user_asked_for() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::Settings,
            settings_open: true,
            ..Default::default()
        };
        vm.dictation_hotkey = "Alt+A".to_string();
        vm.settings.microphone_options = vec!["USB microphone".to_string()];
        let mut painted = String::new();
        for frame in 0..8 {
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(900.0, 500.0))];
            if frame == 2 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -240.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::default(),
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                events,
                ..Default::default()
            });
            let mut actions = Vec::new();
            render(&ctx, &mut vm, &mut actions);
            painted.push_str(&painted_text(&crate::ui::frontend::end_pass(&ctx)));
        }
        for key in [
            "settings.recording.hotkey_label",
            "settings.recording.microphone_label",
            "settings.recording.capsule_label",
            "settings.recording.capsule_style_label",
            "settings.recording.audio_cue_label",
            "settings.recording.audio_cue_preview",
        ] {
            let label = openless_linux_egui::tr_l10n(zh, key);
            assert!(
                painted.contains(label),
                "missing {key} ({label}) in {painted}"
            );
        }
        assert!(
            !painted.contains(openless_linux_egui::tr_l10n(
                zh,
                "settings.recording.microphone_load_error"
            )),
            "no microphone error line may be painted without an error: {painted}"
        );
    }

    #[test]
    fn the_collapsible_group_header_toggles_on_click() {
        let ctx = egui::Context::default();
        let mut painted;
        let mut states = Vec::new();
        for frame in 0..4 {
            let events = if frame == 1 {
                vec![egui::Event::PointerMoved(egui::pos2(120.0, 30.0))]
            } else if frame == 2 {
                vec![egui::Event::PointerButton {
                    pos: egui::pos2(120.0, 30.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                }]
            } else if frame == 3 {
                vec![egui::Event::PointerButton {
                    pos: egui::pos2(120.0, 30.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                }]
            } else {
                Vec::new()
            };
            let output = crate::ui::frontend::run_pass(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::settings::test_group_toggle(ui);
                },
            );
            painted = painted_text(&output);
            states.push(painted.contains("GROUPCONTENT"));
        }
        assert!(states[0], "collapsible groups start expanded, like Tauri");
        assert!(
            !states[3],
            "the group must collapse after its header is clicked: states={states:?}"
        );
    }

    #[test]
    fn the_titlebar_press_starts_a_window_drag() {
        let ctx = egui::Context::default();
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 800.0));
        let mut started = false;
        for frame in 0..3 {
            let events = if frame == 1 {
                vec![egui::Event::PointerMoved(egui::pos2(600.0, 25.0))]
            } else if frame == 2 {
                vec![egui::Event::PointerButton {
                    pos: egui::pos2(600.0, 25.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                }]
            } else {
                Vec::new()
            };
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(window),
                events,
                ..Default::default()
            });
            let mut actions = Vec::new();
            layout::titlebar(&ctx, &mut actions);
            let output = crate::ui::frontend::end_pass(&ctx);
            for commands in output.viewport_output.values() {
                if commands
                    .commands
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
                {
                    started = true;
                }
            }
        }
        assert!(
            started,
            "pressing the titlebar must emit ViewportCommand::StartDrag"
        );
    }

    #[test]
    fn the_titlebar_keeps_asking_while_the_window_is_unfocused() {
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1240.0, 800.0));
        let press = egui::Event::PointerButton {
            pos: egui::pos2(600.0, 25.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        };

        let run = |focused: Option<bool>, frames: usize| -> Vec<bool> {
            let ctx = egui::Context::default();
            let mut per_frame = Vec::new();
            for frame in 0..frames {
                let events = if frame == 1 {
                    vec![egui::Event::PointerMoved(egui::pos2(600.0, 25.0))]
                } else if frame == 2 {
                    vec![press.clone()]
                } else {
                    Vec::new()
                };
                let mut raw = egui::RawInput {
                    screen_rect: Some(window),
                    events,
                    ..Default::default()
                };
                raw.viewports.insert(
                    raw.viewport_id,
                    egui::ViewportInfo {
                        focused,
                        ..Default::default()
                    },
                );
                ctx.begin_pass(raw);
                let mut actions = Vec::new();
                layout::titlebar(&ctx, &mut actions);
                let output = crate::ui::frontend::end_pass(&ctx);
                per_frame.push(output.viewport_output.values().any(|commands| {
                    commands
                        .commands
                        .iter()
                        .any(|command| matches!(command, egui::ViewportCommand::StartDrag))
                }));
            }
            per_frame
        };

        let unfocused = run(Some(false), 5);
        assert!(unfocused[2], "the press frame must ask for the drag");
        assert!(
            unfocused[3] && unfocused[4],
            "while unfocused the titlebar must keep asking: {unfocused:?}"
        );
        let focused = run(Some(true), 5);
        assert!(focused[2], "the press frame must ask for the drag");
        assert!(
            !focused[3] && !focused[4],
            "a focused window must not re-ask every frame: {focused:?}"
        );
    }
    #[test]
    fn history_page_paints_the_paging_footer_when_more_entries_exist() {
        let ctx = egui::Context::default();
        let zh = openless_linux_egui::Lang::ZhCn;
        let mut vm = FrontendViewModel {
            lang: zh,
            active_page: Page::History,
            history_loading: false,
            history_list_total: 1_234,
            history_entries: vec![super::view_model::HistoryEntry {
                id: "a".into(),
                created_at: "2026-01-15T12:34:00+00:00".into(),
                mode: super::view_model::OverviewMode::Raw,
                style_label: "raw".into(),
                raw_transcript: "kept transcript".into(),
                final_text: "kept final".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut painted = String::new();
        let mut actions = Vec::new();
        for _ in 0..3 {
            ctx.begin_pass(egui::RawInput {
                screen_rect: Some(viewport()),
                ..Default::default()
            });
            actions.clear();
            render(&ctx, &mut vm, &mut actions);
            painted = painted_text(&crate::ui::frontend::end_pass(&ctx));
        }
        let expected = openless_linux_egui::fmt_l10n(zh, "common.loaded_of_total", &[&1, &1_234]);
        assert!(
            painted.contains(&expected),
            "the history page must show paging progress ({expected:?}): {painted}"
        );
        assert!(
            painted.contains(openless_linux_egui::tr_l10n(zh, "common.load_more")),
            "the history page must offer the way to load the rest"
        );
    }
}
