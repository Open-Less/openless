//! Shared style-pack DTOs, builtin definitions, and prompt selection rules.

use serde::{Deserialize, Serialize};

use crate::prompt_compose::{
    compile_dictation_prompt, glossary_preview, language_policy_block, PromptCompileRequest,
};
use crate::shared_types::UserPreferences;
use crate::types::PolishMode;

pub mod editing;
mod legacy_dictation;
mod raw_wire;
pub(crate) use raw_wire::RawRepresentation;
pub(crate) mod releases;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomStylePrompts {
    pub raw: String,
    pub light: String,
    pub structured: String,
    pub formal: String,
}

impl CustomStylePrompts {
    pub fn for_mode(&self, mode: PolishMode) -> &str {
        match mode {
            PolishMode::Raw => &self.raw,
            PolishMode::Light => &self.light,
            PolishMode::Structured => &self.structured,
            PolishMode::Formal => &self.formal,
        }
    }

    pub fn has_for_mode(&self, mode: PolishMode) -> bool {
        !self.for_mode(mode).trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct StyleSystemPrompts {
    pub raw: String,
    pub light: String,
    pub structured: String,
    pub formal: String,
}

impl StyleSystemPrompts {
    pub fn for_mode(&self, mode: PolishMode) -> &str {
        match mode {
            PolishMode::Raw => &self.raw,
            PolishMode::Light => &self.light,
            PolishMode::Structured => &self.structured,
            PolishMode::Formal => &self.formal,
        }
    }

    pub fn with_legacy_custom_prompts(mut self, legacy: &CustomStylePrompts) -> Self {
        const LEGACY_CUSTOM_PROMPT_MARKER: &str = "\n\n# 用户自定义附加要求\n";
        for mode in [
            PolishMode::Raw,
            PolishMode::Light,
            PolishMode::Structured,
            PolishMode::Formal,
        ] {
            let legacy_prompt = legacy.for_mode(mode);
            if legacy_prompt.trim().is_empty() {
                continue;
            }
            if self.for_mode(mode).contains(LEGACY_CUSTOM_PROMPT_MARKER) {
                continue;
            }
            let merged = format!(
                "{}\n\n# 用户自定义附加要求\n{}",
                self.for_mode(mode),
                legacy_prompt
            );
            match mode {
                PolishMode::Raw => self.raw = merged,
                PolishMode::Light => self.light = merged,
                PolishMode::Structured => self.structured = merged,
                PolishMode::Formal => self.formal = merged,
            }
        }
        self
    }
}

impl Default for StyleSystemPrompts {
    fn default() -> Self {
        Self {
            raw: default_style_system_prompt_for_mode(PolishMode::Raw),
            light: default_style_system_prompt_for_mode(PolishMode::Light),
            structured: default_style_system_prompt_for_mode(PolishMode::Structured),
            formal: default_style_system_prompt_for_mode(PolishMode::Formal),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StylePackKind {
    Builtin,
    Imported,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct StylePackExample {
    pub title: Option<String>,
    pub input: String,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct StylePack {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: Option<String>,
    pub version: String,
    pub kind: StylePackKind,
    pub base_mode: PolishMode,
    pub selection_prompt: String,
    #[serde(default)]
    pub voice_edit_prompt: String,
    pub prompt: String,
    pub examples: Vec<StylePackExample>,
    pub tags: Vec<String>,
    pub icon_path: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub enabled: bool,
    pub active: bool,
    pub recommended_model: Option<String>,
    pub compatible_app_version: Option<String>,
    pub origin_pack_id: Option<String>,
    pub origin_author_login: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StylePromptKind {
    DictationAsr,
    Selection,
    VoiceEdit,
}

pub fn style_pack_prompt(pack: &StylePack, kind: StylePromptKind) -> String {
    let upgraded = releases::upgraded_builtin(pack);
    let pack = upgraded.as_ref().unwrap_or(pack);
    match kind {
        StylePromptKind::DictationAsr => pack.prompt.clone(),
        StylePromptKind::Selection => {
            if pack.selection_prompt.trim().is_empty() {
                if !pack.prompt.trim().is_empty() {
                    pack.prompt.clone()
                } else {
                    default_style_system_prompt_for_mode(pack.base_mode)
                }
            } else {
                pack.selection_prompt.clone()
            }
        }
        StylePromptKind::VoiceEdit => pack.voice_edit_prompt.clone(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct StylePackRuntimeDiagnostics {
    pub pack_id: String,
    pub pack_name: String,
    pub pack_prompt: String,
    pub pack_prompt_chars: usize,
    pub context_premise: String,
    pub context_premise_chars: usize,
    pub hotword_block: String,
    pub hotword_block_chars: usize,
    pub history_instruction: String,
    pub history_instruction_chars: usize,
    pub single_turn_prompt: String,
    pub single_turn_prompt_chars: usize,
    pub multi_turn_prompt: String,
    pub multi_turn_prompt_chars: usize,
    pub working_languages: Vec<String>,
    pub hotwords: Vec<String>,
    pub context_window_minutes: u32,
    pub includes_context_premise: bool,
    pub includes_hotword_block: bool,
    pub includes_history_instruction: bool,
    pub preview_omits_front_app: bool,
}

pub(crate) fn build_style_pack_runtime_diagnostics(
    style_pack: &StylePack,
    preferences: &UserPreferences,
    hotwords: Vec<String>,
) -> StylePackRuntimeDiagnostics {
    let prompt = style_pack_prompt(style_pack, StylePromptKind::DictationAsr);
    let request = PromptCompileRequest {
        style_system_prompt: &prompt,
        hotwords: &hotwords,
        working_languages: &preferences.working_languages,
        chinese_script_preference: preferences.chinese_script_preference,
        output_language_preference: preferences.output_language_preference,
        ..Default::default()
    };
    let system = compile_dictation_prompt(&request).system;
    let context_premise = language_policy_block(
        request.working_languages,
        request.chinese_script_preference,
        request.output_language_preference,
    )
    .unwrap_or_default();
    let hotword_block = glossary_preview(&hotwords);
    let history_instruction = if preferences.polish_context_window_minutes > 0 {
        crate::prompts::RECENT_GUARD.to_owned()
    } else {
        String::new()
    };
    let system_chars = system.chars().count();
    StylePackRuntimeDiagnostics {
        pack_id: style_pack.id.clone(),
        pack_name: style_pack.name.clone(),
        pack_prompt_chars: prompt.chars().count(),
        pack_prompt: prompt,
        context_premise_chars: context_premise.chars().count(),
        hotword_block_chars: hotword_block.chars().count(),
        history_instruction_chars: history_instruction.chars().count(),
        includes_context_premise: !context_premise.is_empty(),
        includes_hotword_block: !hotword_block.is_empty(),
        includes_history_instruction: !history_instruction.is_empty(),
        context_premise,
        hotword_block,
        history_instruction,
        // Both wire fields describe the same stable system prefix. Recent
        // context belongs to the dynamic user message only.
        single_turn_prompt: system.clone(),
        single_turn_prompt_chars: system_chars,
        multi_turn_prompt: system,
        multi_turn_prompt_chars: system_chars,
        working_languages: preferences.working_languages.clone(),
        hotwords,
        context_window_minutes: preferences.polish_context_window_minutes,
        preview_omits_front_app: true,
    }
}

impl Default for StylePack {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            author: None,
            version: "1.0.0".into(),
            kind: StylePackKind::Imported,
            base_mode: PolishMode::Light,
            selection_prompt: String::new(),
            voice_edit_prompt: String::new(),
            prompt: String::new(),
            examples: Vec::new(),
            tags: Vec::new(),
            icon_path: None,
            created_at: None,
            updated_at: None,
            enabled: true,
            active: false,
            recommended_model: None,
            compatible_app_version: None,
            origin_pack_id: None,
            origin_author_login: None,
        }
    }
}

/// Returns whether translation is active for the current session (modifier pressed, target set, and target differs from sole working language).
pub fn translation_effective(
    modifier_seen: bool,
    translation_target_language: &str,
    working_languages: &[String],
) -> bool {
    if !modifier_seen {
        return false;
    }
    let target = translation_target_language.trim();
    if target.is_empty() {
        return false;
    }
    !(working_languages.len() == 1 && working_languages[0].trim() == target)
}

pub const BUILTIN_STYLE_PACK_RAW_ID: &str = "builtin.raw";
pub const BUILTIN_STYLE_PACK_LIGHT_ID: &str = "builtin.light";
pub const BUILTIN_STYLE_PACK_STRUCTURED_ID: &str = "builtin.structured";
pub const BUILTIN_STYLE_PACK_FORMAL_ID: &str = "builtin.formal";

pub fn builtin_style_pack_id(mode: PolishMode) -> &'static str {
    match mode {
        PolishMode::Raw => BUILTIN_STYLE_PACK_RAW_ID,
        PolishMode::Light => BUILTIN_STYLE_PACK_LIGHT_ID,
        PolishMode::Structured => BUILTIN_STYLE_PACK_STRUCTURED_ID,
        PolishMode::Formal => BUILTIN_STYLE_PACK_FORMAL_ID,
    }
}

pub fn default_active_style_pack_id() -> String {
    BUILTIN_STYLE_PACK_STRUCTURED_ID.to_string()
}

pub const BUILTIN_INTENT_ID: &str = "openless.intent-reconstruction";

/// Dictation and selection have distinct Core kernels but share one expression style.
/// Materialize both wire fields so imported packs can still customize them separately.
static BUILTINS: std::sync::LazyLock<[StylePack; 5]> = std::sync::LazyLock::new(|| {
    let mut packs: [StylePack; 5] =
        serde_json::from_str(include_str!("builtin_styles/catalog.json")).expect("built-in styles");
    for pack in &mut packs {
        pack.kind = StylePackKind::Builtin;
        pack.selection_prompt.clone_from(&pack.prompt);
        if pack.id != BUILTIN_INTENT_ID {
            pack.compatible_app_version = Some(env!("CARGO_PKG_VERSION").into());
        }
    }
    packs
});

fn builtin(id: &str) -> &'static StylePack {
    BUILTINS
        .iter()
        .find(|pack| pack.id == id)
        .expect("known style")
}

pub fn builtin_style_pack_for_mode(mode: PolishMode) -> StylePack {
    builtin(builtin_style_pack_id(mode)).clone()
}

pub fn builtin_intent_pack() -> StylePack {
    builtin(BUILTIN_INTENT_ID).clone()
}

pub fn builtin_style_packs() -> Vec<StylePack> {
    BUILTINS.to_vec()
}

pub fn default_style_system_prompt_for_mode(mode: PolishMode) -> String {
    builtin(builtin_style_pack_id(mode)).prompt.clone()
}

pub(crate) fn same_style_origin(left: &StylePack, right: &StylePack) -> bool {
    left.origin_pack_id.is_some()
        && left.origin_author_login.is_some()
        && left.origin_pack_id == right.origin_pack_id
        && left.origin_author_login == right.origin_author_login
}

pub(crate) fn normalize_synced_builtin_pack(pack: &mut StylePack) {
    if pack.kind != StylePackKind::Imported {
        return;
    }
    if releases::is_known_intent_release(pack) {
        pack.kind = StylePackKind::Builtin;
    }
}

pub(crate) fn requires_llm(mode: PolishMode, prompt: &str, passthrough: Option<&str>) -> bool {
    mode != PolishMode::Raw
        || (passthrough != Some(prompt)
            && prompt != builtin(BUILTIN_STYLE_PACK_RAW_ID).prompt
            && prompt
                != releases::previous_mode(BUILTIN_STYLE_PACK_RAW_ID)
                    .unwrap()
                    .prompt
            && prompt != legacy_dictation::legacy_raw_v1_0_prompt())
}

pub(crate) fn selection_requires_llm(mode: PolishMode, prompt: &str, instructed: bool) -> bool {
    instructed
        || mode != PolishMode::Raw
        || (prompt != builtin(BUILTIN_STYLE_PACK_RAW_ID).selection_prompt
            && prompt
                != releases::previous_mode(BUILTIN_STYLE_PACK_RAW_ID)
                    .unwrap()
                    .selection_prompt)
}

/// Reserved marker supported by authored and historical styles.
pub const HOTWORDS_PLACEHOLDER: &str = "{{HOTWORDS}}";

#[cfg(test)]
mod tests {
    use super::{
        build_style_pack_runtime_diagnostics, default_style_system_prompt_for_mode,
        style_pack_prompt, StylePack, StylePackKind, StylePromptKind,
    };
    use crate::shared_types::UserPreferences;
    use crate::types::PolishMode;

    #[test]
    fn runtime_diagnostics_use_the_core_prompt_composer() {
        let pack = StylePack {
            id: "fixture.pack".into(),
            name: "Fixture".into(),
            prompt: "STYLE\n\n{{HOTWORDS}}".into(),
            ..StylePack::default()
        };
        let preferences = UserPreferences::default();
        let diagnostics = build_style_pack_runtime_diagnostics(
            &pack,
            &preferences,
            vec!["OpenLess".into(), "  ".into()],
        );

        assert_eq!(diagnostics.pack_id, "fixture.pack");
        assert_eq!(diagnostics.hotwords, vec!["OpenLess", "  "]);
        assert_eq!(
            diagnostics.single_turn_prompt_chars,
            diagnostics.single_turn_prompt.chars().count()
        );
        assert!(diagnostics.hotword_block.contains("OpenLess"));
        assert!(!diagnostics.single_turn_prompt.contains("{{HOTWORDS}}"));
        assert!(diagnostics.preview_omits_front_app);
    }

    #[test]
    fn preview_matches_live_glossary_and_history_policy() {
        let mut context = crate::DictationContext::default();
        let pack = super::builtin_style_pack_for_mode(context.polish.mode);
        let mut preferences = UserPreferences::default();
        let mut words: Vec<String> = (0..125).rev().map(|i| format!("Term{i:03}")).collect();
        words.extend(["</glossary>".into(), "TERM001".into()]);
        context.polish.hotwords = words.clone();
        context.polish.prior_turns = vec![crate::PolishHistoryTurn {
            raw_text: "private".into(),
            polished_text: "recent text".into(),
        }];
        for window in [0, 5] {
            preferences.polish_context_window_minutes = window;
            context.polish.context_window_minutes = window;
            let preview = build_style_pack_runtime_diagnostics(&pack, &preferences, words.clone());
            let (system, user) = context.effective_polish_prompts("hello");
            assert_eq!(preview.single_turn_prompt, system);
            assert_eq!(preview.multi_turn_prompt, system);
            assert!(system.contains(&preview.hotword_block));
            assert!(preview.hotword_block.contains("&lt;/glossary>"));
            assert!(!preview.hotword_block.contains("Term120"));
            assert_eq!(preview.includes_history_instruction, window > 0);
            assert_eq!(preview.history_instruction.is_empty(), window == 0);
            assert_eq!(user.contains(crate::prompts::RECENT_GUARD), window > 0);
            assert_eq!(user.contains("recent text"), window > 0);
            assert!(!user.contains("private"));
        }
    }

    #[test]
    fn selection_prompt_preserves_explicit_and_legacy_imported_authorship() {
        let mut pack: StylePack = serde_json::from_value(serde_json::json!({
            "name": "Legacy imported", "kind": "imported", "prompt": "AUTHORED STYLE",
            "baseMode": "light"
        })).unwrap();
        assert!(pack.selection_prompt.is_empty());
        assert_eq!(style_pack_prompt(&pack, StylePromptKind::Selection), "AUTHORED STYLE");
        pack.selection_prompt = "SELECTION ONLY".into();
        assert_eq!(style_pack_prompt(&pack, StylePromptKind::Selection), "SELECTION ONLY");
        assert_eq!(style_pack_prompt(&pack, StylePromptKind::DictationAsr), "AUTHORED STYLE");
        pack.selection_prompt = " \n ".into();
        pack.prompt.clear();
        assert_eq!(
            style_pack_prompt(&pack, StylePromptKind::Selection),
            default_style_system_prompt_for_mode(PolishMode::Light)
        );
        pack.kind = StylePackKind::Builtin;
        pack.prompt = "DICTATION ONLY".into();
        assert_eq!(style_pack_prompt(&pack, StylePromptKind::Selection), "DICTATION ONLY");
    }

    #[test]
    fn raw_builtin_is_compact_and_preserves_legacy_passthrough_and_upgrade() {
        let legacy = super::legacy_dictation::legacy_raw_v1_0_prompt();
        let current = super::default_style_system_prompt_for_mode(PolishMode::Raw);
        assert!(current.chars().count() < legacy.chars().count() / 5);
        assert!(!super::requires_llm(PolishMode::Raw, &current, None));
        assert!(!super::requires_llm(PolishMode::Raw, &legacy, None));
        assert!(super::requires_llm(PolishMode::Raw, "custom raw prompt", None));

        let previous = super::releases::previous_mode(super::BUILTIN_STYLE_PACK_RAW_ID).unwrap();
        for prompt in [&current, &previous.prompt, &legacy] {
            let mut context = crate::DictationContext::default();
            context.polish.mode = PolishMode::Raw;
            context.polish.style_system_prompt = prompt.clone();
            assert!(!context.uses_llm_polisher());
            context.polish.translation_active = true;
            assert!(context.uses_llm_polisher());
            assert!(super::requires_llm(
                PolishMode::Raw,
                &format!("{prompt} "),
                None
            ));
        }
        for prompt in [&current, &previous.selection_prompt] {
            assert!(!super::selection_requires_llm(
                PolishMode::Raw,
                prompt,
                false
            ));
            assert!(super::selection_requires_llm(PolishMode::Raw, prompt, true));
            assert!(super::selection_requires_llm(
                PolishMode::Raw,
                &format!("{prompt} "),
                false
            ));
        }
        let mut old_pack = super::builtin_style_pack_for_mode(PolishMode::Raw);
        old_pack.version = "1.0.0".into();
        old_pack.prompt = legacy;
        assert_eq!(
            super::releases::released_dictation_version(&old_pack),
            Some("1.0.0")
        );
    }
}
