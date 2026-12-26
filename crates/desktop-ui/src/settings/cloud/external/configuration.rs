//! Provider forms, authorization and password validation.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ValidationError {
    Url,
    Username,
    Secret,
    AccessKey,
    Region,
    SessionToken,
    GitHubPath,
    Branch,
    AzureSas,
    PasswordEmpty,
    PasswordMismatch,
}

impl ValidationError {
    pub(super) fn message(self, lang: Language) -> SharedString {
        match self {
            Self::Url => lang.t("desktop.extSyncValUrl"),
            Self::Username => lang.t("desktop.extSyncValUsername"),
            Self::Secret => lang.t("desktop.extSyncValSecret"),
            Self::AccessKey => lang.t("desktop.extSyncValAccessKey"),
            Self::Region => lang.t("desktop.extSyncValRegion"),
            Self::SessionToken => lang.t("desktop.extSyncValSessionToken"),
            Self::GitHubPath => lang.t("desktop.extSyncValGitHubPath"),
            Self::Branch => lang.t("desktop.extSyncValBranch"),
            Self::AzureSas => lang.t("desktop.extSyncValAzureSas"),
            Self::PasswordEmpty => lang.t("cloudSyncE2ee.passwordPolicy"),
            Self::PasswordMismatch => error_message(lang, "password_confirmation_mismatch"),
        }
    }
}

fn validate_https_file_url(endpoint: &str) -> bool {
    if endpoint.is_empty()
        || endpoint.len() > 8192
        || endpoint.contains(['\\', '?', '#'])
        || endpoint.chars().any(char::is_control)
        || endpoint.trim() != endpoint
    {
        return false;
    }
    let Some((_, raw)) = endpoint.split_once("://") else {
        return false;
    };
    let Some((authority, path)) = raw.split_once('/') else {
        return false;
    };
    if authority.is_empty()
        || authority.contains('@')
        || path.split('/').any(|part| {
            matches!(
                part.to_ascii_lowercase().as_str(),
                "." | ".." | "%2e" | "%2e." | ".%2e" | "%2e%2e"
            )
        })
    {
        return false;
    }
    let Ok(url) = url::Url::parse(endpoint) else {
        return false;
    };
    url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && !url.path().ends_with('/')
}

fn validate_github_target(endpoint: &str, branch: &str) -> Result<(), ValidationError> {
    if endpoint.is_empty()
        || endpoint.len() > 8192
        || endpoint.contains(['\\', '?', '#'])
        || endpoint.chars().any(char::is_control)
        || endpoint.contains("://")
    {
        return Err(ValidationError::GitHubPath);
    }
    let mut parts = endpoint.split('/');
    let Some(owner) = parts.next() else {
        return Err(ValidationError::GitHubPath);
    };
    let Some(repo) = parts.next() else {
        return Err(ValidationError::GitHubPath);
    };
    let path: Vec<_> = parts.collect();
    if [owner, repo].iter().any(|s| {
        s.is_empty()
            || matches!(*s, "." | "..")
            || !s
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    }) || path.is_empty()
        || path.iter().any(|p| matches!(*p, "" | "." | ".."))
    {
        return Err(ValidationError::GitHubPath);
    }
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.ends_with('.')
        || branch.contains("..")
        || branch.contains("@{")
        || branch.contains(['~', '^', ':', '?', '*', '[', '\\'])
        || branch.chars().any(|c| c.is_control() || c == ' ')
        || branch
            .split('/')
            .any(|s| s.is_empty() || s.starts_with('.') || s.ends_with(".lock"))
    {
        return Err(ValidationError::Branch);
    }
    Ok(())
}

