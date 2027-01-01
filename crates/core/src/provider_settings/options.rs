//! Editable provider options share one description for reading and updating
//! their stored JSON documents. Unknown keys survive edits to known options.
use super::{fields, FieldError};
use crate::credentials::{
    ASR_ADVANCED_CONFIG_ACCOUNT as ASR, OMNI_REALTIME_OPTIONS_ACCOUNT as OMNI,
};
use serde_json::Value;

#[derive(Clone, Copy)]
pub struct Setting<T> {
    pub account: &'static str,
    pub key: &'static str,
    values: T,
}

pub type Toggle = Setting<bool>;
pub type Choice = Setting<&'static [&'static str]>;

pub const DDC: Toggle = Setting::new(ASR, "enableDdc", false);
pub const NONSTREAM: Toggle = Setting::new(ASR, "enableNonstream", false);
pub const ITN: Toggle = Setting::new(ASR, "enableItn", true);
pub const VERBOSE_JSON: Toggle = Setting::new(ASR, "verboseJson", false);
pub const REASONING_FALLBACK: Toggle = Setting::new(OMNI, "reasoningFallback", true);
pub const AUTH_MODE: Choice = Setting::new(OMNI, "authMode", &["bearer", "api-key", "headers"]);
pub const REASONING_EFFORT: Choice = Setting::new(
    OMNI,
    "reasoningEffort",
    &[
        "auto", "omit", "none", "minimal", "low", "medium", "high", "xhigh",
    ],
);
pub const BAILIAN_PROTOCOL: Choice = Setting::new(
    ASR,
    "bailianProtocol",
    &[
        "auto",
        "dashscope-realtime",
        "qwen-realtime",
        "multimodal",
        "qwen-multimodal",
        "async-transcription",
    ],
);
pub const CHUNK_DURATION_MS: Setting<()> = Setting::new(ASR, "chunkDurationMs", ());

pub struct Edit {
    account: &'static str,
    key: &'static str,
    value: Value,
}

impl Edit {
    pub fn account(&self) -> &'static str {
        self.account
    }
    pub fn apply(self, raw: &str) -> Result<String, FieldError> {
        fields::patch_option(raw, self.key, self.value)
    }
}

impl<T> Setting<T> {
    const fn new(account: &'static str, key: &'static str, values: T) -> Self {
        Self {
            account,
            key,
            values,
        }
    }
    fn edit(&self, value: Value) -> Edit {
        Edit {
            account: self.account,
            key: self.key,
            value,
        }
    }
}

impl Toggle {
    pub fn checked(self, raw: &str) -> bool {
        fields::option_values(raw)[self.key]
            .as_bool()
            .unwrap_or(self.values)
    }
    pub fn set(self, next: bool) -> Edit {
        self.edit(next.into())
    }
}

impl Choice {
    pub fn items(self, raw: &str) -> Vec<(&'static str, bool)> {
        let options = fields::option_values(raw);
        let selected = options[self.key].as_str().unwrap_or(self.values[0]);
        self.values
            .iter()
            .map(|&item| (item, item == selected))
            .collect()
    }
    pub fn select(self, index: usize) -> Option<Edit> {
        self.values.get(index).map(|&value| self.edit(value.into()))
    }
}

impl Setting<()> {
    pub fn milliseconds(self, raw: &str) -> Option<u64> {
        fields::option_values(raw)[self.key].as_u64()
    }
    pub fn parse(self, text: &str) -> Result<Edit, FieldError> {
        Ok(self.edit(fields::chunk_duration(text)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_preserve_defaults_and_unknown_values() {
        assert!(ITN.checked(""));
        assert!(!DDC.checked(""));
        let raw = ITN.set(false).apply(r#"{"x":true}"#).unwrap();
        assert!(!ITN.checked(&raw));
        assert_eq!(fields::option_values(&raw)["x"], true);
        let next = AUTH_MODE.select(2).unwrap().apply("").unwrap();
        assert_eq!(AUTH_MODE.items(&next)[2], ("headers", true));
        assert!(AUTH_MODE.select(3).is_none());
        assert!(CHUNK_DURATION_MS.parse("0").is_err());
        let chunk = CHUNK_DURATION_MS.parse("1000").unwrap().apply("").unwrap();
        assert_eq!(CHUNK_DURATION_MS.milliseconds(&chunk), Some(1000));
    }
}
