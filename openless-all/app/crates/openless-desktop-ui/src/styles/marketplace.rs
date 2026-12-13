use super::*;

const MINE: &str = "marketplace_my_packs";
const LIKES: &str = "marketplace_my_likes";
const UPLOAD: &str = "marketplace_upload";
const INSTALL: &str = "marketplace_install";
const DOWNLOAD: &str = "marketplace_download";
const LIKE: &str = "marketplace_like";
const LOGOUT: &str = "marketplace_logout";
const PAGE_SIZE: usize = 24;

#[derive(Default)]
pub(super) struct Marketplace {
    search: String,
    submitted_search: String,
    search_at: f64,
    sort: u8,
    mine: bool,
    extra: usize,
    refresh: u64,
    selected: Option<String>,
    detail_request: u64,
    install_failed: Option<String>,
    owner: Option<String>,
    upload: Option<Upload>,
    install: Option<(String, String, u64)>,
    download: Option<String>,
    notice: Option<String>,
    withdrawal: Option<(String, u64)>,
}

#[derive(Default)]
struct Upload {
    selected: String,
    origin: Option<(String, String)>,
    submitted: Option<u64>,
}

fn file_name(item: &Value) -> String {
    fn part(value: &str) -> String {
        value
            .trim()
            .split(|c: char| c.is_whitespace() || c.is_control() || "<>:\"/\\|?*-".contains(c))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .trim_matches(['.', '-'])
            .to_lowercase()
    }
    let name = part(text(item, "name"));
    let name = if name.is_empty() { "style-pack" } else { &name };
    let version = part(text(item, "version"));
    let version = version
        .strip_prefix('v')
        .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(&version);
    if version.is_empty() {
        format!("{name}.zip")
    } else {
        format!("{name}-v{version}.zip")
    }
}

fn ready(ui: &mut egui::Ui, view: &mut crate::View<'_>, key: &'static str) -> bool {
    if view.loading(key) || !view.settled(key) {
        ui.spinner();
    } else if view.data(key).is_null() {
        ui.weak(view.t("common.operationFailed"));
        if ui.button(view.t("common.retry")).clicked() {
            view.actions.invalidate.push(key);
        }
    } else {
        return true;
    }
    false
}

