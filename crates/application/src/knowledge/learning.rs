//! Observation is tied to one confirmed insertion and one permission grant.
//! Only explicit history reviews persist. A passive offer has its own clock.
use super::*;
use crate::document::Grant;
use openless_domain_knowledge::expression;
use openless_lifecycle_contract::VocabularyLearningSettings;

#[derive(Clone)]
struct Offer {
    row: KnowledgeSuggestion,
    grant: Grant,
    until: MonotonicTick,
    disabled: tokio::sync::watch::Receiver<()>,
}
impl Offer {
    fn active(&self, now: MonotonicTick) -> bool {
        now < self.until && !self.grant.expired() && !self.disabled.has_changed().unwrap_or(true)
    }
}
#[derive(Default)]
pub(crate) struct Offers(std::sync::Mutex<Vec<Offer>>);
impl Offers {
    pub(crate) fn visible(&self, state: &mut KnowledgeState, now: MonotonicTick) {
        let current = self.0.lock().unwrap();
        state.suggestions.retain(|s| {
            s.record.is_some()
                || current
                    .iter()
                    .any(|item| item.row == *s && item.active(now))
        })
    }
}

pub(super) struct Options {
    pub vocabulary: bool,
    pub expression: bool,
    pub settings: VocabularyLearningSettings,
}
impl Core {
    pub(super) fn learning_options(&self) -> Option<Options> {
        let p = self.preferences.borrow();
        let capture = &p.as_ref()?.capture;
        Some(Options {
            vocabulary: capture.vocabulary_learning,
            expression: capture.expression_learning_enabled,
            settings: capture.vocabulary_learning_settings,
        })
    }
    pub(super) async fn learn_expression(
        &self,
        record: RecordId,
        before: &str,
        after: &str,
    ) -> ResultOf<bool> {
        let Some(signals) = expression::signal(before, after) else {
            return Ok(false);
        };
        let mut retired = self.expression_changed.subscribe();
        let profile = &self.ports.storage.knowledge;
        let mut state = profile.expression_profile().await.map_err(store)?;
        let sample = ExpressionSample {
            record,
            day: self.ports.lifecycle.clock.local_day(),
            signals,
        };
        if !expression::add(&mut state, sample) {
            return Ok(true);
        }
        if !self.learning_options().is_some_and(|o| o.expression) {
            return Ok(false);
        }
        tokio::select! {
            biased;
            _=retired.changed()=>return Ok(false),
            result=profile.save_expression(state.revision,state.samples)=>result.map_err(store)?,
        }
        self.changed(Feature::Knowledge);
        Ok(true)
    }

    pub(crate) fn observe(
        self: &Arc<Self>,
        receipt: EditReceipt,
        record: RecordId,
        text: String,
        language: Option<LanguageTag>,
        grant: Grant,
    ) {
        let Some(options) = self.learning_options() else {
            return;
        };
        if !options.vocabulary && !options.expression || grant.expired() {
            return;
        }
        let mut edits = self.ports.dictation.document.observe(receipt);
        let core = self.clone();
        let mut replaced = self.edit_observation.subscribe();
        let clock = self.ports.lifecycle.clock.clone();
        let until = MonotonicTick(
            clock
                .monotonic()
                .0
                .saturating_add(u64::from(options.settings.observation_seconds) * 1_000_000_000),
        );
        self.background(async move {
            let observe = async {
                let mut last = None;
                while let Some(Ok(edit)) = next(&mut edits).await {
                    if edit.edit != receipt
                        || last.is_some_and(|at| edit.observed_at <= at)
                        || clock.monotonic() >= until
                    {
                        break;
                    }
                    last = Some(edit.observed_at);
                    let after = &edit.current_text;
                    grant.check(&core).await?;
                    if options.expression
                        && grant
                            .prepare(&core, core.learn_expression(record, &text, after))
                            .await??
                    {
                        break;
                    }
                    if options.vocabulary
                        && core
                            .offer_edit(&grant, &text, after, language.clone(), options.settings)
                            .await?
                    {
                        break;
                    }
                }
                Ok::<(), OperationError>(())
            };
            tokio::select! {
                biased;
                _ = replaced.changed() => {},
                _ = clock.sleep_until(until) => {},
                result = grant.watch(observe) => if let Ok(Err(error))=result{
                    core.events.emit(EventPayload::OperationFailed{operation:core.id(),error});
                },
            }
        });
    }

