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

pub(crate) fn map_selection_error(lang: Language, error: &BackendError) -> (Phase, SharedString) {
    let phase = if matches!(
        error.code,
        BackendErrorCode::Cancelled | BackendErrorCode::InvalidArgument
    ) {
        Phase::Cancelled
    } else {
        Phase::Error
    };
    let message = match error.message.as_str() {
        "selectionPolishNoSelection" | "selected text must not be empty" => {
            return (Phase::Cancelled, no_selection_message(lang));
        }
        "selectionPolishWriteUnconfirmed" => return (Phase::Error, uncertain_write_message(lang)),
        "selectionPolishAccessibilityRequired" => localized_selection_message(
            lang,
            "需要辅助功能权限才能读取和替换选区，请在系统设置中授权",
            "Accessibility permission is required to read and replace selections; grant it in System Settings.",
        ),
        "selectionPolishSecureInputBlocked" => localized_selection_message(
            lang,
            "当前处于密码框或安全输入模式，为保护隐私未读取选区",
            "Secure input or a password field is active; selection was not read.",
        ),
        "selectionPolishSelectionTooLong" => localized_selection_message(
            lang,
            "无法完整读取选区，未替换",
            "Could not read the full selection; nothing replaced.",
        ),
        "selectionPolishTargetUnavailable" => localized_selection_message(
            lang,
            "目标输入框不可用，请重新选择",
            "Target field is unavailable; select text again.",
        ),
        "selectionPolishTargetChanged" | "selectionPolishSelectionChanged" => {
            return (
                Phase::Cancelled,
                localized_selection_message(
                    lang,
                    "选区已变化，未替换",
                    "Selection changed; nothing replaced.",
                ),
            );
        }
        "selectionOriginalCopyFailed" | "selectionOriginalUnavailable" => {
            localized_selection_message(
                lang,
                "无法保护原文，已停止，未替换",
                "Could not protect the original text; nothing replaced.",
            )
        }
        "selectionResultInHistory" => localized_selection_message(
            lang,
            "无法替换原文，结果已保存在历史记录",
            "Could not replace text; the result is saved in history.",
        ),
        "transcription provider returned an empty transcript" => {
            return (Phase::Cancelled, lang.t("capsule.emptyTranscript"));
        }
        msg if msg == "selectionInputTooLarge"
            || msg.contains("llmResponseIncomplete")
            || msg.contains("context_length")
            || msg.contains("maximum context")
            || msg.contains("413") =>
        {
            return (Phase::Error, capacity_failure_message(lang));
        }
        _ if error.code == BackendErrorCode::OutcomeUnknown => {
            return (Phase::Error, uncertain_write_message(lang));
        }
        _ if error.code == BackendErrorCode::Persistence => localized_selection_message(
            lang,
            "无法保存原文，已停止，未替换",
            "Could not save the original text; nothing replaced.",
        ),
        other => lang
            .find(other)
            .unwrap_or_else(|| lang.t("capsule.selectionPolish.failed")),
    };
    (phase, message)
}

fn is_silent_cancel(error: &BackendError) -> bool {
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
        log::warn!("Selection polish failed ({:?}): {}", error.code, error.message);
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
}
