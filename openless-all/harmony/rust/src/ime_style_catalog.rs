//! IME styles travel only inside the device-unlocked Asset snapshot. Never
//! persist a received definition, even when both hosts share a data directory.
use super::*;
use openless_core::style_packs::{builtin_style_packs, StylePack, StylePackKind};
use sha2::{Digest, Sha256};
use std::sync::Weak;

const LIMIT: usize = 65536;
const KEY: &str = "imeStyles";

// Per-backend: a reload must not inherit the old sandbox’s accepted catalog.
type Entry = (Weak<OpenLessBackend>, Arc<Value>);
static CATALOGS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

fn revision(pack: &StylePack) -> String {
    fingerprint(pack, true)
}

fn fingerprint(pack: &StylePack, normalize: bool) -> String {
    let mut content = pack.clone();
    content.active = false;
    // Each sandbox stamps stock packs on first open. These dates are not
    // part of the builtin definition; keep every actual override in the hash.
    if normalize && content.kind == StylePackKind::Builtin {
        content.created_at = None;
        content.updated_at = None;
    }
    hex::encode(Sha256::digest(json!(content).to_string().as_bytes()))
}

pub(super) fn attach(host: &Host, snapshot: &mut Value) {
    let active = snapshot["preferences"]["activeStylePackId"]
        .as_str()
        .unwrap_or_default();
    let Ok(mut packs) = host.backend.list_style_packs(active) else {
        return;
    };
    packs.retain(|p| p.enabled);
    packs.sort_by_key(|p| !p.active);
    let builtins = builtin_style_packs();
    let mut catalog = json!({"rows":[],"truncated":false});
    // Reserve every reference first. A large prompt must not crowd out later
    // builtins or prevent the voice configuration itself from being published.
    let mut room = LIMIT
        .saturating_sub(snapshot.to_string().len() + KEY.len() + 4 + catalog.to_string().len());
    let mut rows = Vec::new();
    let mut definitions = Vec::new();
    for pack in packs {
        let digest = revision(&pack);
        let row = json!({"id":pack.id,"revision":digest});
        let cost = row.to_string().len() + usize::from(!rows.is_empty());
        if cost > room {
            catalog["truncated"] = json!(true);
            continue;
        }
        room -= cost;
        if !builtins
            .iter()
            .any(|b| b.id == pack.id && revision(b) == digest)
        {
            definitions.push((rows.len(), pack));
        }
        rows.push(row);
    }
    for (index, pack) in definitions {
        let value = json!(pack);
        let cost = value.to_string().len() + r#","pack":"#.len();
        if cost <= room {
            room -= cost;
            rows[index]["pack"] = value;
        }
    }
    catalog["rows"] = Value::Array(rows);
    snapshot[KEY] = catalog;
    if snapshot.to_string().len() > LIMIT {
        snapshot.as_object_mut().unwrap().remove(KEY);
    }
}

// Opening a card must not hydrate credentials, write settings or touch channels.
pub(super) fn import(host: &Host, mut snapshot: Value) -> Result<Value, String> {
    let catalog = extract(&mut snapshot)?;
    replace(host, catalog)?;
    Ok(Value::Null)
}

pub(super) fn extract(snapshot: &mut Value) -> Result<Value, String> {
    if snapshot["version"] != 1 {
        return Err("unsupported voice configuration version".into());
    }
    let mut catalog = snapshot
        .as_object_mut()
        .and_then(|s| s.remove(KEY))
        .unwrap_or(Value::Null);
    if !catalog.is_null() && (!catalog["rows"].is_array() || catalog.to_string().len() > LIMIT) {
        return Err("invalid style catalog".into());
    }
    if !catalog.is_null() {
        catalog["active"] = snapshot["preferences"]["activeStylePackId"].clone();
    }
    Ok(catalog)
}

pub(super) fn replace(host: &Host, catalog: Value) -> Result<(), String> {
    let mut entries = CATALOGS.lock().map_err(|_| "style catalog lock")?;
    let owner = Arc::downgrade(&host.backend);
    entries.retain(|(key, _)| key.strong_count() > 0 && !key.ptr_eq(&owner));
    entries.push((owner, Arc::new(catalog)));
    Ok(())
}

