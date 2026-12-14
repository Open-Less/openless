use crate::{Message, Request};
use chrono::Timelike;
use std::io;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;

pub(crate) async fn receive(input: &mut ChildStdout) -> io::Result<Request> {
    let mut body = vec![0; checked_size(input.read_u32().await? as usize)?];
    input.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

pub(crate) async fn send(output: &mut ChildStdin, message: Message) -> io::Result<()> {
    let mut body = serde_json::to_vec(&message)?;
    if body.len() > crate::MAX_FRAME {
        if let Message::Reply { id, .. } = message {
            body = serde_json::to_vec(&Message::Reply {
                id,
                result: Err("Desktop response exceeds the size limit".into()),
            })?;
        }
    }
    output.write_u32(checked_size(body.len())? as u32).await?;
    output.write_all(&body).await
}

pub(super) fn until_midnight() -> Duration {
    let now = chrono::Local::now();
    now.date_naive()
        .succ_opt()
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .and_then(|time| time.and_local_timezone(chrono::Local).earliest())
        .and_then(|midnight| (midnight - now).to_std().ok())
        .unwrap_or(Duration::from_secs(3600))
}

pub(super) async fn read_request(mut input: ChildStdout) -> (ChildStdout, io::Result<Request>) {
    let result = receive(&mut input).await;
    (input, result)
}

pub(super) async fn enqueue(output: &mpsc::Sender<Message>, message: Message) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(12), output.send(message))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "desktop output queue stalled"))?
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "desktop writer closed"))
}
