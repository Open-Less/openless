//! Thin axum adapter shared by the three desktop hosts. Browser routes unchanged.
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;

#[derive(Clone)]
pub struct NativeTlsBinding(pub [u8; 32]);

pub async fn serve(
    socket: axum::extract::ws::WebSocket,
    remote: Arc<dyn openless_core::RemoteInputApi>,
    peer: String,
    binding: NativeTlsBinding,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    use axum::extract::ws::Message;
    let (sink, stream) = socket.split();
    let stream = stream.filter_map(|message| async move {
        match message {
            Ok(Message::Binary(bytes)) if bytes.len() <= 65564 => Some(Ok(bytes.to_vec())),
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => None,
            _ => Some(Err(())),
        }
    });
    // Desktop hosts use axum 0.7 (Vec), while Linux uses 0.8 (Bytes).
    #[allow(clippy::useless_conversion)]
    let sink = sink
        .with(|bytes: Vec<u8>| async { Ok::<_, axum::Error>(Message::Binary(bytes.into())) })
        .sink_map_err(|_| ());
    futures_util::pin_mut!(stream, sink);
    // Dropping the protocol future must still cancel its Core connection. Use a
    // shutdown-aware incoming stream instead of cancelling the cleanup future.
    let incoming = futures_util::stream::unfold((stream, false), move |(mut stream, done)| {
        let mut shutdown = shutdown.clone();
        async move {
            if done {
                return None;
            }
            tokio::select! {
                value = stream.next() => value.map(|value| (value, (stream, false))),
                _ = shutdown.changed() => Some((Err(()), (stream, true))),
            }
        }
    });
    futures_util::pin_mut!(incoming);
    let _ = openless_core::remote_native::serve_native_microphone(
        remote, peer, binding.0, incoming, sink,
    )
    .await;
}
