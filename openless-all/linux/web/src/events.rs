//! 后端事件 → 前端事件名。唯一的映射表：HTTP/SSE 宿主用它推送，
//! 任何新的渲染宿主也必须走这里，否则两条路径会慢慢漂。
use openless_core::{
    BackendEvent, BackendEventKind, CapsuleStyle, DictationPhase, DictationStateSnapshot,
};

// Keep the Qt shell's phase events separate from the shared React capsule contract.
pub fn capsule_payload(
    state: &DictationStateSnapshot,
    style: CapsuleStyle,
    sensitivity: f32,
) -> serde_json::Value {
    use DictationPhase::*;
    let presentation = match state.phase {
        Idle => "idle",
        Starting | Recording => "recording",
        Transcribing => "transcribing",
        Polishing | Inserting => "polishing",
        Completed => "done",
        Cancelled => "cancelled",
        Failed => "error",
    };
    let references = state
        .session_id
        .map(openless_linux_host::dictation_references::feedback)
        .unwrap_or_default();
    serde_json::json!({
        "referenceCount": references.count,
        "referenceNotice": references.notice,
        "state": presentation,
        "sessionId": state.session_id.map(|id| id.to_string()),
        "level": state.level,
        "elapsedMs": state.elapsed_ms,
        "message": state.message,
        "translation": state.translation_active,
        "warming": state.phase == Starting || (state.phase == Recording && !state.recording_ready),
        "capsuleStyle": style,
        "capsuleSensitivity": sensitivity,
    })
}