impl Marketplace {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        view.read(AUTH);
        header(ui, view.t("marketplace.title"), view.t("marketplace.desc"));
        let login = text(view.prefs(), "marketplaceDevLogin").trim();
        let auth_pending =
            view.loading(AUTH) || view.busy(LOGOUT) || view.busy("update_setting_fields");
        let signed_in = !auth_pending && flag(view.data(AUTH), "signedIn");
        if !auth_pending && self.owner.as_deref() != signed_in.then_some(login) {
            self.owner = signed_in.then(|| login.to_owned());
            if self.mine {
                self.selected = None;
            }
            self.mine = false;
            self.upload = None;
            self.withdrawal = None;
            self.notice = None;
            if self.sort == 2 {
                self.sort = 0;
            }
        }
        if let Some((id, name, before)) = &self.install {
            if !view.busy(INSTALL) {
                if view.success(INSTALL) > *before {
                    if self.selected.as_ref().is_none_or(|selected| selected == id) {
                        self.selected = None;
                        self.notice =
                            Some(view.t("marketplace.installed").replace("{{name}}", name));
                    }
                } else if self.selected.as_ref() == Some(id) {
                    self.install_failed = Some(id.clone());
                }
                self.install = None;
            }
        }
        if !view.busy(DOWNLOAD) {
            self.download = None;
        }
        if let Some((id, before)) = &self.withdrawal {
            if view.success("marketplace_delete") > *before {
                if self.selected.as_ref().is_none_or(|selected| selected == id) {
                    self.selected = None;
                    self.notice = Some(view.t("marketplace.detail.withdrawSuccess").into());
                }
                self.withdrawal = None;
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.mine, view.t("marketplace.title"))
                .clicked()
            {
                self.switch(false);
            }
            if auth_pending {
                ui.spinner();
                return;
            }
            if signed_in {
                if ui
                    .selectable_label(self.mine, view.t("marketplace.myPacks.buttonLabel"))
                    .clicked()
                {
                    self.switch(true);
                }
                if action(ui, view, UPLOAD, "marketplace.uploadBtn", true) {
                    self.upload = Some(Upload::default());
                }
                let user = if login.is_empty() {
                    "GitHub".to_owned()
                } else {
                    format!("@{login}")
                };
                if ui
                    .button(user)
                    .on_hover_text(
                        view.t("marketplace.oauth.reloginTooltip")
                            .replace("{{login}}", login),
                    )
                    .clicked()
                {
                    view.actions.sign_in = true;
                }
                if action(
                    ui,
                    view,
                    LOGOUT,
                    "cloudSyncE2ee.signOut",
                    !view.busy(UPLOAD),
                ) {
                    view.run(
                        LOGOUT,
                        Value::Null,
                        &[AUTH, LIKES, MINE, DETAIL, "cloud_sync_e2ee_status"],
                    );
                }
            } else if ui.button(view.t("marketplace.oauth.title")).clicked() {
                view.actions.sign_in = true;
            }
        });
        if signed_in {
            let account =
                json!({"login":login,"authRevision":view.revision(AUTH),"refresh":self.refresh});
            view.query(LIKES, LIKES, account.clone());
            if self.mine {
                view.query(MINE, MINE, account);
            }
        }
        if let Some(notice) = &self.notice {
            if ui.button(format!("{notice}  ×")).clicked() {
                self.notice = None;
            }
        }
        if auth_pending && (self.mine || self.sort == 2 || self.upload.is_some()) {
            return;
        }
        if let Some(upload) = &mut self.upload {
            if upload
                .submitted
                .is_some_and(|before| view.success(UPLOAD) > before)
            {
                self.notice = Some(view.t("marketplace.uploaded").into());
                self.upload = None;
                ui.ctx().request_repaint();
            } else {
                let title = upload
                    .origin
                    .as_ref()
                    .map(|(_, name)| {
                        view.t("marketplace.upload.updateTitle")
                            .replace("{{name}}", name)
                    })
                    .unwrap_or_else(|| view.t("marketplace.uploadTitle").into());
                if crate::ui::dialog(ui, "styles-upload", &title, 450.0, |ui| {
                    upload.show(ui, view, login)
                }) && !view.busy(UPLOAD)
                {
                    self.upload = None;
                }
            }
        }
        self.list(ui, view, signed_in);
        if self.selected.is_some() {
            self.detail(ui, view, signed_in);
        }
    }

    fn switch(&mut self, mine: bool) {
        if mine != self.mine {
            self.mine = mine;
            self.search.clear();
            self.submitted_search.clear();
            self.extra = 0;
        }
        self.selected = None;
        self.notice = None;
    }

    fn list(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, signed_in: bool) {
        let now = ui.input(|input| input.time);
        let hint = if self.mine {
            "marketplace.myPacks.searchPlaceholder"
        } else {
            "marketplace.searchPlaceholder"
        };
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(view.t(hint))
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.search_at = now + 0.3;
        }
        let old_sort = self.sort;
        ui.horizontal_wrapped(|ui| {
            if !self.mine {
                ui.selectable_value(&mut self.sort, 0, view.t("marketplace.sortPopular"));
                ui.selectable_value(&mut self.sort, 1, view.t("marketplace.sortNew"));
                if ui
                    .selectable_label(self.sort == 2, view.t("marketplace.sortLiked"))
                    .clicked()
                {
                    if signed_in {
                        self.sort = 2;
                    } else {
                        view.actions.sign_in = true;
                    }
                }
            }
            if ui.button(view.t("common.refresh")).clicked() {
                self.refresh += 1;
                view.actions.invalidate.extend([AUTH, DETAIL]);
            }
        });
        if old_sort != self.sort {
            self.extra = 0;
        }
        if self.submitted_search != self.search {
            if now < self.search_at && !self.mine {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(300));
                ui.spinner();
                return;
            }
            self.submitted_search.clone_from(&self.search);
            self.extra = 0;
        }
        let limit = PAGE_SIZE + self.extra;
        let source = if self.mine { MINE } else { MARKET };
        if !self.mine {
            view.query(MARKET, "marketplace_list", json!({"query":self.submitted_search.trim(),"sort":if self.sort==1 {"new"} else {"popular"},"limit":limit,"refresh":self.refresh}));
        } else if !signed_in {
            return;
        }
        if !ready(ui, view, source) || (!self.mine && self.sort == 2 && !ready(ui, view, LIKES)) {
            return;
        }
        let items = array(view.data(source));
        let search = self.submitted_search.trim().to_lowercase();
        let visible: Vec<_> = items
            .iter()
            .filter(|item| {
                if !self.mine {
                    return self.sort != 2 || array(view.data(LIKES)).contains(&item["id"]);
                }
                !matches!(text(item, "state"), "withdrawn" | "superseded")
                    && (search.is_empty()
                        || ["name", "description"]
                            .iter()
                            .any(|field| text(item, field).to_lowercase().contains(&search))
                        || array(&item["tags"]).iter().any(|tag| {
                            tag.as_str()
                                .unwrap_or_default()
                                .to_lowercase()
                                .contains(&search)
                        }))
            })
            .collect();
        if visible.is_empty() {
            ui.weak(view.t(match (self.mine, self.sort, search.is_empty()) {
                (true, _, false) => "marketplace.myPacks.noMatch",
                (true, _, true) => "marketplace.myPacks.emptyTitle",
                (false, 2, _) => "marketplace.likedEmpty",
                _ => "marketplace.empty",
            }));
        } else if self.mine {
            let pending = visible
                .iter()
                .filter(|item| item["state"] == "pending")
                .count();
            let summary = view.t(if pending == 0 {
                "marketplace.myPacks.summary"
            } else {
                "marketplace.myPacks.summaryPending"
            });
            ui.weak(
                summary
                    .replace("{{count}}", &visible.len().to_string())
                    .replace("{{pending}}", &pending.to_string()),
            );
        }
        let columns = ((ui.available_width() / 310.0).floor() as usize).clamp(1, 3);
        for row in visible.chunks(columns) {
            ui.columns(columns, |panels| {
                for (panel, &item) in panels.iter_mut().zip(row) {
                    panel.push_id(text(item, "id"), |ui| {
                        card(ui, |ui| {
                            let preview = ui
                                .scope_builder(
                                    egui::UiBuilder::new().sense(egui::Sense::click()),
                                    |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(
                                            RichText::new(text(item, "name")).strong().size(16.0),
                                        );
                                        summary(ui, item, view);
                                    },
                                )
                                .response
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            preview.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    text(item, "name"),
                                )
                            });
                            if preview.clicked() {
                                self.selected = Some(text(item, "id").to_owned());
                                self.detail_request += 1;
                                self.install_failed = None;
                                self.notice = None;
                            }
                            if self.mine {
                                ui.horizontal_wrapped(|ui| {
                                    if action(
                                        ui,
                                        view,
                                        UPLOAD,
                                        "marketplace.myPacks.actions.update",
                                        true,
                                    ) {
                                        self.upload = Some(Upload::update(item, view));
                                        ui.ctx().request_repaint();
                                    }
                                    self.withdraw(ui, view, item);
                                });
                            } else {
                                ui.horizontal_wrapped(|ui| self.actions(ui, view, item, signed_in, false));
                            }
                        })
                    });
                }
            });
        }
        if !self.mine && items.len() >= limit && ui.button(view.t("nav.more")).clicked() {
            self.extra += PAGE_SIZE;
        }
    }

    fn actions(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        item: &Value,
        signed_in: bool,
        detail: bool,
    ) {
        let id = text(item, "id");
        let label = view.t("marketplace.likeBtn");
        let like = if detail {
            format!("{label} · {}",item["likeCount"].as_u64().unwrap_or(0))
        } else { label.to_owned() };
            let likes_ready = !view.loading(LIKES) && view.data(LIKES).is_array();
            let liked = signed_in && likes_ready && array(view.data(LIKES)).contains(&item["id"]);
            if ui
                .add_enabled(
                    !view.busy(LIKE)
                        && !view.loading(AUTH)
                        && !view.busy(LOGOUT)
                        && !view.busy("update_setting_fields")
                        && (!signed_in || !view.loading(LIKES)),
                    egui::Button::new(like)
                    .selected(liked),
                )
                .clicked()
            {
                if signed_in {
                    view.run(LIKE, json!({"packId":id}), &[MARKET, DETAIL, MINE, LIKES]);
                } else {
                    view.actions.sign_in = true;
                }
            }
            let downloading = self.download.as_deref() == Some(id);
            if action(
                ui,
                view,
                DOWNLOAD,
                if downloading {
                    "marketplace.downloadingZipBtn"
                } else {
                    "marketplace.downloadZipBtn"
                },
                true,
            ) {
                self.download = Some(id.to_owned());
                view.run(
                    DOWNLOAD,
                    json!({"packId":id,"fileName":file_name(item)}),
                    &[MARKET, DETAIL, MINE],
                );
            }
            let installing = self
                .install
                .as_ref()
                .is_some_and(|(target, _, _)| target == id);
            let install_label = view.t(if installing {
                "marketplace.installingBtn"
            } else if self.install_failed.as_deref() == Some(id) {
                "common.retry"
            } else {
                "marketplace.installBtn"
            });
            let install =
                egui::Button::new(RichText::new(install_label).color(egui::Color32::WHITE))
                    .fill(egui::Color32::from_rgb(59, 130, 246))
                    .corner_radius(15)
                    .wrap();
            if ui.add_enabled(!view.busy(INSTALL), install).clicked() {
                self.install_failed = None;
                self.install = Some((
                    id.to_owned(),
                    text(item, "name").to_owned(),
                    view.success(INSTALL),
                ));
                view.run(
                    INSTALL,
                    json!({"packId":id}),
                    &[
                        PACKS,
                        ROUTING,
                        MARKET,
                        DETAIL,
                        MINE,
                        "get_settings_snapshot",
                    ],
                );
            }
    }

    fn detail(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, signed_in: bool) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        view.query(
            DETAIL,
            "marketplace_detail",
            json!({
                "packId":id, "request":self.detail_request, "owner":self.owner
            }),
        );
        let item = view.data(DETAIL);
        let current = !view.loading(DETAIL) && view.settled(DETAIL) && text(item, "id") == id;
        let title = if current {
            text(item, "name")
        } else {
            view.t("marketplace.title")
        };
        let close = dialog(
            ui,
            "marketplace-detail",
            title,
            620.0,
            view.t("common.close"),
            true,
            |ui| {
                if !current {
                    if view.loading(DETAIL) || !view.settled(DETAIL) {
                        ui.horizontal(|ui| { ui.spinner(); ui.weak(view.t("common.loading")); });
                    } else {
                        ui.weak(view.t("common.operationFailed"));
                        if ui.button(view.t("common.retry")).clicked() { self.detail_request += 1; }
                    }
                    return false;
                }
                ui.horizontal_wrapped(|ui| {
                    pack_badge(ui, mode_name(item, view));
                    derivative(ui, item, view);
                    ui.weak(format!("v{}", text(item, "version")));
                    ui.weak(format!(
                        "@{} · ↓ {}",
                        text(item, "authorLogin"),
                        item["downloadCount"].as_u64().unwrap_or(0)
                    ));
                    if text(item, "state") != "approved" {
                        badge(ui, view.t(state_key(text(item, "state"))));
                    }
                });
                let description = text(item, "description").trim();
                if !description.is_empty() {
                    ui.label(description);
                }
                let prompt = text(item, "prompt");
                let height = (ui.ctx().content_rect().height() * 0.4).clamp(88.0, 280.0);
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(12)
                    .corner_radius(12)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt(("market-prompt", self.detail_request))
                            .max_height(height)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(prompt).monospace().size(12.0))
                                        .selectable(true)
                                        .wrap(),
                                );
                            });
                    });
                if self.install_failed.as_deref() == Some(id.as_str()) {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        view.t("marketplace.errors.install")
                            .replace("{{err}}", view.t("common.operationFailed")),
                    );
                }
                ui.separator();
                let mut close = false;
                ui.horizontal_wrapped(|ui| {
                    if signed_in {
                        self.withdraw(ui, view, item);
                    }
                    if crate::ui::icon_button(
                        ui,
                        "copy",
                        view.t("common.copy"),
                        30.0,
                        !prompt.is_empty(),
                    )
                    .clicked()
                    {
                        ui.ctx().copy_text(prompt.to_owned());
                    }
                    close = ui
                        .button(view.t(if view.busy(INSTALL) {
                            "common.close"
                        } else {
                            "common.cancel"
                        }))
                        .clicked();
                    if text(item, "state") == "approved" {
                        self.actions(ui, view, item, signed_in, true);
                    }
                });
                close
            },
        );
        if close {
            self.selected = None;
            self.install_failed = None;
        }
    }
}

