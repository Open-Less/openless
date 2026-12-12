//! Versioned, local-only scene policy. Scene hints can only REMOVE field capabilities.
use crate::ime_transaction::{FieldKind, PrivacyPolicy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scene {
    #[default]
    Unknown,
    Chat,
    Search,
    Code,
    Address,
    Email,
    Number,
    Password,
    Otp,
    Payment,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spacing {
    Literal,
    ExplicitOnly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenePolicy {
    pub version: u32,
    pub scene: Scene,
    pub literal: bool,
    pub spacing: Spacing,
    pub smart_punctuation: bool,
    pub associations: bool,
    pub personal_read: bool,
    pub learning: bool,
    pub cloud: bool,
}
impl ScenePolicy {
    pub fn resolve(scene: Scene, field: PrivacyPolicy) -> Self {
        let isolated = field.field != FieldKind::Normal
            || matches!(
                scene,
                Scene::Unknown | Scene::Password | Scene::Otp | Scene::Payment
            );
        let literal = isolated || matches!(scene, Scene::Code | Scene::Email | Scene::Number);
        let personal = !isolated && !literal && field.allow_personalization;
        Self {
            version: 1,
            scene,
            literal,
            spacing: if literal {
                Spacing::Literal
            } else {
                Spacing::ExplicitOnly
            },
            smart_punctuation: !literal && matches!(scene, Scene::Chat | Scene::Address),
            associations: personal && matches!(scene, Scene::Chat | Scene::Address),
            personal_read: personal,
            learning: personal,
            cloud: !isolated && !literal && matches!(scene, Scene::Chat | Scene::Search),
        }
    }
    /// Existing transaction gates enforce isolation, even on old clients that ignore output.
    pub fn privacy(self, original: PrivacyPolicy) -> PrivacyPolicy {
        PrivacyPolicy {
            field: if self.literal {
                FieldKind::Unknown
            } else {
                original.field
            },
            allow_personalization: original.allow_personalization && self.learning,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ime_scene_matrix_never_upgrades_sensitive_fields() {
        for field in [FieldKind::Normal, FieldKind::Password, FieldKind::Unknown] {
            for scene in [
                Scene::Unknown,
                Scene::Chat,
                Scene::Search,
                Scene::Code,
                Scene::Address,
                Scene::Email,
                Scene::Number,
                Scene::Password,
                Scene::Otp,
                Scene::Payment,
            ] {
                for allow_personalization in [false, true] {
                    let p = PrivacyPolicy {
                        field,
                        allow_personalization,
                    };
                    let s = ScenePolicy::resolve(scene, p);
                    if field != FieldKind::Normal
                        || matches!(
                            scene,
                            Scene::Unknown | Scene::Password | Scene::Otp | Scene::Payment
                        )
                    {
                        assert!(!s.personal_read && !s.learning && !s.cloud && !s.associations);
                        assert!(!s
                            .privacy(p)
                            .permits(crate::ime_transaction::DataUse::Learning));
                    }
                    if matches!(scene, Scene::Code | Scene::Email | Scene::Number) {
                        assert!(s.literal);
                        assert!(!s.smart_punctuation);
                        assert_eq!(s.spacing, Spacing::Literal);
                    }
                    assert!(!s.learning || allow_personalization);
                }
            }
        }
    }
}
