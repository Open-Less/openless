use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};

pub const PROTOCOL_VERSION: u16 = 2;
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

#[cfg(feature = "ui")]
mod icons;
#[cfg(feature = "ui")]
mod layout;
#[cfg(feature = "ui")]
mod motion;
#[cfg(feature = "ui")]
pub mod pill;
#[cfg(feature = "ui")]
pub mod renderer;
#[cfg(feature = "ui")]
mod shapes;
#[cfg(feature = "ui")]
pub mod siri_gl;
#[cfg(feature = "host")]
pub mod supervisor;
#[cfg(feature = "ui")]
mod theme;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CapsulePopupState {
    #[serde(default)]
    pub reference_count: u32,
    #[serde(default)]
    pub reference_notice: Option<String>,
    #[serde(default)]
    pub reference_notice_id: Option<String>,
    #[serde(default)]
    pub reference_notice_expires_at_ms: Option<u64>,
    pub phase: String,
    pub text: String,
    pub audio_level: Option<f32>,
    pub translation_active: bool,
    pub style: String,
    #[serde(default)]
    pub warming: bool,
    #[serde(default)]
    pub operating: bool,
    #[serde(default)]
    pub inserted_chars: Option<u32>,
    #[serde(default)]
    pub selection_polish: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub qa: bool,
    #[serde(default)]
    pub translation_target: Option<String>,
    #[serde(default)]
    pub skip_auto_style: bool,
    #[serde(default)]
    pub style_pack_id: Option<String>,
    #[serde(default)]
    pub style_pack_name: Option<String>,
}

#[cfg(feature = "ui")]
pub fn reference_notice_for_paint<'a>(ctx: &egui::Context, state: &'a CapsulePopupState) -> Option<&'a str> {
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    reference_notice_for_paint_at(ctx, state, wall, std::time::Instant::now())
}
#[cfg(feature = "ui")]
fn reference_notice_for_paint_at<'a>(ctx: &egui::Context, state: &'a CapsulePopupState, wall_ms: u64, now: std::time::Instant) -> Option<&'a str> {
    let notice = state.reference_notice.as_deref()?;
    let id = state.reference_notice_id.as_deref()?;
    let expires = state.reference_notice_expires_at_ms?;
    let key = egui::Id::unique(("openless-material-notice-deadline", id));
    let deadline = ctx.data_mut(|data| data.get_temp::<std::time::Instant>(key).unwrap_or_else(|| {
        let deadline = now + std::time::Duration::from_millis(expires.saturating_sub(wall_ms).min(3000));
        data.insert_temp(key, deadline); deadline
    }));
    let remaining = deadline.checked_duration_since(now).filter(|duration| !duration.is_zero())?;
    ctx.request_repaint_after(remaining);
    Some(notice)
}

/// Localized capsule copy; `inserted` keeps the `{{count}}` placeholder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CapsuleLabels {
    pub materials: String,
    pub material_too_large: String,
    pub material_capture_failed: String,
    pub thinking: String,
    pub transcribing: String,
    pub empty_transcript: String,
    pub using: String,
    pub cancelled: String,
    pub error: String,
    pub inserted: String,
    pub translate_to: String,
    pub translating: String,
    pub asking: String,
    pub polishing: String,
    pub replaced: String,
    pub no_selection: String,
    pub polish_failed: String,
}

/// Message code hosts send when a style switch needs a language model that is
/// not set up. Must equal `OpenLessBackend::style_switch_hint_message()`.
pub const STYLE_LLM_MISSING_MESSAGE: &str = "style_llm_missing";

/// The native capsule shows `message` verbatim, so host message codes are
/// mapped here per locale (the webview maps them in `capsuleMessage.ts`).
pub fn message_text(message: Option<&str>, locale: &str) -> String {
    let message = message.unwrap_or_default();
    if message != STYLE_LLM_MISSING_MESSAGE {
        return message.to_string();
    }
    let text = if locale.starts_with("zh-TW") || locale.starts_with("zh-HK") {
        "未設定語言模型"
    } else if locale.starts_with("zh") {
        "未配置语言模型"
    } else if locale.starts_with("ja") {
        "LLM未設定"
    } else if locale.starts_with("ko") {
        "언어 모델 미설정"
    } else if locale.starts_with("de") {
        "Kein LLM"
    } else if locale.starts_with("fr") {
        "Aucun LLM"
    } else if locale.starts_with("es") {
        "Falta un LLM"
    } else {
        "No LLM set up"
    };
    text.to_string()
}

impl Default for CapsuleLabels {
    fn default() -> Self {
        Self::for_locale("en")
    }
}

