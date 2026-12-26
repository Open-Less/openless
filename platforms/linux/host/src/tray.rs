#[cfg(target_os = "linux")]
mod menu;
#[cfg(any(target_os = "linux", test))]
mod registration;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::Lang;

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const ITEM_INTERFACE: &str = "org.kde.StatusNotifierItem";
const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const WATCHER_INTERFACE: &str = "org.kde.StatusNotifierWatcher";
const DBUS_PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DBUS_INTROSPECTABLE: &str = "org.freedesktop.DBus.Introspectable";
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(500);

const SHOW_ID: i32 = 1;
const PREVIOUS_STYLE_ID: i32 = 2;
const MICROPHONES_ID: i32 = 3;
const SEPARATOR_ID: i32 = 4;
const QUIT_ID: i32 = 5;
const STYLES_ID: i32 = 6;
const FIRST_MICROPHONE_ID: i32 = 100;
const FIRST_STYLE_ID: i32 = 1000;
const MAX_MICROPHONES: usize = (FIRST_STYLE_ID - FIRST_MICROPHONE_ID - 1) as usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    ShowMain,
    ActivatePreviousStyle,
    SelectStyle(String),
    SelectMicrophone(String),
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMicrophone {
    pub name: String,
    pub is_default: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStyle {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug)]
pub enum TrayError {
    Worker(String),
}

impl fmt::Display for TrayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Worker(message) => write!(f, "tray worker failed: {message}"),
        }
    }
}

impl std::error::Error for TrayError {}

enum TrayControl {
    SetMicrophones(Vec<TrayMicrophone>),
    SetStyles(Vec<TrayStyle>),
    SetLang(Lang),
    Shutdown,
}

#[cfg(any(target_os = "linux", test))]
enum ControlOutcome {
    Unchanged,
    Updated,
    Shutdown,
}

#[derive(Default)]
struct TrayMenuState {
    revision: u32,
    microphones: Vec<TrayMicrophone>,
    styles: Vec<TrayStyle>,
    lang: Option<Lang>,
}

impl TrayMenuState {
    fn command_for_id(&self, id: i32) -> Option<TrayCommand> {
        match id {
            SHOW_ID => Some(TrayCommand::ShowMain),
            PREVIOUS_STYLE_ID => Some(TrayCommand::ActivatePreviousStyle),
            QUIT_ID => Some(TrayCommand::Quit),
            FIRST_MICROPHONE_ID => Some(TrayCommand::SelectMicrophone(String::new())),
            id if id > FIRST_MICROPHONE_ID && id < FIRST_STYLE_ID => {
                let offset = id.checked_sub(FIRST_MICROPHONE_ID + 1)?;
                let index = usize::try_from(offset).ok()?;
                if index >= MAX_MICROPHONES {
                    return None;
                }
                self.microphones
                    .get(index)
                    .map(|device| TrayCommand::SelectMicrophone(device.name.clone()))
            }
            id if id >= FIRST_STYLE_ID => {
                let offset = id.checked_sub(FIRST_STYLE_ID)?;
                let index = usize::try_from(offset).ok()?;
                self.styles
                    .get(index)
                    .map(|style| TrayCommand::SelectStyle(style.id.clone()))
            }
            _ => None,
        }
    }

    #[cfg(any(target_os = "linux", test))]
    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1).max(1);
    }

    #[cfg(any(target_os = "linux", test))]
    fn apply_control(&mut self, control: TrayControl) -> ControlOutcome {
        match control {
            TrayControl::SetMicrophones(microphones) => {
                if self.microphones == microphones {
                    return ControlOutcome::Unchanged;
                }
                self.microphones = microphones;
                self.bump_revision();
                ControlOutcome::Updated
            }
            TrayControl::SetStyles(styles) => {
                if self.styles == styles {
                    return ControlOutcome::Unchanged;
                }
                self.styles = styles;
                self.bump_revision();
                ControlOutcome::Updated
            }
            TrayControl::SetLang(lang) => {
                if self.lang == Some(lang) {
                    return ControlOutcome::Unchanged;
                }
                self.lang = Some(lang);
                self.bump_revision();
                ControlOutcome::Updated
            }
            TrayControl::Shutdown => ControlOutcome::Shutdown,
        }
    }
}

