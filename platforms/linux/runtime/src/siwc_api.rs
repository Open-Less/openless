use serde_json::{json, Value};

pub(crate) fn dispatch(
    host: &crate::Host,
    command: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    if !matches!(command, "siwc_status" | "siwc_models" | "siwc_action") {
        return None;
    }
    Some((|| {
        let backend = host.backend.as_ref().ok_or("Backend unavailable")?;
        let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
        let channel = crate::required_str(args, "channelId")?.to_string();
        runtime.block_on(async {
            let service = backend
                .siwc_for_channel(&channel)
                .await
                .map_err(|e| e.to_string())?;
            match command {
                "siwc_status" => {
                    let status = service.status(&channel).await.map_err(|e| e.to_string())?;
                    backend
                        .refresh_and_publish_credentials()
                        .await
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(status).map_err(|_| "siwc result invalid".into())
                }
                "siwc_models" => serde_json::to_value(
                    service
                        .list_models(&channel)
                        .await
                        .map_err(|e| e.to_string())?,
                )
                .map_err(|_| "siwc result invalid".into()),
                _ => {
                    let action = crate::required_str(args, "action")?;
                    if matches!(
                        action,
                        "sign_in" | "add_account" | "enable_usage" | "select" | "disconnect"
                    ) {
                        backend
                            .invalidate_channel_test(
                                openless_core::ChannelKind::Llm,
                                channel.clone(),
                            )
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    let value = match action {
                        "sign_in" | "add_account" | "enable_usage" => {
                            let launch = backend
                                .begin_siwc_sign_in(
                                    channel.clone(),
                                    action == "add_account",
                                    action == "enable_usage",
                                )
                                .await
                                .map_err(|e| e.to_string())?;
                            if openless_linux_host::open_external(launch.authorization_url())
                                .is_err()
                            {
                                let _ = service.cancel_sign_in(&channel).await;
                                return Err(
                                    openless_core::siwc::error("browser_failed").to_string()
                                );
                            }
                            json!({"attemptId": launch.attempt_id})
                        }
                        "cancel" => {
                            service
                                .cancel_sign_in(&channel)
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "select" => {
                            service
                                .select_account(
                                    channel.clone(),
                                    crate::required_str(args, "registrationId")?.to_string(),
                                )
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "disconnect" => serde_json::to_value(
                            service
                                .disconnect(&channel)
                                .await
                                .map_err(|e| e.to_string())?,
                        )
                        .map_err(|_| "siwc result invalid")?,
                        "acknowledge" => {
                            service
                                .acknowledge_welcome(channel.clone())
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        "retry" => {
                            service
                                .retry_usage(channel.clone())
                                .await
                                .map_err(|e| e.to_string())?;
                            Value::Null
                        }
                        _ => return Err("unknown SIWC action".into()),
                    };
                    backend
                        .refresh_and_publish_credentials()
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(value)
                }
            }
        })
    })())
}
