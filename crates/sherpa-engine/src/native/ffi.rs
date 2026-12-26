// Generated from k2-fsa/sherpa-onnx v1.13.8 by scripts/generate-sherpa-bindings.py.
use std::ffi::c_char;

#[repr(C)]
#[derive(Default)]
pub(super) struct FeatureConfig {
    pub(super) sample_rate: i32,
    pub(super) feature_dim: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineTransducerModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
    pub(super) joiner: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineParaformerModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineNemoEncDecCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineWhisperModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
    pub(super) language: *const c_char,
    pub(super) task: *const c_char,
    pub(super) tail_paddings: i32,
    pub(super) enable_token_timestamps: i32,
    pub(super) enable_segment_timestamps: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineTdnnModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineSenseVoiceModelConfig {
    pub(super) model: *const c_char,
    pub(super) language: *const c_char,
    pub(super) use_itn: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineMoonshineModelConfig {
    pub(super) preprocessor: *const c_char,
    pub(super) encoder: *const c_char,
    pub(super) uncached_decoder: *const c_char,
    pub(super) cached_decoder: *const c_char,
    pub(super) merged_decoder: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineFireRedAsrModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineDolphinModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineZipformerCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineCanaryModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
    pub(super) src_lang: *const c_char,
    pub(super) tgt_lang: *const c_char,
    pub(super) use_pnc: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineWenetCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineOmnilingualAsrCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineMedAsrCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineFunASRNanoModelConfig {
    pub(super) encoder_adaptor: *const c_char,
    pub(super) llm: *const c_char,
    pub(super) embedding: *const c_char,
    pub(super) tokenizer: *const c_char,
    pub(super) system_prompt: *const c_char,
    pub(super) user_prompt: *const c_char,
    pub(super) max_new_tokens: i32,
    pub(super) temperature: f32,
    pub(super) top_p: f32,
    pub(super) seed: i32,
    pub(super) language: *const c_char,
    pub(super) itn: i32,
    pub(super) hotwords: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineFireRedAsrCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineQwen3ASRModelConfig {
    pub(super) conv_frontend: *const c_char,
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
    pub(super) tokenizer: *const c_char,
    pub(super) max_total_len: i32,
    pub(super) max_new_tokens: i32,
    pub(super) temperature: f32,
    pub(super) top_p: f32,
    pub(super) seed: i32,
    pub(super) hotwords: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineCohereTranscribeModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
    pub(super) language: *const c_char,
    pub(super) use_punct: i32,
    pub(super) use_itn: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineModelConfig {
    pub(super) transducer: OfflineTransducerModelConfig,
    pub(super) paraformer: OfflineParaformerModelConfig,
    pub(super) nemo_ctc: OfflineNemoEncDecCtcModelConfig,
    pub(super) whisper: OfflineWhisperModelConfig,
    pub(super) tdnn: OfflineTdnnModelConfig,
    pub(super) tokens: *const c_char,
    pub(super) num_threads: i32,
    pub(super) debug: i32,
    pub(super) provider: *const c_char,
    pub(super) model_type: *const c_char,
    pub(super) modeling_unit: *const c_char,
    pub(super) bpe_vocab: *const c_char,
    pub(super) telespeech_ctc: *const c_char,
    pub(super) sense_voice: OfflineSenseVoiceModelConfig,
    pub(super) moonshine: OfflineMoonshineModelConfig,
    pub(super) fire_red_asr: OfflineFireRedAsrModelConfig,
    pub(super) dolphin: OfflineDolphinModelConfig,
    pub(super) zipformer_ctc: OfflineZipformerCtcModelConfig,
    pub(super) canary: OfflineCanaryModelConfig,
    pub(super) wenet_ctc: OfflineWenetCtcModelConfig,
    pub(super) omnilingual: OfflineOmnilingualAsrCtcModelConfig,
    pub(super) medasr: OfflineMedAsrCtcModelConfig,
    pub(super) funasr_nano: OfflineFunASRNanoModelConfig,
    pub(super) fire_red_asr_ctc: OfflineFireRedAsrCtcModelConfig,
    pub(super) qwen3_asr: OfflineQwen3ASRModelConfig,
    pub(super) cohere_transcribe: OfflineCohereTranscribeModelConfig,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineLMConfig {
    pub(super) model: *const c_char,
    pub(super) scale: f32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct HomophoneReplacerConfig {
    pub(super) dict_dir: *const c_char,
    pub(super) lexicon: *const c_char,
    pub(super) rule_fsts: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OfflineRecognizerConfig {
    pub(super) feat_config: FeatureConfig,
    pub(super) model_config: OfflineModelConfig,
    pub(super) lm_config: OfflineLMConfig,
    pub(super) decoding_method: *const c_char,
    pub(super) max_active_paths: i32,
    pub(super) hotwords_file: *const c_char,
    pub(super) hotwords_score: f32,
    pub(super) rule_fsts: *const c_char,
    pub(super) rule_fars: *const c_char,
    pub(super) blank_penalty: f32,
    pub(super) hr: HomophoneReplacerConfig,
}

#[repr(C)]
pub(super) struct OfflineRecognizer {
    _opaque: [u8; 0],
}

#[repr(C)]
pub(super) struct OfflineStream {
    _opaque: [u8; 0],
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineTransducerModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
    pub(super) joiner: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineParaformerModelConfig {
    pub(super) encoder: *const c_char,
    pub(super) decoder: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineZipformer2CtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineNemoCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineToneCtcModelConfig {
    pub(super) model: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineModelConfig {
    pub(super) transducer: OnlineTransducerModelConfig,
    pub(super) paraformer: OnlineParaformerModelConfig,
    pub(super) zipformer2_ctc: OnlineZipformer2CtcModelConfig,
    pub(super) tokens: *const c_char,
    pub(super) num_threads: i32,
    pub(super) provider: *const c_char,
    pub(super) debug: i32,
    pub(super) model_type: *const c_char,
    pub(super) modeling_unit: *const c_char,
    pub(super) bpe_vocab: *const c_char,
    pub(super) tokens_buf: *const c_char,
    pub(super) tokens_buf_size: i32,
    pub(super) nemo_ctc: OnlineNemoCtcModelConfig,
    pub(super) t_one_ctc: OnlineToneCtcModelConfig,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineCtcFstDecoderConfig {
    pub(super) graph: *const c_char,
    pub(super) max_active: i32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct OnlineRecognizerConfig {
    pub(super) feat_config: FeatureConfig,
    pub(super) model_config: OnlineModelConfig,
    pub(super) decoding_method: *const c_char,
    pub(super) max_active_paths: i32,
    pub(super) enable_endpoint: i32,
    pub(super) rule1_min_trailing_silence: f32,
    pub(super) rule2_min_trailing_silence: f32,
    pub(super) rule3_min_utterance_length: f32,
    pub(super) hotwords_file: *const c_char,
    pub(super) hotwords_score: f32,
    pub(super) ctc_fst_decoder_config: OnlineCtcFstDecoderConfig,
    pub(super) rule_fsts: *const c_char,
    pub(super) rule_fars: *const c_char,
    pub(super) blank_penalty: f32,
    pub(super) hotwords_buf: *const c_char,
    pub(super) hotwords_buf_size: i32,
    pub(super) hr: HomophoneReplacerConfig,
}

#[repr(C)]
pub(super) struct OnlineRecognizer {
    _opaque: [u8; 0],
}

#[repr(C)]
pub(super) struct OnlineStream {
    _opaque: [u8; 0],
}

symbols! {
    SherpaOnnxGetVersionStr() -> *const c_char,
    SherpaOnnxCreateOfflineRecognizer(*const OfflineRecognizerConfig) -> *const OfflineRecognizer,
    SherpaOnnxDestroyOfflineRecognizer(*const OfflineRecognizer) -> (),
    SherpaOnnxCreateOfflineStream(*const OfflineRecognizer) -> *const OfflineStream,
    SherpaOnnxDestroyOfflineStream(*const OfflineStream) -> (),
    SherpaOnnxAcceptWaveformOffline(*const OfflineStream, i32, *const f32, i32) -> (),
    SherpaOnnxOfflineStreamSetOption(*const OfflineStream, *const c_char, *const c_char) -> (),
    SherpaOnnxOfflineStreamHasOption(*const OfflineStream, *const c_char) -> i32,
    SherpaOnnxDecodeOfflineStream(*const OfflineRecognizer, *const OfflineStream) -> (),
    SherpaOnnxGetOfflineStreamResultAsJson(*const OfflineStream) -> *const c_char,
    SherpaOnnxDestroyOfflineStreamResultJson(*const c_char) -> (),
    SherpaOnnxCreateOnlineRecognizer(*const OnlineRecognizerConfig) -> *const OnlineRecognizer,
    SherpaOnnxDestroyOnlineRecognizer(*const OnlineRecognizer) -> (),
    SherpaOnnxCreateOnlineStream(*const OnlineRecognizer) -> *const OnlineStream,
    SherpaOnnxDestroyOnlineStream(*const OnlineStream) -> (),
    SherpaOnnxOnlineStreamAcceptWaveform(*const OnlineStream, i32, *const f32, i32) -> (),
    SherpaOnnxIsOnlineStreamReady(*const OnlineRecognizer, *const OnlineStream) -> i32,
    SherpaOnnxDecodeOnlineStream(*const OnlineRecognizer, *const OnlineStream) -> (),
    SherpaOnnxGetOnlineStreamResultAsJson(*const OnlineRecognizer, *const OnlineStream) -> *const c_char,
    SherpaOnnxDestroyOnlineStreamResultJson(*const c_char) -> (),
    SherpaOnnxOnlineStreamReset(*const OnlineRecognizer, *const OnlineStream) -> (),
    SherpaOnnxOnlineStreamInputFinished(*const OnlineStream) -> (),
    SherpaOnnxOnlineStreamIsEndpoint(*const OnlineRecognizer, *const OnlineStream) -> i32,
    SherpaOnnxOnlineStreamSetOption(*const OnlineStream, *const c_char, *const c_char) -> (),
    SherpaOnnxOnlineStreamHasOption(*const OnlineStream, *const c_char) -> i32,
}
