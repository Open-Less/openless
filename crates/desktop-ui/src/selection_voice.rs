use crate::ui::ToastTone;
use crate::{locale::Language, shell::Workspace};
use gpui::{Context, SharedString};
use openless_core::{
    BackendError, CapsuleState as Phase, SelectionVoiceHotkeyEdge as Edge,
    selection_preview::SelectionFailure,
};

pub(crate) use openless_core::selection_preview::is_silent_cancel;

pub(crate) fn original_recovery_message(lang: Language) -> SharedString {
    match lang.code {
        "zh-CN" => "如果有掉词，可前往 App 的历史记录获取原文。",
        "zh-TW" => "如果有漏字，可前往 App 的歷史記錄取得原文。",
        "ja" => "抜けた言葉がある場合は、アプリの履歴から原文を取得できます。",
        "ko" => "누락된 단어가 있으면 앱의 기록에서 원문을 확인할 수 있습니다.",
        "es" => "Si faltan palabras, recupera el original en el historial de la app.",
        "fr" => "Si des mots manquent, retrouvez le texte original dans l’historique de l’app.",
        "de" => "Falls Wörter fehlen, findest du das Original im Verlauf der App.",
        _ => "If any words are missing, retrieve the original from the app’s history.",
    }
    .into()
}

fn no_selection_message(lang: Language) -> SharedString {
    match lang.code {
        "zh-CN" => "未读取到选区，请选择文字后重试",
        "zh-TW" => "未讀取到選取範圍，請選取文字後重試",
        "ja" => "選択範囲を読み取れませんでした。文字を選択して再試行してください。",
        "ko" => "선택 영역을 읽지 못했습니다. 텍스트를 선택한 후 다시 시도하세요.",
        "es" => "No se pudo leer la selección. Selecciona texto y vuelve a intentarlo.",
        "fr" => "Impossible de lire la sélection. Sélectionnez du texte et réessayez.",
        "de" => "Die Auswahl konnte nicht gelesen werden. Text auswählen und erneut versuchen.",
        _ => "Could not read a selection. Select text and try again.",
    }
    .into()
}

fn uncertain_write_message(lang: Language) -> SharedString {
    match lang.code {
        "zh-CN" => "可能已写入，请先核对原输入框；原文和结果保留在历史记录",
        "zh-TW" => "可能已寫入，請先核對原輸入框；原文和結果保留在歷史記錄",
        "ja" => "入力済みの可能性があります。元の欄を確認してください。原文と結果は履歴にあります。",
        "ko" => "이미 입력되었을 수 있습니다. 원래 입력란을 확인하세요. 원문과 결과는 기록에 있습니다.",
        "es" => "Puede que el texto ya se haya insertado. Comprueba el campo original; ambos textos están en el historial.",
        "fr" => "Le texte a peut-être été inséré. Vérifiez le champ d’origine ; les deux textes sont dans l’historique.",
        "de" => "Der Text wurde möglicherweise eingefügt. Prüfe das ursprüngliche Feld; beide Texte sind im Verlauf.",
        _ => "The text may already be inserted. Check the original field first; both texts are saved in history.",
    }
    .into()
}

fn capacity_failure_message(lang: Language) -> SharedString {
    match lang.code {
        "zh-CN" => "服务无法完整处理全文，未替换；原文已保存在 App 的历史记录",
        "zh-TW" => "服務無法完整處理全文，未替換；原文已儲存在 App 的歷史記錄",
        "ja" => "全文を処理できませんでした。置換せず、原文をアプリの履歴に保存しました。",
        "ko" => "전체 텍스트를 처리할 수 없어 바꾸지 않았습니다. 원문은 앱 기록에 저장했습니다.",
        "es" => "El servicio no pudo procesar todo el texto. No se reemplazó; el original está en el historial.",
        "fr" => "Le service n’a pas pu traiter le texte entier. Aucun remplacement ; l’original est dans l’historique.",
        "de" => "Der Dienst konnte den vollständigen Text nicht verarbeiten. Nichts ersetzt; das Original ist im Verlauf.",
        _ => "The service could not process the full text. Nothing replaced; the original is saved in app history.",
    }
    .into()
}

fn localized_selection_message(lang: Language, zh: &'static str, en: &'static str) -> SharedString {
    if lang.code.starts_with("zh") { zh } else { en }.into()
}

pub(crate) fn selection_error_category(error: &BackendError) -> &'static str {
    error.selection_issue().failure.code()
}

