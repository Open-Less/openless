use super::*;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Portraits {
    visible: HashMap<Id, String>,
    fetching: HashSet<String>,
    images: HashMap<String, Option<Arc<[u8]>>>,
}

impl Portraits {
    pub(super) fn clear_visible(&mut self) {
        self.visible.clear()
    }
}
fn hsl(h: f32, s: f32, l: f32) -> u32 {
    let channel = |n: f32| {
        let k = (n + h / 30.) % 12.;
        let radius = s * l.min(1. - l);
        ((l - radius * (k - 3.).min(9. - k).clamp(-1., 1.)) * 255.).round() as u32
    };
    (channel(0.) << 16) | (channel(8.) << 8) | channel(4.)
}
fn monogram(u: &Ui, login: &str) -> Control {
    let mut hash = DefaultHasher::new();
    login.to_ascii_lowercase().hash(&mut hash);
    let hue = (hash.finish() % 360) as f32;
    let (fill, ink) = match u.theme {
        Theme::Dark => (hsl(hue, 0.42, 0.28), hsl(hue, 0.72, 0.84)),
        Theme::Light => (hsl(hue, 0.55, 0.92), hsl(hue, 0.58, 0.34)),
    };
    let initial = login
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    u.row(vec![u.text(initial, 9.6, Weight::Semibold, ink)])
        .size(20., 20.)
        .fill(fill)
        .round(10.)
        .justify(Justify::Center)
}

impl Desktop {
    pub(super) fn author_line(&self, u: &Ui, item: &MarketplaceListing, preview: bool) -> Control {
        let user = &item.author.username;
        let value = item.version.as_ref().map_or_else(
            || format!("@{user}"),
            |version| format!("@{user} · v{version}"),
        );
        let login = user.to_ascii_lowercase();
        let image = self
            .market
            .avatars
            .images
            .get(&login)
            .and_then(Option::as_ref);
        let avatar = if let Some(data) = image {
            u.passive("", Kind::Png(data.clone()))
                .size(20., 20.)
                .round(10.)
                .style(|l| l.clip = true)
        } else {
            monogram(u, user)
        };
        u.live(
            ("avatar", preview, &item.id.0),
            "",
            Kind::Group(
                Axis::Row,
                vec![
                    avatar,
                    u.text(value, 12., Weight::Medium, u.p.muted)
                        .lines(1)
                        .grow(),
                ],
            ),
            move |d, event| {
                if let Intent::Visibility(id, visible) = event {
                    let portraits = &mut d.market.avatars;
                    if visible {
                        portraits.visible.insert(id, login.clone());
                    } else {
                        portraits.visible.remove(&id);
                    }
                    d.load_avatars();
                }
            },
        )
        .height(20.)
        .gap(6.)
        .align(Align::Center)
        .style(|l| l.visibility_input = true)
    }
    pub(super) fn load_avatars(&mut self) {
        if self.nav.page != Route::Marketplace || self.main_hidden {
            return;
        }
        loop {
            let q = &mut self.market.avatars;
            if q.fetching.len() >= 4 {
                break;
            }
            let Some(login) = q
                .visible
                .values()
                .find(|s| !q.fetching.contains(*s) && !q.images.contains_key(*s))
                .cloned()
            else {
                break;
            };
            q.fetching.insert(login.clone());
            let fail = login.clone();
            let owner = self.market.owner;
            self.start_tracked(
                Command::Marketplace(MarketplaceCommand::Avatar(login.clone())),
                move |d| d.resolve_avatar(owner, fail, None),
                |_, _| {},
                move |d, _, result| {
                    let data = if let Ok(OperationOutput::Avatar(bytes)) = result {
                        Some(Arc::from(bytes))
                    } else {
                        None
                    };
                    d.resolve_avatar(owner, login, data)
                },
            );
        }
    }
    fn resolve_avatar(&mut self, owner: u64, login: String, data: Option<Arc<[u8]>>) {
        if self.market.owner != owner {
            return;
        }
        let q = &mut self.market.avatars;
        q.fetching.remove(&login);
        q.images.insert(login, data);
        self.load_avatars()
    }
}
