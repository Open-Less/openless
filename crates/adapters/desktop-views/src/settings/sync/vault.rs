//! Private material is delivered only to this request's initiating surface.
use super::*;

pub(super) enum PrivateResult {
    Recovery(ProtectedValue, RecoveryReceipt),
    Pairing(ProtectedValue),
    Request(ProtectedValue, String),
    Invitation(ProtectedValue, ProtectedValue),
}
impl PrivateResult {
    fn part(&self, index: usize) -> String {
        let value = match self {
            Self::Recovery(v, _) | Self::Pairing(v) => v,
            Self::Request(v, f) => {
                if index == 0 {
                    v
                } else {
                    return f.clone();
                }
            }
            Self::Invitation(address, pin) => {
                if index == 0 {
                    address
                } else {
                    pin
                }
            }
        };
        String::from_utf8_lossy(&value.0).into_owned()
    }
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    #[default]
    None,
    Create,
    Recover,
    Pair,
    Approve,
    Enroll,
    Unlock,
    Change,
}
impl Form {
    fn title(self) -> &'static str {
        match self {
            Self::Create => "vaultSync.create",
            Self::Recover => "vaultSync.recover",
            Self::Pair => "vaultSync.pair",
            Self::Approve => "vaultSync.approve",
            Self::Enroll => "vaultSync.enroll",
            Self::Unlock => "vaultSync.unlock",
            Self::Change => "vaultSync.change",
            Self::None => unreachable!("closed vault form"),
        }
    }
}
#[derive(Default)]
pub(super) struct SecretInputs {
    passphrase: String,
    old: String,
    phrase: String,
    receipt: String,
    address: String,
    pin: String,
    request: String,
    fingerprint: String,
}
fn take(input: &mut String) -> ProtectedInput {
    protected(std::mem::take(input))
}
fn optional(input: &mut String) -> Option<ProtectedInput> {
    (!input.is_empty()).then(|| take(input))
}
impl Desktop {
    pub(super) fn open_sync_form(&mut self, form: Form) {
        let c = &mut self.settings.cloud;
        c.inputs = Default::default();
        c.form = form;
        c.form_binding = if form == Form::Recover {
            c.details.as_ref().and_then(|d| d.binding)
        } else {
            None
        };
        c.problem = None;
        c.join = false;
        if form == Form::None {
            self.return_to_sync();
            return;
        }
        self.dialog_with_cancel(
            form.title(),
            move |d, u| d.sync_form(u, form),
            |d| d.open_sync_form(Form::None),
        );
        self.present_as(DialogStyle::Form { width: 570. });
    }
    fn submit_form(&mut self) {
        let c = &mut self.settings.cloud;
        let input = &mut c.inputs;
        if c.form == Form::Recover {
            let current = c.details.as_ref().and_then(|v| v.binding);
            if current != c.form_binding {
                self.open_sync_form(Form::None);
                self.settings.cloud.problem = Some("vaultSync.changed");
                return;
            }
            if let Some(binding) = c.form_binding {
                let phrase = take(&mut input.phrase);
                let receipt = optional(&mut input.receipt);
                let passphrase = optional(&mut input.passphrase);
                self.open_sync_form(Form::None);
                self.check_recovery(binding, phrase, receipt, passphrase);
                return;
            }
        }
        let op = match c.form {
            Form::None => return,
            Form::Create => optional(&mut input.passphrase)
                .map_or(SyncOperation::Create, SyncOperation::CreateWithPassphrase),
            Form::Recover => SyncOperation::RecoverWithReceipt {
                phrase: take(&mut input.phrase),
                receipt: optional(&mut input.receipt),
                passphrase: optional(&mut input.passphrase),
            },
            Form::Pair => SyncOperation::Pair {
                address: take(&mut input.address),
                pin: take(&mut input.pin),
            },
            Form::Approve => SyncOperation::Approve {
                request: take(&mut input.request),
                fingerprint: std::mem::take(&mut input.fingerprint),
            },
            Form::Enroll => {
                let receipt = take(&mut input.receipt);
                if let Some(passphrase) = optional(&mut input.passphrase) {
                    SyncOperation::EnrollWithPassphrase {
                        receipt,
                        passphrase,
                    }
                } else {
                    SyncOperation::Enroll(receipt)
                }
            }
            Form::Unlock => SyncOperation::Unlock(take(&mut input.passphrase)),
            Form::Change => SyncOperation::ChangePassphrase {
                old: optional(&mut input.old),
                new: optional(&mut input.passphrase),
            },
        };
        self.open_sync_form(Form::None);
        self.sync_action(op);
    }
    fn sync_form(&self, u: &Ui, form: Form) -> Vec<Control> {
        let input = &self.settings.cloud.inputs;
        let passphrase = || {
            u.editor(
                "sync-pass",
                "vaultSync.passphrase",
                &input.passphrase,
                Field::Secret,
                |d, v| d.settings.cloud.inputs.passphrase = v,
            )
        };
        let mut rows = vec![];
        let mut action = form.title();
        let checking = self.settings.cloud.form_binding.is_some();
        let enabled = match form {
            Form::None => return vec![],
            Form::Create => {
                rows.extend([u.hint("vaultSync.createHint"), passphrase()]);
                true
            }
            Form::Recover => {
                if checking {
                    action = "vaultSync.checkAndDisconnect"
                }
                rows.extend([
                    u.hint(if checking {
                        "vaultSync.reconnectHint"
                    } else {
                        "vaultSync.recoverHint"
                    }),
                    u.editor(
                        "sync-recovery",
                        "vaultSync.phrase",
                        &input.phrase,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.phrase = v,
                    ),
                    u.editor(
                        "sync-receipt",
                        "vaultSync.optionalReceipt",
                        &input.receipt,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.receipt = v,
                    ),
                    u.hint("vaultSync.noAnchor"),
                    passphrase(),
                ]);
                !input.phrase.is_empty()
            }
            Form::Pair => {
                rows.extend([
                    u.hint("vaultSync.pairHint"),
                    u.editor(
                        "sync-address",
                        "vaultSync.address",
                        &input.address,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.address = v,
                    ),
                    u.editor(
                        "sync-pin",
                        "vaultSync.pin",
                        &input.pin,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.pin = v,
                    ),
                ]);
                action = "vaultSync.newRequest";
                !input.address.is_empty() && !input.pin.is_empty()
            }
            Form::Approve => {
                rows.extend([
                    u.hint("vaultSync.verify"),
                    u.editor(
                        "sync-request",
                        "vaultSync.request",
                        &input.request,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.request = v,
                    ),
                    u.field("vaultSync.fingerprint", &input.fingerprint, |d, v| {
                        d.settings.cloud.inputs.fingerprint = v
                    }),
                ]);
                !input.request.is_empty() && !input.fingerprint.is_empty()
            }
            Form::Enroll => {
                rows.extend([
                    u.editor(
                        "sync-receipt",
                        "vaultSync.receipt",
                        &input.receipt,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.receipt = v,
                    ),
                    passphrase(),
                ]);
                !input.receipt.is_empty()
            }
            Form::Unlock => {
                rows.extend([
                    u.hint("vaultSync.locked"),
                    u.editor(
                        "sync-unlock",
                        "vaultSync.old",
                        &input.passphrase,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.passphrase = v,
                    ),
                ]);
                !input.passphrase.is_empty()
            }
            Form::Change => {
                rows.extend([u.hint("vaultSync.changeHint")]);
                if self
                    .settings
                    .cloud
                    .details
                    .as_ref()
                    .is_some_and(|d| d.passphrase_required)
                {
                    rows.push(u.editor(
                        "sync-old",
                        "vaultSync.old",
                        &input.old,
                        Field::Secret,
                        |d, v| d.settings.cloud.inputs.old = v,
                    ))
                }
                rows.push(passphrase());
                !input.old.is_empty() || !input.passphrase.is_empty()
            }
        };
        rows.push(u.footer(vec![
                u.button("vaultSync.back", Button::Secondary, Desktop::cancel_dialog),
                u.button(
                    action,
                    if checking {
                        Button::Destructive
                    } else {
                        Button::Primary
                    },
                    Self::submit_form,
                )
                .active_if(enabled),
            ]));
        rows
    }
    pub(super) fn choose_vault(&self, u: &Ui) -> Control {
        let c = &self.settings.cloud;
        let mut rows = vec![step(u, 2, "vaultSync.chooseVault")];
        if !c.restore {
            rows.extend([
                u.label("vaultSync.createPrompt"),
                u.row(vec![
                    u.button("vaultSync.create", Button::Primary, |d| {
                        d.open_sync_form(Form::Create)
                    })
                    .height(36.),
                    u.tap(
                        "sync-change",
                        u.t("vaultSync.changeMethod"),
                        icon_kind("chevLeft", false, false),
                        Self::change_sync_method,
                    ),
                ])
                .wrap(),
                u.divider(),
                disclosure(u, "vaultSync.alreadySetUp", c.join, |c, v| c.join = v),
            ]);
        } else {
            rows.push(u.hint("vaultSync.recoverHint"))
        }
        if c.join || c.restore {
            rows.push(
                u.row(vec![
                    u.button("vaultSync.pair", Button::Secondary, |d| {
                        d.open_sync_form(Form::Pair)
                    }),
                    u.button("vaultSync.recover", Button::Secondary, |d| {
                        d.open_sync_form(Form::Recover)
                    }),
                    u.button("vaultSync.enroll", Button::Secondary, |d| {
                        d.open_sync_form(Form::Enroll)
                    }),
                ])
                .wrap(),
            )
        }
        u.card(rows).gap(12.)
    }
    pub(super) fn sync_action(&mut self, op: SyncOperation) {
        let id = self.new_id();
        let binding = self.settings.cloud.binding;
        let visibility = self.settings.cloud.visibility;
        let restore = self.settings.cloud.restore;
        let joining = matches!(
            &op,
            SyncOperation::RecoverWithReceipt { .. }
                | SyncOperation::Enroll(_)
                | SyncOperation::EnrollWithPassphrase { .. }
        );
        let finished = matches!(&op, SyncOperation::Synchronize);
        self.settings.cloud.problem = None;
        self.settings.cloud.action = Some(id);
        self.start_tracked(
            Command::Sync(SyncCommand::Perform(op)),
            move |d| {
                if d.settings.cloud.action == Some(id) {
                    d.settings.cloud.action = None
                }
            },
            |_, _| {},
            move |d, _, result| {
                if d.settings.cloud.binding != binding {
                    return;
                }
                let visible = d.sync_visible() && d.settings.cloud.visibility == visibility;
                if d.settings.cloud.action == Some(id) {
                    d.settings.cloud.action = None
                }
                let value = match result {
                    Ok(OperationOutput::RecoveryPhrase(value, receipt)) => {
                        PrivateResult::Recovery(value, receipt)
                    }
                    Ok(OperationOutput::Pairing(value)) => PrivateResult::Pairing(value),
                    Ok(OperationOutput::PairingRequest {
                        request,
                        fingerprint,
                    }) => PrivateResult::Request(request, fingerprint),
                    Ok(OperationOutput::Invitation { address, pin }) => {
                        PrivateResult::Invitation(address, pin)
                    }
                    Ok(OperationOutput::Completed) => {
                        d.read_sync();
                        if restore && visible && d.settings.cloud.restore {
                            if joining {
                                d.sync_action(SyncOperation::Synchronize)
                            } else if finished {
                                d.cancel_dialog();
                                d.notice("common.saved")
                            }
                        }
                        return;
                    }
                    Err(error) => {
                        if visible {
                            d.sync_problem(error)
                        }
                        return;
                    }
                    _ => return,
                };
                let c = &mut d.settings.cloud;
                if c.consent.is_none() {
                    return;
                }
                if matches!(value, PrivateResult::Recovery(..)) {
                    c.private
                        .retain(|item| !matches!(item, PrivateResult::Recovery(..)));
                    c.hidden = !visible;
                    c.private.push_front(value);
                } else if visible {
                    if c.private.is_empty() {
                        c.hidden = false
                    }
                    c.private.push_back(value);
                }
            },
        )
    }
    fn acknowledge_private(&mut self) {
        let c = &mut self.settings.cloud;
        if let Some(PrivateResult::Recovery(_, receipt)) = c.private.front() {
            let receipt = *receipt;
            let binding = c.binding;
            self.submit(Command::Sync(SyncCommand::Perform(SyncOperation::AcknowledgeRecovery(receipt))),move|d,_,_|{
                let c=&mut d.settings.cloud;
                if binding==c.binding && matches!(c.private.front(),Some(PrivateResult::Recovery(_,current)) if *current==receipt){
                    c.private.pop_front();d.read_sync()
                }
            })
        } else {
            c.private.pop_front();
        }
    }
    pub(super) fn private_sync_result(&self, u: &Ui, value: &PrivateResult) -> Control {
        let (heading, hint, parts): (&str, &str, &[&str]) = match value {
            PrivateResult::Recovery(..) => (
                "vaultSync.saveKey",
                "vaultSync.saveHint",
                &["vaultSync.copyKey"],
            ),
            PrivateResult::Pairing(_) => (
                "vaultSync.receipt",
                "vaultSync.sendRequest",
                &["vaultSync.copy"],
            ),
            PrivateResult::Request(..) => (
                "vaultSync.request",
                "vaultSync.sendRequest",
                &["vaultSync.request", "vaultSync.fingerprint"],
            ),
            PrivateResult::Invitation(..) => (
                "vaultSync.invite",
                "vaultSync.inviteHint",
                &["vaultSync.address", "vaultSync.pin"],
            ),
        };
        if self.settings.cloud.hidden {
            return u.tap(
                "sync-reveal",
                u.t(heading),
                Kind::Button(Button::Primary),
                |d| d.settings.cloud.hidden = false,
            );
        }
        let recovery = matches!(value, PrivateResult::Recovery(..));
        let mut rows = vec![
            if recovery {
                step(u, 3, heading)
            } else {
                u.heading(heading)
            },
            u.hint(hint),
        ];
        for (i, key) in parts.iter().enumerate() {
            if parts.len() > 1 {
                rows.push(u.label(key))
            }
            rows.push(u.document(value.part(i)));
            rows.push(u.row(vec![u.tap(
                ("sync-copy", i),
                u.t(if recovery {
                    "vaultSync.copyKey"
                } else {
                    "vaultSync.copy"
                }),
                Kind::Button(Button::Secondary),
                move |d| {
                    if let Some(value) = d.settings.cloud.private.front()
                        && !d.settings.cloud.hidden
                    {
                        d.effects.push(Effect::Copy(value.part(i)))
                    }
                },
            )]));
        }
        rows.push(u.row(vec![u.button(
            if recovery {
                "vaultSync.saved"
            } else {
                "common.close"
            },
            Button::Primary,
            Self::acknowledge_private,
        )]));
        u.card(rows).gap(12.)
    }
}
