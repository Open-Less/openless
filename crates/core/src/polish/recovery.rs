//! One recovery decision shared by all model requests for a submitted dictation.

use std::time::Duration;

use super::{
    check_document_dispatch, invoke_call_observer, llm_error_from_reqwest, LlmCallObserver,
    LLMError,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryReason {
    Connect,
    RemoveHistory,
    PlainTranslation,
    Backup,
    RetryChunk,
    Uncertain,
}

/// One submission can recover once, regardless of which layer requests it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModelRecovery(std::sync::Arc<std::sync::OnceLock<RecoveryReason>>);

impl ModelRecovery {
    pub(crate) fn for_context(context: &crate::DictationContext) -> Self {
        context.model_recovery.clone().unwrap_or_default()
    }

    pub(crate) fn claim(&self, reason: RecoveryReason) -> bool {
        self.0.set(reason).is_ok()
    }

    /// Use an approved backup for an explicit rejection or local setup
    /// failure. A missing response cannot tell us whether a POST ran.
    pub(crate) fn claim_backup(&self, error: &crate::BackendError) -> bool {
        use crate::ProviderFailure::*;
        if error.code != crate::BackendErrorCode::Provider {
            return false;
        }
        let rejected = match error.provider_failure() {
            Some(ServerError) => error.http_status() == Some(503),
            Some(
                ApiKeyMissing
                | ModelMissing
                | ModelInvalid
                | ChannelNotConfigured
                | EndpointMissing
                | EndpointInvalid
                | EndpointNotFound
                | AuthFailed
                | QuotaExhausted
                | RateLimited
                | ContextTooLarge
                | BadRequest
                | ThinkingRequired
                | RequestFormatInvalid
                | ThinkingModeInvalid
                | TokenLimitInvalid
                | ThinkingBudgetInvalid
                | ProtocolHeaderConflict
                | Unsupported,
            ) => error.http_status() != Some(408),
            _ => false,
        };
        rejected && self.claim(RecoveryReason::Backup)
    }

    fn claim_connect(&self, connect: bool, timeout: bool) -> bool {
        connect && !timeout && self.claim(RecoveryReason::Connect)
    }

    pub(crate) async fn send(
        &self,
        request: reqwest::RequestBuilder,
        observer: &Option<LlmCallObserver>,
    ) -> Result<reqwest::Response, LLMError> {
        let retry = self
            .0
            .get()
            .is_none()
            .then(|| request.try_clone())
            .flatten();
        check_document_dispatch()?;
        match request.send().await {
            Ok(response) => Ok(response),
            // A request error can mean the server accepted the POST but
            // disconnected before sending its response. Never resend it.
            Err(error) if self.claim_connect(error.is_connect(), error.is_timeout()) => {
                let Some(retry) = retry else {
                    return Err(llm_error_from_reqwest(error));
                };
                log::warn!("[llm] connection failed before dispatch, retrying once");
                tokio::time::sleep(Duration::from_millis(500)).await;
                check_document_dispatch()?;
                invoke_call_observer(
                    observer,
                    uuid::Uuid::new_v4(),
                    Default::default(),
                    crate::usage_ledger::ServiceOutcome::Failed,
                );
                retry.send().await.map_err(llm_error_from_reqwest)
            }
            Err(error) => {
                self.claim(RecoveryReason::Uncertain);
                Err(llm_error_from_reqwest(error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_rejected_model_request_can_switch_channels() {
        use crate::{BackendError, BackendErrorCode};
        for error in [
            BackendError::new(BackendErrorCode::Provider, "unknown failure"),
            BackendError::new(BackendErrorCode::Provider, "llmResponseIncomplete"),
            BackendError::new(BackendErrorCode::Provider, "llmStreamError"),
            BackendError::provider_http(408, None),
            BackendError::provider_http(500, None),
            BackendError::provider_http(502, None),
            BackendError::provider_http(504, None),
        ] {
            assert!(!ModelRecovery::default().claim_backup(&error), "{error:?}");
        }
        for status in [401, 429, 503] {
            let error = BackendError::provider_http(status, None);
            let recovery = ModelRecovery::default();
            assert!(recovery.claim_backup(&error));
            assert!(!recovery.claim_backup(&error));
            assert!(!recovery.claim_connect(true, false));
        }
    }

    #[test]
    fn only_a_definite_connect_failure_can_use_the_only_retry() {
        for connect in [false, true] {
            for timeout in [false, true] {
                let recovery = ModelRecovery::default();
                assert_eq!(
                    recovery.claim_connect(connect, timeout),
                    connect && !timeout
                );
                let spent = ModelRecovery::default();
                assert!(spent.claim(RecoveryReason::Backup));
                assert!(!spent.claim_connect(connect, timeout));
            }
        }
    }
}
