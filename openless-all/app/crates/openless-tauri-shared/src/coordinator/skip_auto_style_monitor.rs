//! Absolute replacement shared by settings changes and restore/rollback.
use openless_core::shared_types::ShortcutBinding;
use parking_lot::Mutex;

pub fn replace<M, E>(
    slot: &Mutex<Option<M>>,
    binding: ShortcutBinding,
    install: impl FnOnce(ShortcutBinding) -> Result<M, E>,
) -> Result<(), E> {
    let mut slot = slot.lock();
    // Drop before registration, including an installation that fails. The
    // restore journal can then apply its old target through this same function.
    slot.take();
    if !binding.is_unassigned() && openless_core::legacy_modifier_trigger(&binding).is_none() {
        *slot = Some(install(binding)?);
    }
    Ok(())
}
