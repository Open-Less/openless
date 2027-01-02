use crate::{Desktop, Effect, runtime::page, shell::Page as Route, ui::*};
use openless_facade::{marketplace::*, *};
use std::time::Duration;

mod actions;
mod avatar;
mod preview;

#[derive(Default)]
pub(super) struct Market {
    owner: u64,
    working: std::collections::HashSet<(String, actions::Action)>,
    avatars: avatar::Portraits,
    preview: Option<preview::Preview>,
    account: Option<MarketplaceAccount>,
    search: String,
    tab: usize,
    listings: Vec<MarketplaceListing>,
    next: Option<PageCursor>,
    query: u64,
    busy: bool,
    auth: Option<DeviceAuthorization>,
    authorization_request: Option<u64>,
    poll_at: Option<MonotonicTick>,
    cancel_prompt: bool,
    style: Option<StyleId>,
    publish_after_login: Option<StyleId>,
    summary: String,
    tags: String,
}
impl Desktop {
    pub(super) fn read_market(&mut self) {
        self.query(
            || SnapshotRequest::Marketplace,
            |d, p| {
                if let Projection::Marketplace(state) = p
                    && d.market.account != state.account
                {
                    d.market.account = state.account.clone();
                    d.market.owner = d.new_id();
                    d.market.working.clear();
                    d.market.preview = None;
                    d.market.avatars = Default::default();
                    d.market.query = d.new_id();
                    d.market.listings.clear();
                    d.market.next = None;
                    d.market.busy = false;
                    d.market.style = None;
                    d.market.summary.clear();
                    d.market.tags.clear();
                    if d.modal.as_ref().is_some_and(|m| {
                        matches!(
                            m.title,
                            "marketplace.title"
                                | "marketplace.uploadTitle"
                                | "marketplace.detail.withdrawBtn"
                        )
                    }) {
                        d.modal = None
                    }
                    if d.nav.page == Route::Marketplace {
                        d.browse(None)
                    }
                    if d.market.account.is_some()
                        && let Some(style) = d.market.publish_after_login.take()
                    {
                        d.publish_dialog(Some(style), None)
                    }
                }
            },
        );
    }
    pub(super) fn browse(&mut self, after: Option<PageCursor>) {
        let request = self.new_id();
        let m = &mut self.market;
        let append = after.is_some();
        m.busy = false;
        let scope = match m.tab {
            2 => ListingScope::Liked,
            3 => ListingScope::PublishedByAccount,
            _ => ListingScope::All,
        };
        if !append {
            m.avatars.clear_visible();
            m.listings.clear();
            m.next = None
        }
        m.query = request;
        if scope != ListingScope::All && m.account.is_none() {
            return;
        }
        m.busy = true;
        let query = MarketplaceQuery {
            search: (!m.search.is_empty()).then(|| m.search.clone()),
            scope,
            sort: if m.tab == 1 {
                ListingSort::Recent
            } else {
                ListingSort::Popular
            },
            page: page(after),
        };
        self.start_tracked(
            Command::Marketplace(MarketplaceCommand::Browse(query)),
            move |d| {
                if d.market.query == request {
                    d.market.busy = false
                }
            },
            |_, _| {},
            move |d, _, output| {
                if d.market.query != request {
                    return;
                }
                d.market.busy = false;
                match output {
                    Ok(OperationOutput::Listings(page)) => {
                        d.market.listings.extend(page.items);
                        d.market.next = page.next;
                    }
                    Err(error) => d.operation_error(error),
                    _ => {}
                }
            },
        );
    }
    fn schedule_poll(&mut self, after: Duration) {
        self.market.poll_at = Some(MonotonicTick(
            self.env.uptime.0.saturating_add(after.as_nanos() as u64),
        ));
    }
    pub(super) fn poll_sign_in(&mut self) {
        if !self.market.poll_at.is_some_and(|at| self.env.uptime >= at) {
            return;
        }
        self.market.poll_at = None;
        let Some(flow) = self.market.auth.as_ref().map(|v| v.flow) else {
            return;
        };
        self.start_tracked(
            Command::Marketplace(MarketplaceCommand::PollSignIn(flow)),
            move |d| {
                if d.market.auth.as_ref().is_some_and(|a| a.flow == flow) {
                    d.market.auth = None;
                    d.modal = None;
                }
            },
            |_, _| {},
            move |d, _, output| {
                if !d.market.auth.as_ref().is_some_and(|v| v.flow == flow) {
                    return;
                }
                match output {
                    Ok(OperationOutput::SignInStatus(SignInStatus::Pending { poll_after })) => {
                        d.schedule_poll(poll_after)
                    }
                    Ok(OperationOutput::SignInStatus(SignInStatus::Authorized)) => {
                        d.modal = None;
                        d.market.auth = None;
                        d.read_market();
                        d.notice("common.saved");
                    }
                    Ok(OperationOutput::SignInStatus(status)) => {
                        d.market.auth = None;
                        d.modal = None;
                        d.error(if status == SignInStatus::Denied {
                            "marketplace.oauth.denied"
                        } else {
                            "desktop.oauthExpired"
                        });
                    }
                    Err(error) => {
                        d.market.auth = None;
                        d.modal = None;
                        d.operation_error(error)
                    }
                    _ => {}
                }
            },
        );
    }
    pub(super) fn end_market_sign_in(&mut self) {
        self.market.avatars.clear_visible();
        self.market.preview = None;
        self.market.authorization_request = None;
        self.market.publish_after_login = None;
        if let Some(auth) = self.market.auth.take() {
            self.market.poll_at = None;
            self.modal = None;
            self.command(Command::Marketplace(MarketplaceCommand::CancelSignIn(
                auth.flow,
            )))
        }
    }
    fn login(&mut self) {
        let request = self.new_id();
        self.market.authorization_request = Some(request);
        self.submit(
            Command::Marketplace(MarketplaceCommand::BeginSignIn),
            move |d, _, output| {
                if let OperationOutput::SignIn(auth) = output {
                    if d.market.authorization_request != Some(request) {
                        d.command(Command::Marketplace(MarketplaceCommand::CancelSignIn(
                            auth.flow,
                        )));
                        return;
                    }
                    d.market.authorization_request = None;
                    d.schedule_poll(auth.poll_after);
                    d.market.auth = Some(auth);
                    d.market.cancel_prompt = false;
                    d.sign_in_dialog();
                }
            },
        );
    }
    fn sign_in_dialog(&mut self) {
        self.dialog_with_cancel(
            "marketplace.oauth.title",
            |d, u| {
                let Some(auth) = &d.market.auth else {
                    return vec![];
                };
                let flow = auth.flow;
                if d.market.cancel_prompt {
                    return vec![
                        u.heading("marketplace.oauth.cancelConfirmTitle"),
                        u.label("marketplace.oauth.cancelConfirmBody"),
                        u.footer(vec![
                            u.button(
                                "marketplace.oauth.cancelConfirmKeep",
                                Button::Secondary,
                                |d| d.market.cancel_prompt = false,
                            ),
                            u.button(
                                "marketplace.oauth.cancelConfirmStop",
                                Button::Destructive,
                                move |d| {
                                    d.market.auth = None;
                                    d.market.poll_at = None;
                                    d.modal = None;
                                    d.command(Command::Marketplace(
                                        MarketplaceCommand::CancelSignIn(flow),
                                    ));
                                },
                            ),
                        ]),
                    ];
                }
                let (mut controls, open) = u.verification_code(
                    ("market", auth.flow.0),
                    &auth.verification_uri,
                    &auth.user_code,
                    auth.expires_at,
                    u.p.muted,
                );
                controls.push(u.footer(vec![
                    u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                    open,
                ]));
                controls
            },
            |d| {
                d.market.cancel_prompt = !d.market.cancel_prompt;
                d.sign_in_dialog()
            },
        )
    }
    pub(super) fn account_control(&self, u: &Ui) -> Control {
        if let Some(account) = &self.market.account {
            u.row(vec![
                u.text(&account.username, 14., Weight::Medium, u.p.ink),
                u.button(
                    "settings.marketplace.github.signOut",
                    Button::Secondary,
                    |d| d.command(Command::Marketplace(MarketplaceCommand::SignOut)),
                ),
            ])
        } else {
            u.button("marketplace.oauth.loginBtn", Button::Secondary, Self::login)
        }
    }
    pub(super) fn publish_dialog(
        &mut self,
        style: Option<StyleId>,
        listing: Option<MarketplaceListing>,
    ) {
        if self.market.account.is_none() {
            self.market.publish_after_login = style;
            self.login();
            return;
        }
        self.market.style = style;
        self.market.summary = listing
            .as_ref()
            .map(|l| l.metadata.summary.clone())
            .unwrap_or_default();
        self.market.tags = listing
            .as_ref()
            .map(|l| l.metadata.tags.join(", "))
            .unwrap_or_default();
        let listing = listing.map(|l| l.id);
        self.dialog("marketplace.uploadTitle", move |d, u| {
            let id = listing.clone();
            let options = d.style_choices();
            if options.is_empty() {
                return vec![
                    u.hint("marketplace.uploadNoLocal"),
                    u.button("desktop.newPackAction", Button::Primary, |d| {
                        d.go(Route::Styles);
                        d.edit_style(None)
                    }),
                ];
            }
            vec![
                u.text(
                    u.fmt(
                        "marketplace.uploadHint",
                        &[(
                            "login",
                            d.market
                                .account
                                .as_ref()
                                .map(|a| a.username.clone())
                                .unwrap_or_default(),
                        )],
                    ),
                    13.,
                    Weight::Regular,
                    u.p.muted,
                ),
                u.picker("style.pack.listTitle", options, &d.market.style, |d, v| {
                    d.market.style = v
                }),
                u.editor(
                    "summary",
                    "marketplace.summary",
                    &d.market.summary,
                    Field::Multi(4),
                    |d, v| d.market.summary = v,
                ),
                u.field("marketplace.tags", &d.market.tags, |d, v| d.market.tags = v),
                u.footer(vec![
                    u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                    u.button("marketplace.upload.confirmBtn", Button::Primary, move |d| {
                        let Some(style) = d.market.style else { return };
                        let metadata = ListingMetadata {
                            summary: d.market.summary.clone(),
                            tags: d
                                .market
                                .tags
                                .split(',')
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect(),
                        };
                        d.submit(
                            Command::Marketplace(MarketplaceCommand::Publish {
                                listing: id.clone(),
                                style,
                                metadata,
                            }),
                            |d, _, _| {
                                d.modal = None;
                                d.notice("marketplace.uploaded");
                                if d.nav.page == Route::Marketplace {
                                    d.browse(None)
                                }
                            },
                        );
                    })
                    .active_if(d.market.style.is_some()),
                ]),
            ]
        })
    }
    fn browse_popular(&mut self) {
        self.market.tab = 0;
        self.browse(None)
    }
    pub(super) fn marketplace(&self, u: &Ui) -> Control {
        let m = &self.market;
        let header = u.header(
            "marketplace.title",
            "marketplace.desc",
            vec![
                self.account_control(u),
                u.button("marketplace.uploadBtn", Button::Primary, |d| {
                    d.publish_dialog(None, None)
                }),
            ],
        );
        let search = u.field("marketplace.searchPlaceholder", &m.search, |d, v| {
            d.market.search = v;
            d.browse(None)
        });
        let mut tabs = vec![];
        for (i, key) in [
            "marketplace.sortPopular",
            "marketplace.sortNew",
            "marketplace.sortLiked",
            "marketplace.myPacks.buttonLabel",
        ]
        .into_iter()
        .enumerate()
        {
            tabs.push(u.segment(key, m.tab == i, move |d| {
                d.market.tab = i;
                d.browse(None)
            }));
        }
        let mut content = vec![];
        if m.account.is_none() && m.tab >= 2 {
            content.push(u.empty(
                if m.tab == 2 {
                    "emptyStates.noAccess.marketplaceLikedSignInTitle"
                } else {
                    "emptyStates.noAccess.myPacksTitle"
                },
                if m.tab == 2 {
                    "emptyStates.noAccess.marketplaceLikedSignInDesc"
                } else {
                    "emptyStates.noAccess.myPacksDesc"
                },
            ));
            content.push(
                u.row(vec![
                    u.button(
                        "emptyStates.noAccess.signInGithub",
                        Button::Primary,
                        Self::login,
                    ),
                    u.button(
                        "emptyStates.noAccess.backToMarketplace",
                        Button::Secondary,
                        Self::browse_popular,
                    ),
                ])
                .justify(Justify::Center)
                .wrap(),
            );
        } else if m.busy && m.listings.is_empty() {
            content.push(u.loading())
        } else if m.listings.is_empty() {
            if !m.search.is_empty() {
                content.push(u.no_results(
                    "emptyStates.noResults.marketplaceTitle",
                    "emptyStates.noResults.marketplaceDesc",
                    &m.search,
                ));
                content.push(u.empty_action(u.button(
                    "emptyStates.clearSearch",
                    Button::Ghost,
                    |d| {
                        d.market.search.clear();
                        d.browse(None)
                    },
                )));
            } else if m.tab == 2 {
                content.push(u.empty(
                    "emptyStates.firstUse.marketplaceLikedTitle",
                    "emptyStates.firstUse.marketplaceLikedDesc",
                ));
                content.push(u.empty_action(u.button(
                    "emptyStates.firstUse.marketplaceBrowsePopular",
                    Button::Primary,
                    Self::browse_popular,
                )));
            } else if m.tab == 3 {
                content.push(u.empty(
                    "emptyStates.firstUse.myPacksTitle",
                    "emptyStates.firstUse.myPacksDesc",
                ));
                content.push(u.empty_action(u.button(
                    "emptyStates.firstUse.myPacksUpload",
                    Button::Primary,
                    |d| d.publish_dialog(None, None),
                )));
            } else {
                content.push(u.empty(
                    "emptyStates.firstUse.marketplaceCatalogTitle",
                    "emptyStates.firstUse.marketplaceCatalogDesc",
                ))
            }
        } else {
            let width = (u.env.width - 274.).max(200.);
            let card_width = (width + 16.) / ((width + 16.) / 316.).floor().clamp(1., 3.) - 16.;
            let cards = m
                .listings
                .iter()
                .map(|item| self.listing_card(u, item, card_width))
                .collect();
            content.push(u.row(cards).gap(16.).wrap());
            if let Some(next) = m.next.clone() {
                content.push(
                    u.button("nav.more", Button::Ghost, move |d| {
                        d.browse(Some(next.clone()))
                    })
                    .active_if(!m.busy),
                )
            }
        }
        let mut page = vec![header];
        let tabs = u.segments(tabs);
        if u.env.width < 1010. {
            page.extend([search, tabs]);
        } else {
            page.push(u.row(vec![search.grow(), tabs]));
        }
        page.push(u.col(content).scroll("market"));
        u.col(page).gap(16.)
    }
}
