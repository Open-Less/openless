use crate::{Core, Job, Outcome, facade::*, knowledge::error};
use OperationError::{Marketplace as Market, SignIn};
use OperationOutput::{Completed, Listing};
use openless_marketplace_contract::*;

impl Core {
    pub async fn marketplace(&self, job: &Job, command: MarketplaceCommand) -> Outcome {
        use MarketplaceCommand::*;
        let login = &self.ports.exchange.login;
        let api = &self.ports.exchange.marketplace;
        let owner =
            |viewer: Option<_>| viewer.ok_or(Market(MarketplaceError::AuthenticationRequired));
        let status = match command {
            BeginSignIn | PollSignIn(_) | CancelSignIn(_) | SignOut => {
                let _guard = job.wait(self.exchange.login.lock()).await?;
                match command {
                    BeginSignIn => {
                        return job
                            .wait(login.begin_sign_in())
                            .await?
                            .map(OperationOutput::SignIn)
                            .map_err(SignIn);
                    }
                    PollSignIn(flow) => {
                        let outcome = job.wait(login.poll_sign_in(flow)).await?.map_err(SignIn)?;
                        OperationOutput::SignInStatus(match outcome {
                            DeviceAuthorizationStatus::Authorized(_) => SignInStatus::Authorized,
                            DeviceAuthorizationStatus::Pending { poll_after } => {
                                SignInStatus::Pending { poll_after }
                            }
                            DeviceAuthorizationStatus::Expired => SignInStatus::Expired,
                            DeviceAuthorizationStatus::Denied => SignInStatus::Denied,
                        })
                    }
                    CancelSignIn(flow) => {
                        job.commit()?;
                        login.cancel_sign_in(flow).await.map_err(SignIn)?;
                        Completed
                    }
                    SignOut => {
                        job.commit()?;
                        login.sign_out().await.map_err(SignIn)?;
                        Completed
                    }
                    _ => unreachable!(),
                }
            }
            Avatar(login) => {
                return job
                    .wait(api.avatar(login))
                    .await?
                    .map(OperationOutput::Avatar)
                    .map_err(Market);
            }
            DownloadZip(id) => {
                return job
                    .wait(api.download_zip(id))
                    .await?
                    .map(OperationOutput::ExportedStyle)
                    .map_err(Market);
            }
            Detail(id) => {
                let (mut listing, prompt) = job.wait(api.detail(id)).await?.map_err(Market)?;
                self.installed_listings(std::slice::from_mut(&mut listing))
                    .await?;
                return Ok(OperationOutput::ListingDetail { listing, prompt });
            }
            command => {
                let viewer = job
                    .wait(login.session())
                    .await?
                    .map_err(SignIn)?
                    .map(|s| s.credential);
                match command {
                    Browse(q) => {
                        let mut page = job.wait(api.browse(q, viewer)).await?.map_err(Market)?;
                        self.installed_listings(&mut page.items).await?;
                        return Ok(OperationOutput::Listings(page));
                    }
                    Download(id) => {
                        let mut bundle =
                            job.wait(api.download(id, viewer)).await?.map_err(Market)?;
                        let revision = self.library_state().await?.revision;
                        job.commit()?;
                        bundle.metadata.updated_at = Some(self.ports.lifecycle.clock.wall_time());
                        self.library()
                            .import_bundle(revision, bundle)
                            .await
                            .map_err(error)?;
                        self.changed(Feature::Knowledge);
                        Completed
                    }
                    SetLiked { listing, liked } => {
                        job.commit()?;
                        Listing(
                            api.set_liked(listing, liked, owner(viewer)?)
                                .await
                                .map_err(Market)?,
                        )
                    }
                    Publish {
                        listing,
                        style,
                        metadata,
                    } => {
                        let owner = owner(viewer)?;
                        let pack = self.pack(style).await?;
                        job.commit()?;
                        Listing(
                            api.publish(
                                PublishStyle {
                                    style_metadata: *pack.metadata,
                                    listing,
                                    metadata,
                                    document: pack.document,
                                },
                                owner,
                            )
                            .await
                            .map_err(Market)?,
                        )
                    }
                    DeleteListing(id) => {
                        job.commit()?;
                        api.delete(id, owner(viewer)?).await.map_err(Market)?;
                        Completed
                    }
                    _ => unreachable!(),
                }
            }
        };
        self.changed(Feature::Marketplace);
        if let Listing(mut listing) = status {
            self.installed_listings(std::slice::from_mut(&mut listing))
                .await?;
            return Ok(Listing(listing));
        }
        Ok(status)
    }
    async fn installed_listings(&self, items: &mut [MarketplaceListing]) -> crate::ResultOf {
        let library = self.library_state().await?;
        let ids = library
            .styles
            .iter()
            .filter_map(|s| s.metadata.origin_pack_id.as_deref())
            .collect::<std::collections::HashSet<_>>();
        for listing in items {
            listing.installed = ids.contains(listing.id.0.as_str());
        }
        Ok(())
    }
}
