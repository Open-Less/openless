use super::{Events, now};
use openless_dictation_contract::*;
use openless_values::{BoxFuture, BoxStream, OperationId};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Only a confirmed native read-back may carry authority to undo.
pub enum Mutation<F> {
    Confirmed(F),
    Changed,
    Rejected,
    Uncertain,
}

pub trait Editor: Send + Sync + 'static {
    type Focus: Clone + Send + Sync;
    fn capture(&self) -> Result<(Self::Focus, String), HostError>;
    fn context(&self, target: &Self::Focus) -> Result<ForegroundScene, HostError>;
    /// Compare focus, document, range and content inside the native operation.
    /// Errors are permitted only before dispatch.
    fn replace(&self, target: &Self::Focus, text: &str)
    -> Result<Mutation<Self::Focus>, HostError>;
    /// Fail immediately when the original document no longer has focus.
    fn observed(&self, target: &Self::Focus) -> Result<String, HostError>;
    fn restore(
        &self,
        target: &Self::Focus,
        original: &str,
    ) -> Result<Mutation<Self::Focus>, HostError> {
        self.replace(target, original)
    }
}

struct Entry<F> {
    id: u64,
    focus: F,
    text: String,
}
struct Journal<F> {
    selection: Option<Entry<F>>,
    edit: Option<(Entry<F>, String)>,
    // Retain outcomes for retries, never the earlier documents or their contents.
    outcomes: HashMap<OperationId, DeliveryOutcome>,
}

pub struct Document<E: Editor> {
    editor: Arc<E>,
    state: Arc<Mutex<Journal<E::Focus>>>,
}

fn receipt() -> u64 {
    static ID: AtomicU64 = AtomicU64::new(1);
    ID.fetch_add(1, Ordering::Relaxed)
}

impl<E: Editor> Document<E> {
    pub fn new(editor: E) -> Self {
        Self {
            editor: Arc::new(editor),
            state: Arc::new(Mutex::new(Journal {
                selection: None,
                edit: None,
                outcomes: HashMap::new(),
            })),
        }
    }
    pub fn at_target<T>(
        &self,
        target: TargetReceipt,
        read: impl FnOnce(&E, &E::Focus) -> Result<T, HostError>,
    ) -> Result<T, HostError> {
        let state = self.state.lock().map_err(|_| HostError::Unavailable)?;
        let selected = state
            .selection
            .as_ref()
            .filter(|s| s.id == target.0)
            .ok_or(HostError::StaleReceipt)?;
        read(&self.editor, &selected.focus)
    }
    fn deliver(
        &self,
        op: OperationId,
        id: u64,
        new: Option<String>,
    ) -> Result<DeliveryOutcome, HostError> {
        let mut state = self.state.lock().map_err(|_| HostError::Unavailable)?;
        if let Some(previous) = state.outcomes.get(&op) {
            return Ok(*previous);
        }
        let pending = match new {
            Some(text) => state
                .selection
                .take_if(|s| s.id == id)
                .map(|entry| (entry, text, false)),
            None => state
                .edit
                .take_if(|(s, _)| s.id == id)
                .map(|(entry, original)| (entry, original, true)),
        };
        let result = if let Some((old, text, undo)) = pending {
            let mutation = if undo {
                self.editor.restore(&old.focus, &text)
            } else {
                self.editor.replace(&old.focus, &text)
            }?;
            match mutation {
                Mutation::Confirmed(focus) => {
                    let id = receipt();
                    state.edit = Some((Entry { id, focus, text }, old.text));
                    DeliveryOutcome::Applied(EditReceipt(id))
                }
                Mutation::Changed => DeliveryOutcome::TargetChanged,
                Mutation::Rejected => DeliveryOutcome::DefinitelyUnapplied,
                Mutation::Uncertain => {
                    state.edit = None;
                    DeliveryOutcome::OutcomeUnknown
                }
            }
        } else {
            DeliveryOutcome::TargetChanged
        };
        state.outcomes.insert(op, result);
        Ok(result)
    }
}

impl<E: Editor> ForegroundContext for Document<E> {
    fn scene(&self, target: TargetReceipt) -> BoxFuture<'_, Result<ForegroundScene, HostError>> {
        Box::pin(async move { self.at_target(target, |editor, focus| editor.context(focus)) })
    }
}

impl<E: Editor> HostDocument for Document<E> {
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>> {
        Box::pin(async {
            let mut state = self.state.lock().map_err(|_| HostError::Unavailable)?;
            state.selection = None;
            let (focus, text) = self.editor.capture()?;
            let id = receipt();
            state.selection = Some(Entry {
                id,
                focus,
                text: text.clone(),
            });
            Ok(SelectionSnapshot {
                target: TargetReceipt(id),
                text,
            })
        })
    }
    fn observe(&self, edit: EditReceipt) -> BoxStream<'static, Result<EditObservation, HostError>> {
        let pair = (self.editor.clone(), self.state.clone(), false);
        let stream = futures::stream::unfold(pair, move |(editor, state, delay)| async move {
            if delay {
                futures_timer::Delay::new(Duration::from_millis(160)).await;
            }
            let current_text = {
                let mut journal = state.lock().ok()?;
                let (entry, _) = journal.edit.as_ref().filter(|(e, _)| e.id == edit.0)?;
                match editor.observed(&entry.focus) {
                    Ok(text) => text,
                    Err(_) => {
                        journal.edit = None;
                        return None;
                    }
                }
            };
            Some((
                Ok(EditObservation {
                    edit,
                    current_text,
                    observed_at: now(),
                }),
                (editor, state, true),
            ))
        });
        Box::pin(Events(Box::pin(stream.fuse())))
    }
}
use futures::StreamExt;

impl<E: Editor> TextDelivery for Document<E> {
    fn apply(
        &self,
        op: OperationId,
        target: TargetReceipt,
        text: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async move { self.deliver(op, target.0, Some(text)) })
    }
    fn restore(
        &self,
        op: OperationId,
        edit: EditReceipt,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async move { self.deliver(op, edit.0, None) })
    }
}
