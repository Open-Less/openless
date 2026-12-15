use super::Settings;
use crate::{icons, ui as design, View};
use egui::{
    vec2, Align2, FontId, Frame, Key, Margin, Modifiers, Panel, Rect, Response, Sense, Ui, Vec2,
};

#[derive(Clone, Copy)]
struct Entry {
    id: &'static str,
    section: &'static str,
    title: &'static str,
    description: &'static str,
    keywords: &'static str,
    icon: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/settings.rs"));

type Route = (&'static str, Option<&'static str>);

#[derive(Default)]
struct Transition {
    painted: Option<Route>,
    target: Option<Route>,
    started: Option<f64>,
}

impl Transition {
    fn frame(&mut self, ui: &Ui, target: Route, searching: bool) -> (Route, f32) {
        let now = ui.ctx().time();
        if searching || ui.style().animation_time == 0.0 || self.painted.is_none() {
            self.painted = (!searching).then_some(target);
            self.target = self.painted;
            self.started = None;
            return (target, 0.0);
        }
        if self.target != Some(target) {
            self.target = Some(target);
            self.started = (self.painted != Some(target)).then_some(now);
        }
        let Some(start) = self.started else {
            return (target, 0.0);
        };
        // Only one page owns input, focus and draft updates at any point in the transition.
        // Uses `EASE_IN` exit (60ms) + `EASE_OUT_STRONG` enter (150ms) with zero overshoot (`vibedesign.tips` No. 011).
        const EXIT_SECS: f32 = 0.06;
        const ENTER_SECS: f32 = 0.15;
        let elapsed = (now - start) as f32;
        if elapsed >= EXIT_SECS + ENTER_SECS {
            self.started = None;
            self.painted = Some(target);
            return (target, 0.0);
        }
        ui.ctx().request_repaint();
        if elapsed < EXIT_SECS {
            let p = (elapsed / EXIT_SECS).clamp(0.0, 1.0);
            (
                self.painted.unwrap_or(target),
                -crate::motion::bezier(p, crate::motion::EASE_IN),
            )
        } else {
            self.painted = Some(target);
            let p = ((elapsed - EXIT_SECS) / ENTER_SECS).clamp(0.0, 1.0);
            (
                target,
                1.0 - crate::motion::bezier(p, crate::motion::EASE_OUT_STRONG),
            )
        }
    }
}

pub(super) struct Navigation {
    section: &'static str,
    page: Option<&'static str>,
    query: String,
    focus_search: bool,
    return_to: Option<&'static str>,
    cursor: usize,
    transition: Transition,
    pub(super) selection_open: bool,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            section: "general",
            page: None,
            query: String::new(),
            focus_search: true,
            return_to: None,
            cursor: 0,
            transition: Transition::default(),
            selection_open: false,
        }
    }
}

impl Navigation {
    fn back(&mut self) -> bool {
        if !self.query.is_empty() {
            self.query.clear();
            self.focus_search = true;
        } else if let Some(page) = self.page.take() {
            self.return_to = Some(page);
        } else {
            return true;
        }
        false
    }

