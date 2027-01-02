//! GitHub device authorization and exchange with the OpenLess marketplace.
mod auth;
mod catalog;
mod http;
pub use http::{Http, Response, transport};

use openless_credentials_contract::*;
use openless_knowledge_contract::{StyleDocument, StyleExchange, StyleExchangeError};
use openless_marketplace_contract::*;
use openless_values::{BoxFuture, Page, WallTimestamp};
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

type Encode =
    dyn Fn(&StyleDocument, &[String]) -> Result<Vec<u8>, StyleExchangeError> + Send + Sync;

pub struct Client {
    requests: reqwest::Client,
    http: Arc<dyn Http>,
    vault: Arc<dyn CredentialVault>,
    credential: CredentialRef,
    exchange: Arc<dyn StyleExchange>,
    encode: Box<Encode>,
    auth: Mutex<auth::State>,
    poll: Mutex<()>,
    like: Mutex<()>,
}
impl Client {
    /// Inject the shared style archive decoder and its tag-aware encoder.
    pub fn new(
        http: Arc<dyn Http>,
        vault: Arc<dyn CredentialVault>,
        credential: CredentialRef,
        exchange: Arc<dyn StyleExchange>,
        encode: impl Fn(&StyleDocument, &[String]) -> Result<Vec<u8>, StyleExchangeError>
        + Send
        + Sync
        + 'static,
    ) -> Result<Self, MarketplaceError> {
        Ok(Self {
            requests: http::transport()?,
            http,
            vault,
            credential,
            exchange,
            encode: Box::new(encode),
            auth: Mutex::default(),
            poll: Mutex::default(),
            like: Mutex::default(),
        })
    }
}
