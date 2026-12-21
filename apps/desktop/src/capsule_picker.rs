use crate::capsule_style_menu::{self as menu, Context, Focus};
use openless_core::{
    BackendError, DictationOutputTarget, DictationStyleSelection, OpenLessBackend, SessionId,
};
use openless_ui::HostMessage;
use parking_lot::Mutex;
use std::sync::Arc;

#[cfg_attr(target_os = "macos", path = "../../../platforms/macos/host/src/picker_focus.rs")]
#[cfg_attr(windows, path = "../../../platforms/windows/host/src/picker_focus.rs")]
mod focus;

static OWNER: Mutex<Option<focus::Owner>> = Mutex::new(None);

pub fn configure(
    core: &Arc<OpenLessBackend>,
    messages: async_channel::Sender<HostMessage>,
    keyboard: impl Fn() -> Option<(bool, [bool; 4])> + Send + Sync + 'static,
) {
    let source = Arc::downgrade(core);
    let epoch = source.clone();
    menu::configure_focus_fenced(
        Arc::new(move || {
            let core = source.upgrade()?;
            let target = core.dictation_picker_state()?;
            if !target.enabled
                || matches!(
                    core.dictation_output_target(),
                    Some(
                        DictationOutputTarget::AskComposer
                            | DictationOutputTarget::Qa
                            | DictationOutputTarget::VoiceEdit
                    )
                )
            {
                return None;
            }
            let (available, blocked_keys) = keyboard()?;
            let owner = OWNER.lock().clone()?;
            let (serial, pid, verified) = owner.current(focus::Scope {
                session: target.session_id,
                epoch: target.epoch,
            })?;
            Some(Context {
                session_id: target.session_id,
                style_epoch: target.epoch,
                mutable: target.mutable,
                skip_auto: target.skip_auto,
                picker_enabled: target.enabled,
                focus: Some(Focus(serial, pid)),
                keyboard_available: available && verified,
                blocked_keys,
            })
        }),
        Arc::new(move |event| messages.try_send(HostMessage::StyleMenu(event)).is_ok()),
        Arc::new(move || {
            epoch
                .upgrade()
                .map(|c| c.dictation_style_epoch())
                .unwrap_or(u64::MAX)
        }),
        Arc::new(|| {
            OWNER
                .lock()
                .as_ref()
                .map(focus::Owner::revision)
                .unwrap_or_default()
        }),
    );
}

pub fn toggle(core: &OpenLessBackend, id: SessionId) -> Result<(), BackendError> {
    let (target, epoch) = core.toggle_dictation_style_with_epoch(id)?;
    if target.selection != DictationStyleSelection::SkipAuto {
        menu::refresh();
        return Ok(());
    }
    if !core
        .dictation_picker_state()
        .is_some_and(|s| s.enabled && s.epoch == epoch)
        || !core.get_preferences().show_capsule
    {
        return Ok(());
    }
    let owner = {
        let mut slot = OWNER.lock();
        if slot.is_none() {
            match focus::Owner::start() {
                Ok(owner) => {
                    owner.set_observer(Arc::new(menu::refresh));
                    *slot = Some(owner);
                }
                Err(error) => {
                    log::warn!("Style picker focus unavailable: {error}");
                    return Ok(());
                }
            }
        }
        slot.clone().unwrap()
    };
    owner.submit(focus::Scope { session: id, epoch }, move || {
        menu::request_from_hotkey(&target, epoch);
    });
    Ok(())
}

pub fn stop() {
    menu::disconnect();
    OWNER.lock().take();
}
