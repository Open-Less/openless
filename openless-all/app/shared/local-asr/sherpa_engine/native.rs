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
        #[allow(non_snake_case)]
        pub(super) struct Api {
            $(pub(super) $name: unsafe extern "C" fn($($arg),*) -> $ret,)+
            // Drop the C API before its ONNX dependency if symbol/version validation fails.
            _sherpa: libloading::Library,
            _onnx: libloading::Library,
        }
        impl Api {
            pub(super) fn resolve(sherpa: libloading::Library, onnx: libloading::Library) -> anyhow::Result<Self> {
                Ok(Self {
                    // Each signature and symbol name is generated from the pinned C header.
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

pub(super) fn load(dir: &Path) -> Result<()> {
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
    // Both upstream architectures use @rpath/libonnxruntime.dylib with LC_RPATH @loader_path.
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

fn features() -> ffi::FeatureConfig {
    ffi::FeatureConfig {
        sample_rate: 16_000,
        feature_dim: 80,
    }
}

// C copies config strings during Create*Recognizer. Moving a CString in this vector
// does not move its heap allocation. The vector outlives the complete constructor call.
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

// Read the upstream JSON and always release it with the paired allocator.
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
// As with upstream's Rust adapter, handles may move between workers. The runtime
// serializes calls through its offline decode permit or experimental model lock.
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
        model.provider = c"cpu".as_ptr();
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
                model.whisper.language = c"auto".as_ptr();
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
        let ptr = unsafe { (api.SherpaOnnxCreateOfflineRecognizer)(&config) };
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

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) use online::*;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod online {
    use super::*;
    pub(crate) struct OnlineRecognizer {
        api: &'static ffi::Api,
        ptr: *const ffi::OnlineRecognizer,
    }
    // SherpaOnnxRuntime serializes all operations on a recognizer, including stream destruction.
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
            model.provider = c"cpu".as_ptr();
            model.transducer.encoder = paths.file("encoder-epoch-99-avg-1.int8.onnx")?;
            model.transducer.decoder = paths.file("decoder-epoch-99-avg-1.onnx")?;
            model.transducer.joiner = paths.file("joiner-epoch-99-avg-1.int8.onnx")?;
            let ptr = unsafe { (api.SherpaOnnxCreateOnlineRecognizer)(&config) };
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
