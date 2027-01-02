//! Offline Qwen3-ASR using the upstream sherpa-onnx 1.13.8 Rust bindings.
//! Model layout and API reference https://github.com/k2-fsa/sherpa-onnx/blob/v1.13.8/rust-api-examples/examples/qwen3_asr.rs
use super::*;
use ProviderError::{InvalidConfiguration, InvalidResponse, ServiceUnavailable};
use sherpa_onnx::{OfflineQwen3ASRModelConfig, OfflineRecognizer, OfflineRecognizerConfig};
use std::{
    sync::{OnceLock, mpsc},
    thread,
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};

/// Inject one instance per local catalog. Whisper models require a separately
/// approved whisper.cpp executable. Qwen uses the statically linked CPU engine.
pub struct SherpaEngine {
    worker: OnceLock<Result<mpsc::Sender<Decode>, ProviderError>>,
    slot: Arc<Semaphore>,
    whisper: Option<WhisperCli>,
}
impl SherpaEngine {
    pub fn new(whisper: Option<WhisperCli>) -> Self {
        Self {
            worker: OnceLock::new(),
            slot: Arc::new(Semaphore::new(1)),
            whisper,
        }
    }
}
struct Decode {
    model: SpeechModel,
    pcm: NormalizedPcm,
    language: Option<&'static str>,
    terms: String,
    result: oneshot::Sender<Result<String, ProviderError>>,
    _slot: OwnedSemaphorePermit,
}

impl SpeechEngine for SherpaEngine {
    fn check(&self, model: &SpeechModel) -> Result<(), LocalModelError> {
        match model.payload() {
            Payload::Whisper if self.whisper.is_some() => Ok(()),
            Payload::SherpaQwen if model.qwen_release() => Ok(()),
            Payload::SherpaZipformer if model.zipformer_release() => Ok(()),
            Payload::SherpaZipformer | Payload::SherpaQwen => Err(IntegrityFailure),
            Payload::Whisper | Payload::TarBz2 { .. } => Err(RuntimeUnavailable),
        }
    }

    fn transcribe(
        &self,
        model: SpeechModel,
        pcm: NormalizedPcm,
        language: Option<LanguageTag>,
        vocabulary: Vec<String>,
    ) -> BoxFuture<'_, Result<String, ProviderError>> {
        Box::pin(async move {
            match model.payload() {
                Payload::Whisper => {
                    let whisper = self.whisper.as_ref().ok_or(ProviderError::Unsupported)?;
                    return whisper.transcribe(model, pcm, language, vocabulary).await;
                }
                Payload::SherpaZipformer => return zipformer::transcribe(model, pcm).await,
                Payload::SherpaQwen if model.qwen_release() => {}
                Payload::SherpaQwen | Payload::TarBz2 { .. } => return Err(InvalidConfiguration),
            }
            if pcm.0.is_empty() {
                return Err(ProviderError::AudioInterrupted);
            }
            // Acquire asynchronously. The worker retains both the permit and
            // installation until native decoding returns after cancellation.
            let slot = self
                .slot
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| ServiceUnavailable)?;
            let tx = self.worker.get_or_init(worker).as_ref().map_err(|e| *e)?;
            let (result, receive) = oneshot::channel();
            tx.send(Decode {
                model,
                pcm,
                language: language.as_ref().and_then(model_language),
                terms: hotwords(vocabulary),
                result,
                _slot: slot,
            })
            .map_err(|_| ServiceUnavailable)?;
            receive.await.map_err(|_| ServiceUnavailable)?
        })
    }
}

