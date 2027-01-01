//! Marketplace queries combine public results and optional account data.
use crate::domains::{
    MarketplaceLikeResult, MarketplaceListItem as Item, MarketplaceMyPackItem, MarketplaceQuery,
};
use crate::{BackendError, BackendErrorCode, OpenLessBackend, StylePack, UserPreferences};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarketTab {
    #[default]
    Popular,
    Newest,
    Liked,
    Mine,
}

impl MarketTab {
    pub fn requires_login(self) -> bool {
        matches!(self, Self::Liked | Self::Mine)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Review {
    Approved,
    Rejected,
    Pending,
}

impl UserPreferences {
    pub fn marketplace_login(&self) -> Option<&str> {
        let login = self.marketplace_dev_login.trim();
        (!login.is_empty()).then_some(login)
    }
}

pub enum PublishPlan<'a> {
    SignIn,
    CreatePack,
    Choose {
        selected: &'a str,
        candidates: Vec<&'a StylePack>,
    },
}

impl<'a> PublishPlan<'a> {
    pub fn prepare(prefs: &UserPreferences, styles: &'a [StylePack], requested: &str) -> Self {
        if prefs.marketplace_login().is_none() {
            return Self::SignIn;
        }
        let candidates: Vec<_> = styles.iter().filter(|pack| pack.is_editable()).collect();
        let Some(&first) = candidates.first() else {
            return Self::CreatePack;
        };
        let selected = candidates
            .iter()
            .copied()
            .find(|p| p.id == requested)
            .unwrap_or(first);
        Self::Choose {
            selected: &selected.id,
            candidates,
        }
    }
}

#[derive(Default)]
pub struct MarketplaceCatalog {
    pub items: Vec<Item>,
    pub signed_in: bool,
    liked: HashSet<String>,
    owned: PublishedPacks,
}

#[derive(Default)]
struct PublishedPacks {
    items: Vec<Item>,
    states: HashMap<String, String>,
}

impl FromIterator<MarketplaceMyPackItem> for PublishedPacks {
    fn from_iter<T: IntoIterator<Item = MarketplaceMyPackItem>>(rows: T) -> Self {
        let mut states = HashMap::new();
        let items = rows
            .into_iter()
            .map(|row| {
                states.insert(row.summary.id.clone(), row.state);
                row.summary
            })
            .collect();
        Self { items, states }
    }
}

enum Account {
    Unavailable,
    SignedOut,
    SignedIn {
        liked: Option<HashSet<String>>,
        owned: Option<PublishedPacks>,
    },
}

pub struct CatalogUpdate {
    items: Vec<Item>,
    account: Account,
}

impl OpenLessBackend {
    pub async fn marketplace_catalog(&self) -> Result<CatalogUpdate, BackendError> {
        let service = &self.services().marketplace;
        let query = MarketplaceQuery {
            query: None,
            sort: Some("popular".into()),
            limit: Some(50),
        };
        let (items, auth) = tokio::join!(service.list(query), self.github_auth_status());
        let items = items?;
        let account = match auth {
            Err(_) => Account::Unavailable,
            Ok(status) if !status.signed_in => Account::SignedOut,
            Ok(_) => {
                let (liked, owned) = tokio::join!(service.my_likes(), service.my_packs());
                Account::SignedIn {
                    liked: liked.ok().map(|ids| ids.into_iter().collect()),
                    owned: owned.ok().map(|rows| rows.into_iter().collect()),
                }
            }
        };
        Ok(CatalogUpdate { items, account })
    }

    pub async fn download_marketplace_archive(
        &self,
        id: String,
        destination: &Path,
    ) -> Result<(), BackendError> {
        let data = self.services().marketplace.download_archive(id).await?;
        openless_application::desktop_files::publish(destination, &data)
            .map_err(|error| BackendError::new(BackendErrorCode::Persistence, error.to_string()))
    }
}

impl Item {
    pub fn installed_in(&self, styles: &[StylePack]) -> bool {
        styles.iter().any(|pack| {
            pack.id == self.id || pack.origin_pack_id.as_deref() == Some(self.id.as_str())
        })
    }
}

impl MarketplaceCatalog {
    /// A failed private endpoint must not erase previously fetched account data.
    pub fn apply(&mut self, update: CatalogUpdate) {
        self.items = update.items;
        match update.account {
            Account::SignedIn { liked, owned } => {
                self.signed_in = true;
                if let Some(values) = liked {
                    self.liked = values;
                }
                if let Some(values) = owned {
                    self.owned = values;
                }
            }
            Account::SignedOut => {
                self.signed_in = false;
                self.liked.clear();
                self.owned = PublishedPacks::default();
            }
            Account::Unavailable => {}
        }
    }

