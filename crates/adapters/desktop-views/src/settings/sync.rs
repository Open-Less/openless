use super::*;
use openless_facade::{
    credentials::{ProtectedInput, ProtectedValue},
    sync::*,
};
mod connection;
mod management;
mod reconnect;
mod vault;
use connection::Connection;
use vault::{Form, PrivateResult, SecretInputs};

#[derive(Default)]
pub(super) struct Cloud {
    state: Option<SyncState>,
    details: Option<SyncDetails>,
    connection: Connection,
    form: Form,
    inputs: SecretInputs,
    private: std::collections::VecDeque<PrivateResult>,
    hidden: bool,
    binding: u64,
    visibility: u64,
    consent: Option<Consent>,
    advanced: bool,
    join: bool,
    lost: bool,
    restore: bool,
    problem: Option<&'static str>,
    action: Option<u64>,
    checking: Option<u64>,
    form_binding: Option<SyncBinding>,
    reconnect: Option<reconnect::Reconnect>,
}
impl Cloud {
    fn clear_inputs(&mut self) {
        self.form = Form::None;
        self.form_binding = None;
        self.inputs = SecretInputs::default();
        self.private
            .retain(|v| matches!(v, PrivateResult::Recovery(..)));
        self.hidden = true;
        self.visibility = self.visibility.wrapping_add(1);
        self.advanced = false;
        self.join = false;
        self.lost = false;
        self.problem = None;
        self.action = None;
    }
    fn invalidate(&mut self) {
        self.clear_inputs();
        self.private.clear();
        self.binding = self.binding.wrapping_add(1);
    }
}
fn protected(text: String) -> ProtectedInput {
    ProtectedInput(text.into_bytes().into_boxed_slice())
}
fn name(scope: Scope) -> &'static str {
    match scope {
        Scope::Core => "vaultSync.core",
        Scope::History => "vaultSync.history",
        Scope::Credentials => "vaultSync.credentials",
    }
}
fn step(u: &Ui, index: u8, title: &str) -> Control {
    let marks = (1..=3)
        .map(|n| {
            u.row(vec![])
                .size(16., 4.)
                .fill(if n <= index { u.p.blue } else { u.p.line })
                .round(2.)
        })
        .collect();
    u.row(vec![
        u.number(format!("{index} / 3"), 13., Weight::Regular, u.p.muted),
        u.row(marks).gap(4.),
        u.text(u.t(title), 16., Weight::Semibold, u.p.ink).grow(),
    ])
    .gap(12.)
}
fn disclosure(
    u: &Ui,
    key: &'static str,
    expanded: bool,
    change: impl Fn(&mut Cloud, bool) + 'static,
) -> Control {
    u.tap(
        key,
        u.t(key),
        icon_kind(
            if expanded { "chevDown" } else { "chevRight" },
            false,
            false,
        ),
        move |d| change(&mut d.settings.cloud, !expanded),
    )
    .height(32.)
}
impl Desktop {
    pub(crate) fn read_sync(&mut self) {
        self.query(
            || SnapshotRequest::Sync,
            |d, p| {
                let Projection::Sync(state) = p else { return };
                let cloud = &mut d.settings.cloud;
                let consent = match state {
                    SyncState::Ready { consent, .. } | SyncState::Synchronizing(consent) => {
                        Some(consent.clone())
                    }
                    SyncState::Disconnected | SyncState::AwaitingDisclosure(_) => None,
                    SyncState::Paused(_) | SyncState::Conflict(_) => cloud.consent.clone(),
                };
                let proposal_changed = match (&cloud.state, state) {
                    (
                        Some(SyncState::AwaitingDisclosure(old)),
                        SyncState::AwaitingDisclosure(new),
                    ) => old != new,
                    (Some(SyncState::AwaitingDisclosure(_)), SyncState::Disconnected)
                    | (Some(SyncState::Disconnected), SyncState::AwaitingDisclosure(_)) => true,
                    _ => false,
                };
                if cloud.consent != consent || proposal_changed {
                    cloud.invalidate();
                    cloud.consent = consent;
                    d.end_sync_connection();
                    d.return_to_sync();
                }
                d.settings.cloud.state = Some(state.clone());
            },
        );
        self.query(
            || SnapshotRequest::SyncDetails,
            |d, p| {
                if let Projection::SyncDetails(summary) = p {
                    d.settings.cloud.details = Some(summary.clone());
                }
            },
        );
    }
    pub(crate) fn clear_cloud_inputs(&mut self) {
        self.discard_recovery();
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.title.starts_with("vaultSync."))
        {
            self.modal = None
        }
        self.end_sync_connection();
        self.settings.cloud.clear_inputs();
        self.settings.cloud.restore = false;
        self.settings.remote = Default::default();
    }
    pub(crate) fn guide_restore(&mut self) {
        self.clear_cloud_inputs();
        self.settings.cloud.restore = true;
        self.read_sync();
        self.show_restore();
    }
    fn return_to_sync(&mut self) {
        if self
            .modal
            .as_ref()
            .is_some_and(|m| m.title.starts_with("vaultSync."))
        {
            self.modal = None;
        }
        if self.settings.cloud.restore && !self.main_hidden {
            self.show_restore()
        }
    }
    fn show_restore(&mut self) {
        self.dialog_with_cancel(
            "desktopGuide.restoreFromCloud",
            |d, u| {
                let mut body = d.sync_panel(u);
                body.push(u.button("common.close", Button::Secondary, Self::cancel_dialog));
                body
            },
            Self::clear_cloud_inputs,
        );
    }
    fn sync_visible(&self) -> bool {
        !self.main_hidden
            && ((self.nav.page == Page::Settings
                && self.settings.section == Section::Cloud
                && self.settings.search.is_empty())
                || self
                    .modal
                    .as_ref()
                    .is_some_and(|m| m.title == "desktopGuide.restoreFromCloud"))
    }
    fn sync_problem(&mut self, error: OperationError) {
        self.settings.cloud.problem = Some(crate::feedback::message(error));
        self.operation_error(error)
    }
    fn sync_panel(&self, u: &Ui) -> Vec<Control> {
        let c = &self.settings.cloud;
        let (Some(state), Some(details)) = (&c.state, &c.details) else {
            return vec![u.loading()];
        };
        let mut body = vec![];
        if let Some(problem) = c.problem {
            body.push(u.text(u.t(problem), 13., Weight::Regular, u.p.red));
        }
        if details.cleanup_pending {
            body.push(u.card(vec![
                u.heading("vaultSync.attention"),
                u.hint("vaultSync.cleanupPending"),
                u.row(vec![u.button(
                    "vaultSync.retryDisconnect",
                    Button::Secondary,
                    Desktop::disconnect_sync,
                )]),
            ]));
            return body;
        }
        if c.checking.is_some() {
            body.push(u.card(vec![
                u.hint("vaultSync.busy"),
                u.button("common.cancel", Button::Secondary, Self::cancel_recovery),
            ]));
            return body;
        }
        if let Some(pending) = &c.reconnect {
            if c.connection.open() || matches!(state, SyncState::Disconnected) {
                body.push(self.setup_sync(u));
            } else if let SyncState::AwaitingDisclosure(proposal) = state {
                body.push(self.review_sync(u, proposal));
                body.push(u.button("common.cancel", Button::Ghost, Self::cancel_recovery));
            } else if let SyncState::Ready { consent, .. } = state {
                body.push(self.finish_recovery_card(u, pending, consent, details));
            } else {
                body.push(u.card(vec![
                    u.hint("vaultSync.changed"),
                    u.button("common.cancel", Button::Secondary, Self::cancel_recovery),
                ]));
            }
            return body;
        }
        if c.connection.open() {
            body.push(self.setup_sync(u));
            return body;
        }
        if let Some(value) = c.private.front() {
            body.push(self.private_sync_result(u, value));
            if matches!(value, PrivateResult::Recovery(..)) {
                return body;
            }
        }
        if matches!(
            state,
            SyncState::Ready {
                recovery_pending: true,
                ..
            }
        ) {
            body.push(u.card(vec![
                step(u, 3, "vaultSync.saveKey"),
                u.hint("vaultSync.saveHint"),
                u.row(vec![u.button("vaultSync.saveKey", Button::Primary, |d| {
                    d.sync_action(SyncOperation::ResumeRecovery)
                })]),
            ]));
            return body;
        }

        if details.login_required && !matches!(state, SyncState::Disconnected) {
            body.push(u.card(vec![
                u.heading("vaultSync.attention"),
                u.row(vec![u.button("vaultSync.signIn", Button::Primary, |d| {
                    d.official_sync(true)
                })]),
            ]));
        } else if details.locked {
            body.push(self.locked_status(u, details));
        } else {
            match state {
                SyncState::Disconnected => body.push(self.setup_sync(u)),
                SyncState::AwaitingDisclosure(p) => body.push(self.review_sync(u, p)),
                SyncState::Ready { devices, .. }
                    if devices.is_empty() && details.current_device.is_none() =>
                {
                    body.push(self.choose_vault(u))
                }
                SyncState::Ready {
                    consent, devices, ..
                } => {
                    body.push(self.sync_status(u, details));
                    body.push(self.sync_scopes(u, &consent.0.config));
                    body.push(self.sync_devices(u, details, devices));
                }
                SyncState::Synchronizing(_) => {
                    body.push(u.passive(u.t("vaultSync.syncing"), Kind::Skeleton))
                }
                SyncState::Paused(error) => {
                    let mut rows = vec![
                        u.heading("vaultSync.attention"),
                        u.label(crate::feedback::message(OperationError::Sync(*error))),
                    ];
                    if !matches!(
                        error,
                        SyncError::Integrity | SyncError::Revoked | SyncError::Rollback
                    ) {
                        rows.push(u.row(vec![u.button("common.retry", Button::Secondary, |d| {
                            d.sync_action(SyncOperation::Synchronize)
                        })]));
                    }
                    body.push(u.card(rows))
                }
                SyncState::Conflict(list) => self.sync_conflicts(u, list, &mut body),
            }
        }
        if !c.restore {
            body.push(self.sync_advanced(u, details, state))
        }
        body
    }
    pub(super) fn cloud(&self, u: &Ui) -> Vec<Control> {
        self.sync_panel(u)
    }
}