    async fn offer_edit(
        self: &Arc<Self>,
        grant: &Grant,
        before: &str,
        after: &str,
        language: Option<LanguageTag>,
        settings: VocabularyLearningSettings,
    ) -> ResultOf<bool> {
        let mut lost = self.offers_lost.subscribe();
        let state = self.library_state().await?;
        let cursor = edit_cursor(before, after);
        let ids = std::array::from_fn(|_| {
            loop {
                let id = SuggestionId(self.id().0);
                if !state.suggestions.iter().any(|item| item.id == id) {
                    break id;
                }
            }
        });
        let library = self
            .library()
            .phrase_limit(settings.max_phrase_chars)
            .with_offer_ids(ids);
        let decision = library.observe_for(state.revision, None, before, after, cursor, language);
        let updated = grant.prepare(self, decision).await?.map_err(error)?;
        if updated.revision == state.revision {
            return Ok(false);
        }
        let offers = updated
            .suggestions
            .into_iter()
            .filter(|s| s.record.is_none() && !state.suggestions.contains(s))
            .collect::<Vec<_>>();
        let until = MonotonicTick(
            self.ports
                .lifecycle
                .clock
                .monotonic()
                .0
                .saturating_add(u64::from(settings.suggestion_seconds) * 1_000_000_000),
        );
        self.offers
            .0
            .lock()
            .unwrap()
            .extend(offers.iter().cloned().map(|row| Offer {
                row,
                grant: grant.clone(),
                until,
                disabled: lost.clone(),
            }));
        self.changed(Feature::Knowledge);
        let core = self.clone();
        let permit = grant.clone();
        self.background(async move {
            tokio::select! {
                _ = lost.changed() => {},
                _ = permit.watch(core.ports.lifecycle.clock.sleep_until(until)) => {},
            }
            core.offers
                .0
                .lock()
                .unwrap()
                .retain(|offer| !offers.contains(&offer.row));
            core.changed(Feature::Knowledge);
            core.dismiss_offers(offers).await;
        });
        Ok(true)
    }

    pub(super) async fn review_suggestion(
        &self,
        revision: Revision,
        id: SuggestionId,
        accept: bool,
    ) -> ResultOf<KnowledgeState> {
        let state = self.library_state().await?;
        if state.revision != revision {
            return Err(Conflict {
                current: state.revision,
            });
        }
        let row = state
            .suggestions
            .iter()
            .find(|s| s.id == id)
            .ok_or(InvalidInput)?;
        let library = self.library();
        let review = library.review(revision, id, accept);
        let result = if row.record.is_none() {
            let mut permit = self
                .offers
                .0
                .lock()
                .unwrap()
                .iter()
                .find(|o| o.row == *row)
                .cloned()
                .ok_or(InvalidInput)?;
            let clock = &self.ports.lifecycle.clock;
            if !permit.active(clock.monotonic()) {
                return Err(InvalidInput);
            }
            tokio::select! {
                biased;
                _ = clock.sleep_until(permit.until) => return Err(InvalidInput),
                _ = permit.disabled.changed() => return Err(InvalidInput),
                result = permit.grant.prepare(self,review) => result?,
            }
        } else {
            review.await
        };
        let state = result.map_err(error)?.state;
        self.offers
            .0
            .lock()
            .unwrap()
            .retain(|offer| offer.row != *row);
        Ok(state)
    }
    async fn dismiss_offers(&self, offers: Vec<KnowledgeSuggestion>) {
        loop {
            let Ok(current) = self.library_state().await else {
                return;
            };
            let changes = offers
                .iter()
                .filter(|s| current.suggestions.contains(s))
                .map(|s| KnowledgeChange::RemoveSuggestion(s.id))
                .collect::<Vec<_>>();
            if changes.is_empty() {
                return;
            }
            match self
                .ports
                .storage
                .knowledge
                .commit(KnowledgeCommit {
                    expected_revision: current.revision,
                    changes,
                })
                .await
            {
                Ok(_) => {
                    self.changed(Feature::Knowledge);
                    return;
                }
                Err(KnowledgeStoreError::Conflict { .. }) => {
                    // Let the competing writer finish without requiring a particular executor.
                    let mut yielded = false;
                    std::future::poll_fn(|cx| {
                        if yielded {
                            return std::task::Poll::Ready(());
                        }
                        yielded = true;
                        cx.waker().wake_by_ref();
                        std::task::Poll::Pending
                    })
                    .await
                }
                Err(e) => {
                    self.events.emit(EventPayload::OperationFailed {
                        operation: self.id(),
                        error: store(e),
                    });
                    return;
                }
            }
        }
    }
}
