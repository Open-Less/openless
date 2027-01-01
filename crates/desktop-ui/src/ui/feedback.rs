use crate::shell::Workspace;
use gpui::{Context, Timer};
use std::time::Duration;

impl Workspace {
    /// Include the operation's serial in the value. Repeating the same action must
    /// get a full display interval, even if its previous timer is still pending.
    pub(crate) fn show_briefly<T: Clone + Eq + 'static>(
        &mut self,
        slot: fn(&mut Workspace) -> &mut Option<T>,
        value: T,
        duration: Duration,
        cx: &mut Context<Self>,
    ) {
        *slot(self) = Some(value.clone());
        cx.spawn(async move |view, cx| {
            Timer::after(duration).await;
            let _ = view.update(cx, |s, cx| {
                if expire(slot(s), &value) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

fn expire<T: Eq>(slot: &mut Option<T>, owner: &T) -> bool {
    slot.take_if(|current| current == owner).is_some()
}

#[cfg(test)]
mod tests {
    use super::expire;
    use crate::shell::CopyStatus::*;

    #[test]
    fn copy_clear_guard_prevents_stale_timer_from_clearing_newer_or_other_key() {
        let owner = ("oauth-code:7", Copied, 3);
        let mut exact = Some(owner);
        assert!(expire(&mut exact, &owner));
        assert!(exact.is_none());
        assert!(!expire(&mut exact, &owner));
        for replacement in [
            ("oauth-code:7", Copied, 4),
            ("other-record", Copied, 3),
            ("oauth-code:7", Failed, 3),
        ] {
            let mut slot = Some(replacement);
            assert!(!expire(&mut slot, &owner));
            assert_eq!(slot, Some(replacement));
        }
    }
}
