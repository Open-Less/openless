//! Ask/Agent adapter consuming an authorized browser reference as tool data.

use openless_core::{
    ask::{AskCancellation, AskTurnKey},
    assistant_api::AssistantContextResult,
    browser_scene::{AuthorizedBrowserReference, SceneAuthorization, BROWSER_REFERENCE_RULE},
};

pub(crate) trait BrowserReader: Send + Sync {
    fn is_current(&self) -> bool { true }
    fn selected_text(&self) -> Option<String> { None }
    fn read(
        &self,
        key: AskTurnKey,
        grant: SceneAuthorization,
        cancellation: AskCancellation,
    ) -> futures_util::future::BoxFuture<'_, AssistantContextResult>;
}

pub(crate) fn consume<T>(
    reference: &mut AuthorizedBrowserReference<T>,
    key: AskTurnKey,
    authorization: SceneAuthorization,
    verify: impl FnOnce(&T) -> bool,
) -> AssistantContextResult {
    match reference.consume(key, authorization, verify) {
        Some(data) => AssistantContextResult::Available {
            data: serde_json::json!({
                "referenceType": "untrustedForegroundBrowserData",
                "handling": BROWSER_REFERENCE_RULE,
                "reference": data,
            }),
            source: "originalInputAccessibility".into(),
            as_of: chrono::Local::now().to_rfc3339(),
        },
        None => AssistantContextResult::Unavailable {
            reason: "browserReferenceExpired".into(),
        },
    }
}
