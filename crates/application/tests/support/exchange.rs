use super::*;
impl SyncPreferences for Lab {
    fn load(&self) -> BoxFuture<'_, Result<(Revision, SyncSettings), SyncError>> {
        let s = self.sync.lock().unwrap();
        answer(Ok((
            s.0,
            match &s.1 {
                SyncSettings::Disconnected => SyncSettings::Disconnected,
                SyncSettings::Pending(v) => SyncSettings::Pending(v.clone()),
                SyncSettings::Accepted(v) => SyncSettings::Accepted(v.clone()),
            },
        )))
    }
    fn save(&self, e: Revision, s: SyncSettings) -> BoxFuture<'_, Result<Revision, SyncError>> {
        let mut data = self.sync.lock().unwrap();
        if data.0 != e {
            return answer(Err(SyncError::Conflict));
        }
        data.0.0 += 1;
        data.1 = s;
        answer(Ok(data.0))
    }
}
impl SyncEnginePort for Lab {
    fn discard_recovery(&self, token: ReconnectToken) -> BoxFuture<'_, Result<(), SyncError>> {
        answer(
            self.reconnect
                .lock()
                .unwrap()
                .take_if(|v| *v == token)
                .map(|_| ())
                .ok_or(SyncError::InvalidData),
        )
    }
    fn details(&self) -> BoxFuture<'_, Result<SyncDetails, SyncError>> {
        let config = match &self.sync.lock().unwrap().1 {
            SyncSettings::Disconnected => None,
            SyncSettings::Pending(p) | SyncSettings::Accepted(Consent(p)) => Some(p.config.clone()),
        };
        let account = self.official.load(SeqCst).then(|| SyncAccount {
            username: "sync-user".into(),
        });
        self.automatic_checks.fetch_add(1, SeqCst);
        answer(Ok(SyncDetails {
            current_device: self.usable_device.load(SeqCst).then_some(DeviceId(5)),
            locked: self.sync_locked.load(SeqCst),
            pending_changes: self.pending_edits.load(SeqCst),
            login_required: matches!(
                config.as_ref().map(|c| &c.destination),
                Some(Destination::Official)
            ) && account.is_none(),
            binding: config.as_ref().map(|_| SyncBinding {
                revision: self.sync.lock().unwrap().0,
                generation: Generation(9),
            }),
            config,
            account,
            ..Default::default()
        }))
    }
    fn confirm_sign_in(&self, flow: SyncFlowId) -> BoxFuture<'_, Result<(), SyncError>> {
        Box::pin(async move {
            self.sync_confirm.wait().await;
            if self
                .sync_flow
                .lock()
                .unwrap()
                .take_if(|active| *active == flow)
                .is_some()
            {
                self.official.store(true, SeqCst);
                Ok(())
            } else {
                Err(SyncError::InvalidData)
            }
        })
    }
    fn sign_in(&self, action: SyncSignIn) -> BoxFuture<'_, Result<SyncSignInStatus, SyncError>> {
        Box::pin(async move {
            Ok(match action {
                SyncSignIn::Begin => {
                    let flow = SyncFlowId(self.epoch.fetch_add(1, SeqCst));
                    *self.sync_flow.lock().unwrap() = Some(flow);
                    SyncSignInStatus::Verification(SyncAuthorization {
                        flow,
                        user_code: "PRIVATE-CODE".into(),
                        verification_uri: "https://fixture.invalid".into(),
                        expires_at: WallTimestamp(80_000),
                        poll_after: Duration::from_secs(3),
                    })
                }
                SyncSignIn::Poll(flow) => {
                    self.auth_delay.wait().await;
                    if *self.sync_flow.lock().unwrap() != Some(flow) {
                        return Err(SyncError::InvalidData);
                    }
                    SyncSignInStatus::Authorized(SyncAccount {
                        username: "sync-user".into(),
                    })
                }
                SyncSignIn::Cancel(flow) => {
                    if self.sync_flow.lock().unwrap().take() != Some(flow) {
                        return Err(SyncError::InvalidData);
                    }
                    SyncSignInStatus::Cancelled
                }
                SyncSignIn::SignOut => {
                    self.sync_flow.lock().unwrap().take();
                    self.official.store(false, SeqCst);
                    SyncSignInStatus::SignedOut
                }
            })
        })
    }
    fn test_webdav(
        &self,
        endpoint: String,
        username: Option<String>,
        secret: ProtectedInput,
    ) -> BoxFuture<'_, Result<ProtectedInput, SyncError>> {
        Box::pin(async move {
            self.dav_delay.wait().await;
            self.encode_webdav(&endpoint, username.as_deref(), secret)
        })
    }
    fn encode_webdav(
        &self,
        endpoint: &str,
        _: Option<&str>,
        secret: ProtectedInput,
    ) -> Result<ProtectedInput, SyncError> {
        if !endpoint.starts_with("https://") {
            return Err(SyncError::InvalidData);
        }
        Ok(secret)
    }
    fn validate(&self, input: DestinationInput) -> Result<Destination, SyncError> {
        match input {
            DestinationInput::Official => Ok(Destination::Official),
            DestinationInput::WebDav { address, account } if address.0.starts_with(b"https://") => {
                Ok(Destination::WebDav {
                    endpoint: String::from_utf8(address.0.into()).unwrap(),
                    account,
                })
            }
            _ => Err(SyncError::InvalidData),
        }
    }
    fn execute(
        &self,
        _: OperationId,
        consent: Consent,
        op: SyncOperation,
    ) -> BoxFuture<'_, Result<SyncOutcome, SyncError>> {
        Box::pin(async move {
            if matches!(op, SyncOperation::Synchronize) {
                self.sync_attempts.fetch_add(1, SeqCst);
                if let Some(reason) = self.sync_faults.lock().unwrap().pop_front() {
                    return Err(reason);
                }
                self.pending_edits.store(0, SeqCst);
            }
            self.replica_delay.wait().await;
            self.syncing.lock().unwrap().push(consent.clone());
            let receipt = RecoveryReceipt(u128::from(consent.0.revision.0).to_le_bytes());
            if let SyncOperation::AcknowledgeRecovery(previous) = &op {
                if previous.0 != receipt.0 {
                    return Err(SyncError::ConsentRequired);
                }
                self.pending_recovery.store(false, SeqCst);
            }
            Ok(match op {
                SyncOperation::CheckRecovery { binding, .. } => {
                    let mut settings = self.sync.lock().unwrap();
                    if binding.revision != settings.0 || binding.generation != Generation(9) {
                        return Err(SyncError::Conflict);
                    }
                    settings.1 = SyncSettings::Disconnected;
                    let token = ReconnectToken(u128::from(binding.revision.0).to_le_bytes());
                    *self.reconnect.lock().unwrap() = Some(token);
                    SyncOutcome::RecoveryChecked {
                        token,
                        valid_for: Duration::from_secs(600),
                    }
                }
                SyncOperation::CompleteRecovery(token) => {
                    if self
                        .reconnect
                        .lock()
                        .unwrap()
                        .take_if(|saved| *saved == token)
                        .is_none()
                    {
                        return Err(SyncError::InvalidData);
                    }
                    SyncOutcome::Updated(SyncState::Ready {
                        recovery_pending: false,
                        consent,
                        devices: vec![DeviceId(5)],
                    })
                }
                SyncOperation::Invitation => SyncOutcome::Invitation {
                    address: ProtectedValue(b"vault".as_slice().into()),
                    pin: ProtectedValue(b"pin".as_slice().into()),
                },
                SyncOperation::Pair { .. } => SyncOutcome::PairingRequest {
                    request: ProtectedValue(b"request".as_slice().into()),
                    fingerprint: "fingerprint".into(),
                },
                SyncOperation::CreateWithPassphrase(_)
                | SyncOperation::Create
                | SyncOperation::ResumeRecovery => {
                    self.pending_recovery.store(true, SeqCst);
                    SyncOutcome::RecoveryPhrase(
                        ProtectedValue(b"private".as_slice().into()),
                        receipt,
                    )
                }
                SyncOperation::RequestPairing => {
                    SyncOutcome::Pairing(ProtectedValue(b"invitation".as_slice().into()))
                }
                _ => SyncOutcome::Updated(SyncState::Ready {
                    recovery_pending: self.pending_recovery.load(SeqCst),
                    consent,
                    devices: vec![DeviceId(5)],
                }),
            })
        })
    }
    fn status(&self) -> BoxFuture<'_, Result<SyncState, SyncError>> {
        answer(Ok(match &self.sync.lock().unwrap().1 {
            SyncSettings::Disconnected => SyncState::Disconnected,
            SyncSettings::Accepted(c) => SyncState::Ready {
                recovery_pending: self.pending_recovery.load(SeqCst),
                consent: c.clone(),
                devices: if self.enrollment_pending.load(SeqCst) {
                    vec![]
                } else {
                    vec![DeviceId(5)]
                },
            },
            SyncSettings::Pending(p) => SyncState::AwaitingDisclosure(p.clone()),
        }))
    }
    fn disconnect(&self) -> BoxFuture<'_, Result<(), SyncError>> {
        self.sync.lock().unwrap().1 = SyncSettings::Disconnected;
        answer(Ok(()))
    }
}
fn account() -> MarketplaceAccount {
    MarketplaceAccount {
        id: MarketplaceAccountId("account".into()),
        username: "Ada".into(),
    }
}
fn listing(liked: bool) -> MarketplaceListing {
    MarketplaceListing {
        version: Some("2.0".into()),
        review: Some(ListingReview::Approved),
        installed: false,
        download_count: Some(12),
        id: ListingId("post".into()),
        name: "Shared".into(),
        author: account(),
        metadata: ListingMetadata {
            summary: "Shared style".into(),
            tags: vec![],
        },
        like_count: u64::from(liked),
        liked_by_viewer: liked,
        updated_at: WallTimestamp(1),
    }
}
fn login() -> MarketplaceSession {
    MarketplaceSession {
        account: account(),
        credential: CredentialRef("oauth-ref".into()),
    }
}
impl MarketplaceAuth for Lab {
    fn begin_sign_in(&self) -> BoxFuture<'_, Result<DeviceAuthorization, MarketplaceAuthError>> {
        answer(Ok(DeviceAuthorization {
            flow: DeviceFlowId(11),
            verification_uri: "https://test.invalid".into(),
            user_code: "short-lived".into(),
            expires_at: WallTimestamp(9000),
            poll_after: Duration::from_secs(1),
        }))
    }
    fn poll_sign_in(
        &self,
        flow: DeviceFlowId,
    ) -> BoxFuture<'_, Result<DeviceAuthorizationStatus, MarketplaceAuthError>> {
        if flow.0 != 11 {
            return answer(Err(MarketplaceAuthError::InvalidFlow));
        }
        self.signed_in.store(true, SeqCst);
        answer(Ok(DeviceAuthorizationStatus::Authorized(login())))
    }
    fn cancel_sign_in(&self, _: DeviceFlowId) -> BoxFuture<'_, Result<(), MarketplaceAuthError>> {
        answer(Ok(()))
    }
    fn session(&self) -> BoxFuture<'_, Result<Option<MarketplaceSession>, MarketplaceAuthError>> {
        self.marketplace_reads.fetch_add(1, SeqCst);
        answer(Ok(self.signed_in.load(SeqCst).then(login)))
    }
    fn sign_out(&self) -> BoxFuture<'_, Result<(), MarketplaceAuthError>> {
        self.signed_in.store(false, SeqCst);
        answer(Ok(()))
    }
}
impl Marketplace for Lab {
    fn detail(
        &self,
        id: ListingId,
    ) -> BoxFuture<'_, Result<(MarketplaceListing, String), MarketplaceError>> {
        answer(Ok((
            MarketplaceListing {
                id,
                ..listing(false)
            },
            "Compose a report".into(),
        )))
    }
    fn avatar(&self, _: String) -> BoxFuture<'_, Result<Vec<u8>, MarketplaceError>> {
        answer(Ok(vec![1, 2, 3]))
    }
    fn download_zip(&self, _: ListingId) -> BoxFuture<'_, Result<Vec<u8>, MarketplaceError>> {
        answer(Ok(vec![8, 7]))
    }
    fn browse(
        &self,
        _: MarketplaceQuery,
        _: Option<CredentialRef>,
    ) -> BoxFuture<'_, Result<Page<MarketplaceListing>, MarketplaceError>> {
        answer(Ok(storage::list(vec![listing(false)])))
    }
    fn download(
        &self,
        _: ListingId,
        _: Option<CredentialRef>,
    ) -> BoxFuture<'_, Result<StyleBundle, MarketplaceError>> {
        answer(Ok(StyleBundle {
            document: style("Shared"),
            metadata: StyleMetadata {
                origin_pack_id: Some("post".into()),
                ..Default::default()
            },
        }))
    }
    fn set_liked(
        &self,
        _: ListingId,
        liked: bool,
        v: CredentialRef,
    ) -> BoxFuture<'_, Result<MarketplaceListing, MarketplaceError>> {
        assert_eq!(v, login().credential);
        answer(Ok(listing(liked)))
    }
    fn publish(
        &self,
        p: PublishStyle,
        v: CredentialRef,
    ) -> BoxFuture<'_, Result<MarketplaceListing, MarketplaceError>> {
        assert_eq!(v, login().credential);
        *self.listing.lock().unwrap() = Some(p);
        answer(Ok(listing(false)))
    }
    fn delete(
        &self,
        _: ListingId,
        v: CredentialRef,
    ) -> BoxFuture<'_, Result<(), MarketplaceError>> {
        assert_eq!(v, login().credential);
        *self.listing.lock().unwrap() = None;
        answer(Ok(()))
    }
}
