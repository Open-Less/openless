use super::*;
use std::time::Duration;

const FLOW: &str = "styles.oauth.flow";
const POLL: &str = "styles.oauth.poll";
const CANCEL: &str = "github_device_flow_cancel";
const URI: &str = "https://github.com/login/device";
const ACCOUNT_DATA: &[&str] = &[
    AUTH,
    "cloud_sync_e2ee_status",
    "marketplace_my_likes",
    "marketplace_my_packs",
    DETAIL,
];

#[derive(Default)]
pub(crate) struct Login {
    open: bool,
    starting: Option<u64>,
    cancelled_start: Option<u64>,
    device: Option<Device>,
    error: Option<String>,
    success: Option<(String, f64)>,
    logout_revision: u64,
}

struct Device {
    id: String,
    code: String,
    expires: f64,
    interval: f64,
    next: f64,
    polling: Option<u64>,
    copied_until: f64,
}

impl Login {
    pub(crate) fn show(&mut self, context: &egui::Context, view: &mut crate::View<'_>) {
        if self.logout_revision != view.success("marketplace_logout") {
            self.logout_revision = view.success("marketplace_logout");
            view.edit("marketplaceDevLogin", json!(""));
        }
        self.open |= view.actions.sign_in;
        // A cancelled start may still return a new device flow. Cancel that exact id
        // before allowing another login to take ownership of the request slot.
        if let Some(before) = self.cancelled_start {
            if !view.loading(FLOW) {
                self.cancelled_start = None;
                if view.revision(FLOW) > before {
                    if let Some(id) = view.data(FLOW)["flowId"].as_str() {
                        view.run(CANCEL, json!({"flowId":id}), &[FLOW, POLL, AUTH]);
                    }
                }
            }
        }
        if !self.open {
            return;
        }
        let now = context.input(|input| input.time);
        if self
            .success
            .as_ref()
            .is_some_and(|(_, until)| now >= *until)
        {
            self.close(view);
            return;
        }
        let modal_id = egui::Id::unique("github-sign-in");
        let dark = context.theme() == egui::Theme::Dark;
        let card_fill = if dark {
            egui::Color32::from_rgb(30, 31, 35)
        } else {
            egui::Color32::WHITE
        };
        let card_stroke = egui::Stroke::new(
            1.0,
            if dark {
                egui::Color32::from_rgb(52, 53, 58)
            } else {
                egui::Color32::from_rgb(228, 228, 231)
            },
        );
        let dialog = egui::Modal::new(modal_id)
            .backdrop_color(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 144))
            .frame(
                egui::Frame::new()
                    .fill(card_fill)
                    .stroke(card_stroke)
                    .corner_radius(22)
                    .inner_margin(24),
            )
            .show(context, |ui| {
                let mut closed = false;
                crate::motion::paint_modal_enter(ui, modal_id, |ui| {
                    ui.set_width((context.content_rect().width() - 60.0).clamp(180.0, 410.0));
                    ui.label(
                        egui::RichText::new(view.t("marketplace.oauth.title"))
                            .font(crate::ui::semibold(17.5)),
                    );
                    ui.add_space(10.0);
                    if let Some((login, _)) = &self.success {
                        ui.strong(
                            view.t("marketplace.oauth.successAs")
                                .replace("{{login}}", login),
                        );
                        ui.add_space(12.0);
                        closed = crate::ui::primary_pill_button(ui, view.t("common.close"), true)
                            .clicked();
                        return;
                    }
                    if !view.busy(CANCEL) && self.error.is_none() && self.cancelled_start.is_none()
                    {
                        if self.device.is_none() {
                            self.start(ui, view, now);
                        }
                        if let Some(device) = &mut self.device {
                            match device.tick(ui, view, now) {
                                Ok(Some(login)) => {
                                    view.edit("marketplaceDevLogin", json!(login));
                                    view.actions.invalidate.extend_from_slice(ACCOUNT_DATA);
                                    self.success = Some((login, now + 1.2));
                                    self.device = None;
                                    context.request_repaint();
                                    context.request_repaint_after(Duration::from_millis(1200));
                                    return;
                                }
                                Ok(None) => {}
                                Err(error) => self.error = Some(error),
                            }
                        }
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                        ui.add_space(8.0);
                        if crate::ui::primary_pill_button(
                            ui,
                            view.t("marketplace.oauth.retryBtn"),
                            true,
                        )
                        .clicked()
                        {
                            self.close(view);
                            self.open = true;
                            context.request_repaint();
                        }
                    } else if self.device.is_none() {
                        ui.horizontal(|ui| {
                            crate::agent_loader::paint_loader(
                                ui,
                                modal_id.with("oauth-loader"),
                                crate::agent_loader::AgentState::Waiting,
                                18.0,
                                card_fill,
                            );
                            crate::agent_loader::status_shimmer_label(
                                ui,
                                view.t("marketplace.oauth.generating"),
                                true,
                            );
                        });
                    }
                    ui.add_space(12.0);
                    closed = crate::ui::secondary_button(
                        ui,
                        None,
                        view.t("marketplace.oauth.cancelBtn"),
                        true,
                    )
                    .clicked();
                });
                closed
            });
        if dialog.inner || dialog.should_close() {
            self.close(view);
        }
    }

    fn close(&mut self, view: &mut crate::View<'_>) {
        if self.starting.is_some() && view.loading(FLOW) {
            self.cancelled_start = self.starting;
        } else if self.device.is_some() || self.starting.is_some() {
            let id = self.device.as_ref().map(|device| &device.id);
            view.run(CANCEL, json!({"flowId":id}), &[FLOW, POLL, AUTH]);
        }
        self.device = None;
        self.starting = None;
        self.success = None;
        self.error = None;
        self.open = false;
    }

    fn start(&mut self, ui: &egui::Ui, view: &mut crate::View<'_>, now: f64) {
        let Some(before) = self.starting else {
            self.starting = Some(view.revision(FLOW));
            view.query(
                FLOW,
                "github_device_flow_start",
                json!({"attempt":uuid::Uuid::new_v4().to_string()}),
            );
            return;
        };
        if view.loading(FLOW) {
            return;
        }
        let flow = view.data(FLOW);
        let id = text(flow, "flowId");
        let code = text(flow, "userCode");
        if !view.settled(FLOW)
            || view.revision(FLOW) <= before
            || id.is_empty()
            || code.is_empty()
            || text(flow, "verificationUri") != URI
        {
            self.error = Some(view.t("common.operationFailed").into());
            return;
        }
        let interval = flow["interval"]
            .as_f64()
            .filter(|n| *n > 0.0)
            .unwrap_or(5.0);
        self.device = Some(Device {
            id: id.to_owned(),
            code: code.to_owned(),
            expires: now + flow["expiresIn"].as_f64().unwrap_or(900.0).max(0.0),
            interval,
            next: now + interval,
            polling: None,
            copied_until: 0.0,
        });
        self.starting = None;
        ui.ctx().open_url(egui::OpenUrl::new_tab(URI));
    }
}

