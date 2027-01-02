use crate::{Desktop, Effect, ui::*};
use openless_facade::{
    assist::AssistError,
    credentials::CredentialError,
    dictation::{AudioError, HostError},
    history::HistoryError,
    lifecycle::*,
    marketplace::{MarketplaceAuthError, MarketplaceError},
    providers::{LocalModelError, ProviderError},
    remote::RemoteError,
    sync::SyncError,
    *,
};

mod recovery;
#[derive(Default)]
pub(super) struct Notices {
    recovery: Vec<recovery::Notice>,
    unread: usize,
    entries: Vec<(&'static str, WallTimestamp)>,
    toast: Option<(&'static str, Tone, MonotonicTick)>,
}
impl Desktop {
    pub(super) fn notice(&mut self, key: &'static str) {
        self.toast(key, Tone::Success)
    }
    pub(super) fn error(&mut self, key: &'static str) {
        self.notices.entries.insert(0, (key, self.env.now));
        self.notices.entries.truncate(40);
        self.notices.unread = (self.notices.unread + 1).min(40);
        self.effects.push(Effect::Notify {
            title: self.t("desktop.systemNoticeTitle"),
            message: self.t(key),
        });
        self.toast(key, Tone::Danger)
    }
    pub(crate) fn toast(&mut self, key: &'static str, tone: Tone) {
        self.notices.toast = Some((
            key,
            tone,
            MonotonicTick(self.env.uptime.0.saturating_add(4_000_000_000)),
        ))
    }
    pub(super) fn expire_feedback(&mut self) {
        self.expire_recoveries();
        if self
            .notices
            .toast
            .is_some_and(|(_, _, until)| until <= self.env.uptime)
        {
            self.notices.toast = None
        }
    }
    pub(super) fn toast_control(&self, u: &Ui) -> Option<Control> {
        self.notices.toast.map(|(key, tone, _)| {
            u.live(("toast", key), u.t(key), Kind::Toast(tone), |d, _| {
                d.notices.toast = None
            })
        })
    }
    pub(super) fn bell(&self, u: &Ui) -> Control {
        let bell = u.icon("notices", "desktop.notifications", "bell", |d| {
            d.dialog("desktop.notifications", |d, u| {
                let count = d.notices.entries.len()
                    + d.notices.recovery.iter().filter(|n| !n.dismissed).count();
                let unread = d.unread();
                let mut head = vec![
                    u.heading("desktop.notifications"),
                    u.text(
                        u.count(
                            if unread == 0 {
                                "desktop.notificationsTotal"
                            } else {
                                "desktop.notificationsUnread"
                            },
                            if unread == 0 { count } else { unread },
                        ),
                        12.,
                        Weight::Regular,
                        u.p.muted,
                    )
                    .grow(),
                ];
                if unread > 0 {
                    head.push(
                        u.button(
                            "desktop.notificationsAllRead",
                            Button::Ghost,
                            Self::read_notices,
                        )
                        .height(26.),
                    )
                }
                if count > 0 {
                    head.push(
                        u.icon(
                            "clear-inbox",
                            "desktop.notificationsClearAll",
                            "trash",
                            Self::clear_notices,
                        )
                        .size(26., 26.),
                    )
                }
                let mut body = vec![u.row(head).gap(6.).pad(4., 4.)];
                if count == 0 {
                    body.push(u.empty(
                        "desktop.notificationsEmpty",
                        "desktop.notificationsClearHint",
                    ));
                } else {
                    body.extend(d.recovery_rows(u));
                    for (i, &(key, time)) in d.notices.entries.iter().enumerate() {
                        let action = match key {
                            "desktop.insertUnconfirmed"
                            | "desktop.insertBlocked"
                            | "desktop.inputMoved" => Some(crate::shell::Page::History),
                            "emptyStates.failed.permissionTitle" => {
                                Some(crate::shell::Page::Settings)
                            }
                            _ if key.starts_with("settings.providers.") => {
                                Some(crate::shell::Page::Settings)
                            }
                            _ => None,
                        };
                        let mut row = vec![
                            u.glyph("alert", 16., u.p.red),
                            u.col(vec![
                                u.label(key),
                                u.text(
                                    u.env.resources.timestamp(time, crate::DateFormat::DateTime),
                                    12.,
                                    Weight::Regular,
                                    u.p.muted,
                                ),
                            ])
                            .gap(4.)
                            .grow(),
                        ];
                        if let Some(page) = action {
                            row.push(u.icon(
                                ("follow", i),
                                if page == crate::shell::Page::History {
                                    "nav.history"
                                } else {
                                    "shell.footer.settings"
                                },
                                "chevRight",
                                move |d| {
                                    d.cancel_dialog();
                                    if page == crate::shell::Page::History {
                                        d.go(page)
                                    } else if key == "emptyStates.failed.permissionTitle" {
                                        d.open_privacy()
                                    } else {
                                        d.open_services()
                                    }
                                },
                            ))
                        }
                        row.push(
                            u.icon(("dismiss-notice", i), "common.close", "close", move |d| {
                                if let Some(index) = d
                                    .notices
                                    .entries
                                    .iter()
                                    .position(|entry| *entry == (key, time))
                                {
                                    d.notices.entries.remove(index);
                                    if index < d.notices.unread {
                                        d.notices.unread -= 1
                                    }
                                }
                            })
                            .size(22., 22.),
                        );
                        body.push(u.row(row).gap(8.).pad(9., 8.).round(10.).fill(u.p.card));
                    }
                }
                body
            });
            d.present_as(DialogStyle::Popover {
                anchor: identity("notices"),
                width: 376.,
            });
        });
        if self.unread() == 0 {
            return bell;
        }
        let badge = if self.unread() > 9 {
            u.t("desktop.notificationsOverflow")
        } else {
            self.unread().to_string()
        };
        u.passive(
            "",
            Kind::Group(
                Axis::Stack,
                vec![
                    bell,
                    u.text(badge, 10., Weight::Semibold, 0xffffff)
                        .line(12.)
                        .typography(|t| t.align = openless_desktop_ui_kit::TextAlign::Center)
                        .height(16.)
                        .round(8.)
                        .fill(u.p.red)
                        .style(|l| {
                            l.min_width = Some(16.);
                            l.padding = [1., 3.5, 1., 3.5];
                            l.border = true;
                            l.border_color = Some(u.p.sidebar);
                            l.position = Some([Some(-5.), Some(-6.), None, None])
                        }),
                ],
            ),
        )
        .size(28., 28.)
    }
    pub(super) fn operation_error(&mut self, error: OperationError) {
        if matches!(
            error,
            OperationError::Cancelled
                | OperationError::Provider(ProviderError::Cancelled)
                | OperationError::LocalModel(LocalModelError::Cancelled)
                | OperationError::Sync(SyncError::Cancelled)
                | OperationError::Assist(AssistError::Cancelled)
        ) {
            return;
        }
        let key = message(error);
        if matches!(
            error,
            OperationError::Audio(_) | OperationError::Document(_) | OperationError::Provider(_)
        ) {
            self.capsule_error(key);
        }
        self.error(key)
    }
}
pub(super) fn command_message(error: CommandError) -> &'static str {
    match error {
        CommandError::Conflict { .. } => "desktop.interfaceConflict",
        CommandError::PermissionDenied => "emptyStates.failed.permissionTitle",
        CommandError::UnsupportedVersion | CommandError::Unsupported => "desktop.entryUnavailable",
        CommandError::InvalidRequest => "settings.channels.errBadRequest",
        CommandError::Unavailable => "common.operationFailed",
    }
}
pub(super) fn query_message(error: QueryError) -> &'static str {
    match error {
        QueryError::ExpiredCursor => "desktop.interfaceConflict",
        QueryError::Unsupported => "desktop.entryUnavailable",
        QueryError::InvalidQuery | QueryError::Unavailable => "emptyStates.failed.genericTitle",
    }
}
pub(super) fn message(error: OperationError) -> &'static str {
    match error {
        OperationError::Conflict { .. } => "desktop.interfaceConflict",
        OperationError::DeliveryUnknown => "desktop.insertUnconfirmed",
        OperationError::Cancelled => "desktop.cancelled",
        OperationError::Unavailable | OperationError::InvalidInput => "common.operationFailed",
        OperationError::Credentials(e) => match e {
            CredentialError::Missing => "settings.channels.errApiKeyMissing",
            CredentialError::Locked => "vaultSync.locked",
            CredentialError::PermissionDenied => "emptyStates.failed.permissionTitle",
            CredentialError::Conflict => "desktop.interfaceConflict",
            CredentialError::Unavailable => "common.settingsLoadFailed",
        },
        OperationError::Provider(e) => match e {
            ProviderError::InvalidConfiguration => "settings.providers.errors.channelNotConfigured",
            ProviderError::Authentication => "settings.providers.errors.authFailed",
            ProviderError::InsufficientBalance => "settings.providers.errors.insufficientBalance",
            ProviderError::QuotaExceeded => "settings.providers.errors.quotaExhausted",
            ProviderError::ServiceNotActivated => "settings.providers.errors.serviceNotActivated",
            ProviderError::RateLimited { .. } => "settings.providers.errors.rateLimited",
            ProviderError::Timeout => "settings.providers.requestTimeout",
            ProviderError::Offline => "settings.providers.errors.network",
            ProviderError::Unsupported => "settings.channels.errUnsupported",
            ProviderError::ServiceUnavailable => "settings.providers.errors.serverError",
            ProviderError::InvalidResponse => "settings.providers.errors.invalidResponse",
            ProviderError::AudioInterrupted => "emptyStates.failed.audioTitle",
            ProviderError::Cancelled => "desktop.cancelled",
        },
        OperationError::LocalModel(e) => match e {
            LocalModelError::NotFound => "localAsr.notDownloadedBadge",
            LocalModelError::StaleGeneration => "desktop.interfaceConflict",
            LocalModelError::InUse => "localAsr.inUse",
            LocalModelError::SourceUnavailable => "emptyStates.failed.modelsOfflineDesc",
            LocalModelError::InvalidPackage | LocalModelError::IntegrityFailure => {
                "localAsr.integrityError"
            }
            LocalModelError::StorageUnavailable => "vaultSync.storageError",
            LocalModelError::InsufficientSpace => "localAsr.insufficientSpace",
            LocalModelError::RuntimeUnavailable => "settings.channels.localEngineModelHint",
            LocalModelError::Cancelled => "localAsr.cancelled",
        },
        OperationError::Audio(AudioError::PermissionDenied)
        | OperationError::Document(HostError::PermissionDenied)
        | OperationError::Platform(PlatformError::PermissionDenied) => {
            "emptyStates.failed.permissionTitle"
        }
        OperationError::Audio(AudioError::DeviceLost) => "emptyStates.noAccess.micMissingTitle",
        OperationError::Audio(_) => "emptyStates.failed.audioTitle",
        OperationError::Document(HostError::ShortcutConflict) => "desktop.hotkeyFailedTitle",
        OperationError::Document(HostError::StaleReceipt) => "desktop.inputMoved",
        OperationError::Document(_) => "desktop.insertBlocked",
        OperationError::History(HistoryError::Conflict { .. }) => "desktop.interfaceConflict",
        OperationError::History(_) => "emptyStates.failed.historyTitle",
        OperationError::Assist(e) => match e {
            AssistError::AttachmentTooLarge => "capsule.referenceNotice.tooLarge",
            AssistError::AttachmentUnavailable => "capsule.referenceNotice.captureFailed",
            AssistError::SearchUnavailable => "emptyStates.failed.offlineTitle",
            AssistError::UnhealthyServer => "qa.failures.unhealthyServer",
            AssistError::Unauthorized => "emptyStates.failed.permissionTitle",
            AssistError::ExecutionFailed => "qa.failures.request_failed",
            AssistError::Cancelled => "desktop.cancelled",
        },
        OperationError::Remote(RemoteError::RateLimited) => "vaultSync.retryLater",
        OperationError::Remote(_) => "emptyStates.failed.remoteInputTitle",
        OperationError::Sync(e) => match e {
            SyncError::ConsentRequired => "vaultSync.unconfirmed",
            SyncError::Authentication => "vaultSync.signIn",
            SyncError::Integrity | SyncError::Rollback => "vaultSync.integrityError",
            SyncError::Revoked => "vaultSync.revoked",
            SyncError::Missing => "vaultSync.noAnchor",
            SyncError::Conflict => "vaultSync.changed",
            SyncError::Busy | SyncError::Limit => "vaultSync.retryLater",
            SyncError::Storage => "vaultSync.storageError",
            SyncError::Offline => "emptyStates.failed.offlineTitle",
            SyncError::Cancelled => "desktop.cancelled",
            SyncError::Unsupported | SyncError::InvalidData => "vaultSync.failed",
        },
        OperationError::Marketplace(MarketplaceError::AuthenticationRequired) => {
            "emptyStates.noAccess.signInGithub"
        }
        OperationError::Marketplace(MarketplaceError::ServiceUnavailable) => {
            "emptyStates.failed.marketplaceOfflineTitle"
        }
        OperationError::SignIn(MarketplaceAuthError::InvalidFlow) => "desktop.oauthExpired",
        OperationError::Marketplace(_) | OperationError::SignIn(_) => {
            "emptyStates.failed.marketplaceTitle"
        }
        OperationError::Migration(MigrationError::CredentialStoreLocked) => "vaultSync.locked",
        OperationError::Migration(_) => "emptyStates.failed.startupTitle",
        OperationError::Platform(_) => "desktop.entryUnavailable",
        OperationError::Update(UpdateError::Offline) => "emptyStates.failed.offlineTitle",
        OperationError::Update(_) => "settings.about.updateFailed",
    }
}
