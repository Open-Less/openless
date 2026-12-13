use super::*;
use std::sync::OnceLock;

const CLAIM: &str = "cloud_sync_e2ee_claim_setup_prompt";

fn disclosure(locale: &str) -> &'static Value {
    static TEXT: OnceLock<Value> = OnceLock::new();
    let all = TEXT.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../src/features/cloud-sync/disclosure.json"
        ))
        .expect("cloud sync disclosure must be valid JSON")
    });
    &all[if locale.starts_with("zh") {
        "zh-CN"
    } else {
        "en"
    }]
}

pub(super) fn updated_notice(locale: &str) -> &'static str {
    disclosure(locale)["updatedDescription"]
        .as_str()
        .unwrap_or_default()
}

pub(super) fn terms(ui: &mut Ui, locale: &str, updated: bool, checked: &mut bool) {
    let copy = disclosure(locale);
    let text = |key: &str| copy[key].as_str().unwrap_or_default();
    ui.strong(text(if updated {
        "updatedTitle"
    } else {
        "firstTimeTitle"
    }));
    if updated {
        ui.label(text("updatedDescription"));
    }
    ui.strong(text("apiKeyNotice"));
    ui.label(text("apiProviderUse"));
    ui.label(text("intro"));
    ui.monospace(CONSENT_VERSION);
    for section in copy["sections"].as_array().into_iter().flatten() {
        ui.strong(section["title"].as_str().unwrap_or_default());
        ui.label(section["body"].as_str().unwrap_or_default());
    }
    ui.label(text("draftBoundary"));
    ui.label(text(if updated {
        "cancelHint"
    } else {
        "firstTimeCancelHint"
    }));
    ui.checkbox(
        checked,
        text(if updated {
            "checkbox"
        } else {
            "firstTimeCheckbox"
        }),
    );
}

#[derive(Default)]
pub(crate) struct Welcome {
    dialog: Option<Cloud>,
}

impl Welcome {
    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>) -> bool {
        let ink = ui.visuals().text_color();
        let border = if ui.visuals().dark_mode {
            egui::Color32::from_rgb(63, 63, 70)
        } else {
            egui::Color32::from_rgb(212, 212, 216)
        };
        let icon = egui::Atom::paint(egui::Vec2::splat(16.0), move |ui, args| {
            crate::icons::paint(ui, "cloud", args.rect.center(), 16.0, ink);
        });
        let label = egui::RichText::new(view.t("cloudSync.restore"))
            .font(crate::ui::semibold(14.0))
            .color(ink);
        let restore = ui.scope(|ui| {
            ui.spacing_mut().button_padding.x = 18.0;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
            ui.add(
                egui::Button::new((icon, label))
                    .gap(4.0)
                    .wrap()
                    .min_size(egui::vec2(0.0, 40.0))
                    .corner_radius(20)
                    .stroke(egui::Stroke::new(1.0, border)),
            )
        });
        if restore.inner.clicked() {
            self.dialog = Some(Cloud::default());
            view.actions
                .invalidate
                .extend([STATUS, "marketplace_auth_status"]);
            ui.ctx().request_repaint();
            return true;
        }
        let Some(cloud) = &mut self.dialog else {
            return false;
        };
        let close = crate::ui::dialog(
            ui,
            "guide-cloud-sync",
            view.t("cloudSync.restore"),
            630.0,
            |ui| {
                let back = ui.button(view.t("common.close")).clicked();
                if !back {
                    cloud.show_sync(ui, view);
                }
                back
            },
        );
        if close {
            self.dialog = None;
            ui.ctx().request_repaint();
        }
        self.dialog.is_some()
    }
}

// The only automatic mutation is the Core's local, one-time prompt marker.
// A positive result can open settings, never start an encrypted sync operation.
#[derive(Default)]
pub(crate) struct SetupPrompt {
    foreground: bool,
    eligibility: (u64, u64, u64),
    due: Option<f64>,
    pending: Option<(u64, Value)>,
    open: Option<Value>,
    dismissed: Option<Value>,
}

