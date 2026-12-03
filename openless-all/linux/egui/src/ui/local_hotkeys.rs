//! 窗口进程内的 egui 本地热键匹配与边沿生成。

use openless_core::shared_types::ShortcutBinding;
use openless_core::HotkeyRuntimeTarget;
use openless_linux_egui::local_hotkeys::{
    match_hotkey, next_local_press_id, LocalHotkey, LocalHotkeyEdge, LocalHotkeyEdgeKind,
};

use crate::ui::frontend::settings::{bare_modifier_name, captured_binding};

#[derive(Default)]
pub struct LocalHotkeyMatcher {
    pending_modifier: Option<String>,
    held: Option<HeldHotkey>,
}

struct HeldHotkey {
    hotkey: LocalHotkey,
    primary: String,
    key: Option<egui::Key>,
    press_id: u64,
}

impl LocalHotkeyMatcher {
    /// 轮询本帧 egui 输入并产出至多一个热键边沿（不消费事件）。
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        target: &HotkeyRuntimeTarget,
    ) -> Option<LocalHotkeyEdge> {
        if let Some(held) = self.held.take() {
            if held.key.is_none() && first_press_key(ctx).is_some() {
                return Some(LocalHotkeyEdge {
                    hotkey: held.hotkey,
                    kind: LocalHotkeyEdgeKind::Cancelled,
                    press_id: held.press_id,
                });
            }
            if !released(ctx, held.key, &held.primary) {
                self.held = Some(held);
                return None;
            } else {
                return Some(LocalHotkeyEdge {
                    hotkey: held.hotkey,
                    kind: LocalHotkeyEdgeKind::Released,
                    press_id: held.press_id,
                });
            }
        }

        let bare_modifier = ctx
            .input(|input| bare_modifier_name(input.modifiers))
            .map(str::to_string);
        if let Some(primary) = bare_modifier {
            let binding = ShortcutBinding {
                primary: primary.clone(),
                modifiers: Vec::new(),
            };
            if let Some(hotkey) = match_hotkey(target, &binding) {
                let press_id = next_local_press_id();
                self.held = Some(HeldHotkey {
                    hotkey: hotkey.clone(),
                    primary,
                    key: None,
                    press_id,
                });
                return Some(LocalHotkeyEdge {
                    hotkey,
                    kind: LocalHotkeyEdgeKind::Pressed,
                    press_id,
                });
            }
        }

        let (primary, modifiers) = captured_binding(ctx, &mut self.pending_modifier)?;
        if primary.is_empty() {
            return None;
        }
        let pressed = ShortcutBinding {
            primary: primary.clone(),
            modifiers,
        };
        let hotkey = match_hotkey(target, &pressed)?;
        let key = first_press_key(ctx);
        let press_id = next_local_press_id();
        match key {
            Some(key) => {
                self.held = Some(HeldHotkey {
                    hotkey: hotkey.clone(),
                    primary,
                    key: Some(key),
                    press_id,
                });
                Some(LocalHotkeyEdge {
                    hotkey,
                    kind: LocalHotkeyEdgeKind::Pressed,
                    press_id,
                })
            }
            None => Some(LocalHotkeyEdge {
                hotkey,
                kind: LocalHotkeyEdgeKind::Combined,
                press_id,
            }),
        }
    }
}

fn released(ctx: &egui::Context, key: Option<egui::Key>, primary: &str) -> bool {
    match key {
        Some(key) => ctx.input(|input| input.key_released(key)),
        None => bare_modifier_name(ctx.input(|input| input.modifiers)) != Some(primary),
    }
}

fn first_press_key(ctx: &egui::Context) -> Option<egui::Key> {
    ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                ..
            } if !matches!(
                key,
                egui::Key::Escape | egui::Key::Copy | egui::Key::Cut | egui::Key::Paste
            ) =>
            {
                Some(*key)
            }
            _ => None,
        })
    })
}
