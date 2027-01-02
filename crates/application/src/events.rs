//! Keep the in-memory projection and replay cursor under the same short lock.
//! The watch channel is only a wake-up. Slow consumers always read the journal.
use crate::facade::{
    assist::AssistState,
    dictation::DictationState,
    lifecycle::{GuideState, LifecycleState},
    remote::RemoteState,
    sync::SyncState,
};
use crate::{facade::*, stream};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::watch;

const RETAINED: usize = 512;
pub(super) struct View {
    pub activity: DictationActivity,
    pub standby: dictation::StandbyState,
    pub startup: StartupNotice,
    pub lifecycle: LifecycleState,
    pub guide: Option<GuideState>,
    pub saved: Option<lifecycle::SavedPreferences>,
    pub dictation: DictationState,
    pub assist: AssistState,
    pub remote: RemoteState,
    pub sync: SyncState,
}
impl View {
    pub fn new(lifecycle: LifecycleState) -> Self {
        Self {
            lifecycle,
            startup: Default::default(),
            activity: Default::default(),
            standby: Default::default(),
            guide: None,
            saved: None,
            dictation: DictationState::Idle,
            assist: AssistState::Idle,
            remote: RemoteState::Offline,
            sync: SyncState::Disconnected,
        }
    }
}

struct Journal {
    view: View,
    cursor: EventCursor,
    revision: Revision,
    last_change: Revision,
    items: VecDeque<CoreEvent>,
}
impl Journal {
    fn offset(&self, after: EventCursor) -> Result<usize, SubscriptionError> {
        let lag = self.cursor.sequence.0.checked_sub(after.sequence.0);
        if self.cursor.epoch != after.epoch || lag.is_none_or(|n| n > self.items.len() as u64) {
            return Err(SubscriptionError::ResnapshotRequired);
        }
        Ok(self.items.len() - lag.unwrap() as usize)
    }
}
pub(super) struct Events {
    journal: Arc<Mutex<Journal>>,
    wake: watch::Sender<()>,
}
impl Events {
    pub fn new(epoch: u64, view: View) -> Self {
        Self {
            journal: Arc::new(Mutex::new(Journal {
                cursor: EventCursor {
                    epoch,
                    sequence: SequenceNo(0),
                },
                revision: Revision(0),
                last_change: Revision(0),
                view,
                items: VecDeque::new(),
            })),
            wake: watch::channel(()).0,
        }
    }
    pub fn read<T>(&self, f: impl FnOnce(&View) -> T) -> T {
        f(&self.journal.lock().unwrap().view)
    }
    pub fn mark(&self) -> (Revision, EventCursor) {
        let j = self.journal.lock().unwrap();
        (j.revision, j.cursor)
    }
    pub fn current(&self, revision: Revision, query: &SnapshotRequest) -> bool {
        let j = self.journal.lock().unwrap();
        // Meter samples only change the dictation projection. They cannot
        // invalidate a long-running history or catalog read.
        if matches!(query, SnapshotRequest::Dictation) {
            j.revision == revision
        } else {
            j.last_change <= revision
        }
    }
    pub fn emit(&self, payload: EventPayload) {
        self.publish(payload, |_| {})
    }
    pub fn change(&self, feature: Feature, mutate: impl FnOnce(&mut View)) {
        self.publish(EventPayload::Changed(feature), mutate);
    }
    pub fn publish(&self, payload: EventPayload, mutate: impl FnOnce(&mut View)) {
        self.publish_if(|view, _| {
            mutate(view);
            Some(payload)
        });
    }

    pub fn open_settings(&self) {
        self.publish_if(|view, id| {
            view.startup.generation = id;
            view.startup.open_settings = true;
            Some(EventPayload::OpenSettings(id))
        })
    }

    pub fn startup_error(&self, error: OperationError) {
        self.publish_if(|view, id| {
            if view.startup.errors.contains(&error) {
                return None;
            }
            view.startup.error_generation = id;
            view.startup.errors.push(error);
            Some(EventPayload::Changed(Feature::Lifecycle))
        })
    }

    pub fn acknowledge_startup(&self, id: Generation) {
        self.publish_if(|view, _| {
            let notice = &mut view.startup;
            if notice.open_settings && notice.generation == id {
                notice.open_settings = false;
                notice.generation = Generation(0);
            } else if !notice.errors.is_empty() && notice.error_generation == id {
                notice.errors.clear();
                notice.error_generation = Generation(0);
            } else {
                return None;
            }
            Some(EventPayload::Changed(Feature::Lifecycle))
        })
    }

    // Allocate identities in publication order under the same lock as the
    // retained state. A delayed operation may publish after a newer command.
    fn publish_if(&self, mutate: impl FnOnce(&mut View, Generation) -> Option<EventPayload>) {
        {
            let mut j = self.journal.lock().unwrap();
            let id = Generation(j.cursor.sequence.0 + 1);
            let Some(payload) = mutate(&mut j.view, id) else {
                return;
            };
            if matches!(
                payload,
                EventPayload::Changed(_)
                    | EventPayload::OpenSettings(_)
                    | EventPayload::AudioLevel { .. }
            ) {
                j.revision.0 += 1;
                if matches!(
                    payload,
                    EventPayload::Changed(_) | EventPayload::OpenSettings(_)
                ) {
                    j.last_change = j.revision;
                }
            }
            j.cursor.sequence.0 += 1;
            let item = CoreEvent {
                cursor: j.cursor,
                revision: j.revision,
                payload,
            };
            if j.items.len() == RETAINED {
                j.items.pop_front();
            }
            j.items.push_back(item);
        }
        self.wake.send_replace(());
    }
    pub fn subscribe(&self, after: EventCursor) -> Result<EventStream, SubscriptionError> {
        let wake = self.wake.subscribe();
        self.journal.lock().unwrap().offset(after)?;
        let reader = Reader {
            events: Arc::downgrade(&self.journal),
            after,
            wake,
        };
        Ok(stream(futures_util::stream::unfold(
            Some(reader),
            |reader| async move {
                let mut reader = reader?;
                loop {
                    match reader.read() {
                        Ok(Some(item)) => {
                            reader.after = item.cursor;
                            return Some((Ok(item), Some(reader)));
                        }
                        Ok(None) => reader.wake.changed().await.ok()?,
                        Err(error) => return Some((Err(error), None)),
                    }
                }
            },
        )))
    }
}

struct Reader {
    events: Weak<Mutex<Journal>>,
    after: EventCursor,
    wake: watch::Receiver<()>,
}
impl Reader {
    fn read(&self) -> Result<Option<CoreEvent>, SubscriptionError> {
        let events = self
            .events
            .upgrade()
            .ok_or(SubscriptionError::Unavailable)?;
        let events = events.lock().unwrap();
        Ok(events.items.get(events.offset(self.after)?).cloned())
    }
}
