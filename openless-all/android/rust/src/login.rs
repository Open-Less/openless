//! Account login uses Marketplace OAuth, not the encrypted-sync handshake.
//! Core persists the secret device code before returning public authorization metadata.
use openless_core::{
    domains::{OAuthDeviceFlow, OAuthPollResult},
    OpenLessBackend,
};
use serde_json::{json, Value};
fn ticket(flow: OAuthDeviceFlow) -> Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    json!({"authorizationSessionId":flow.flow_id,"userCode":flow.user_code,"verificationUri":flow.verification_uri,
        "expiresAtEpochMillis":now.saturating_add(flow.expires_in_secs.saturating_mul(1000)),"intervalSeconds":flow.interval_secs})
}
pub async fn dispatch(b: &OpenLessBackend, command: &str, args: &Value) -> Result<Value, String> {
    let service = &b.services().marketplace;
    match command {
        "restore_native_sign_in" => Ok(service
            .resume_device_flow()
            .await
            .map_err(|e| e.to_string())?
            .map(ticket)
            .unwrap_or(Value::Null)),
        "cloud_sync_e2ee_begin_sign_in" => Ok(ticket(
            service
                .start_device_flow()
                .await
                .map_err(|e| e.to_string())?,
        )),
        "cloud_sync_e2ee_cancel_sign_in" => {
            service
                .cancel_device_flow(Some(
                    crate::required(args, "authorizationSessionId")?.into(),
                ))
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "cloud_sync_e2ee_poll_sign_in" => {
            let session = crate::required(args, "authorizationSessionId")?.to_owned();
            // Cold start has no in-memory registry. Restore from the encrypted
            // app-owned record before polling the opaque session ID.
            let pending = service
                .resume_device_flow()
                .await
                .map_err(|e| e.to_string())?;
            // The process may have died after the account commit but before
            // terminal ticket cleanup/delivery. Reconcile the real credential,
            // not a lost callback or an already-consumed device code.
            if pending.is_none()
                && service
                    .auth_status()
                    .await
                    .map_err(|e| e.to_string())?
                    .signed_in
            {
                return Ok(
                    json!({"status":"signed_in","account":{"login":b.get_preferences().marketplace_dev_login}}),
                );
            }
            let result = service
                .poll_device_flow(session)
                .await
                .map_err(|e| e.to_string())?;
            match result {
                OAuthPollResult::Authorized { login } => {
                    Ok(json!({"status":"signed_in","account":{"login":login}}))
                }
                OAuthPollResult::Pending => Ok(json!({"status":"pending","slowDown":false})),
                OAuthPollResult::SlowDown => Ok(json!({"status":"pending","slowDown":true})),
                OAuthPollResult::Error { message } if message.contains("过期") => {
                    Ok(json!({"status":"expired"}))
                }
                OAuthPollResult::Error { message }
                    if message.contains("取消") || message.contains("denied") =>
                {
                    Ok(json!({"status":"denied"}))
                }
                OAuthPollResult::Error { message } => Err(message),
            }
        }
        _ => Err("Unsupported account authorization command".into()),
    }
}
