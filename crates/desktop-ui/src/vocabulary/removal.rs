use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Removal {
    Word(String),
    Rule(String),
}

impl Removal {
    pub(super) fn present(&self, store: &Store) -> bool {
        match self {
            Self::Word(id) => store.words.iter().any(|word| word.id == *id),
            Self::Rule(id) => store.rules.iter().any(|rule| rule.id == *id),
        }
    }
}

fn delete_words(
    core: &OpenLessBackend,
    group: Option<VocabPreset>,
    ids: &HashSet<String>,
    indexes: &HashSet<usize>,
) -> anyhow::Result<()> {
    if let Some(group) = group {
        let mut draft = group.clone();
        draft.phrases = group
            .phrases
            .iter()
            .enumerate()
            .filter(|(i, _)| !indexes.contains(i))
            .map(|(_, phrase)| phrase.clone())
            .collect();
        core.write_vocabulary_group(Some(group), draft)?;
    } else {
        core.remove_vocabulary_entries(ids)?;
    }
    Ok(())
}

// UniformList fixes row origins to its stride. During the exit only, put the
// visible rows in a flowing column and keep the same handle and scroll range.
pub(super) fn collapsing_rows(
    id: &'static str,
    palette: Palette,
    handle: &UniformListScrollHandle,
    count: usize,
    stride: Pixels,
    rows: impl FnOnce(std::ops::Range<usize>) -> Vec<ListDeleteCollapse>,
) -> OverlayScroll {
    let scroll = handle.0.borrow().base_handle.clone();
    let start = ((-scroll.offset().y / stride).floor() as usize).min(count);
    let visible = (scroll.bounds().size.height / stride).ceil() as usize + 2;
    let end = (start + visible).min(count);
    let body = col()
        .child(div().flex_shrink_0().h(stride * start))
        .children(rows(start..end))
        .child(div().flex_shrink_0().h(stride * (count - end)));
    OverlayScroll::new(id, palette, body)
        .track_scroll(&scroll)
        .flex_1()
}

impl Vocabulary {
    fn apply_store(&mut self, data: Store) {
        self.data = data;
        self.error = None;
        self.loaded = true;
        self.previous = None;
        let ids = self
            .data
            .words
            .iter()
            .map(|w| w.id.as_str())
            .collect::<HashSet<_>>();
        self.selected.retain(|key| ids.contains(key.as_str()));
    }

    pub(super) fn finish_removal(&mut self, target: &Removal) {
        if self.removal.as_ref() == Some(target) {
            self.removal = None;
            if let Some(data) = self.staged.take() {
                self.apply_store(data);
            }
        }
    }

    fn collapsing(&self, target: &Removal) -> bool {
        self.staged.is_some() && self.removal.as_ref() == Some(target)
    }
}

