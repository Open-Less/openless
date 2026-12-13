use crate::{Message, Request};
use openless_core::ask_attachment::{decode_image, AttachmentPreview, FileKind};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::{AbortHandle, JoinSet};

struct Transfer {
    lesson: String,
    poster: bool,
    cancelled: bool,
    handle: AbortHandle,
    waiters: Vec<u64>,
}

/// One connection owns its downloads. Dropping the JoinSet cancels HTTP and
/// permit waits, including preloads that have no visible player yet.
pub(super) struct Queue {
    directory: PathBuf,
    tasks: JoinSet<Value>,
    active: Vec<Transfer>,
    videos: Arc<Semaphore>,
    posters: Arc<Semaphore>,
}

impl Queue {
    pub(super) fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            tasks: JoinSet::new(),
            active: Vec::new(),
            videos: Arc::new(Semaphore::new(2)),
            posters: Arc::new(Semaphore::new(1)),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    pub(super) fn step(&mut self, current: &str) {
        let next = match current {
            "microphone" | "accessibility" | "mode" | "recognition" | "polish" | "shortcut" => {
                Some("tutorialShortcut")
            }
            "tutorialShortcut" => Some("tutorialAdvanced"),
            "tutorialAdvanced" => Some("tutorialMaterials"),
            _ => None,
        };
        for item in &mut self.active {
            if item.lesson != current && (item.poster || Some(item.lesson.as_str()) != next) {
                item.cancelled = true;
                item.handle.abort();
            }
        }
    }

    pub(super) fn request(&mut self, request: Request) {
        let lesson = request.args["id"].as_str().unwrap_or_default().to_owned();
        let poster = request.command == "desktop_tutorial_poster";
        if request.args["player"].is_string() {
            self.step(&lesson);
        }
        if let Some(transfer) = self
            .active
            .iter_mut()
            .find(|item| !item.cancelled && item.lesson == lesson && item.poster == poster)
        {
            transfer.waiters.push(request.id);
            return;
        }
        let directory = self.directory.clone();
        let permits = if poster {
            self.posters.clone()
        } else {
            self.videos.clone()
        };
        let id = request.id;
        let handle = self.tasks.spawn(async move {
            let Ok(permit) = permits.acquire_owned().await else {
                return Value::Null;
            };
            fetch(directory, &request.command, &request.args, permit)
                .await
                .unwrap_or(Value::Null)
        });
        self.active.push(Transfer {
            lesson,
            poster,
            cancelled: false,
            handle,
            waiters: vec![id],
        });
    }

    pub(super) async fn replies(&mut self) -> Vec<Message> {
        let (id, data) = match self.tasks.join_next_with_id().await {
            Some(Ok(result)) => result,
            Some(Err(error)) => (error.id(), Value::Null),
            None => return Vec::new(),
        };
        let Some(index) = self.active.iter().position(|item| item.handle.id() == id) else {
            return Vec::new();
        };
        let item = self.active.swap_remove(index);
        let data = if item.cancelled { Value::Null } else { data };
        item.waiters
            .into_iter()
            .map(|id| Message::Reply {
                id,
                result: Ok(data.clone()),
            })
            .collect()
    }
}

async fn fetch(
    directory: PathBuf,
    command: &str,
    args: &Value,
    permit: OwnedSemaphorePermit,
) -> Result<Value, String> {
    let name = match args["id"].as_str() {
        Some("tutorialShortcut") => "shortcut-polish",
        Some("tutorialAdvanced") => "easier-dictation",
        Some("tutorialMaterials") => "continuous-dictation-assets",
        _ => return Err("Unknown guide video".into()),
    };
    let poster = command == "desktop_tutorial_poster";
    let (suffix, limit) = if poster {
        ("-poster.jpg", 2 * 1024 * 1024)
    } else {
        (".mp4", 24 * 1024 * 1024)
    };
    let filename = format!("{name}{suffix}");
    let path = directory.join(&filename);
    if !poster && args["retry"] != true {
        let cached = path.clone();
        let valid = tokio::task::spawn_blocking(move || {
            std::fs::metadata(cached)
                .is_ok_and(|file| file.is_file() && (1..=limit as u64).contains(&file.len()))
        })
        .await
        .unwrap_or(false);
        if valid {
            return serde_json::to_value(path).map_err(|error| error.to_string());
        }
    }
    let Some(bytes) = download(&filename, limit).await else {
        log::warn!("Guide media unavailable: {filename}");
        return Ok(Value::Null);
    };
    // Blocking work outlives an aborted Tokio task. Hold its permit until it
    // actually finishes and skip queued work when the requester has left.
    let owner = Arc::new(());
    let interested = Arc::downgrade(&owner);
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if interested.strong_count() == 0 {
            return Ok(Value::Null);
        }
        if poster {
            if let Ok(image) = decode_image(FileKind::Jpeg, bytes) {
                if let AttachmentPreview::Image { data_base64, .. } = image.preview() {
                    return Ok(Value::String(data_base64));
                }
            }
            return Ok(Value::Null);
        }
        if bytes.get(4..8) != Some(b"ftyp") {
            return Ok(Value::Null);
        }
        static CACHE_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = CACHE_WRITE.lock().unwrap_or_else(|e| e.into_inner());
        if interested.strong_count() == 0 {
            return Ok(Value::Null);
        }
        if let Err(error) = openless_core::fs_ops::write_private_atomic(&path, &bytes) {
            log::warn!("Could not cache guide media: {}", error.kind());
            return Ok(Value::Null);
        }
        log::info!("Guide media ready: {filename}, {} bytes", bytes.len());
        serde_json::to_value(path).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?;
    drop(owner);
    result
}

async fn download(filename: &str, limit: usize) -> Option<Vec<u8>> {
    let url = format!("https://openless.top/assets/docs/media/{filename}");
    let mut response = openless_core::net::anonymous_no_redirect_http()
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .ok()?;
    let size = response.content_length().unwrap_or_default();
    if !response.status().is_success() || size > limit as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > limit {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}
