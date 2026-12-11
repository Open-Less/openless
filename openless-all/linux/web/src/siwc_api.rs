//! Thin Linux adapter over Core's shared SIWC RPC dispatcher, adding only
//! desktop browser launch for interactive OAuth sign-in actions.
use serde_json::{json, Value};

pub(crate) fn dispatch(host: &crate::Host, command: &str, args: &Value) -> Option<Result<Value, String>> {
    if !matches!(command, "siwc_status" | "siwc_models" | "siwc_action") {
        return None;
    }
    Some((|| {
        let backend = host.backend.as_ref().ok_or("Backend unavailable")?;
        let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
        runtime.block_on(async {
            if let Some(res) = openless_core::rpc::dispatch_siwc_common(backend, command, args).await {
                return res;
            }
            let channel = crate::required_str(args, "channelId")?.to_string();
            let action = crate::required_str(args, "action")?;
            if !matches!(action, "sign_in" | "add_account" | "enable_usage") {
                return Err("unknown SIWC action".into());
            }
            let service = backend.siwc_for_channel(&channel).await.map_err(|e| e.to_string())?;
            backend
                .invalidate_channel_test(openless_core::ChannelKind::Llm, channel.clone())
                .await
                .map_err(|e| e.to_string())?;
            let launch = backend
                .begin_siwc_sign_in(
                    channel.clone(),
                    action == "add_account",
                    action == "enable_usage",
                )
                .await
                .map_err(|e| e.to_string())?;
            if openless_linux_host::open_external(launch.authorization_url()).is_err() {
                let _ = service.cancel_sign_in(&channel).await;
                return Err(openless_core::siwc::error("browser_failed").to_string());
            }
            backend
                .refresh_and_publish_credentials()
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({"attemptId": launch.attempt_id}))
        })
    })())
}
