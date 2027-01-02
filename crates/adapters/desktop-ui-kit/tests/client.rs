use futures::executor::block_on;
use openless_desktop_ui_kit::{Client, ClientError};
use openless_facade::{
    history::{HistoryState, RecordingRetention},
    *,
};
use std::{
    collections::VecDeque,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

type Packet = Result<CoreEvent, SubscriptionError>;
struct Replay(VecDeque<Packet>);
impl Stream for Replay {
    type Item = Packet;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Packet>> {
        Poll::Ready(self.0.pop_front())
    }
}

#[derive(Default)]
struct Fake {
    snapshots: Mutex<VecDeque<Result<Snapshot, QueryError>>>,
    streams: Mutex<VecDeque<Result<Vec<Packet>, SubscriptionError>>>,
    resumed: Mutex<Vec<EventCursor>>,
}
impl CoreFacade for Fake {
    fn submit(
        &self,
        request: CommandEnvelope,
    ) -> BoxFuture<'_, Result<AcceptedOperation, CommandError>> {
        Box::pin(async move {
            assert_eq!(request.version, ContractVersion::V1);
            assert_eq!(request.request, RequestId(92));
            assert!(matches!(request.command, Command::Cancel(OperationId(33))));
            Ok(AcceptedOperation {
                id: OperationId(34),
                result: Box::pin(async { Ok(OperationOutput::Completed) }),
            })
        })
    }
    fn snapshot(&self, request: SnapshotRequest) -> BoxFuture<'_, Result<Snapshot, QueryError>> {
        assert!(matches!(request, SnapshotRequest::History));
        Box::pin(async { self.snapshots.lock().unwrap().pop_front().unwrap() })
    }
    fn subscribe(
        &self,
        after: EventCursor,
    ) -> BoxFuture<'_, Result<EventStream, SubscriptionError>> {
        self.resumed.lock().unwrap().push(after);
        Box::pin(async {
            self.streams
                .lock()
                .unwrap()
                .pop_front()
                .unwrap()
                .map(|s| Box::pin(Replay(s.into())) as EventStream)
        })
    }
}
fn cursor(n: u64) -> EventCursor {
    EventCursor {
        epoch: 5,
        sequence: SequenceNo(n),
    }
}
fn history(n: u64) -> Snapshot {
    Snapshot {
        version: ContractVersion::V1,
        revision: Revision(n),
        cursor: cursor(n),
        projection: Projection::History(HistoryState {
            retention: if n == 0 {
                RecordingRetention::Disabled
            } else {
                RecordingRetention::KeepIndefinitely
            },
            retention_revision: Revision(n),
        }),
    }
}
fn event(n: u64, payload: EventPayload) -> Packet {
    Ok(CoreEvent {
        cursor: cursor(n),
        revision: Revision(n),
        payload,
    })
}
fn completed(n: u64) -> Packet {
    event(n, EventPayload::OperationCompleted(OperationId(n)))
}

#[test]
fn command_results_are_private_and_only_core_changes_update_the_view() {
    block_on(async {
        let core = Arc::new(Fake::default());
        core.snapshots
            .lock()
            .unwrap()
            .extend([Ok(history(0)), Ok(history(2))]);
        core.streams.lock().unwrap().push_back(Ok(vec![
            event(1, EventPayload::Changed(Feature::History)),
            completed(2),
        ]));
        let client = Client::new(core);
        let mut view = client.bind(|| SnapshotRequest::History).await.unwrap();
        let op = client
            .dispatch(RequestId(92), Command::Cancel(OperationId(33)))
            .await
            .unwrap();
        assert_eq!(op.id, OperationId(34));
        assert!(matches!(op.result.await, Ok(OperationOutput::Completed)));
        assert!(matches!(
            view.snapshot().projection,
            Projection::History(HistoryState {
                retention: RecordingRetention::Disabled,
                ..
            })
        ));
        let frame = view.next_frame().await.unwrap();
        assert_eq!(frame.events.len(), 2);
        assert!(matches!(
            view.snapshot().projection,
            Projection::History(HistoryState {
                retention: RecordingRetention::KeepIndefinitely,
                ..
            })
        ));
    })
}

