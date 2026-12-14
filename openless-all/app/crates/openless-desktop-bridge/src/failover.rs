//! Backup ASR/LLM channel failover eligibility & approval policy (1:1 with `channelFailoverPolicy.ts`).

use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupChoice {
    pub rank: usize,
    pub id: String,
    pub provider_type: String,
    pub name: String,
    pub approved: bool,
}

fn supported(kind: &str, channel: &Value, descriptors: &[Value]) -> bool {
    let ptype = channel["providerType"].as_str().unwrap_or_default();
    descriptors.iter().any(|d| {
        d["providerType"].as_str() == Some(ptype)
            && (kind == "llm" || d["authRequirement"].as_str() != Some("none"))
    })
}

pub fn backup_choices(
    kind: &str,
    channels: &[Value],
    active_id: Option<&str>,
    descriptors: &[Value],
    approvals: &[Value],
) -> Vec<BackupChoice> {
    let Some(active) = active_id else {
        return Vec::new();
    };
    let Some(primary) = channels
        .iter()
        .find(|c| c["id"].as_str() == Some(active))
    else {
        return Vec::new();
    };
    if primary["enabled"] != true
        || !supported(kind, primary, descriptors)
        || primary["providerType"].as_str() == Some("lmstudio")
    {
        return Vec::new();
    }

    channels
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c["enabled"] == true
                && c["id"].as_str() != Some(active)
                && supported(kind, c, descriptors)
        })
        .map(|(index, c)| {
            let id = c["id"].as_str().unwrap_or_default().to_owned();
            let provider_type = c["providerType"].as_str().unwrap_or_default().to_owned();
            let name = c["name"].as_str().unwrap_or_default().trim().to_owned();
            let approved = approvals.iter().any(|a| {
                a["id"].as_str() == Some(id.as_str())
                    && a["providerType"].as_str() == Some(provider_type.as_str())
            });
            BackupChoice {
                rank: index + 1,
                id,
                provider_type,
                name,
                approved,
            }
        })
        .collect()
}

pub fn approve_backup(
    current: &[Value],
    channel_id: &str,
    provider_type: &str,
    enable: bool,
) -> Vec<Value> {
    let mut next: Vec<Value> = current
        .iter()
        .filter(|a| a["id"].as_str() != Some(channel_id))
        .cloned()
        .collect();
    if enable {
        next.push(json!({
            "id": channel_id,
            "providerType": provider_type,
        }));
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_primary_local_and_disabled_channels() {
        let descriptors = vec![
            json!({ "providerType": "openai", "authRequirement": "api_key" }),
            json!({ "providerType": "apple-speech", "authRequirement": "none" }),
            json!({ "providerType": "lmstudio", "authRequirement": "none" }),
        ];
        let channels = vec![
            json!({ "id": "c1", "providerType": "openai", "name": "Primary", "enabled": true }),
            json!({ "id": "c2", "providerType": "openai", "name": "Backup", "enabled": true }),
            json!({ "id": "c3", "providerType": "apple-speech", "name": "Local", "enabled": true }),
            json!({ "id": "c4", "providerType": "openai", "name": "Off", "enabled": false }),
        ];
        let approvals = vec![json!({ "id": "c2", "providerType": "openai" })];
        let choices = backup_choices("asr", &channels, Some("c1"), &descriptors, &approvals);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].id, "c2");
        assert_eq!(choices[0].rank, 2);
        assert!(choices[0].approved);

        let updated = approve_backup(&approvals, "c2", "openai", false);
        assert!(updated.is_empty());
        let added = approve_backup(&updated, "c2", "openai", true);
        assert_eq!(added.len(), 1);
    }
}
