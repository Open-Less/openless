use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use openless_core::host_document::{edit_is_within_typed_text, minimal_edit, window_from_split};
use openless_core::ports::{EditObservationAdapter, EditObservationSink, HostContextAdapter};
use openless_core::{BackendError, BackendErrorCode};

use crate::fcitx5::SurroundingText;

pub const CURSOR_CONTEXT_BUDGET_CHARS: usize = 600;

const OBSERVE_INTERVAL: Duration = Duration::from_millis(250);

const SENSITIVE_PROGRAMS: &[&str] = &[
    "keepass",
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "terminal",
    "konsole",
    "alacritty",
    "kitty",
    "wezterm",
    "xterm",
    "terminator",
    "tilix",
    "guake",
    "yakuake",
    "putty",
    "tmux",
    "screen",
    "kgx",
    "foot",
    "urxvt",
    "contour",
    "suckless.st",
];

pub fn is_sensitive_program(program: &str) -> bool {
    let lowered = program.to_lowercase();
    lowered.rsplit('/').next() == Some("st") || SENSITIVE_PROGRAMS
        .iter()
        .any(|blocked| lowered.contains(blocked))
}

pub trait SurroundingReader: Send + Sync {
    fn read(&self) -> Result<Option<SurroundingText>, BackendError>;
}

#[derive(Default)]
pub struct FcitxSurrounding;

impl SurroundingReader for FcitxSurrounding {
    fn read(&self) -> Result<Option<SurroundingText>, BackendError> {
        crate::fcitx5::surrounding_text()
    }
}

/// Cursor-context reader chain used by the *default* adapters:
/// fcitx5 surrounding text first (the IME knows the focused field), then
/// AT-SPI (`Text` interface on the runtime-registered `TextAccess` target)
/// when the IME yields nothing. Both legs enforce the sensitive-program
/// policy before any text reaches a caller; the AT-SPI leg additionally
/// only reads a verified editable target captured from a focus event.
pub struct CompositeSurrounding;

impl SurroundingReader for CompositeSurrounding {
    fn read(&self) -> Result<Option<SurroundingText>, BackendError> {
        if let Some(text) = FcitxSurrounding.read()? {
            return Ok(Some(text));
        }
        let Some(access) = crate::text_access::shared() else {
            return Ok(None);
        };
        let text = crate::text_access::surrounding_text_atspi(&access)?;
        if text.as_ref().is_some_and(|t| is_sensitive_program(&t.program)) {
            return Ok(None);
        }
        Ok(text)
    }
}

pub fn cursor_context_from(surrounding: &SurroundingText) -> Option<String> {
    let chars: Vec<char> = surrounding.text.chars().collect();
    let cursor = surrounding.cursor.min(chars.len());
    let before: String = chars[..cursor].iter().collect();
    let after: String = chars[cursor..].iter().collect();
    let window = window_from_split(&before, &after, CURSOR_CONTEXT_BUDGET_CHARS)?;
    let split = window.cursor.min(window.text.chars().count());
    let before: String = window.text.chars().take(split).collect();
    let after: String = window.text.chars().skip(split).collect();
    Some(openless_core::prompts::cursor_context_input(
        &before, &after,
    ))
}

pub struct LinuxHostContextAdapter {
    reader: Arc<dyn SurroundingReader>,
    input_app: Option<openless_core::app_style_routing::InputApp>,
}

impl Default for LinuxHostContextAdapter {
    fn default() -> Self {
        Self {
            // Real wiring: fcitx5 surrounding text with AT-SPI fallback
            // (see `CompositeSurrounding`), so cursor context works in
            // fields the IME cannot describe but AT-SPI can.
            reader: Arc::new(CompositeSurrounding),
            input_app: None,
        }
    }
}

impl LinuxHostContextAdapter {
    #[allow(dead_code)]
    pub fn new(reader: Arc<dyn SurroundingReader>) -> Self {
        Self { reader, input_app: None }
    }

    pub(crate) fn for_target(reader: Arc<dyn SurroundingReader>, input_app: Option<openless_core::app_style_routing::InputApp>) -> Self {
        Self { reader, input_app }
    }
}

