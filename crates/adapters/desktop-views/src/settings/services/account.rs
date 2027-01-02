use super::*;

#[derive(Default)]
pub(super) struct Login {
    request: Option<u64>,
    operation: Option<OperationId>,
    email: Option<String>,
    error: Option<&'static str>,
}

impl Editor {
    pub(super) fn authorizing(&self) -> bool {
        self.login.request.is_some()
    }
    pub(super) fn can_save(&self) -> bool {
        if self.pending_save || self.authorizing() {
            return false;
        }
        if self.auth != Auth::OAuth {
            return true;
        }
        matches!(&self.channel.target,ChannelTarget::Cloud(c) if c.credential.is_some() && c.model.as_ref().is_some_and(|id|self.models.iter().any(|model|model.id==*id)))
    }
    fn clear_identity(&mut self) {
        self.grant = None;
        self.login = Login::default();
        self.models.clear();
        if let ChannelTarget::Cloud(channel) = &mut self.channel.target {
            channel.credential = None;
            channel.model = None;
        }
    }
}
impl Desktop {
    pub(super) fn retire_failed_grant(&mut self) {
        if self
            .settings
            .services
            .draft
            .as_ref()
            .is_some_and(|e| e.grant.is_some())
        {
            self.discard_login();
            self.editor(|e| {
                e.clear_identity();
                e.login.error = Some("siwc.errors.reauthorization_required");
            });
        }
    }
    pub(super) fn cancel_login(&mut self) {
        if let Some(editor) = self.settings.services.draft.as_mut() {
            editor.login.request = None;
            if let Some(operation) = editor.login.operation.take() {
                self.command(Command::Cancel(operation))
            }
        }
    }
    fn login_current(&self, request: u64) -> bool {
        self.settings
            .services
            .draft
            .as_ref()
            .is_some_and(|e| e.login.request == Some(request))
    }
    pub(super) fn account(&mut self, cmd: ProviderCommand) {
        let request = self.new_id();
        let finishing = matches!(cmd, ProviderCommand::FinishSignIn(_));
        let signing_out = matches!(cmd, ProviderCommand::SignOut(_));
        let inspecting = matches!(cmd, ProviderCommand::Account(_));
        let Some(editor) = &mut self.settings.services.draft else {
            return;
        };
        let id = editor.channel.id;
        editor.login.request = Some(request);
        editor.login.error = None;
        self.start_tracked(
            Command::Providers(cmd),
            move |d| {
                if d.login_current(request) {
                    d.cancel_login()
                }
            },
            move |d, operation| {
                if d.login_current(request) {
                    d.editor(|e| e.login.operation = Some(operation))
                } else {
                    d.command(Command::Cancel(operation))
                }
            },
            move |d, _, output| {
                if !d.login_current(request) {
                    if finishing
                        && let Ok(OperationOutput::ProviderAccount(AccountResult::SignedIn {
                            credential,
                            ..
                        })) = output
                    {
                        d.command(Command::Providers(ProviderCommand::DiscardSignIn(
                            credential,
                        )))
                    }
                    return;
                }
                d.editor(|e| {
                    e.login.request = None;
                    e.login.operation = None;
                });
                match output {
                    Ok(OperationOutput::ProviderAccount(AccountResult::Browser(url))) => {
                        d.effects.push(Effect::OpenUrl(url));
                        d.account(ProviderCommand::FinishSignIn(id));
                    }
                    Ok(OperationOutput::ProviderAccount(AccountResult::SignedIn {
                        credential,
                        email,
                        models,
                    })) => {
                        // The prior grant remains usable until a replacement is in hand.
                        if finishing {
                            d.discard_login();
                        }
                        d.change_editor(|e| {
                            if let ChannelTarget::Cloud(channel) = &mut e.channel.target {
                                channel.model = channel
                                    .model
                                    .take()
                                    .filter(|id| models.iter().any(|model| model.id == *id));
                                channel.credential = Some(credential.clone());
                            }
                            if finishing {
                                e.grant = Some(credential)
                            }
                            e.login.email = Some(email);
                            e.models = models;
                        });
                    }
                    Ok(OperationOutput::ProviderAccount(AccountResult::SignedOut { revoked }))
                        if signing_out || inspecting =>
                    {
                        d.change_editor(|e| {
                            e.clear_identity();
                            if signing_out && !revoked {
                                e.login.error = Some("siwc.remoteUnconfirmed")
                            }
                        });
                    }
                    Err(OperationError::Provider(ProviderError::Authentication)) => {
                        d.editor(|e| e.login.error = Some("siwc.errors.reauthorization_required"))
                    }
                    Err(error) => {
                        d.editor(|e| e.login.error = Some(crate::feedback::message(error)))
                    }
                    _ => d.editor(|e| e.login.error = Some("siwc.failed")),
                }
            },
        );
    }
    fn disconnect_account(&mut self, id: ChannelId) {
        let Some(editor) = self.settings.services.draft.as_ref() else {
            return;
        };
        if editor.grant.is_none() {
            self.account(ProviderCommand::SignOut(id));
            return;
        }
        // Disconnecting an unpublished grant must not sign out a previous saved account.
        let saved = editor.base.channels.iter().any(|c| {
            c.id == id
                && matches!(&c.target,ChannelTarget::Cloud(profile) if profile.service.is_oauth())
        });
        self.discard_login();
        self.change_editor(Editor::clear_identity);
        if saved {
            self.account(ProviderCommand::Account(id))
        }
    }
    pub(super) fn account_fields(&self, u: &Ui, e: &Editor, c: &CloudChannel) -> Vec<Control> {
        let id = e.channel.id;
        let mut items = vec![u.heading("siwc.account"), u.hint("siwc.description")];
        if e.login.request.is_some() {
            items.push(u.label("siwc.states.authorizing"));
            items.push(u.button("siwc.cancel", Button::Secondary, Self::cancel_login));
            return items;
        }
        if let Some(email) = &e.login.email {
            items.push(u.text(email, 14., Weight::Medium, u.p.ink));
            if e.models.is_empty() {
                items.push(u.hint("siwc.noModels"))
            }
            let staged = e.grant.is_some();
            if staged {
                items.push(u.hint("siwc.saveToRefresh"))
            }
            items.push(u.row(vec![
                u.button("siwc.refreshModels", Button::Secondary, move |d| {
                    if !staged {d.account(ProviderCommand::Account(id))}
                }).active_if(!staged && !e.pending_save),
                u.button("siwc.disconnect", Button::Destructive, move |d| {
                    d.disconnect_account(id)
                }).active_if(!e.pending_save),
            ]));
        } else {
            items.push(u.label("siwc.states.signed_out"));
        }
        if let Some(key) = e.login.error {
            items.push(u.passive(u.t(key), Kind::Tag(Tone::Danger)))
        }
        let key = if c.credential.is_some() {
            "siwc.reauthorize"
        } else {
            "siwc.addAccount"
        };
        items.push(
            u.button(key, Button::Primary, move |d| {
                d.account(ProviderCommand::BeginSignIn(id))
            })
            .active_if(!e.pending_save),
        );
        items
    }
}
