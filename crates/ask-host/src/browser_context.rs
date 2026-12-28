use openless_core::{
    ask::{AskCancellation, AskTurnKey},
    assistant_api::AssistantContextResult,
    browser_scene::{AuthorizedBrowserReference, SceneAuthorization, BROWSER_REFERENCE_RULE},
};

pub trait BrowserReader: Send + Sync {
    fn is_current(&self) -> bool {
        true
    }
    fn has_selected_text(&self) -> bool {
        self.selected_text().is_some()
    }
    fn selected_text(&self) -> Option<String> {
        None
    }
    fn read(
        &self,
        key: AskTurnKey,
        grant: SceneAuthorization,
        cancellation: AskCancellation,
    ) -> futures_util::future::BoxFuture<'_, AssistantContextResult>;
}

pub fn consume<T>(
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
            as_of: openless_core::timestamps::now_local_text(),
        },
        None => AssistantContextResult::Unavailable {
            reason: "browserReferenceExpired".into(),
        },
    }
}
