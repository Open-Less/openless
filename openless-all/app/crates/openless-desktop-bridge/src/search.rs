use openless_core::{web_search, CredentialKey, CredentialNamespace, OpenLessBackend, SecretValue};
use serde_json::{json, Value};

pub(super) async fn settings(
    core: &OpenLessBackend,
    update: Option<&Value>,
) -> Result<Value, String> {
    let key = CredentialKey::new(
        CredentialNamespace::Application,
        None,
        web_search::CONFIG_ACCOUNT,
    )
    .map_err(|error| error.to_string())?;
    let stored = core
        .read_credential(key.clone())
        .await
        .map_err(|error| error.to_string())?;
    let mut config = match stored {
        Some(raw) => serde_json::from_str::<Value>(raw.expose_secret())
            .map_err(|_| "Invalid search settings")?,
        None => json!({"provider":"free","apiKey":"","endpoint":""}),
    };
    if !config.is_object()
        || (!config["providerConfigs"].is_null() && !config["providerConfigs"].is_object())
    {
        return Err("Invalid search settings".into());
    }
    let current = config["provider"].as_str().unwrap_or("free").to_owned();
    let current = if current == "auto" {
        "free"
    } else {
        current.as_str()
    };
    config["providerConfigs"][current] = json!({
        "apiKey":config["apiKey"].as_str().unwrap_or_default(),
        "endpoint":config["endpoint"].as_str().unwrap_or_default(),
    });
    if let Some(update) = update {
        let provider = update["provider"]
            .as_str()
            .ok_or("Missing search provider")?;
        serde_json::from_value::<web_search::SearchProvider>(update["provider"].clone())
            .map_err(|_| "Invalid search provider")?;
        let profile = &mut config["providerConfigs"][provider];
        if let Some(token) = update["apiKey"]
            .as_str()
            .filter(|key| !key.trim().is_empty())
        {
            profile["apiKey"] = json!(token.trim());
        }
        if let Some(endpoint) = update["endpoint"]
            .as_str()
            .filter(|url| !url.trim().is_empty())
        {
            profile["endpoint"] = json!(endpoint.trim());
        }
        let api_key = profile["apiKey"].as_str().unwrap_or_default().to_owned();
        let endpoint = profile["endpoint"].as_str().unwrap_or_default().to_owned();
        if matches!(provider, "hybrid" | "brave" | "tavily") && api_key.is_empty() {
            return Err("Missing search API key".into());
        }
        if provider == "searxng"
            && !endpoint.starts_with("https://")
            && !endpoint.starts_with("http://")
        {
            return Err("Invalid SearXNG URL".into());
        }
        config["provider"] = json!(provider);
        config["apiKey"] = json!(api_key);
        config["endpoint"] = json!(endpoint);
        core.set_credential(key, SecretValue::new(config.to_string()))
            .await
            .map_err(|error| error.to_string())?;
        return Ok(Value::Null);
    }
    let mut configured = serde_json::Map::new();
    if let Some(profiles) = config["providerConfigs"].as_object() {
        for (name, profile) in profiles {
            let field = if name == "searxng" {
                "endpoint"
            } else {
                "apiKey"
            };
            configured.insert(
                name.clone(),
                json!(profile[field]
                    .as_str()
                    .is_some_and(|value| !value.trim().is_empty())),
            );
        }
    }
    Ok(json!({"provider":current,"configured":configured}))
}
