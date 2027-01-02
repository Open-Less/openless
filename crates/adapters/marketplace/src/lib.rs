//! GitHub device authorization and exchange with the OpenLess marketplace.
mod auth;
mod avatar;
mod catalog;
mod http;
pub use http::{Http, Response, transport};

use openless_credentials_contract::*;
use openless_knowledge_contract::{StyleBundle, StyleExchange};
use openless_marketplace_contract::*;
use openless_values::{BoxFuture, Page, WallTimestamp};
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

pub struct Client {
    requests: reqwest::Client,
    endpoint: catalog::Endpoint,
    http: Arc<dyn Http>,
    vault: Arc<dyn CredentialVault>,
    credential: CredentialRef,
    exchange: Arc<dyn StyleExchange>,
    auth: Mutex<auth::State>,
    poll: Mutex<()>,
    like: Mutex<()>,
}
impl Client {
    /// The same portable style codec handles local exchange and marketplace files.
    pub fn new(
        http: Arc<dyn Http>,
        vault: Arc<dyn CredentialVault>,
        credential: CredentialRef,
        exchange: Arc<dyn StyleExchange>,
    ) -> Result<Self, MarketplaceError> {
        Ok(Self {
            requests: http::transport()?,
            endpoint: catalog::endpoint(|| None, None),
            http,
            vault,
            credential,
            exchange,
            auth: Mutex::default(),
            poll: Mutex::default(),
            like: Mutex::default(),
        })
    }
}