pub struct LinuxTray {
    commands: mpsc::Receiver<TrayCommand>,
    control: mpsc::Sender<TrayControl>,
    last_error: Arc<Mutex<Option<String>>>,
    shutdown: Arc<AtomicBool>,
    done: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl LinuxTray {
    pub fn start(registered: Arc<AtomicBool>) -> Result<Self, TrayError> {
        registered.store(false, Ordering::Release);
        #[cfg(target_os = "linux")]
        {
            let (command_tx, command_rx) = mpsc::channel();
            let (control_tx, control_rx) = mpsc::channel();
            let last_error = Arc::new(Mutex::new(None));
            let shutdown = Arc::new(AtomicBool::new(false));
            let done = Arc::new((Mutex::new(false), Condvar::new()));
            let worker_error = Arc::clone(&last_error);
            let worker_registered = registered;
            let worker_shutdown = Arc::clone(&shutdown);
            let worker_done = Arc::clone(&done);
            let command_waker = std::thread::current();
            let worker = std::thread::Builder::new()
                .name("openless-tray-dbus".into())
                .spawn(move || {
                    struct WorkerDoneGuard {
                        registered: Arc<AtomicBool>,
                        done: Arc<(Mutex<bool>, Condvar)>,
                    }
                    impl Drop for WorkerDoneGuard {
                        fn drop(&mut self) {
                            self.registered.store(false, Ordering::Release);
                            let (lock, cvar) = &*self.done;
                            let mut finished =
                                lock.lock().unwrap_or_else(|poison| poison.into_inner());
                            *finished = true;
                            cvar.notify_all();
                        }
                    }
                    let _done = WorkerDoneGuard {
                        registered: Arc::clone(&worker_registered),
                        done: worker_done,
                    };
                    if let Err(error) = registration::transport::run(
                        command_tx,
                        control_rx,
                        worker_shutdown,
                        worker_registered,
                        command_waker,
                    ) {
                        *worker_error
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner()) = Some(error.to_string());
                    }
                })
                .map_err(|error| TrayError::Worker(error.to_string()))?;

            Ok(Self {
                commands: command_rx,
                control: control_tx,
                last_error,
                shutdown,
                done,
                worker: Some(worker),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(TrayError::Worker(
                "StatusNotifierItem is available only on Linux".into(),
            ))
        }
    }

    pub fn drain(&self, mut apply: impl FnMut(TrayCommand)) -> usize {
        let mut count = 0;
        while let Ok(command) = self.commands.try_recv() {
            count += 1;
            apply(command);
        }
        count
    }

    pub fn set_microphones(&self, microphones: Vec<TrayMicrophone>) -> Result<(), TrayError> {
        self.control
            .send(TrayControl::SetMicrophones(microphones))
            .map_err(|_| TrayError::Worker("tray worker has stopped".into()))
    }

    pub fn set_styles(&self, styles: Vec<TrayStyle>) -> Result<(), TrayError> {
        self.control
            .send(TrayControl::SetStyles(styles))
            .map_err(|_| TrayError::Worker("tray worker has stopped".into()))
    }

    pub fn set_lang(&self, lang: Lang) -> Result<(), TrayError> {
        self.control
            .send(TrayControl::SetLang(lang))
            .map_err(|_| TrayError::Worker("tray worker has stopped".into()))
    }

    pub fn take_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
    }
}

impl Drop for LinuxTray {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.control.send(TrayControl::Shutdown);
        let (lock, cvar) = &*self.done;
        let mut finished = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        while !*finished {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, timeout) = cvar
                .wait_timeout(finished, remaining)
                .unwrap_or_else(|poison| poison.into_inner());
            finished = guard;
            if timeout.timed_out() {
                break;
            }
        }
        let is_finished = *finished;
        drop(finished);
        if let Some(worker) = self.worker.take() {
            if is_finished {
                let _ = worker.join();
            } else {
                log::warn!(
                    "[linux] tray worker did not exit within {}ms; detaching to avoid blocking shutdown",
                    SHUTDOWN_TIMEOUT.as_millis()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_only_to_supported_commands() {
        let state = TrayMenuState {
            revision: 1,
            microphones: vec![TrayMicrophone {
                name: "Studio Mic".into(),
                is_default: true,
                selected: true,
            }],
            styles: Vec::new(),
            lang: None,
        };
        assert_eq!(state.command_for_id(SHOW_ID), Some(TrayCommand::ShowMain));
        assert_eq!(
            state.command_for_id(PREVIOUS_STYLE_ID),
            Some(TrayCommand::ActivatePreviousStyle)
        );
        assert_eq!(state.command_for_id(QUIT_ID), Some(TrayCommand::Quit));
        assert_eq!(
            state.command_for_id(FIRST_MICROPHONE_ID + 1),
            Some(TrayCommand::SelectMicrophone("Studio Mic".into()))
        );
        assert_eq!(state.command_for_id(MICROPHONES_ID), None);
        assert_eq!(
            state.command_for_id(FIRST_MICROPHONE_ID),
            Some(TrayCommand::SelectMicrophone(String::new()))
        );
        assert_eq!(state.command_for_id(999), None);
    }

    #[test]
    fn menu_updates_skip_noop_revisions_and_cap_microphones() {
        let mut state = TrayMenuState::default();
        let mics: Vec<TrayMicrophone> = (0..MAX_MICROPHONES + 5)
            .map(|index| TrayMicrophone {
                name: format!("Mic {index}"),
                is_default: index == 0,
                selected: false,
            })
            .collect();
        assert!(matches!(
            state.apply_control(TrayControl::SetMicrophones(mics.clone())),
            ControlOutcome::Updated
        ));
        assert_eq!(state.revision, 1);
        assert!(matches!(
            state.apply_control(TrayControl::SetMicrophones(mics)),
            ControlOutcome::Unchanged
        ));
        assert_eq!(state.revision, 1);
        assert_eq!(
            state.command_for_id(FIRST_MICROPHONE_ID + MAX_MICROPHONES as i32),
            Some(TrayCommand::SelectMicrophone(format!(
                "Mic {}",
                MAX_MICROPHONES - 1
            )))
        );
        assert_eq!(state.command_for_id(FIRST_STYLE_ID), None);
        assert!(matches!(
            state.apply_control(TrayControl::SetLang(Lang::En)),
            ControlOutcome::Updated
        ));
        assert_eq!(state.revision, 2);
        assert!(matches!(
            state.apply_control(TrayControl::SetLang(Lang::En)),
            ControlOutcome::Unchanged
        ));
        assert_eq!(state.revision, 2);
    }

    #[test]
    fn tray_capability_is_not_inferred_from_the_desktop_environment() {
        let snapshot =
            crate::LinuxCapabilitySnapshot::from_environment(None, Some(":0"), true, false);
        assert!(!snapshot.capabilities.supports_tray);
    }
}
