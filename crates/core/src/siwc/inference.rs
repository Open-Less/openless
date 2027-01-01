use super::*;
use crate::{
    llm_protocol::{LlmRequestFormat, StreamEvent, TextEventStream},
    polish::{LLMError, StreamingTimeouts},
};

/// A separate admission policy over the shared prompt and SSE machinery.
pub(crate) fn request_body(model: &str, messages: Vec<Value>) -> Value {
    let input: Vec<Value> = messages
        .into_iter()
        .map(|mut message| {
            if message["role"] == "system" {
                message["role"] = json!("developer");
            }
            message
        })
        .collect();
    json!({"model": model, "input": input, "stream": true, "store": false})
}
impl SiwcAccess {
    #[cfg(test)]
    pub(crate) async fn infer<F, C>(
        &self,
        body: &Value,
        timeouts: StreamingTimeouts,
        on_delta: F,
        should_cancel: C,
    ) -> Result<String, LLMError>
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        self.infer_with_usage(body, timeouts, None, on_delta, should_cancel)
            .await
            .0
    }

    pub(crate) async fn infer_with_usage<F, C>(
        &self,
        body: &Value,
        timeouts: StreamingTimeouts,
        total: Option<Duration>,
        on_delta: F,
        should_cancel: C,
    ) -> (
        Result<String, LLMError>,
        crate::usage_ledger::ReportedTokens,
    )
    where
        F: Fn(&str) + Send + Sync,
        C: Fn() -> bool + Send + Sync,
    {
        let mut reported = crate::usage_ledger::ReportedTokens::default();
        let call = async {
            let token = self.token().await.map_err(LLMError::Siwc)?;
            let url = self.endpoint();
            let started = std::time::Instant::now();
            let request = crate::net::credential_http_for_url(&url)
                .post(&url)
                .bearer_auth(token.expose_secret())
                .header("Accept", "text/event-stream")
                .json(body);
            crate::polish::check_document_dispatch()?;
            let mut response = tokio::time::timeout(timeouts.first_token, request.send())
                .await
                .map_err(|_| LLMError::Timeout)?
                .map_err(|_| LLMError::Siwc(error("network_failed")))?;
            let status = response.status().as_u16();
            let request_id = response
                .headers()
                .get("x-request-id")
                .or_else(|| response.headers().get("openai-request-id"))
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            if !(200..300).contains(&status) {
                let failure = match tokio::time::timeout(
                    timeouts.first_token.saturating_sub(started.elapsed()),
                    inference_failure(response, status, request_id.as_deref(), &mut reported),
                )
                .await
                {
                    Ok(failure) => failure,
                    Err(_) => error("network_failed"),
                };
                self.record_error(failure.clone())
                    .await
                    .map_err(LLMError::Siwc)?;
                return Err(LLMError::Siwc(failure));
            }
            let mut events =
                TextEventStream::new(LlmRequestFormat::Responses).for_siwc(request_id.clone());
            let mut text = String::new();
            while !events.done {
                let budget = if text.is_empty() {
                    timeouts.first_token.saturating_sub(started.elapsed())
                } else {
                    timeouts.idle
                };
                let chunk = tokio::time::timeout(budget, response.chunk())
                    .await
                    .map_err(|_| LLMError::Timeout)?
                    .map_err(|_| LLMError::Siwc(error("network_failed")))?;
                let Some(chunk) = chunk else {
                    break;
                };
                events.push(&chunk)?;
                loop {
                    let next = events.next();
                    reported = events.reported_tokens();
                    let event = match next {
                        Err(LLMError::Siwc(failure)) => {
                            let failure = failure.with_http_context(status, request_id.as_deref());
                            self.record_error(failure.clone())
                                .await
                                .map_err(LLMError::Siwc)?;
                            return Err(LLMError::Siwc(failure));
                        }
                        other => other?,
                    };
                    let Some(event) = event else {
                        break;
                    };
                    if should_cancel() {
                        return Err(LLMError::Siwc(error("cancelled")));
                    }
                    if let StreamEvent::Text(delta) = event {
                        text.push_str(&delta);
                        on_delta(&delta);
                    }
                }
            }
            let finished = events.finish();
            reported = events.reported_tokens();
            finished.map_err(|_| {
                LLMError::Siwc(
                    error("response_incomplete").with_http_context(status, request_id.as_deref()),
                )
            })?;
            self.check().await.map_err(LLMError::Siwc)?;
            if text.trim().is_empty() {
                return Err(LLMError::Siwc(error("empty_response")));
            }
            Ok(text)
        };
        let cancelled = async {
            while !should_cancel() {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };
        let deadline = async {
            match total {
                Some(limit) => tokio::time::sleep(limit).await,
                None => std::future::pending::<()>().await,
            }
        };
        let result = tokio::select! {
            biased;
            _ = cancelled => Err(LLMError::Siwc(error("cancelled"))),
            failure = self.cancelled() => Err(LLMError::Siwc(failure)),
            _ = deadline => Err(LLMError::Timeout),
            result = call => result,
        };
        (result, reported)
    }
}

// Match json_response's size, zeroization and diagnostic rules for inference errors.
async fn inference_failure(
    mut response: reqwest::Response,
    status: u16,
    request_id: Option<&str>,
    reported: &mut crate::usage_ledger::ReportedTokens,
) -> SiwcError {
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    loop {
        match response.chunk().await {
            Ok(Some(part)) if part.len() <= 2 * 1024 * 1024 - bytes.len() => {
                bytes.extend_from_slice(&part);
            }
            Ok(Some(_)) => return error("response_too_large"),
            Ok(None) => break,
            Err(_) => return error("network_failed"),
        }
    }
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let Some(tokens) = crate::usage_ledger::ReportedTokens::from_response(&value) {
        reported.merge_report(tokens);
    }
    let mut failure = response_error(status, &value, request_id);
    if let Some(code) = value["error"]
        .as_str()
        .and_then(|s| safe_identifier(Some(s)))
    {
        failure.code = code;
    }
    failure
}