fn resolve(host: &Host) -> Result<(Vec<StylePack>, bool), String> {
    let owner = Arc::downgrade(&host.backend);
    let catalog = CATALOGS
        .lock()
        .map_err(|_| "style catalog lock")?
        .iter()
        .find(|(key, _)| key.ptr_eq(&owner))
        .map(|(_, value)| value.clone());
    let active = host.backend.get_preferences().active_style_pack_id;
    let mut local = host
        .backend
        .list_style_packs(&active)
        .map_err(|_| "style catalog unavailable")?;
    local.retain(|p| p.enabled);
    let Some(catalog) = catalog.filter(|c| !c.is_null()) else {
        // Legacy or oversized settings have no authoritative enabled-id set.
        // Do not resurrect removed styles from the extension’s stale store.
        return Ok((Vec::new(), true));
    };
    let mut truncated = catalog["truncated"] != false;
    let mut packs = Vec::new();
    local.extend(builtin_style_packs());
    for row in catalog["rows"].as_array().ok_or("invalid style catalog")? {
        let matches = |p: &StylePack| {
            p.enabled
                && row["id"] == p.id
                && (row["revision"] == revision(p)
                // A previously published snapshot can still carry the original
                // timestamp-sensitive fingerprint. Require an exact match.
                || (p.kind == StylePackKind::Builtin && row["revision"] == fingerprint(p, false)))
        };
        let pack = local.iter().find(|p| matches(p)).cloned().or_else(|| {
            serde_json::from_value::<StylePack>(row.get("pack")?.clone())
                .ok()
                .filter(matches)
        });
        if let Some(mut pack) = pack {
            pack.active = catalog["active"] == pack.id;
            packs.push(pack);
        } else {
            truncated = true;
        }
    }
    Ok((packs, truncated))
}

pub(super) fn list(host: &Host) -> Result<Value, String> {
    let (packs, truncated) = resolve(host)?;
    let rows: Vec<_> = packs
        .iter()
        .map(|p| {
            json!({"id":p.id,"name":p.name,
        "enabled":true,"active":p.active,"revision":revision(p)})
        })
        .collect();
    Ok(json!({"packs":rows,"truncated":truncated}))
}

