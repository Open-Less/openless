//! Pending authorizations and server tests are scoped to the open setup flow.
use super::*;

#[derive(Default)]
pub(super) struct Connection {
    changing: bool,
    custom: bool,
    endpoint: String,
    username: String,
    secret: String,
    ticket: Option<WebDavTestId>,
    scopes: Scopes,
    pending: Option<u64>,
    login: Option<SyncAuthorization>,
    reconnect: bool,
    poll_at: Option<MonotonicTick>,
}
impl Connection {
    pub(super) fn open(&self) -> bool {
        self.changing
            || self.custom
            || self.ticket.is_some()
            || self.login.is_some()
            || self.pending.is_some()
    }
}
impl Desktop {
    pub(super) fn end_sync_connection(&mut self) {
        let c = std::mem::take(&mut self.settings.cloud.connection);
        if let Some(id) = c.ticket {
            self.command(Command::Sync(SyncCommand::DiscardWebDav(id)))
        }
        if let Some(auth) = c.login {
            self.command(Command::Sync(SyncCommand::SignIn(SyncSignIn::Cancel(
                auth.flow,
            ))))
        }
    }
    pub(super) fn change_sync_method(&mut self) {
        self.end_sync_connection();
        self.settings.cloud.clear_inputs();
        self.settings.cloud.connection.changing = true;
    }
    fn open_webdav(&mut self) {
        self.settings.cloud.problem = None;
        let c = &mut self.settings.cloud.connection;
        c.custom = true;
        if let Some(endpoint) = self
            .settings
            .cloud
            .reconnect
            .as_ref()
            .and_then(|p| p.webdav())
        {
            c.endpoint = endpoint.to_owned();
        }
        c.scopes = [Scope::Core].into();
        self.dialog_with_cancel(
            "vaultSync.custom",
            |d, u| d.webdav_fields(u),
            Self::back_to_methods,
        );
        self.present_as(DialogStyle::Form { width: 570. });
    }
    fn webdav_fields(&self, u: &Ui) -> Vec<Control> {
        let c = &self.settings.cloud.connection;
        vec![
            u.hint("vaultSync.customHint"),
            u.field("vaultSync.url", &c.endpoint, |d, v| {
                let c = &mut d.settings.cloud.connection;
                c.secret.clear();
                c.endpoint = v
            })
            .active_if(self.settings.cloud.reconnect.is_none()),
            u.field("vaultSync.username", &c.username, |d, v| {
                let c = &mut d.settings.cloud.connection;
                c.secret.clear();
                c.username = v
            }),
            u.editor(
                "dav-password",
                "vaultSync.password",
                &c.secret,
                Field::Secret,
                |d, v| d.settings.cloud.connection.secret = v,
            ),
            u.footer(vec![
                u.button("vaultSync.back", Button::Secondary, Desktop::cancel_dialog),
                u.button("vaultSync.test", Button::Primary, Self::test_webdav)
                    .active_if(!c.endpoint.is_empty()),
            ]),
        ]
    }
    fn back_to_methods(&mut self) {
        let changing = self.settings.cloud.connection.changing;
        self.end_sync_connection();
        self.settings.cloud.problem = None;
        self.settings.cloud.connection.changing = changing;
        self.return_to_sync();
    }
    fn test_webdav(&mut self) {
        let c = &mut self.settings.cloud.connection;
        let command = SyncCommand::TestWebDav {
            endpoint: c.endpoint.clone(),
            username: (!c.username.is_empty()).then(|| c.username.clone()),
            secret: protected(std::mem::take(&mut c.secret)),
        };
        self.return_to_sync();
        self.connect_action(command);
    }
    fn commit_webdav(&mut self) {
        let c = &mut self.settings.cloud.connection;
        if let Some(test) = c.ticket.take() {
            let scopes = c.scopes.clone();
            self.connect_action(SyncCommand::ConnectWebDav { test, scopes })
        }
    }
    pub(super) fn official_sync(&mut self, reconnect: bool) {
        let c = &mut self.settings.cloud;
        c.connection.reconnect = reconnect;
        if !reconnect
            && c.details
                .as_ref()
                .is_some_and(|s| s.account.is_some() && !s.login_required)
        {
            self.propose_official();
        } else {
            self.connect_action(SyncCommand::SignIn(SyncSignIn::Begin));
        }
    }
    fn propose_official(&mut self) {
        self.connect_action(SyncCommand::Configure {
            destination: DestinationInput::Official,
            scopes: [Scope::Core].into(),
        })
    }
    pub(crate) fn poll_sync_login(&mut self) {
        let c = &mut self.settings.cloud.connection;
        if let Some(auth) = c.login.as_ref()
            && c.poll_at.is_some_and(|at| at <= self.env.uptime)
        {
            c.poll_at = None;
            let flow = auth.flow;
            self.connect_action(SyncCommand::SignIn(SyncSignIn::Poll(flow)));
        }
    }
    fn poll_sync_after(&mut self, delay: Duration) {
        self.settings.cloud.connection.poll_at = Some(MonotonicTick(
            self.env.uptime.0.saturating_add(delay.as_nanos() as u64),
        ));
    }
    fn connect_action(&mut self, command: SyncCommand) {
        let request = self.new_id();
        self.settings.cloud.connection.pending = Some(request);
        self.settings.cloud.problem = None;
        self.start_tracked(
            Command::Sync(command),
            move |d| {
                if d.settings.cloud.connection.pending == Some(request) {
                    d.back_to_methods()
                }
            },
            |_, _| {},
            move |d, _, result| {
                if d.settings.cloud.connection.pending != Some(request) || !d.sync_visible() {
                    match result {
                        Ok(OperationOutput::WebDavTested(id)) => {
                            d.command(Command::Sync(SyncCommand::DiscardWebDav(id)))
                        }
                        Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Verification(auth))) => d
                            .command(Command::Sync(SyncCommand::SignIn(SyncSignIn::Cancel(
                                auth.flow,
                            )))),
                        _ => {}
                    }
                    return;
                }
                d.settings.cloud.connection.pending = None;
                match result {
                    Ok(OperationOutput::WebDavTested(ticket)) => {
                        d.settings.cloud.connection.ticket = Some(ticket)
                    }
                    Ok(OperationOutput::SyncSignIn(status)) => d.sync_login_result(status),
                    Ok(OperationOutput::Completed) => {
                        d.end_sync_connection();
                        d.read_sync()
                    }
                    Err(error) => {
                        if d.settings.cloud.connection.login.is_some()
                            || d.settings.cloud.connection.custom
                        {
                            d.end_sync_connection()
                        }
                        d.sync_problem(error);
                    }
                    _ => d.sync_problem(OperationError::Sync(SyncError::InvalidData)),
                }
            },
        )
    }
    fn sync_login_result(&mut self, status: SyncSignInStatus) {
        use SyncSignInStatus::*;
        match status {
            Verification(auth) => {
                self.poll_sync_after(auth.poll_after);
                self.settings.cloud.connection.login = Some(auth);
            }
            Pending { poll_after } => self.poll_sync_after(poll_after),
            Authorized(account) => {
                let c = &mut self.settings.cloud;
                c.connection.login = None;
                if let Some(details) = &mut c.details {
                    details.account = Some(account)
                }
                if c.connection.reconnect {
                    self.end_sync_connection();
                    self.read_sync()
                } else {
                    self.propose_official()
                }
            }
            _ => {
                self.settings.cloud.connection.login = None;
                self.end_sync_connection();
                self.read_sync();
                self.settings.cloud.problem = match status {
                    Denied => Some("marketplace.oauth.denied"),
                    Expired => Some("desktop.oauthExpired"),
                    _ => None,
                };
            }
        }
    }
    pub(super) fn setup_sync(&self, u: &Ui) -> Control {
        let c = &self.settings.cloud.connection;
        let busy = c.pending.is_some();
        let mut rows = vec![
            step(u, 1, "vaultSync.chooseMethod"),
            u.label(if self.settings.cloud.reconnect.is_some() {
                "vaultSync.reconnect"
            } else {
                "vaultSync.intro"
            }),
        ];
        if let Some(auth) = &c.login {
            let (instructions, open) = u.verification_code(
                ("sync", auth.flow.0),
                &auth.verification_uri,
                &auth.user_code,
                auth.expires_at,
                u.p.secondary,
            );
            rows.extend(instructions);
            rows.push(
                u.row(vec![
                    open,
                    u.button(
                        "common.cancel",
                        Button::Secondary,
                        Self::end_sync_connection,
                    ),
                ])
                .wrap(),
            );
        } else if c.ticket.is_some() {
            rows.extend([
                u.text(u.t("vaultSync.passed"), 13., Weight::Regular, u.p.green),
                u.document(&c.endpoint),
                u.heading("vaultSync.scopes"),
                u.label("vaultSync.core"),
            ]);
            for scope in [Scope::History, Scope::Credentials] {
                rows.push(
                    u.toggle(name(scope), c.scopes.contains(&scope), move |d, on| {
                        let scopes = &mut d.settings.cloud.connection.scopes;
                        if on {
                            scopes.insert(scope);
                        } else {
                            scopes.remove(&scope);
                        }
                    }),
                )
            }
            rows.extend([
                u.hint("vaultSync.scopeHint"),
                u.row(vec![
                    u.button("vaultSync.connect", Button::Primary, Self::commit_webdav),
                    u.button("vaultSync.back", Button::Secondary, Self::back_to_methods),
                ])
                .wrap(),
            ]);
        } else if c.custom {
            rows.push(u.row(vec![u.button(
                "vaultSync.back",
                Button::Secondary,
                Self::back_to_methods,
            )]));
        } else if let Some(pending) = &self.settings.cloud.reconnect {
            let account = self
                .settings
                .cloud
                .details
                .as_ref()
                .and_then(|d| d.account.as_ref());
            let button = if pending.webdav().is_some() {
                u.button(
                    "vaultSync.customServer",
                    Button::Secondary,
                    Self::open_webdav,
                )
            } else if pending.matches_account(account) || account.is_none() {
                u.button("vaultSync.official", Button::Primary, |d| {
                    d.official_sync(false)
                })
            } else {
                rows.push(u.hint("vaultSync.changed"));
                u.button("vaultSync.signIn", Button::Primary, |d| {
                    d.official_sync(true)
                })
            };
            rows.push(
                u.row(vec![
                    button.active_if(!busy),
                    u.button("common.cancel", Button::Secondary, Self::cancel_recovery),
                ])
                .wrap(),
            );
        } else {
            rows.extend([
                u.row(vec![
                    u.button("vaultSync.official", Button::Primary, |d| {
                        d.official_sync(false)
                    })
                    .height(36.)
                    .active_if(!busy),
                ]),
                u.row(vec![
                    u.button(
                        "vaultSync.customServer",
                        Button::Secondary,
                        Self::open_webdav,
                    )
                    .active_if(!busy),
                ]),
            ]);
            if c.changing {
                rows.push(u.row(vec![u.button(
                    "vaultSync.back",
                    Button::Secondary,
                    Self::end_sync_connection,
                )]))
            } else if busy {
                rows.push(u.button("common.cancel", Button::Ghost, Self::end_sync_connection))
            }
        }
        if busy {
            rows.push(u.hint("vaultSync.busy"))
        }
        u.card(rows).gap(12.)
    }
    pub(super) fn review_sync(&self, u: &Ui, proposal: &DisclosureProposal) -> Control {
        let mut review = vec![step(u, 2, "vaultSync.title")];
        match &proposal.config.destination {
            Destination::Official => review.push(u.label("vaultSync.official")),
            Destination::WebDav { endpoint, .. } => {
                review.extend([u.label("vaultSync.custom"), u.document(endpoint)])
            }
        }
        review.push(u.heading("vaultSync.scopes"));
        for &scope in &proposal.config.scopes {
            review.push(u.label(name(scope)))
        }
        let revision = proposal.revision;
        let allowed = self.settings.cloud.reconnect.as_ref().is_none_or(|p| {
            p.matches(
                &proposal.config,
                self.settings
                    .cloud
                    .details
                    .as_ref()
                    .and_then(|d| d.account.as_ref()),
            )
        });
        if !allowed {
            review.push(u.hint("vaultSync.changed"))
        }
        review.extend([
            u.label("vaultSync.disclosure"),
            u.text(
                u.count("vaultSync.disclosureVersion", proposal.disclosure.0),
                12.,
                Weight::Regular,
                u.p.muted,
            ),
            u.row(vec![
                u.button("vaultSync.accept", Button::Primary, move |d| {
                    if let Some(p) = &mut d.settings.cloud.reconnect {
                        p.acknowledged = Some(revision)
                    }
                    d.submit(
                        Command::Sync(SyncCommand::AcceptDisclosure { proposal: revision }),
                        |d, _, _| d.read_sync(),
                    )
                })
                .active_if(allowed),
                u.button(
                    "vaultSync.changeMethod",
                    Button::Ghost,
                    Self::change_sync_method,
                ),
            ])
            .wrap(),
        ]);
        u.card(review)
    }
}
