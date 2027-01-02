//! A local policy can choose whether to polish, never the destination,
//! credentials, prompt, output text or transport of a request.
use openless_dictation_contract::MAX_STRATEGY_BYTES;
use openless_providers_contract::Thinking;
use rhai::{Dynamic, Engine, Map, Scope};

const INPUT_LIMIT: usize = 128 * 1024;

pub struct StrategyInput<'a> {
    pub text: &'a str,
    pub audio_duration_ms: u64,
    pub language: Option<&'a str>,
    pub confidence: Option<f32>,
    pub asr_provider: &'a str,
    pub asr_model: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrategyDecision {
    Skip,
    Polish,
    Request(PolishRequestOverrides),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolishRequestOverrides {
    pub temperature_milli: Option<u32>,
    pub max_tokens: Option<u32>,
    pub reasoning_effort: Option<Thinking>,
}

impl StrategyInput<'_> {
    fn into_values(self) -> Option<Map> {
        let duration = i64::try_from(self.audio_duration_ms).ok()?;
        let characters = self.text.chars().filter(|c| !c.is_whitespace()).count();
        let string = |s: Option<&str>| s.map_or(Dynamic::UNIT, |v| Dynamic::from(v.to_owned()));
        Some(Map::from_iter([
            ("text".into(), Dynamic::from(self.text.to_owned())),
            ("charCount".into(), Dynamic::from_int(characters as i64)),
            ("audioDurationMs".into(), Dynamic::from_int(duration)),
            ("language".into(), string(self.language)),
            (
                "confidence".into(),
                self.confidence
                    .map_or(Dynamic::UNIT, |v| Dynamic::from_float(v.into())),
            ),
            (
                "asrProvider".into(),
                Dynamic::from(self.asr_provider.to_owned()),
            ),
            ("asrModel".into(), string(self.asr_model)),
        ]))
    }
}

/// Invalid scripts and incompatible decisions fall back to normal policy.
/// Never carry scope, diagnostics or transcript values to a subsequent call.
pub fn evaluate_strategy(source: &str, input: StrategyInput<'_>) -> Option<StrategyDecision> {
    if source.len() > MAX_STRATEGY_BYTES
        || source.trim().is_empty()
        || input.text.len() > INPUT_LIMIT
    {
        return None;
    }
    // The engine has no modules, clock or optimizer. Give scripts only Rhai
    // value operations and one bounded invocation, without host callbacks.
    let mut engine = Engine::new();
    engine
        .disable_symbol("eval")
        .disable_symbol("import")
        .disable_symbol("export")
        .on_print(|_| {})
        .on_debug(|_, _, _| {})
        .set_max_operations(50_000)
        .set_max_call_levels(16)
        .set_max_string_size(256 * 1024)
        .set_max_array_size(256)
        .set_max_map_size(256)
        .set_max_variables(256)
        .set_max_functions(128)
        .set_max_expr_depths(48, 32);
    let script = engine.compile(source).ok()?;
    let result = engine
        .call_fn::<Map>(
            &mut Scope::new(),
            &script,
            "strategy",
            (input.into_values()?,),
        )
        .ok()?;
    decision(result)
}

fn decision(mut fields: Map) -> Option<StrategyDecision> {
    let action = fields.remove("action")?.into_immutable_string().ok()?;
    match action.trim() {
        "skip" if fields.is_empty() => return Some(StrategyDecision::Skip),
        "polish" if fields.is_empty() => return Some(StrategyDecision::Polish),
        "request" => {}
        _ => return None,
    }
    let mut settings = PolishRequestOverrides::default();
    for (name, value) in fields {
        match name.as_str() {
            "maxTokens" => {
                let tokens = value.as_int().ok()?;
                if !(1..=1_000_000).contains(&tokens) {
                    return None;
                }
                settings.max_tokens = Some(tokens as u32);
            }
            "temperature" => {
                let number = value
                    .as_float()
                    .or_else(|_| value.as_int().map(|v| v as f64))
                    .ok()?;
                if !(0.0..=2.0).contains(&number) {
                    return None;
                }
                settings.temperature_milli = Some((number * 1000.0).round() as u32);
            }
            "reasoningEffort" => {
                settings.reasoning_effort =
                    Some(match value.into_immutable_string().ok()?.trim() {
                        "none" => Thinking::Off,
                        "low" => Thinking::Low,
                        "medium" => Thinking::Medium,
                        "high" => Thinking::High,
                        _ => return None,
                    });
            }
            _ => return None,
        }
    }
    Some(StrategyDecision::Request(settings))
}
