//! Mobile-only, bounded AI and clipboard contracts. No editor or OS authority here.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiOperation {
    Ask,
    Polish,
    Expand,
    Outline,
}
impl AiOperation {
    pub fn prompt(self) -> &'static str {
        match self {
            Self::Ask => "Answer the supplied question concisely in its language. Do not claim access to applications or tools.",
            Self::Polish => "Lightly polish the supplied text, preserving meaning and language. Return only the revised text.",
            Self::Expand => "Expand the supplied text into coherent prose in its language. Preserve facts; do not invent factual details. Return only the expanded text.",
            Self::Outline => "Organize the supplied text into concise key points in its language. Preserve facts. Return only the key points.",
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiRequest {
    pub operation: AiOperation,
    pub text: String,
}
impl AiRequest {
    pub fn valid(&self) -> bool {
        valid_text(&self.text, 1024)
    }
}
pub fn valid_text(text: &str, limit: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().take(limit + 1).count() <= limit
        && !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiApply {
    Insert,
    Replace,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipboardRecommendation {
    pub text: String,
    pub age_ms: u64,
    pub pinned: bool,
}
