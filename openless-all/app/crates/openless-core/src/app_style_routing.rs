//! Device-local style assignments and the applications seen in successful dictation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::app_catalog::{AppCatalog, AppCatalogStore};

use serde::{Deserialize, Serialize};

use crate::errors::{BackendError, BackendErrorCode};
use crate::store::{DocHandle, Scope};

pub type AppCategory = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputApp {
    pub id: String,
    pub name: String,
}

impl InputApp {
    pub fn for_platform(platform: &str, id: &str, name: Option<&str>) -> Option<Self> {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        Some(Self {
            id: format!("{platform}:{id}"),
            name: name
                .filter(|name| !name.is_empty())
                .unwrap_or(id)
                .to_owned(),
        })
    }

    pub fn platform_id(&self, platform: &str) -> Option<&str> {
        self.id.strip_prefix(platform)?.strip_prefix(':')
    }

    pub fn macos(bundle_id: &str, name: Option<&str>) -> Option<Self> {
        Self::for_platform("macos", bundle_id, name)
    }

    pub fn macos_bundle_id(&self) -> Option<&str> {
        self.platform_id("macos")
    }
}

fn default_category_style_packs() -> [(&'static str, &'static str); 6] {
    [
        ("coding", crate::style_packs::BUILTIN_INTENT_ID),
        ("chat", crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID),
        ("email", crate::style_packs::BUILTIN_STYLE_PACK_FORMAL_ID),
        ("writing", crate::style_packs::BUILTIN_STYLE_PACK_FORMAL_ID),
        ("office", crate::style_packs::BUILTIN_STYLE_PACK_FORMAL_ID),
        ("browser", crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID),
    ]
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct RoutingState {
    categories: BTreeMap<AppCategory, String>,
    /// Categories explicitly cleared by the user ("follow current style"), so built-in defaults
    /// are not re-applied over a deliberate clear while still filling missing categories.
    cleared_categories: BTreeSet<AppCategory>,
    apps: BTreeMap<String, AppEntry>,
    memberships: BTreeMap<String, Option<AppCategory>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppEntry {
    name: String,
    seen: bool,
    style_pack_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStyleRouting {
    pub catalog: AppCatalog,
    pub memberships: BTreeMap<String, Option<AppCategory>>,
    pub categories: BTreeMap<AppCategory, String>,
    pub apps: Vec<AppStyleEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStyleEntry {
    pub member_id: String,
    pub app: InputApp,
    pub category: Option<AppCategory>,
    pub seen: bool,
    pub style_pack_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "target",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AppStyleAssignment {
    Membership {
        member_id: String,
        category: Option<AppCategory>,
    },
    Category {
        category: AppCategory,
        style_pack_id: Option<String>,
    },
    App {
        app_id: String,
        style_pack_id: Option<String>,
    },
}

impl AppStyleAssignment {
    pub(crate) fn style_pack_id(&self) -> Option<&str> {
        match self {
            Self::Membership { .. } => None,
            Self::Category { style_pack_id, .. } | Self::App { style_pack_id, .. } => {
                style_pack_id.as_deref()
            }
        }
    }
}

pub(crate) fn input_scene_prefix(
    app: Option<&InputApp>,
    category: Option<&str>,
    purpose: Option<&str>,
    guidance: Option<&str>,
    location: Option<&str>,
) -> String {
    let recognized = app.and_then(crate::input_scene::recognize);
    let known = |value: Option<&str>| {
        value
            .filter(|text| !text.trim().is_empty())
            .unwrap_or("未知")
            .to_owned()
    };
    let name = known(app.map(|app| app.name.as_str()));
    let id = known(app.map(|app| app.id.as_str()));
    let category = known(category.or_else(|| recognized.map(|rule| rule.category.label())));
    let purpose = known(
        purpose
            .filter(|value| !value.trim().is_empty())
            .or_else(|| recognized.map(|rule| rule.purpose)),
    );
    let location = location
        .filter(|text| !text.trim().is_empty())
        .unwrap_or("应用内输入，无法正确确定");
    let reference = guidance
        .filter(|text| !text.trim().is_empty())
        .map(|text| format!("分类用途参考：{text}。"))
        .unwrap_or_default();
    let policy = recognized
        .and_then(|rule| rule.output_policy.guidance())
        .map(|guidance| format!("\n{guidance}"))
        .unwrap_or_default();
    format!("当前应用：{name}\n应用标识：{id}\n应用分类：{category}\n应用主要用途：{purpose}\n当前输入位置：{location}\n本次输入场景：在上述目标应用内输入。{reference}具体输入用途以本次语音为准，仅按已知信息理解术语与对象，按用户所选风格组织内容；不据此增加开发任务、技术方案或回答问题。\n请结合上述信息理解用户的输入场景，再按照后续提供的用户风格要求处理本次语音内容。保持用户的原意，不自行增加需求或推断无法确定的信息。{policy}")
}

pub(crate) struct AppStyleStore {
    pub(crate) catalog: Arc<AppCatalogStore>,
    doc: DocHandle,
    state: Mutex<Result<RoutingState, BackendError>>,
}

impl AppStyleStore {
    #[cfg(test)]
    pub(crate) fn open(data_dir: &Path, base_url: Option<reqwest::Url>) -> Self {
        Self::open_with_enricher(data_dir, base_url, None)
    }

    pub(crate) fn open_with_profile(
        data_dir: &Path,
        base_url: Option<reqwest::Url>,
        profile: &crate::PlatformProfile,
    ) -> Self {
        Self::open_with_enricher(data_dir, base_url, profile.app_catalog_enricher.clone())
    }

    fn open_with_enricher(
        data_dir: &Path,
        base_url: Option<reqwest::Url>,
        enricher: Option<Arc<dyn crate::app_catalog::AppCatalogEnricher>>,
    ) -> Self {
        let doc = DocHandle::open(
            &Scope::data_dir(data_dir.to_path_buf()),
            "app-style-routing.json",
        );
        let state = doc.load_object::<RoutingState>();
        Self {
            catalog: Arc::new(AppCatalogStore::open_with_enricher(
                data_dir,
                base_url,
                enricher,
            )),
            state: Mutex::new(state),
            doc,
        }
    }

    pub(crate) fn in_memory() -> Self {
        Self::in_memory_with_enricher(None)
    }

    #[cfg(test)]
    pub(crate) fn in_memory_with_profile(profile: &crate::PlatformProfile) -> Self {
        Self::in_memory_with_enricher(profile.app_catalog_enricher.clone())
    }

    fn in_memory_with_enricher(enricher: Option<Arc<dyn crate::app_catalog::AppCatalogEnricher>>) -> Self {
        Self {
            catalog: Arc::new(AppCatalogStore::in_memory_with_enricher(enricher)),
            doc: DocHandle::memory("app-style-routing.json"),
            state: Mutex::new(Ok(RoutingState::default())),
        }
    }

    pub(crate) fn snapshot(&self) -> Result<AppStyleRouting, BackendError> {
        let state = self.state.lock().unwrap();
        state
            .as_ref()
            .map(|state| state.snapshot(&self.catalog.snapshot()))
            .map_err(Clone::clone)
    }

    pub(crate) fn selection(
        &self,
        app: &InputApp,
        location: Option<&str>,
    ) -> (Vec<String>, String) {
        let state = self.state.lock().unwrap();
        let Ok(state) = state.as_ref() else {
            return (
                Vec::new(),
                input_scene_prefix(Some(app), None, None, None, location),
            );
        };
        let catalog = self.catalog.snapshot();
        let category = state.category_for(app, &catalog);
        let ids = [
            state
                .apps
                .get(&app.id)
                .and_then(|entry| entry.style_pack_id.as_ref())
                .cloned(),
            category
                .as_ref()
                .and_then(|category| state.category_style_pack(category)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let category = category.and_then(|id| catalog.categories.iter().find(|item| item.id == id));
        let client = catalog.client_for(app);
        let prefix = input_scene_prefix(
            Some(app),
            category.map(|category| category.name.as_str()),
            client.map(|client| client.prompt_guidance.as_str()),
            category.map(|category| category.prompt_guidance.as_str()),
            location,
        );
        (ids, prefix)
    }

    #[cfg(test)]
    fn candidates(&self, app: &InputApp) -> Vec<String> {
        self.selection(app, None).0
    }

    pub(crate) fn observe(&self, app: &InputApp) -> Result<(), BackendError> {
        self.update(|state| {
            if let Some(entry) = state.apps.get_mut(&app.id) {
                if entry.seen && entry.name == app.name {
                    return Ok(false);
                }
                entry.name.clone_from(&app.name);
                entry.seen = true;
            } else {
                state.apps.insert(
                    app.id.clone(),
                    AppEntry {
                        name: app.name.clone(),
                        seen: true,
                        style_pack_id: None,
                    },
                );
            }
            Ok(true)
        })
    }

    pub(crate) fn set(&self, assignment: AppStyleAssignment) -> Result<(), BackendError> {
        self.update(|state| {
            match assignment {
                AppStyleAssignment::Membership {
                    member_id,
                    category,
                } => {
                    let catalog = self.catalog.snapshot();
                    let known = state.apps.contains_key(&member_id)
                        || catalog
                            .clients
                            .iter()
                            .any(|client| format!("catalog:{}", client.id) == member_id);
                    if !known
                        || category
                            .as_ref()
                            .is_some_and(|id| !catalog.categories.iter().any(|item| &item.id == id))
                    {
                        return Err(BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "unknown application or category",
                        ));
                    }
                    if member_id.starts_with("catalog:") {
                        for (id, entry) in &state.apps {
                            let app = InputApp {
                                id: id.clone(),
                                name: entry.name.clone(),
                            };
                            if RoutingState::member_id(&app, &catalog) == member_id {
                                state.memberships.remove(id);
                            }
                        }
                    }
                    state.memberships.insert(member_id, category);
                }
                AppStyleAssignment::Category {
                    category,
                    style_pack_id: Some(id),
                } => {
                    state.cleared_categories.remove(&category);
                    state.categories.insert(category, id);
                }
                AppStyleAssignment::Category {
                    category,
                    style_pack_id: None,
                } => {
                    state.categories.remove(&category);
                    state.cleared_categories.insert(category);
                }
                AppStyleAssignment::App {
                    app_id,
                    style_pack_id,
                } => {
                    let entry = state.apps.get_mut(&app_id).ok_or_else(|| {
                        BackendError::new(
                            BackendErrorCode::InvalidArgument,
                            "application has not been observed",
                        )
                    })?;
                    entry.style_pack_id = style_pack_id;
                    if !entry.seen
                        && entry.style_pack_id.is_none()
                        && !state.memberships.contains_key(&app_id)
                    {
                        state.apps.remove(&app_id);
                    }
                }
            }
            Ok(true)
        })
    }

    pub(crate) fn clear_seen(&self) -> Result<(), BackendError> {
        self.update(|state| {
            state.apps.retain(|id, entry| {
                entry.seen = false;
                entry.style_pack_id.is_some() || state.memberships.contains_key(id)
            });
            Ok(true)
        })
    }

    fn update(
        &self,
        change: impl FnOnce(&mut RoutingState) -> Result<bool, BackendError>,
    ) -> Result<(), BackendError> {
        let mut state = self.state.lock().unwrap();
        let current = state.as_ref().map_err(Clone::clone)?;
        if self.doc.is_persistent() {
            let result = crate::cloud_sync_e2ee_store::gate::with_registered_mutation(
                self.doc.path(),
                crate::cloud_sync_e2ee_store::gate::ChangeOrigin::User,
                || {
                    self.doc.update_document(|text| {
                        let mut next: RoutingState = match text.filter(|text| !text.is_empty()) {
                            Some(text) => {
                                let raw: serde_json::Value =
                                    serde_json::from_str(text).map_err(|_| {
                                        crate::persistence::persistence_error("decode app routing")
                                    })?;
                                let parsed = serde_json::from_value(raw.clone()).map_err(|_| {
                                    crate::persistence::persistence_error("decode app routing")
                                })?;
                                crate::persistence::ensure_lossless_value(
                                    &raw,
                                    &serde_json::to_value(&parsed).map_err(|_| {
                                        crate::persistence::persistence_error("encode app routing")
                                    })?,
                                    &[],
                                )?;
                                parsed
                            }
                            None => current.clone(),
                        };
                        let changed = change(&mut next)?;
                        let payload = match text {
                            Some(text) if !changed => text.to_string(),
                            _ => serde_json::to_string_pretty(&next).map_err(|_| {
                                crate::persistence::persistence_error("encode app routing")
                            })?,
                        };
                        Ok((payload, next))
                    })
                },
            );
            match result {
                Ok(next) => *state = Ok(next),
                Err(error) => {
                    if error.code == BackendErrorCode::OutcomeUnknown {
                        *state = self.doc.load_object::<RoutingState>();
                    }
                    return Err(error);
                }
            }
        } else {
            let mut next = current.clone();
            if change(&mut next)? {
                *state = Ok(next);
            }
        }
        Ok(())
    }
}

impl RoutingState {
    fn member_id(app: &InputApp, catalog: &AppCatalog) -> String {
        catalog
            .client_for(app)
            .map_or_else(|| app.id.clone(), |client| format!("catalog:{}", client.id))
    }

    fn category_for(&self, app: &InputApp, catalog: &AppCatalog) -> Option<AppCategory> {
        let member = Self::member_id(app, catalog);
        self.memberships
            .get(&app.id)
            .or_else(|| self.memberships.get(&member))
            .cloned()
            .unwrap_or_else(|| {
                catalog
                    .client_for(app)
                    .map(|client| client.category.clone())
            })
    }

    fn category_style_pack(&self, category: &str) -> Option<String> {
        if let Some(id) = self.categories.get(category) {
            return Some(id.clone());
        }
        if self.cleared_categories.contains(category) {
            return None;
        }
        default_category_style_packs()
            .into_iter()
            .find_map(|(key, pack_id)| (key == category).then(|| pack_id.to_string()))
    }

    fn effective_categories(&self) -> BTreeMap<AppCategory, String> {
        let mut categories = self.categories.clone();
        for (category, pack_id) in default_category_style_packs() {
            if !self.cleared_categories.contains(category) && !categories.contains_key(category) {
                categories.insert(category.to_string(), pack_id.to_string());
            }
        }
        categories
    }

    fn snapshot(&self, catalog: &AppCatalog) -> AppStyleRouting {
        AppStyleRouting {
            catalog: catalog.clone(),
            memberships: self.memberships.clone(),
            categories: self.effective_categories(),
            apps: self
                .apps
                .iter()
                .map(|(id, entry)| {
                    let app = InputApp {
                        id: id.clone(),
                        name: entry.name.clone(),
                    };
                    AppStyleEntry {
                        category: self.category_for(&app, catalog),
                        member_id: Self::member_id(&app, catalog),
                        app,
                        seen: entry.seen,
                        style_pack_id: entry.style_pack_id.clone(),
                    }
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::host_profiles::HostProfileFactories as _;
    use super::*;

    #[test]
    fn platform_ids_preserve_wire_prefixes_and_macos_compatibility() {
        let macos = InputApp::for_platform("macos", " com.example.Editor ", Some("")).unwrap();
        assert_eq!(
            macos,
            InputApp::macos(" com.example.Editor ", Some("")).unwrap()
        );
        assert_eq!(macos.id, "macos:com.example.Editor");
        assert_eq!(macos.name, "com.example.Editor");
        assert_eq!(macos.platform_id("macos"), macos.macos_bundle_id());
        assert_eq!(macos.platform_id("windows"), None);
        assert_eq!(macos.platform_id("mac"), None);
        let windows = InputApp::for_platform("windows", "editor.exe", Some("Editor")).unwrap();
        assert_eq!(windows.id, "windows:editor.exe");
        assert_eq!(windows.platform_id("windows"), Some("editor.exe"));
        assert_eq!(windows.macos_bundle_id(), None);
        assert_eq!(
            serde_json::to_value(&windows).unwrap()["id"],
            "windows:editor.exe"
        );
        assert!(InputApp::for_platform("windows", " \t", None).is_none());
    }

    #[test]
    fn shipped_agent_scene_reaches_the_real_routing_prefix_without_changing_style() {
        let store = AppStyleStore::in_memory();
        for bundle in ["com.todesktop.230313mzl4w4u92", "com.stablyai.orca"] {
            let app = InputApp::macos(bundle, Some("untrusted display name")).unwrap();
            let (assigned, prefix) = store.selection(&app, None);
            assert!(assigned.is_empty());
            assert!(prefix.contains("本次输入将交给编程 Agent"));
            assert!(prefix.contains("用户所选风格"));
            assert!(prefix.starts_with(&format!(
                "当前应用：untrusted display name\n应用标识：macos:{bundle}\n"
            )));
        }
        let unknown = InputApp::macos("example.unknown", Some("Cursor")).unwrap();
        assert!(!store
            .selection(&unknown, None)
            .1
            .contains("本次输入将交给编程 Agent"));
    }

    #[test]
    fn routing_preserves_frozen_editor_names_and_empty_name_fallback() {
        let store = AppStyleStore::in_memory();
        for (name, expected) in [
            ("VS Code", "VS Code"),
            ("Renamed Editor", "Renamed Editor"),
            ("", "未知"),
            (" \t", "未知"),
        ] {
            let app = InputApp {
                id: "macos:com.microsoft.VSCode".into(),
                name: name.into(),
            };
            let (assigned, prefix) = store.selection(&app, None);
            assert!(assigned.is_empty());
            assert!(prefix.starts_with(&format!(
                "当前应用：{expected}\n应用标识：macos:com.microsoft.VSCode\n应用分类：编程\n"
            )));
            assert_eq!(prefix.matches("当前应用：").count(), 1);
        }
    }

    #[test]
    fn scene_unknowns_do_not_infer_purpose_or_location() {
        let unknown = input_scene_prefix(None, None, None, None, None);
        assert!(unknown
            .starts_with("当前应用：未知\n应用标识：未知\n应用分类：未知\n应用主要用途：未知"));
        assert!(unknown.contains("当前输入位置：应用内输入，无法正确确定"));
        let app = InputApp::macos("org.example.unknown", Some("Search Chat IDE")).unwrap();
        let prefix = input_scene_prefix(Some(&app), Some("编程"), Some(""), None, Some(""));
        assert!(prefix.contains("应用主要用途：未知"));
        assert!(prefix.contains("当前输入位置：应用内输入，无法正确确定"));
        assert!(!prefix.contains("搜索框"));
    }

    #[test]
    fn membership_moves_replace_the_category_and_preserve_specific_styles() {
        let dir =
            std::env::temp_dir().join(format!("openless-membership-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        crate::fs_ops::write(
            dir.join("input-app-catalog-cache.json"),
            include_str!("../tests/fixtures/app-catalog.json"),
        )
        .unwrap();
        let store = AppStyleStore::open(&dir, None);
        let editor = InputApp::macos("com.microsoft.VSCode", Some("VS Code")).unwrap();
        for (category, pack) in [("coding", "code-style"), ("office", "office-style")] {
            store
                .set(AppStyleAssignment::Category {
                    category: category.into(),
                    style_pack_id: Some(pack.into()),
                })
                .unwrap();
        }
        store
            .set(AppStyleAssignment::Membership {
                member_id: "catalog:vscode".into(),
                category: Some("office".into()),
            })
            .unwrap();
        assert_eq!(store.candidates(&editor), ["office-style"]);
        store.observe(&editor).unwrap();
        store
            .set(AppStyleAssignment::App {
                app_id: editor.id.clone(),
                style_pack_id: Some("specific-style".into()),
            })
            .unwrap();
        assert_eq!(
            store.candidates(&editor),
            ["specific-style", "office-style"]
        );
        store
            .set(AppStyleAssignment::Membership {
                member_id: "catalog:vscode".into(),
                category: Some("coding".into()),
            })
            .unwrap();
        assert_eq!(store.candidates(&editor), ["specific-style", "code-style"]);
        store
            .set(AppStyleAssignment::Membership {
                member_id: "catalog:vscode".into(),
                category: None,
            })
            .unwrap();
        assert_eq!(store.candidates(&editor), ["specific-style"]);
        drop(store);
        let reopened = AppStyleStore::open(&dir, None);
        assert_eq!(reopened.snapshot().unwrap().apps[0].category, None);
        assert_eq!(reopened.candidates(&editor), ["specific-style"]);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn offline_linux_categories_select_styles_and_preserve_manual_overrides() {
        let store = AppStyleStore::in_memory_with_profile(&crate::PlatformProfile::linux());
        let app = InputApp {
            id: "linux:code".into(),
            name: "code".into(),
        };
        store
            .set(AppStyleAssignment::Category {
                category: "coding".into(),
                style_pack_id: Some("code-style".into()),
            })
            .unwrap();
        assert_eq!(store.candidates(&app), ["code-style"]);
        store.observe(&app).unwrap();
        store
            .set(AppStyleAssignment::App {
                app_id: app.id.clone(),
                style_pack_id: Some("explicit-style".into()),
            })
            .unwrap();
        assert_eq!(store.candidates(&app), ["explicit-style", "code-style"]);
        store
            .set(AppStyleAssignment::Membership {
                member_id: "catalog:vscode".into(),
                category: None,
            })
            .unwrap();
        assert_eq!(store.candidates(&app), ["explicit-style"]);
    }

    #[test]
    fn shared_packs_keep_one_assignment_per_target() {
        let dir =
            std::env::temp_dir().join(format!("openless-app-styles-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        crate::fs_ops::write(
            dir.join("input-app-catalog-cache.json"),
            include_str!("../tests/fixtures/app-catalog.json"),
        )
        .unwrap();
        let store = AppStyleStore::open(&dir, None);
        let editor = InputApp::macos("com.microsoft.VSCode", Some("VS Code")).unwrap();
        let chat = InputApp::macos("com.tencent.xinWeChat", Some("WeChat")).unwrap();
        let override_with = |app: &InputApp, pack: Option<&str>| AppStyleAssignment::App {
            app_id: app.id.clone(),
            style_pack_id: pack.map(str::to_owned),
        };
        let assign_category = |category, pack: &str| AppStyleAssignment::Category {
            category,
            style_pack_id: Some(pack.into()),
        };
        assert!(store.set(override_with(&editor, Some("code"))).is_err());
        store.observe(&editor).unwrap();
        store.observe(&chat).unwrap();
        store
            .set(assign_category("coding".to_owned(), "shared"))
            .unwrap();
        store
            .set(assign_category("email".to_owned(), "shared"))
            .unwrap();
        store.set(override_with(&chat, Some("shared"))).unwrap();
        store.set(override_with(&editor, Some("shared"))).unwrap();
        let shared = store.snapshot().unwrap();
        assert_eq!(shared.categories[&"coding".to_owned()], "shared");
        assert_eq!(shared.categories[&"email".to_owned()], "shared");
        assert_eq!(shared.apps.len(), 2);
        assert!(shared
            .apps
            .iter()
            .all(|entry| entry.style_pack_id.as_deref() == Some("shared")));

        store
            .set(assign_category("email".to_owned(), "replacement"))
            .unwrap();
        store.set(override_with(&editor, Some("override"))).unwrap();
        assert_eq!(store.candidates(&editor), ["override", "shared"]);
        assert_eq!(
            store.candidates(&chat),
            ["shared", crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID]
        );
        store.set(override_with(&editor, None)).unwrap();

        store.clear_seen().unwrap();
        drop(store);
        let reopened = AppStyleStore::open(&dir, None);
        let snapshot = reopened.snapshot().unwrap();
        assert_eq!(snapshot.categories.len(), 6);
        assert_eq!(snapshot.categories[&"coding".to_owned()], "shared");
        assert_eq!(snapshot.categories[&"email".to_owned()], "replacement");
        assert_eq!(
            snapshot.categories[&"chat".to_owned()],
            crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID
        );
        assert_eq!(snapshot.apps.len(), 1);
        assert_eq!(snapshot.apps[0].app, chat);
        assert!(!snapshot.apps[0].seen);
        assert_eq!(reopened.candidates(&editor), ["shared"]);
        assert_eq!(
            reopened.candidates(&chat),
            ["shared", crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID]
        );
        reopened.set(override_with(&chat, None)).unwrap();
        assert!(reopened.snapshot().unwrap().apps.is_empty());
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn default_category_style_packs_fill_missing_and_respect_overrides_and_clears() {
        let dir = std::env::temp_dir().join(format!(
            "openless-app-style-defaults-{}",
            uuid::Uuid::new_v4()
        ));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        crate::fs_ops::write(
            dir.join("input-app-catalog-cache.json"),
            include_str!("../tests/fixtures/app-catalog.json"),
        )
        .unwrap();
        let store = AppStyleStore::open(&dir, None);
        let snapshot = store.snapshot().unwrap();
        assert_eq!(
            snapshot.categories["coding"],
            crate::style_packs::BUILTIN_INTENT_ID
        );
        assert_eq!(
            snapshot.categories["chat"],
            crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID
        );
        assert_eq!(
            snapshot.categories["email"],
            crate::style_packs::BUILTIN_STYLE_PACK_FORMAL_ID
        );
        assert_eq!(
            snapshot.categories["writing"],
            crate::style_packs::BUILTIN_STYLE_PACK_FORMAL_ID
        );
        assert_eq!(
            snapshot.categories["office"],
            crate::style_packs::BUILTIN_STYLE_PACK_FORMAL_ID
        );
        assert_eq!(
            snapshot.categories["browser"],
            crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID
        );

        store
            .set(AppStyleAssignment::Category {
                category: "coding".into(),
                style_pack_id: Some("builtin.structured".into()),
            })
            .unwrap();
        store
            .set(AppStyleAssignment::Category {
                category: "browser".into(),
                style_pack_id: None,
            })
            .unwrap();
        drop(store);

        let reopened = AppStyleStore::open(&dir, None);
        let restored = reopened.snapshot().unwrap();
        assert_eq!(restored.categories["coding"], "builtin.structured");
        assert!(!restored.categories.contains_key("browser"));
        assert_eq!(
            restored.categories["chat"],
            crate::style_packs::BUILTIN_STYLE_PACK_LIGHT_ID
        );
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }
}