impl HostContextAdapter for LinuxHostContextAdapter {
    fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        self.input_app.clone()
    }
    fn capture(
        &self,
        include_cursor: bool,
    ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>> {
        let reader = Arc::clone(&self.reader);
        let input_app = self.input_app.clone();
        Box::pin(async move {
            let front_app = input_app.as_ref().map(|app| app.name.clone());
            if !include_cursor {
                #[cfg(target_os = "linux")]
                let front_app = front_app.or_else(crate::active_window::detect_active_program);
                return Ok(openless_core::HostContextCapture { front_app, cursor_context: None });
            }
            #[cfg(target_os = "linux")]
            let front_app = front_app.or_else(crate::active_window::detect_active_program);
            if !cursor_read_allowed(front_app.as_deref(), input_app.as_ref().map(|app| app.id.as_str())) {
                return Ok(openless_core::HostContextCapture { front_app, cursor_context: None });
            }
            let surrounding = tokio::task::spawn_blocking(move || reader.read())
                .await
                .map_err(|error| {
                    BackendError::new(
                        BackendErrorCode::Platform,
                        format!("cursor context task failed: {error}"),
                    )
                })??;
            let Some(surrounding) = surrounding else {
                log::debug!(
                    "[cursor-context] status=none (application reports no surrounding text)"
                );
                return Ok(openless_core::HostContextCapture::default());
            };
            if is_sensitive_program(&surrounding.program) {
                log::info!(
                    "[cursor-context] status=blocked program={} (sensitive application)",
                    surrounding.program
                );
                return Ok(openless_core::HostContextCapture {
                    front_app: Some(surrounding.program.clone()),
                    cursor_context: None,
                });
            }
            let context = cursor_context_from(&surrounding);
            match &context {
                Some(text) => log::info!(
                    "[cursor-context] status=ok program={} chars={}",
                    surrounding.program,
                    text.chars().count()
                ),
                None => log::info!(
                    "[cursor-context] status=empty program={}",
                    surrounding.program
                ),
            }
            Ok(openless_core::HostContextCapture {
                front_app: Some(surrounding.program),
                cursor_context: context,
            })
        })
    }
}

fn cursor_read_allowed(program: Option<&str>, app_id: Option<&str>) -> bool {
    program.is_some_and(|program| !program.trim().is_empty() && !is_sensitive_program(program))
        && !app_id.is_some_and(is_sensitive_program)
}

pub struct LinuxEditObservationAdapter {
    reader: Arc<dyn SurroundingReader>,
    armed: Mutex<Option<Arc<AtomicBool>>>,
}

impl Default for LinuxEditObservationAdapter {
    fn default() -> Self {
        Self {
            // Hand-edit ("手改错词") observation: watch the inserted text
            // through the same fcitx5 -> AT-SPI reader chain, so edits the
            // user makes by hand after insertion are fed back as
            // correction vocabulary even when the addon has no view.
            reader: Arc::new(CompositeSurrounding),
            armed: Mutex::new(None),
        }
    }
}

impl LinuxEditObservationAdapter {
    #[allow(dead_code)]
    pub fn new(reader: Arc<dyn SurroundingReader>) -> Self {
        Self {
            reader,
            armed: Mutex::new(None),
        }
    }
}

impl EditObservationAdapter for LinuxEditObservationAdapter {
    fn arm(
        &self,
        typed_text: String,
        sink: Arc<dyn EditObservationSink>,
    ) -> Result<(), BackendError> {
        self.disarm();
        if typed_text.trim().is_empty() {
            return Ok(());
        }
        let reader = Arc::clone(&self.reader);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop);
        let lifetime = sink.observation_duration();
        let spawned = std::thread::Builder::new()
            .name("openless-vocab-observer".into())
            .spawn(move || {
                observe_loop(reader, typed_text, sink, lifetime, stop_for_thread);
            });
        if let Err(error) = spawned {
            return Err(BackendError::new(
                BackendErrorCode::Platform,
                format!("failed to start vocabulary observer: {error}"),
            ));
        }
        *self.armed.lock().expect("observation slot poisoned") = Some(stop);
        Ok(())
    }

    fn disarm(&self) {
        let previous = self.armed.lock().expect("observation slot poisoned").take();
        if let Some(stop) = previous {
            stop.store(true, Ordering::Release);
        }
    }
}

