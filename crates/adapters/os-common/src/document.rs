use super::{Events, now};
use openless_dictation_contract::*;
use openless_values::{BoxFuture, BoxStream, OperationId, SessionId};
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
    fn writable(&self, _focus: &Self::Focus) -> Result<bool, HostError> {
        Err(HostError::Unsupported)
    }
    fn capture(&self) -> Result<(Self::Focus, String), HostError>;
    /// Only retain the scoped application identity in a live permission check.
    fn target_access(&self, _focus: &Self::Focus) -> Result<Option<TargetAccess>, HostError> {
        Ok(None)
    }
    /// Revalidate process, document, focus, text and range before reporting context.
    fn context(&self, target: &Self::Focus) -> Result<ForegroundScene, HostError>;
    const CAN_CONTINUE: bool = false;
    fn continuation(&self, _edit: &Self::Focus) -> Result<Self::Focus, HostError> {
        Err(HostError::Unsupported)
    }
    /// Compare focus, document, range and content inside the native operation.
    /// Errors are permitted only before dispatch.
    fn replace(&self, target: &Self::Focus, text: &str)
    -> Result<Mutation<Self::Focus>, HostError>;
    /// Resolve assets only in this session and revalidate the target before
    /// dispatch. Unknown outcomes end the complete operation.
    fn replace_materials(
        &self,
        _target: &Self::Focus,
        _session: SessionId,
        _parts: &[DeliveryPart],
    ) -> Result<Mutation<Self::Focus>, HostError> {
        Ok(Mutation::Rejected)
    }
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

enum Replacement {
    Text(String),
    Materials(SessionId, Vec<DeliveryPart>),
    Undo,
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
        new: Replacement,
    ) -> Result<DeliveryOutcome, HostError> {
        let mut state = self.state.lock().map_err(|_| HostError::Unavailable)?;
        if let Some(previous) = state.outcomes.get(&op) {
            return Ok(*previous);
        }
        let pending = match new {
            Replacement::Undo => state.edit.take_if(|(entry, _)| entry.id == id),
            _ => state
                .selection
                .take_if(|entry| entry.id == id)
                .map(|entry| (entry, String::new())),
        };
        let result = if let Some((old, original)) = pending {
            let mutation = match &new {
                Replacement::Undo => self.editor.restore(&old.focus, &original),
                Replacement::Text(text) => self.editor.replace(&old.focus, text),
                Replacement::Materials(session, parts) => {
                    self.editor.replace_materials(&old.focus, *session, parts)
                }
            }?;
            match mutation {
                Mutation::Confirmed(focus) => {
                    let id = receipt();
                    state.selection = None;
                    // Material contents and paths must never enter the receipt journal.
                    let text = match new {
                        Replacement::Text(text) => text,
                        Replacement::Undo => original,
                        Replacement::Materials(..) => String::new(),
                    };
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
    fn target_access(&self, target: TargetReceipt) -> Result<Option<TargetAccess>, HostError> {
        self.at_target(target, |editor, focus| editor.target_access(focus))
    }
    fn writable(&self, target: TargetReceipt) -> Result<bool, HostError> {
        self.at_target(target, |editor, focus| editor.writable(focus))
    }
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>> {
        Box::pin(async {
            let mut state = self.state.lock().map_err(|_| HostError::Unavailable)?;
            if let Some(current) = &state.selection
                && self.editor.context(&current.focus).is_ok()
            {
                return Ok(SelectionSnapshot {
                    target: TargetReceipt(current.id),
                    text: current.text.clone(),
                });
            }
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
    fn supports_continuation(&self) -> bool {
        E::CAN_CONTINUE
    }

    fn continuation(&self, edit: EditReceipt) -> BoxFuture<'_, Result<TargetReceipt, HostError>> {
        Box::pin(async move {
            let mut state = self.state.lock().map_err(|_| HostError::Unavailable)?;
            let (prior, _) = state
                .edit
                .as_ref()
                .filter(|(s, _)| s.id == edit.0)
                .ok_or(HostError::StaleReceipt)?;
            let focus = self.editor.continuation(&prior.focus)?;
            let id = receipt();
            state.selection = Some(Entry {
                id,
                focus,
                text: String::new(),
            });
            Ok(TargetReceipt(id))
        })
    }

    fn apply(
        &self,
        op: OperationId,
        target: TargetReceipt,
        text: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async move { self.deliver(op, target.0, Replacement::Text(text)) })
    }
    fn apply_materials(
        &self,
        op: OperationId,
        target: TargetReceipt,
        session: SessionId,
        parts: Vec<DeliveryPart>,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async move { self.deliver(op, target.0, Replacement::Materials(session, parts)) })
    }
    fn restore(
        &self,
        op: OperationId,
        edit: EditReceipt,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async move { self.deliver(op, edit.0, Replacement::Undo) })
    }
}
