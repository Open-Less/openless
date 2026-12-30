//! Application style assignments, category membership and local catalog searches.
use super::{AppStyleAssignment as Assignment, AppStyleEntry, AppStyleRouting};
use crate::app_catalog::ClientIdentifiers;
use crate::{DesktopPlatform, StylePack};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteTarget {
    App(String),
    Category(String),
}

impl RouteTarget {
    pub fn assignment(&self, style_pack_id: Option<String>) -> Assignment {
        match self {
            Self::App(app_id) => Assignment::App {
                app_id: app_id.clone(),
                style_pack_id,
            },
            Self::Category(category) => Assignment::Category {
                category: category.clone(),
                style_pack_id,
            },
        }
    }

    pub fn clear_if_current(&self, routes: &AppStyleRouting, expected: &str) -> Option<Assignment> {
        (self.current(routes) == Some(expected)).then(|| self.assignment(None))
    }

    fn current<'a>(&self, routes: &'a AppStyleRouting) -> Option<&'a str> {
        match self {
            Self::App(id) => routes
                .apps
                .iter()
                .find(|e| e.app.id == *id)?
                .style_pack_id
                .as_deref(),
            Self::Category(id) => routes.categories.get(id).map(String::as_str),
        }
    }
}

pub fn resolve_default_pack<'a>(styles: &'a [StylePack], active_id: &str) -> Option<&'a StylePack> {
    styles
        .iter()
        .find(|pack| pack.id == active_id && pack.enabled)
        .or_else(|| styles.iter().find(|pack| pack.active && pack.enabled))
}

impl DesktopPlatform {
    fn matchable(self, ids: &ClientIdentifiers) -> bool {
        match self {
            Self::MacOs => {
                !ids.macos_bundle_ids.is_empty()
                    || (!ids.macos_bundle_prefixes.is_empty()
                        && !ids.installed_web_app_names.is_empty())
            }
            Self::Windows => !ids.windows_executable_stems.is_empty(),
            Self::Linux => !ids.linux_program_names.is_empty() || !ids.linux_desktop_ids.is_empty(),
        }
    }
}

pub fn enabled_packs(packs: &[StylePack]) -> impl Iterator<Item = &StylePack> {
    packs.iter().filter(|pack| pack.enabled)
}

impl AppStyleRouting {
    pub fn order_by_name(&mut self) {
        self.apps
            .sort_by_cached_key(|entry| entry.app.name.to_lowercase());
    }

    pub fn inherited_pack<'a>(
        &self,
        entry: &AppStyleEntry,
        styles: &'a [StylePack],
    ) -> Option<&'a StylePack> {
        let id = self.categories.get(entry.category.as_deref()?)?;
        enabled_packs(styles).find(|pack| pack.id == *id)
    }
}

pub struct RouteMember {
    pub id: String,
    pub name: String,
    name_lower: String,
    pub category: Option<String>,
}

impl RouteMember {
    /// Only a move between categories offers to restore the previous assignment.
    pub fn toggle(&self, category: &str) -> (Assignment, Option<Assignment>) {
        let removing = self.category.as_deref() == Some(category);
        let assign = |category| Assignment::Membership {
            member_id: self.id.clone(),
            category,
        };
        let undo = if removing {
            None
        } else {
            self.category.clone().map(|old| assign(Some(old)))
        };
        (assign((!removing).then(|| category.to_owned())), undo)
    }
}

#[derive(Default)]
pub struct RoutingIndex {
    pub members: Vec<RouteMember>,
    pub category_counts: HashMap<String, usize>,
    category_labels: HashMap<String, String>,
    category_search_lower: Vec<String>,
    app_search_lower: Vec<String>,
    pub mapped_apps: Vec<usize>,
    pub mapped_categories: Vec<usize>,
    pub unmapped_apps: Vec<usize>,
    pub unmapped_categories: Vec<usize>,
}

#[derive(Default)]
pub struct RouteMatches {
    pub apps: Vec<usize>,
    pub categories: Vec<usize>,
}

