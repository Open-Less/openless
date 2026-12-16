//! Synchronous native-key registration participates in the Core settings transaction.
use super::*;

impl Coordinator {

    pub(crate) fn try_update_native_dictation_binding(&self) -> Result<(), String> {
        Err("Global dictation shortcuts are unavailable on mobile".into())
    }
}

pub(super) fn try_install_mouse_dictation(
    inner: &Arc<Inner>,
    binding: crate::types::ShortcutBinding,
) -> Result<(), String> {
    crate::shortcut_binding::validate_binding(&binding).map_err(|error| error.to_string())?;
    let mut slot = inner.mouse_dictation.lock();
    if inner.shutdown.load(Ordering::SeqCst) {
        return Err("Cannot register mouse shortcut during shutdown".into());
    }
    if slot.as_ref().is_some_and(|monitor| !monitor.is_running()) {
        slot.take();
    }
    if let Some(monitor) = slot.as_ref() {
        return monitor
            .update_binding(binding)
            .map_err(|error| error.to_string());
    }
    let bridge_inner = Arc::clone(inner);
    let monitor =
        crate::mouse_dictation::MouseDictationMonitor::start_with_bridge(binding, |rx| {
            std::thread::Builder::new()
                .name("openless-mouse-dictation-bridge".into())
                .spawn(move || combo_hotkey_bridge_loop(bridge_inner, rx))
                .map(|_| ())
                .map_err(|error| error.to_string())
        })?;
    *slot = Some(monitor);
    Ok(())
}
