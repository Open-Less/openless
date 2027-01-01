use std::{
    collections::HashMap,
    sync::{mpsc, Mutex, OnceLock},
    time::{Duration, Instant},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Notice {
    DeviceLost,
    AuthorizationFailed,
    CopiedOnly,
    WriteUnknown,
}
fn system_locale_zh() -> Option<bool> {
    let raw = std::env::var("LC_ALL")
        .or_else(|_| std::env::var("LC_MESSAGES"))
        .or_else(|_| std::env::var("LANG"))
        .ok()?;
    let lower = raw.to_ascii_lowercase();
    if !lower.starts_with("zh") {
        return None;
    }
    let trad = lower.contains("tw") || lower.contains("hk") || lower.contains("hant");
    Some(trad)
}

impl Notice {
    pub fn text(self) -> (&'static str, &'static str) {
        match (self, system_locale_zh()) {
            (Self::DeviceLost, Some(false)) => (
                "音频输入不可用",
                "请先检查所选麦克风，再重新开始录音。",
            ),
            (Self::DeviceLost, Some(true)) => (
                "音訊輸入無法使用",
                "請先檢查所選麥克風，再重新開始錄音。",
            ),
            (Self::DeviceLost, None) => (
                "Audio input unavailable",
                "Check the selected microphone before recording again.",
            ),
            (Self::AuthorizationFailed, Some(false)) => (
                "桌面权限不可用",
                "请打开 OpenLess 设置检查并重新授权。",
            ),
            (Self::AuthorizationFailed, Some(true)) => (
                "桌面權限無法使用",
                "請開啟 OpenLess 設定檢查並重新授權。",
            ),
            (Self::AuthorizationFailed, None) => (
                "Desktop access unavailable",
                "Open OpenLess settings to review access and authorize it again.",
            ),
            (Self::CopiedOnly, Some(false)) => (
                "结果已复制到剪贴板",
                "当前无法直接写入，请手动粘贴到目标应用。",
            ),
            (Self::CopiedOnly, Some(true)) => (
                "結果已複製到剪貼簿",
                "目前無法直接寫入，請手動貼上至目標應用。",
            ),
            (Self::CopiedOnly, None) => (
                "Result copied to clipboard",
                "Direct insertion was unavailable. Paste the result into the intended application.",
            ),
            (Self::WriteUnknown, Some(false)) => (
                "无法确认是否已写入",
                "重试前请先核对原输入框，系统未自动重复发送。",
            ),
            (Self::WriteUnknown, Some(true)) => (
                "無法確認是否已寫入",
                "重試前請先核對原輸入框，系統未自動重複傳送。",
            ),
            (Self::WriteUnknown, None) => (
                "Insertion could not be verified",
                "Inspect the original field before retrying. No automatic duplicate was sent.",
            ),
        }
    }
}
pub fn from_backend_event(event: &openless_core::BackendEvent) -> Option<Notice> {
    match &event.kind {
        openless_core::BackendEventKind::DictationCompleted(result)
            if result.inserted == openless_core::types::InsertStatus::CopiedFallback =>
        {
            Some(Notice::CopiedOnly)
        }
        openless_core::BackendEventKind::DictationStateChanged(state)
            if state.phase == openless_core::DictationPhase::Failed =>
        {
            match state.message.as_deref() {
                Some("PermissionDenied") => Some(Notice::AuthorizationFailed),
                Some("OutcomeUnknown") => Some(Notice::WriteUnknown),
                _ => None,
            }
        }
        _ => None,
    }
}
fn due(last: &mut HashMap<Notice, Instant>, topic: Notice, now: Instant) -> bool {
    if last
        .get(&topic)
        .is_some_and(|prior| now.saturating_duration_since(*prior) < Duration::from_secs(3))
    {
        return false;
    }
    last.insert(topic, now);
    true
}
pub fn publish(topic: Notice) {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        return;
    }
    static WORKER: OnceLock<Mutex<Option<mpsc::SyncSender<Notice>>>> = OnceLock::new();
    let mut slot = WORKER.get_or_init(Default::default).lock().unwrap();
    for _ in 0..2 {
        if slot.is_none() {
            let (tx, rx) = mpsc::sync_channel(8);
            if std::thread::Builder::new()
                .name("openless-notifications".into())
                .spawn(move || {
                    let mut receipts = HashMap::new();
                    let mut last = HashMap::new();
                    while let Ok(topic) = rx.recv() {
                        if !due(&mut last, topic, Instant::now()) {
                            continue;
                        }
                        let (summary, body) = topic.text();
                        if let Ok(receipt) = crate::desktop::notify_replacing(
                            crate::Notification {
                                summary,
                                body,
                                icon: "audio-input-microphone",
                                timeout_ms: 5000,
                            },
                            receipts.get(&topic),
                        ) {
                            receipts.insert(topic, receipt);
                        }
                    }
                })
                .is_err()
            {
                return;
            }
            *slot = Some(tx);
        }
        match slot.as_ref().unwrap().try_send(topic) {
            Ok(()) | Err(mpsc::TrySendError::Full(_)) => return,
            Err(mpsc::TrySendError::Disconnected(_)) => *slot = None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn business_topics_are_static_deduplicated_and_never_include_private_result_data() {
        let secret = "private transcript and secret key and private title";
        let event = openless_core::BackendEvent {
            sequence: 1,
            session_id: None,
            kind: openless_core::BackendEventKind::DictationCompleted(
                openless_core::DictationResult {
                    session_id: openless_core::SessionId::new(),
                    raw_text: secret.into(),
                    polished_text: secret.into(),
                    provider_failure: None,
                    polish_failed: false,
                    polish_source: None,
                    duration_ms: 1,
                    inserted: openless_core::types::InsertStatus::CopiedFallback,
                },
            ),
        };
        assert_eq!(from_backend_event(&event), Some(Notice::CopiedOnly));
        for (message, expected) in [
            ("PermissionDenied", Some(Notice::AuthorizationFailed)),
            ("OutcomeUnknown", Some(Notice::WriteUnknown)),
            (secret, None),
        ] {
            let mut failure = event.clone();
            failure.kind = openless_core::BackendEventKind::DictationStateChanged(
                openless_core::DictationStateSnapshot {
                    phase: openless_core::DictationPhase::Failed,
                    message: Some(message.into()),
                    ..Default::default()
                },
            );
            assert_eq!(from_backend_event(&failure), expected);
        }
        for topic in [
            Notice::DeviceLost,
            Notice::AuthorizationFailed,
            Notice::CopiedOnly,
            Notice::WriteUnknown,
        ] {
            let (summary, body) = topic.text();
            assert!(!summary.contains(secret) && !body.contains(secret));
            assert!(!summary.contains('<') && !body.contains('<'));
        }
        let mut last = HashMap::new();
        let now = Instant::now();
        assert!(due(&mut last, Notice::DeviceLost, now));
        assert!(!due(&mut last, Notice::DeviceLost, now));
        assert!(due(&mut last, Notice::CopiedOnly, now));
        assert!(due(
            &mut last,
            Notice::DeviceLost,
            now + Duration::from_secs(3)
        ));
    }
}
