use super::*;

impl Migration for Lab {
    fn migrate(&self) -> BoxFuture<'_, Result<MigrationReport, MigrationError>> {
        if self.broken.load(SeqCst) {
            return answer(Err(MigrationError::CommitFailed));
        }
        self.migrated.store(true, SeqCst);
        answer(Ok(MigrationReport::Completed(vec![])))
    }
}
impl PreferenceStore for Lab {
    fn load(&self) -> BoxFuture<'_, Result<Option<SavedPreferences>, PreferenceError>> {
        assert!(self.migrated.load(SeqCst));
        answer(Ok(Some(self.settings.lock().unwrap().clone())))
    }
    fn save(
        &self,
        expected: Option<Revision>,
        settings: Preferences,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>> {
        if self.save_delay.blocked.load(SeqCst) {
            return Box::pin(async move {
                self.save_delay.wait().await;
                PreferenceStore::save(self, expected, settings).await
            });
        }
        let mut s = self.settings.lock().unwrap();
        if Some(s.revision) != expected {
            return answer(Err(PreferenceError::Conflict {
                current: s.revision,
            }));
        }
        s.revision.0 += 1;
        s.settings = settings;
        answer(Ok(s.revision))
    }
    fn guide_checkpoint(&self) -> BoxFuture<'_, Result<Vec<u8>, PreferenceError>> {
        answer(Ok(self.guide.lock().unwrap().clone()))
    }
    fn save_guide(
        &self,
        expected: Revision,
        settings: Preferences,
        checkpoint: Vec<u8>,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>> {
        Box::pin(async move {
            let rev = PreferenceStore::save(self, Some(expected), settings).await?;
            *self.guide.lock().unwrap() = checkpoint;
            Ok(rev)
        })
    }
}
impl Clock for Lab {
    fn wall_time(&self) -> WallTimestamp {
        WallTimestamp(5000)
    }
    fn monotonic(&self) -> MonotonicTick {
        MonotonicTick(*self.time.borrow())
    }
    fn sleep_until(&self, deadline: MonotonicTick) -> BoxFuture<'_, ()> {
        let mut clock = self.time.subscribe();
        Box::pin(async move {
            let _ = clock.wait_for(|t| *t >= deadline.0).await;
        })
    }
}
impl PermissionManager for Lab {
    fn status(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        let status = if p == Permission::DocumentAccess && !self.document.load(SeqCst) {
            PermissionStatus::Denied
        } else if p == Permission::Microphone && !self.granted.load(SeqCst) {
            PermissionStatus::PromptRequired
        } else {
            PermissionStatus::Granted
        };
        Box::pin(async move {
            if p == Permission::DocumentAccess {
                self.authorization_delay.wait().await;
                if self.status_failed.load(SeqCst) {
                    return Err(PlatformError::Unavailable);
                }
            }
            Ok(status)
        })
    }
    fn request(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        if p == Permission::Microphone {
            self.granted.store(true, SeqCst)
        }
        PermissionManager::status(self, p)
    }
}
impl StartupRegistration for Lab {
    fn status(&self) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        answer(Ok(if self.registered.load(SeqCst) {
            RegistrationStatus::Enabled
        } else {
            RegistrationStatus::Disabled
        }))
    }
    fn set_enabled(
        &self,
        enabled: bool,
    ) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>> {
        self.registered.store(enabled, SeqCst);
        StartupRegistration::status(self)
    }
}
impl InstanceControl for Lab {
    fn claim_or_forward(&self, _: CliIntent) -> BoxFuture<'_, Result<InstanceRole, PlatformError>> {
        answer(Ok(if self.forwarded.load(SeqCst) {
            InstanceRole::Forwarded
        } else {
            InstanceRole::Primary
        }))
    }
    fn forwarded(&self) -> BoxStream<'static, Result<CliIntent, PlatformError>> {
        self.intents.open()
    }
}
impl TrayControl for Lab {
    fn set_state(&self, _: TrayState) -> BoxFuture<'_, Result<(), PlatformError>> {
        Box::pin(async {
            self.tray_delay.wait().await;
            Ok(())
        })
    }
    fn actions(&self) -> BoxStream<'static, Result<CliIntent, PlatformError>> {
        self.tray.open()
    }
}
impl WindowControl for Lab {
    fn perform(&self, w: Window, a: WindowAction) -> BoxFuture<'_, Result<(), PlatformError>> {
        self.windows.lock().unwrap().push((w, a));
        answer(Ok(()))
    }
}
impl NotificationSink for Lab {
    fn notify(&self, n: Notification) -> BoxFuture<'_, Result<(), PlatformError>> {
        self.notices.lock().unwrap().push(n);
        answer(Ok(()))
    }
}
impl UpdateSource for Lab {
    fn latest(
        &self,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<Option<SignedUpdate>, UpdateError>> {
        self.checked_channels.lock().unwrap().push(channel);
        answer(Ok(self.available.lock().unwrap().take()))
    }
}
impl UpdateInstaller for Lab {
    fn verify_and_install(
        &self,
        u: SignedUpdate,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<(), UpdateError>> {
        if self.download_offline.load(SeqCst) {
            return answer(Err(UpdateError::Offline));
        }
        let policy = ReleasePolicy::new("1.0.0", channel, "OpenLess", &self.public_key).unwrap();
        if u.artifact != LocationId(99)
            || policy.verify(&u, [b"synthetic update".as_slice()]).is_err()
        {
            return answer(Err(UpdateError::InvalidSignature));
        }
        self.installed.lock().unwrap().push(u.version);
        answer(Ok(()))
    }
}
impl AudioCapture for Lab {
    fn capture(&self, _: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>> {
        assert!(self.granted.load(SeqCst));
        self.capture.open()
    }
    fn microphones(&self) -> Result<Vec<Microphone>, AudioError> {
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(AudioError::DeviceLost);
        }
        Ok(vec![Microphone {
            id: "aux".into(),
            name: "Auxiliary".into(),
            is_default: true,
        }])
    }
    fn select(&self, id: Option<&str>) -> Result<(), AudioError> {
        if id == Some("lost") {
            return Err(AudioError::DeviceLost);
        }
        *self.microphone.lock().unwrap() = id.map(String::from);
        Ok(())
    }
    fn meter(&self) -> BoxStream<'static, Result<u16, AudioError>> {
        self.monitor.open()
    }
}
impl EchoReference for Lab {
    fn reference(&self, _: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>> {
        feed([])
    }
}
impl CaptureEffects for Lab {
    fn cancel_echo(&self, _: SessionId, _: &[i16], _: &mut [i16]) -> Result<(), AudioError> {
        Ok(())
    }
    fn filter(
        &self,
        _: SessionId,
        _: NoiseAlgorithm,
        _: u8,
        _: &mut [i16],
    ) -> Result<(), AudioError> {
        Ok(())
    }
    fn archive(&self, _: SessionId, processed: bool, frame: AudioFrame) -> Result<(), AudioError> {
        self.archives.lock().unwrap().push((processed, frame));
        Ok(())
    }
    fn apply(&self, effect: HostEffect) -> BoxFuture<'_, Result<(), AudioError>> {
        self.effects.lock().unwrap().push(effect);
        answer(Ok(()))
    }
}
impl Diagnostics for Lab {
    fn diagnose(&self, q: Diagnostic) -> BoxFuture<'_, Result<DiagnosticResult, PlatformError>> {
        answer(Ok(match q {
            Diagnostic::Startup => DiagnosticResult::Startup {
                core_ms: 4,
                storage_ms: 2,
                window_ms: 3,
                first_frame_ms: 5,
            },
            Diagnostic::Cursor => DiagnosticResult::Cursor {
                application: "editor".into(),
                selected_chars: 8,
                writable: true,
            },
            Diagnostic::Hotwords => DiagnosticResult::Hotwords(vec![]),
            Diagnostic::Network => DiagnosticResult::Network { elapsed_ms: 17 },
            Diagnostic::RetryHotkeys => DiagnosticResult::HotkeysReady,
        }))
    }
}
impl AudioPlayback for Lab {
    fn position_ms(&self, _: OperationId) -> Option<u64> {
        Some(
            self.played
                .lock()
                .unwrap()
                .iter()
                .map(|v| v.0.len() as u64 / 16)
                .sum(),
        )
    }
    fn play(
        &self,
        _: OperationId,
        mut audio: BoxStream<'static, Result<NormalizedPcm, AudioError>>,
    ) -> BoxFuture<'_, Result<(), AudioError>> {
        Box::pin(async move {
            while let Some(data) = std::future::poll_fn(|cx| audio.as_mut().poll_next(cx)).await {
                self.played.lock().unwrap().push(data?)
            }
            Ok(())
        })
    }
    fn stop(&self, _: OperationId) -> BoxFuture<'_, Result<(), AudioError>> {
        answer(Ok(()))
    }
}
impl HotkeySource for Lab {
    fn consume_enter(&self, on: bool) {
        self.enter.store(on, SeqCst)
    }
    fn recording(&self, active: bool) {
        self.key_capture.store(active, SeqCst)
    }
    fn listen(&self, shortcuts: Vec<Shortcut>) -> BoxStream<'static, Result<KeyEvent, HostError>> {
        assert!(!self.keys.active());
        assert!(self.granted.load(SeqCst));
        *self.watched.lock().unwrap() = shortcuts;
        self.keys.open()
    }
}
impl HostDocument for Lab {
    fn target_access(&self, target: TargetReceipt) -> Result<Option<TargetAccess>, HostError> {
        let denied = self.denied_app.clone();
        Ok(Some(Box::new(move || denied.load(SeqCst) != target.0)))
    }
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>> {
        self.selections.fetch_add(1, SeqCst);
        let captured = SelectionSnapshot {
            target: TargetReceipt(self.target.load(SeqCst)),
            text: if self.target.load(SeqCst) == 12 {
                "Other application".into()
            } else if self.target.load(SeqCst) > 42 {
                String::new()
            } else {
                "Original".into()
            },
        };
        Box::pin(async move {
            self.selection_delay.wait().await;
            Ok(captured)
        })
    }
    fn observe(&self, _: EditReceipt) -> BoxStream<'static, Result<EditObservation, HostError>> {
        self.observations.fetch_add(1, SeqCst);
        self.edits.open()
    }
}
impl TextDelivery for Lab {
    fn apply_materials(
        &self,
        _: OperationId,
        target: TargetReceipt,
        session: SessionId,
        parts: Vec<DeliveryPart>,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        assert_eq!(target.0, self.target.load(SeqCst));
        self.material_writes.lock().unwrap().push((session, parts));
        answer(Ok(*self.outcome.lock().unwrap()))
    }
    fn supports_continuation(&self) -> bool {
        self.attest.lock().unwrap().is_some()
    }
    fn continuation(&self, e: EditReceipt) -> BoxFuture<'_, Result<TargetReceipt, HostError>> {
        assert_eq!(e, EditReceipt(15));
        if *self.attest.lock().unwrap() != Some(true) {
            return answer(Err(HostError::StaleReceipt));
        }
        answer(Ok(TargetReceipt(self.target.fetch_add(1, SeqCst) + 1)))
    }

    fn apply(
        &self,
        _: OperationId,
        t: TargetReceipt,
        s: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        assert_eq!(t.0, self.target.load(SeqCst));
        self.delivered.lock().unwrap().push(s);
        answer(Ok(*self.outcome.lock().unwrap()))
    }
    fn restore(
        &self,
        _: OperationId,
        e: EditReceipt,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        self.restored.lock().unwrap().push(e);
        answer(Ok(DeliveryOutcome::Applied(EditReceipt(16))))
    }
}
impl Clipboard for Lab {
    fn material_image(
        &self,
        session: SessionId,
        handle: MaterialId,
    ) -> BoxFuture<'_, Result<Option<Vec<u8>>, HostError>> {
        Box::pin(async move {
            self.image_delay.wait().await;
            assert!(!self.released.lock().unwrap().contains(&session));
            Ok(self
                .local_images
                .lock()
                .unwrap()
                .get(&(session, handle))
                .cloned())
        })
    }
    fn references(&self, _: SessionId) -> Option<BoxStream<'static, Result<UserCopy, HostError>>> {
        self.content_opt_in.load(SeqCst).then(|| self.copies.open())
    }
    fn release_references(&self, session: SessionId) {
        self.released.lock().unwrap().push(session);
    }
    fn copy(&self, s: String) -> BoxFuture<'_, Result<(), HostError>> {
        self.clipboard.lock().unwrap().push(s);
        answer(Ok(()))
    }
}
impl ForegroundContext for Lab {
    fn scene(&self, _: TargetReceipt) -> BoxFuture<'_, Result<ForegroundScene, HostError>> {
        let terminal = *self.scene.lock().unwrap() == "terminal";
        answer(Ok(ForegroundScene {
            application: self.scene.lock().unwrap().clone(),
            browser_domain: None,
            terminal,
        }))
    }
}
impl RemoteTransport for Lab {
    fn pairing_pin(&self) -> Result<ProtectedInput, RemoteError> {
        Ok(input(&self.pin_sequence.fetch_add(1, SeqCst).to_string()))
    }
    fn configure(&self, config: RemoteConfig) -> BoxFuture<'_, Result<(), RemoteError>> {
        self.receiver_calls.lock().unwrap().push(config.enabled);
        *self.remote_config.lock().unwrap() = config;
        answer(Ok(()))
    }
    fn status(&self) -> BoxFuture<'_, Result<RemoteService, RemoteError>> {
        let config = self.remote_config.lock().unwrap();
        answer(Ok(if config.enabled {
            RemoteService {
                running: true,
                urls: vec![format!("https://fixture.invalid:{}", config.port)],
                fingerprint: Some("fixture".into()),
                devices: self.remembered.lock().unwrap().clone(),
            }
        } else {
            RemoteService::default()
        }))
    }
    fn revoke(&self, id: DeviceId) -> BoxFuture<'_, Result<(), RemoteError>> {
        self.remote_config.lock().unwrap().revoked.push(id);
        self.remembered.lock().unwrap().retain(|peer| peer.id != id);
        answer(Ok(()))
    }
    fn incoming(&self) -> BoxStream<'static, Result<RemoteInput, RemoteError>> {
        self.incoming.open()
    }
    fn send(&self, v: RemoteReply) -> BoxFuture<'_, Result<(), RemoteError>> {
        self.replies.lock().unwrap().push(v);
        answer(Ok(()))
    }
}
impl PairingAuthenticator for Lab {
    fn verify(
        &self,
        key: CredentialRef,
        input: ProtectedInput,
    ) -> BoxFuture<'_, Result<PairingDecision, RemoteError>> {
        Box::pin(async move {
            let value = self
                .resolve(key)
                .await
                .map_err(|_| RemoteError::AuthenticationUnavailable)?;
            Ok(if value.0 == input.0 {
                PairingDecision::Accepted
            } else {
                PairingDecision::Rejected
            })
        })
    }
}
impl AttachmentSource for Lab {
    fn read(&self, _: LocationId, _: u64) -> BoxFuture<'_, Result<Attachment, AssistError>> {
        Box::pin(async move {
            self.file_delay.wait().await;
            Ok(Attachment {
                media_type: "text/plain".into(),
                contents: b"Private memo".to_vec(),
            })
        })
    }
}
impl SearchProvider for Lab {
    fn search(&self, q: String) -> BoxFuture<'_, Result<Vec<SearchHit>, AssistError>> {
        Box::pin(async move {
            self.search_delay.wait().await;
            self.searches.lock().unwrap().push(q);
            Ok(vec![SearchHit {
                title: "Title".into(),
                excerpt: "Verified".into(),
                source: "https://test.invalid".into(),
            }])
        })
    }
}
impl McpHealth for Lab {
    fn check(&self, _: String, _: String) -> BoxFuture<'_, Result<ServerHealth, AssistError>> {
        answer(Ok(if self.healthy.load(SeqCst) {
            ServerHealth::Ready
        } else {
            ServerHealth::Unreachable
        }))
    }
}
impl ActionExecutor for Lab {
    fn execute(&self, request: AuthorizedAction) -> BoxFuture<'_, Result<String, AssistError>> {
        self.actions.lock().unwrap().push(request.proposal.action);
        answer(Ok("Executed".into()))
    }
}
