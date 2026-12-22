//! Display-only offline hypotheses. Never feed these rolling windows to the
//! dictation sink: it also drives composition, references and remote clients.
use super::{native, SessionId, SherpaModelFamily};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{mpsc, Arc, LazyLock, Mutex, Weak},
};

const STEP: usize = 32_000; // one second of mono s16le at 16 kHz
const WINDOW: usize = 6 * STEP;
static ACTIVE: LazyLock<Mutex<HashMap<SessionId, Weak<Preview>>>> = LazyLock::new(Default::default);
// Bound the extra native model to one across overlapping dictations.
static DECODER: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Window {
    audio: VecDeque<u8>,
    received: usize,
    requested: usize,
    latest: Option<String>,
    closed: bool,
}

impl Window {
    fn push(&mut self, pcm: &[u8]) {
        let tail = &pcm[pcm.len().saturating_sub(WINDOW)..];
        self.audio
            .drain(..(self.audio.len() + tail.len()).saturating_sub(WINDOW));
        self.audio.extend(tail);
        self.received = self.received.saturating_add(pcm.len());
    }

    fn due(&self) -> bool {
        !self.closed && self.received.saturating_sub(self.requested) >= STEP
    }

    fn deliver(&mut self, through: usize, text: String) {
        if !self.closed && self.received.saturating_sub(through) < WINDOW && !text.trim().is_empty()
        {
            self.latest = Some(text);
        }
    }
}

pub(super) struct Preview {
    id: SessionId,
    state: Arc<Mutex<Window>>,
    wake: Mutex<Option<mpsc::SyncSender<()>>>,
}

impl Preview {
    pub(super) fn new(
        id: SessionId,
        family: SherpaModelFamily,
        dir: PathBuf,
        language: Option<String>,
    ) -> Option<Arc<Self>> {
        let (wake, rx) = mpsc::sync_channel(0);
        let state = Arc::new(Mutex::new(Window::default()));
        let preview = Arc::new(Self {
            id,
            state: state.clone(),
            wake: Mutex::new(Some(wake)),
        });
        std::thread::Builder::new()
            .name("sherpa-preview".into())
            .spawn(move || {
                // Only a visible capsule can wake this worker. Never queue work
                // while a decode is running or take the final recognizer's lock.
                let _lease = loop {
                    if rx.recv().is_err() || state.lock().unwrap().closed {
                        return;
                    }
                    if let Ok(lease) = DECODER.try_lock() {
                        break lease;
                    }
                };
                let Ok(recognizer) = native::OfflineRecognizer::create(family, &dir) else {
                    return;
                };
                loop {
                    let (through, pcm) = {
                        let mut window = state.lock().unwrap();
                        if window.closed {
                            break;
                        }
                        (window.received, window.audio.make_contiguous().to_vec())
                    };
                    let samples: Vec<_> = pcm
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|s| i16::from_le_bytes(*s) as f32 / 32768.)
                        .collect();
                    let Ok(stream) = recognizer.create_stream() else {
                        break;
                    };
                    if let Some(lang) = language.as_deref().filter(|s| !s.is_empty()) {
                        if stream.has_option("language") {
                            stream.set_option("language", lang);
                        }
                    }
                    stream.accept_waveform(16_000, &samples);
                    recognizer.decode(&stream);
                    if let Some(result) = stream.get_result() {
                        state.lock().unwrap().deliver(through, result.text);
                    }
                    drop(stream);
                    if rx.recv().is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        ACTIVE.lock().unwrap().insert(id, Arc::downgrade(&preview));
        Some(preview)
    }

    pub(super) fn push(&self, pcm: &[u8]) {
        if let Ok(mut window) = self.state.try_lock() {
            if !window.closed {
                window.push(pcm);
            }
        }
    }

    pub(super) fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        self.wake.lock().unwrap().take();
        state.latest = None;
        state.audio.clear();
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap();
        if active
            .get(&self.id)
            .is_some_and(|entry| std::ptr::eq(entry.as_ptr(), self))
        {
            active.remove(&self.id);
        }
    }
}

pub(super) fn poll(id: SessionId) -> Option<String> {
    let preview = ACTIVE.try_lock().ok()?.get(&id)?.upgrade()?;
    let mut window = preview.state.try_lock().ok()?;
    if window.due() && preview.wake.try_lock().ok()?.as_ref()?.try_send(()).is_ok() {
        window.requested = window.received;
    }
    window.latest.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_session_scoped_and_close_discards_pending_text() {
        let id = SessionId::new();
        let preview = Arc::new(Preview {
            id,
            state: Arc::default(),
            wake: Mutex::new(None),
        });
        ACTIVE.lock().unwrap().insert(id, Arc::downgrade(&preview));
        preview.state.lock().unwrap().deliver(0, "draft".into());
        assert_eq!(poll(SessionId::new()), None);
        assert_eq!(poll(id).as_deref(), Some("draft"));
        assert_eq!(poll(id), None);
        preview.state.lock().unwrap().deliver(0, "obsolete".into());
        preview.close();
        assert_eq!(poll(id), None);
        drop(preview);
        assert!(!ACTIVE.lock().unwrap().contains_key(&id));
    }

    #[test]
    fn preview_is_throttled_bounded_and_rejects_late_results() {
        let mut window = Window::default();
        window.push(&vec![1; STEP - 2]);
        assert!(!window.due());
        window.push(&[1, 1]);
        assert!(window.due());
        window.requested = window.received;
        assert!(!window.due());
        window.push(&vec![2; WINDOW + STEP]);
        assert_eq!(window.audio.len(), WINDOW);
        assert!(window.audio.iter().all(|b| *b == 2));
        window.deliver(STEP, "expired".into());
        assert!(window.latest.is_none());
        window.deliver(window.received, "本地".into());
        assert_eq!(window.latest.take().as_deref(), Some("本地"));
        window.closed = true;
        window.deliver(window.received, "late".into());
        assert!(window.latest.is_none());
        assert!(!window.due());
    }
}
