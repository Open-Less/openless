use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Action {
    Like,
    Install,
    Download,
}
impl Desktop {
    fn request_listing_action(
        &mut self,
        id: ListingId,
        action: Action,
        command: MarketplaceCommand,
    ) {
        let owner = self.market.owner;
        let key = (id.0.clone(), action);
        if !self.market.working.insert(key.clone()) {
            return;
        }
        let reject = key.clone();
        self.start_tracked(
            Command::Marketplace(command),
            move |d| {
                if d.market.owner == owner {
                    d.market.working.remove(&reject);
                }
            },
            |_, _| {},
            move |d, _, result| {
                if d.market.owner != owner {
                    return;
                }
                d.market.working.remove(&key);
                match result {
                    Ok(OperationOutput::Listing(next))
                        if next.id == id && action == Action::Like =>
                    {
                        if let Some(item) = d.market.listings.iter_mut().find(|i| i.id == id) {
                            item.like_count = next.like_count;
                            item.liked_by_viewer = next.liked_by_viewer;
                        }
                    }
                    Ok(OperationOutput::ExportedStyle(bytes)) if action == Action::Download => {
                        d.effects.push(Effect::Save(crate::Export::Style, bytes))
                    }
                    Ok(OperationOutput::Completed) if action == Action::Install => {
                        if let Some(item) = d.market.listings.iter_mut().find(|i| i.id == id) {
                            item.installed = true;
                        }
                        d.notice("common.saved");
                    }
                    Err(e) => d.operation_error(e),
                    _ => d.browse(None),
                }
            },
        )
    }
    pub(super) fn listing_actions(&self, u: &Ui, item: &MarketplaceListing, mine: bool) -> Control {
        if mine {
            return self.publication_actions(u, item);
        }
        let key = &item.id.0;
        let busy = |action| self.market.working.contains(&(key.clone(), action));
        let liked = item.liked_by_viewer;
        let heart = u.text(
            if liked { "♥" } else { "♡" },
            15.,
            Weight::Medium,
            if liked { u.p.red } else { u.p.secondary },
        );
        let number = u.number(
            item.like_count.to_string(),
            12.,
            Weight::Medium,
            u.p.secondary,
        );
        let id = item.id.clone();
        let like = u
            .tap(
                ("like", key),
                u.count("marketplace.likes", item.like_count),
                Kind::ActionGroup(Axis::Row, vec![heart, number]),
                move |d| {
                    if d.market.account.is_none() {
                        d.login();
                        return;
                    }
                    d.request_listing_action(
                        id.clone(),
                        Action::Like,
                        MarketplaceCommand::SetLiked {
                            listing: id.clone(),
                            liked: !liked,
                        },
                    )
                },
            )
            .gap(4.)
            .pad(0., 10.)
            .height(33.)
            .align(Align::Center)
            .round(9.)
            .style(|l| l.hover = Some(u.p.hover))
            .active_if(!busy(Action::Like));
        let id = item.id.clone();
        let download = u
            .icon(
                ("download-zip", key),
                if busy(Action::Download) {
                    "marketplace.downloadingZipBtn"
                } else {
                    "marketplace.downloadZipBtn"
                },
                "download",
                move |d| {
                    d.request_listing_action(
                        id.clone(),
                        Action::Download,
                        MarketplaceCommand::DownloadZip(id.clone()),
                    )
                },
            )
            .active_if(!busy(Action::Download));
        let id = item.id.clone();
        let install = u
            .tap(
                ("install", key),
                u.t(if busy(Action::Install) {
                    "marketplace.installingBtn"
                } else {
                    "marketplace.installBtn"
                }),
                Kind::Button(Button::Primary),
                move |d| {
                    d.request_listing_action(
                        id.clone(),
                        Action::Install,
                        MarketplaceCommand::Download(id.clone()),
                    )
                },
            )
            .active_if(!busy(Action::Install));
        u.row(vec![like, download, install])
            .gap(6.)
            .justify(Justify::End)
    }
    fn publication_actions(&self, u: &Ui, item: &MarketplaceListing) -> Control {
        let update = item.clone();
        let replace = u.tap(
            ("replace", &item.id.0),
            u.t("marketplace.myPacks.actions.update"),
            Kind::Button(Button::Secondary),
            move |d| d.publish_dialog(None, Some(update.clone())),
        );
        let id = item.id.clone();
        let title = item.name.clone();
        let remove = u.icon(
            ("withdraw", &item.id.0),
            "marketplace.detail.withdrawBtn",
            "trash",
            move |d| {
                let id = id.clone();
                d.confirm_with(
                    "marketplace.detail.withdrawBtn",
                    "marketplace.detail.withdrawScope",
                    vec![("name", title.clone())],
                    move |d| {
                        d.submit(
                            Command::Marketplace(MarketplaceCommand::DeleteListing(id.clone())),
                            |d, _, _| {
                                d.browse(None);
                                d.notice("marketplace.detail.withdrawSuccess")
                            },
                        )
                    },
                )
            },
        );
        u.row(vec![replace, remove]).gap(6.).justify(Justify::End)
    }
}
