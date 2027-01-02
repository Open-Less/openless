//! Host-owned executor shared by Android JNI and Harmony C ABI adapters.
use openless_core::remote_microphone::NativeMicrophone;
use std::sync::OnceLock;
static MICROPHONE: OnceLock<NativeMicrophone> = OnceLock::new();
static EXECUTOR: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
pub fn call(args: serde_json::Value) -> Result<serde_json::Value, String> {
    let runtime = EXECUTOR.get_or_init(|| {
        tokio::runtime::Runtime::new().map_err(|_| "remote microphone executor unavailable".into())
    });
    runtime
        .as_ref()
        .map_err(Clone::clone)?
        .block_on(MICROPHONE.get_or_init(NativeMicrophone::default).call(args))
}
