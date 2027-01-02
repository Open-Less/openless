use openless_providers_contract::{
    ProviderError::{self, *},
    ProviderModel, ProviderModelId, ProviderRole,
};
use serde_json::Value;
use std::{collections::HashSet, time::Duration};

/// Never include a provider-supplied diagnostic in an application error.
pub fn evaluate(
    status: u16,
    body: &[u8],
    retry_after: Option<Duration>,
) -> Result<(), ProviderError> {
    let parsed = serde_json::from_slice::<Value>(body).unwrap_or_default();
    let error = parsed.get("error").filter(|v| !v.is_null() && **v != false);
    let failed_code = parsed.get("code").is_some_and(|code| match code {
        Value::String(code) => !matches!(
            code.as_str(),
            "" | "success" | "Success" | "ok" | "0" | "200"
        ),
        Value::Number(code) => !matches!(code.as_u64(), Some(0 | 200)),
        _ => false,
    });
    if (200..300).contains(&status) && error.is_none() && !failed_code {
        return Ok(());
    }
    let detail = error
        .map(Value::to_string)
        .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned())
        .to_lowercase()
        .replace(['-', '_', ' ', '.'], "");
    let has = |codes: &[&str]| codes.iter().any(|s| detail.contains(s));
    Err(
        if has(&[
            "notactivated",
            "notenabled",
            "notopened",
            "servicenotopen",
            "未开通",
            "未激活",
        ]) {
            ServiceNotActivated
        } else if has(&[
            "insufficientbalance",
            "balanceinsufficient",
            "余额不足",
            "arrearage",
        ]) {
            InsufficientBalance
        } else if has(&[
            "insufficientquota",
            "quotaexceeded",
            "quotaexhausted",
            "配额不足",
        ]) {
            QuotaExceeded
        } else if has(&["invalidapikey", "unauthorized", "authenticationerror"]) {
            Authentication
        } else if has(&["timeout", "timedout"]) {
            Timeout
        } else if has(&["ratelimit", "toomanyrequests"]) {
            RateLimited { retry_after }
        } else {
            match status {
                401 | 403 => Authentication,
                402 => InsufficientBalance,
                408 | 504 => Timeout,
                429 => RateLimited { retry_after },
                500..=599 => ServiceUnavailable,
                400 | 404 | 422 => InvalidConfiguration,
                _ => InvalidResponse,
            }
        },
    )
}
pub fn models(role: ProviderRole, body: &[u8]) -> Result<Vec<ProviderModel>, ProviderError> {
    evaluate(200, body, None)?;
    let doc: Value = serde_json::from_slice(body).map_err(|_| InvalidResponse)?;
    let list = doc
        .get("data")
        .or_else(|| doc.get("models"))
        .unwrap_or(&doc)
        .as_array()
        .ok_or(InvalidResponse)?;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for entry in list {
        let key = entry
            .as_str()
            .or_else(|| entry["id"].as_str())
            .or_else(|| entry["name"].as_str())
            .ok_or(InvalidResponse)?;
        let id = key.strip_prefix("models/").unwrap_or(key).trim();
        if id.is_empty() || id.chars().any(char::is_control) {
            return Err(InvalidResponse);
        }
        if !seen.insert(id) {
            continue;
        }
        let name = entry["displayName"]
            .as_str()
            .or_else(|| entry["name"].as_str().filter(|s| !s.starts_with("models/")))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(id);
        result.push(ProviderModel {
            id: ProviderModelId(id.into()),
            name: name.into(),
            roles: vec![role],
        });
    }
    Ok(result)
}
