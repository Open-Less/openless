use super::{CollisionPolicy, HotkeyAction, Platform, SettingsError};
use HotkeyAction::*;
use openless_dictation_contract::{Gesture, Key, Shortcut, Side};

type Binding = (HotkeyAction, Shortcut);

/// A generic modifier conflicts with either side. Opposite explicit sides remain
/// distinct. Gesture timing cannot disambiguate the same physical key press.
#[derive(PartialEq, Eq)]
enum Physical {
    Modifier(&'static str, Option<Side>),
    Primary(String),
}

impl Physical {
    fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Modifier(a, left), Self::Modifier(b, right)) => {
                a == b && (left.is_none() || right.is_none() || left == right)
            }
            _ => self == other,
        }
    }

    fn parse(platform: Platform, key: &Key) -> Option<Self> {
        use Physical::*;
        Some(match key {
            Key::Shift(side) => Modifier("shift", Some(*side)),
            Key::Control(side) => Modifier("ctrl", Some(*side)),
            Key::Alt(side) => Modifier("alt", Some(*side)),
            Key::Meta(side) => Modifier("meta", Some(*side)),
            Key::Escape | Key::FinishRecording => return None,
            Key::Named(name) => match name.trim().to_ascii_lowercase().as_str() {
                "" | "escape" | "esc" => return None,
                "shift" => Modifier("shift", None),
                "ctrl" | "control" => Modifier("ctrl", None),
                "alt" | "option" | "opt" => Modifier("alt", None),
                "cmd" | "command" if platform != Platform::MacOs => Modifier("ctrl", None),
                "cmd" | "command" | "win" | "super" | "meta" => Modifier("meta", None),
                "return" => Primary("enter".into()),
                "del" => Primary("delete".into()),
                "up" | "down" | "left" | "right" => {
                    Primary(format!("arrow{}", name.trim().to_ascii_lowercase()))
                }
                other if other.contains(char::is_control) => return None,
                other => Primary(other.into()),
            },
        })
    }
}

struct Assigned {
    action: HotkeyAction,
    keys: Vec<Physical>,
}

fn admit(
    platform: Platform,
    action: HotkeyAction,
    binding: &Shortcut,
    assigned: &[Assigned],
) -> Result<Assigned, SettingsError> {
    use Physical::*;
    let invalid = SettingsError::InvalidHotkey(action);
    if binding.chord.is_empty() || binding.chord.len() > 5 {
        return Err(invalid);
    }
    let mut keys = Vec::new();
    for key in &binding.chord {
        let Some(physical) = Physical::parse(platform, key) else {
            return Err(invalid);
        };
        if keys.iter().any(|held| physical.overlaps(held)) {
            return Err(invalid);
        }
        keys.push(physical);
    }
    let primary = keys.iter().filter(|k| matches!(k, Primary(_))).count();
    if primary > 1 || (primary == 0 && keys.len() != 1) {
        return Err(invalid);
    }
    match action {
        Dictation | SelectionPolish if matches!(&keys[..], [Modifier("shift", None)]) => {
            return Err(invalid);
        }
        SkipAutoStyle if keys.len() == 1 && (platform == Platform::Windows || primary == 1) => {
            return Err(invalid);
        }
        StylePack(_) if primary == 0 => return Err(invalid),
        _ => {}
    }
    for held in assigned {
        if held.action == action
            || (keys.len() == held.keys.len()
                && keys
                    .iter()
                    .all(|k| held.keys.iter().any(|other| k.overlaps(other))))
        {
            return Err(SettingsError::Collision {
                kept: held.action,
                rejected: action,
            });
        }
    }
    Ok(Assigned { action, keys })
}

pub(super) fn resolve(
    platform: Platform,
    policy: CollisionPolicy,
    previous: &[Binding],
    requested: &mut Vec<Binding>,
) -> Result<Vec<HotkeyAction>, SettingsError> {
    let mut assigned = Vec::new();
    let mut adjusted = Vec::new();
    let mut candidates = std::mem::take(requested);
    candidates.sort_by_key(|(action, _)| match action {
        Dictation => 0,
        Translation => 1,
        Qa => 2,
        SwitchStyle => 3,
        OpenApp => 4,
        QuickNote => 5,
        SelectionPolish | SelectionVoice => 6,
        LessComputerVoice => 7,
        LessComputerPanel => 8,
        LessComputerQuick => 9,
        SkipAutoStyle => 10,
        StylePack(_) => 11,
    });
    for (action, shortcut) in candidates {
        match admit(platform, action, &shortcut, &assigned) {
            Ok(physical) => {
                assigned.push(physical);
                requested.push((action, shortcut));
            }
            Err(error) if policy == CollisionPolicy::Reject || action == Dictation => {
                return Err(error);
            }
            Err(_) => {
                adjusted.push(action);
                let old = previous
                    .iter()
                    .find(|(owner, _)| *owner == action)
                    .map(|(_, key)| key.clone());
                let fallback = (action == Translation).then(|| Shortcut {
                    chord: vec![Key::Named("Shift".into())],
                    gesture: Gesture::Hold,
                });
                for key in old.into_iter().chain(fallback) {
                    if let Ok(physical) = admit(platform, action, &key, &assigned) {
                        assigned.push(physical);
                        requested.push((action, key));
                        break;
                    }
                }
            }
        }
    }
    Ok(adjusted)
}