pub(crate) fn map_selection_error(lang: Language, error: &BackendError) -> (Phase, SharedString) {
    use SelectionFailure::*;
    let issue = error.selection_issue();
    let phase = if issue.cancelled {
        Phase::Cancelled
    } else {
        Phase::Error
    };
    let message = match issue.failure {
        Provider => crate::error_map::format_provider_error(&lang, error),
        NoSelection => no_selection_message(lang),
        OutcomeUnknown => uncertain_write_message(lang),
        InputTooLarge => capacity_failure_message(lang),
        EmptyTranscript => lang.t("capsule.emptyTranscript"),
        SelectionTooLong => localized_selection_message(
            lang,
            "无法完整读取选区，未替换",
            "Could not read the full selection; nothing replaced.",
        ),
        OriginalUnavailable => localized_selection_message(
            lang,
            "无法保护原文，已停止，未替换",
            "Could not protect the original text; nothing replaced.",
        ),
        ResultInHistory => localized_selection_message(
            lang,
            "无法替换原文，结果已保存在历史记录",
            "Could not replace text; the result is saved in history.",
        ),
        Persistence => localized_selection_message(
            lang,
            "无法保存原文，已停止，未替换",
            "Could not save the original text; nothing replaced.",
        ),
        other => lang.t(&format!("qa.failures.{}", other.code())),
    };
    (phase, message)
}

