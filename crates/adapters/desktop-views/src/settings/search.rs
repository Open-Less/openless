use super::*;
use openless_facade::{assist::*, credentials::ProtectedInput};

pub(super) struct Draft {
    revision: Revision,
    settings: SearchSettings,
    secret: String,
    generation: u64,
}
impl Desktop {
    pub(super) fn edit_search(&mut self) {
        let generation = self.new_id();
        self.settings.web = self.preferences().map(|p| Draft {
            revision: p.revision,
            settings: p.settings.desktop.search.clone(),
            secret: String::new(),
            generation,
        });
    }
    fn change_search(&mut self, mutate: impl FnOnce(&mut Draft)) {
        let id = self.new_id();
        if let Some(draft) = &mut self.settings.web {
            draft.generation = id;
            mutate(draft)
        }
    }
    fn save_search(&mut self) {
        let Some(draft) = &mut self.settings.web else {
            return;
        };
        let secret = (!draft.secret.is_empty()).then(|| {
            ProtectedInput(
                std::mem::take(&mut draft.secret)
                    .into_bytes()
                    .into_boxed_slice(),
            )
        });
        let generation = draft.generation;
        let command = Command::ConfigureSearch {
            expected_revision: draft.revision,
            settings: draft.settings.clone(),
            secret,
        };
        self.submit(command, move |d, _, _| {
            if d.settings
                .web
                .as_ref()
                .is_some_and(|v| v.generation == generation)
            {
                d.notice("common.saved");
                d.query(
                    || SnapshotRequest::Preferences,
                    move |d, p| {
                        if let Projection::Preferences(saved) = p
                            && let Some(e) = &mut d.settings.web
                            && e.generation == generation
                        {
                            e.revision = saved.revision;
                            e.settings = saved.settings.desktop.search.clone()
                        }
                    },
                );
            }
        })
    }
    pub(super) fn web_search(&self, u: &Ui) -> Vec<Control> {
        let Some(draft) = &self.settings.web else {
            return vec![u.loading()];
        };
        let settings = &draft.settings;
        use SearchService::*;
        let entries = [
            (Free, "desktop.searchFree"),
            (Hybrid, "desktop.searchHybrid"),
            (FreeSerp, "search.freeSerp"),
            (Bing, "search.bing"),
            (Tavily, "search.tavily"),
            (Brave, "search.brave"),
            (Searx, "search.searx"),
            (Off, "desktop.searchOff"),
        ];
        let mut items = vec![
            u.picker(
                "desktop.searchProvider",
                entries
                    .into_iter()
                    .map(|(id, key)| (id, u.t(key)))
                    .collect(),
                &settings.service,
                |d, v| {
                    d.change_search(|draft| {
                        if v != draft.settings.service {
                            draft.secret.clear();
                            draft.settings.credential = None;
                            draft.settings.endpoint = None;
                            draft.settings.service = v;
                        }
                    })
                },
            ),
        ];
        match settings.service {
            Searx => items.push(u.field(
                "desktop.searchEndpoint",
                settings.endpoint.as_deref().unwrap_or_default(),
                |d, v| d.change_search(|e| e.settings.endpoint = (!v.is_empty()).then_some(v)),
            )),
            Hybrid | Brave | Tavily => {
                if settings.service == Hybrid {
                    items.push(u.hint("desktop.searchCaution"))
                }
                items.push(u.editor(
                    "search-secret",
                    "settings.providers.apiKeyLabel",
                    &draft.secret,
                    Field::Secret,
                    |d, v| d.change_search(|e| e.secret = v),
                ));
            }
            _ => {}
        }
        items.push(u.footer(vec![
            u.button("desktop.discard", Button::Secondary, Self::edit_search),
            u.button("channelEditor.save", Button::Primary, Self::save_search),
        ]));
        vec![self.settings_rows(u, items)]
    }
}