    fn rail(&mut self, ui: &mut Ui, view: &View<'_>, compact: bool, locked: bool) -> bool {
        let mut close = false;
        let padding = Margin {
            top: if cfg!(target_os = "macos") { 48 } else { 20 },
            bottom: if cfg!(target_os = "macos") { 16 } else { 20 },
            left: 12,
            right: 12,
        };
        let frame = Frame::new().fill(design::sidebar(ui));
        if compact {
            Panel::top("settings-compact")
                .frame(frame.inner_margin(padding))
                .show(ui, |ui| {
                    if locked {
                        ui.disable();
                    }
                    ui.horizontal_wrapped(|ui| {
                        close = ui.button(view.t("uiRefinement.back")).clicked();
                        ui.menu_button(view.t("modal.categoriesLabel"), |ui| {
                            ui.set_width(218.0_f32.min(ui.ctx().content_rect().width() - 48.0));
                            egui::ScrollArea::vertical()
                                .max_height((ui.ctx().content_rect().height() - 150.0).max(100.0))
                                .show(ui, |ui| {
                                    self.sections(ui, view, true);
                                    Self::links(ui, view);
                                });
                        });
                    });
                    self.search_box(ui, view);
                });
        } else {
            let width = (ui.available_width() * 0.28).clamp(226.0, 248.0);
            Panel::left("settings-rail")
                .exact_size(width)
                .resizable(false)
                .show_separator_line(false)
                .frame(frame)
                .show(ui, |ui| {
                    if locked {
                        ui.disable();
                    }
                    // Auto-hiding floating scrollbar + dynamic edge fade masks (`vibedesign.tips` No. 008 & 029).
                    let rail_bg = design::sidebar(ui);
                    let rail_scroll = egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .id_salt("settings-rail-scroll")
                        .show(ui, |ui| {
                            Frame::new().inner_margin(padding).show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                close = rail_row(
                                    ui,
                                    view.t("uiRefinement.back"),
                                    "chevLeft",
                                    false,
                                    false,
                                    36.0,
                                    true,
                                )
                                .clicked();
                                ui.add_space(18.0);
                                self.search_box(ui, view);
                                ui.add_space(12.0);
                                self.sections(ui, view, false);
                                Self::links(ui, view);
                            });
                        });
                    design::scroll_fade_masks(ui, &rail_scroll, rail_bg, 24.0);
                });
        }
        close
    }

    fn sections(&mut self, ui: &mut Ui, view: &View<'_>, menu: bool) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let indicator = (!menu).then(|| ui.painter().add(egui::Shape::Noop));
        let mut active_target = None;
        for (index, entry) in SECTIONS
            .iter()
            .filter(|entry| available(entry, view))
            .enumerate()
        {
            if index > 0 {
                ui.add_space(4.0);
            }
            let selected = self.section == entry.id && self.query.trim().is_empty();
            let height = if menu { 36.0 } else { 43.0 };
            let resp = rail_row(
                ui,
                view.t(entry.title),
                entry.icon,
                selected,
                false,
                height,
                menu,
            );
            if selected && !menu {
                active_target = Some((resp.id, resp.rect));
            }
            if resp.clicked() {
                self.section = entry.id;
                self.page = None;
                self.return_to = None;
                self.query.clear();
                if menu {
                    ui.close();
                }
            }
        }
        if let (Some(slot), Some((id, rect))) = (indicator, active_target) {
            let animated = crate::motion::selection_rect(ui, id, rect);
            ui.painter().set(
                slot,
                egui::Shape::rect_filled(
                    animated,
                    12,
                    ui.visuals().widgets.inactive.weak_bg_fill,
                ),
            );
        }
    }

    fn links(ui: &mut Ui, view: &View<'_>) {
        ui.add_space(32.0);
        let (_, divider) = ui.allocate_space(vec2(ui.available_width(), 0.5));
        let line = if ui.visuals().dark_mode {
            egui::Color32::from_rgb(31, 31, 35)
        } else {
            egui::Color32::from_rgb(244, 244, 245)
        };
        ui.painter().hline(
            divider.x_range(),
            divider.center().y,
            egui::Stroke::new(0.5, line),
        );
        ui.add_space(16.0);
        let docs = if view.locale == "zh-CN" {
            "https://openless.top/zh/docs/"
        } else {
            "https://openless.top/en/docs/"
        };
        for (index, (key, icon, link)) in [
            ("modal.sections.helpCenter", "help", docs),
            (
                "modal.sections.releaseNotes",
                "doc",
                "https://github.com/Open-Less/openless/releases",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if index > 0 {
                ui.add_space(4.0);
            }
            if rail_row(ui, view.t(key), icon, false, true, 34.0, true).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
        }
    }

    fn search_box(&mut self, ui: &mut Ui, view: &View<'_>) {
        let result = design::search(
            ui,
            &mut self.query,
            view.t("modal.searchPlaceholder"),
            view.t("modal.clearSearch"),
            std::mem::take(&mut self.focus_search),
        );
        if result.changed() {
            self.cursor = 0;
        }
    }
}