pub(super) fn repolish(host: &Host, args: &Value) -> Result<Value, String> {
    let id = required(args, "stylePackId")?;
    let expected = required(args, "styleRevision")?;
    let raw = required(args, "rawText")?;
    let pack = resolve(host)?
        .0
        .into_iter()
        .find(|p| p.id == id && revision(p) == expected)
        .ok_or("style unavailable or changed")?;
    host.runtime
        .block_on(
            host.backend
                .services()
                .auxiliary
                .repolish_with_style(raw.into(), pack),
        )
        .map(Value::String)
        .map_err(|_| "IME polish failed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_configuration::{export, import};

    #[test]
    fn isolated_style_catalog_is_authoritative_bounded_and_ephemeral() {
        let root = std::env::temp_dir().join(format!(
            "openless-ime-style-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let main = build_host(root.join("main"), root.join("cache"), runtime.clone()).unwrap();
        let ime = build_host(root.join("ime"), root.join("ime-cache"), runtime).unwrap();
        let initial = dispatch(&main, "list_style_packs", json!({})).unwrap();
        assert!(initial.as_array().unwrap().len() >= 5);
        // Only references fit. Store-assigned timestamps must not make the
        // stock definitions look like user overrides in different sandboxes.
        let mut stock = export(&main).unwrap();
        stock.as_object_mut().unwrap().remove(KEY);
        stock["padding"] = json!("x".repeat(LIMIT - stock.to_string().len() - 1100));
        attach(&main, &mut stock);
        assert!(stock.to_string().len() <= LIMIT);
        assert!(stock[KEY]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r.get("pack").is_none()));
        let wire = serde_json::from_str(&stock.to_string()).unwrap();
        dispatch(&ime, "__import_ime_styles", wire).unwrap();
        let stock_menu = list(&ime).unwrap();
        assert_eq!(stock_menu["truncated"], false);
        assert_eq!(
            stock_menu["packs"].as_array().unwrap().len(),
            initial.as_array().unwrap().len()
        );
        assert!(stock_menu["packs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "builtin.raw"));

        // A raw-only library is complete, not a signal that model styles are missing.
        let mut only_raw = stock.clone();
        only_raw["preferences"]["activeStylePackId"] = json!("builtin.raw");
        only_raw[KEY]["rows"]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["id"] == "builtin.raw");
        dispatch(&ime, "__import_ime_styles", only_raw.clone()).unwrap();
        let raw_menu = list(&ime).unwrap();
        assert_eq!(raw_menu["truncated"], false);
        assert_eq!(raw_menu["packs"].as_array().unwrap().len(), 1);
        assert_eq!(raw_menu["packs"][0]["active"], true);

        let mut raw = main.backend.get_style_pack("builtin.raw").unwrap();
        let current = revision(&raw);
        raw.updated_at = Some("2020-01-01T00:00:00Z".into());
        assert_eq!(revision(&raw), current);
        let old = fingerprint(&raw, false);
        assert_ne!(old, current);
        only_raw[KEY]["rows"][0]["revision"] = json!(old);
        only_raw[KEY]["rows"][0]["pack"] = json!(raw);
        dispatch(&ime, "__import_ime_styles", only_raw.clone()).unwrap();
        assert_eq!(list(&ime).unwrap(), raw_menu);

        // Never substitute a stock prompt for a missing or stale override.
        raw.prompt.push_str(" fixture override");
        assert_ne!(revision(&raw), current);
        only_raw[KEY]["rows"][0]["revision"] = json!(revision(&raw));
        dispatch(&ime, "__import_ime_styles", only_raw).unwrap();
        assert_eq!(list(&ime).unwrap(), json!({"packs":[],"truncated":true}));

        let mut pack = initial[1].clone();
        pack["name"] = json!("fixture");
        pack["prompt"] = json!("private-fixture-only");
        let mut created = dispatch(
            &main,
            "create_style_pack_from_template",
            json!({"template":pack}),
        )
        .unwrap();
        let id = created["id"].as_str().unwrap().to_owned();
        dispatch(&main, "set_active_style_pack", json!({"id":id})).unwrap();
        let snapshot = export(&main).unwrap();
        assert!(snapshot.to_string().contains("private-fixture-only"));
        let unchanged = ime.backend.settings_snapshot();
        let channels = std::fs::read(root.join("ime/channels.json")).ok();
        dispatch(&ime, "__import_ime_styles", snapshot.clone()).unwrap();
        let readonly = list(&ime).unwrap();
        assert_eq!(readonly["packs"][0]["id"], id);
        assert_eq!(readonly["packs"][0]["active"], true);
        assert_eq!(json!(ime.backend.settings_snapshot()), json!(unchanged));
        assert_eq!(std::fs::read(root.join("ime/channels.json")).ok(), channels);
        assert!(!root.join("ime/ime-voice-configuration.json").exists());
        import(&ime, snapshot.clone()).unwrap();
        let menu = dispatch(&ime, "ime_list_style_packs", json!({})).unwrap();
        assert_eq!(menu, readonly);
        assert_eq!(menu["truncated"], false);
        assert!(!menu.to_string().contains("private-fixture-only"));
        let chosen = menu["packs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap();
        assert_eq!(chosen["active"], true);
        let mut legacy = snapshot.clone();
        legacy.as_object_mut().unwrap().remove(KEY);
        import(&ime, legacy).unwrap();
        assert_eq!(list(&ime).unwrap(), json!({"packs":[],"truncated":true}));
        import(&ime, snapshot).unwrap();
        let marker =
            std::fs::read_to_string(root.join("ime/ime-voice-configuration.json")).unwrap();
        assert!(!marker.contains("private-fixture-only"));
        assert!(ime.backend.get_style_pack(&id).is_err());
        assert_eq!(
            resolve(&ime)
                .unwrap()
                .0
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .prompt,
            "private-fixture-only"
        );
        created["prompt"] = json!("changed");
        dispatch(&main, "save_style_pack", json!({"stylePack":created})).unwrap();
        import(&ime, export(&main).unwrap()).unwrap();
        let stale =
            json!({"stylePackId":id,"rawText":"fixture","styleRevision":chosen["revision"]});
        assert_eq!(
            dispatch(&ime, "ime_repolish", stale).unwrap_err(),
            "style unavailable or changed"
        );
        assert_eq!(
            resolve(&ime)
                .unwrap()
                .0
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .prompt,
            "changed"
        );
        let mut constrained = export(&main).unwrap();
        constrained.as_object_mut().unwrap().remove(KEY);
        constrained["padding"] = json!("x".repeat(LIMIT - constrained.to_string().len() - 1200));
        attach(&main, &mut constrained);
        assert!(constrained.to_string().len() <= LIMIT);
        let compact = extract(&mut constrained).unwrap();
        replace(&main, compact.clone()).unwrap();
        replace(&ime, compact).unwrap();
        assert!(resolve(&main).unwrap().0.iter().any(|p| p.id == id));
        assert!(resolve(&ime).unwrap().1);
        assert!(!resolve(&ime).unwrap().0.iter().any(|p| p.id == id));
        assert_eq!(main.backend.get_preferences().active_style_pack_id, id);
        dispatch(
            &main,
            "set_style_pack_enabled",
            json!({"id":id,"enabled":false}),
        )
        .unwrap();
        import(&ime, export(&main).unwrap()).unwrap();
        assert!(!resolve(&ime).unwrap().0.iter().any(|p| p.id == id));
        dispatch(&main, "delete_style_pack", json!({"id":id})).unwrap();
        import(&ime, export(&main).unwrap()).unwrap();
        assert!(!resolve(&ime).unwrap().0.iter().any(|p| p.id == id));
        for host in [main, ime] {
            host.runtime.block_on(host.backend.shutdown()).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
