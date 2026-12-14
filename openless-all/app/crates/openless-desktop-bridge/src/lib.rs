use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Read, Write};

pub mod calendar;
pub mod capsule_state;
pub mod cloud_state;
pub mod credentials;
pub mod failover;
pub mod history_format;
pub mod languages;
pub mod routing;
pub mod settings_search;
pub mod usage;
pub mod vocab_import;

#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
mod cloud;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
pub mod host;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
mod imports;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
mod media;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
pub mod panels;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
mod playback;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
mod search;
#[cfg(any(feature = "linux-host", feature = "tauri-host"))]
pub mod typography;

pub const VERSION: u32 = 1;
const MAX_FRAME: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Panel {
    Ask,
    VoiceEdit,
    SelectionIntent,
    Vocabulary,
    InsertFallback,
    QuickAnswer,
    Capsule,
}

impl Panel {
    pub fn passive(self) -> bool {
        matches!(
            self,
            Self::VoiceEdit | Self::Vocabulary | Self::InsertFallback | Self::Capsule
        )
    }
}

#[derive(Deserialize, Serialize)]
pub struct Request {
    pub id: u64,
    pub command: String,
    pub args: Value,
}

#[derive(Deserialize, Serialize)]
pub enum Message {
    OpenPanel {
        version: u32,
        panel: Panel,
        locale: String,
        theme: String,
        payload: Value,
    },
    PanelEvent {
        name: String,
        payload: Value,
    },
    Welcome {
        version: u32,
        locale: String,
        today: String,
        #[serde(default)]
        settings: Value,
    },
    Today(String),
    DownloadProgress(Value),
    LocalModelProgress(Value),
    FnPressed {
        owner: String,
    },
    Reply {
        id: u64,
        result: Result<Value, String>,
    },
    Invalidate(Vec<String>),
    Focus,
}

fn checked_size(length: usize) -> io::Result<usize> {
    if length == 0 || length > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid desktop frame size",
        ));
    }
    Ok(length)
}

pub fn read_message(input: &mut impl Read) -> io::Result<Message> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let mut body = vec![0; checked_size(u32::from_be_bytes(header) as usize)?];
    input.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

pub fn write_request(output: &mut impl Write, request: &Request) -> io::Result<()> {
    let body = serde_json::to_vec(request)?;
    let length = checked_size(body.len())? as u32;
    output.write_all(&length.to_be_bytes())?;
    output.write_all(&body)?;
    output.flush()
}
