use super::*;
use futures_util::{SinkExt, StreamExt};
use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use openless_domain_remote::FrameCodec;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::time::timeout;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        protocol::{Role, WebSocketConfig},
    },
};
use uuid::Uuid;

type Socket = WebSocketStream<TokioIo<Upgraded>>;
struct Channel {
    connection: Socket,
    state: Arc<Mutex<State>>,
    inbox: Sink,
    outbox: mpsc::Receiver<RemoteReply>,
    peer: DeviceId,
    clock: Option<Arc<dyn Clock>>,
    start: Instant,
}

fn message(data: Value) -> Message {
    Message::text(data.to_string())
}
fn parse(m: Message) -> Option<Value> {
    match m {
        Message::Text(bytes) if bytes.len() <= 4096 => serde_json::from_str(&bytes).ok(),
        _ => None,
    }
}
pub(super) async fn connect(
    upgrade: OnUpgrade,
    state: Arc<Mutex<State>>,
    clock: Option<Arc<dyn Clock>>,
) {
    let Ok(io) = upgrade.await else { return };
    let config = WebSocketConfig::default()
        .max_frame_size(Some(65564))
        .max_message_size(Some(65564));
    let mut connection =
        WebSocketStream::from_raw_socket(TokioIo::new(io), Role::Server, Some(config)).await;
    let Ok(Some(Ok(hello))) = timeout(Duration::from_secs(10), connection.next()).await else {
        return;
    };
    let Some(hello) = parse(hello) else { return };
    let Some(pin) = hello["pin"].as_str().filter(|p| {
        hello["type"] == "hello" && p.len() == 6 && p.bytes().all(|v| v.is_ascii_digit())
    }) else {
        let _ = connection
            .send(message(json!({"type":"auth","ok":false})))
            .await;
        return;
    };
    let peer = DeviceId(rand::random());
    let operation = OperationId(rand::random());
    let (messages, outbox) = mpsc::channel(64);
    let inbox = state.lock().ok().and_then(|mut state| {
        let inbox = state.incoming.clone().filter(|ch| !ch.is_closed())?;
        if state.link.is_some() || state.revoked.contains(&peer) {
            return None;
        }
        state.link = Some(Link {
            device: RemoteDevice {
                id: peer,
                name: "Web".into(),
            },
            pairing: operation,
            paired: false,
            session: None,
            insert: true,
            messages,
        });
        Some(inbox)
    });
    let Some(inbox) = inbox else {
        let _ = connection
            .send(message(json!({"type":"auth","ok":false})))
            .await;
        return;
    };
    let mut channel = Channel {
        connection,
        state: state.clone(),
        inbox,
        outbox,
        peer,
        clock,
        start: Instant::now(),
    };
    let attempt = PairingAttempt {
        operation,
        peer,
        pin: ProtectedInput(pin.as_bytes().into()),
    };
    if channel
        .inbox
        .send(Ok(RemoteInput::Pair(attempt)))
        .await
        .is_ok()
    {
        let _ = channel.run().await;
    }
    let paired = state
        .lock()
        .ok()
        .and_then(|mut state| {
            if state.link.as_ref()?.device.id == peer {
                state.link.take()
            } else {
                None
            }
        })
        .is_some_and(|link| link.paired);
    if paired {
        let _ = channel
            .inbox
            .send(Ok(RemoteInput::Disconnected(peer)))
            .await;
    }
}

impl Channel {
    async fn write(&mut self, data: Value) -> Option<()> {
        timeout(Duration::from_secs(10), self.connection.send(message(data)))
            .await
            .ok()?
            .ok()
    }
    fn change(&self, f: impl FnOnce(&mut Link)) -> Option<()> {
        let mut state = self.state.lock().ok()?;
        let link = state
            .link
            .as_mut()
            .filter(|link| link.device.id == self.peer)?;
        f(link);
        Some(())
    }
    async fn run(&mut self) -> Option<()> {
        let accepted = matches!(
            timeout(Duration::from_secs(15), self.outbox.recv()).await,
            Ok(Some(RemoteReply::Pairing {
                decision: PairingDecision::Accepted,
                ..
            }))
        );
        self.write(json!({"type":"auth","ok":accepted})).await?;
        if !accepted {
            return None;
        }
        let mut active = None;
        let mut pending = None;
        let mut sequence = 0;
        loop {
            let input = tokio::select! {
                biased;
                result=self.outbox.recv()=>{
                    match result? {
                        RemoteReply::Acknowledge{source,next_sequence}=>{
                            if next_sequence.0==0 && let Some((started,token))=pending.take() && source==started {

                                self.write(json!({"type":"started","sessionId":token})).await?;
                            }
                        }
                        RemoteReply::Failed(source)=>{
                            self.change(|l|if l.session==Some(source.session){l.session=None})?;
                            self.write(json!({"type":"status","kind":"error"})).await?;
                            active=None;
                        }
                        RemoteReply::Completed{source,text,inserted}=>{
                            self.change(|l|if l.session==Some(source.session){l.session=None})?;
                            self.write(json!({"type":"result","text":text})).await?;
                            self.write(json!({"type":"status","kind":"done","insertedChars":if inserted{text.chars().count()}else{0}})).await?;
                        }
                        _=>return None,
                    }
                    continue;
                }
                incoming=self.connection.next()=>incoming?.ok()?,
            };
            let event = match input {
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Binary(bytes) => {
                    let (source, token) = active?;
                    let stamp = self.clock.as_ref().map_or_else(
                        || MonotonicTick(self.start.elapsed().as_nanos() as u64),
                        |c| c.monotonic(),
                    );
                    let event = FrameCodec::new(source, token).decode(&bytes, stamp).ok()?;
                    if !matches!(&event,RemoteInput::Audio{frame,..} if frame.sequence.0==sequence)
                    {
                        return None;
                    }
                    sequence = sequence.checked_add(1)?;
                    event
                }
                other => {
                    let value = parse(other)?;
                    match value["type"].as_str()? {
                        "set_insert" => {
                            let insert = value["value"].as_bool()?;
                            self.change(|l| l.insert = insert)?;
                            continue;
                        }
                        "start" if active.is_none() => {
                            let token = Uuid::new_v4();
                            let source = RemoteSession {
                                peer: self.peer,
                                session: SessionId(rand::random()),
                            };
                            let mut free = false;
                            self.change(|l| {
                                if l.session.is_none() {
                                    free = true;
                                    l.session = Some(source.session)
                                }
                            })?;
                            if !free {
                                self.write(json!({"type":"busy"})).await?;
                                continue;
                            }
                            sequence = 0;
                            active = Some((source, *token.as_bytes()));
                            pending = Some((source, token.to_string()));
                            RemoteInput::Start(source)
                        }
                        "stop" => {
                            let (source, _) = active.take()?;
                            self.write(json!({"type":"status","kind":"transcribing"}))
                                .await?;
                            RemoteInput::End {
                                source,
                                next_sequence: SequenceNo(sequence),
                            }
                        }
                        "cancel" => return None,
                        "recover" => continue,
                        _ => return None,
                    }
                }
            };
            self.inbox.send(Ok(event)).await.ok()?;
        }
    }
}