impl Workspace {
    pub(super) fn receive_vocabulary(&mut self, data: Store, cx: &mut Context<Self>) {
        let v = &mut self.vocabulary;
        if v.data.active != data.active {
            v.removal = None;
            v.staged = None;
            v.exit_selection();
            v.filter = 0;
            v.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.ui.clear_search();
        }
        // Only animate a deletion once storage confirms it. A virtual row can
        // scroll out of view, so releasing the snapshot cannot depend on paint.
        if let Some(target) = v.removal.clone().filter(|item| !item.present(&data)) {
            if v.staged.replace(data).is_none() {
                let duration = crate::motion::config().scale_ms(crate::motion::DURATION_MD_EXIT_MS);
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(duration as u64 + 80))
                        .await;
                    let _ = view.update(cx, |s, cx| {
                        if s.vocabulary.collapsing(&target) {
                            s.vocabulary.finish_removal(&target);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        } else {
            if v.staged.is_some() {
                v.removal = None;
                v.staged = None;
            }
            v.apply_store(data);
        }
    }

    pub(super) fn vocabulary_removal(
        &self,
        target: Removal,
        body: impl IntoElement,
        cx: &Context<Self>,
    ) -> ListDeleteCollapse {
        let weak = cx.weak_entity();
        let id = match &target {
            Removal::Word(key) => format!("collapse-word-{key}"),
            Removal::Rule(key) => format!("collapse-rule-{key}"),
        };
        ListDeleteCollapse::new(
            SharedString::from(id),
            self.vocabulary.collapsing(&target),
            body,
            move |_, cx| {
                let _ = weak.update(cx, |s, cx| {
                    s.vocabulary.finish_removal(&target);
                    cx.notify();
                });
            },
        )
    }

    pub(super) fn word_delete_trigger(
        &self,
        word: &DictionaryEntry,
        trigger: Stateful<Div>,
        cx: &Context<Self>,
    ) -> AnyElement {
        if self.vocabulary.removal.is_some() {
            return trigger.opacity(0.42).cursor_default().into_any_element();
        }
        let id = word.id.clone();
        let title = self
            .lang
            .fmt("vocab.deleteWord", &[("phrase", word.phrase.clone())]);
        Popconfirm::new(
            SharedString::from(format!("delete-word-{id}")),
            self.p,
            trigger,
            title,
            self.t("common.delete"),
            self.t("common.cancel"),
            self.click(cx, move |s, _, cx| {
                if s.vocabulary.removal.is_some() {
                    return;
                }
                let Some(index) = s
                    .vocabulary
                    .data
                    .words
                    .iter()
                    .position(|entry| entry.id == id)
                else {
                    return;
                };
                let target = Removal::Word(id.clone());
                s.vocabulary.removal = Some(target.clone());
                let group = s.vocabulary.data.current().cloned();
                let core = s.desktop.core.clone();
                let keys = HashSet::from([id.clone()]);
                s.work(
                    cx,
                    async move { delete_words(&core, group, &keys, &[index].into()) },
                    move |s, result, cx| match result {
                        Ok(()) => {
                            s.vocabulary.exit_selection();
                            s.toast(s.t("vocab.deleted"), false, cx);
                            if s.vocabulary.removal.as_ref() == Some(&target)
                                && s.vocabulary.staged.is_none()
                            {
                                s.refresh_vocabulary(cx);
                            }
                        }
                        Err(error) => {
                            s.vocabulary.finish_removal(&target);
                            s.toast(error.to_string(), true, cx);
                        }
                    },
                );
            }),
        )
        .description(self.t("vocabulary.deleteSingleHint"))
        .into_any_element()
    }

    pub(super) fn remove_words(
        &mut self,
        ids: HashSet<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        let group = self.vocabulary.data.current().cloned();
        let indexes: HashSet<_> = self
            .vocabulary
            .data
            .words
            .iter()
            .enumerate()
            .filter_map(|(i, word)| ids.contains(&word.id).then_some(i))
            .collect();
        self.destructive(
            self.lang.count("vocab.deleteSelected", ids.len()),
            self.t("vocab.deleteScope"),
            self.t("common.delete"),
            w,
            cx,
            move |s, _, cx| {
                let core = s.desktop.core.clone();
                let expected = group.clone();
                let ids = ids.clone();
                let indexes = indexes.clone();
                s.save_dialog(
                    cx,
                    async move { delete_words(&core, expected, &ids, &indexes) },
                    |s, _, cx| {
                        s.vocabulary.exit_selection();
                        s.toast(s.t("vocab.deleted"), false, cx);
                    },
                );
            },
        );
    }
}

#[cfg(test)]
mod removal_tests {
    use super::{Removal, Store, Vocabulary};

    #[test]
    fn single_word_confirmation_has_its_own_explanation_in_every_locale() {
        for &(code, _) in crate::locale::LANGUAGES {
            let lang = crate::locale::Language::new(code);
            let hint = lang.find("vocabulary.deleteSingleHint").unwrap();
            assert!(!hint.is_empty() && !hint.contains("{{"), "{code}");
            assert_ne!(hint, lang.t("vocab.deleteScope"), "{code}");
        }
    }

    #[test]
    fn stale_collapse_cannot_replace_a_new_snapshot_or_delete_a_different_kind() {
        let target = Removal::Word("id".into());
        let mut view = Vocabulary {
            removal: Some(target.clone()),
            staged: Some(Store::default()),
            ..Default::default()
        };
        assert!(view.collapsing(&target));
        for other in [Removal::Rule("id".into()), Removal::Word("other".into())] {
            view.finish_removal(&other);
            assert!(view.collapsing(&target));
            assert!(!view.loaded);
        }
        view.finish_removal(&target);
        assert!(view.loaded && view.staged.is_none() && view.removal.is_none());
        assert!(!view.collapsing(&target));
    }
}
