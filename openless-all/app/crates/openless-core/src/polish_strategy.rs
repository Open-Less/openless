//! Bounded local Rhai policy evaluation between ASR and LLM polish.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;

use rhai::{AST, Dynamic, Engine, Map, Scope};

pub const ENTRY_POINT: &str = "strategy";
pub const MAX_SCRIPT_BYTES: usize = 32 * 1024;
pub const MAX_INPUT_TEXT_BYTES: usize = 128 * 1024;
pub const MAX_OPERATIONS: u64 = 50_000;
pub const MAX_CALL_LEVELS: usize = 16;
pub const MAX_STRING_BYTES: usize = 256 * 1024;
pub const MAX_COLLECTION_ITEMS: usize = 256;
pub const MIN_TEMPERATURE: f64 = 0.0;
pub const MAX_TEMPERATURE: f64 = 2.0;
pub const MIN_OUTPUT_TOKENS: u32 = 1;
pub const MAX_OUTPUT_TOKENS: u32 = 1_000_000;

pub const INPUT_KEY_TEXT: &str = "text";
pub const INPUT_KEY_CHAR_COUNT: &str = "charCount";
pub const INPUT_KEY_AUDIO_DURATION_MS: &str = "audioDurationMs";
pub const INPUT_KEY_LANGUAGE: &str = "language";
pub const INPUT_KEY_CONFIDENCE: &str = "confidence";
pub const INPUT_KEY_ASR_PROVIDER: &str = "asrProvider";
pub const INPUT_KEY_ASR_MODEL: &str = "asrModel";
pub const INPUT_KEYS: [&str; 7] = [
    INPUT_KEY_TEXT,
    INPUT_KEY_CHAR_COUNT,
    INPUT_KEY_AUDIO_DURATION_MS,
    INPUT_KEY_LANGUAGE,
    INPUT_KEY_CONFIDENCE,
    INPUT_KEY_ASR_PROVIDER,
    INPUT_KEY_ASR_MODEL,
];

