use super::*;

pub(super) struct Preview {
    pub(super) id: ListingId,
    request: u64,
    prompt: Option<String>,
    failed: bool,
}

impl Desktop {
    pub(super) fn market_detail(&mut self, id: ListingId) {
        let request = self.new_id();
        self.market.preview = Some(Preview {
            id: id.clone(),
            request,
            prompt: None,
            failed: false,
        });
        self.dialog_with_cancel(
            "marketplace.title",
            |d, u| vec![d.preview_panel(u)],
            |d| d.market.preview = None,
        );
        self.present_as(if self.env.width < 970. {
            DialogStyle::Pane
        } else {
            DialogStyle::Preview {
                width: 780.,
                max_height: 720.,
            }
        });
        self.start_tracked(
            Command::Marketplace(MarketplaceCommand::Detail(id.clone())),
            move |d| {
                if let Some(selected) = &mut d.market.preview
                    && selected.request == request
                {
                    selected.failed = true
                }
            },
            |_, _| {},
            move |d, _, result| {
                let Some(selected) = &mut d.market.preview else {
                    return;
                };
                if selected.request != request {
                    return;
                }
                match result {
                    Ok(OperationOutput::ListingDetail { listing, prompt }) if listing.id == id => {
                        // The public detail response has no viewer-specific likes or installation status.
                        if let Some(row) = d.market.listings.iter_mut().find(|v| v.id == id) {
                            row.name = listing.name;
                            row.metadata = listing.metadata;
                            row.version = listing.version;
                        }
                        selected.prompt = Some(prompt);
                    }
                    other => {
                        selected.failed = true;
                        if let Err(error) = other {
                            d.operation_error(error)
                        }
                    }
                }
            },
        )
    }
    fn preview_panel(&self, u: &Ui) -> Control {
        let Some(view) = &self.market.preview else {
            return u.loading();
        };
        let Some(listing) = self.market.listings.iter().find(|v| v.id == view.id) else {
            return u.loading();
        };
        let owner = self.market.tab == 3;
        let title = u
            .col(vec![
                self.author_line(u, listing, true),
                u.text(&listing.name, 20., Weight::Bold, u.p.ink).lines(1),
            ])
            .gap(4.);
        let back = u
            .tap(
                "close-preview",
                u.t("modal.back"),
                icon_kind("chevLeft", false, false),
                Self::cancel_dialog,
            )
            .height(32.);
        let actions = self.listing_actions(u, listing, owner);
        let header = if u.env.width < 970. {
            u.col(vec![u.row(vec![back, title.grow()]), actions])
        } else {
            u.row(vec![back, title.grow(), actions]).gap(10.)
        };
        let mut body = vec![];
        if !listing.metadata.summary.is_empty() {
            body.extend([
                u.text(
                    &listing.metadata.summary,
                    13.,
                    Weight::Regular,
                    u.p.secondary,
                ),
                u.divider(),
            ])
        }
        if let Some(prompt) = &view.prompt {
            body.push(u.document(prompt).line(22.5))
        } else if view.failed {
            let id = view.id.clone();
            body.push(
                u.button("emptyStates.tryAgain", Button::Secondary, move |d| {
                    d.market_detail(id.clone())
                }),
            )
        } else {
            body.extend((0..10).map(|_| u.loading()))
        }
        u.col(vec![
            header,
            u.col(body).gap(16.).scroll(("market-detail", &view.id.0)),
        ])
        .gap(16.)
        .pad(20., 20.)
        .style(|l| {
            if u.env.platform == crate::Platform::MacOS && u.env.width < 970. {
                l.padding[0] = 38.
            }
        })
        .grow()
    }
    pub(super) fn listing_card(&self, u: &Ui, item: &MarketplaceListing, width: f32) -> Control {
        let mine = self.market.tab == 3;
        let mut name = vec![
            u.text(&item.name, 16., Weight::Semibold, u.p.ink)
                .grow()
                .lines(1),
        ];
        if let Some(review) = &item.review
            && mine
        {
            let (key, tone) = match review {
                ListingReview::Approved => ("desktop.reviewApproved", Tone::Success),
                ListingReview::Rejected => ("desktop.reviewRejected", Tone::Danger),
                ListingReview::Pending => ("desktop.reviewPending", Tone::Warning),
            };
            name.push(u.passive(u.t(key), Kind::Tag(tone)));
        }
        if item.installed && !mine {
            name.push(
                u.text(u.t("desktop.installedBadge"), 12., Weight::Medium, u.p.blue)
                    .pad(3., 7.)
                    .round(8.)
                    .fill(u.p.subtle),
            )
        }
        let title = u.row(name).gap(6.);
        let desc = if item.metadata.summary.is_empty() {
            u.t("marketplace.noDescription")
        } else {
            item.metadata.summary.clone()
        };
        let summary = u
            .text(desc, 13., Weight::Regular, u.p.text)
            .line(20.)
            .lines(3)
            .height(60.);
        let id = item.id.clone();
        let info = u
            .tap(
                ("listing", &item.id.0),
                &item.name,
                Kind::ActionGroup(
                    Axis::Column,
                    vec![title, self.author_line(u, item, false), summary],
                ),
                move |d| d.market_detail(id.clone()),
            )
            .gap(8.)
            .grow();
        let count = item
            .download_count
            .map_or_else(String::new, |v| format!("↓ {v}"));
        let footer = u
            .row(vec![
                u.number(count, 12., Weight::Regular, u.p.muted).grow(),
                self.listing_actions(u, item, mine),
            ])
            .gap(6.);
        u.card(vec![info, footer])
            .size(width, 204.)
            .gap(8.)
            .style(|l| l.hover = Some(u.p.surface))
    }
}