impl CapsuleLabels {
    pub fn reference_label(&self, count: u32, notice: Option<&str>) -> String {
        let count = (count > 0).then(|| self.materials.replace("{{count}}", &count.to_string()));
        let notice = notice.map(|notice| if notice == "tooLarge" { self.material_too_large.as_str() } else { self.material_capture_failed.as_str() });
        match (count, notice) { (Some(count), Some(notice)) => format!("{count} · {notice}"), (Some(count), None) => count, (None, Some(notice)) => notice.into(), _ => String::new() }
    }
    pub fn for_locale(locale: &str) -> Self {
        let material_labels = if locale.starts_with("zh-TW") || locale.starts_with("zh-HK") { ["素材", "素材過大", "擷取失敗"] }
            else if locale.starts_with("zh") { ["素材", "素材过大", "采集失败"] }
            else if locale.starts_with("ja") { ["素材", "素材が大きすぎます", "取得に失敗"] }
            else if locale.starts_with("ko") { ["자료", "자료가 너무 큽니다", "수집 실패"] }
            else if locale.starts_with("de") { ["Materialien", "Material zu groß", "Erfassung fehlgeschlagen"] }
            else if locale.starts_with("fr") { ["Documents", "Document trop volumineux", "Échec de collecte"] }
            else if locale.starts_with("es") { ["Materiales", "Material demasiado grande", "Error de captura"] }
            else { ["Materials", "Material too large", "Capture failed"] };
        let labels: [&str; 11] = if locale.starts_with("zh-TW") || locale.starts_with("zh-HK") {
            [
                "thinking",
                "using",
                "已取消",
                "出錯了",
                "已插入 {{count}}",
                "翻譯為",
                "正在翻譯",
                "正在潤色…",
                "已替換",
                "未選取文字",
                "潤色失敗",
            ]
        } else if locale.starts_with("zh") {
            [
                "thinking",
                "using",
                "已取消",
                "出错了",
                "已插入 {{count}}",
                "翻译为",
                "正在翻译",
                "正在润色…",
                "已替换",
                "未选中文本",
                "润色失败",
            ]
        } else if locale.starts_with("ja") {
            [
                "thinking",
                "using",
                "キャンセルしました",
                "エラーが発生しました",
                "{{count}} 文字を入力しました",
                "翻訳先",
                "翻訳中",
                "推敲中…",
                "置き換えました",
                "テキスト未選択",
                "推敲に失敗",
            ]
        } else if locale.starts_with("ko") {
            [
                "thinking",
                "using",
                "취소됨",
                "오류 발생",
                "{{count}}자 입력됨",
                "번역 언어",
                "번역 중",
                "다듬는 중…",
                "교체됨",
                "선택된 텍스트 없음",
                "다듬기 실패",
            ]
        } else if locale.starts_with("es") {
            [
                "pensando",
                "actuando",
                "Cancelado",
                "Se ha producido un error",
                "{{count}} insertados",
                "Traducir al",
                "Traduciendo",
                "Mejorando…",
                "Reemplazado",
                "Sin texto seleccionado",
                "Error al mejorar",
            ]
        } else if locale.starts_with("fr") {
            [
                "réflexion",
                "action",
                "Annulé",
                "Une erreur s’est produite",
                "{{count}} insérés",
                "Traduire en",
                "Traduction",
                "Amélioration…",
                "Remplacé",
                "Aucun texte sélectionné",
                "Échec",
            ]
        } else if locale.starts_with("de") {
            [
                "denkt nach",
                "verwendet",
                "Abgebrochen",
                "Ein Fehler ist aufgetreten",
                "{{count}} eingefügt",
                "Übersetzen in",
                "Wird übersetzt",
                "Wird überarbeitet…",
                "Ersetzt",
                "Kein Text ausgewählt",
                "Fehlgeschlagen",
            ]
        } else {
            [
                "thinking",
                "using",
                "Cancelled",
                "Something went wrong",
                "Inserted {{count}}",
                "Translate to",
                "Translating",
                "Polishing…",
                "Replaced",
                "No text selected",
                "Polish failed",
            ]
        };
        let [thinking, using, cancelled, error, inserted, translate_to, translating, polishing, replaced, no_selection, polish_failed] =
            labels.map(String::from);
        Self {
            materials: material_labels[0].into(),
            material_too_large: material_labels[1].into(),
            material_capture_failed: material_labels[2].into(),
            thinking,
            empty_transcript: match locale {
                _ if locale.starts_with("zh") && !locale.starts_with("zh-TW") && !locale.starts_with("zh-HK") => "空稿 · 未识别到语音",
                _ if locale.starts_with("zh-TW") || locale.starts_with("zh-HK") => "空稿 · 未辨識到語音",
                _ if locale.starts_with("en") => "Empty · No speech",
                _ if locale.starts_with("de") => "Leer · Keine Sprache",
                _ if locale.starts_with("es") => "Vacío · Sin voz",
                _ if locale.starts_with("fr") => "Vide · Aucune voix",
                _ if locale.starts_with("ja") => "空の原稿・音声なし",
                _ if locale.starts_with("ko") => "빈 초안 · 음성 없음",
                _ => "Empty · No speech",
            }.into(),
            transcribing: if locale.starts_with("zh-TW") || locale.starts_with("zh-HK") { "處理中" }
                else if locale.starts_with("zh") { "处理中" }
                else if locale.starts_with("de") { "Transkription" }
                else if locale.starts_with("es") { "Transcribiendo" }
                else if locale.starts_with("fr") { "Transcription" }
                else if locale.starts_with("ja") { "文字起こし中" }
                else if locale.starts_with("ko") { "변환 중" }
                else { "Transcribing" }.into(),
            using,
            cancelled,
            error,
            inserted,
            translate_to,
            translating,
            asking: if locale.starts_with("zh") {
                "随便问"
            } else {
                "Ask anything"
            }
            .into(),
            polishing,
            replaced,
            no_selection,
            polish_failed,
        }
    }
}

