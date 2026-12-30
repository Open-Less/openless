//! Native-only live editor mailbox. Grants are consumed exactly once, never inferred from UI
//! events. The editor owner supplies a bounded FULL-document readback for verification; clients
//! that cannot provide it stay on the pre-admission legacy route. No network/model work here.
use crate::{
    ime_actor_registry::ImeActorRegistry,
    ime_host_bridge::{
        self as bridge, HostExecutor, HostOutcome, HostState, Id, Scope, WriteToken,
    },
    ime_transaction as tx,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, OnceLock},
};
use unicode_segmentation::UnicodeSegmentation;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeState {
    pub editor: Id,
    pub document_revision: Id,
    pub selection: bridge::Span,
    pub field: tx::FieldKind,
    pub verified: bool,
    pub composing_region: bool,
    pub document: String,
}
impl NativeState {
    fn base(&self) -> HostState {
        HostState {
            editor: self.editor,
            document_revision: self.document_revision,
            selection: self.selection,
            field: self.field,
            verified: self.verified,
            composing_region: self.composing_region,
        }
    }
    fn valid(&self) -> bool {
        self.field == tx::FieldKind::Normal
            && self.document.chars().take(4097).count() <= 4096
            && self.selection.start <= self.selection.end
            && self.selection.end as usize <= self.document.chars().count()
    }
}
#[derive(Serialize)]
struct NativeWrite {
    token: WriteToken,
    scope: Scope,
    kind: tx::WriteKind,
    expected: NativeState,
    replace: bridge::Span,
    text: String,
    consume_end: u32,
    selection_after: Option<bridge::Span>,
    expected_inserted: Option<String>,
}
struct Queued {
    action: NativeWrite,
    taken: bool,
    claimed: bool,
}
#[derive(Default)]
struct Port {
    state: Option<NativeState>,
    scope: Option<Scope>,
    queued: Option<Queued>,
    receipt: Option<(WriteToken, String)>,
    revoked: bool,
}
pub struct LiveExecutor {
    port: Arc<Mutex<Port>>,
}
impl HostExecutor for LiveExecutor {
    fn bind_scope(&mut self, scope: Option<Scope>) {
        if let Ok(mut p) = self.port.lock() {
            p.scope = scope;
        }
    }
    fn inspect(&mut self) -> Result<HostState, bridge::Error> {
        self.port
            .lock()
            .ok()
            .and_then(|p| p.state.as_ref().map(NativeState::base))
            .ok_or(bridge::Error::Executor)
    }
    fn write_once(&mut self, expected: HostState, write: tx::HostWrite) -> HostOutcome {
        let Ok(mut p) = self.port.lock() else {
            return HostOutcome::Immediate(tx::WriteResult::NotApplied);
        };
        let Some(state) = p.state.clone() else {
            return HostOutcome::Immediate(tx::WriteResult::NotApplied);
        };
        if state.base() != expected
            || !state.valid()
            || !expected.verified
            || expected.composing_region
            || p.queued.is_some()
        {
            return HostOutcome::Immediate(tx::WriteResult::NotApplied);
        }
        let Ok(start) = u32::try_from(write.replace_anchor.start) else {
            return HostOutcome::Immediate(tx::WriteResult::NotApplied);
        };
        let Ok(end) = u32::try_from(write.replace_anchor.end) else {
            return HostOutcome::Immediate(tx::WriteResult::NotApplied);
        };
        p.queued = Some(Queued {
            action: NativeWrite {
                token: write.token.into(),
                scope: write.scope.into(),
                kind: write.kind,
                expected: state,
                replace: bridge::Span { start, end },
                text: write.text().to_owned(),
                consume_end: write.consume_range.end as u32,
                selection_after: write.selection_after.as_ref().map(|r| bridge::Span {
                    start: r.start as u32,
                    end: r.end as u32,
                }),
                expected_inserted: write.undo_expected_text().map(str::to_owned),
            },
            taken: false,
            claimed: false,
        });
        HostOutcome::Pending
    }
    fn enqueue_asr(&mut self, _: Id, _: HostState, _: crate::ime_asr::AsrAttempt) {}
    fn recovery_ready(&mut self, _: WriteToken, _: tx::RecoveryEvidence) -> bool {
        false
    } // explicit native drain integration required, never a JSON claim
    fn cancel_asr(&mut self, _: Id) {}
    fn deletion_target(
        &mut self,
        current: HostState,
    ) -> Result<Option<(bridge::Span, String)>, bridge::Error> {
        let p = self.port.lock().map_err(|_| bridge::Error::Executor)?;
        let state = p.state.as_ref().ok_or(bridge::Error::Executor)?;
        if state.base() != current
            || !state.valid()
            || !current.verified
            || current.composing_region
        {
            return Err(bridge::Error::StaleScope);
        }
        if current.selection.start != current.selection.end {
            return Ok(Some((
                current.selection,
                slice(&state.document, current.selection),
            )));
        }
        let caret = current.selection.start as usize;
        if caret == 0 {
            return Ok(None);
        }
        let mut scalars = 0;
        for g in state.document.graphemes(true) {
            let end = scalars + g.chars().count();
            if end == caret {
                return Ok(Some((
                    bridge::Span {
                        start: scalars as u32,
                        end: end as u32,
                    },
                    g.to_owned(),
                )));
            }
            if end > caret {
                return Err(bridge::Error::InvalidInput);
            }
            scalars = end;
        }
        Err(bridge::Error::InvalidInput)
    }
    fn daily_document(&mut self, current: HostState) -> Result<String, bridge::Error> {
        let p = self.port.lock().map_err(|_| bridge::Error::Executor)?;
        let s = p.state.as_ref().ok_or(bridge::Error::Executor)?;
        if !s.valid() || !s.verified || s.composing_region || s.base() != current {
            return Err(bridge::Error::StaleScope);
        }
        Ok(s.document.clone())
    }
    fn prediction_context(&mut self) -> Option<(HostState, String)> {
        let p = self.port.lock().ok()?;
        let state = p.state.as_ref()?;
        if !state.valid() || !state.verified {
            return None;
        }
        let text: String = state
            .document
            .chars()
            .take(state.selection.start as usize)
            .collect();
        let tail: String = text
            .chars()
            .rev()
            .take(128)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        Some((state.base(), tail))
    }
    fn verify_undo_receipt(
        &mut self,
        token: WriteToken,
        current: HostState,
        range: bridge::Span,
        written: &str,
        replaced: &str,
    ) -> bool {
        let Ok(p) = self.port.lock() else {
            return false;
        };
        let Some(state) = &p.state else { return false };
        p.receipt
            .as_ref()
            .is_some_and(|(t, text)| *t == token && text == replaced)
            && state.base() == current
            && slice(&state.document, range) == written
    }
}
fn slice(s: &str, span: bridge::Span) -> String {
    s.chars()
        .skip(span.start as usize)
        .take(span.end.saturating_sub(span.start) as usize)
        .collect()
}
pub struct LiveActors {
    registry: ImeActorRegistry<LiveExecutor>,
    ports: Mutex<BTreeMap<u64, Arc<Mutex<Port>>>>,
}
fn error(code: &str) -> String {
    serde_json::json!({"ok":false,"error":code}).to_string()
}
fn ok() -> String {
    "{\"ok\":true}".into()
}
static RIME_IDENTITY: OnceLock<Mutex<Option<serde_json::Value>>> = OnceLock::new();
/// Trusted native ABI only, never a JSON command accepted from clients. Called after deployment
/// and retirement; capabilities only clone the observation and never enter Rime's lock domain.
pub fn observe_native_rime(payload: &str) -> bool {
    if payload.len() > 4096 {
        return false;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return false;
    };
    if !value["available"].is_boolean()
        || !value["revision"].is_string()
        || (value["available"] == true
            && !value["resource_digest"].as_str().is_some_and(|s| {
                s.strip_prefix("sha1:")
                    .is_some_and(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            }))
    {
        return false;
    }
    let Ok(mut slot) = RIME_IDENTITY.get_or_init(|| Mutex::new(None)).lock() else {
        return false;
    };
    *slot = Some(value);
    true
}
fn native_rime_identity() -> serde_json::Value {
    RIME_IDENTITY
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()
        .and_then(|v| v.clone())
        .unwrap_or_else(|| {
            serde_json::json!({
            "available":false,"revision":null,"schema":null,"resource_digest":null,
            "reason":"native_adapter_not_bound"})
        })
}
/// Unknown/missing runtime resources are null, never inferred from source-code presence.
/// Old clients retain protocol=1; new clients may supply required feature names.
fn capabilities(payload: &str, rank: Option<serde_json::Value>) -> String {
    if payload.len() > 4096 {
        return error("limit");
    }
    let features = [
        "bounded_full_document",
        "rank32_loader",
        "personal_async_io",
        "scene_policy_v1",
        "context_lexicon_v1",
        "speech_draft_only",
        "mixed_protection",
    ];
    let request: serde_json::Value = if payload.is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_str(payload) {
            Ok(v) => v,
            Err(_) => return error("capability_request"),
        }
    };
    if !request.is_object()
        || request.get("required").is_some_and(|v| {
            v.as_array().is_none_or(|a| {
                a.len() > 64 || a.iter().any(|v| v.as_str().is_none_or(|s| s.len() > 128))
            })
        })
    {
        return error("capability_request");
    }
    let required = request.get("required").and_then(|v| v.as_array());
    let mut missing: Vec<_> = required
        .into_iter()
        .flatten()
        .filter(|v| v.as_str().is_none_or(|s| !features.contains(&s)))
        .cloned()
        .collect();
    let protocol_ok = request
        .get("protocol")
        .is_none_or(|v| v.as_u64() == Some(1));
    let generation = crate::ime_resources::active_native_generation();
    let rime = native_rime_identity();
    let rank = rank.unwrap_or_else(|| serde_json::json!({"schema":crate::ime_reranker::rank32::SCHEMA_ID,"model":null,"default_enabled":false}));
    for (name, actual) in [
        (
            "core_revision",
            serde_json::json!(env!("OPENLESS_CORE_REVISION")),
        ),
        (
            "core_source_id",
            serde_json::json!(env!("OPENLESS_CORE_SOURCE_ID")),
        ),
        (
            "core_dirty",
            serde_json::json!(env!("OPENLESS_CORE_DIRTY") == "true"),
        ),
        (
            "rank_schema",
            serde_json::json!(crate::ime_reranker::rank32::SCHEMA_ID),
        ),
        ("rank_model", rank["model"].clone()),
        ("rime_available", rime["available"].clone()),
        ("rime_revision", rime["revision"].clone()),
        ("rime_schema", rime["schema"].clone()),
        ("rime_resource_digest", rime["resource_digest"].clone()),
        ("resource_generation", serde_json::json!(generation)),
    ] {
        if request
            .get(name)
            .is_some_and(|expected| actual.is_null() || expected != &actual)
        {
            missing.push(serde_json::json!(name));
        }
    }
    serde_json::json!({"ok":true,"protocol":1,"bounded_full_document":true,
        "core_revision":env!("OPENLESS_CORE_REVISION"),
        "core_source_id":env!("OPENLESS_CORE_SOURCE_ID"),
        "core_dirty":env!("OPENLESS_CORE_DIRTY") == "true",
        "rime":rime,
        "rank":rank,
        "speech":{"writer_mode":"draft_only","legacy_writer":false},
        "resource_generation":generation,"resource_identity_reason":"native_content_digest_independent_of_generation",
        "features":features,"missing":missing,"compatible":protocol_ok && missing.is_empty(),
        "fallback":"literal_local","scene_policy_version":1,
        "personal_io":{"bounded_images":2,"durability":"explicit_flush","cold_recovery":"retry_busy"}
    }).to_string()
}
fn handle(s: &str) -> Option<Id> {
    let n = s.parse::<u64>().ok()?;
    if n != 0 && n.to_string() == s {
        Some(Id(n))
    } else {
        None
    }
}
impl LiveActors {
    pub fn new() -> Self {
        Self {
            registry: ImeActorRegistry::new(16).expect("constant capacity"),
            ports: Mutex::new(BTreeMap::new()),
        }
    }
    /// Trusted native route ONLY. No UI/network endpoint; never log payloads or return grants
    /// to the candidate renderer. Caller runs dispatch off UI, actual edits on editor domain.
    pub fn call(&self, operation: &str, h: &str, payload: &str) -> String {
        if operation == "capabilities" {
            let rank = if h.is_empty() {
                None
            } else {
                let Some(id) = handle(h) else {
                    return error("handle");
                };
                match self.registry.rank_identity(id) {
                    Ok(value) => Some(value),
                    Err(_) => return error("capability_actor_unavailable"),
                }
            };
            return capabilities(payload, rank);
        }
        if payload.len() > bridge::HostBridge::<LiveExecutor>::MAX_FRAME_BYTES {
            return error("limit");
        }
        if operation == "create" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Config {
                dataset: String,
                replica: String,
                #[serde(default)]
                asset_dir: Option<std::path::PathBuf>,
                #[serde(default)]
                native_asset_dir: Option<std::path::PathBuf>,
                #[serde(default)]
                personal_dir: Option<std::path::PathBuf>,
            }
            if payload.len() > 4096 {
                return error("limit");
            }
            let Ok(config) = serde_json::from_str::<Config>(payload) else {
                return error("config");
            };
            let parse = |s: &str| {
                s.parse::<u128>()
                    .ok()
                    .filter(|n| *n != 0 && n.to_string() == s)
            };
            let replica = if config.replica == "auto" {
                Some(uuid::Uuid::new_v4().as_u128())
            } else {
                parse(&config.replica)
            };
            let (Some(dataset), Some(replica)) = (parse(&config.dataset), replica) else {
                return error("config");
            };
            let port = Arc::new(Mutex::new(Port::default()));
            let Ok(id) = self.registry.create_with_native_storage(
                dataset,
                replica,
                LiveExecutor { port: port.clone() },
                config.asset_dir.as_deref(),
                config.personal_dir.as_deref(),
                config.native_asset_dir.as_deref(),
            ) else {
                return error("registry");
            };
            let Ok(mut ports) = self.ports.lock() else {
                let _ = self.registry.destroy(id);
                return error("registry");
            };
            ports.insert(id.0, port);
            return serde_json::json!({"ok":true,"handle":id}).to_string();
        }
        let Some(id) = handle(h) else {
            return error("handle");
        };
        let port = self
            .ports
            .lock()
            .ok()
            .and_then(|ports| ports.get(&id.0).cloned());
        let Some(port) = port else {
            return error("destroyed");
        };
        match operation {
            "prepare_personal" => if self.registry.prepare_personal(id).is_ok() { ok() } else { error("personal_recovery_failed") },
            "translate_local" => {
                match self.translation_work(h,payload) {
                    Ok(request) if !request.cloud => serde_json::json!({"ok":true,"text":crate::ime_fifteen::local_translate(&request)}).to_string(),
                    _ => error("translation_denied"),
                }
            }
            "destroy" => {
                let result = self.registry.destroy(id);
                if let Ok(mut p) = port.lock() {
                    p.scope = None;
                    p.state = None;
                    p.queued = None;
                    p.receipt = None;
                }
                if let Ok(mut ports) = self.ports.lock() {
                    ports.remove(&id.0);
                }
                if result.is_ok() {
                    ok()
                } else {
                    error("destroyed")
                }
            }
            "revoke" => {
                if let Ok(mut p) = port.lock() {
                    p.scope = None;
                    p.revoked = true;
                }
                ok()
            }
            "state" => {
                let Ok(state) = serde_json::from_str::<NativeState>(payload) else {
                    return error("state");
                };
                if !state.valid() || !state.verified || state.composing_region {
                    if let Ok(mut p) = port.lock() {
                        p.scope = None;
                        p.state = None;
                        p.receipt = None;
                        p.revoked = true;
                    }
                    return error("unsupported_editor");
                };
                let Ok(mut p) = port.lock() else {
                    return error("state");
                };
                p.state = Some(state);
                ok()
            }
            "take" => {
                let Ok(mut p) = port.lock() else {
                    return error("state");
                };
                if let Some(q) = p.queued.as_mut() {
                    if !q.taken {
                        q.taken = true;
                        return serde_json::json!({"ok":true,"write":&q.action}).to_string();
                    }
                }
                serde_json::json!({"ok":true,"write":null}).to_string()
            }
            "claim" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Claim {
                    token: WriteToken,
                    state: NativeState,
                    grant: serde_json::Value,
                }
                let Ok(c) = serde_json::from_str::<Claim>(payload) else {
                    return error("claim");
                };
                let Ok(mut p) = port.lock() else {
                    return error("state");
                };
                if p.state
                    .as_ref()
                    .is_none_or(|s| s.base() != c.state.base() || s.document != c.state.document)
                {
                    return error("stale");
                }
                let scope = p.scope;
                let Some(q) = p.queued.as_mut() else {
                    return error("claim");
                };
                if serde_json::to_value(&q.action).ok().as_ref() != Some(&c.grant) {
                    return error("grant_mismatch");
                }
                if !q.taken
                    || q.claimed
                    || q.action.token != c.token
                    || scope != Some(q.action.scope)
                    || !c.state.valid()
                    || !c.state.verified
                    || c.state.composing_region
                    || c.state.base() != q.action.expected.base()
                    || c.state.document != q.action.expected.document
                {
                    return error("stale");
                }
                if let Some(text) = &q.action.expected_inserted {
                    if slice(&c.state.document, q.action.replace) != *text {
                        return error("stale");
                    }
                }
                q.claimed = true;
                let receipt = if q.action.kind == tx::WriteKind::Commit {
                    Some((q.action.token, slice(&c.state.document, q.action.replace)))
                } else {
                    None
                };
                if let Some(receipt) = receipt {
                    p.receipt = Some(receipt);
                }
                p.state = Some(c.state);
                ok()
            }
            "dispatch" | "dispatch_revoked" | "update_context_dictionary" | "update_contacts_context"
            | "update_calendar_context" | "clear_external_context" | "export_voice_hotwords"
            | "update_context_correction_rules" | "export_polish_lexicon_context" => {
                let named = !matches!(operation, "dispatch" | "dispatch_revoked");
                // ASR/voice stays on the existing isolated service after explicit handoff.
                let Ok(envelope) = serde_json::from_str::<bridge::Envelope>(payload) else {
                    if named { return error("lexicon_frame"); }
                    return self
                        .registry
                        .dispatch_json(id, payload)
                        .map(|r| serde_json::json!({"ok":true,"response":r}).to_string())
                        .unwrap_or_else(|_| error("registry"));
                };
                if named && !matches!((operation, &envelope.command),
                    ("update_context_dictionary", bridge::Command::UpdateContextDictionary { .. })
                    | ("update_contacts_context", bridge::Command::UpdateContactsContext { .. })
                    | ("update_calendar_context", bridge::Command::UpdateCalendarContext { .. })
                    | ("clear_external_context", bridge::Command::ClearExternalContext { .. })
                    | ("export_voice_hotwords", bridge::Command::ExportVoiceHotwords { .. })
                    | ("update_context_correction_rules", bridge::Command::UpdateContextCorrectionRules { .. })
                    | ("export_polish_lexicon_context", bridge::Command::ExportPolishLexiconContext { .. })
                ) {
                    return error("lexicon_command");
                }
                if matches!(
                    envelope.command,
                    bridge::Command::BeginAsr { .. }
                        | bridge::Command::PushAudio { .. }
                        | bridge::Command::StartAsr { .. }
                        | bridge::Command::DispatchAsr { .. }
                ) {
                    return error("voice_handoff_required");
                }
                let native_revoked = port.lock().map(|mut p| std::mem::take(&mut p.revoked)).unwrap_or(true);
                let revoked = native_revoked || operation == "dispatch_revoked"
                    || if matches!(envelope.command, bridge::Command::AckHostWrite { .. }) {
                        port.lock().ok().is_some_and(|p| {
                            p.queued
                                .as_ref()
                                .is_some_and(|q| p.scope != Some(q.action.scope))
                        })
                    } else {
                        false
                    };
                let response = match self.registry.dispatch_json_rebased(id, payload, revoked) {
                    Ok(r) => r,
                    Err(_) => {
                        if native_revoked {
                            if let Ok(mut p) = port.lock() { p.revoked = true; }
                        }
                        return error("registry");
                    }
                };
                if let Ok(parsed) = serde_json::from_str::<bridge::Response>(&response) {
                    for e in parsed.events {
                        if let bridge::Event::Acked { token, .. } = e {
                            if let Ok(mut p) = port.lock() {
                                if p.queued.as_ref().is_some_and(|q| q.action.token == token) {
                                    p.queued = None;
                                }
                            }
                        }
                    }
                }
                serde_json::json!({"ok":true,"response":response}).to_string()
            }
            _ => error("operation"),
        }
    }
}
impl LiveActors {
    pub fn ai_work(&self, h: &str, frame: &str) -> Result<crate::ime_twenty::AiRequest, String> {
        self.claim_generation(h, frame, false)
    }