impl Device {
    fn tick(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        now: f64,
    ) -> Result<Option<String>, String> {
        if let Some(before) = self.polling {
            if !view.loading(POLL) {
                self.polling = None;
                if view.revision(POLL) <= before || !view.settled(POLL) {
                    return Err(view.t("common.operationFailed").into());
                }
                let poll = view.data(POLL);
                match text(poll, "kind") {
                    "authorized" if !text(poll, "login").is_empty() => {
                        return Ok(Some(text(poll, "login").to_owned()))
                    }
                    "slowDown" => self.interval += 5.0,
                    "pending" => {}
                    "error" => return Err(text(poll, "message").to_owned()),
                    _ => return Err(view.t("common.operationFailed").into()),
                }
                self.next = now + self.interval;
            }
        }
        if now >= self.expires {
            return Err(match view.locale {
                "zh-CN" => "GitHub 授权已过期，请重试。",
                "zh-TW" => "GitHub 授權已過期，請重試。",
                _ => "GitHub authorization expired. Start again.",
            }
            .into());
        }
        if now >= self.next && self.polling.is_none() {
            self.polling = Some(view.revision(POLL));
            view.query(
                POLL,
                "github_device_flow_poll",
                json!({"flowId":self.id,"attempt":uuid::Uuid::new_v4().to_string()}),
            );
        }
        ui.label(
            view.t("marketplace.oauth.browserHint")
                .replace("{{uri}}", URI),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&self.code).monospace().size(24.0));
            let copy = if self.copied_until > now {
                "marketplace.oauth.copied"
            } else {
                "marketplace.oauth.copyBtn"
            };
            if ui.button(view.t(copy)).clicked() {
                ui.ctx().copy_text(self.code.clone());
                self.copied_until = now + 1.5;
            }
        });
        ui.hyperlink_to(view.t("marketplace.oauth.openBrowserBtn"), URI);
        let seconds = (self.expires - now).ceil() as u64;
        ui.weak(format!(
            "{}  {}:{:02}",
            view.t("marketplace.oauth.waiting"),
            seconds / 60,
            seconds % 60
        ));
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        Ok(None)
    }
}