fn rail_row(
    ui: &mut Ui,
    label: &str,
    icon: &str,
    selected: bool,
    link: bool,
    height: f32,
    paint_selected: bool,
) -> Response {
    let large = !link && icon != "chevLeft";
    let icon_size = if link { 14.0 } else { 16.0 };
    let inset = if large { 12.0 } else { 10.0 };
    let start = inset + icon_size + 10.0;
    let end = if link { inset + 11.0 + 10.0 } else { inset };
    let width = ui.available_width();
    // Uniform 14px font size eliminates vertical/horizontal layout shift on selection (`vibedesign.tips` No. 028).
    let font = if selected {
        design::semibold(14.0)
    } else {
        design::medium(14.0)
    };
    let galley = ui.painter().layout(
        label.to_owned(),
        font,
        egui::Color32::PLACEHOLDER,
        (width - start - end).max(1.0),
    );
    let height = height.max(galley.size().y + if large { 22.0 } else { 14.0 });
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    design::hover(ui, &response, selected && paint_selected, 12);
    let ink = if selected || response.hovered() {
        ui.visuals().text_color()
    } else {
        design::dim(ui)
    };
    icons::paint(
        ui,
        icon,
        rect.left_center() + vec2(inset + icon_size / 2.0, 0.0),
        icon_size,
        ink,
    );
    ui.painter().galley(
        rect.left_center() + vec2(start, -galley.size().y / 2.0),
        galley,
        ink,
    );
    if link {
        icons::paint(
            ui,
            "external",
            rect.right_center() - vec2(inset + 5.5, 0.0),
            11.0,
            ink,
        );
    }
    response
}

const MODEL_ENTRY: Entry = Entry {
    id: "models",
    section: "services",
    title: "modal.serviceViews.models",
    description: "localAsr.desc",
    icon: "mic",
    keywords: "local models asr sherpa foundry 本地模型 下载",
};

fn available(entry: &Entry, view: &View<'_>) -> bool {
    match entry.id {
        "models" => crate::services::models_available(view),
        "llm" | "asr" => crate::services::pipeline(view.prefs()) == "traditional",
        "omni" => crate::services::pipeline(view.prefs()) == "multimodal",
        "connections" => crate::services::pipeline(view.prefs()) != "deepseek",
        // Linux can store bindings before an input plugin or portal is available.
        "shortcuts" => {
            cfg!(target_os = "linux")
                || view.data("get_platform_capabilities")["supportsDesktopHotkey"] != false
        }
        "dictationReferences" => {
            cfg!(any(target_os = "macos", target_os = "windows"))
                && view.prefs()["dictationReferencesEnabled"].is_boolean()
        }
        "liveInput" => cfg!(target_os = "windows"),
        _ => true,
    }
}