/// 后端事件 → 前端事件名 + payload。
///
/// 返回 `None` 表示这个事件前端不关心。
pub fn map_event(event: &BackendEvent) -> Option<(&'static str, serde_json::Value)> {
    Some(match &event.kind {
        BackendEventKind::DictationStateChanged(state) => (
            "dictation:state",
            serde_json::to_value(state).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::DictationJobsChanged(jobs) => (
            "dictation:jobs",
            serde_json::to_value(jobs).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::HistoryChanged(change) => (
            "history:changed",
            serde_json::to_value(change).unwrap_or(serde_json::Value::Null),
        ),
        // Match Tauri's unit payload: this is only an invalidation signal,
        // not a revision or legacy hit-count update.
        BackendEventKind::VocabularyChanged(_) => ("vocab:updated", serde_json::Value::Null),
        BackendEventKind::CredentialsChanged(status) => (
            "credentials:changed",
            serde_json::to_value(status).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::PreferencesChanged(change) => (
            "settings:changed",
            serde_json::to_value(change).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::TranscriptDelta(delta) => (
            "dictation:transcript",
            serde_json::to_value(delta).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::QaLevel(level) => (
            "qa:level",
            serde_json::to_value(level).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::QaState(state) => (
            "qa:state",
            serde_json::to_value(state).unwrap_or(serde_json::Value::Null),
        ),
        // 云同步（E2EE）：这三个事件前端 CloudSyncSection 与
        // encryptedSyncUiBridge 都在订阅，之前没映射 → 云同步界面永不刷新。
        // 选区助手：润色开始/完成/失败都走这里，宿主可以据此显示一行提示。
        BackendEventKind::SelectionStateChanged(state) => (
            "selection:state",
            serde_json::to_value(state).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::CloudSyncStateChanged(event) => (
            "cloud-sync-e2ee:state",
            serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::CloudSyncConflictDetected(event) => (
            "cloud-sync-e2ee:conflict",
            serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::CloudSyncRestoreCompleted(event) => (
            "cloud-sync-e2ee:restored",
            serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
        ),
        BackendEventKind::LocalAsrPrepareProgress(p) => {
            use openless_core::LocalAsrRuntimeKind::*;
            (
                match p.runtime {
                    Foundry => "foundry-local-asr-prepare-progress",
                    SherpaOnnx => "sherpa-onnx-asr-prepare-progress",
                    Generic => "local-asr-prepare-progress",
                },
                serde_json::json!({"phase":p.phase,"modelAlias":p.model_alias,"label":p.label,"percent":p.percent,"error":p.error}),
            )
        }
        BackendEventKind::LocalAsrDownloadProgress(p) => (
            if p.runtime == openless_core::LocalAsrRuntimeKind::SherpaOnnx {
                "sherpa-onnx-asr-download-progress"
            } else {
                "local-asr-download-progress"
            },
            serde_json::json!({"modelId":p.model_id,"file":p.file,"fileIndex":p.file_index,"fileCount":p.file_count,
                    "bytesDownloaded":p.bytes_downloaded,"bytesTotal":p.bytes_total,"phase":p.phase,"error":p.error}),
        ),
        BackendEventKind::LocalAsrEngineChanged(status) => {
            ("local-asr:engine-changed", serde_json::json!(status))
        }
        BackendEventKind::RemoteInputStatusChanged(status) => {
            ("remote-input:running", serde_json::json!(status))
        }
        BackendEventKind::RemoteInputFailed(error) => {
            ("remote-input:error", serde_json::json!(error))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary_changes_match_tauri_invalidation_contract() {
        for revision in [0, 1, u64::MAX] {
            let event = BackendEvent {
                sequence: 1,
                session_id: None,
                kind: BackendEventKind::VocabularyChanged(openless_core::VocabularyChange {
                    revision,
                }),
            };
            assert_eq!(map_event(&event), Some(("vocab:updated", serde_json::Value::Null)));
        }
    }

    #[test]
    fn local_asr_progress_keeps_tauri_names_and_payloads() {
        use openless_core::{
            LocalAsrPreparePhase, LocalAsrPrepareProgress, LocalAsrRuntimeKind as Runtime,
        };
        for (runtime, name) in [
            (Runtime::Generic, "local-asr-prepare-progress"),
            (Runtime::SherpaOnnx, "sherpa-onnx-asr-prepare-progress"),
            (Runtime::Foundry, "foundry-local-asr-prepare-progress"),
        ] {
            let event = BackendEvent {
                sequence: 1,
                session_id: None,
                kind: BackendEventKind::LocalAsrPrepareProgress(LocalAsrPrepareProgress {
                    runtime,
                    phase: LocalAsrPreparePhase::Load,
                    model_alias: "test".into(),
                    label: "Loading".into(),
                    percent: None,
                    error: None,
                }),
            };
            let (actual, payload) = map_event(&event).unwrap();
            assert_eq!(actual, name);
            assert_eq!(
                payload,
                serde_json::json!({"phase":"load","modelAlias":"test","label":"Loading","percent":null,"error":null})
            );
        }
        let event = BackendEvent {
            sequence: 2,
            session_id: None,
            kind: BackendEventKind::LocalAsrDownloadProgress(
                openless_core::LocalAsrDownloadProgress {
                    runtime: Runtime::SherpaOnnx,
                    model_id: "test".into(),
                    file: "model.onnx".into(),
                    file_index: 1,
                    file_count: 2,
                    bytes_downloaded: 3,
                    bytes_total: 4,
                    phase: openless_core::LocalAsrDownloadPhase::Cancelled,
                    error: None,
                },
            ),
        };
        let (name, payload) = map_event(&event).unwrap();
        assert_eq!(name, "sherpa-onnx-asr-download-progress");
        assert_eq!(payload["phase"], "cancelled");
        assert_eq!(payload["bytesDownloaded"], 3);
        assert!(payload.get("runtime").is_none());
    }

    #[test]
    fn capsule_reports_warming_until_first_recording_frame() {
        let mut state = DictationStateSnapshot {
            phase: DictationPhase::Starting,
            session_id: Some(openless_core::SessionId::new()),
            translation_active: true,
            ..Default::default()
        };
        let frame = capsule_payload(&state, CapsuleStyle::default(), 1.0);
        assert_eq!(frame["state"], "recording");
        assert_eq!(frame["sessionId"], state.session_id.unwrap().to_string());
        assert_eq!(frame["warming"], true);
        assert_eq!(frame["translation"], true);
        assert_eq!(frame["capsuleSensitivity"], 1.0);
        state.phase = DictationPhase::Recording;
        state.recording_ready = true;
        state.level = 0.5;
        let frame = capsule_payload(&state, CapsuleStyle::default(), 1.6);
        assert_eq!(frame["warming"], false);
        assert_eq!(frame["level"], 0.5);
        assert!((frame["capsuleSensitivity"].as_f64().unwrap() - 1.6).abs() < 1e-5);
    }
}
