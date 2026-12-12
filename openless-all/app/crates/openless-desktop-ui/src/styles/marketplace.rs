use super::*;

#[derive(Default)]
pub(super) struct Marketplace {
    search: String,
    submitted_search: String,
    search_at: f64,
    sort: u8,
    mine: bool,
    refresh: u64,
    selected: Option<String>,
    download_path: String,
    upload_open: bool,
    upload_pack: String,
    upload_origin: Option<String>,
    upload_before: Option<u64>,
    install_before: Option<u64>,
    visible: Vec<usize>,
    filter_stamp: Option<(u64, u64, String, u8, bool, bool)>,
}

#[derive(Default)]
pub(crate) struct Login {
    login_open: bool,
    login_attempt: u64,
    poll_attempt: u64,
    poll_at: f64,
    poll_revision: u64,
    flow_started_at: f64,
    cancel_before: Option<u64>,
    active_flow: String,
    poll_flow: String,
}

impl Marketplace {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        view.read(AUTH);
        let signed_in = flag(view.data(AUTH), "signedIn");
        if signed_in {
            view.read("marketplace_my_likes");
            view.query(
                "marketplace_my_packs",
                "marketplace_my_packs",
                json!({"refresh":self.refresh}),
            );
        }
        if self
            .upload_before
            .is_some_and(|previous| view.success("marketplace_upload") > previous)
        {
            self.upload_open = false;
            self.upload_before = None;
        }
        if self
            .install_before
            .is_some_and(|previous| view.success("marketplace_install") > previous)
        {
            self.selected = None;
            self.install_before = None;
        }
        header(ui, view.t("marketplace.title"), view.t("marketplace.desc"));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mine, false, view.t("marketplace.title"));
            ui.add_enabled_ui(signed_in, |ui| {
                ui.selectable_value(
                    &mut self.mine,
                    true,
                    view.t("marketplace.myPacks.buttonLabel"),
                );
                if ui.button(view.t("marketplace.uploadBtn")).clicked() {
                    self.upload_open = true;
                    self.upload_origin = None;
                    self.upload_pack.clear();
                }
            });
            if !signed_in && ui.button(view.t("marketplace.oauth.loginBtn")).clicked() {
                view.actions.sign_in = true;
            }
        });
        if self.upload_open {
            self.upload(ui, view, signed_in);
        }
        if self.selected.is_some() {
            self.detail(ui, view, signed_in);
            return;
        }
        let now = ui.input(|input| input.time);
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(view.t("marketplace.searchPlaceholder"))
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.search_at = now + 0.3;
        }
        if self.submitted_search != self.search {
            if now >= self.search_at {
                self.submitted_search.clone_from(&self.search);
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(300));
            }
        }
        ui.horizontal_wrapped(|ui| {
            if !self.mine {
                ui.selectable_value(&mut self.sort, 0, view.t("marketplace.sortPopular"));
                ui.selectable_value(&mut self.sort, 1, view.t("marketplace.sortNew"));
                ui.add_enabled_ui(signed_in, |ui| {
                    ui.selectable_value(&mut self.sort, 2, view.t("marketplace.sortLiked"));
                });
            }
            if ui.button(view.t("common.refresh")).clicked() {
                self.refresh += 1;
            }
        });
        if self.mine && !signed_in {
            ui.weak(view.t("marketplace.modal.notLoggedInLabel"));
            return;
        }
        view.query(MARKET, "marketplace_list", json!({"query":self.submitted_search,"sort":if self.sort == 1 {"new"} else {"popular"},"limit":50,"refresh":self.refresh}));
        let source = if self.mine {
            "marketplace_my_packs"
        } else {
            MARKET
        };
        let items = array(view.data(source));
        let likes = array(view.data("marketplace_my_likes"));
        let stamp = (
            view.revision(source),
            view.revision("marketplace_my_likes"),
            self.submitted_search.clone(),
            self.sort,
            self.mine,
            signed_in,
        );
        if self.filter_stamp.as_ref() != Some(&stamp) {
            let search = self.submitted_search.trim().to_lowercase();
            self.visible.clear();
            for (index, item) in items.iter().enumerate() {
                if self.mine {
                    if matches!(text(item, "state"), "withdrawn" | "superseded") {
                        continue;
                    }
                    if !search.is_empty()
                        && !text(item, "name").to_lowercase().contains(&search)
                        && !text(item, "description").to_lowercase().contains(&search)
                        && !array(&item["tags"]).iter().any(|tag| {
                            tag.as_str()
                                .unwrap_or_default()
                                .to_lowercase()
                                .contains(&search)
                        })
                    {
                        continue;
                    }
                } else if self.sort == 2
                    && (!signed_in || !likes.iter().any(|id| id == &item["id"]))
                {
                    continue;
                }
                self.visible.push(index);
            }
            self.filter_stamp = Some(stamp);
        }
        if self.visible.is_empty() {
            pending(
                ui,
                view,
                source,
                if self.mine {
                    "marketplace.myPacks.emptyTitle"
                } else if self.sort == 2 {
                    "marketplace.likedEmpty"
                } else {
                    "marketplace.empty"
                },
            );
        }
        let columns = ((ui.available_width() / 310.0).floor() as usize).clamp(1, 3);
        let mut offset = 0;
        while offset < self.visible.len() {
            ui.columns(columns, |panels| {
                for (column, panel) in panels.iter_mut().enumerate() {
                    let Some(index) = self.visible.get(offset + column) else {
                        continue;
                    };
                    let Some(item) = items.get(*index) else {
                        continue;
                    };
                    panel.push_id(text(item, "id"), |ui| {
                        card(ui, |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(text(item, "name")).strong().size(16.0),
                                    )
                                    .wrap(),
                                )
                                .clicked()
                            {
                                self.selected = Some(text(item, "id").to_owned());
                                self.download_path.clear();
                            }
                            ui.weak(format!(
                                "@{} · v{}",
                                text(item, "authorLogin"),
                                text(item, "version")
                            ));
                            ui.label(text(item, "description"));
                            ui.horizontal_wrapped(|ui| {
                                for tag in array(&item["tags"]) {
                                    badge(ui, tag.as_str().unwrap_or_default());
                                }
                            });
                            stats(ui, item, view);
                            if self.mine {
                                badge(ui, view.t(state_key(text(item, "state"))));
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .button(view.t("marketplace.myPacks.actions.update"))
                                        .clicked()
                                    {
                                        self.open_update(item, view);
                                    }
                                    withdraw(ui, view, item);
                                });
                            }
                        });
                    });
                }
            });
            offset += columns;
        }
    }

    fn detail(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, signed_in: bool) {
        if ui.button(view.t("common.close")).clicked() {
            self.selected = None;
            return;
        }
        let Some(selected) = self.selected.as_deref() else {
            return;
        };
        view.query(DETAIL, "marketplace_detail", json!({"packId":selected}));
        let detail = view.data(DETAIL);
        if text(detail, "id") != selected {
            pending(ui, view, DETAIL, "common.operationFailed");
            return;
        }
        card(ui, |ui| {
            ui.heading(text(detail, "name"));
            ui.weak(format!(
                "@{} · v{}",
                text(detail, "authorLogin"),
                text(detail, "version")
            ));
            ui.label(text(detail, "description"));
            stats(ui, detail, view);
            let origin = text(detail, "originAuthorLogin");
            if !origin.is_empty() {
                ui.weak(interpolate(
                    view.t("marketplace.derivativeBadge"),
                    &[("login", origin)],
                ));
            }
            ui.horizontal_wrapped(|ui| {
                if action(
                    ui,
                    view,
                    "marketplace_install",
                    "marketplace.installBtn",
                    true,
                ) {
                    self.install_before = Some(view.success("marketplace_install"));
                    view.run(
                        "marketplace_install",
                        json!({"packId":selected}),
                        &[PACKS, ROUTING, MARKET, DETAIL, "get_settings_snapshot"],
                    );
                }
                let liked = signed_in
                    && array(view.data("marketplace_my_likes"))
                        .iter()
                        .any(|id| id == &detail["id"]);
                if ui
                    .add_enabled(
                        signed_in && !view.busy("marketplace_like"),
                        egui::Button::new(view.t("marketplace.likeBtn")).selected(liked),
                    )
                    .clicked()
                {
                    view.run(
                        "marketplace_like",
                        json!({"packId":selected}),
                        MARKET_INVALIDATE,
                    );
                }
                let login = view.prefs()["marketplaceDevLogin"]
                    .as_str()
                    .unwrap_or_default();
                if signed_in && !login.is_empty() && text(detail, "authorLogin") == login {
                    withdraw(ui, view, detail);
                }
            });
            egui::CollapsingHeader::new(view.t("marketplace.downloadZipBtn")).show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.download_path)
                        .desired_width(f32::INFINITY)
                        .hint_text("/…/style.zip"),
                );
                if action(
                    ui,
                    view,
                    "marketplace_download",
                    "marketplace.downloadZipBtn",
                    !self.download_path.trim().is_empty(),
                ) {
                    view.run(
                        "marketplace_download",
                        json!({"packId":selected,"targetPath":self.download_path.trim()}),
                        &[],
                    );
                }
            });
            egui::CollapsingHeader::new(view.t("style.pack.fullPromptTitle")).show(ui, |ui| {
                ui.label(text(detail, "prompt"));
            });
        });
    }

    fn open_update(&mut self, item: &Value, view: &crate::View<'_>) {
        self.upload_origin = Some(text(item, "id").to_owned());
        self.upload_pack = array(view.data(PACKS))
            .iter()
            .find(|pack| {
                text(pack, "kind") != "builtin"
                    && text(pack, "name")
                        .trim()
                        .eq_ignore_ascii_case(text(item, "name").trim())
            })
            .map(|pack| text(pack, "id").to_owned())
            .unwrap_or_default();
        self.upload_open = true;
    }

    fn upload(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>, signed_in: bool) {
        card(ui, |ui| {
            ui.strong(view.t("marketplace.uploadTitle"));
            let packs = array(view.data(PACKS));
            let mut count = 0;
            for pack in packs.iter().filter(|pack| text(pack, "kind") != "builtin") {
                count += 1;
                ui.selectable_value(
                    &mut self.upload_pack,
                    text(pack, "id").to_owned(),
                    pack_name(pack, view),
                );
            }
            if count == 0 {
                ui.weak(view.t("marketplace.uploadNoLocal"));
            }
            ui.horizontal_wrapped(|ui| {
                if action(
                    ui,
                    view,
                    "marketplace_upload",
                    "marketplace.upload.confirmBtn",
                    signed_in
                        && packs.iter().any(|pack| {
                            text(pack, "id") == self.upload_pack && text(pack, "kind") != "builtin"
                        }),
                ) {
                    self.upload_before = Some(view.success("marketplace_upload"));
                    view.run(
                        "marketplace_upload",
                        json!({"packId":self.upload_pack,"originPackId":self.upload_origin}),
                        MARKET_INVALIDATE,
                    );
                }
                if ui.button(view.t("common.cancel")).clicked() {
                    self.upload_open = false;
                }
            });
        });
    }
}