fn search(view: &View<'_>, query: &str) -> Vec<&'static Entry> {
    let mut results = Vec::new();
    for entry in SECTIONS
        .iter()
        .chain(PAGES)
        .chain(std::iter::once(&MODEL_ENTRY))
        .filter(|entry| available(entry, view))
    {
        let parent = SECTIONS
            .iter()
            .find(|parent| parent.id == entry.section)
            .map_or("", |parent| view.t(parent.title));
        if let Some(score) = openless_desktop_bridge::settings_search::score_match(
            view.t(entry.title),
            parent,
            view.t(entry.description),
            entry.keywords,
            query,
        ) {
            results.push((score, entry));
        }
    }
    results.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    results.into_iter().map(|(_, entry)| entry).collect()
}

impl Settings {
    pub(crate) fn open_cloud(&mut self) {
        self.open(None);
        self.navigation.section = "cloudServices";
    }

    pub(crate) fn open(&mut self, service: Option<usize>) {
        self.navigation = Navigation::default();
        if let Some(kind) = service {
            self.navigation.section = "services";
            self.services.select(kind);
        }
    }

    pub(crate) fn show_workspace(&mut self, ui: &mut Ui, view: &mut View<'_>) -> bool {
        view.read("get_platform_capabilities");
        let compact = ui.available_width() < 760.0 || ui.available_height() < 325.0;
        let locked = self.navigation.selection_open
            || self.capturing()
            || (self.navigation.section == "services" && self.services.pending());
        let accept_keys = !locked
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.memory(|memory| memory.allows_interaction(ui.layer_id()));
        if accept_keys && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.cancel_edit() {
                ui.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            } else if self.navigation.back() {
                return true;
            }
            ui.ctx().request_repaint();
        }
        if self.navigation.rail(ui, view, compact, locked) {
            return true;
        }
        let searching = !self.navigation.query.trim().is_empty();
        let requested = (self.navigation.section, self.navigation.page);
        let ((section, page), offset) = self.navigation.transition.frame(ui, requested, searching);
        let leaving = (section, page) != requested;
        #[cfg(target_os = "linux")]
        if section != "privacy" || searching {
            self.linux_permissions.leave();
        }
        #[cfg(target_os = "linux")]
        if page != Some("textInput") || searching {
            self.linux_voice_edit.leave();
        }
        if (section != "shortcuts" && page != Some("recording")) || searching {
            self.capture = None;
        }
        if section != "services" || searching {
            self.services.clear_sensitive();
        }
        if (section != "cloudServices" && page != Some("customSyncServer")) || searching {
            self.cloud.clear_sensitive();
        }
        if page != Some("webSearch") || searching {
            self.search_settings = super::advanced::Search::default();
        }
        let active = PAGES
            .iter()
            .find(|entry| Some(entry.id) == page && entry.section == section)
            .or_else(|| SECTIONS.iter().find(|entry| entry.id == section))
            .unwrap_or(&SECTIONS[0]);
        let entries: Vec<_> = if searching {
            search(view, &self.navigation.query)
        } else if page.is_none() && matches!(section, "general" | "advanced") {
            PAGES
                .iter()
                .filter(|entry| entry.section == section && available(entry, view))
                .collect()
        } else {
            Vec::new()
        };
        let mut chosen = None;
        let mut moved = false;
        if searching && accept_keys && !entries.is_empty() {
            let cursor = &mut self.navigation.cursor;
            *cursor = (*cursor).min(entries.len() - 1);
            ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    *cursor = (*cursor + 1) % entries.len();
                    moved = true;
                }
                if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    *cursor = (*cursor + entries.len() - 1) % entries.len();
                    moved = true;
                }
                if input.consume_key(Modifiers::NONE, Key::Enter) {
                    chosen = Some(entries[*cursor]);
                }
            });
        }
        let padding = if compact { 14 } else { 28 };
        let mut margin = Margin::same(padding);
        if !compact && cfg!(target_os = "macos") {
            margin.top = 48;
        }
        let frame = Frame::new()
            .fill(ui.visuals().panel_fill)
            .inner_margin(margin);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            let mut area = ui.available_rect_before_wrap();
            let max_width = Self::reading_width(ui.ctx());
            if area.width() > max_width {
                let center = area.center().x;
                area.min.x = center - max_width / 2.0;
                area.max.x = center + max_width / 2.0;
            }
            let ui = &mut design::child(ui, area, ("settings-page", section, page, searching));
            ui.spacing_mut().item_spacing.y = 6.0;
            if leaving {
                ui.disable();
            }
            let layer = ui.layer_id();
            let first = (offset != 0.0).then(|| {
                ui.ctx()
                    .graphics_mut(|graphics| graphics.entry(layer).next_idx())
            });
            if offset != 0.0 {
                ui.multiply_opacity((1.0 - offset.abs()).max(0.0));
            }
            let title = if searching {
                view.t("modal.searchResults")
            } else {
                view.t(active.title)
            };
            let description = if searching {
                view.t("modal.searchCount")
                    .replace("{{count}}", &entries.len().to_string())
            } else {
                view.t(active.description).to_owned()
            };
            if heading(ui, view, title, &description, !searching && page.is_some()) {
                self.navigation.back();
                ui.ctx().request_repaint();
                return;
            }
            let divider_slot = ui.painter().add(egui::Shape::Noop);
            let divider_y = ui.next_widget_position().y - 6.0;
            let divider_x = ui.available_rect_before_wrap().x_range();
            let panel_bg = ui.visuals().panel_fill;
            let content_scroll = egui::ScrollArea::vertical()
                .id_salt(("settings-content", section, page, searching))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !entries.is_empty() {
                        let focus = if leaving || searching {
                            None
                        } else {
                            self.navigation.return_to.take()
                        };
                        Frame::new()
                            .fill(ui.visuals().window_fill())
                            .corner_radius(28)
                            .inner_margin(4)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                for (index, entry) in entries.iter().enumerate() {
                                    let highlighted = searching && index == self.navigation.cursor;
                                    let result = page_row(ui, view, entry, highlighted);
                                    if result.clicked() {
                                        chosen = Some(*entry);
                                    }
                                    if focus == Some(entry.id) {
                                        result.request_focus();
                                        result.scroll_to_me(None);
                                    } else if highlighted && moved {
                                        result.scroll_to_me(None);
                                    }
                                }
                            });
                    } else if searching {
                        ui.weak(view.t("modal.noResults"));
                    } else if !view.prefs().is_object() {
                        design::skeleton_rows(ui, 5, 68.0, 14.0);
                    } else {
                        self.content(ui, view, active.id);
                    }
                });
            design::scroll_header_divider_at(
                ui,
                divider_slot,
                divider_x,
                divider_y,
                content_scroll.state.clamped_offset().y,
            );
            design::scroll_fade_masks(ui, &content_scroll, panel_bg, 22.0);
            if let Some(first) = first {
                let scaling = 1.0 - offset.abs() * 0.008;
                let translation =
                    area.center().to_vec2() * (1.0 - scaling) + vec2(0.0, 5.0 * offset);
                ui.ctx().graphics_mut(|graphics| {
                    let list = graphics.entry(layer);
                    let end = list.next_idx();
                    list.transform_after_rounding_range(
                        first,
                        end,
                        egui::emath::TSTransform {
                            scaling,
                            translation,
                        },
                    );
                });
            }
        });
        if let Some(entry) = chosen {
            self.navigation.query.clear();
            self.navigation.return_to = None;
            self.navigation.section = if entry.section.is_empty() {
                entry.id
            } else {
                entry.section
            };
            self.navigation.page = (!entry.section.is_empty()).then_some(entry.id);
            if let Some(kind) = match entry.id {
                "asr" => Some(0),
                "llm" => Some(1),
                "omni" => Some(2),
                "models" => Some(crate::services::MODELS),
                "connections" => Some(crate::services::CONNECTIONS),
                _ => None,
            } {
                self.services.select(kind);
                self.navigation.page = None;
            }
            ui.ctx().request_repaint();
        }
        false
    }

    fn content(&mut self, ui: &mut Ui, view: &mut View<'_>, target: &str) {
        match target {
            "recording" => self.recording(ui, view),
            "translation" => self.recording_translation(ui, view),
            "capsule" => self.capsule(ui, view),
            "textInput" => self.text_input(ui, view),
            "phone" => self.remote(ui, view),
            "shortcuts" => self.shortcuts(ui, view),
            "services" => {
                self.services.show(ui, view);
                if self.services.connections() {
                    self.network(ui, view);
                }
            }
            "connections" => self.network(ui, view),
            "startupDiagnostics" => self.startup_diagnostics(ui, view),
            "webSearch" => self.search_settings.show(ui, view),
            "cloudServices" => self.cloud.show(ui, view),
            "customSyncServer" => self.cloud.server(ui, view),
            "appearance" => self.appearance(ui, view),
            "privacy" => self.privacy(ui, view),
            "debug" => self.debug(ui, view),
            "cursorContext" => self.cursor_context(ui, view),
            "voiceEnhancement" => self.audio(ui, view),
            "polishStrategy" => self.polish_strategy(ui, view),
            "askEntry" | "askHistory" | "intentRouting" => self.ask(ui, view, target),
            "dictationReferences" => self.toggle(
                ui,
                view,
                "/dictationReferencesEnabled",
                "settings.dictationReferences.enabledLabel",
                Some("settings.dictationReferences.enabledDesc"),
            ),
            "liveInput" => {
                ui.add_enabled_ui(view.prefs()["windowsInsertionMode"] == "tsf", |ui| {
                    self.toggle(
                        ui,
                        view,
                        "/windowsCompositionInput",
                        "settings.advanced.windowsCompositionInputLabel",
                        Some("settings.advanced.windowsCompositionInputDesc"),
                    );
                });
            }
            "about" => self.about(ui, view),
            "localModels" => {
                if super::advanced::models(ui, view) {
                    self.services.select(0);
                    self.navigation.section = "services";
                    self.navigation.page = None;
                    ui.ctx().request_repaint();
                }
            }
            _ => {}
        }
    }
}