fn validate_azure_sas(secret: &str) -> bool {
    let sas = secret.strip_prefix('?').unwrap_or(secret);
    !sas.is_empty()
        && sas.is_ascii()
        && !sas.contains('#')
        && !sas.bytes().any(|b| b <= 32 || b == 127)
        && sas.split('&').any(|s| s.starts_with("sig=") && s.len() > 4)
        && sas.split('&').all(|s| {
            matches!(
                s.split('=').next(),
                Some(
                    "sv" | "ss"
                        | "srt"
                        | "sp"
                        | "st"
                        | "se"
                        | "sip"
                        | "spr"
                        | "sig"
                        | "sr"
                        | "si"
                        | "skoid"
                        | "sktid"
                        | "skt"
                        | "ske"
                        | "sks"
                        | "skv"
                        | "saoid"
                        | "suoid"
                        | "scid"
                        | "ses"
                )
            )
        })
}

pub(super) fn validate_passwords(
    password: &str,
    confirmation: &str,
) -> Result<(), ValidationError> {
    if password.is_empty() || confirmation.is_empty() {
        return Err(ValidationError::PasswordEmpty);
    }
    if password != confirmation {
        return Err(ValidationError::PasswordMismatch);
    }
    Ok(())
}

pub(super) fn build_external_config(
    provider: ExternalSyncProvider,
    values: &[String],
) -> Result<(ExternalSyncConfig, String), ValidationError> {
    let field = |index: usize| values.get(index).map(String::as_str).unwrap_or("");
    let (config, pw_idx) = match provider {
        ExternalSyncProvider::WebDav => {
            let endpoint = field(0).trim();
            let username = field(1).trim();
            let secret = field(2);
            if !validate_https_file_url(endpoint) {
                return Err(ValidationError::Url);
            }
            if username.is_empty() || username.contains(':') {
                return Err(ValidationError::Username);
            }
            if secret.trim().is_empty() {
                return Err(ValidationError::Secret);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: username.to_owned(),
                    secret: secret.to_owned(),
                    region: String::new(),
                    branch: String::new(),
                    session_token: String::new(),
                },
                3,
            )
        }
        ExternalSyncProvider::S3 => {
            let endpoint = field(0).trim();
            let username = field(1).trim();
            let secret = field(2).trim();
            let region = field(3).trim();
            let session_token = field(4).trim();
            if !validate_https_file_url(endpoint) {
                return Err(ValidationError::Url);
            }
            if username.is_empty()
                || !username
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            {
                return Err(ValidationError::AccessKey);
            }
            if secret.is_empty() {
                return Err(ValidationError::Secret);
            }
            if !region
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(ValidationError::Region);
            }
            if !session_token.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(ValidationError::SessionToken);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: username.to_owned(),
                    secret: secret.to_owned(),
                    region: region.to_owned(),
                    branch: String::new(),
                    session_token: session_token.to_owned(),
                },
                5,
            )
        }
        ExternalSyncProvider::GitHub => {
            let endpoint = field(0).trim();
            let branch = field(1).trim();
            let secret = field(2).trim();
            validate_github_target(endpoint, branch)?;
            if secret.is_empty() {
                return Err(ValidationError::Secret);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: String::new(),
                    secret: secret.to_owned(),
                    region: String::new(),
                    branch: branch.to_owned(),
                    session_token: String::new(),
                },
                3,
            )
        }
        ExternalSyncProvider::Azure => {
            let endpoint = field(0).trim();
            let secret = field(1).trim();
            if !validate_https_file_url(endpoint) {
                return Err(ValidationError::Url);
            }
            if !validate_azure_sas(secret) {
                return Err(ValidationError::AzureSas);
            }
            (
                ExternalSyncConfig {
                    provider,
                    endpoint: endpoint.to_owned(),
                    username: String::new(),
                    secret: secret.to_owned(),
                    region: String::new(),
                    branch: String::new(),
                    session_token: String::new(),
                },
                2,
            )
        }
    };
    let password = field(pw_idx);
    let confirmation = field(pw_idx + 1);
    validate_passwords(password, confirmation)?;
    Ok((config, password.to_owned()))
}