#[cfg(test)]
mod material_feedback_tests {
    use super::*;
    #[cfg(feature = "ui")]
    #[test]
    fn cached_native_notice_expires_without_a_new_host_frame_or_model_event() {
        let context = egui::Context::default();
        let state = CapsulePopupState { reference_notice: Some("captureFailed".into()), reference_notice_id: Some("recording-A-notice-1".into()), reference_notice_expires_at_ms: Some(4000), ..Default::default() };
        let now = std::time::Instant::now();
        assert_eq!(reference_notice_for_paint_at(&context, &state, 1000, now), Some("captureFailed"));
        assert_eq!(reference_notice_for_paint_at(&context, &state, 3000, now + std::time::Duration::from_secs(2)), Some("captureFailed"));
        assert_eq!(reference_notice_for_paint_at(&context, &state, 4000, now + std::time::Duration::from_secs(3)), None);
        assert_eq!(reference_notice_for_paint_at(&context, &state, 900, now + std::time::Duration::from_secs(4)), None, "a repeated cached frame and wall-clock rollback must not restart expiry");
    }
    #[test]
    fn native_material_feedback_roundtrips_and_has_all_eight_locales() {
        let state = CapsulePopupState { reference_count: 3, reference_notice: Some("tooLarge".into()), phase: "recording".into(), ..Default::default() };
        let restored: CapsulePopupState = serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        assert_eq!(restored.reference_count, 3);
        assert_eq!(restored.reference_notice.as_deref(), Some("tooLarge"));
        for locale in ["zh-CN", "zh-TW", "en", "ja", "ko", "de", "fr", "es"] {
            let labels = CapsuleLabels::for_locale(locale);
            let label = labels.reference_label(restored.reference_count, restored.reference_notice.as_deref());
            assert!(!label.contains('3'), "{locale}: {label}");
            assert!(label.contains(&labels.material_too_large));
            assert!(!label.contains("tooLarge"));
            assert!(!labels.material_capture_failed.is_empty());
            assert!(labels.reference_label(0, None).is_empty());
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub session_id: String,
    pub sequence: u64,
    pub state: CapsulePopupState,
    #[serde(default)]
    pub transcript: String,
    #[serde(default)]
    pub show_transcript: bool,
    #[serde(default = "default_transcript_font_size")]
    pub transcript_font_size: f32,
    #[serde(default)]
    pub processing_count: usize,
    #[serde(default)]
    pub processing_translation: bool,
    #[serde(default)]
    pub processing_session_id: Option<String>,
    #[serde(default)]
    pub labels: CapsuleLabels,
    #[serde(default)]
    pub theme: ThemeMode,
    /// Replays the last visible frame during the exit motion.
    #[serde(default)]
    pub leaving: bool,
    /// Native virtual-desktop pixel bounds `[x, y, w, h]`.
    pub bounds: Option<[i32; 4]>,
    pub interactive: bool,
}
fn default_transcript_font_size() -> f32 {
    15.0
}

impl Frame {
    pub fn visible(&self) -> bool {
        self.state.phase != "idle"
    }
    pub fn update_transcript(&mut self, session_id: &str, text: String) -> bool {
        if self.leaving
            || self.session_id != session_id
            || !matches!(
                self.state.phase.as_str(),
                "recording" | "transcribing" | "polishing"
            )
        {
            return false;
        }
        self.transcript = text;
        true
    }
    pub fn accepts(&self, session_id: &str, sequence: u64, action: Action) -> bool {
        self.interactive
            && !self.leaving
            && (self.session_id == session_id || (action == Action::Cancel
                && matches!(self.state.phase.as_str(), "recording" | "transcribing" | "polishing")
                && self.processing_session_id.as_deref() == Some(session_id)))
            && sequence <= self.sequence
            && match action {
                Action::Confirm => self.state.phase == "recording",
                Action::Cancel => matches!(
                    self.state.phase.as_str(),
                    "recording" | "transcribing" | "polishing" | "inserting"
                ),
            }
    }
    /// Turn the last visible frame into its exit frame: no controls, no rail.
    pub fn into_leaving(mut self, sequence: u64) -> Self {
        self.leaving = true;
        self.interactive = false;
        self.sequence = self.sequence.max(sequence);
        self.transcript.clear();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Cancel,
    Confirm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    Frame { version: u16, frame: Box<Frame> },
    Shutdown { version: u16 },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiMessage {
    Ready {
        version: u16,
    },
    Action {
        version: u16,
        session_id: String,
        sequence: u64,
        action: Action,
    },
}

/// Reads one bounded JSONL message, distinguishing EOF from malformed/oversized input.
pub fn read_message<T: serde::de::DeserializeOwned>(
    reader: &mut impl BufRead,
) -> io::Result<Option<T>> {
    let mut bytes = Vec::new();
    let count = std::io::Read::take(&mut *reader, (MAX_LINE_BYTES + 1) as u64)
        .read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.len() > MAX_LINE_BYTES || bytes.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized or incomplete capsule message",
        ));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
pub fn write_message(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(message)?;
    if bytes.len() >= MAX_LINE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized capsule message",
        ));
    }
    writer.write_all(&bytes)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[cfg(feature = "ui")]
pub fn run_pass(
    ctx: &egui::Context,
    input: egui::RawInput,
    mut draw: impl FnMut(&mut egui::Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, |ui| draw(ui));
    output.textures_delta.clear();
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_hint_token_maps_per_locale_and_other_text_passes_through() {
        let map = message_text;
        let token = Some(STYLE_LLM_MISSING_MESSAGE);
        assert_eq!(map(token, "zh-CN"), "未配置语言模型");
        assert_eq!(map(token, "zh-HK"), "未設定語言模型");
        assert_eq!(map(token, "ja"), "LLM未設定");
        assert_eq!(map(token, "ko"), "언어 모델 미설정");
        assert_eq!(map(token, "es"), "Falta un LLM");
        assert_eq!(map(token, "fr"), "Aucun LLM");
        assert_eq!(map(token, "de"), "Kein LLM");
        assert_eq!(map(token, "en"), "No LLM set up");
        assert_eq!(map(Some("已切换：正式"), "en"), "已切换：正式");
        assert_eq!(map(None, "en"), "");
    }
    fn frame() -> Frame {
        Frame {
            session_id: "new".into(),
            sequence: 42,
            state: CapsulePopupState {
                phase: "recording".into(),
                ..Default::default()
            },
            transcript: String::new(),
            show_transcript: true,
            transcript_font_size: 15.0,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            labels: Default::default(),
            theme: ThemeMode::System,
            leaving: false,
            bounds: None,
            interactive: true,
        }
    }
    #[test]
    fn delayed_buttons_cannot_cancel_a_new_session_or_a_completed_session() {
        let mut frame = frame();
        assert!(frame.accepts("new", 42, Action::Cancel));
        assert!(!frame.accepts("old", 42, Action::Cancel));
        assert!(frame.accepts("new", 41, Action::Cancel));
        assert!(!frame.accepts("new", 43, Action::Cancel));
        frame.state.phase = "transcribing".into();
        assert!(!frame.accepts("new", 42, Action::Confirm));
        frame.state.phase = "completed".into();
        assert!(!frame.accepts("new", 42, Action::Cancel));
    }

    #[test]
    fn background_cancel_only_accepts_the_displayed_job_without_cancelling_capture() {
        let mut recording = frame();
        recording.processing_count = 1;
        recording.processing_session_id = Some("background-a".into());
        assert!(recording.accepts("background-a", 42, Action::Cancel));
        assert!(!recording.accepts("background-a", 42, Action::Confirm));
        assert!(recording.accepts("new", 42, Action::Cancel));
        for phase in ["transcribing", "polishing"] {
            recording.state.phase = phase.into();
            assert!(recording.accepts("new", 42, Action::Cancel));
            assert!(recording.accepts("background-a", 42, Action::Cancel));
            assert!(!recording.accepts("background-a", 42, Action::Confirm));
            assert!(!recording.accepts("unknown", 42, Action::Cancel));
        }
        recording.processing_session_id = Some("background-b".into());
        assert!(!recording.accepts("background-a", 42, Action::Cancel));
        recording.state.phase = "completed".into();
        assert!(!recording.accepts("background-b", 42, Action::Cancel));
    }
    #[test]
    fn transcript_updates_without_volume_frames_but_never_crosses_sessions_or_terminal_states() {
        let mut frame = frame();
        frame.state.phase = "transcribing".into();
        assert!(frame.update_transcript("new", "latest text".into()));
        assert!(!frame.update_transcript("old", "stale text".into()));
        assert_eq!(frame.transcript, "latest text");
        frame.state.phase = "completed".into();
        assert!(!frame.update_transcript("new", "late text".into()));
        assert_eq!(frame.transcript, "latest text");
    }
    #[test]
    fn a_leaving_frame_keeps_its_look_but_drops_controls_rail_and_late_text() {
        let mut leaving = frame();
        leaving.transcript = "spoken".into();
        let mut leaving = leaving.into_leaving(50);
        assert!(leaving.visible() && leaving.leaving && !leaving.interactive);
        assert_eq!((leaving.sequence, leaving.transcript.as_str()), (50, ""));
        assert!(!leaving.accepts("new", 42, Action::Cancel));
        assert!(!leaving.update_transcript("new", "late".into()));
        assert_eq!(frame().into_leaving(7).sequence, 42);
    }
    #[test]
    fn v1_frames_without_new_fields_still_parse_with_safe_defaults() {
        let frame: Frame = serde_json::from_str(
            r#"{"session_id":"s","sequence":1,"state":{"phase":"recording","text":"","audio_level":0.2,"translation_active":false,"style":"classic"},"bounds":null,"interactive":true}"#,
        )
        .unwrap();
        assert!(!frame.leaving && !frame.state.warming && !frame.show_transcript);
        assert_eq!(frame.theme, ThemeMode::System);
        assert_eq!(frame.labels, CapsuleLabels::for_locale("en"));
    }
    #[test]
    fn jsonl_rejects_oversized_or_unterminated_frames() {
        assert!(
            read_message::<HostMessage>(&mut io::Cursor::new(vec![b'x'; MAX_LINE_BYTES + 2]))
                .is_err()
        );
        assert!(read_message::<HostMessage>(&mut io::Cursor::new(b"{}".to_vec())).is_err());
        assert!(
            read_message::<HostMessage>(&mut io::Cursor::new(Vec::<u8>::new()))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn labels_match_the_webview_i18n_sources() {
        fn value(block: &str, key: &str) -> String {
            let start = block
                .find(&format!("\n    {key}:"))
                .or_else(|| block.find(&format!("\n      {key}:")))
                .unwrap_or_else(|| panic!("missing capsule.{key}"));
            let rest = &block[start..];
            let quote = rest.find('\'').unwrap() + 1;
            let end = quote + rest[quote..].find("',").unwrap();
            rest[quote..end].to_string()
        }
        for (file, locale) in [
            ("en", "en"),
            ("zh-CN", "zh-CN"),
            ("zh-TW", "zh-TW"),
            ("ja", "ja"),
            ("ko", "ko"),
            ("es", "es"),
            ("fr", "fr"),
            ("de", "de"),
        ] {
            let path = format!("{}/../../src/i18n/{file}.ts", env!("CARGO_MANIFEST_DIR"));
            let source = std::fs::read_to_string(&path).unwrap();
            let start = source.find("\n  capsule: {").expect("capsule block");
            let block = &source[start..start + source[start..].find("\n  },").unwrap()];
            let labels = CapsuleLabels::for_locale(locale);
            for (key, actual) in [
                ("thinking", &labels.thinking),
                ("transcribing", &labels.transcribing),
                ("emptyTranscript", &labels.empty_transcript),
                ("using", &labels.using),
                ("cancelled", &labels.cancelled),
                ("error", &labels.error),
                ("inserted", &labels.inserted),
                ("translateTo", &labels.translate_to),
                ("translating", &labels.translating),
                ("polishing", &labels.polishing),
                ("replaced", &labels.replaced),
                ("noSelection", &labels.no_selection),
                ("failed", &labels.polish_failed),
            ] {
                assert_eq!(&value(block, key), actual, "{file}: capsule.{key}");
            }
        }
    }
}
