//! Only the two pinned, verified libraries enter the process. The API table is published
//! once and stays alive until process exit, including while native decode drains on a worker.
use anyhow::{ensure, Context, Result};
use libloading::Library;
use openless_core::SherpaModelFamily;
use std::ffi::{c_char, CStr, CString};
use std::path::Path;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::sync::Arc;
use std::sync::OnceLock;

macro_rules! symbols {
    ($($name:ident ($($arg:ty),*) -> $ret:ty,)+) => {
        #[allow(non_snake_case, dead_code)]
        pub(super) struct Api {
            $(pub(super) $name: unsafe extern "C" fn($($arg),*) -> $ret,)+
            _sherpa: libloading::Library,
            _onnx: libloading::Library,
        }
        impl Api {
            pub(super) fn resolve(sherpa: libloading::Library, onnx: libloading::Library) -> anyhow::Result<Self> {
                Ok(Self {
                    $($name: unsafe { *sherpa.get(concat!(stringify!($name), "\0").as_bytes())? },)+
                    _sherpa: sherpa,
                    _onnx: onnx,
                })
            }
        }
    }
}
#[path = "ffi.rs"]
mod ffi;

static API: OnceLock<ffi::Api> = OnceLock::new();

pub(super) fn loaded() -> bool {
    API.get().is_some()
}

pub(super) fn load(dir: &Path) -> Result<()> {
    if loaded() {
        return Ok(());
    }
    fn open(path: &Path) -> Result<Library> {
        #[cfg(target_os = "windows")]
        let library = unsafe {
            use libloading::os::windows::{
                Library, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
            };
            Library::load_with_flags(
                path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .map(Into::into)
        };
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let library = unsafe {
            use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
            Library::open(Some(path), RTLD_LOCAL | RTLD_NOW).map(Into::into)
        };
        library.with_context(|| format!("Load {}", path.display()))
    }
    #[cfg(target_os = "macos")]
    let (onnx, sherpa) = ("libonnxruntime.dylib", "libsherpa-onnx-c-api.dylib");
    #[cfg(target_os = "windows")]
    let (onnx, sherpa) = ("onnxruntime.dll", "sherpa-onnx-c-api.dll");
    #[cfg(target_os = "linux")]
    let (onnx, sherpa) = ("libonnxruntime.so", "libsherpa-onnx-c-api.so");
    let onnx = open(&dir.join(onnx))?;
    let api = ffi::Api::resolve(open(&dir.join(sherpa))?, onnx)?;
    let version = unsafe { (api.SherpaOnnxGetVersionStr)() };
    ensure!(
        !version.is_null() && unsafe { CStr::from_ptr(version) }.to_bytes() == b"1.13.8",
        "Unexpected Sherpa C API version"
    );
    let _ = API.set(api);
    Ok(())
}

/// Linux GPU providers Sherpa/ONNX Runtime may accept, in priority order.
/// Only tried when a matching device/library is actually present, and every
/// failure falls back to the next entry ending at CPU.
#[cfg(target_os = "linux")]
const GPU_PROVIDER_CANDIDATES: &[&str] = &["cuda", "rocm", "openvino", "vulkan"];

/// Env override (`OPENLESS_SHERPA_PROVIDER`, e.g. "cpu"|"cuda"|"auto").
/// Returns the forced provider, or None for auto-detection.
fn forced_provider() -> Option<String> {
    let value = std::env::var("OPENLESS_SHERPA_PROVIDER").ok()?;
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() || value == "auto" {
        None
    } else {
        Some(value)
    }
}

/// Does this Linux host plausibly have the device/libraries for `provider`?
#[cfg(target_os = "linux")]
fn provider_present(provider: &str) -> bool {
    use std::path::Path as StdPath;
    let lib_dirs: &[&str] = &[
        "/usr/lib64", "/usr/lib", "/usr/lib/x86_64-linux-gnu",
        "/usr/local/lib64", "/usr/local/lib", "/opt/rocm/lib",
        "/opt/intel/openvino/lib/intel64",
    ];
    let has_lib = |names: &[&str]| lib_dirs.iter().any(|d| names.iter().any(|n| StdPath::new(d).join(n).exists()));
    match provider {
        "cuda" => {
            StdPath::new("/dev/nvidiactl").exists()
                || std::env::var_os("CUDA_PATH").is_some()
                || has_lib(&["libcuda.so", "libcudart.so"])
        }
        "rocm" => {
            StdPath::new("/dev/kfd").exists()
                || StdPath::new("/opt/rocm").exists()
                || has_lib(&["libhip.so", "libamdhip64.so"])
        }
        "openvino" => {
            StdPath::new("/dev/dri").exists()
                || std::env::var_os("INTEL_OPENVINO_DIR").is_some()
                || has_lib(&["libopenvino.so"])
        }
        "vulkan" => {
            StdPath::new("/dev/dri").exists()
                || has_lib(&["libvulkan.so.1", "libvulkan.so"])
                || StdPath::new("/usr/share/vulkan/icd.d").is_dir()
        }
        _ => false,
    }
}

/// Ordered provider attempts: forced env provider (then CPU), or probed GPU
/// providers that are present, always ending in CPU.
#[cfg(target_os = "linux")]
fn provider_attempts() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(forced) = forced_provider() {
        eprintln!("[sherpa] provider forced by OPENLESS_SHERPA_PROVIDER={forced}");
        out.push(forced);
    } else {
        for candidate in GPU_PROVIDER_CANDIDATES {
            if provider_present(candidate) {
                eprintln!("[sherpa] GPU provider candidate present: {candidate}");
                out.push((*candidate).to_string());
            } else {
                eprintln!("[sherpa] GPU provider unavailable, skipping: {candidate}");
            }
        }
    }
    if !out.iter().any(|p| p == "cpu") {
        out.push("cpu".to_string());
    }
    out
}

