use openless_linux_host::LinuxHotkeyEvent;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AdapterSource {
    Portal,
    Fcitx5,
    X11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeldDictation {
    source: AdapterSource,
    press_id: u64,
    combined: bool,
}

#[derive(Debug, Default)]
pub(super) struct HotkeyRouter {
    held_dictation: Option<HeldDictation>,
    held_translation: Option<AdapterSource>,
}

impl HotkeyRouter {
    fn winner(portal_owns: bool, fcitx5_active: bool, x11_active: bool) -> Option<AdapterSource> {
        if portal_owns {
            Some(AdapterSource::Portal)
        } else if fcitx5_active {
            Some(AdapterSource::Fcitx5)
        } else if x11_active {
            Some(AdapterSource::X11)
        } else {
            None
        }
    }

    pub(super) fn release_held_for(
        &mut self,
        source: AdapterSource,
        at: Instant,
    ) -> Vec<LinuxHotkeyEvent> {
        self.settle(|held| held == source, |held| held == source, at)
    }

    pub(super) fn release_all_held(&mut self, at: Instant) -> Vec<LinuxHotkeyEvent> {
        self.settle(|_| true, |_| true, at)
    }

    pub(super) fn reconcile_held(
        &mut self,
        portal_owns_dictation: bool,
        portal_owns_translation: bool,
        fcitx5_active: bool,
        x11_active: bool,
        at: Instant,
    ) -> Vec<LinuxHotkeyEvent> {
        self.settle(
            |held| Self::winner(portal_owns_dictation, fcitx5_active, x11_active) != Some(held),
            |held| Self::winner(portal_owns_translation, fcitx5_active, x11_active) != Some(held),
            at,
        )
    }

    // An adapter may own only one of the two physical keys. Retiring one
    // action must never release another listener's translation modifier.
    fn settle(
        &mut self,
        dictation: impl FnOnce(AdapterSource) -> bool,
        translation: impl FnOnce(AdapterSource) -> bool,
        at: Instant,
    ) -> Vec<LinuxHotkeyEvent> {
        let mut out = Vec::new();
        if let Some(held) = self.held_dictation.take_if(|held| dictation(held.source)) {
            let press_id = held.press_id;
            if !held.combined {
                out.push(LinuxHotkeyEvent::DictationCombined {
                    symbol: 0,
                    states: 0,
                    press_id,
                    at,
                });
            }
            out.push(LinuxHotkeyEvent::DictationReleased {
                symbol: 0,
                states: 0,
                press_id,
                at,
            });
        }
        if self
            .held_translation
            .take_if(|source| translation(*source))
            .is_some()
        {
            out.push(LinuxHotkeyEvent::TranslationPressed {
                at,
                symbol: 0,
                states: 0,
                pressed: false,
            });
        }
        out
    }

    pub(super) fn route(
        &mut self,
        source: AdapterSource,
        event: LinuxHotkeyEvent,
        portal_owns: bool,
        fcitx5_active: bool,
        x11_active: bool,
    ) -> Vec<LinuxHotkeyEvent> {
        match event {
            LinuxHotkeyEvent::DictationCombined {
                symbol,
                states,
                press_id,
                at,
            } => {
                if let Some(held) = self.held_dictation.as_mut() {
                    if held.source == source
                        && (press_id == 0 || held.press_id == press_id)
                        && !held.combined
                    {
                        held.combined = true;
                        return vec![LinuxHotkeyEvent::DictationCombined {
                            symbol,
                            states,
                            press_id: held.press_id,
                            at,
                        }];
                    }
                }
                Vec::new()
            }
            LinuxHotkeyEvent::DictationReleased {
                symbol,
                states,
                press_id,
                at,
            } => {
                if self.held_dictation.is_some_and(|held| {
                    held.source == source && (press_id == 0 || held.press_id == press_id)
                }) {
                    let held = self.held_dictation.take().expect("checked held dictation");
                    return vec![LinuxHotkeyEvent::DictationReleased {
                        symbol,
                        states,
                        press_id: held.press_id,
                        at,
                    }];
                }
                Vec::new()
            }
            LinuxHotkeyEvent::DictationPressed {
                symbol,
                states,
                press_id,
                at,
            } => {
                if Self::winner(portal_owns, fcitx5_active, x11_active) != Some(source) {
                    return Vec::new();
                }
                let mut out = Vec::new();
                if let Some(held) = self.held_dictation {
                    if held.source == source && held.press_id == press_id {
                        return out;
                    }
                    out.extend(self.settle(|_| true, |_| false, at));
                }
                self.held_dictation = Some(HeldDictation {
                    source,
                    press_id,
                    combined: false,
                });
                out.push(LinuxHotkeyEvent::DictationPressed {
                    symbol,
                    states,
                    press_id,
                    at,
                });
                out
            }
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. } => {
                if self.held_translation == Some(source) {
                    self.held_translation = None;
                    vec![event]
                } else {
                    Vec::new()
                }
            }
            LinuxHotkeyEvent::TranslationPressed { pressed: true, .. } => {
                if Self::winner(portal_owns, fcitx5_active, x11_active) != Some(source) {
                    return Vec::new();
                }
                if self.held_translation == Some(source) {
                    return Vec::new();
                }
                self.held_translation = Some(source);
                vec![event]
            }
            other => {
                if Self::winner(portal_owns, fcitx5_active, x11_active) == Some(source) {
                    vec![other]
                } else {
                    Vec::new()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn router_enforces_single_owner_per_action_and_prevents_reentrant_presses() {
        let mut router = HotkeyRouter::default();
        let now = Instant::now();

        // Portal owns dictation; Fcitx5 is also active for non-portal actions.
        let dictation_press = LinuxHotkeyEvent::DictationPressed {
            symbol: 0x20,
            states: 12,
            press_id: 10,
            at: now,
        };
        assert!(router
            .route(AdapterSource::Fcitx5, dictation_press, true, true, false)
            .is_empty());
        assert_eq!(
            router.route(AdapterSource::Portal, dictation_press, true, true, false),
            vec![dictation_press]
        );
        // Re-entrant duplicate press with same press_id is ignored.
        assert!(router
            .route(AdapterSource::Portal, dictation_press, true, true, false)
            .is_empty());
        // Secondary action not owned by Portal still triggers through Fcitx5 only.
        assert_eq!(
            router.route(
                AdapterSource::Fcitx5,
                LinuxHotkeyEvent::SwitchStylePressed,
                false,
                true,
                false,
            ),
            vec![LinuxHotkeyEvent::SwitchStylePressed]
        );
        assert!(router
            .route(
                AdapterSource::X11,
                LinuxHotkeyEvent::SwitchStylePressed,
                false,
                true,
                false,
            )
            .is_empty());
        // Release matches the held Portal press once.
        let release = LinuxHotkeyEvent::DictationReleased {
            symbol: 0x20,
            states: 12,
            press_id: 10,
            at: now + Duration::from_millis(50),
        };
        assert_eq!(
            router.route(AdapterSource::Portal, release, true, true, false),
            vec![release]
        );
        assert!(router
            .route(AdapterSource::Portal, release, true, true, false)
            .is_empty());
    }

    #[test]
    fn router_closes_hanging_dictation_once_on_switch_and_capture() {
        let mut router = HotkeyRouter::default();
        let now = Instant::now();

        let x11_press = LinuxHotkeyEvent::DictationPressed {
            symbol: 0xffea,
            states: 0,
            press_id: 77,
            at: now,
        };
        assert_eq!(
            router.route(AdapterSource::X11, x11_press, false, false, true),
            vec![x11_press]
        );
        // Switching X11 -> Fcitx5 synthesizes Combined then Released once.
        let settled = router.release_held_for(AdapterSource::X11, now + Duration::from_millis(20));
        assert_eq!(settled.len(), 2);
        assert!(matches!(
            settled[0],
            LinuxHotkeyEvent::DictationCombined { press_id: 77, .. }
        ));
        assert!(matches!(
            settled[1],
            LinuxHotkeyEvent::DictationReleased { press_id: 77, .. }
        ));
        // Late release from X11 is ignored after settlement.
        assert!(router
            .route(
                AdapterSource::X11,
                LinuxHotkeyEvent::DictationReleased {
                    symbol: 0xffea,
                    states: 0,
                    press_id: 77,
                    at: now + Duration::from_millis(30),
                },
                false,
                true,
                false,
            )
            .is_empty());

        // Hold on Fcitx5, receive Combined, then Portal takes over dictation -> only Released synthesized.
        let fcitx_press = LinuxHotkeyEvent::DictationPressed {
            symbol: 0xffea,
            states: 0,
            press_id: 88,
            at: now + Duration::from_millis(40),
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, fcitx_press, false, true, false),
            vec![fcitx_press]
        );
        let combined = LinuxHotkeyEvent::DictationCombined {
            symbol: 0,
            states: 0,
            press_id: 88,
            at: now + Duration::from_millis(45),
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, combined, false, true, false),
            vec![combined]
        );
        let takeover =
            router.reconcile_held(true, false, true, false, now + Duration::from_millis(50));
        assert_eq!(takeover.len(), 1);
        assert!(matches!(
            takeover[0],
            LinuxHotkeyEvent::DictationReleased { press_id: 88, .. }
        ));
    }

    #[test]
    fn router_interrupts_and_releases_before_same_source_replacement_press() {
        let mut router = HotkeyRouter::default();
        let now = Instant::now();

        let first_press = LinuxHotkeyEvent::DictationPressed {
            symbol: 0xffea,
            states: 0,
            press_id: 101,
            at: now,
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, first_press, false, true, false),
            vec![first_press]
        );

        let translation_down = LinuxHotkeyEvent::TranslationPressed {
            at: Instant::now(),
            symbol: 0xffe1,
            states: 0,
            pressed: true,
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, translation_down, false, true, false),
            vec![translation_down]
        );

        // Key-up for press 101 was lost. A second press from the same source
        // must emit Combined (interrupt) and Released for 101 before press 102,
        // without releasing the held translation modifier.
        let second_at = now + Duration::from_millis(500);
        let second_press = LinuxHotkeyEvent::DictationPressed {
            symbol: 0xffea,
            states: 0,
            press_id: 102,
            at: second_at,
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, second_press, false, true, false),
            vec![
                LinuxHotkeyEvent::DictationCombined {
                    symbol: 0,
                    states: 0,
                    press_id: 101,
                    at: second_at,
                },
                LinuxHotkeyEvent::DictationReleased {
                    symbol: 0,
                    states: 0,
                    press_id: 101,
                    at: second_at,
                },
                second_press,
            ]
        );

        // A late release for press 101 is ignored after replacement.
        assert!(router
            .route(
                AdapterSource::Fcitx5,
                LinuxHotkeyEvent::DictationReleased {
                    symbol: 0xffea,
                    states: 0,
                    press_id: 101,
                    at: second_at + Duration::from_millis(10),
                },
                false,
                true,
                false,
            )
            .is_empty());

        // If press 102 was already marked Combined before its key-up was lost,
        // replacing it with press 103 emits only Released before press 103.
        let combined_102 = LinuxHotkeyEvent::DictationCombined {
            symbol: 0,
            states: 0,
            press_id: 102,
            at: second_at + Duration::from_millis(20),
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, combined_102, false, true, false),
            vec![combined_102]
        );
        let third_at = second_at + Duration::from_millis(40);
        let third_press = LinuxHotkeyEvent::DictationPressed {
            symbol: 0xffea,
            states: 0,
            press_id: 103,
            at: third_at,
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, third_press, false, true, false),
            vec![
                LinuxHotkeyEvent::DictationReleased {
                    symbol: 0,
                    states: 0,
                    press_id: 102,
                    at: third_at,
                },
                third_press,
            ]
        );

        let translation_up = LinuxHotkeyEvent::TranslationPressed {
            at: Instant::now(),
            symbol: 0xffe1,
            states: 0,
            pressed: false,
        };
        assert_eq!(
            router.route(AdapterSource::Fcitx5, translation_up, false, true, false),
            vec![translation_up]
        );
    }
}