fn worker() -> Result<mpsc::Sender<Decode>, ProviderError> {
    let (tx, rx) = mpsc::channel::<Decode>();
    thread::Builder::new()
        .name("openless-sherpa".into())
        .spawn(move || {
            let mut loaded = None;
            loop {
                let request = if loaded.is_none() {
                    match rx.recv() {
                        Ok(job) => job,
                        Err(_) => break,
                    }
                } else {
                    match rx.recv_timeout(Duration::from_secs(60)) {
                        Ok(job) => job,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            loaded = None;
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                };
                if !request.result.is_closed() {
                    let response = decode(&mut loaded, &request);
                    // Completion must not race an immediate remove/relocate.
                    drop(request.model);
                    let _ = request.result.send(response);
                }
            }
        })
        .map_err(|_| ServiceUnavailable)?;
    Ok(tx)
}

pub(super) fn inference_threads() -> i32 {
    thread::available_parallelism().map_or(1, |n| n.get().min(4) as i32)
}

struct Loaded {
    folder: PathBuf,
    recognizer: OfflineRecognizer,
}
impl Loaded {
    fn load(folder: &Path) -> Result<Self, ProviderError> {
        let path = |file: &str| {
            folder
                .join(file)
                .into_os_string()
                .into_string()
                .map_err(|_| InvalidConfiguration)
        };
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.qwen3_asr = OfflineQwen3ASRModelConfig {
            conv_frontend: Some(path("conv_frontend.onnx")?),
            encoder: Some(path("encoder.int8.onnx")?),
            decoder: Some(path("decoder.int8.onnx")?),
            tokenizer: Some(path("tokenizer")?),
            max_new_tokens: 192,
            ..Default::default()
        };
        config.model_config.tokens = Some(String::new());
        config.model_config.provider = Some("cpu".into());
        config.model_config.num_threads = inference_threads();
        config.model_config.debug = false;
        Ok(Self {
            folder: folder.to_owned(),
            recognizer: OfflineRecognizer::create(&config).ok_or(ServiceUnavailable)?,
        })
    }
}

fn decode(cache: &mut Option<Loaded>, request: &Decode) -> Result<String, ProviderError> {
    let root = request.model.path();
    if cache.as_ref().is_none_or(|c| c.folder != root) {
        *cache = None;
        *cache = Some(Loaded::load(root)?);
    }
    let recognizer = &cache.as_ref().ok_or(ServiceUnavailable)?.recognizer;
    let mut remaining = request.pcm.0.as_slice();
    let mut output = String::new();
    while !remaining.is_empty() {
        if request.result.is_closed() {
            return Err(ProviderError::Cancelled);
        }
        let (part, rest) = remaining.split_at(boundary(remaining));
        remaining = rest;
        let samples: Vec<f32> = part.iter().map(|v| f32::from(*v) / 32768.).collect();
        let stream = recognizer.create_stream();
        if let Some(language) = request.language {
            stream.set_option("language", language)
        }
        if !request.terms.is_empty() {
            stream.set_option("hotwords", &request.terms)
        }
        stream.accept_waveform(16000, &samples);
        recognizer.decode(&stream);
        let result = stream.get_result().ok_or(InvalidResponse)?;
        let text = result.text.trim();
        if output.ends_with(|c: char| c.is_ascii_alphanumeric() || ",.!?:;".contains(c))
            && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        {
            output.push(' ')
        }
        output.push_str(text);
    }
    if output.is_empty() {
        return Err(InvalidResponse);
    }
    Ok(output)
}

// The decoder caps its combined prompt and audio context at 512 tokens.
// Leave headroom for the system template, vocabulary and generated text.
// Split long recordings near a quiet 20 ms interval without discarding samples.
fn boundary(samples: &[i16]) -> usize {
    const RATE: usize = 16000;
    const BLOCK: usize = RATE / 50;
    if samples.len() <= 12 * RATE {
        return samples.len();
    }
    let start = 10 * RATE;
    let quiet = samples[start..12 * RATE]
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .enumerate()
        .min_by_key(|(_, frame)| frame.iter().map(|s| i64::from(*s).pow(2)).sum::<i64>())
        .map_or(0, |(index, _)| index);
    start + quiet * BLOCK + BLOCK / 2
}
fn hotwords(terms: Vec<String>) -> String {
    let mut csv = String::new();
    for word in terms {
        let word = word.trim();
        if word.is_empty()
            || word.contains([',', '<', '>'])
            || word.chars().any(char::is_control)
            || csv.len() + word.len() + usize::from(!csv.is_empty()) > 96
        {
            continue;
        }
        if !csv.is_empty() {
            csv.push(',')
        }
        csv.push_str(word);
    }
    csv
}
// Qwen accepts language names. Its default is automatic language detection.
fn model_language(tag: &LanguageTag) -> Option<&'static str> {
    Some(
        match tag.0.split('-').next()?.to_ascii_lowercase().as_str() {
            "zh" => "Chinese",
            "en" => "English",
            "yue" => "Cantonese",
            "ar" => "Arabic",
            "de" => "German",
            "fr" => "French",
            "es" => "Spanish",
            "pt" => "Portuguese",
            "id" => "Indonesian",
            "it" => "Italian",
            "ko" => "Korean",
            "ru" => "Russian",
            "th" => "Thai",
            "vi" => "Vietnamese",
            "ja" => "Japanese",
            "tr" => "Turkish",
            "hi" => "Hindi",
            "ms" => "Malay",
            "nl" => "Dutch",
            "sv" => "Swedish",
            "da" => "Danish",
            "fi" => "Finnish",
            "pl" => "Polish",
            "cs" => "Czech",
            "fil" => "Filipino",
            "fa" => "Persian",
            "el" => "Greek",
            "hu" => "Hungarian",
            "mk" => "Macedonian",
            "ro" => "Romanian",
            _ => return None,
        },
    )
}