impl Login {
    pub(crate) fn show(&mut self, context: &egui::Context, view: &mut crate::View<'_>) {
        self.login_open |= view.actions.sign_in;
        if !self.login_open {
            return;
        }
        let dialog = egui::Modal::new(egui::Id::unique("github-sign-in")).show(context, |ui| {
            ui.set_max_width(400.0_f32.min(context.content_rect().width() - 48.0));
            self.login(ui, view);
        });
        if dialog.should_close() && self.login_open {
            self.cancel_before = Some(view.success("github_device_flow_cancel"));
            view.run(
                "github_device_flow_cancel",
                json!({"flowId":self.active_flow}),
                &["styles.oauth.flow", "styles.oauth.poll", AUTH],
            );
            self.login_open = false;
        }
    }

    fn login(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        const FLOW: &str = "styles.oauth.flow";
        const POLL: &str = "styles.oauth.poll";
        let now = ui.input(|input| input.time);
        if let Some(previous) = self.cancel_before {
            if view.success("github_device_flow_cancel") > previous {
                self.cancel_before = None;
                self.login_attempt += 1;
                self.flow_started_at = 0.0;
                self.active_flow.clear();
            } else {
                ui.weak(view.t("common.loading"));
                if !view.busy("github_device_flow_cancel")
                    && ui.button(view.t("common.retry")).clicked()
                {
                    view.run(
                        "github_device_flow_cancel",
                        json!({"flowId":self.active_flow}),
                        &[FLOW, POLL, AUTH],
                    );
                }
                return;
            }
        }
        view.query(
            FLOW,
            "github_device_flow_start",
            json!({"attempt":self.login_attempt}),
        );
        let flow = if view.loading(FLOW) {
            &Value::Null
        } else {
            view.data(FLOW)
        };
        card(ui, |ui| {
            ui.strong(view.t("marketplace.oauth.title"));
            if flow.is_null() {
                pending(ui, view, FLOW, "common.operationFailed");
            }
            let flow_id = text(flow, "flowId");
            if !flow_id.is_empty() {
                if self.active_flow != flow_id {
                    self.active_flow = flow_id.to_owned();
                    self.flow_started_at = now;
                    self.poll_at = now + flow["interval"].as_f64().unwrap_or(5.0).max(1.0);
                    self.poll_revision = view.revision(POLL);
                }
                let uri = text(flow, "verificationUri");
                if uri == "https://github.com/login/device" {
                    ui.hyperlink_to(view.t("marketplace.oauth.openBrowserBtn"), uri);
                }
                ui.label(RichText::new(text(flow, "userCode")).monospace().size(22.0));
                if ui.button(view.t("common.copy")).clicked() {
                    ui.ctx().copy_text(text(flow, "userCode").to_owned());
                }
                let poll = if self.poll_flow == flow_id {
                    view.data(POLL)
                } else {
                    &Value::Null
                };
                if view.revision(POLL) != self.poll_revision {
                    self.poll_revision = view.revision(POLL);
                    match text(poll, "kind") {
                        "authorized" => {
                            view.edit("marketplaceDevLogin", poll["login"].clone());
                            view.actions.invalidate.extend([
                                AUTH,
                                "cloud_sync_e2ee_status",
                                "marketplace_my_likes",
                                "marketplace_my_packs",
                            ]);
                            self.login_open = false;
                            self.login_attempt += 1;
                            self.active_flow.clear();
                            ui.ctx().request_repaint();
                        }
                        "slowDown" => {
                            self.poll_at = now + flow["interval"].as_f64().unwrap_or(5.0) + 5.0;
                        }
                        _ => {}
                    }
                }
                let expired =
                    now - self.flow_started_at >= flow["expiresIn"].as_f64().unwrap_or(900.0);
                if text(poll, "kind") == "error" {
                    ui.label(text(poll, "message"));
                }
                if !expired
                    && self.login_open
                    && text(poll, "kind") != "error"
                    && now >= self.poll_at
                    && !view.loading(POLL)
                {
                    self.poll_attempt += 1;
                    self.poll_flow = flow_id.to_owned();
                    view.query(
                        POLL,
                        "github_device_flow_poll",
                        json!({"flowId":flow_id,"attempt":self.poll_attempt}),
                    );
                    self.poll_at = now + flow["interval"].as_f64().unwrap_or(5.0).max(1.0);
                }
                ui.weak(view.t(if expired {
                    "common.retry"
                } else {
                    "marketplace.oauth.waiting"
                }));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button(view.t("common.retry")).clicked() {
                    self.cancel_before = Some(view.success("github_device_flow_cancel"));
                    view.run(
                        "github_device_flow_cancel",
                        json!({"flowId":flow["flowId"]}),
                        &[FLOW, POLL],
                    );
                }
                if ui.button(view.t("common.cancel")).clicked() {
                    self.cancel_before = Some(view.success("github_device_flow_cancel"));
                    view.run(
                        "github_device_flow_cancel",
                        json!({"flowId":flow["flowId"]}),
                        &[FLOW, POLL, AUTH],
                    );
                    self.login_open = false;
                }
            });
        });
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

fn withdraw(ui: &mut egui::Ui, view: &mut crate::View<'_>, item: &Value) {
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