pub const RETURN_ACTION_KEY: &str = "action";
pub const OVERRIDE_KEY_TEMPERATURE: &str = "temperature";
pub const OVERRIDE_KEY_MAX_TOKENS: &str = "maxTokens";
pub const OVERRIDE_KEY_REASONING_EFFORT: &str = "reasoningEffort";
pub const OVERRIDE_KEYS: [&str; 3] = [
    OVERRIDE_KEY_TEMPERATURE,
    OVERRIDE_KEY_MAX_TOKENS,
    OVERRIDE_KEY_REASONING_EFFORT,
];
pub const ALLOWED_RETURN_KEYS: [&str; 4] = [
    RETURN_ACTION_KEY,
    OVERRIDE_KEY_TEMPERATURE,
    OVERRIDE_KEY_MAX_TOKENS,
    OVERRIDE_KEY_REASONING_EFFORT,
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolishStrategyConfig {
    pub enabled: bool,
    pub script: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PolishStrategyInput {
    pub text: String,
    pub char_count: usize,
    pub audio_duration_ms: u64,
    pub language: Option<String>,
    pub confidence: Option<f32>,
    pub asr_provider: String,
    pub asr_model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PolishRequestOverrides {
    pub temperature_milli: Option<u32>,
    pub max_tokens: Option<u32>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

impl PolishRequestOverrides {
    pub fn temperature(&self) -> Option<f32> {
        self.temperature_milli.map(|value| value as f32 / 1_000.0)
    }

    pub fn is_empty(&self) -> bool {
        self.temperature_milli.is_none()
            && self.max_tokens.is_none()
            && self.reasoning_effort.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningEffort {
    None,
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    pub const ALL: [Self; 4] = [Self::None, Self::Low, Self::Medium, Self::High];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "none" => Some(Self::None),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolishStrategyAction {
    Skip,
    Polish,
    Request,
}

impl PolishStrategyAction {
    pub const ALL: [Self; 3] = [Self::Skip, Self::Polish, Self::Request];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Polish => "polish",
            Self::Request => "request",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "skip" => Some(Self::Skip),
            "polish" => Some(Self::Polish),
            "request" => Some(Self::Request),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolishStrategyDecision {
    Skip,
    Polish,
    Request(PolishRequestOverrides),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrategyError {
    Disabled,
    Empty,
    ScriptTooLarge,
    InputTooLarge,
    InvalidReturn,
    Runtime,
}

impl fmt::Display for StrategyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Disabled => "disabled",
            Self::Empty => "empty script",
            Self::ScriptTooLarge => "script exceeds the size limit",
            Self::InputTooLarge => "transcript exceeds the input limit",
            Self::InvalidReturn => "invalid strategy return",
            Self::Runtime => "script execution failed",
        })
    }
}

/// Evaluates a polish strategy, returning None on error to fail open.
pub fn evaluate(
    config: &PolishStrategyConfig,
    input: &PolishStrategyInput,
) -> Option<PolishStrategyDecision> {
    match evaluate_inner(config, input) {
        Ok(decision) => Some(decision),
        Err(error) => {
            if !matches!(error, StrategyError::Disabled | StrategyError::Empty) {
                log::warn!("[polish-strategy] {error}; falling back to normal polish policy");
            }
            None
        }
    }
}

const AST_CACHE_CAPACITY: usize = 16;

struct StrategyRuntime {
    engine: Engine,
    ast_cache: VecDeque<(String, AST)>,
}

impl StrategyRuntime {
    fn new() -> Self {
        let mut engine = Engine::new();
        engine.set_module_resolver(rhai::module_resolvers::StaticModuleResolver::new());
        engine.disable_symbol("import");
        engine.on_print(|_| {});
        engine.on_debug(|_, _, _| {});
        engine.set_max_operations(MAX_OPERATIONS);
        engine.set_max_call_levels(MAX_CALL_LEVELS);
        engine.set_max_string_size(MAX_STRING_BYTES);
        engine.set_max_array_size(MAX_COLLECTION_ITEMS);
        engine.set_max_map_size(MAX_COLLECTION_ITEMS);
        Self {
            engine,
            ast_cache: VecDeque::with_capacity(AST_CACHE_CAPACITY),
        }
    }

    fn eval(&mut self, script: &str, input: &PolishStrategyInput) -> Result<Dynamic, StrategyError> {
        let Self { engine, ast_cache } = self;
        let idx = if let Some(pos) = ast_cache.iter().position(|(cached, _)| cached == script) {
            if pos > 0 {
                if let Some(entry) = ast_cache.remove(pos) {
                    ast_cache.push_front(entry);
                }
            }
            0
        } else {
            let expression = format!("{script}\n{ENTRY_POINT}(input)");
            let ast = engine
                .compile(&expression)
                .map_err(|_| StrategyError::Runtime)?;
            if ast_cache.len() >= AST_CACHE_CAPACITY {
                ast_cache.pop_back();
            }
            ast_cache.push_front((script.to_string(), ast));
            0
        };
        let ast = &ast_cache[idx].1;
        let mut scope = Scope::new();
        scope.push("input", input_map(input));
        engine
            .eval_ast_with_scope::<Dynamic>(&mut scope, ast)
            .map_err(|_| StrategyError::Runtime)
    }
}

thread_local! {
    static STRATEGY_RUNTIME: RefCell<StrategyRuntime> = RefCell::new(StrategyRuntime::new());
}

fn evaluate_inner(
    config: &PolishStrategyConfig,
    input: &PolishStrategyInput,
) -> Result<PolishStrategyDecision, StrategyError> {
    if !config.enabled {
        return Err(StrategyError::Disabled);
    }
    if config.script.trim().is_empty() {
        return Err(StrategyError::Empty);
    }
    if config.script.len() > MAX_SCRIPT_BYTES {
        return Err(StrategyError::ScriptTooLarge);
    }
    if input.text.len() > MAX_INPUT_TEXT_BYTES {
        return Err(StrategyError::InputTooLarge);
    }

    let result = STRATEGY_RUNTIME.with(|cell| {
        if let Ok(mut runtime) = cell.try_borrow_mut() {
            runtime.eval(&config.script, input)
        } else {
            let mut runtime = StrategyRuntime::new();
            runtime.eval(&config.script, input)
        }
    })?;
    parse_decision(result)
}

fn input_map(input: &PolishStrategyInput) -> Map {
    let mut map = Map::new();
    map.insert(INPUT_KEY_TEXT.into(), input.text.clone().into());
    map.insert(
        INPUT_KEY_CHAR_COUNT.into(),
        (input.char_count as i64).into(),
    );
    map.insert(
        INPUT_KEY_AUDIO_DURATION_MS.into(),
        (input.audio_duration_ms as i64).into(),
    );
    map.insert(
        INPUT_KEY_LANGUAGE.into(),
        input
            .language
            .clone()
            .map(Dynamic::from)
            .unwrap_or(Dynamic::UNIT),
    );
    map.insert(
        INPUT_KEY_CONFIDENCE.into(),
        input
            .confidence
            .map(|value| Dynamic::from(value as f64))
            .unwrap_or(Dynamic::UNIT),
    );
    map.insert(
        INPUT_KEY_ASR_PROVIDER.into(),
        input.asr_provider.clone().into(),
    );
    map.insert(
        INPUT_KEY_ASR_MODEL.into(),
        input
            .asr_model
            .clone()
            .map(Dynamic::from)
            .unwrap_or(Dynamic::UNIT),
    );
    map
}

fn parse_decision(result: Dynamic) -> Result<PolishStrategyDecision, StrategyError> {
    let map = result
        .try_cast::<Map>()
        .ok_or(StrategyError::InvalidReturn)?;
    if map
        .keys()
        .any(|key| !ALLOWED_RETURN_KEYS.contains(&key.as_str()))
    {
        return Err(StrategyError::InvalidReturn);
    }
    let action = map
        .get(RETURN_ACTION_KEY)
        .and_then(|value| value.clone().try_cast::<String>())
        .ok_or(StrategyError::InvalidReturn)?;
    let overrides = parse_overrides(&map)?;
    match PolishStrategyAction::parse(&action) {
        Some(PolishStrategyAction::Skip) if overrides.is_empty() => Ok(PolishStrategyDecision::Skip),
        Some(PolishStrategyAction::Polish) if overrides.is_empty() => {
            Ok(PolishStrategyDecision::Polish)
        }
        Some(PolishStrategyAction::Request) => Ok(PolishStrategyDecision::Request(overrides)),
        _ => Err(StrategyError::InvalidReturn),
    }
}

fn parse_overrides(map: &Map) -> Result<PolishRequestOverrides, StrategyError> {
    let temperature_milli = match map.get(OVERRIDE_KEY_TEMPERATURE) {
        None => None,
        Some(value) => {
            let value = numeric_f64(value).ok_or(StrategyError::InvalidReturn)?;
            if !value.is_finite() || !(MIN_TEMPERATURE..=MAX_TEMPERATURE).contains(&value) {
                return Err(StrategyError::InvalidReturn);
            }
            Some((value * 1_000.0).round() as u32)
        }
    };
    let max_tokens = match map.get(OVERRIDE_KEY_MAX_TOKENS) {
        None => None,
        Some(value) => {
            let value = value
                .clone()
                .try_cast::<i64>()
                .ok_or(StrategyError::InvalidReturn)?;
            if !(i64::from(MIN_OUTPUT_TOKENS)..=i64::from(MAX_OUTPUT_TOKENS)).contains(&value) {
                return Err(StrategyError::InvalidReturn);
            }
            Some(value as u32)
        }
    };
    let reasoning_effort = match map.get(OVERRIDE_KEY_REASONING_EFFORT) {
        None => None,
        Some(value) => {
            let value = value
                .clone()
                .try_cast::<String>()
                .ok_or(StrategyError::InvalidReturn)?;
            Some(ReasoningEffort::parse(&value).ok_or(StrategyError::InvalidReturn)?)
        }
    };
    Ok(PolishRequestOverrides {
        temperature_milli,
        max_tokens,
        reasoning_effort,
    })
}

fn numeric_f64(value: &Dynamic) -> Option<f64> {
    value
        .clone()
        .try_cast::<f64>()
        .or_else(|| value.clone().try_cast::<i64>().map(|value| value as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: &str) -> PolishStrategyInput {
        PolishStrategyInput {
            text: text.to_string(),
            char_count: text.chars().filter(|c| !c.is_whitespace()).count(),
            audio_duration_ms: 1_250,
            language: Some("en".into()),
            confidence: Some(0.91),
            asr_provider: "test-asr".into(),
            asr_model: Some("tiny".into()),
        }
    }

    fn config(script: &str) -> PolishStrategyConfig {
        PolishStrategyConfig {
            enabled: true,
            script: script.into(),
        }
    }

    #[test]
    fn evaluates_skip_and_exposes_input() {
        let decision = evaluate(
            &config(
                r#"fn strategy(input) { if input["charCount"] <= 3 && input["language"] == "en" { #{ action: "skip" } } else { #{ action: "polish" } } }"#,
            ),
            &input("hi "),
        );
        assert_eq!(decision, Some(PolishStrategyDecision::Skip));
    }

    #[test]
    fn evaluates_request_overrides() {
        let decision = evaluate(
            &config(
                r#"fn strategy(input) { #{ action: "request", temperature: 0.4, maxTokens: 400, reasoningEffort: "low" } }"#,
            ),
            &input("a longer transcript"),
        );
        assert_eq!(
            decision,
            Some(PolishStrategyDecision::Request(PolishRequestOverrides {
                temperature_milli: Some(400),
                max_tokens: Some(400),
                reasoning_effort: Some(ReasoningEffort::Low),
            }))
        );
    }

    #[test]
    fn malformed_or_disabled_scripts_fail_open() {
        assert_eq!(
            evaluate(&PolishStrategyConfig::default(), &input("hello")),
            None
        );
        assert_eq!(
            evaluate(
                &config(r#"fn strategy(input) { #{ action: "unknown" } }"#),
                &input("hello")
            ),
            None
        );
        assert_eq!(
            evaluate(
                &config(r#"fn strategy(input) { #{ action: "polish", unsupported: true } }"#),
                &input("hello")
            ),
            None
        );
    }

    #[test]
    fn missing_values_are_unit_and_can_be_checked() {
        let mut value = input("hello");
        value.language = None;
        value.confidence = None;
        value.asr_model = None;
        let decision = evaluate(
            &config(
                r#"fn strategy(input) { if input["language"] == () && input["confidence"] == () { #{ action: "skip" } } else { #{ action: "polish" } } }"#,
            ),
            &value,
        );
        assert_eq!(decision, Some(PolishStrategyDecision::Skip));
    }

    #[test]
    fn filesystem_imports_fail_open_even_when_the_module_exists() {
        let path =
            std::env::temp_dir().join(format!("openless-strategy-{}.rhai", uuid::Uuid::new_v4()));
        crate::fs_ops::write(&path, "fn decision() { #{ action: \"skip\" } }").unwrap();
        let module = serde_json::to_string(path.with_extension("").to_str().unwrap()).unwrap();
        let direct =
            format!("import {module} as external; fn strategy(input) {{ external::decision() }}");
        let dynamic = format!(
            "fn strategy(input) {{ eval({}); #{{ action: \"skip\" }} }}",
            serde_json::to_string(&format!("import {module} as external;")).unwrap()
        );
        let direct_result = evaluate(&config(&direct), &input("hello"));
        let dynamic_result = evaluate(&config(&dynamic), &input("hello"));
        crate::fs_ops::remove_file(path).unwrap();
        assert_eq!(direct_result, None);
        assert_eq!(dynamic_result, None);
    }

    #[test]
    fn script_size_limit_fails_open() {
        let script = "x".repeat(MAX_SCRIPT_BYTES + 1);
        assert_eq!(evaluate(&config(&script), &input("hello")), None);
    }

    #[test]
    fn input_size_limit_and_infinite_loop_fail_open() {
        let huge = input(&"a".repeat(MAX_INPUT_TEXT_BYTES + 1));
        assert_eq!(
            evaluate(&config(r#"fn strategy(input) { #{ action: "skip" } }"#), &huge),
            None
        );
        assert_eq!(
            evaluate(
                &config(r#"fn strategy(input) { while true {} #{ action: "skip" } }"#),
                &input("hello"),
            ),
            None
        );
    }

    #[test]
    fn documented_override_bounds_and_incompatible_actions_are_enforced() {
        // Exact boundary values succeed.
        assert_eq!(
            evaluate(
                &config(
                    r#"fn strategy(input) { #{ action: "request", temperature: 0, maxTokens: 1, reasoningEffort: "none" } }"#
                ),
                &input("hello"),
            ),
            Some(PolishStrategyDecision::Request(PolishRequestOverrides {
                temperature_milli: Some(0),
                max_tokens: Some(1),
                reasoning_effort: Some(ReasoningEffort::None),
            }))
        );
        assert_eq!(
            evaluate(
                &config(
                    r#"fn strategy(input) { #{ action: "request", temperature: 2.0, maxTokens: 1000000, reasoningEffort: "high" } }"#
                ),
                &input("hello"),
            ),
            Some(PolishStrategyDecision::Request(PolishRequestOverrides {
                temperature_milli: Some(2_000),
                max_tokens: Some(MAX_OUTPUT_TOKENS),
                reasoning_effort: Some(ReasoningEffort::High),
            }))
        );

        // Out-of-bounds values and overrides on skip/polish fail open.
        for script in [
            r#"fn strategy(input) { #{ action: "request", temperature: -0.01 } }"#,
            r#"fn strategy(input) { #{ action: "request", temperature: 2.01 } }"#,
            r#"fn strategy(input) { #{ action: "request", maxTokens: 0 } }"#,
            r#"fn strategy(input) { #{ action: "request", maxTokens: 1000001 } }"#,
            r#"fn strategy(input) { #{ action: "request", reasoningEffort: "ultra" } }"#,
            r#"fn strategy(input) { #{ action: "skip", temperature: 0.4 } }"#,
            r#"fn strategy(input) { #{ action: "polish", maxTokens: 100 } }"#,
        ] {
            assert_eq!(evaluate(&config(script), &input("hello")), None, "{script}");
        }

        // Typed enums round-trip cleanly.
        for effort in ReasoningEffort::ALL {
            assert_eq!(ReasoningEffort::parse(effort.as_str()), Some(effort));
        }
        for action in PolishStrategyAction::ALL {
            assert_eq!(PolishStrategyAction::parse(action.as_str()), Some(action));
        }
    }

    #[test]
    fn agent_skill_examples_evaluate_as_documented() {
        let short_skip = r#"
fn strategy(input) {
    if input["charCount"] <= 3 {
        #{ action: "skip" }
    } else {
        #{ action: "polish" }
    }
}
"#;
        assert_eq!(
            evaluate(&config(short_skip), &input("ok")),
            Some(PolishStrategyDecision::Skip)
        );
        assert_eq!(
            evaluate(&config(short_skip), &input("hello world")),
            Some(PolishStrategyDecision::Polish)
        );

        let long_en_low_effort = r#"
fn strategy(input) {
    if input["language"] == "en" && input["charCount"] > 160 {
        #{ action: "request", reasoningEffort: "low" }
    } else {
        #{ action: "polish" }
    }
}
"#;
        let long_en = input(&"a".repeat(161));
        assert_eq!(
            evaluate(&config(long_en_low_effort), &long_en),
            Some(PolishStrategyDecision::Request(PolishRequestOverrides {
                temperature_milli: None,
                max_tokens: None,
                reasoning_effort: Some(ReasoningEffort::Low),
            }))
        );
        assert_eq!(
            evaluate(&config(long_en_low_effort), &input("short")),
            Some(PolishStrategyDecision::Polish)
        );
    }
}
