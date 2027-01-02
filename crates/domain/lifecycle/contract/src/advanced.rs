use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

pub use openless_dictation_contract::MAX_STRATEGY_BYTES;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SuggestionPosition {
    #[default]
    NearInput,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VocabularyLearningSettings {
    pub observation_seconds: u32,
    pub suggestion_seconds: u32,
    pub max_phrase_chars: u32,
    pub suggestion_position: SuggestionPosition,
}

impl Default for VocabularyLearningSettings {
    fn default() -> Self {
        Self {
            observation_seconds: 60,
            suggestion_seconds: 10,
            max_phrase_chars: 12,
            suggestion_position: SuggestionPosition::NearInput,
        }
    }
}

impl VocabularyLearningSettings {
    pub const OBSERVATION_SECONDS: RangeInclusive<u32> = 10..=60;
    pub const SUGGESTION_SECONDS: RangeInclusive<u32> = 5..=60;
    pub const MAX_PHRASE_CHARS: RangeInclusive<u32> = 2..=32;

    pub fn valid(&self) -> bool {
        *self == self.normalized()
    }

    pub fn normalized(self) -> Self {
        let clamp =
            |value: u32, limits: RangeInclusive<u32>| value.clamp(*limits.start(), *limits.end());
        Self {
            observation_seconds: clamp(self.observation_seconds, Self::OBSERVATION_SECONDS),
            suggestion_seconds: clamp(self.suggestion_seconds, Self::SUGGESTION_SECONDS),
            max_phrase_chars: clamp(self.max_phrase_chars, Self::MAX_PHRASE_CHARS),
            ..self
        }
    }
}

/// The draft is quoted verbatim inside a fence that cannot occur in it.
pub fn strategy_prompt(draft: &str) -> String {
    const TEMPLATE: &str = include_str!("../../../../../shared/contract/polish-strategy.txt");
    let quoted = if draft.trim().is_empty() {
        "(empty — write the strategy from scratch)"
    } else {
        draft
    };
    let mut width = 3;
    let mut run = 0;
    for byte in quoted.bytes() {
        if byte == b'~' {
            run += 1;
            width = width.max(run + 1);
        } else {
            run = 0;
        }
    }
    TEMPLATE
        .replace("~~~", &"~".repeat(width))
        .replacen("__OPENLESS_EDITOR_DRAFT__", quoted, 1)
}