    pub fn summaries(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().chain(self.owned.items.iter())
    }

    pub fn can_withdraw(&self, id: &str) -> bool {
        self.signed_in && self.owned.states.contains_key(id)
    }

    pub fn remove_withdrawn(&mut self, id: &str) {
        self.items.retain(|item| item.id != id);
        self.owned.items.retain(|item| item.id != id);
        self.owned.states.remove(id);
        self.liked.remove(id);
    }

    pub fn state(&self, id: &str) -> Option<&str> {
        self.owned.states.get(id).map(String::as_str)
    }

    pub fn review(&self, id: &str) -> Option<Review> {
        self.state(id).map(|state| match state {
            "approved" | "published" => Review::Approved,
            "rejected" => Review::Rejected,
            _ => Review::Pending,
        })
    }

    pub fn is_liked(&self, id: &str) -> bool {
        self.liked.contains(id)
    }

    pub fn apply_like(&mut self, id: &str, result: &MarketplaceLikeResult) {
        if result.already_liked {
            self.liked.insert(id.to_owned());
        } else {
            self.liked.remove(id);
        }
        for row in self.items.iter_mut().chain(self.owned.items.iter_mut()) {
            if row.id == id {
                row.like_count = result.like_count;
            }
        }
    }

    pub fn query(&self, tab: MarketTab, query: &str) -> Vec<Item> {
        if tab.requires_login() && !self.signed_in {
            return Vec::new();
        }
        let needle = query.trim().to_lowercase();
        let matches = |item: &&Item| matches_market_query(item, &needle);
        match tab {
            MarketTab::Popular => self.items.iter().filter(matches).cloned().collect(),
            MarketTab::Newest => {
                let mut out: Vec<_> = self.items.iter().filter(matches).cloned().collect();
                out.sort_by(|a, b| {
                    recency_key(b)
                        .cmp(recency_key(a))
                        .then_with(|| b.updated_at.cmp(&a.updated_at))
                        .then_with(|| a.id.cmp(&b.id))
                });
                out
            }
            MarketTab::Liked => {
                let mut seen = HashSet::new();
                self.summaries()
                    .filter(|item| self.liked.contains(&item.id) && seen.insert(item.id.as_str()))
                    .filter(matches)
                    .cloned()
                    .collect()
            }
            MarketTab::Mine => {
                let mut out: Vec<_> = self.owned.items.iter().filter(matches).cloned().collect();
                out.sort_by(|a, b| {
                    b.updated_at
                        .cmp(&a.updated_at)
                        .then_with(|| recency_key(b).cmp(recency_key(a)))
                        .then_with(|| a.id.cmp(&b.id))
                });
                out
            }
        }
    }
}

fn matches_market_query(item: &Item, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    item.name.to_lowercase().contains(needle)
        || item.description.to_lowercase().contains(needle)
        || item.author_login.to_lowercase().contains(needle)
        || item.tags.iter().any(|t| t.to_lowercase().contains(needle))
}

fn recency_key(item: &Item) -> &str {
    if !item.published_at.is_empty() {
        item.published_at.as_str()
    } else {
        item.updated_at.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pack(id: &str, name: &str, published_at: &str, likes: i64) -> Item {
        Item {
            id: id.into(),
            slug: id.into(),
            name: name.into(),
            description: format!("Desc for {name}"),
            author_login: "alice".into(),
            version: "1.0.0".into(),
            base_mode: "light".into(),
            tags: vec!["writing".into()],
            like_count: likes,
            download_count: 10,
            published_at: published_at.into(),
            updated_at: published_at.into(),
            origin_pack_id: None,
            origin_author_login: None,
        }
    }

    #[test]
    fn marketplace_tabs_derive_locally_without_refetching() {
        let items = vec![
            pack("a", "Popular Pack", "2026-01-01T00:00:00Z", 50),
            pack("b", "Newest Pack", "2026-03-01T00:00:00Z", 10),
            pack("c", "Mid Pack", "2026-02-01T00:00:00Z", 30),
        ];
        let my_packs = vec![pack("mine-1", "My Draft", "2026-04-01T00:00:00Z", 1)];
        let mut liked = HashSet::new();
        liked.insert("c".to_string());
        liked.insert("mine-1".to_string());

        let mut catalog = MarketplaceCatalog {
            items,
            signed_in: true,
            liked,
            owned: my_packs
                .into_iter()
                .map(|summary| MarketplaceMyPackItem {
                    summary,
                    state: "published".into(),
                })
                .collect(),
        };

        // Popular keeps server order
        let pop = catalog.query(MarketTab::Popular, "");
        assert_eq!(
            pop.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );

        // Newest sorts descending by published_at
        let newest = catalog.query(MarketTab::Newest, "");
        assert_eq!(
            newest.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );

        // Liked filters locally across catalog + my_packs
        let favs = catalog.query(MarketTab::Liked, "");
        assert_eq!(
            favs.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["c", "mine-1"]
        );

        // My published uses prefetched my_packs locally
        let own = catalog.query(MarketTab::Mine, "");
        assert_eq!(
            own.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["mine-1"]
        );

        // Local search filters any tab immediately
        let searched = catalog.query(MarketTab::Newest, "mid");
        assert_eq!(
            searched.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["c"]
        );
        catalog.signed_in = false;
        assert!(catalog.query(MarketTab::Liked, "").is_empty());
        assert!(catalog.query(MarketTab::Mine, "").is_empty());
    }

    #[test]
    fn failed_account_reads_preserve_cached_parts_but_sign_out_removes_them() {
        let item = pack("first", "First", "2026-01-01", 1);
        let mut catalog = MarketplaceCatalog::default();
        let update = |account| CatalogUpdate {
            items: vec![item.clone()],
            account,
        };
        catalog.apply(update(Account::SignedIn {
            liked: Some(HashSet::from([item.id.clone()])),
            owned: Some(
                [MarketplaceMyPackItem {
                    summary: item.clone(),
                    state: "approved".into(),
                }]
                .into_iter()
                .collect(),
            ),
        }));
        catalog.apply(update(Account::Unavailable));
        assert!(catalog.is_liked("first"));
        assert!(catalog.can_withdraw("first"));
        catalog.apply(update(Account::SignedIn {
            liked: Some(HashSet::new()),
            owned: None,
        }));
        assert!(!catalog.is_liked("first"));
        assert_eq!(catalog.review("first"), Some(Review::Approved));
        catalog.apply_like(
            "first",
            &MarketplaceLikeResult {
                like_count: 2,
                already_liked: true,
            },
        );
        assert_eq!(catalog.query(MarketTab::Liked, "").len(), 1);
        assert_eq!(catalog.query(MarketTab::Mine, "")[0].like_count, 2);
        assert_eq!(catalog.query(MarketTab::Popular, "")[0].like_count, 2);
        catalog.apply(update(Account::SignedOut));
        assert!(!catalog.is_liked("first"));
        assert!(!catalog.can_withdraw("first"));
        assert_eq!(catalog.review("first"), None);
    }

    #[test]
    fn publication_requires_login_and_an_editable_pack() {
        let mut prefs = UserPreferences::default();
        let mut styles = crate::builtin_style_packs();
        assert!(matches!(
            PublishPlan::prepare(&prefs, &styles, ""),
            PublishPlan::SignIn
        ));
        prefs.marketplace_dev_login = "dev".into();
        assert!(matches!(
            PublishPlan::prepare(&prefs, &styles, ""),
            PublishPlan::CreatePack
        ));
        styles.push(StylePack {
            id: "a".into(),
            ..Default::default()
        });
        styles.push(StylePack {
            id: "b".into(),
            ..Default::default()
        });
        for (id, expected) in [("b", "b"), ("missing", "a")] {
            let PublishPlan::Choose {
                selected,
                candidates,
            } = PublishPlan::prepare(&prefs, &styles, id)
            else {
                panic!("expected authoring choices");
            };
            assert_eq!(selected, expected);
            assert_eq!(candidates.len(), 2);
        }
    }
}