impl Workspace {
    pub(crate) fn selection_edge(&mut self, edge: Edge, cx: &mut Context<Self>) {
        if !matches!(edge, Edge::Pressed { .. }) {
            return;
        }
        self.overlay.selection_inflight = self.overlay.selection_inflight.saturating_add(1);
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.polish_current_selection().await.err()) },
            |s, result, cx| {
                s.overlay.selection_inflight = s.overlay.selection_inflight.saturating_sub(1);
                match result {
                    Ok(Some(error)) if is_silent_cancel(&error) => s.dismiss_selection_notice(cx),
                    Ok(Some(error)) => s.selection_error(error, cx),
                    Ok(None) => {}
                    Err(_) => s.toast_status(s.t("common.operationFailed"), ToastTone::Error, cx),
                }
            },
        );
    }

    fn selection_error(&mut self, error: BackendError, cx: &mut Context<Self>) {
        let (phase, text) = map_selection_error(self.lang, &error);
        log::warn!(
            "Selection polish failed (category={}, code={:?}, retryable={})",
            selection_error_category(&error),
            error.code,
            error.retryable
        );
        self.selection_notice_with_phase(phase, text, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::BackendErrorCode;

    #[test]
    fn maps_accessibility_secure_input_and_outcome_unknown_errors() {
        let zh = Language::new("zh-CN");
        let en = Language::new("en");

        let (phase, msg) = map_selection_error(
            zh,
            &BackendError::new(
                BackendErrorCode::Platform,
                "selectionPolishAccessibilityRequired",
            ),
        );
        assert_eq!(phase, Phase::Error);
        assert!(msg.contains("辅助功能权限"));

        let (phase, msg) = map_selection_error(
            en,
            &BackendError::new(
                BackendErrorCode::InvalidArgument,
                "selectionPolishSecureInputBlocked",
            ),
        );
        assert_eq!(phase, Phase::Cancelled);
        assert!(msg.contains("password field"));

        let (phase, msg) = map_selection_error(
            zh,
            &BackendError::new(
                BackendErrorCode::OutcomeUnknown,
                "Linux selection write result is unknown",
            ),
        );
        assert_eq!(phase, Phase::Error);
        assert!(msg.contains("可能已写入"));

        assert!(is_silent_cancel(&BackendError::new(
            BackendErrorCode::Cancelled,
            "selection capture revoked",
        )));
    }

    #[test]
    fn never_leaks_model_output_or_raw_error_message() {
        let en = Language::new("en");
        let plan_error = BackendError::new(
            BackendErrorCode::Provider,
            "invalid EditPlan\n---model_output---\nPRIVATE_BODY sk-secret-123",
        );
        let (phase, msg) = map_selection_error(en, &plan_error);
        assert_eq!(phase, Phase::Error);
        assert_eq!(selection_error_category(&plan_error), "invalid_edit_plan");
        assert_eq!(msg, en.t("qa.failures.invalid_edit_plan"));
        assert!(!msg.contains("PRIVATE_BODY"));
        assert!(!msg.contains("sk-secret-123"));

        let raw_provider = BackendError::new(
            BackendErrorCode::Provider,
            "Authorization: Bearer super-secret-token",
        );
        let (_, msg) = map_selection_error(en, &raw_provider);
        assert_eq!(selection_error_category(&raw_provider), "request_failed");
        assert_eq!(msg, en.t("qa.failures.request_failed"));
        assert!(!msg.contains("super-secret-token"));

        let provider_hint = BackendError::new(BackendErrorCode::Provider, "raw body secret")
            .with_provider_reason("auth_failed")
            .with_http_status(401);
        let (_, msg) = map_selection_error(en, &provider_hint);
        assert_eq!(selection_error_category(&provider_hint), "provider");
        assert!(!msg.contains("raw body secret"));
    }

    #[test]
    fn result_in_history_wins_over_target_unavailable_and_empty_outputs_map() {
        let zh = Language::new("zh-CN");
        let en = Language::new("en");

        let history_error =
            BackendError::new(BackendErrorCode::InvalidState, "selectionResultInHistory")
                .target_unavailable();
        assert_eq!(
            selection_error_category(&history_error),
            "result_in_history"
        );
        let (phase_zh, msg_zh) = map_selection_error(zh, &history_error);
        let (phase_en, msg_en) = map_selection_error(en, &history_error);
        assert_eq!(phase_zh, Phase::Error);
        assert_eq!(phase_en, Phase::Error);
        assert!(msg_zh.contains("历史记录"));
        assert!(msg_en.contains("history"));
        assert_ne!(msg_en, en.t("qa.failures.target_unavailable"));

        for message in [
            "selection revision returned empty text",
            "LLM provider returned empty polish output",
            "Omni provider returned empty polish output",
        ] {
            let error = BackendError::new(BackendErrorCode::Provider, message);
            let (phase, msg) = map_selection_error(en, &error);
            assert_eq!(phase, Phase::Error);
            assert_eq!(selection_error_category(&error), "empty_output");
            assert_eq!(msg, en.t("qa.failures.empty_output"));
        }
    }

    #[test]
    fn maps_revision_and_session_failures_to_localized_keys() {
        let en = Language::new("en");
        let cases = [
            (
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "selection preview is not awaiting confirmation",
                ),
                "preview_unavailable",
                "qa.failures.preview_unavailable",
                Phase::Error,
            ),
            (
                BackendError::new(
                    BackendErrorCode::InvalidState,
                    "selection voice preview cannot be reverted",
                ),
                "cannot_revert",
                "qa.failures.cannot_revert",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::Cancelled, "selection session is stale"),
                "target_changed",
                "qa.failures.target_changed",
                Phase::Cancelled,
            ),
            (
                BackendError::new(
                    BackendErrorCode::InvalidArgument,
                    "selection voice instruction must not be empty",
                ),
                "empty_instruction",
                "qa.failures.empty_instruction",
                Phase::Cancelled,
            ),
            (
                BackendError::new(
                    BackendErrorCode::Provider,
                    "selection voice model returned empty text",
                ),
                "empty_output",
                "qa.failures.empty_output",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::Busy, "busy"),
                "busy",
                "qa.failures.busy",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::VaultLocked, "locked"),
                "vault_locked",
                "qa.failures.vault_locked",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::PermissionDenied, "denied"),
                "permission_denied",
                "qa.failures.permission_denied",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::Unsupported, "unsupported"),
                "unsupported",
                "qa.failures.unsupported",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::Cancelled, "cancelled"),
                "cancelled",
                "qa.failures.cancelled",
                Phase::Cancelled,
            ),
            (
                BackendError::new(BackendErrorCode::Platform, "platform"),
                "platform",
                "qa.failures.platform",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::InvalidArgument, "bad arg"),
                "invalid_argument",
                "qa.failures.invalid_argument",
                Phase::Cancelled,
            ),
            (
                BackendError::new(BackendErrorCode::InvalidState, "bad state"),
                "invalid_state",
                "qa.failures.invalid_state",
                Phase::Error,
            ),
            (
                BackendError::new(BackendErrorCode::Platform, "ax").target_unavailable(),
                "target_unavailable",
                "qa.failures.target_unavailable",
                Phase::Error,
            ),
        ];
        for (error, category, key, expected_phase) in cases {
            let (phase, msg) = map_selection_error(en, &error);
            assert_eq!(phase, expected_phase);
            assert_eq!(selection_error_category(&error), category);
            assert_eq!(msg, en.t(key));
        }
    }
}
