use std::time::Duration;

use openless_credentials_contract::CredentialRef;
use openless_knowledge_contract::{StyleDocument, StyleMetadata};
use openless_values::{PageRequest, StyleId, WallTimestamp};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketplaceAccountId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketplaceAccount {
    pub id: MarketplaceAccountId,
    pub username: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceFlowId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceAuthorization {
    pub flow: DeviceFlowId,
    pub verification_uri: String,
    /// User-facing code to enter at the verification URI.
    pub user_code: String,
    pub expires_at: WallTimestamp,
    pub poll_after: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketplaceSession {
    pub account: MarketplaceAccount,
    pub credential: CredentialRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInStatus {
    Pending { poll_after: Duration },
    Authorized,
    Expired,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceAuthorizationStatus {
    Pending { poll_after: Duration },
    Authorized(MarketplaceSession),
    Expired,
    Denied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListingScope {
    All,
    Liked,
    PublishedByAccount,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListingSort {
    Recent,
    Popular,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketplaceQuery {
    pub search: Option<String>,
    pub scope: ListingScope,
    pub sort: ListingSort,
    pub page: PageRequest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingMetadata {
    pub summary: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListingReview {
    Approved,
    Pending,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketplaceListing {
    pub download_count: Option<u64>,
    pub version: Option<String>,
    pub review: Option<ListingReview>,
    pub installed: bool,
    pub id: ListingId,
    pub name: String,
    pub author: MarketplaceAccount,
    pub metadata: ListingMetadata,
    pub like_count: u64,
    pub liked_by_viewer: bool,
    pub updated_at: WallTimestamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishStyle {
    pub style_metadata: StyleMetadata,
    /// Existing listing to update. An absent ID creates a new listing.
    pub listing: Option<ListingId>,
    pub document: StyleDocument,
    pub metadata: ListingMetadata,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketplaceState {
    pub account: Option<MarketplaceAccount>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarketplaceCommand {
    BeginSignIn,
    PollSignIn(DeviceFlowId),
    CancelSignIn(DeviceFlowId),
    SignOut,
    Browse(MarketplaceQuery),
    SetLiked {
        listing: ListingId,
        liked: bool,
    },
    /// Validate and import a listing into the local style library.
    Download(ListingId),
    /// Validate and return the original public ZIP without changing the library.
    DownloadZip(ListingId),
    Detail(ListingId),
    Avatar(String),
    Publish {
        listing: Option<ListingId>,
        style: StyleId,
        metadata: ListingMetadata,
    },
    DeleteListing(ListingId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketplaceAuthError {
    InvalidFlow,
    RateLimited { retry_after: Option<Duration> },
    CredentialUnavailable,
    ServiceUnavailable,
    InvalidResponse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketplaceError {
    AuthenticationRequired,
    PermissionDenied,
    ListingNotFound,
    InvalidQuery,
    InvalidStyle,
    Conflict,
    RateLimited { retry_after: Option<Duration> },
    ServiceUnavailable,
    InvalidResponse,
}