impl RoutingIndex {
    pub fn new(r: &AppStyleRouting, lang: &str, platform: DesktopPlatform) -> Self {
        let mut index = Self::default();
        let mut map: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
        for app in &r.catalog.clients {
            if app.canonical_client_id.is_some() || !platform.matchable(&app.identifiers) {
                continue;
            }
            let id = format!("catalog:{}", app.id);
            let category = r
                .memberships
                .get(&id)
                .cloned()
                .unwrap_or_else(|| Some(app.category.clone()));
            map.insert(id, (app.name.clone(), category));
        }
        for app in &r.apps {
            map.insert(
                app.member_id.clone(),
                (app.app.name.clone(), app.category.clone()),
            );
        }
        index.members.reserve(map.len());
        for (id, (name, category)) in map {
            if let Some(cat) = &category {
                *index.category_counts.entry(cat.clone()).or_insert(0) += 1;
            }
            let name_lower = name.to_lowercase();
            index.members.push(RouteMember {
                id,
                name,
                name_lower,
                category,
            });
        }
        index
            .category_search_lower
            .reserve(r.catalog.categories.len());
        for (i, category) in r.catalog.categories.iter().enumerate() {
            let localized = category
                .details
                .get("labels")
                .and_then(|labels| labels[lang].as_str())
                .unwrap_or(&category.name);
            index
                .category_labels
                .insert(category.id.clone(), localized.to_owned());
            index.category_search_lower.push(format!(
                "{}\n{}\n{}",
                localized.to_lowercase(),
                category.name.to_lowercase(),
                category.id.to_lowercase()
            ));
            if r.categories.contains_key(&category.id) {
                index.mapped_categories.push(i);
            } else {
                index.unmapped_categories.push(i);
            }
        }
        index.app_search_lower.reserve(r.apps.len());
        for (i, entry) in r.apps.iter().enumerate() {
            let cat_term = entry
                .category
                .as_deref()
                .and_then(|id| index.category_labels.get(id))
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            index
                .app_search_lower
                .push(format!("{}\n{}", entry.app.name.to_lowercase(), cat_term));
            if entry.style_pack_id.is_some() {
                index.mapped_apps.push(i);
            } else {
                index.unmapped_apps.push(i);
            }
        }
        index
    }

    pub fn category_label<'a>(&'a self, id: &'a str) -> &'a str {
        self.category_labels.get(id).map_or(id, String::as_str)
    }

