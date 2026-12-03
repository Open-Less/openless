//! On-demand pagination for growing view-model collections.

use eframe::egui;
use openless_linux_egui::{fmt_l10n, tr_l10n, Lang};
use serde::{Deserialize, Serialize};

use super::layout::{self, ButtonKind};
use super::theme;
use super::view_model::{
    CorrectionRule, FrontendAction, FrontendViewModel, HistoryEntry, MarketplacePack, StylePack,
    VocabEntry,
};

pub const PAGE_MAX_ITEMS: usize = 200;

/// Reads `OPENLESS_UI_PAGE_ITEMS`, defaulting to `PAGE_MAX_ITEMS`.
pub fn page_limit() -> usize {
    std::env::var("OPENLESS_UI_PAGE_ITEMS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(PAGE_MAX_ITEMS)
}

/// Slices `items[offset..]` up to `limit` items.
pub fn slice_page<T: Clone>(items: &[T], offset: usize, limit: usize) -> Vec<T> {
    items.iter().skip(offset).take(limit).cloned().collect()
}

pub const AUTO_LOAD_MAX_ITEMS: usize = 5_000;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Collection {
    History,
    Vocabulary,
    CorrectionRules,
    Marketplace,
    StylePacks,
}

impl Collection {
    pub fn tag(self) -> &'static str {
        match self {
            Collection::History => "history",
            Collection::Vocabulary => "vocabulary",
            Collection::CorrectionRules => "correction_rules",
            Collection::Marketplace => "marketplace",
            Collection::StylePacks => "style_packs",
        }
    }

    pub fn loaded(self, view_model: &FrontendViewModel) -> usize {
        match self {
            Collection::History => view_model.history_entries.len(),
            Collection::Vocabulary => view_model.vocab_entries.len(),
            Collection::CorrectionRules => view_model.vocab_rules.len(),
            Collection::Marketplace => view_model.marketplace_packs.len(),
            Collection::StylePacks => view_model.style_packs.len(),
        }
    }

    pub fn total(self, view_model: &FrontendViewModel) -> usize {
        match self {
            Collection::History => view_model.history_list_total,
            Collection::Vocabulary => view_model.vocab_total,
            Collection::CorrectionRules => view_model.correction_rule_total,
            Collection::Marketplace => view_model.marketplace_total,
            Collection::StylePacks => view_model.style_pack_total,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum CollectionItems {
    History(Vec<HistoryEntry>),
    Vocabulary(Vec<VocabEntry>),
    CorrectionRules(Vec<CorrectionRule>),
    Marketplace(Vec<MarketplacePack>),
    StylePacks(Vec<StylePack>),
}

impl CollectionItems {
    pub fn collection(&self) -> Collection {
        match self {
            CollectionItems::History(_) => Collection::History,
            CollectionItems::Vocabulary(_) => Collection::Vocabulary,
            CollectionItems::CorrectionRules(_) => Collection::CorrectionRules,
            CollectionItems::Marketplace(_) => Collection::Marketplace,
            CollectionItems::StylePacks(_) => Collection::StylePacks,
        }
    }
}

impl FrontendViewModel {
    /// Applies a fetched page at `offset`, truncating stale suffixes or dropping out-of-order pages.
    pub fn apply_page(
        &mut self,
        collection: Collection,
        offset: usize,
        total: usize,
        items: CollectionItems,
    ) -> bool {
        if items.collection() != collection {
            log::warn!(
                "[ui-client] page for {} carried {} items; ignored",
                collection.tag(),
                items.collection().tag()
            );
            return false;
        }
        let loaded = collection.loaded(self);
        if offset > loaded {
            log::debug!(
                "[ui-client] {} page at {offset} arrived with only {loaded} loaded; ignored",
                collection.tag()
            );
            return false;
        }
        let changed = match (collection, items) {
            (Collection::History, CollectionItems::History(items)) => {
                rewrite(&mut self.history_entries, offset, items)
            }
            (Collection::Vocabulary, CollectionItems::Vocabulary(items)) => {
                rewrite(&mut self.vocab_entries, offset, items)
            }
            (Collection::CorrectionRules, CollectionItems::CorrectionRules(items)) => {
                rewrite(&mut self.vocab_rules, offset, items)
            }
            (Collection::Marketplace, CollectionItems::Marketplace(items)) => {
                rewrite(&mut self.marketplace_packs, offset, items)
            }
            (Collection::StylePacks, CollectionItems::StylePacks(items)) => {
                rewrite(&mut self.style_packs, offset, items)
            }
            _ => false,
        };
        match collection {
            Collection::History => self.history_list_total = total,
            Collection::Vocabulary => self.vocab_total = total,
            Collection::CorrectionRules => self.correction_rule_total = total,
            Collection::Marketplace => self.marketplace_total = total,
            Collection::StylePacks => self.style_pack_total = total,
        }
        changed
    }
}

fn rewrite<T>(list: &mut Vec<T>, offset: usize, items: Vec<T>) -> bool {
    if items.is_empty() && offset == list.len() {
        return false;
    }
    list.truncate(offset);
    list.extend(items);
    true
}

/// Renders the "loaded X / Y" footer and load-more button (or spinner when `auto` is set).
pub fn load_more_footer(
    ui: &mut egui::Ui,
    lang: Lang,
    collection: Collection,
    view_model: &FrontendViewModel,
    auto: bool,
    actions: &mut Vec<FrontendAction>,
) {
    let loaded = collection.loaded(view_model);
    let total = collection.total(view_model);
    if total <= loaded {
        return;
    }
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::hover());
    let progress = fmt_l10n(lang, "common.loaded_of_total", &[&loaded, &total]);
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(
        egui::pos2(rect.left() + 2.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &progress,
        egui::FontId::proportional(11.0),
        theme::INK_4,
    );
    if auto && loaded < AUTO_LOAD_MAX_ITEMS {
        painter.text(
            egui::pos2(rect.right() - 2.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            tr_l10n(lang, "common.loading"),
            egui::FontId::proportional(11.0),
            theme::INK_4,
        );
        actions.push(FrontendAction::LoadMore {
            collection,
            offset: loaded,
        });
        return;
    }
    let more = tr_l10n(lang, "common.load_more");
    let button_width = layout::text_width(ui, more, 12.5) + 30.0;
    let button_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - button_width, rect.top() + 3.0),
        egui::vec2(button_width, 28.0),
    );
    if layout::action_button(ui, button_rect, more, None, ButtonKind::Ghost).clicked() {
        actions.push(FrontendAction::LoadMore {
            collection,
            offset: loaded,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history_entries(count: usize) -> Vec<HistoryEntry> {
        (0..count)
            .map(|index| HistoryEntry {
                id: format!("entry-{index}"),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn a_page_appends_at_the_end() {
        let mut view_model = FrontendViewModel {
            history_entries: history_entries(2),
            ..Default::default()
        };
        let applied = view_model.apply_page(
            Collection::History,
            2,
            5,
            CollectionItems::History(history_entries(3)),
        );

        assert!(applied);
        assert_eq!(view_model.history_entries.len(), 5);
        assert_eq!(view_model.history_list_total, 5);
        assert_eq!(view_model.history_entries[2].id, "entry-0");
        assert_eq!(view_model.history_entries[4].id, "entry-2");
    }

    #[test]
    fn a_late_page_replaces_the_tail_instead_of_duplicating() {
        let mut view_model = FrontendViewModel {
            history_entries: history_entries(5),
            history_list_total: 9,
            ..Default::default()
        };
        let applied = view_model.apply_page(
            Collection::History,
            3,
            9,
            CollectionItems::History(history_entries(2)),
        );

        assert!(applied);
        assert_eq!(view_model.history_entries.len(), 5, "3 + 2");
        assert_eq!(view_model.history_entries[3].id, "entry-0");
    }

    #[test]
    fn a_page_with_a_gap_is_ignored() {
        let mut view_model = FrontendViewModel {
            history_entries: history_entries(2),
            ..Default::default()
        };
        let applied = view_model.apply_page(
            Collection::History,
            4,
            9,
            CollectionItems::History(history_entries(2)),
        );

        assert!(
            !applied,
            "a page with a gap must be dropped and wait for the next snapshot"
        );
        assert_eq!(view_model.history_entries.len(), 2);
    }

    #[test]
    fn a_page_for_another_collection_is_refused() {
        let mut view_model = FrontendViewModel::default();
        let applied = view_model.apply_page(
            Collection::History,
            0,
            1,
            CollectionItems::Vocabulary(Vec::new()),
        );

        assert!(!applied);
        assert!(view_model.history_entries.is_empty());
    }

    #[test]
    fn pages_are_prefixes_of_the_same_list() {
        let items: Vec<String> = (0..5).map(|index| format!("i{index}")).collect();

        assert_eq!(slice_page(&items, 0, 2), vec!["i0", "i1"]);
        assert_eq!(slice_page(&items, 2, 2), vec!["i2", "i3"]);
        assert_eq!(slice_page(&items, 4, 9), vec!["i4"]);
        assert!(slice_page(&items, 9, 2).is_empty());
    }

    #[test]
    fn totals_track_each_collection() {
        let view_model = FrontendViewModel {
            history_entries: history_entries(3),
            history_list_total: 300,
            vocab_entries: Vec::new(),
            vocab_total: 12,
            ..Default::default()
        };

        assert_eq!(Collection::History.loaded(&view_model), 3);
        assert_eq!(Collection::History.total(&view_model), 300);
        assert_eq!(Collection::Vocabulary.loaded(&view_model), 0);
        assert_eq!(Collection::Vocabulary.total(&view_model), 12);
    }

    fn footer_frame(
        ctx: &egui::Context,
        view_model: &FrontendViewModel,
        events: Vec<egui::Event>,
        actions: &mut Vec<FrontendAction>,
    ) -> egui::FullOutput {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 200.0),
                )),
                events,
                ..Default::default()
            },
            |ui| load_more_footer(ui, Lang::En, Collection::History, view_model, true, actions),
        )
    }

    #[test]
    fn footer_auto_loads_before_the_cap() {
        let ctx = egui::Context::default();
        let view_model = FrontendViewModel {
            history_entries: history_entries(4_999),
            history_list_total: 6_000,
            ..Default::default()
        };
        let mut actions = Vec::new();
        footer_frame(&ctx, &view_model, Vec::new(), &mut actions).drop_without_applying_deltas();
        assert!(!actions.is_empty());
        assert!(actions.iter().all(|action| matches!(
            action,
            FrontendAction::LoadMore {
                collection: Collection::History,
                offset: 4_999
            }
        )));
    }

    #[test]
    fn footer_at_or_above_the_cap_offers_a_working_manual_button() {
        for loaded in [5_000, 5_200] {
            let ctx = egui::Context::default();
            let view_model = FrontendViewModel {
                history_entries: history_entries(loaded),
                history_list_total: 6_000,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let output = footer_frame(&ctx, &view_model, Vec::new(), &mut actions);
            assert!(
                actions.is_empty(),
                "automatic loading must stop at {loaded}"
            );
            let label = tr_l10n(Lang::En, "common.load_more");
            let position = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .expect("the manual load button must actually be painted");
            output.drop_without_applying_deltas();

            footer_frame(
                &ctx,
                &view_model,
                vec![egui::Event::PointerMoved(position)],
                &mut actions,
            )
            .drop_without_applying_deltas();
            for pressed in [true, false] {
                footer_frame(
                    &ctx,
                    &view_model,
                    vec![egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    &mut actions,
                )
                .drop_without_applying_deltas();
            }
            assert!(matches!(
                actions.as_slice(),
                [FrontendAction::LoadMore {
                    collection: Collection::History,
                    offset
                }] if *offset == loaded
            ));
        }
    }

    #[test]
    fn footer_draws_nothing_when_every_item_is_loaded() {
        for loaded in [200, 201] {
            let ctx = egui::Context::default();
            let view_model = FrontendViewModel {
                history_entries: history_entries(loaded),
                history_list_total: 200,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let output = footer_frame(&ctx, &view_model, Vec::new(), &mut actions);
            assert!(actions.is_empty());
            assert!(output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
    }
}
