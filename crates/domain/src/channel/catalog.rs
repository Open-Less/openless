//! Authoritative provider catalog and shared-cloud/local support scope.
//!
//! This module is the single source of truth for built-in ASR, LLM, and Omni
//! provider protocol IDs, label keys, and whether an ASR provider belongs to
//! the shared cloud engine, a local runtime, or the native Apple Speech engine.

pub const OPENAI_COMPATIBLE_ASR_PROVIDER_ID: &str = "openai-compatible";
pub const ZENMUX_ASR_PROVIDER_ID: &str = "zenmux";
pub const VOLCENGINE_ASR_PROVIDER_ID: &str = "volcengine";
pub const APPLE_SPEECH_PROVIDER_ID: &str = "apple-speech";

/// Explicit Realtime transport; the existing `openai` Omni provider keeps Chat Completions.
pub const OPENAI_REALTIME_OMNI_PROVIDER_ID: &str = "openai-realtime";
pub const DASHSCOPE_REALTIME_OMNI_PROVIDER_ID: &str = "dashscope-realtime";
pub const DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID: &str = "dashscope-realtime-legacy";

type Descriptor = (&'static str, &'static str);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    // Registration order is distinct from the order shown in settings.
    Cloud(usize),
    Local,
    Experimental,
    System,
}
use Route::*;

const ASR: &[(&str, &str, Route)] = &[
    (VOLCENGINE_ASR_PROVIDER_ID, "asrVolcengine", Cloud(0)),
    ("elevenlabs", "asrElevenLabs", Cloud(1)),
    ("bailian", "asrBailian", Cloud(2)),
    ("bailian-qwen3-realtime", "asrBailianQwen3", Cloud(3)),
    ("bailian-fun-asr-flash", "asrBailianFunAsrFlash", Cloud(4)),
    ("siliconflow", "asrSiliconflow", Cloud(5)),
    ("stepfun", "asrStepfun", Cloud(6)),
    ("zhipu", "asrZhipu", Cloud(7)),
    ("minimax", "asrMinimax", Cloud(14)),
    ("groq", "asrGroq", Cloud(8)),
    ("whisper", "asrWhisper", Cloud(9)),
    ("deepseek", "deepseek", Cloud(10)),
    ("openrouter", "asrOpenrouter", Cloud(11)),
    ("orcarouter", "orcarouter", Cloud(12)),
    (ZENMUX_ASR_PROVIDER_ID, "asrZenmux", Cloud(13)),
    (
        OPENAI_COMPATIBLE_ASR_PROVIDER_ID,
        "asrOpenAiCompatible",
        Cloud(15),
    ),
    ("xiaomi-mimo-asr", "asrXiaomiMimo", Cloud(16)),
    ("iflytek", "asrIflytek", Cloud(17)),
    ("tencent-cloud", "asrTencentCloud", Cloud(18)),
    ("gemini", "asrGemini", Cloud(19)),
    ("foundry-local-whisper", "asrFoundryLocalWhisper", Local),
    ("local-whisper", "asrLocalWhisper", Local),
    ("sherpa-onnx-local", "asrSherpaOnnxLocal", Local),
    (
        "experimental-textstream",
        "asrExperimentalTextStream",
        Experimental,
    ),
    (
        "experimental-sensevoice",
        "asrExperimentalSenseVoice",
        Experimental,
    ),
    (
        "experimental-embedding-gemma",
        "asrExperimentalGemma",
        Experimental,
    ),
    ("local-qwen3-mlx", "asrLocalQwen3Mlx", Local),
    ("local-qwen3-c", "asrLocalQwen3C", Local),
    ("local-qwen3", "asrLocalQwen3", Local),
    (APPLE_SPEECH_PROVIDER_ID, "asrAppleSpeech", System),
];

/// Canonical LLM provider catalog (all entries use the shared LLM engine).
pub const LLM_PROVIDER_TYPES: &[Descriptor] = &[
    ("ark", "ark"),
    ("deepseek", "deepseek"),
    ("siliconflow", "siliconflow"),
    ("atlascloud", "atlascloud"),
    ("openai", "openai"),
    ("gemini", "gemini"),
    ("codex_oauth", "codexOAuth"),
    ("chatgpt_siwc", "chatgptSiwc"),
    ("mimo", "mimo"),
    ("cometapi", "cometapi"),
    ("openrouterFree", "openrouterFree"),
    ("requesty", "requesty"),
    ("api-route", "apiRoute"),
    ("orcarouter", "orcarouter"),
    ("alibabaCoding", "alibabaCoding"),
    ("codingPlanX", "codingPlanX"),
    ("minimax", "minimax"),
    ("stepfun", "stepfun"),
    ("opencode", "opencode"),
    ("tencentTokenHub", "tencentTokenHub"),
    ("lmstudio", "lmstudio"),
    ("custom", "customChatCompletions"),
    ("custom_responses", "customResponses"),
    ("custom_messages", "customMessages"),
];