pub(super) fn provider_fields(lang: Language, provider: ExternalSyncProvider) -> Vec<Field> {
    let mut fields = match provider {
        ExternalSyncProvider::WebDav => vec![
            Field::new(lang.t("desktop.extSyncFieldWebDavUrl"), ""),
            Field::new(lang.t("desktop.extSyncFieldUsername"), ""),
            Field::new(lang.t("desktop.extSyncFieldAppPassword"), "").secret(),
        ],
        ExternalSyncProvider::S3 => vec![
            Field::new(lang.t("desktop.extSyncFieldS3Url"), ""),
            Field::new(lang.t("desktop.extSyncFieldAccessKeyId"), ""),
            Field::new(lang.t("desktop.extSyncFieldSecretKey"), "").secret(),
            Field::new(lang.t("desktop.extSyncFieldRegion"), ""),
            Field::new(lang.t("desktop.extSyncFieldSessionToken"), "").secret(),
        ],
        ExternalSyncProvider::GitHub => vec![
            Field::new(lang.t("desktop.extSyncFieldGitHubRepoPath"), ""),
            Field::new(lang.t("desktop.extSyncFieldBranch"), ""),
            Field::new(lang.t("desktop.extSyncFieldGitHubPat"), "").secret(),
        ],
        ExternalSyncProvider::Azure => vec![
            Field::new(lang.t("desktop.extSyncFieldAzureUrl"), ""),
            Field::new(lang.t("desktop.extSyncFieldAzureSas"), "").secret(),
        ],
    };
    fields.push(Field::new(lang.t("desktop.extSyncPassword"), "").secret());
    fields.push(Field::new(lang.t("desktop.extSyncConfirmPassword"), "").secret());
    fields
}