#[test]
fn reconnects_from_last_delivered_cursor_and_coalesces_each_meter_without_losing_other_events() {
    block_on(async {
        let core = Arc::new(Fake::default());
        core.snapshots.lock().unwrap().push_back(Ok(history(0)));
        let mut burst: Vec<_> = (1..=500)
            .map(|n| {
                event(
                    n,
                    EventPayload::AudioLevel {
                        session: SessionId(n % 2),
                        per_mille: n as u16,
                    },
                )
            })
            .collect();
        burst.push(completed(501));
        burst.push(Err(SubscriptionError::Unavailable));
        core.streams
            .lock()
            .unwrap()
            .extend([Ok(burst), Ok(vec![completed(501), completed(502)])]);
        let mut view = Client::new(core.clone())
            .bind(|| SnapshotRequest::History)
            .await
            .unwrap();
        let frame = view.next_frame().await.unwrap();
        assert_eq!(frame.meters.len(), 2);
        assert_eq!(frame.meters[&SessionId(0)], 500);
        assert_eq!(frame.meters[&SessionId(1)], 499);
        assert_eq!(frame.events.len(), 1);
        assert_eq!(frame.events[0].cursor, cursor(501));
        let next = view.next_frame().await.unwrap();
        assert!(next.meters.is_empty());
        assert_eq!(next.events.len(), 1);
        assert_eq!(next.events[0].cursor, cursor(502));
        assert_eq!(*core.resumed.lock().unwrap(), [cursor(0), cursor(501)]);
    })
}

#[test]
fn a_hole_an_epoch_change_and_expired_replay_each_replace_the_projection() {
    block_on(async {
        let core = Arc::new(Fake::default());
        let mut restarted = history(0);
        restarted.cursor.epoch = 6;
        let mut foreign = completed(6).unwrap();
        foreign.cursor.epoch = 6;
        core.snapshots.lock().unwrap().extend([
            Ok(history(0)),
            Ok(history(4)),
            Ok(history(5)),
            Ok(restarted),
        ]);
        core.streams.lock().unwrap().extend([
            Ok(vec![completed(3)]),
            Err(SubscriptionError::ResnapshotRequired),
            Ok(vec![Ok(foreign)]),
        ]);
        let mut view = Client::new(core.clone())
            .bind(|| SnapshotRequest::History)
            .await
            .unwrap();
        for cursor in [
            cursor(4),
            cursor(5),
            EventCursor {
                epoch: 6,
                sequence: SequenceNo(0),
            },
        ] {
            let frame = view.next_frame().await.unwrap();
            assert!(frame.resynced && frame.events.is_empty());
            assert_eq!(view.snapshot().cursor, cursor);
        }
    })
}

#[test]
fn failed_refresh_retries_without_acknowledging_undelivered_events() {
    block_on(async {
        let core = Arc::new(Fake::default());
        core.snapshots.lock().unwrap().extend([
            Ok(history(0)),
            Err(QueryError::Unavailable),
            Ok(history(1)),
        ]);
        core.streams
            .lock()
            .unwrap()
            .push_back(Ok(vec![event(1, EventPayload::Changed(Feature::History))]));
        let mut view = Client::new(core)
            .bind(|| SnapshotRequest::History)
            .await
            .unwrap();
        assert!(matches!(
            view.next_frame().await,
            Err(ClientError::Query(QueryError::Unavailable))
        ));
        assert_eq!(view.snapshot().cursor, cursor(0));
        assert_eq!(view.next_frame().await.unwrap().events[0].cursor, cursor(1));
    })
}

#[test]
fn a_gap_preserves_the_contiguous_prefix_of_non_meter_events() {
    block_on(async {
        let core = Arc::new(Fake::default());
        core.snapshots
            .lock()
            .unwrap()
            .extend([Ok(history(0)), Ok(history(3))]);
        core.streams
            .lock()
            .unwrap()
            .push_back(Ok(vec![completed(1), completed(3)]));
        let mut view = Client::new(core)
            .bind(|| SnapshotRequest::History)
            .await
            .unwrap();
        let frame = view.next_frame().await.unwrap();
        assert!(frame.resynced);
        assert_eq!(frame.events.len(), 1);
        assert_eq!(frame.events[0].cursor, cursor(1));
        assert_eq!(view.snapshot().cursor, cursor(3));
    })
}
