use openless_core::shared_types::ShortcutBinding;
use parking_lot::Mutex;

pub fn replace<M, E>(
    slot: &Mutex<Option<M>>,
    binding: ShortcutBinding,
    install: impl FnOnce(ShortcutBinding) -> Result<M, E>,
) -> Result<(), E> {
    let mut slot = slot.lock();
    slot.take();
    if !binding.is_unassigned() && openless_core::legacy_modifier_trigger(&binding).is_none() {
        *slot = Some(install(binding)?);
    }
    Ok(())
}