fn heading(ui: &mut Ui, view: &View<'_>, title: &str, description: &str, back: bool) -> bool {
    let mut clicked = false;
    let hint = view.t("modal.autoSaveHint");
    let color = ui.visuals().weak_text_color();
    let hint_width = ui
        .painter()
        .layout_no_wrap(hint.to_owned(), FontId::proportional(12.0), color)
        .size()
        .x;
    let title_width = ui
        .painter()
        .layout_no_wrap(title.to_owned(), design::semibold(21.0), color)
        .size()
        .x;
    let stacked = hint_width + title_width + 60.0 > ui.available_width();
    ui.horizontal_wrapped(|ui| {
        if back {
            let (rect, button) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
            ui.painter().circle_filled(
                rect.center(),
                15.0,
                ui.visuals().widgets.inactive.weak_bg_fill,
            );
            design::hover(ui, &button, false, 15);
            icons::paint(
                ui,
                "chevLeft",
                rect.center(),
                17.0,
                ui.visuals().text_color(),
            );
            clicked = button.on_hover_text(view.t("modal.back")).clicked();
        }
        ui.label(egui::RichText::new(title).font(design::semibold(21.0)));
        if !stacked {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(hint).size(12.0).color(color));
            });
        }
    });
    if stacked {
        ui.small(hint);
    }
    if !description.is_empty() {
        ui.label(egui::RichText::new(description).size(13.0).color(color));
    }
    ui.add_space(20.0);
    clicked
}