    pub fn search(&self, query: &str) -> RouteMatches {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return RouteMatches::default();
        }
        let matches = |values: &[String]| {
            values
                .iter()
                .enumerate()
                .filter_map(|(i, text)| text.contains(&needle).then_some(i))
                .collect()
        };
        RouteMatches {
            apps: matches(&self.app_search_lower),
            categories: matches(&self.category_search_lower),
        }
    }

    pub fn members_for(&self, category: &str, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let mut result: Vec<_> = self
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, member)| member.name_lower.contains(&query).then_some(i))
            .collect();
        result.sort_by_key(|&i| {
            let member = &self.members[i];
            (
                member.category.as_deref() != Some(category),
                member.name_lower.as_str(),
            )
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::{AppCatalog, CatalogCategory, CatalogClient};
    use crate::app_style_routing::InputApp;

    fn sample_routing() -> AppStyleRouting {
        let mut coding_details = BTreeMap::new();
        coding_details.insert(
            "labels".into(),
            serde_json::json!({ "zh-CN": "编程开发", "en": "Coding" }),
        );
        let mut writing_details = BTreeMap::new();
        writing_details.insert(
            "labels".into(),
            serde_json::json!({ "zh-CN": "写作记录", "en": "Writing" }),
        );
        let catalog = AppCatalog {
            schema_version: 1,
            reviewed_at: "2026-01-01".into(),
            categories: vec![
                CatalogCategory {
                    id: "coding".into(),
                    name: "Coding".into(),
                    prompt_guidance: String::new(),
                    details: coding_details,
                },
                CatalogCategory {
                    id: "writing".into(),
                    name: "Writing".into(),
                    prompt_guidance: String::new(),
                    details: writing_details,
                },
            ],
            clients: vec![
                CatalogClient {
                    id: "vscode".into(),
                    name: "Visual Studio Code".into(),
                    role: "editor".into(),
                    category: "coding".into(),
                    platforms: vec!["macos".into(), "windows".into(), "linux".into()],
                    identifiers: ClientIdentifiers {
                        macos_bundle_ids: vec!["com.microsoft.VSCode".into()],
                        windows_executable_stems: vec!["code".into()],
                        linux_program_names: vec!["code".into()],
                        ..Default::default()
                    },
                    canonical_client_id: None,
                    prompt_guidance: String::new(),
                    details: BTreeMap::new(),
                },
                CatalogClient {
                    id: "notes".into(),
                    name: "Notes".into(),
                    role: "editor".into(),
                    category: "writing".into(),
                    platforms: vec!["macos".into(), "windows".into(), "linux".into()],
                    identifiers: ClientIdentifiers {
                        macos_bundle_ids: vec!["com.apple.Notes".into()],
                        windows_executable_stems: vec!["notes".into()],
                        linux_program_names: vec!["notes".into()],
                        ..Default::default()
                    },
                    canonical_client_id: None,
                    prompt_guidance: String::new(),
                    details: BTreeMap::new(),
                },
            ],
            details: BTreeMap::new(),
        };
        let mut categories = BTreeMap::new();
        categories.insert("coding".into(), "builtin.intent".into());
        AppStyleRouting {
            catalog,
            memberships: BTreeMap::new(),
            categories,
            apps: vec![
                AppStyleEntry {
                    member_id: "catalog:vscode".into(),
                    app: InputApp {
                        id: "macos:com.microsoft.VSCode".into(),
                        name: "Visual Studio Code".into(),
                    },
                    category: Some("coding".into()),
                    seen: true,
                    style_pack_id: Some("builtin.formal".into()),
                },
                AppStyleEntry {
                    member_id: "catalog:notes".into(),
                    app: InputApp {
                        id: "macos:com.apple.Notes".into(),
                        name: "Apple Notes Very Long Application Name".into(),
                    },
                    category: Some("writing".into()),
                    seen: true,
                    style_pack_id: None,
                },
            ],
        }
    }

    #[test]
    fn route_delete_is_scoped_to_one_application_or_one_category() {
        let mut routing = sample_routing();
        let app = RouteTarget::App(routing.apps[0].app.id.clone());
        let category = RouteTarget::Category("coding".into());
        assert_eq!(app.current(&routing).unwrap(), "builtin.formal");
        assert!(app.clear_if_current(&routing, "stale").is_none());
        assert_eq!(category.current(&routing).unwrap(), "builtin.intent");
        let Assignment::App {
            app_id,
            style_pack_id,
        } = app.clear_if_current(&routing, "builtin.formal").unwrap()
        else {
            panic!("clearing an application must preserve the category");
        };
        assert_eq!(app_id, routing.apps[0].app.id);
        assert!(style_pack_id.is_none());
        routing.apps[0].style_pack_id = style_pack_id;
        assert!(app.current(&routing).is_none());
        assert_eq!(category.current(&routing).unwrap(), "builtin.intent");
        assert!(
            matches!(category.assignment(None), Assignment::Category { category, style_pack_id: None } if category == "coding")
        );
    }

    #[test]
    fn splits_mapped_and_unmapped_without_redundancy_when_query_is_empty() {
        let routing = sample_routing();
        let index = RoutingIndex::new(&routing, "zh-CN", DesktopPlatform::MacOs);
        assert_eq!(index.mapped_apps, vec![0]);
        assert_eq!(index.unmapped_apps, vec![1]);
        assert_eq!(index.mapped_categories, vec![0]);
        assert_eq!(index.unmapped_categories, vec![1]);
        let empty = index.search("");
        assert!(empty.apps.is_empty());
        assert!(empty.categories.is_empty());
        assert_eq!(index.category_label("coding"), "编程开发");
        assert_eq!(index.category_label("unknown"), "unknown");
    }

    #[test]
    fn search_matches_mapped_unmapped_and_localized_categories() {
        let routing = sample_routing();
        let index = RoutingIndex::new(&routing, "zh-CN", DesktopPlatform::Linux);
        let matches = index.search("编程");
        assert_eq!(matches.apps, vec![0]);
        assert_eq!(matches.categories, vec![0]);

        let index = RoutingIndex::new(&routing, "en", DesktopPlatform::Windows);
        let matches = index.search(" NOTES ");
        assert_eq!(matches.apps, vec![1]);
        assert!(matches.categories.is_empty());
        assert_eq!(index.category_label("writing"), "Writing");
        let matches = index.search("nonexistent");
        assert!(matches.apps.is_empty());
        assert!(matches.categories.is_empty());
    }

    #[test]
    fn member_filter_orders_checked_apps_first_and_respects_query() {
        let routing = sample_routing();
        let index = RoutingIndex::new(&routing, "en", DesktopPlatform::MacOs);
        let all = index.members_for("writing", "");
        assert_eq!(all.len(), 2);
        let first = &index.members[all[0]];
        assert_eq!(first.category.as_deref(), Some("writing"));
        let (assignment, undo) = first.toggle("writing");
        assert!(matches!(
            assignment,
            Assignment::Membership { category: None, .. }
        ));
        assert!(undo.is_none());

        let selected = index.members_for("writing", "studio");
        assert_eq!(selected.len(), 1);
        let member = &index.members[selected[0]];
        assert_eq!(member.name, "Visual Studio Code");
        let (assignment, undo) = member.toggle("writing");
        assert!(
            matches!(assignment, Assignment::Membership { category: Some(target), .. } if target == "writing")
        );
        assert!(
            matches!(undo, Some(Assignment::Membership { category: Some(previous), .. }) if previous == "coding")
        );
    }

    #[test]
    fn member_catalog_filters_aliases_and_respects_host_matchers() {
        let mut routes = sample_routing();
        routes.apps.clear();
        routes.catalog.clients[1].canonical_client_id = Some("vscode".into());
        let ids = &mut routes.catalog.clients[0].identifiers;
        ids.macos_bundle_ids.clear();
        ids.macos_bundle_prefixes.push("com.bundle".into());
        ids.linux_program_names.clear();
        ids.linux_desktop_ids.push("editor".into());
        let count = |r: &AppStyleRouting, host| RoutingIndex::new(r, "en", host).members.len();
        assert_eq!(count(&routes, DesktopPlatform::MacOs), 0);
        assert_eq!(count(&routes, DesktopPlatform::Windows), 1);
        assert_eq!(count(&routes, DesktopPlatform::Linux), 1);
        routes.catalog.clients[0]
            .identifiers
            .installed_web_app_names
            .push("Editor".into());
        assert_eq!(count(&routes, DesktopPlatform::MacOs), 1);
    }

    #[test]
    fn resolve_default_pack_prefers_matching_enabled_id_and_handles_missing() {
        let base = crate::builtin_intent_pack();
        let a = StylePack {
            id: "a".into(),
            enabled: true,
            active: false,
            ..base.clone()
        };
        let b = StylePack {
            id: "b".into(),
            enabled: true,
            active: true,
            ..base.clone()
        };
        let disabled = StylePack {
            id: "c".into(),
            enabled: false,
            active: false,
            ..base
        };
        let styles = vec![a, b, disabled];
        assert_eq!(
            resolve_default_pack(&styles, "a").map(|p| p.id.as_str()),
            Some("a")
        );
        assert_eq!(
            resolve_default_pack(&styles, "c").map(|p| p.id.as_str()),
            Some("b")
        );
        assert_eq!(
            resolve_default_pack(&styles, "missing").map(|p| p.id.as_str()),
            Some("b")
        );
        assert!(resolve_default_pack(&[], "missing").is_none());
    }
}
