use openless_credentials_contract::CredentialRef;
use openless_knowledge_contract::StyleBundle;
use openless_values::{BoxFuture, Page};

use crate::model::*;

pub trait MarketplaceAuth: Send + Sync {
    /// Keeps provider-side device codes and tokens inside the authorization implementation.
    fn begin_sign_in(&self) -> BoxFuture<'_, Result<DeviceAuthorization, MarketplaceAuthError>>;

    fn poll_sign_in(
        &self,
        flow: DeviceFlowId,
    ) -> BoxFuture<'_, Result<DeviceAuthorizationStatus, MarketplaceAuthError>>;

    fn cancel_sign_in(&self, flow: DeviceFlowId)
    -> BoxFuture<'_, Result<(), MarketplaceAuthError>>;

    fn session(&self) -> BoxFuture<'_, Result<Option<MarketplaceSession>, MarketplaceAuthError>>;

    fn sign_out(&self) -> BoxFuture<'_, Result<(), MarketplaceAuthError>>;
}

pub trait Marketplace: Send + Sync {
    fn browse(
        &self,
        query: MarketplaceQuery,
        viewer: Option<CredentialRef>,
    ) -> BoxFuture<'_, Result<Page<MarketplaceListing>, MarketplaceError>>;

    fn detail(
        &self,
        _listing: ListingId,
    ) -> BoxFuture<'_, Result<(MarketplaceListing, String), MarketplaceError>> {
        Box::pin(async { Err(MarketplaceError::ServiceUnavailable) })
    }

    fn download_zip(
        &self,
        _listing: ListingId,
    ) -> BoxFuture<'_, Result<Vec<u8>, MarketplaceError>> {
        Box::pin(async { Err(MarketplaceError::ServiceUnavailable) })
    }

    fn avatar(&self, _login: String) -> BoxFuture<'_, Result<Vec<u8>, MarketplaceError>> {
        Box::pin(async { Err(MarketplaceError::ServiceUnavailable) })
    }

    fn download(
        &self,
        listing: ListingId,
        viewer: Option<CredentialRef>,
    ) -> BoxFuture<'_, Result<StyleBundle, MarketplaceError>>;

    fn set_liked(
        &self,
        listing: ListingId,
        liked: bool,
        viewer: CredentialRef,
    ) -> BoxFuture<'_, Result<MarketplaceListing, MarketplaceError>>;

    fn publish(
        &self,
        style: PublishStyle,
        owner: CredentialRef,
    ) -> BoxFuture<'_, Result<MarketplaceListing, MarketplaceError>>;

    fn delete(
        &self,
        listing: ListingId,
        owner: CredentialRef,
    ) -> BoxFuture<'_, Result<(), MarketplaceError>>;
}
