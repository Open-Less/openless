//! Old peers recognize Raw passthrough by exact prompt bytes, even on newer versions.
//! Only the synchronized representation needs those identifiers.

use super::{builtin, releases, BUILTIN_STYLE_PACK_RAW_ID};
use serde_json::Value;

pub(crate) enum RawRepresentation {
    Local,
    Wire,
}

impl RawRepresentation {
    pub(crate) fn apply(&self, pack: &mut Value, preferences: &mut Value) {
        if pack["id"] != BUILTIN_STYLE_PACK_RAW_ID
            || pack["kind"] != "builtin"
            || pack["baseMode"] != "raw"
            || pack["version"] != "1.2.0"
        {
            return;
        }
        let local = builtin(BUILTIN_STYLE_PACK_RAW_ID);
        let wire = releases::previous_mode(BUILTIN_STYLE_PACK_RAW_ID).expect("shipped Raw style");
        let (source, target) = match self {
            Self::Local => (wire, local),
            Self::Wire => (local, wire),
        };
        if pack["prompt"] == source.prompt {
            pack["prompt"] = Value::String(target.prompt.clone());
            // Legacy preferences mirror the built-in slot, unless explicitly customized.
            if let Some(raw) = preferences.pointer_mut("/styleSystemPrompts/raw") {
                if raw.as_str() == Some(source.prompt.as_str()) {
                    *raw = Value::String(target.prompt.clone());
                }
            }
        }
        if pack["selectionPrompt"] == source.selection_prompt {
            pack["selectionPrompt"] = Value::String(target.selection_prompt.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn raw_wire_checks_the_complete_identity_and_keeps_independent_custom_preferences() {
        let raw = builtin(BUILTIN_STYLE_PACK_RAW_ID);
        let original = json!(raw);
        let custom = json!({"styleSystemPrompts": {"raw": "  authored preference  "}});
        let mut preferences = custom.clone();
        let mut wire = original.clone();
        RawRepresentation::Wire.apply(&mut wire, &mut preferences);
        assert_ne!(wire["prompt"], original["prompt"]);
        assert_ne!(wire["selectionPrompt"], original["selectionPrompt"]);
        for (field, value) in [
            ("id", "user.raw"),
            ("kind", "imported"),
            ("baseMode", "light"),
            ("version", "1.1.0"),
            ("version", "unknown"),
            ("version", "1.3.0"),
        ] {
            for (direction, input) in [
                (RawRepresentation::Wire, &original),
                (RawRepresentation::Local, &wire),
            ] {
                let mut authored = input.clone();
                authored[field] = json!(value);
                let before = authored.clone();
                direction.apply(&mut authored, &mut preferences);
                assert_eq!(authored, before);
            }
        }
        RawRepresentation::Local.apply(&mut wire, &mut preferences);
        assert_eq!(wire, original);
        assert_eq!(preferences, custom);
    }
}