#[cfg(not(target_os = "linux"))]
fn provider_attempts() -> Vec<String> {
    vec![forced_provider().unwrap_or_else(|| "cpu".to_string())]
}

fn features() -> ffi::FeatureConfig {
    ffi::FeatureConfig {
        sample_rate: 16_000,
        feature_dim: 80,
    }
}

struct Paths<'a> {
    dir: &'a Path,
    values: Vec<CString>,
}
impl Paths<'_> {
    fn file(&mut self, name: &str) -> Result<*const c_char> {
        let path = self.dir.join(name);
        #[cfg(target_os = "linux")]
        ensure!(if name == "tokenizer" { path.is_dir() } else { path.is_file() },
            "Missing Sherpa model component: {}", path.display());
        let value = CString::new(path.to_str().context("Non-UTF-8 Sherpa model path")?)?;
        let ptr = value.as_ptr();
        self.values.push(value);
        Ok(ptr)
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct Transcript {
    pub(crate) text: String,
}

unsafe fn result(
    ptr: *const c_char,
    destroy: unsafe extern "C" fn(*const c_char),
) -> Option<Transcript> {
    if ptr.is_null() {
        return None;
    }
    let value = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes()).ok();
    destroy(ptr);
    value
}

pub(crate) struct OfflineRecognizer {
    api: &'static ffi::Api,
    ptr: *const ffi::OfflineRecognizer,
}
unsafe impl Send for OfflineRecognizer {}
unsafe impl Sync for OfflineRecognizer {}
impl OfflineRecognizer {
    pub(crate) fn create(family: SherpaModelFamily, dir: &Path) -> Result<Self> {
        let api = API.get().context("Sherpa engine has not been prepared")?;
        let mut paths = Paths {
            dir,
            values: Vec::new(),
        };
        let mut config = ffi::OfflineRecognizerConfig {
            feat_config: features(),
            max_active_paths: 4,
            ..Default::default()
        };
        config.lm_config.scale = 1.0;
        let model = &mut config.model_config;
        model.num_threads = 1;
        let provider_cstrs: Vec<CString> = provider_attempts()
            .into_iter()
            .map(|p| CString::new(p).expect("provider name"))
            .collect();
        model.provider = provider_cstrs[0].as_ptr();
        if family != SherpaModelFamily::Qwen3Asr {
            model.tokens = paths.file("tokens.txt")?;
        }
        match family {
            SherpaModelFamily::SenseVoice => {
                model.sense_voice.model = paths.file("model.int8.onnx")?;
                model.sense_voice.language = c"auto".as_ptr();
                model.sense_voice.use_itn = 1;
            }
            SherpaModelFamily::Paraformer => {
                model.paraformer.model = paths.file("model.int8.onnx")?
            }
            SherpaModelFamily::Whisper => {
                model.whisper.encoder = paths.file("encoder.int8.onnx")?;
                model.whisper.decoder = paths.file("decoder.int8.onnx")?;
                // Sherpa Whisper expects an empty language for detection. "auto" is not a language token.
                model.whisper.language = c"".as_ptr();
                model.whisper.task = c"transcribe".as_ptr();
            }
            SherpaModelFamily::Qwen3Asr => {
                model.qwen3_asr = ffi::OfflineQwen3ASRModelConfig {
                    conv_frontend: paths.file("conv_frontend.onnx")?,
                    encoder: paths.file("encoder.int8.onnx")?,
                    decoder: paths.file("decoder.int8.onnx")?,
                    tokenizer: paths.file("tokenizer")?,
                    max_total_len: 512,
                    max_new_tokens: 256,
                    temperature: 1e-6,
                    top_p: 0.8,
                    seed: 42,
                    ..Default::default()
                };
            }
            SherpaModelFamily::Zipformer => {
                anyhow::bail!("Zipformer requires an online recognizer")
            }
        }
        // Try each probed provider; a GPU build missing its EP fails here
        // (null) instead of crashing, so fall through to the next, ending CPU.
        let mut ptr = std::ptr::null();
        for attempt in &provider_cstrs {
            config.model_config.provider = attempt.as_ptr();
            ptr = unsafe { (api.SherpaOnnxCreateOfflineRecognizer)(&config) };
            if !ptr.is_null() {
                eprintln!("[sherpa] offline recognizer ready with provider {}", attempt.to_string_lossy());
                break;
            }
            eprintln!("[sherpa] provider {} unavailable, falling back", attempt.to_string_lossy());
        }
        ensure!(!ptr.is_null(), "Create offline Sherpa recognizer failed");
        Ok(Self { api, ptr })
    }
    pub(crate) fn create_stream(&self) -> Result<OfflineStream<'_>> {
        let ptr = unsafe { (self.api.SherpaOnnxCreateOfflineStream)(self.ptr) };
        ensure!(!ptr.is_null(), "Create offline Sherpa stream failed");
        Ok(OfflineStream { owner: self, ptr })
    }
    pub(crate) fn decode(&self, stream: &OfflineStream<'_>) {
        debug_assert_eq!(self.ptr, stream.owner.ptr);
        unsafe { (self.api.SherpaOnnxDecodeOfflineStream)(stream.owner.ptr, stream.ptr) }
    }
}
impl Drop for OfflineRecognizer {
    fn drop(&mut self) {
        unsafe { (self.api.SherpaOnnxDestroyOfflineRecognizer)(self.ptr) }
    }
}
pub(crate) struct OfflineStream<'a> {
    owner: &'a OfflineRecognizer,
    ptr: *const ffi::OfflineStream,
}
impl Drop for OfflineStream<'_> {
    fn drop(&mut self) {
        unsafe { (self.owner.api.SherpaOnnxDestroyOfflineStream)(self.ptr) }
    }
}
impl OfflineStream<'_> {
    pub(crate) fn accept_waveform(&self, rate: i32, samples: &[f32]) {
        for chunk in samples.chunks(i32::MAX as usize) {
            unsafe {
                (self.owner.api.SherpaOnnxAcceptWaveformOffline)(
                    self.ptr,
                    rate,
                    chunk.as_ptr(),
                    chunk.len() as i32,
                )
            }
        }
    }
    pub(crate) fn get_result(&self) -> Option<Transcript> {
        let api = self.owner.api;
        unsafe {
            result(
                (api.SherpaOnnxGetOfflineStreamResultAsJson)(self.ptr),
                api.SherpaOnnxDestroyOfflineStreamResultJson,
            )
        }
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub(crate) fn has_option(&self, key: &str) -> bool {
        CString::new(key).is_ok_and(|key| unsafe {
            (self.owner.api.SherpaOnnxOfflineStreamHasOption)(self.ptr, key.as_ptr()) != 0
        })
    }
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    pub(crate) fn set_option(&self, key: &str, value: &str) {
        if let (Ok(key), Ok(value)) = (CString::new(key), CString::new(value)) {
            unsafe {
                (self.owner.api.SherpaOnnxOfflineStreamSetOption)(
                    self.ptr,
                    key.as_ptr(),
                    value.as_ptr(),
                )
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod provider_tests {
    use super::*;

    #[test]
    fn provider_attempts_always_end_in_cpu() {
        let attempts = provider_attempts();
        assert_eq!(attempts.last().map(String::as_str), Some("cpu"));
        assert!(attempts.iter().all(|p| !p.is_empty()));
    }

    #[test]
    fn gpu_candidates_are_in_priority_order() {
        assert_eq!(GPU_PROVIDER_CANDIDATES, &["cuda", "rocm", "openvino", "vulkan"]);
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) use online::*;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod online {
    use super::*;
    pub(crate) struct OnlineRecognizer {
        api: &'static ffi::Api,
        ptr: *const ffi::OnlineRecognizer,
    }
    unsafe impl Send for OnlineRecognizer {}
    unsafe impl Sync for OnlineRecognizer {}
    pub(crate) struct OnlineStream {
        owner: Arc<OnlineRecognizer>,
        ptr: *const ffi::OnlineStream,
    }
    unsafe impl Send for OnlineStream {}
    impl OnlineRecognizer {
        pub(crate) fn create(dir: &Path) -> Result<Self> {
            let api = API.get().context("Sherpa engine has not been prepared")?;
            let mut paths = Paths {
                dir,
                values: Vec::new(),
            };
            let mut config = ffi::OnlineRecognizerConfig {
                feat_config: features(),
                enable_endpoint: 1,
                rule1_min_trailing_silence: 2.4,
                rule2_min_trailing_silence: 1.2,
                rule3_min_utterance_length: 20.0,
                decoding_method: c"greedy_search".as_ptr(),
                ..Default::default()
            };
            let model = &mut config.model_config;
            model.tokens = paths.file("tokens.txt")?;
            model.num_threads = std::thread::available_parallelism()
                .map(|n| n.get().clamp(1, 4) as i32)
                .unwrap_or(2);
            let provider_cstrs: Vec<CString> = provider_attempts()
                .into_iter()
                .map(|p| CString::new(p).expect("provider name"))
                .collect();
            model.provider = provider_cstrs[0].as_ptr();
            model.transducer.encoder = paths.file("encoder-epoch-99-avg-1.int8.onnx")?;
            model.transducer.decoder = paths.file("decoder-epoch-99-avg-1.onnx")?;
            model.transducer.joiner = paths.file("joiner-epoch-99-avg-1.int8.onnx")?;
            let mut ptr = std::ptr::null();
            for attempt in &provider_cstrs {
                config.model_config.provider = attempt.as_ptr();
                ptr = unsafe { (api.SherpaOnnxCreateOnlineRecognizer)(&config) };
                if !ptr.is_null() {
                    eprintln!("[sherpa] online recognizer ready with provider {}", attempt.to_string_lossy());
                    break;
                }
                eprintln!("[sherpa] provider {} unavailable, falling back", attempt.to_string_lossy());
            }
            ensure!(!ptr.is_null(), "Create online Sherpa recognizer failed");
            Ok(Self { api, ptr })
        }
        pub(crate) fn create_stream(self: &Arc<Self>) -> Result<OnlineStream> {
            let ptr = unsafe { (self.api.SherpaOnnxCreateOnlineStream)(self.ptr) };
            ensure!(!ptr.is_null(), "Create online Sherpa stream failed");
            Ok(OnlineStream {
                owner: self.clone(),
                ptr,
            })
        }
        pub(crate) fn is_ready(&self, s: &OnlineStream) -> bool {
            unsafe { (self.api.SherpaOnnxIsOnlineStreamReady)(s.owner.ptr, s.ptr) != 0 }
        }
        pub(crate) fn is_endpoint(&self, s: &OnlineStream) -> bool {
            unsafe { (self.api.SherpaOnnxOnlineStreamIsEndpoint)(s.owner.ptr, s.ptr) != 0 }
        }
        pub(crate) fn reset(&self, s: &OnlineStream) {
            unsafe { (self.api.SherpaOnnxOnlineStreamReset)(s.owner.ptr, s.ptr) }
        }
        pub(crate) fn decode(&self, s: &OnlineStream) {
            unsafe { (self.api.SherpaOnnxDecodeOnlineStream)(s.owner.ptr, s.ptr) }
        }
        pub(crate) fn get_result(&self, s: &OnlineStream) -> Option<Transcript> {
            unsafe {
                result(
                    (self.api.SherpaOnnxGetOnlineStreamResultAsJson)(s.owner.ptr, s.ptr),
                    self.api.SherpaOnnxDestroyOnlineStreamResultJson,
                )
            }
        }
    }
    impl Drop for OnlineRecognizer {
        fn drop(&mut self) {
            unsafe { (self.api.SherpaOnnxDestroyOnlineRecognizer)(self.ptr) }
        }
    }
    impl Drop for OnlineStream {
        fn drop(&mut self) {
            unsafe { (self.owner.api.SherpaOnnxDestroyOnlineStream)(self.ptr) }
        }
    }
    impl OnlineStream {
        pub(crate) fn accept_waveform(&self, rate: i32, samples: &[f32]) {
            for chunk in samples.chunks(i32::MAX as usize) {
                unsafe {
                    (self.owner.api.SherpaOnnxOnlineStreamAcceptWaveform)(
                        self.ptr,
                        rate,
                        chunk.as_ptr(),
                        chunk.len() as i32,
                    )
                }
            }
        }
        pub(crate) fn input_finished(&self) {
            unsafe { (self.owner.api.SherpaOnnxOnlineStreamInputFinished)(self.ptr) }
        }
        #[cfg(test)]
        pub(crate) fn has_option(&self, key: &str) -> bool {
            CString::new(key).is_ok_and(|key| unsafe {
                (self.owner.api.SherpaOnnxOnlineStreamHasOption)(self.ptr, key.as_ptr()) != 0
            })
        }
        #[cfg(test)]
        pub(crate) fn set_option(&self, key: &str, value: &str) {
            if let (Ok(key), Ok(value)) = (CString::new(key), CString::new(value)) {
                unsafe {
                    (self.owner.api.SherpaOnnxOnlineStreamSetOption)(
                        self.ptr,
                        key.as_ptr(),
                        value.as_ptr(),
                    )
                }
            }
        }
    }
}
