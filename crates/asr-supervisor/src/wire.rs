//! Private anonymous pipes only. Control documents are length-delimited;
//! audio follows as raw bytes and never appears on a command line.
use super::WorkerError;
use anyhow::{ensure, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, Read, Write};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MAX_JSON: usize = 4 * 1024 * 1024;
pub const MAX_AUDIO: usize = 128 * 1024 * 1024;
const REQUEST: u8 = 1;
const PROGRESS: u8 = 2;
const REPLY: u8 = 3;
const FAILURE: u8 = 4;

fn header(kind: u8, id: u64, length: usize) -> io::Result<[u8; 13]> {
    if length > MAX_JSON {
        return Err(io::Error::other("worker control frame is too large"));
    }
    let mut frame = [kind; 13];
    frame[1..9].copy_from_slice(&id.to_le_bytes());
    frame[9..].copy_from_slice(&(length as u32).to_le_bytes());
    Ok(frame)
}

fn parse(frame: [u8; 13]) -> io::Result<(u8, u64, usize)> {
    let id = u64::from_le_bytes(frame[1..9].try_into().unwrap());
    let len = u32::from_le_bytes(frame[9..].try_into().unwrap()) as usize;
    if len > MAX_JSON {
        return Err(io::Error::other("invalid worker control frame"));
    }
    Ok((frame[0], id, len))
}

pub(super) struct Pipes {
    pub input: tokio::process::ChildStdin,
    pub output: tokio::process::ChildStdout,
}

impl Pipes {
    pub(super) async fn exchange<R: DeserializeOwned>(
        &mut self,
        id: u64,
        request: &[u8],
        audio: &[u8],
        mut progress: impl FnMut(serde_json::Value) + Send,
    ) -> Result<R, WorkerError> {
        self.input
            .write_all(
                &header(REQUEST, id, request.len()).map_err(|_| WorkerError::InvalidRequest)?,
            )
            .await?;
        self.input.write_all(request).await?;
        self.input.write_u32_le(audio.len() as u32).await?;
        self.input.write_all(audio).await?;
        self.input.flush().await?;
        loop {
            let mut frame = [0; 13];
            self.output.read_exact(&mut frame).await?;
            let (kind, received, size) = parse(frame)?;
            let mut payload = vec![0; size];
            self.output.read_exact(&mut payload).await?;
            // An SDK callback may outlive its original request.
            if kind == PROGRESS && received < id {
                continue;
            }
            if id != received {
                return Err(WorkerError::Protocol);
            }
            match kind {
                PROGRESS => {
                    progress(serde_json::from_slice(&payload).map_err(|_| WorkerError::Protocol)?)
                }
                REPLY => {
                    return serde_json::from_slice(&payload).map_err(|_| WorkerError::Protocol)
                }
                FAILURE => {
                    return Err(WorkerError::Failed(
                        serde_json::from_slice(&payload).map_err(|_| WorkerError::Protocol)?,
                    ))
                }
                _ => return Err(WorkerError::Protocol),
            }
        }
    }
}

#[derive(Clone)]
pub struct Progress(u64);

impl Progress {
    pub fn send(&self, update: &impl Serialize) -> Result<()> {
        self.publish(PROGRESS, update)
    }

    fn publish(&self, kind: u8, message: &impl Serialize) -> Result<()> {
        let bytes = serde_json::to_vec(message)?;
        let mut out = io::stdout().lock();
        out.write_all(&header(kind, self.0, bytes.len())?)?;
        out.write_all(&bytes)?;
        out.flush()?;
        Ok(())
    }
}

/// Run before launching the GUI. State captured by the handler belongs only
/// to this worker. A protocol failure terminates it without exposing payloads.
pub fn serve<Q: DeserializeOwned, R: Serialize>(
    mut handler: impl FnMut(Q, Vec<u8>, Progress) -> Result<R>,
) -> i32 {
    #[cfg(unix)]
    if !super::watch_parent() {
        return 2;
    }
    let mut input = io::stdin().lock();
    let mut run = || -> Result<()> {
        loop {
            let mut frame = [0; 13];
            if input.read(&mut frame[..1])? == 0 {
                return Ok(());
            }
            input.read_exact(&mut frame[1..])?;
            let (kind, id, length) = parse(frame)?;
            ensure!(kind == REQUEST);
            let mut payload = vec![0; length];
            input.read_exact(&mut payload)?;
            let request = serde_json::from_slice(&payload)?;
            let mut size = [0; 4];
            input.read_exact(&mut size)?;
            let size = u32::from_le_bytes(size) as usize;
            ensure!(size <= MAX_AUDIO);
            let mut pcm = vec![0; size];
            input.read_exact(&mut pcm)?;
            let reply = Progress(id);
            match handler(request, pcm, reply.clone()) {
                Ok(output) => reply.publish(REPLY, &output)?,
                Err(error) => reply.publish(FAILURE, &error.to_string())?,
            }
        }
    };
    if run().is_ok() {
        0
    } else {
        2
    }
}