impl SetupPrompt {
    pub(crate) fn owns_modal(ui: &Ui) -> bool {
        let layer = egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("cloud-setup-prompt"),
        );
        ui.memory(|memory| memory.top_modal_layer() == Some(layer))
    }

    pub(crate) fn show(&mut self, ui: &Ui, view: &mut View<'_>, blocked: bool) -> bool {
        let visible = !blocked
            && ui.input(|input| input.focused)
            && view.success("set_desktop_onboarding_finished") == 0
            && view.store.error.is_none()
            && view.actions.confirm.is_none();
        if !visible {
            self.foreground = false;
            self.due = None;
            self.open = None;
            self.pending = None;
            return false;
        }
        let now = ui.ctx().time();
        if !self.foreground {
            self.foreground = true;
            view.actions.invalidate.push(STATUS);
            self.due = Some(now + 0.3);
            ui.ctx().request_repaint_after_secs(0.3);
            return false;
        }
        view.read(STATUS);
        view.read("get_credentials");
        let signature = (
            view.revision(STATUS),
            view.revision("get_credentials"),
            view.revision("get_settings_snapshot"),
        );
        if signature != self.eligibility {
            self.eligibility = signature;
            self.due = Some(now + 0.3);
        }
        if !view.settled(STATUS)
            || !view.settled("get_credentials")
            || !view.settled("get_settings_snapshot")
            || view.busy(CLAIM)
            || busy(view)
        {
            return false;
        }
        let status = view.data(STATUS);
        if !valid_status(status)
            || !server_matches(view, status)
            || status["recoveryRequired"] != false
            || status["syncState"] == "syncing"
        {
            return false;
        }
        let identity = identity(status);
        let updated = status["enabled"] == true && status["consentVersion"] != CONSENT_VERSION;
        let configured = crate::guide::configured(view.data("get_credentials"));
        if let Some((before, claimed_for)) = self.pending.take() {
            if view.success(CLAIM) == before + 1
                && view.data(CLAIM) == true
                && claimed_for == identity
                && configured
                && status["enabled"] == false
            {
                self.open = Some(identity.clone());
            }
        }
        if self.open.as_ref() != Some(&identity) || status["enabled"] != false || !configured {
            self.open = None;
        }
        let review = json!([identity, status["consentVersion"], CONSENT_VERSION]);
        if let Some(due) = self.due {
            if now < due {
                ui.ctx().request_repaint_after_secs((due - now) as f32);
                return false;
            }
            self.due = None;
            if status["enabled"] == false && configured && self.open.is_none() && stable(status) {
                self.pending = Some((view.success(CLAIM), identity));
                view.run(CLAIM, json!({}), &[]);
            }
        }
        if !updated && self.open.is_none() {
            return false;
        }
        if updated && self.dismissed.as_ref() == Some(&review) {
            return false;
        }
        let copy = disclosure(view.locale);
        let title = if updated {
            copy["updatedTitle"].as_str().unwrap_or_default()
        } else {
            view.t("cloudSyncE2ee.setupPromptTitle")
        };
        let mut setup = false;
        let opening = !Self::owns_modal(ui);
        let close = crate::ui::dialog(ui, "cloud-setup-prompt", title, 440.0, |ui| {
            if updated {
                ui.label(copy["updatedDescription"].as_str().unwrap_or_default());
                ui.label(copy["cancelHint"].as_str().unwrap_or_default());
            } else {
                ui.label(view.t("cloudSyncE2ee.setupPromptBody"));
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                let later = ui.button(view.t("cloudSyncE2ee.setupPromptLater"));
                if opening {
                    later.request_focus();
                }
                setup = ui.button(view.t("cloudSyncE2ee.setupPromptOpen")).clicked();
                later.clicked() || setup
            })
            .inner
        });
        if close {
            if updated {
                self.dismissed = Some(review);
            }
            self.open = None;
            ui.ctx().request_repaint();
        }
        setup
    }
}