fn derivative(ui: &mut egui::Ui, item: &Value, view: &crate::View<'_>) {
    let login = text(item, "originAuthorLogin");
    if !login.is_empty() && login != text(view.prefs(), "marketplaceDevLogin") {
        pack_badge(
            ui,
            &view
                .t("marketplace.derivativeBadge")
                .replace("{{login}}", login),
        );
    }
}

fn summary(ui: &mut egui::Ui, item: &Value, view: &crate::View<'_>) {
    ui.weak(format!(
        "@{} · v{}",
        text(item, "authorLogin"),
        text(item, "version")
    ));
    let description = text(item, "description").trim();
    ui.label(if description.is_empty() {
        view.t("marketplace.noDescription")
    } else {
        description
    });
    ui.horizontal_wrapped(|ui| {
        derivative(ui, item, view);
        for tag in array(&item["tags"]).iter().take(2) {
            pack_badge(ui, tag.as_str().unwrap_or_default());
        }
    });
    ui.horizontal_wrapped(|ui| {
        stats(ui, item, view);
        if !text(item, "state").is_empty() {
            badge(ui, view.t(state_key(text(item, "state"))));
        }
        if let Some(date) = text(item, "updatedAt").get(..10) {
            ui.weak(date);
        }
    });
}

impl Upload {
    fn update(item: &Value, view: &crate::View<'_>) -> Self {
        let name = text(item, "name");
        let selected = array(view.data(PACKS))
            .iter()
            .find(|pack| {
                text(pack, "kind") != "builtin"
                    && text(pack, "name").trim().eq_ignore_ascii_case(name.trim())
            })
            .map(|pack| text(pack, "id").to_owned())
            .unwrap_or_default();
        Self {
            selected,
            origin: Some((text(item, "id").into(), name.into())),
            submitted: None,
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, login: &str) -> bool {
        if view.busy(UPLOAD) {
            ui.spinner();
            return false;
        }
        ui.weak(view.t("marketplace.uploadHint").replace("{{login}}", login));
        if self.origin.is_some() {
            ui.weak(view.t("marketplace.upload.updateHint"));
        }
        if !ready(ui, view, PACKS) {
            return ui.button(view.t("common.cancel")).clicked();
        }
        let mut available = false;
        let mut any = false;
        for pack in array(view.data(PACKS))
            .iter()
            .filter(|pack| text(pack, "kind") != "builtin")
        {
            any = true;
            let label = format!("{} · v{}", pack_name(pack, view), text(pack, "version"));
            ui.selectable_value(&mut self.selected, text(pack, "id").to_owned(), label);
            available |= text(pack, "id") == self.selected;
        }
        if !any {
            ui.weak(view.t("marketplace.uploadNoLocal"));
        }
        ui.horizontal_wrapped(|ui| {
            if action(ui, view, UPLOAD, "marketplace.upload.confirmBtn", available) {
                self.submitted = Some(view.success(UPLOAD));
                let origin = self.origin.as_ref().map(|(id, _)| id);
                view.run(
                    UPLOAD,
                    json!({"packId":self.selected,"originPackId":origin}),
                    MARKET_INVALIDATE,
                );
            }
            ui.button(view.t("common.cancel")).clicked()
        })
        .inner
    }
}

fn stats(ui: &mut egui::Ui, item: &Value, view: &crate::View<'_>) {
    ui.weak(interpolate(
        view.t("marketplace.myPacks.stats"),
        &[
            (
                "likes",
                &item["likeCount"].as_u64().unwrap_or(0).to_string(),
            ),
            (
                "downloads",
                &item["downloadCount"].as_u64().unwrap_or(0).to_string(),
            ),
        ],
    ));
}

impl Marketplace {
    fn withdraw(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, item: &Value) {
        let login = view.prefs()["marketplaceDevLogin"]
            .as_str()
            .unwrap_or_default();
        if login.is_empty() || login != text(item, "authorLogin") {
            return;
        }
        if action(
            ui,
            view,
            "marketplace_delete",
            "marketplace.detail.withdrawBtn",
            true,
        ) {
            self.withdrawal = Some((
                text(item, "id").to_owned(),
                view.success("marketplace_delete"),
            ));
            view.confirm(
                interpolate(
                    view.t("marketplace.detail.withdrawScope"),
                    &[("name", text(item, "name"))],
                ),
                "marketplace_delete",
                json!({"packId":item["id"]}),
                MARKET_INVALIDATE,
            );
        }
    }
}

fn state_key(state: &str) -> &'static str {
    match state {
        "pending" => "marketplace.state.pending",
        "approved" => "marketplace.state.approved",
        "rejected" => "marketplace.state.rejected",
        "withdrawn" => "marketplace.state.withdrawn",
        "superseded" => "marketplace.state.superseded",
        _ => "marketplace.state.unknown",
    }
}
