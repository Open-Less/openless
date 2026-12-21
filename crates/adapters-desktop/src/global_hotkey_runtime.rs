use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use parking_lot::Mutex;
use std::{
    cell::OnceCell,
    collections::HashMap,
    sync::{Arc, LazyLock, Once},
    thread::{self, ThreadId},
};

type Route = Arc<Mutex<Box<dyn FnMut(HotKeyState) + Send>>>;
static ROUTES: LazyLock<Mutex<HashMap<u32, Route>>> = LazyLock::new(Default::default);
static HANDLER: Once = Once::new();

thread_local! {
    static MANAGER: OnceCell<GlobalHotKeyManager> = const { OnceCell::new() };
}

pub struct RegisteredHotkey {
    key: HotKey,
    owner: ThreadId,
}

impl RegisteredHotkey {
    pub fn register(
        key: HotKey,
        route: impl FnMut(HotKeyState) + Send + 'static,
    ) -> Result<Self, String> {
        HANDLER.call_once(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                let route = ROUTES.lock().get(&event.id()).cloned();
                if let Some(route) = route {
                    route.lock()(event.state());
                }
            }));
        });
        if ROUTES.lock().contains_key(&key.id()) {
            return Err("Shortcut already in use".into());
        }
        MANAGER.with(|slot| {
            let manager = if let Some(manager) = slot.get() {
                manager
            } else {
                let created = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
                slot.get_or_init(|| created)
            };
            manager.register(key).map_err(|e| e.to_string())
        })?;
        ROUTES
            .lock()
            .insert(key.id(), Arc::new(Mutex::new(Box::new(route))));
        Ok(Self {
            key,
            owner: thread::current().id(),
        })
    }
}

impl Drop for RegisteredHotkey {
    fn drop(&mut self) {
        ROUTES.lock().remove(&self.key.id());
        if self.owner != thread::current().id() {
            log::warn!("Shortcut was dropped outside its registration thread");
            return;
        }
        let _ = MANAGER.try_with(|slot| {
            if let Some(manager) = slot.get() {
                if let Err(error) = manager.unregister(self.key) {
                    log::warn!("Unable to unregister shortcut: {error}");
                }
            }
        });
    }
}