impl Workspace {
    pub(super) fn open_external_consent(
        &mut self,
        provider: ExternalSyncProvider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.cloud.external.loaded
            || self.settings.cloud.external.is_busy()
            || self.settings.cloud.external.is_configured()
        {
            return;
        }
        if self
            .desktop
            .core
            .cloud_sync_e2ee_status()
            .ok()
            .is_some_and(|s| is_official_active(Some(&s)))
        {
            self.toast(self.t("desktop.extSyncOfficialActiveHint"), true, cx);
            return;
        }
        self.settings.cloud.external.reset_dialog_flags();
        let title = self.lang.fmt(
            "desktop.extSyncConsentTitle",
            &[("provider", self.t(provider_name_key(provider)).to_string())],
        );
        self.dialog(
            crate::actions::DialogSpec::new(
                title,
                self.t(provider_hint_key(provider)),
                self.t("desktop.extSyncConsentContinue"),
            ),
            w,
            cx,
            move |s, _, w, cx| {
                if !s.settings.cloud.external.consent_checked {
                    return;
                }
                s.settings.cloud.external.consent_given = true;
                s.open_external_configure_form(provider, w, cx);
            },
        );
        self.dialog_content(|s, cx| {
            let p = s.p;
            let checked = s.settings.cloud.external.consent_checked;
            let section = |title_key: &'static str, body_key: &'static str| {
                col()
                    .gap(dp(4.))
                    .flex_shrink_0()
                    .child(paragraph(s.t(title_key), 13.5, p.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(
                        paragraph(s.t(body_key), 12.5, p.secondary)
                            .max_w(Palette::prose_max_w(12.5, 44.)),
                    )
            };
            col()
                .gap(dp(12.))
                .flex_shrink_0()
                .child(section(
                    "desktop.extSyncConsentScopeTitle",
                    "desktop.extSyncConsentScopeBody",
                ))
                .child(section(
                    "desktop.extSyncConsentPasswordTitle",
                    "desktop.extSyncConsentPasswordBody",
                ))
                .child(section(
                    "desktop.extSyncConsentSafetyTitle",
                    "desktop.extSyncConsentSafetyBody",
                ))
                .child(
                    row()
                        .id("ext-sync-consent-check")
                        .p(dp(12.))
                        .gap(dp(12.))
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(p.card))
                        .active(move |d| d.bg(p.active))
                        .child(p.check(checked))
                        .child(paragraph(s.t("desktop.extSyncConsentCheck"), 13., p.text).flex_1())
                        .on_press(s.click(cx, |s, _, cx| {
                            if s.settings.cloud.external.is_busy() {
                                return;
                            }
                            s.settings.cloud.external.consent_checked =
                                !s.settings.cloud.external.consent_checked;
                            s.dialog_options(
                                560.,
                                false,
                                s.settings.cloud.external.consent_checked,
                            );
                            cx.notify();
                        })),
                )
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(560., false, false);
    }

    pub(super) fn open_external_configure_form(
        &mut self,
        provider: ExternalSyncProvider,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.cloud.external.consent_given {
            return;
        }
        // Local remember-key option always defaults to OFF for external targets.
        self.settings.cloud.external.remember = false;
        let title = self.lang.fmt(
            "desktop.extSyncConfigTitle",
            &[("provider", self.t(provider_name_key(provider)).to_string())],
        );
        let hint = self.t(provider_hint_key(provider));
        let fields = provider_fields(self.lang, provider);
        self.dialog(
            crate::actions::DialogSpec::new(title, hint, self.t("desktop.extSyncConfigSubmit"))
                .fields(fields),
            w,
            cx,
            move |s, values, _, cx| {
                if !s.settings.cloud.external.consent_given {
                    return s.problem(error_message(s.lang, "consent_required"), cx);
                }
                if s.settings.cloud.external.is_busy() {
                    return;
                }
                let (config, password) = match build_external_config(provider, &values) {
                    Ok(pair) => pair,
                    Err(err) => return s.problem(err.message(s.lang), cx),
                };
                let remember = s.settings.cloud.external.remember;
                let consent = s.settings.cloud.external.consent_given;
                // Consume one-shot consent immediately upon launch so it cannot carry over.
                s.settings.cloud.external.consent_given = false;
                s.settings.cloud.external.consent_checked = false;
                s.run_external_op(
                    ExternalOp::Configure {
                        config,
                        password,
                        remember,
                        consent,
                        update_credentials: false,
                    },
                    cx,
                );
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let checked = s.settings.cloud.external.remember;
            col()
                .gap(dp(10.))
                .flex_shrink_0()
                .when(provider == ExternalSyncProvider::GitHub, |d| {
                    d.child(paragraph(
                        s.t("desktop.extSyncNoMarketplaceOauthHint"),
                        12.,
                        p.secondary,
                    ))
                })
                .when(provider == ExternalSyncProvider::S3, |d| {
                    d.child(paragraph(
                        s.t("desktop.extSyncRegionDefaultHint"),
                        12.,
                        p.secondary,
                    ))
                })
                .child(paragraph(s.t("cloudSyncE2ee.passwordPolicy"), 12., p.muted))
                .child(
                    s.setting(
                        "desktop.extSyncRememberKey",
                        "",
                        s.switch_control(
                            "ext-sync-remember",
                            s.t("desktop.extSyncRememberKey"),
                            checked,
                            cx,
                            |s, value, _, cx| {
                                s.settings.cloud.external.remember = value;
                                cx.notify();
                            },
                        )
                        .disabled(s.settings.cloud.external.is_busy()),
                    ),
                )
                .child(paragraph(
                    s.t("desktop.extSyncRememberKeyHint"),
                    12.,
                    p.muted,
                ))
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(520., false, true);
    }

    /// Reuses `cloud_sync_external_configure` for paused, non-busy credential rotation.
    /// Never prefills target parameters or credentials; Core verifies read-only access
    /// against the same target identity while keeping sync paused.
    pub(super) fn open_external_update_credentials(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(status) = self.settings.cloud.external.status.as_ref() else {
            return;
        };
        let Some(provider) = status.provider else {
            return;
        };
        if !self.settings.cloud.external.loaded
            || self.settings.cloud.external.is_busy()
            || status.busy
            || status.enabled
        {
            return;
        }
        if self
            .desktop
            .core
            .cloud_sync_e2ee_status()
            .ok()
            .is_some_and(|s| is_official_active(Some(&s)))
        {
            self.toast(self.t("desktop.extSyncOfficialActiveHint"), true, cx);
            return;
        }
        self.settings.cloud.external.reset_dialog_flags();
        let title = self.lang.fmt(
            "desktop.extSyncUpdateCredsTitle",
            &[("provider", self.t(provider_name_key(provider)).to_string())],
        );
        let fields = provider_fields(self.lang, provider);
        self.dialog(
            crate::actions::DialogSpec::new(
                title,
                self.t("desktop.extSyncUpdateCredsDesc"),
                self.t("desktop.extSyncUpdateCredsSubmit"),
            )
            .fields(fields),
            w,
            cx,
            move |s, values, _, cx| {
                if !s.settings.cloud.external.consent_checked {
                    return s.problem(error_message(s.lang, "consent_required"), cx);
                }
                let paused_same_provider = s
                    .settings
                    .cloud
                    .external
                    .status
                    .as_ref()
                    .is_some_and(|st| st.provider == Some(provider) && !st.enabled && !st.busy);
                if !paused_same_provider || s.settings.cloud.external.is_busy() {
                    return s.problem(s.t("desktop.extSyncErrTargetMismatch"), cx);
                }
                let (config, password) = match build_external_config(provider, &values) {
                    Ok(pair) => pair,
                    Err(err) => return s.problem(err.message(s.lang), cx),
                };
                let remember = s.settings.cloud.external.remember;
                s.run_external_op(
                    ExternalOp::Configure {
                        config,
                        password,
                        remember,
                        consent: true,
                        update_credentials: true,
                    },
                    cx,
                );
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let checked = s.settings.cloud.external.remember;
            let confirmed = s.settings.cloud.external.consent_checked;
            let busy = s.settings.cloud.external.is_busy();
            col()
                .gap(dp(10.))
                .flex_shrink_0()
                .when(provider == ExternalSyncProvider::GitHub, |d| {
                    d.child(paragraph(
                        s.t("desktop.extSyncNoMarketplaceOauthHint"),
                        12.,
                        p.secondary,
                    ))
                })
                .when(provider == ExternalSyncProvider::S3, |d| {
                    d.child(paragraph(
                        s.t("desktop.extSyncRegionDefaultHint"),
                        12.,
                        p.secondary,
                    ))
                })
                .child(paragraph(s.t("cloudSyncE2ee.passwordPolicy"), 12., p.muted))
                .child(
                    s.setting(
                        "desktop.extSyncRememberKey",
                        "",
                        s.switch_control(
                            "ext-sync-remember",
                            s.t("desktop.extSyncRememberKey"),
                            checked,
                            cx,
                            |s, value, _, cx| {
                                s.settings.cloud.external.remember = value;
                                cx.notify();
                            },
                        )
                        .disabled(busy),
                    ),
                )
                .child(paragraph(
                    s.t("desktop.extSyncRememberKeyHint"),
                    12.,
                    p.muted,
                ))
                .child(
                    row()
                        .id("ext-sync-update-creds-check")
                        .p(dp(12.))
                        .gap(dp(12.))
                        .rounded(radius::inner(radius::DIALOG, 20.))
                        .when_else(
                            !busy,
                            |d| {
                                d.cursor_pointer()
                                    .hover(move |d| d.bg(p.card))
                                    .active(move |d| d.bg(p.active))
                                    .on_press(s.click(cx, |s, _, cx| {
                                        if s.settings.cloud.external.is_busy() {
                                            return;
                                        }
                                        s.settings.cloud.external.consent_checked =
                                            !s.settings.cloud.external.consent_checked;
                                        s.settings.cloud.external.consent_given =
                                            s.settings.cloud.external.consent_checked;
                                        s.dialog_options(
                                            540.,
                                            false,
                                            s.settings.cloud.external.consent_checked,
                                        );
                                        cx.notify();
                                    }))
                            },
                            |d| d.cursor_default().opacity(0.45),
                        )
                        .child(p.check(confirmed))
                        .child(
                            paragraph(s.t("desktop.extSyncUpdateCredsCheck"), 12.5, p.text)
                                .flex_1(),
                        ),
                )
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(540., false, false);
    }

    pub(super) fn open_external_unlock(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.cloud.external.is_busy() {
            return;
        }
        let show_pause = self
            .settings
            .cloud
            .external
            .status
            .as_ref()
            .is_some_and(|st| st.enabled);
        // Always default remember-key to OFF on unlock.
        self.settings.cloud.external.remember = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("desktop.extSyncUnlockTitle"),
                self.t("desktop.extSyncUnlockDesc"),
                self.t("desktop.extSyncUnlock"),
            )
            .fields(vec![
                Field::new(self.t("desktop.extSyncPassword"), "").secret(),
            ]),
            w,
            cx,
            |s, values, _, cx| {
                if s.settings.cloud.external.is_busy() {
                    return;
                }
                let Some(password) = values.into_iter().next() else {
                    return s.problem(s.t("cloudSyncE2ee.passwordPolicy"), cx);
                };
                if password.is_empty() {
                    return s.problem(s.t("cloudSyncE2ee.passwordPolicy"), cx);
                }
                let remember = s.settings.cloud.external.remember;
                s.run_external_op(ExternalOp::Unlock { password, remember }, cx);
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let ext = &s.settings.cloud.external;
            let checked = ext.remember;
            let can_pause = ext.can_request_pause();
            let pause_idle = s.t("desktop.extSyncPause");
            let pause_waiting = s.t("desktop.extSyncPausePendingShort");
            let pause_done = s.t("desktop.extSyncStatePaused");
            let pause_label = if ext.pause_pending {
                pause_waiting.clone()
            } else if ext.status.as_ref().is_some_and(|st| !st.enabled) {
                pause_done.clone()
            } else {
                pause_idle.clone()
            };
            col()
                .gap(dp(6.))
                .flex_shrink_0()
                .child(
                    s.setting(
                        "desktop.extSyncRememberKey",
                        "",
                        s.switch_control(
                            "ext-sync-remember",
                            s.t("desktop.extSyncRememberKey"),
                            checked,
                            cx,
                            |s, value, _, cx| {
                                s.settings.cloud.external.remember = value;
                                cx.notify();
                            },
                        )
                        .disabled(ext.is_busy()),
                    ),
                )
                .child(paragraph(
                    s.t("desktop.extSyncRememberKeyHint"),
                    12.,
                    p.muted,
                ))
                .when(show_pause, |d| {
                    d.child(
                        row()
                            .pt(dp(8.))
                            .min_h(dp(41.))
                            .justify_between()
                            .gap(dp(12.))
                            .child(
                                paragraph(
                                    s.t(if ext.pause_pending {
                                        "desktop.extSyncPausePending"
                                    } else if ext.status.as_ref().is_some_and(|st| !st.enabled) {
                                        "desktop.extSyncPausedToast"
                                    } else {
                                        "desktop.extSyncPauseWhileBusyDesc"
                                    }),
                                    12.,
                                    if ext.pause_pending { p.blue } else { p.muted },
                                )
                                .flex_1(),
                            )
                            .child(
                                p.morph(
                                    "ext-sync-unlock-pause-state",
                                    p.control("ext-sync-unlock-pause")
                                        .bg(p.surface)
                                        .rounded(radius::md())
                                        .when_else(
                                            can_pause,
                                            |b| {
                                                b.on_press(s.click(cx, |s, _, cx| {
                                                    s.run_external_op(
                                                        ExternalOp::SetEnabled(false),
                                                        cx,
                                                    )
                                                }))
                                            },
                                            |b| b.cursor_default().opacity(0.45),
                                        ),
                                    pause_label,
                                    p.text,
                                )
                                .leading("pause", 13., p.secondary)
                                .lock_labels([pause_idle, pause_waiting, pause_done])
                                .pad_x(12.)
                                .height(33.)
                                .busy(false),
                            ),
                    )
                })
        });
        self.dialog_dismiss_label(self.t("common.cancel"));
        self.dialog_options(500., false, true);
    }
}
