//! Capture-time Android accessibility text insertion using opaque target tokens.
use futures_util::future::BoxFuture;
use openless_core::{
    BackendError, BackendErrorCode, CapturedTextTarget, DictationContext, InsertOutcome,
    InsertWriteResult, NoopHostContextAdapter, SessionId, TextInserter, TextInsertionSession,
};
use std::sync::{
    atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    Arc, Mutex,
};

fn unavailable() -> BackendError {
    BackendError::new(
        BackendErrorCode::Unsupported,
        "strict captured accessibility insertion unavailable",
    )
}
fn rejected() -> BackendError {
    BackendError::new(
        BackendErrorCode::InvalidState,
        "captured insertion target changed, rejected or outcome unconfirmed",
    )
}
trait TargetBridge: Send + Sync {
    fn capture(&self) -> Result<String, BackendError>;
    fn finish(&self, token: &str, text: &str) -> Result<(), BackendError>;
    fn abort(&self, token: &str);
    fn copy_fallback(&self, _text: &str) -> Result<(), BackendError> { Err(unavailable()) }
}
struct JavaBridge;
impl JavaBridge {
    fn call(method: &str, token: Option<&str>, text: Option<&str>) -> Result<String, BackendError> {
        crate::context::reject_main_thread().map_err(|_| unavailable())?;
        crate::context::with(|env, _, loader| {
            use jni::objects::{JString, JValue};
            let class = crate::context::class(
                env,
                loader,
                "com.openless.app.mainui.capture.NativeCapturedInsertion",
            )?;
            let value = if method == "copyFallback" {
                let text = env.new_string(text.ok_or("missing fallback text")?).map_err(|_| "fallback text unavailable")?;
                env.call_static_method(class, method, "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(text.as_ref())])
            } else if let Some(token) = token {
                let jt = env
                    .new_string(token)
                    .map_err(|_| "insertion token unavailable")?;
                if let Some(text) = text {
                    let jtext = env
                        .new_string(text)
                        .map_err(|_| "insertion text unavailable")?;
                    env.call_static_method(
                        class,
                        method,
                        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                        &[JValue::Object(jt.as_ref()), JValue::Object(jtext.as_ref())],
                    )
                } else {
                    env.call_static_method(
                        class,
                        method,
                        "(Ljava/lang/String;)V",
                        &[JValue::Object(jt.as_ref())],
                    )
                }
            } else {
                env.call_static_method(class, method, "()Ljava/lang/String;", &[])
            }
            .map_err(|_| "strict insertion bridge failed")?;
            if method == "abort" {
                return Ok(String::new());
            }
            let object = value.l().map_err(|_| "invalid insertion response")?;
            let result: String = env
                .get_string(&JString::from(object))
                .map_err(|_| "invalid insertion response")?
                .into();
            Ok(result)
        })
        .map_err(|_| unavailable())
    }
}
fn valid_target_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    bytes.len() == 36
        && [8, 13, 18, 23].iter().all(|&index| bytes[index] == b'-')
        && bytes.iter().enumerate().all(|(index, byte)| {
            [8, 13, 18, 23].contains(&index) || byte.is_ascii_hexdigit()
        })
}
impl TargetBridge for JavaBridge {
    fn capture(&self) -> Result<String, BackendError> {
        let token = Self::call("capture", None, None)?;
        if !valid_target_token(&token) {
            return Err(unavailable());
        }
        Ok(token)
    }
    fn finish(&self, token: &str, text: &str) -> Result<(), BackendError> {
        let result = Self::call("finish", Some(token), Some(text))?;
        if result == "success" {
            Ok(())
        } else {
            Err(rejected())
        }
    }
    fn abort(&self, token: &str) {
        let _ = Self::call("abort", Some(token), None);
    }
    fn copy_fallback(&self, text: &str) -> Result<(), BackendError> {
        if Self::call("copyFallback", None, Some(text))? == "copied" { Ok(()) } else { Err(unavailable()) }
    }
}