/// Canonical Omni provider catalog (all entries use the shared Omni engine).
pub const OMNI_PROVIDER_TYPES: &[Descriptor] = &[
    ("openai", "omniOpenai"),
    (OPENAI_REALTIME_OMNI_PROVIDER_ID, "omniOpenaiRealtime"),
    (DASHSCOPE_REALTIME_OMNI_PROVIDER_ID, "omniDashscopeRealtime"),
    (
        DASHSCOPE_REALTIME_LEGACY_OMNI_PROVIDER_ID,
        "omniDashscopeRealtimeLegacy",
    ),
    ("gemini", "omniGemini"),
    ("dashscope-omni", "omniDashscope"),
    ("custom", "custom"),
];

const fn asr_descriptors() -> [Descriptor; ASR.len()] {
    let mut result = [("", ""); ASR.len()];
    let mut i = 0;
    while i < ASR.len() {
        result[i] = (ASR[i].0, ASR[i].1);
        i += 1;
    }
    result
}

const fn cloud_asr_count() -> usize {
    let mut count = 0;
    let mut i = 0;
    while i < ASR.len() {
        if let Cloud(_) = ASR[i].2 {
            count += 1;
        }
        i += 1;
    }
    count
}

const fn cloud_asr_ids() -> [&'static str; cloud_asr_count()] {
    let mut ids: [&str; cloud_asr_count()] = [""; cloud_asr_count()];
    let mut i = 0;
    while i < ASR.len() {
        if let Cloud(index) = ASR[i].2 {
            assert!(ids[index].is_empty());
            ids[index] = ASR[i].0;
        }
        i += 1;
    }
    ids
}

const fn provider_ids<const N: usize>(entries: &[Descriptor]) -> [&'static str; N] {
    assert!(N == entries.len());
    let mut ids = [""; N];
    let mut i = 0;
    while i < N {
        ids[i] = entries[i].0;
        i += 1;
    }
    ids
}

pub const ASR_PROVIDER_TYPES: &[Descriptor] = &asr_descriptors();
pub const SHARED_CLOUD_ASR_PROVIDER_TYPES: &[&str] = &cloud_asr_ids();
pub const SHARED_CLOUD_LLM_PROVIDER_TYPES: &[&str] =
    &provider_ids::<{ LLM_PROVIDER_TYPES.len() }>(LLM_PROVIDER_TYPES);
pub const SHARED_OMNI_PROVIDER_TYPES: &[&str] =
    &provider_ids::<{ OMNI_PROVIDER_TYPES.len() }>(OMNI_PROVIDER_TYPES);

fn route(id: &str) -> Option<Route> {
    match id {
        "apple-whisper" | "foundry-local" | "foundry-whisper" | "sherpa-onnx" => Some(Local),
        _ => ASR.iter().find(|entry| entry.0 == id).map(|entry| entry.2),
    }
}

pub fn is_local_asr_runtime_provider(id: &str) -> bool {
    matches!(route(id), Some(Local | Experimental))
}

pub fn is_on_device_asr(id: &str) -> bool {
    matches!(route(id), Some(Local | Experimental | System))
}

pub fn is_local_backup_asr(id: &str) -> bool {
    route(id) == Some(Local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_experimental_and_legacy_engines_have_distinct_runtime_and_backup_capabilities() {
        for id in SHARED_CLOUD_ASR_PROVIDER_TYPES {
            assert!(!is_on_device_asr(id));
        }
        assert!(is_on_device_asr(APPLE_SPEECH_PROVIDER_ID));
        assert!(!is_local_backup_asr(APPLE_SPEECH_PROVIDER_ID));
        assert!(!is_local_asr_runtime_provider(APPLE_SPEECH_PROVIDER_ID));
        assert!(is_local_asr_runtime_provider("experimental-sensevoice"));
        assert!(!is_local_backup_asr("experimental-sensevoice"));
        for id in [
            "sherpa-onnx",
            "foundry-whisper",
            "apple-whisper",
            "local-whisper",
        ] {
            assert!(is_on_device_asr(id) && is_local_backup_asr(id));
        }
        assert!(!is_on_device_asr("unknown"));
    }
}