fn observe_loop(
    reader: Arc<dyn SurroundingReader>,
    typed_text: String,
    sink: Arc<dyn EditObservationSink>,
    lifetime: Duration,
    stop: Arc<AtomicBool>,
) {
    let started = Instant::now();
    let mut baseline = match reader.read() {
        Ok(Some(surrounding)) if !is_sensitive_program(&surrounding.program) => surrounding.text,
        Ok(_) => return,
        Err(error) => {
            log::warn!("[vocab] observer could not read the baseline: {error}");
            return;
        }
    };
    while !stop.load(Ordering::Acquire) && started.elapsed() < lifetime {
        std::thread::sleep(OBSERVE_INTERVAL);
        if stop.load(Ordering::Acquire) {
            return;
        }
        let current = match reader.read() {
            Ok(Some(surrounding)) if !is_sensitive_program(&surrounding.program) => {
                surrounding.text
            }
            Ok(_) => return,
            Err(error) => {
                log::debug!("[vocab] observer stopped reading: {error}");
                return;
            }
        };
        if current == baseline {
            continue;
        }
        let Some(edit) = minimal_edit(&baseline, &current) else {
            baseline = current;
            continue;
        };
        if !edit_is_within_typed_text(&edit, &typed_text) {
            baseline = current;
            continue;
        }
        let accepted = sink.publish(edit);
        if accepted {
            baseline = current;
        } else {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn frozen_app_identity_does_not_require_document_access() {
        struct ForbiddenReader;
        impl super::SurroundingReader for ForbiddenReader {
            fn read(&self) -> Result<Option<crate::fcitx5::SurroundingText>, openless_core::BackendError> {
                panic!("metadata-only capture must never read the document");
            }
        }
        let app = openless_core::app_style_routing::InputApp { id: "linux:google-chrome".into(), name: "google-chrome".into() };
        let adapter = super::LinuxHostContextAdapter::for_target(std::sync::Arc::new(ForbiddenReader), Some(app.clone()));
        use openless_core::ports::HostContextAdapter;
        assert_eq!(adapter.input_app(), Some(app));
        let capture = adapter.capture(false).await.unwrap();
        assert_eq!(capture.front_app.as_deref(), Some("google-chrome"));
        assert!(capture.cursor_context.is_none());
    }
    use super::*;
    use openless_core::host_document::EditPair;

    fn surrounding(text: &str, cursor: usize) -> SurroundingText {
        SurroundingText {
            program: "gedit".into(),
            text: text.into(),
            cursor,
            anchor: cursor,
        }
    }

    #[tokio::test]
    async fn sensitive_and_unknown_targets_never_read_documents() {
        struct ForbiddenReader;
        impl SurroundingReader for ForbiddenReader {
            fn read(&self) -> Result<Option<SurroundingText>, BackendError> {
                panic!("policy must reject the target before reader.read()");
            }
        }
        for (name, id) in [
            ("KeePassXC", "linux:keepassxc"),
            ("org.gnome.Terminal", "linux:terminal"),
            ("editor", "linux:bitwarden"),
            ("foot", "linux:foot"),
            ("", ""),
        ] {
            let app = openless_core::app_style_routing::InputApp {
                name: name.into(), id: id.into(),
            };
            let adapter = LinuxHostContextAdapter::for_target(Arc::new(ForbiddenReader), Some(app));
            let capture = adapter.capture(true).await.unwrap();
            assert!(capture.cursor_context.is_none());
            assert_eq!(capture.front_app.as_deref(), Some(name));
        }
        assert!(!cursor_read_allowed(None, None));
    }

    #[test]
    fn sensitive_applications_are_blocked_case_insensitively() {
        assert!(is_sensitive_program("KeePassXC"));
        assert!(is_sensitive_program("org.gnome.Terminal"));
        assert!(is_sensitive_program("Alacritty"));
        assert!(!is_sensitive_program("gedit"));
        assert!(!is_sensitive_program("firefox"));
    }

    #[test]
    fn cursor_context_splits_at_the_reported_character_offset() {
        let text = "before|after";
        let cursor = text.chars().position(|c| c == '|').unwrap();
        let context = cursor_context_from(&surrounding(text, cursor)).expect("context");
        assert!(context.starts_with("before"));
        assert!(context.ends_with("after"));
    }

    #[test]
    fn blank_documents_produce_no_context() {
        assert!(cursor_context_from(&surrounding("   ", 0)).is_none());
    }

    #[test]
    fn an_out_of_range_cursor_is_clamped_instead_of_panicking() {
        let context = cursor_context_from(&surrounding("short text", 9_999)).expect("context");
        assert!(context.starts_with("short text"), "{context}");
    }

    #[test]
    fn budget_limits_how_much_text_reaches_the_model() {
        let text = "x".repeat(5_000);
        let context = cursor_context_from(&surrounding(&text, 2_500)).expect("context");
        let stripped: String = context
            .chars()
            .filter(|c| !openless_core::prompts::CURSOR_MARKER.contains(*c))
            .collect();
        assert!(
            stripped.chars().count() <= CURSOR_CONTEXT_BUDGET_CHARS + 8,
            "the budget must bound the characters, got {}",
            stripped.chars().count()
        );
    }

    struct ScriptedReader {
        samples: Mutex<Vec<String>>,
    }

    impl ScriptedReader {
        fn new(samples: &[&str]) -> Self {
            Self {
                samples: Mutex::new(samples.iter().map(|s| s.to_string()).collect()),
            }
        }
    }

    impl SurroundingReader for ScriptedReader {
        fn read(&self) -> Result<Option<SurroundingText>, BackendError> {
            let mut samples = self.samples.lock().unwrap();
            if samples.is_empty() {
                return Ok(None);
            }
            let text = samples.remove(0);
            let cursor = text.chars().count();
            Ok(Some(SurroundingText {
                program: "gedit".into(),
                text,
                cursor,
                anchor: cursor,
            }))
        }
    }

    struct RecordingSink {
        published: Mutex<Vec<EditPair>>,
        accept: bool,
    }

    impl EditObservationSink for RecordingSink {
        fn observation_duration(&self) -> Duration {
            Duration::from_secs(5)
        }

        fn publish(&self, edit: EditPair) -> bool {
            self.published.lock().unwrap().push(edit);
            self.accept
        }
    }

    #[test]
    fn an_edit_inside_the_inserted_text_is_published_once() {
        let reader = Arc::new(ScriptedReader::new(&[
            "the weather is nice today",
            "the weather is lovely today",
            "the weather is lovely today",
        ]));
        let sink = Arc::new(RecordingSink {
            published: Mutex::new(Vec::new()),
            accept: true,
        });
        observe_loop(
            reader as Arc<dyn SurroundingReader>,
            "weather is nice".into(),
            sink.clone() as Arc<dyn EditObservationSink>,
            Duration::from_secs(3),
            Arc::new(AtomicBool::new(false)),
        );
        let published = sink.published.lock().unwrap();
        assert_eq!(published.len(), 1, "one edit should be reported once");
        assert_eq!(published[0].source, "nice");
        assert_eq!(published[0].target, "lovely");
    }

    #[test]
    fn edits_outside_the_inserted_text_are_ignored() {
        let reader = Arc::new(ScriptedReader::new(&["start A end", "start B end"]));
        let sink = Arc::new(RecordingSink {
            published: Mutex::new(Vec::new()),
            accept: true,
        });
        observe_loop(
            reader as Arc<dyn SurroundingReader>,
            "inserted sentence".into(),
            sink.clone() as Arc<dyn EditObservationSink>,
            Duration::from_secs(1),
            Arc::new(AtomicBool::new(false)),
        );
        assert!(
            sink.published.lock().unwrap().is_empty(),
            "an edit outside the inserted text is not vocabulary"
        );
    }

    #[test]
    fn sensitive_application_stops_the_observer_before_reading() {
        let reader = Arc::new(ScriptedReader::new(&["password 123456"]));
        let sink = Arc::new(RecordingSink {
            published: Mutex::new(Vec::new()),
            accept: true,
        });
        observe_loop(
            reader as Arc<dyn SurroundingReader>,
            "password".into(),
            sink.clone() as Arc<dyn EditObservationSink>,
            Duration::from_secs(1),
            Arc::new(AtomicBool::new(false)),
        );
        assert!(sink.published.lock().unwrap().is_empty());
    }
}