pub fn make_inserter() -> Arc<dyn TextInserter> {
    Arc::new(NativeInserter {
        bridge: Arc::new(JavaBridge),
        captured: None,
    })
}
static CLEANUPS: AtomicUsize = AtomicUsize::new(0);
struct TokenLease {
    bridge: Arc<dyn TargetBridge>,
    token: String,
    runtime: Option<tokio::runtime::Handle>,
    state: AtomicU8,
    aborted: AtomicBool,
}
impl TokenLease {
    fn new(bridge: Arc<dyn TargetBridge>, token: String) -> Arc<Self> {
        Arc::new(Self {
            bridge,
            token,
            runtime: tokio::runtime::Handle::try_current().ok(),
            state: AtomicU8::new(0),
            aborted: AtomicBool::new(false),
        })
    }
    fn abort_once(&self) {
        if !self.aborted.swap(true, Ordering::AcqRel) {
            self.bridge.abort(&self.token);
        }
    }
}
impl Drop for TokenLease {
    fn drop(&mut self) {
        if self.aborted.load(Ordering::Acquire) {
            return;
        }
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        if CLEANUPS
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 64).then_some(n + 1)
            })
            .is_err()
        {
            return;
        }
        struct CleanupPermit;
        impl Drop for CleanupPermit {
            fn drop(&mut self) {
                CLEANUPS.fetch_sub(1, Ordering::AcqRel);
            }
        }
        let permit = CleanupPermit;
        let bridge = self.bridge.clone();
        let token = std::mem::take(&mut self.token);
        runtime.spawn_blocking(move || {
            let _permit = permit;
            bridge.abort(&token);
        });
    }
}
struct NativeInserter {
    bridge: Arc<dyn TargetBridge>,
    captured: Option<Mutex<Option<Result<Arc<TokenLease>, BackendError>>>>,
}
fn begin_captured(
    token: Result<Arc<TokenLease>, BackendError>,
) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
    Box::pin(async move {
        Ok(Arc::new(InsertionSession { lease: token? }) as Arc<dyn TextInsertionSession>)
    })
}
impl TextInserter for NativeInserter {
    fn defer_preparation_until_stop(&self) -> bool {
        true
    }
    fn capture_target(&self) -> Option<CapturedTextTarget> {
        let result = self
            .bridge
            .capture()
            .map(|token| TokenLease::new(self.bridge.clone(), token));
        Some(CapturedTextTarget {
            inserter: Arc::new(Self {
                bridge: self.bridge.clone(),
                captured: Some(Mutex::new(Some(result))),
            }),
            host_context: Arc::new(NoopHostContextAdapter),
        })
    }
    fn begin(
        &self,
        _session: SessionId,
        _context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let token = self
            .captured
            .as_ref()
            .ok_or_else(unavailable)
            .and_then(|captured| {
                captured
                    .lock()
                    .map_err(|_| rejected())?
                    .take()
                    .ok_or_else(rejected)
            })
            .and_then(|result| result);
        match token {
            // No target existed at capture time. Do not fail transcription or
            // recapture a later editor: explicitly return a clipboard outcome.
            Err(error) if self.captured.is_some() && error.code == BackendErrorCode::Unsupported => {
                let session = ClipboardInsertionSession { bridge: self.bridge.clone(), state: AtomicU8::new(0) };
                Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TextInsertionSession>) })
            }
            other => begin_captured(other),
        }
    }
}
struct ClipboardInsertionSession {
    bridge: Arc<dyn TargetBridge>,
    state: AtomicU8,
}
impl TextInsertionSession for ClipboardInsertionSession {
    fn supports_streaming(&self) -> bool { false }
    fn write(&self, _text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async { Err(unavailable()) })
    }
    fn copy(&self, _text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Err(unavailable()) })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        if text.is_empty() || text.encode_utf16().count() > 131072 || self.state.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Box::pin(async { Err(rejected()) });
        }
        let bridge = self.bridge.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || bridge.copy_fallback(&text)).await.map_err(|_| rejected())??;
            Ok(InsertOutcome::CopiedFallback)
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let _ = self.state.compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire);
        Box::pin(async { Ok(()) })
    }
}
struct InsertionSession {
    lease: Arc<TokenLease>,
}
impl TextInsertionSession for InsertionSession {
    fn supports_streaming(&self) -> bool {
        false
    }
    fn write(&self, _text: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        Box::pin(async { Err(unavailable()) })
    }
    fn copy(&self, _text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        Box::pin(async { Err(unavailable()) })
    }
    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let lease = self.lease.clone();
        Box::pin(async move {
            if text.is_empty()
                || lease
                    .state
                    .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                    .is_err()
            {
                return Err(rejected());
            }
            tokio::task::spawn_blocking(move || lease.bridge.finish(&lease.token, &text))
                .await
                .map_err(|_| rejected())??;
            Ok(InsertOutcome::Inserted)
        })
    }
    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        let abort = self
            .lease
            .state
            .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        let lease = self.lease.clone();
        Box::pin(async move {
            if abort {
                tokio::task::spawn_blocking(move || lease.abort_once())
                    .await
                    .map_err(|_| rejected())?;
            }
            Ok(())
        })
    }
}
#[cfg(test)]
#[path = "insertion/tests.rs"]
mod tests;