fn page_row(ui: &mut Ui, view: &View<'_>, entry: &Entry, selected: bool) -> Response {
    let title = view.t(entry.title);
    let description = view.t(entry.description);
    let text_width = (ui.available_width() - 100.0).max(40.0);
    let muted = ui.visuals().weak_text_color();
    let ink = ui.visuals().text_color();
    let title_galley =
        ui.painter()
            .layout(title.to_owned(), design::semibold(14.0), ink, text_width);
    let subtitle = ui.painter().layout(
        description.to_owned(),
        FontId::proportional(12.0),
        muted,
        text_width,
    );
    let height = title_galley.size().y
        + if description.is_empty() {
            0.0
        } else {
            subtitle.size().y + 6.0
        };
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), (height + 30.0).max(74.0)));
    let response = ui.interact(
        rect,
        ui.scope_id().with(("target", entry.section, entry.id)),
        Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    design::hover(ui, &response, selected, 24);
    let center = rect.left_center() + vec2(33.0, 0.0);
    ui.painter().rect_filled(
        Rect::from_center_size(center, Vec2::splat(34.0)),
        8,
        if ui.visuals().dark_mode {
            egui::Color32::from_rgb(42, 42, 46)
        } else {
            egui::Color32::from_rgb(244, 244, 245)
        },
    );
    icons::paint(ui, entry.icon, center, 18.0, design::secondary(ui));
    let top = rect.left_center() + vec2(62.0, -height / 2.0);
    let second = top + vec2(0.0, title_galley.size().y + 6.0);
    let title_w = title_galley.size().x;
    let title_h = title_galley.size().y;
    ui.painter().galley(top, title_galley, ink);
    let is_beta = matches!(
        entry.id,
        "localModels"
            | "intentRouting"
            | "cursorContext"
            | "dictationReferences"
            | "voiceEnhancement"
            | "liveInput"
            | "polishStrategy"
    );
    if is_beta {
        let accent = ui.visuals().hyperlink_color;
        let badge_galley =
            ui.painter()
                .layout_no_wrap("Beta".to_owned(), design::medium(11.0), accent);
        let badge_w = badge_galley.size().x + 12.0;
        let badge_h = 18.0;
        let badge_rect = Rect::from_min_size(
            egui::pos2(top.x + title_w + 8.0, top.y + (title_h - badge_h) / 2.0),
            vec2(badge_w, badge_h),
        );
        ui.painter()
            .rect_filled(badge_rect, 9, accent.gamma_multiply(0.15));
        ui.painter().rect_stroke(
            badge_rect,
            9,
            egui::Stroke::new(0.6, accent.gamma_multiply(0.35)),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            badge_rect.center() - badge_galley.size() / 2.0,
            badge_galley,
            accent,
        );
    }
    if !description.is_empty() {
        ui.painter().galley(second, subtitle, muted);
    }
    icons::paint(
        ui,
        "chevRight",
        Align2::RIGHT_CENTER.pos_in_rect(&rect) - vec2(24.0, 0.0),
        16.0,
        ink,
    );
    response
}