    /// Only the on-device SLM worker may consume this request. Never retry via ai_work.
    pub fn local_slm_work(
        &self,
        h: &str,
        frame: &str,
    ) -> Result<crate::ime_twenty::AiRequest, String> {
        self.claim_generation(h, frame, true)
    }

    fn claim_generation(
        &self,
        h: &str,
        frame: &str,
        local_slm: bool,
    ) -> Result<crate::ime_twenty::AiRequest, String> {
        if frame.len() > 4096 {
            return Err("ai_frame".into());
        }
        let parsed: bridge::Envelope = serde_json::from_str(frame).map_err(|_| "ai_frame")?;
        if !matches!(
            (local_slm, parsed.command),
            (false, bridge::Command::ClaimAi { .. })
                | (true, bridge::Command::ClaimLocalSlm { .. })
        ) {
            return Err("ai_command".into());
        }
        let outer: serde_json::Value =
            serde_json::from_str(&self.call("dispatch", h, frame)).map_err(|_| "ai_reply")?;
        let response: bridge::Response =
            serde_json::from_str(outer["response"].as_str().ok_or("ai_denied")?)
                .map_err(|_| "ai_reply")?;
        response
            .events
            .into_iter()
            .find_map(|e| match e {
                bridge::Event::AiWork { request, .. } => Some(request),
                _ => None,
            })
            .ok_or("ai_denied".into())
    }
    /// Native provider admission: claim only this command, never a UI-supplied free-text request.
    pub fn translation_work(
        &self,
        h: &str,
        frame: &str,
    ) -> Result<crate::ime_fifteen::TranslationRequest, String> {
        if frame.len() > 4096 {
            return Err("translation_frame".into());
        }
        let parsed: bridge::Envelope =
            serde_json::from_str(frame).map_err(|_| "translation_frame")?;
        if !matches!(parsed.command, bridge::Command::ClaimTranslation { .. }) {
            return Err("translation_command".into());
        }
        let outer: serde_json::Value = serde_json::from_str(&self.call("dispatch", h, frame))
            .map_err(|_| "translation_reply")?;
        let response: bridge::Response =
            serde_json::from_str(outer["response"].as_str().ok_or("translation_denied")?)
                .map_err(|_| "translation_reply")?;
        response
            .events
            .into_iter()
            .find_map(|e| match e {
                bridge::Event::TranslationWork { request, .. } => Some(request),
                _ => None,
            })
            .ok_or("translation_denied".into())
    }
}
impl Default for LiveActors {
    fn default() -> Self {
        Self::new()
    }
}
fn native_actors() -> &'static LiveActors {
    static ACTORS: OnceLock<LiveActors> = OnceLock::new();
    ACTORS.get_or_init(LiveActors::new)
}
pub fn native_live_call(operation: &str, handle: &str, payload: &str) -> String {
    if operation == "prediction_traditional" {
        if !handle.is_empty() || payload.len() > 16384 {
            return error("prediction_rows_limit");
        }
        let Ok(mut rows) = serde_json::from_str::<Vec<String>>(payload) else {
            return error("prediction_rows_invalid");
        };
        if rows.len() > 16 || rows.iter().any(|s| s.is_empty() || s.chars().count() > 128) {
            return error("prediction_rows_limit");
        }
        for row in &mut rows {
            if !row.is_ascii() {
                *row = crate::ime_fourteen::script(row, true);
            }
        }
        return serde_json::json!({"ok":true,"rows":rows}).to_string();
    }
    if operation == "prediction_key" {
        // Only the local lookup key changes; never replace the editor context.
        if !handle.is_empty()
            || payload.is_empty()
            || payload.len() > 32
            || payload.chars().count() > 8
        {
            return error("prediction_key_limit");
        }
        let key = crate::ime_fourteen::script(payload, false);
        if key.is_empty() || key.chars().count() > 8 {
            return error("prediction_key_limit");
        }
        return serde_json::json!({"ok":true,"key":key}).to_string();
    }
    if operation == "resource_status" {
        return crate::ime_resources::warmup::status().to_string();
    }
    if operation == "staged_warmup" {
        if payload.len() > 16384 {
            return error("warmup limit");
        }
        return match serde_json::from_str(payload) {
            Ok(request) => match crate::ime_resources::warmup::start(request) {
                Ok(()) => ok(),
                Err(e) => error(e),
            },
            Err(_) => error("warmup config"),
        };
    }
    // Input/editor/capture activity revokes optional work, including an in-flight publication.
    // Observational capability calls do not change readiness or create resources.
    if !matches!(
        operation,
        "capabilities" | "speech_capabilities" | "speech_snapshot"
    ) {
        crate::ime_resources::shared_registry().invalidate_optional();
    }
    // JNI nativeImeActorLiveCall / N-API imeActorLiveCall share this handle-free interface.
    // Payload is a JSON string: "hidden", "background", "moderate", "critical", etc.
    if operation == "memory_signal" {
        if matches!(
            payload,
            "\"hidden\"" | "\"background\"" | "\"extension_stopping\""
        ) && native_actors().registry.flush_personal().is_err()
        {
            return error("personal_flush_failed");
        }
        return crate::ime_resources::memory_signal_json(payload);
    }
    if operation == "flush_personal" {
        return if native_actors().registry.flush_personal().is_ok() {
            ok()
        } else {
            error("personal_flush_failed")
        };
    }
    if operation == "speech_capabilities" {
        return serde_json::json!({"ok":true,"coordinator":true,"writer":"draft_only",
            "legacy_writer":false,"independent_deadlines":true})
        .to_string();
    }
    if operation.starts_with("speech_") {
        // The recording mailbox owns SpeechCoordinator and its independent deadline worker.
        // Production admission is DraftOnly; the old lease writer cannot be enabled by JSON.
        return crate::ime_sixteen::runtime::call(operation, handle, payload);
    }
    native_actors().call(operation, handle, payload)
}
pub fn native_ai_work(handle: &str, frame: &str) -> Result<crate::ime_twenty::AiRequest, String> {
    native_actors().ai_work(handle, frame)
}
pub fn native_translation_work(
    handle: &str,
    frame: &str,
) -> Result<crate::ime_fifteen::TranslationRequest, String> {
    native_actors().translation_work(handle, frame)
}

