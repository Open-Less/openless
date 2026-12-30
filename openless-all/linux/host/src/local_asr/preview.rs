//! Display-only offline hypotheses. Never use `publish` for rolling windows:
//! transcript events also feed references and remote clients.
use super::{native, SessionId, SherpaModelFamily, TextStreamSink};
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

    fn deliver(&mut self, through: usize, text: String) -> Option<&str> {
        if !self.closed && self.received.saturating_sub(through) < WINDOW && !text.trim().is_empty()
        {
            self.latest = Some(text);
            return self.latest.as_deref();
        }
        None
    }
}

pub(super) struct Preview {
    id: SessionId,
    state: Arc<Mutex<Window>>,
    wake: Mutex<Option<mpsc::SyncSender<()>>>,
    compose: bool,
}

impl Preview {
    pub(super) fn new(
        id: SessionId,
        family: SherpaModelFamily,
        dir: PathBuf,
        language: Option<String>,
        composition: Option<Arc<dyn TextStreamSink>>,
    ) -> Option<Arc<Self>> {
        // Coalesce wakeups, never queue PCM. The worker snapshots the latest
        // window when ready, even when first loading the preview recognizer.
        let (wake, rx) = mpsc::sync_channel(1);
        let state = Arc::new(Mutex::new(Window::default()));
        let preview = Arc::new(Self {
            id,
            state: state.clone(),
            wake: Mutex::new(Some(wake)),
            compose: composition.is_some(),
        });
        std::thread::Builder::new()
            .name("sherpa-preview".into())
            .spawn(move || {
                // A visible capsule or opted-in preedit can wake this worker.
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
                        // A wake during model loading is covered by this snapshot.
                        let _ = rx.try_recv();
                        window.requested = window.received;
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
                        deliver(&state, through, result.text, composition.as_deref());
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
                if self.compose {
                    self.request(&mut window);
                }
            }
        }
    }

    fn request(&self, window: &mut Window) {
        if window.due()
            && self
                .wake
                .try_lock()
                .is_ok_and(|sender| sender.as_ref().is_some_and(|tx| tx.try_send(()).is_ok()))
        {
            window.requested = window.received;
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

fn deliver(state: &Mutex<Window>, through: usize, text: String, sink: Option<&dyn TextStreamSink>) {
    let update = state
        .lock()
        .unwrap()
        .deliver(through, text)
        .and_then(|text| sink.map(|sink| (sink, text.to_owned())));
    // Never hold a PCM lock across the core's session/phase check.
    if let Some((sink, text)) = update {
        sink.preview_composition(text);
    }
}

pub(super) fn poll(id: SessionId) -> Option<String> {
    let preview = ACTIVE.try_lock().ok()?.get(&id)?.upgrade()?;
    let mut window = preview.state.try_lock().ok()?;
    preview.request(&mut window);
    window.latest.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opted_in_preedit_requests_work_without_capsule_poll() {
        for compose in [false, true] {
            let (tx, rx) = mpsc::sync_channel(1);
            let preview = Preview {
                id: SessionId::new(),
                state: Arc::default(),
                wake: Mutex::new(Some(tx)),
                compose,
            };
            preview.push(&vec![0; STEP]);
            assert_eq!(rx.try_recv().is_ok(), compose);
            preview.push(&[0, 0]);
            assert!(rx.try_recv().is_err());
            preview.close();
            preview.push(&vec![0; STEP]);
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn offline_composition_uses_private_replacements_not_transcript_events() {
        #[derive(Default)]
        struct Sink(Mutex<Vec<String>>);
        impl TextStreamSink for Sink {
            fn publish(
                &self,
                _: openless_core::ports::TextStreamChunk,
            ) -> Result<(), openless_core::BackendError> {
                panic!("rolling window must not become a transcript")
            }
            fn preview_composition(&self, text: String) {
                self.0.lock().unwrap().push(text);
            }
        }
        let state = Mutex::new(Window::default());
        let sink = Sink::default();
        deliver(&state, 0, "胶囊".into(), None);
        deliver(&state, 0, "预编".into(), Some(&sink));
        deliver(&state, 0, "预编辑".into(), Some(&sink));
        assert_eq!(state.lock().unwrap().latest.as_deref(), Some("预编辑"));
        state.lock().unwrap().received = WINDOW;
        deliver(&state, 0, "expired".into(), Some(&sink));
        state.lock().unwrap().closed = true;
        deliver(&state, WINDOW, "late".into(), Some(&sink));
        assert_eq!(*sink.0.lock().unwrap(), ["预编", "预编辑"]);
    }

    #[test]
    fn preview_is_session_scoped_and_close_discards_pending_text() {
        let id = SessionId::new();
        let preview = Arc::new(Preview {
            id,
            state: Arc::default(),
            wake: Mutex::new(None),
            compose: false,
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
