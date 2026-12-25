use crate::{locale::Language, shell::Workspace};
use gpui::{Context, SharedString};
use openless_core::{
    BackendError, BackendErrorCode, CapsuleState as Phase, SelectionVoiceHotkeyEdge as Edge,
};

pub(crate) fn original_recovery_message(lang: Language, original: &str) -> Option<SharedString> {
    if original.chars().count() <= 4000 {
        return None;
    }
    Some(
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
        .into(),
    )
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

enum SelectionErrorCopy {
    Locale(&'static str),
    NoSelection,
    UncertainWrite,
    Capacity,
    Localized { zh: &'static str, en: &'static str },
}

fn classify_selection_error(error: &BackendError) -> (Phase, &'static str, SelectionErrorCopy) {
    let default_phase = if matches!(
        error.code,
        BackendErrorCode::Cancelled | BackendErrorCode::InvalidArgument
    ) {
        Phase::Cancelled
    } else {
        Phase::Error
    };
    let msg = error.message.as_str();

    if msg.contains("---model_output---") || msg.contains("invalid EditPlan") {
        return (
            Phase::Error,
            "invalid_edit_plan",
            SelectionErrorCopy::Locale("qa.failures.invalid_edit_plan"),
        );
    }
    match msg {
        "selectionPolishNoSelection"
        | "selected text must not be empty"
        | "no selection is available for editing"
        | "askSelectionRequired" => (
            Phase::Cancelled,
            "no_selection",
            SelectionErrorCopy::NoSelection,
        ),
        "selectionPolishWriteUnconfirmed" => (
            Phase::Error,
            "outcome_unknown",
            SelectionErrorCopy::UncertainWrite,
        ),
        "selectionPolishAccessibilityRequired" => (
            default_phase,
            "accessibility_required",
            SelectionErrorCopy::Locale("qa.failures.accessibility_required"),
        ),
        "selectionPolishSecureInputBlocked" => (
            default_phase,
            "secure_input_blocked",
            SelectionErrorCopy::Locale("qa.failures.secure_input_blocked"),
        ),
        "selectionPolishSelectionTooLong" => (
            default_phase,
            "selection_too_long",
            SelectionErrorCopy::Localized {
                zh: "无法完整读取选区，未替换",
                en: "Could not read the full selection; nothing replaced.",
            },
        ),
        "selectionPolishTargetUnavailable" => (
            default_phase,
            "target_unavailable",
            SelectionErrorCopy::Locale("qa.failures.target_unavailable"),
        ),
        "selectionPolishTargetChanged"
        | "selectionPolishSelectionChanged"
        | "selection_edit_target_changed"
        | "selection edit target belongs to a stale Selection Voice session"
        | "selection voice preview owner is stale"
        | "selection voice session is stale"
        | "selection session is stale"
        | "selection session is no longer active" => (
            Phase::Cancelled,
            "target_changed",
            SelectionErrorCopy::Locale("qa.failures.target_changed"),
        ),
        "selection preview is not awaiting confirmation"
        | "selection source is unavailable"
        | "selection voice preview is unavailable"
        | "qa_edit_preview_unavailable"
        | "QA preview was closed" => (
            Phase::Error,
            "preview_unavailable",
            SelectionErrorCopy::Locale("qa.failures.preview_unavailable"),
        ),
        "selection voice preview cannot be reverted" | "selection session is not revertible" => (
            Phase::Error,
            "cannot_revert",
            SelectionErrorCopy::Locale("qa.failures.cannot_revert"),
        ),
        "selection voice instruction must not be empty"
        | "voice edit instruction must not be empty" => (
            Phase::Cancelled,
            "empty_instruction",
            SelectionErrorCopy::Locale("qa.failures.empty_instruction"),
        ),
        "selection voice model returned empty text"
        | "selection revision returned empty text"
        | "LLM provider returned empty polish output"
        | "Omni provider returned empty polish output"
        | "voice edit plan produced an empty preview"
        | "translation produced empty text"
        | "compose produced empty text"
        | "preview text must not be empty"
        | "llmReasoningNoText" => (
            Phase::Error,
            "empty_output",
            SelectionErrorCopy::Locale("qa.failures.empty_output"),
        ),
        "selectionOriginalCopyFailed" | "selectionOriginalUnavailable" => (
            default_phase,
            "original_unavailable",
            SelectionErrorCopy::Localized {
                zh: "无法保护原文，已停止，未替换",
                en: "Could not protect the original text; nothing replaced.",
            },
        ),
        "selectionResultInHistory" => (
            default_phase,
            "result_in_history",
            SelectionErrorCopy::Localized {
                zh: "无法替换原文，结果已保存在历史记录",
                en: "Could not replace text; the result is saved in history.",
            },
        ),
        "transcription provider returned an empty transcript" => (
            Phase::Cancelled,
            "empty_transcript",
            SelectionErrorCopy::Locale("capsule.emptyTranscript"),
        ),
        _ if error.is_target_unavailable() => (
            default_phase,
            "target_unavailable",
            SelectionErrorCopy::Locale("qa.failures.target_unavailable"),
        ),
        _ if msg == "selectionInputTooLarge"
            || msg.contains("llmResponseIncomplete")
            || msg.contains("context_length")
            || msg.contains("maximum context")
            || msg.contains("413")
            || error.http_status() == Some(413)
            || error.provider_reason() == Some("context_too_large") =>
        {
            (
                Phase::Error,
                "input_too_large",
                SelectionErrorCopy::Capacity,
            )
        }
        _ if error.code == BackendErrorCode::OutcomeUnknown => (
            Phase::Error,
            "outcome_unknown",
            SelectionErrorCopy::UncertainWrite,
        ),
        _ if error.code == BackendErrorCode::Persistence => (
            Phase::Error,
            "persistence",
            SelectionErrorCopy::Localized {
                zh: "无法保存原文，已停止，未替换",
                en: "Could not save the original text; nothing replaced.",
            },
        ),
        _ => match error.code {
            BackendErrorCode::Busy => (
                Phase::Error,
                "busy",
                SelectionErrorCopy::Locale("qa.failures.busy"),
            ),
            BackendErrorCode::VaultLocked => (
                Phase::Error,
                "vault_locked",
                SelectionErrorCopy::Locale("qa.failures.vault_locked"),
            ),
            BackendErrorCode::PermissionDenied => (
                Phase::Error,
                "permission_denied",
                SelectionErrorCopy::Locale("qa.failures.permission_denied"),
            ),
            BackendErrorCode::Unsupported => (
                Phase::Error,
                "unsupported",
                SelectionErrorCopy::Locale("qa.failures.unsupported"),
            ),
            BackendErrorCode::Cancelled => (
                Phase::Cancelled,
                "cancelled",
                SelectionErrorCopy::Locale("qa.failures.cancelled"),
            ),
            BackendErrorCode::Platform => (
                Phase::Error,
                "platform",
                SelectionErrorCopy::Locale("qa.failures.platform"),
            ),
            BackendErrorCode::InvalidArgument => (
                Phase::Cancelled,
                "invalid_argument",
                SelectionErrorCopy::Locale("qa.failures.invalid_argument"),
            ),
            BackendErrorCode::InvalidState => (
                Phase::Error,
                "invalid_state",
                SelectionErrorCopy::Locale("qa.failures.invalid_state"),
            ),
            BackendErrorCode::Provider | BackendErrorCode::Internal => (
                Phase::Error,
                "request_failed",
                SelectionErrorCopy::Locale("qa.failures.request_failed"),
            ),
            BackendErrorCode::OutcomeUnknown | BackendErrorCode::Persistence => unreachable!(),
        },
    }
}

pub(crate) fn selection_error_category(error: &BackendError) -> &'static str {
    let (_, category, _) = classify_selection_error(error);
    if category == "request_failed"
        && error.code == BackendErrorCode::Provider
        && (error.provider_reason().is_some() || error.http_status().is_some())
    {
        return "provider";
    }
    category
}

pub(crate) fn map_selection_error(lang: Language, error: &BackendError) -> (Phase, SharedString) {
    let (phase, category, copy) = classify_selection_error(error);
    if category == "request_failed"
        && error.code == BackendErrorCode::Provider
        && (error.provider_reason().is_some() || error.http_status().is_some())
    {
        return (phase, crate::error_map::format_provider_error(&lang, error));
    }
    let message = match copy {
        SelectionErrorCopy::Locale(key) => lang.t(key),
        SelectionErrorCopy::NoSelection => no_selection_message(lang),
        SelectionErrorCopy::UncertainWrite => uncertain_write_message(lang),
        SelectionErrorCopy::Capacity => capacity_failure_message(lang),
        SelectionErrorCopy::Localized { zh, en } => localized_selection_message(lang, zh, en),
    };
    (phase, message)
}

pub(crate) fn is_silent_cancel(error: &BackendError) -> bool {
    error.code == BackendErrorCode::Cancelled
        && matches!(
            error.message.as_str(),
            "selection session is no longer active"
                | "selection session cancelled"
                | "selection capture revoked"
                | "selection capture expired"
        )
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
            async move {
                let result = core
                    .services()
                    .selection
                    .begin_polish(openless_core::SelectionPolishRequest {
                        selected_text: None,
                        mode: openless_core::PolishMode::Raw,
                        instruction: None,
                    })
                    .await;
                Ok(result.err())
            },
            |s, result, cx| {
                s.overlay.selection_inflight = s.overlay.selection_inflight.saturating_sub(1);
                match result {
                    Ok(Some(error)) if error.code == BackendErrorCode::Busy => {}
                    Ok(Some(error)) if is_silent_cancel(&error) => s.dismiss_selection_notice(cx),
                    Ok(Some(error)) => s.selection_error(error, cx),
                    Ok(None) => {}
                    Err(_) => s.toast(s.t("common.operationFailed"), true, cx),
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