#[cfg(test)]
mod daily_tests;
#[cfg(test)]
mod pro_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prediction_script_is_bounded_and_handle_free() {
        let call = |op: &str, h: &str, p: &str| {
            serde_json::from_str::<serde_json::Value>(&native_live_call(op, h, p)).unwrap()
        };
        let key = "prediction_key";
        assert_eq!(call(key, "", "𠀀一二三今天天氣")["key"], "𠀀一二三今天天气");
        assert_eq!(call(key, "", &"𠀀".repeat(8))["ok"], true);
        for invalid in ["", "123456789", "𠀀𠀀𠀀𠀀𠀀𠀀𠀀𠀀𠀀"] {
            assert_eq!(call(key, "", invalid)["ok"], false);
        }
        assert_eq!(call(key, "1", "中國")["ok"], false);
        let batch = "prediction_traditional";
        let input = r#"["预报","預報","变化","OpenLess"]"#;
        assert_eq!(
            call(batch, "", input)["rows"],
            serde_json::json!(["預報", "預報", "變化", "OpenLess"])
        );
        assert_eq!(call(batch, "1", input)["ok"], false);
        assert_eq!(call(batch, "", "{} ")["ok"], false);
        let extra = serde_json::json!(vec!["人"; 17]).to_string();
        let long = serde_json::json!(["人".repeat(129)]).to_string();
        for invalid in [extra, long] {
            assert_eq!(call(batch, "", &invalid)["ok"], false);
        }
    }

    #[test]
    fn ime_capability_identity_gate_fails_closed_and_preserves_old_protocol() {
        let live = LiveActors::new();
        let query = |payload| {
            serde_json::from_str::<serde_json::Value>(&live.call("capabilities", "", payload))
                .unwrap()
        };
        let old = query("");
        assert_eq!(old["protocol"], 1);
        assert_eq!(old["compatible"], true);
        assert!(old["core_revision"].as_str().unwrap().len() >= 7);
        assert_eq!(old["speech"]["writer_mode"], "draft_only");
        assert!(old["rime"]["schema"].is_null());
        assert!(old["rank"]["model"].is_null());
        for payload in [
            r#"{"protocol":2}"#,
            r#"{"required":["speech_legacy_writer"]}"#,
            r#"{"core_revision":"wrong"}"#,
            r#"{"rank_schema":999}"#,
            r#"{"rime_schema":"luna_pinyin"}"#,
            r#"{"rank_model":"missing"}"#,
        ] {
            let result = query(payload);
            assert_eq!(result["compatible"], false, "{payload}");
            assert_eq!(result["fallback"], "literal_local");
        }
        assert_eq!(
            query(r#"{"required":["scene_policy_v1","personal_async_io"]}"#)["compatible"],
            true
        );
        assert_eq!(query(r#"{"required":false}"#)["ok"], false);
        assert_eq!(query("[]")["ok"], false);
    }
    #[test]
    fn memory_pressure_is_callable_without_an_editor_on_both_mobile_bridges() {
        for signal in [
            "hidden",
            "background",
            "moderate",
            "critical",
            "extension_stopping",
            "visible_idle",
        ] {
            let reply: serde_json::Value = serde_json::from_str(&native_live_call(
                "memory_signal",
                "",
                &serde_json::to_string(signal).unwrap(),
            ))
            .unwrap();
            assert_eq!(reply["ok"], true);
            assert!(reply["report"]["invalidated_epoch"].is_u64());
        }
        assert!(native_live_call("memory_signal", "", "50").contains("invalid_memory_signal"));
    }
    #[test]
    fn real_grant_mailbox_claim_ack_and_destroy_are_one_shot() {
        let live = LiveActors::new();
        let created: serde_json::Value =
            serde_json::from_str(&live.call("create", "", r#"{"dataset":"1","replica":"2"}"#))
                .unwrap();
        let h = created["handle"].as_str().unwrap();
        let state = serde_json::json!({"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"normal","verified":true,"composing_region":false,"document":""});
        assert!(live.call("state", h, &state.to_string()).contains("true"));
        let commands = vec![
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"verified"}),
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"你好","before":"","after":""}),
            serde_json::json!({"command":"lock_and_commit","revision":"1","candidate":null,"learning":null}),
        ];
        for (i, c) in commands.into_iter().enumerate() {
            let frame = serde_json::json!({"version":1,"request":(i+1).to_string(),"command":c});
            assert!(!live
                .call("dispatch", h, &frame.to_string())
                .contains("rejected"));
        }
        let grant: serde_json::Value = serde_json::from_str(&live.call("take", h, "")).unwrap();
        let token = grant["write"]["token"].clone();
        assert_eq!(grant["write"]["text"], "你好");
        assert!(live.call("take", h, "").contains("null"));
        let mut changed = grant["write"].clone();
        changed["text"] = serde_json::json!("篡改");
        assert!(live
            .call(
                "claim",
                h,
                &serde_json::json!({"token":token,"state":state,"grant":changed}).to_string()
            )
            .contains("grant_mismatch"));
        let claim = serde_json::json!({"token":token,"state":state,"grant":grant["write"]});
        assert_eq!(live.call("claim", h, &claim.to_string()), ok());
        assert!(live.call("claim", h, &claim.to_string()).contains("stale"));
        let ack = serde_json::json!({"version":1,"request":"4","command":{"command":"ack_host_write","token":token,"outcome":"applied"}});
        assert!(live.call("dispatch", h, &ack.to_string()).contains("acked"));
        assert_eq!(live.call("destroy", h, ""), ok());
        assert!(live
            .call("claim", h, &claim.to_string())
            .contains("destroyed"));
    }
    #[test]
    fn revoke_after_claim_before_applied_ack_never_consumes_or_learns() {
        let live = LiveActors::new();
        let c: serde_json::Value =
            serde_json::from_str(&live.call("create", "", r#"{"dataset":"1","replica":"auto"}"#))
                .unwrap();
        let h = c["handle"].as_str().unwrap();
        let state = serde_json::json!({"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"normal","verified":true,"composing_region":false,"document":""});
        live.call("state", h, &state.to_string());
        let send = |r: u64, command: serde_json::Value| -> serde_json::Value {
            let out: serde_json::Value = serde_json::from_str(
                &live.call(
                    "dispatch",
                    h,
                    &serde_json::json!({"version":1,"request":r.to_string(),"command":command})
                        .to_string(),
                ),
            )
            .unwrap();
            serde_json::from_str(out["response"].as_str().unwrap()).unwrap()
        };
        send(
            1,
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"verified"}),
        );
        send(
            2,
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"nihao","before":"","after":""}),
        );
        let ticket = send(
            3,
            serde_json::json!({"command":"reserve_candidates","source":"local"}),
        )["events"][0]["ticket"]
            .clone();
        let published = send(
            4,
            serde_json::json!({"command":"publish_candidates","ticket":ticket,"candidates":[{"id":"1","text":"你好","consume_end":5}],"raw_preferred":false}),
        );
        let revision = published["events"][0]["snapshot"]["revision"].clone();
        send(
            5,
            serde_json::json!({"command":"lock_and_commit","revision":revision,"candidate":"1","learning":{"kind":"frequent_word"}}),
        );
        let grant: serde_json::Value = serde_json::from_str(&live.call("take", h, "")).unwrap();
        let token = grant["write"]["token"].clone();
        assert_eq!(
            live.call(
                "claim",
                h,
                &serde_json::json!({"token":token,"state":state,"grant":grant["write"]})
                    .to_string()
            ),
            ok()
        );
        live.call("revoke", h, "");
        // Later bookkeeping can rebind the same scope; explicit owner revocation must still
        // invalidate Core before this delayed ack is processed.
        let rebound: Scope = serde_json::from_value(grant["write"]["scope"].clone()).unwrap();
        live.ports
            .lock()
            .unwrap()
            .get(&h.parse::<u64>().unwrap())
            .unwrap()
            .lock()
            .unwrap()
            .scope = Some(rebound);
        let frame=serde_json::json!({"version":1,"request":"6","command":{"command":"ack_host_write","token":token,"outcome":"applied"}}).to_string();
        let outer: serde_json::Value =
            serde_json::from_str(&live.call("dispatch_revoked", h, &frame)).unwrap();
        let ack: serde_json::Value =
            serde_json::from_str(outer["response"].as_str().unwrap()).unwrap();
        assert_eq!(ack["events"][0]["consumed"], serde_json::Value::Null);
        assert!(ack["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["event"] != "learned"));
        let exported = send(7, serde_json::json!({"command":"export_learning"}));
        let snapshot: serde_json::Value =
            serde_json::from_str(exported["events"][0]["json"].as_str().unwrap()).unwrap();
        assert_eq!(snapshot["events"].as_array().unwrap().len(), 0);
        live.call("destroy", h, "");
    }
    #[test]
    fn ordinary_backspace_authorizes_exact_previous_grapheme_not_a_legacy_write() {
        let live = LiveActors::new();
        let c: serde_json::Value =
            serde_json::from_str(&live.call("create", "", r#"{"dataset":"1","replica":"auto"}"#))
                .unwrap();
        let h = c["handle"].as_str().unwrap();
        let state = serde_json::json!({"editor":"1","document_revision":"1","selection":{"start":5,"end":5},"field":"normal","verified":true,"composing_region":false,"document":"甲👩🏽‍💻乙"});
        live.call("state", h, &state.to_string());
        let cmds = vec![
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"verified"}),
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":5,"end":5},"composition":"","before":"甲👩🏽‍💻","after":"乙"}),
            serde_json::json!({"command":"delete_backward"}),
        ];
        for (i, command) in cmds.into_iter().enumerate() {
            let frame =
                serde_json::json!({"version":1,"request":(i+1).to_string(),"command":command});
            assert!(!live
                .call("dispatch", h, &frame.to_string())
                .contains("rejected"));
        }
        let grant: serde_json::Value = serde_json::from_str(&live.call("take", h, "")).unwrap();
        let action = &grant["write"];
        assert_eq!(action["kind"], "delete");
        assert_eq!(action["text"], "");
        assert_eq!(action["replace"], serde_json::json!({"start":1,"end":5}));
        assert_eq!(action["expected_inserted"], "👩🏽‍💻");
        assert_eq!(
            live.call(
                "claim",
                h,
                &serde_json::json!({"token":action["token"],"state":state,"grant":action})
                    .to_string()
            ),
            ok()
        );
        let ack = serde_json::json!({"version":1,"request":"4","command":{"command":"ack_host_write","token":action["token"],"outcome":"applied"}});
        let response = live.call("dispatch", h, &ack.to_string());
        assert!(!response.contains("learned"));
        assert!(response.contains("consumed"));
        live.call("destroy", h, "");
    }
    #[test]
    fn unsupported_private_state_is_never_stored_and_revoke_blocks_claim() {
        let live = LiveActors::new();
        let c: serde_json::Value =
            serde_json::from_str(&live.call("create", "", r#"{"dataset":"1","replica":"2"}"#))
                .unwrap();
        let h = c["handle"].as_str().unwrap();
        let s = serde_json::json!({"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"password","verified":true,"composing_region":false,"document":"secret"});
        assert!(live
            .call("state", h, &s.to_string())
            .contains("unsupported_editor"));
        assert_eq!(live.call("revoke", h, ""), ok());
        assert!(live.call("claim", h, "{}").contains("false"));
    }
}
