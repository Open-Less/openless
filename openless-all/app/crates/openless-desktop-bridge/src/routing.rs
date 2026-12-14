//! App-style routing membership resolution decoupled from the egui UI.

use serde_json::Value;
use std::collections::BTreeMap;

pub struct Member<'a> {
    pub name: &'a str,
    pub category: &'a str,
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

pub fn identifiable(client: &Value) -> bool {
    let identifiers = &client["identifiers"];
    if cfg!(target_os = "macos") {
        !array(&identifiers["macosBundleIds"]).is_empty()
            || (!array(&identifiers["macosBundlePrefixes"]).is_empty()
                && !array(&identifiers["installedWebAppNames"]).is_empty())
    } else if cfg!(target_os = "windows") {
        !array(&identifiers["windowsExecutableStems"]).is_empty()
    } else {
        !array(&identifiers["linuxProgramNames"]).is_empty()
            || !array(&identifiers["linuxDesktopIds"]).is_empty()
    }
}

pub fn memberships(routing: &Value) -> BTreeMap<String, Member<'_>> {
    let mut options = BTreeMap::new();
    for client in array(&routing["catalog"]["clients"]) {
        if !text(client, "canonicalClientId").is_empty() || !identifiable(client) {
            continue;
        }
        let id = format!("catalog:{}", text(client, "id"));
        let category = routing["memberships"]
            .get(&id)
            .unwrap_or(&client["category"]);
        options.insert(
            id,
            Member {
                name: text(client, "name"),
                category: category.as_str().unwrap_or_default(),
            },
        );
    }
    // The observed app may have a localized name or an explicit membership override.
    for entry in array(&routing["apps"]) {
        options.insert(
            text(entry, "memberId").to_owned(),
            Member {
                name: text(&entry["app"], "name"),
                category: text(entry, "category"),
            },
        );
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_observed_app_overrides() {
        let data = json!({
            "catalog": { "clients": [] },
            "memberships": {},
            "apps": [{
                "memberId": "app:cursor",
                "category": "coding",
                "app": { "name": "Cursor" }
            }]
        });
        let m = memberships(&data);
        assert_eq!(m["app:cursor"].name, "Cursor");
        assert_eq!(m["app:cursor"].category, "coding");
    }
}
