use super::*;
use openless_knowledge_contract::*;
use openless_lifecycle_contract::*;
use openless_providers_contract::*;
use openless_values::*;
use serde_json::json;
use std::collections::HashSet;

pub(super) fn put_preferences(db: &Connection, rev: u64, p: &Preferences) -> Db<()> {
    let step = match p.onboarding {
        Onboarding::Welcome => 0,
        Onboarding::Permissions => 1,
        Onboarding::ProviderSetup => 2,
        Onboarding::Complete => 3,
    };
    save(
        db,
        "preferences",
        Some(json!([
            rev,
            p.language.0,
            p.launch_at_login,
            p.voice_activation,
            p.translation_language.as_ref().map(|x| &x.0),
            step
        ])),
    )
}
fn preferences(db: &Connection) -> Db<Option<SavedPreferences>> {
    let Some(v) = fetch(db, "preferences")? else {
        return Ok(None);
    };
    let (revision, language, launch_at_login, voice_activation, translation, step): (
        u64,
        String,
        bool,
        bool,
        Option<String>,
        u8,
    ) = parse(&v)?;
    let onboarding = match step {
        0 => Onboarding::Welcome,
        1 => Onboarding::Permissions,
        2 => Onboarding::ProviderSetup,
        3 => Onboarding::Complete,
        _ => return Err(Failure::Invalid),
    };
    Ok(Some(SavedPreferences {
        revision: Revision(revision),
        settings: Preferences {
            language: LanguageTag(language),
            launch_at_login,
            voice_activation,
            translation_language: translation.map(LanguageTag),
            onboarding,
        },
    }))
}
impl PreferenceStore for Storage {
    fn load(&self) -> BoxFuture<'_, Result<Option<SavedPreferences>, PreferenceError>> {
        Box::pin(async {
            self.read_db(preferences)
                .map_err(|_| PreferenceError::Unreadable)
        })
    }
    fn save(
        &self,
        expected: Option<Revision>,
        settings: Preferences,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>> {
        Box::pin(async move { self.save_settings(expected, settings, None) })
    }
}

const GUIDE: &str = "desktop-onboarding.json";
impl Storage {
    /// Restore the exact device-local guide checkpoint together with the coarse lifecycle stage.
    pub fn guide_checkpoint(&self) -> Result<Vec<u8>, PreferenceError> {
        self.read_db(|db| {
            let blob: Option<Vec<u8>> = db
                .query_row(
                    "SELECT data FROM extension WHERE document=?",
                    [GUIDE],
                    |r| r.get(0),
                )
                .optional()?;
            match blob {
                Some(b) => self.open_blob(GUIDE.as_bytes(), &b),
                None => Ok(Vec::new()),
            }
        })
        .map_err(|_| PreferenceError::Unreadable)
    }
    /// Host callback for a guide transition. Even two steps under the same stage
    /// have distinct revisions, so a stale window cannot roll back later answers.
    pub fn save_guide(
        &self,
        expected: Revision,
        settings: Preferences,
        checkpoint: &[u8],
    ) -> Result<Revision, PreferenceError> {
        if !serde_json::from_slice::<Value>(checkpoint).is_ok_and(|v| v.is_object()) {
            return Err(PreferenceError::WriteFailed);
        }
        self.save_settings(Some(expected), settings, Some(checkpoint))
    }
    fn save_settings(
        &self,
        expected: Option<Revision>,
        settings: Preferences,
        checkpoint: Option<&[u8]>,
    ) -> Result<Revision, PreferenceError> {
        self.write_db(|db| {
            let old = preferences(db)?.map(|x| x.revision);
            let current = old.unwrap_or(Revision(0)).0;
            if old != expected { return Err(Failure::Conflict(current)); }
            let revision = check_revision(current, current)?;
            put_preferences(db, revision, &settings)?;
            if let Some(checkpoint)=checkpoint {
                let blob=self.seal(GUIDE.as_bytes(),checkpoint)?;
                db.execute("INSERT INTO extension(document,data) VALUES(?,?) ON CONFLICT(document) DO UPDATE SET data=excluded.data",params![GUIDE,blob])?;
            }
            Ok(Revision(revision))
        }).map_err(|e| match e {
            Failure::Conflict(v) => PreferenceError::Conflict {current: Revision(v)},
            _ => PreferenceError::WriteFailed,
        })
    }
}

fn role(tag: u8) -> Db<ProviderRole> {
    match tag {
        0 => Ok(ProviderRole::Asr),
        1 => Ok(ProviderRole::LanguageModel),
        2 => Ok(ProviderRole::Omni),
        3 => Ok(ProviderRole::DeepSeekUnified),
        4 => Ok(ProviderRole::Tts),
        _ => Err(Failure::Invalid),
    }
}
pub(super) fn put_channels(db: &Connection, c: &ProviderConfiguration) -> Db<()> {
    project(
        db,
        "channels",
        Some(&serde_json::to_vec(&encode_channels(c)?)?),
    )
}
pub(super) fn encode_channels(c: &ProviderConfiguration) -> Db<Value> {
    let mut ids = HashSet::new();
    let mut rows = vec![];
    for ch in &c.channels {
        if !ids.insert(ch.id) || ch.name.trim().is_empty() {
            return Err(Failure::Invalid);
        }
        let target = match &ch.target {
            ChannelTarget::Cloud(cloud) => {
                if cloud.service.0.trim().is_empty()
                    || cloud
                        .endpoint
                        .as_deref()
                        .is_some_and(|s| !valid_endpoint(s, false))
                {
                    return Err(Failure::Invalid);
                }
                json!({
                    "service": cloud.service.0,
                    "endpoint": cloud.endpoint,
                    "model": cloud.model.as_ref().map(|m|&m.0),
                    "credential": cloud.credential.as_ref().map(|r|&r.0)
                })
            }
            ChannelTarget::LocalAsr { model }
                if ch.role == ProviderRole::Asr && !model.0.trim().is_empty() =>
            {
                json!({"local":model.0})
            }
            _ => return Err(Failure::Invalid),
        };
        let tag = match ch.role {
            ProviderRole::Asr => 0,
            ProviderRole::LanguageModel => 1,
            ProviderRole::Omni => 2,
            ProviderRole::DeepSeekUnified => 3,
            ProviderRole::Tts => 4,
        };
        rows.push(json!([
            ch.id.0,
            ch.name,
            tag,
            ch.enabled,
            ch.priority,
            target
        ]));
    }
    let mode = match c.pipeline {
        Pipeline::Traditional => 0,
        Pipeline::Multimodal => 1,
        Pipeline::DeepSeekUnified => 2,
    };
    Ok(json!([c.revision.0, mode, c.local_asr_backup, rows]))
}
pub(super) fn channels(db: &Connection) -> Db<ProviderConfiguration> {
    let Some(v) = fetch(db, "channels")? else {
        return Ok(ProviderConfiguration {
            revision: Revision(0),
            pipeline: Pipeline::Traditional,
            local_asr_backup: false,
            channels: vec![],
        });
    };
    decode_channels(&v)
}
pub(super) fn decode_channels(v: &Value) -> Db<ProviderConfiguration> {
    let (revision, mode, local_asr_backup, rows): (u64, u8, bool, Vec<Value>) = parse(v)?;
    let pipeline = match mode {
        0 => Pipeline::Traditional,
        1 => Pipeline::Multimodal,
        2 => Pipeline::DeepSeekUnified,
        _ => return Err(Failure::Invalid),
    };
    let mut channels = vec![];
    for row in rows {
        let (id, name, tag, enabled, priority, t): (u64, String, u8, bool, u16, Value) =
            parse(&row)?;
        let target = if let Some(local) = t.get("local") {
            ChannelTarget::LocalAsr {
                model: LocalModelId(parse(local)?),
            }
        } else {
            let endpoint: Option<String> = parse(&t["endpoint"])?;
            if endpoint
                .as_deref()
                .is_some_and(|s| !valid_endpoint(s, false))
            {
                return Err(Failure::Invalid);
            }
            ChannelTarget::Cloud(CloudChannel {
                service: ServiceId(parse(&t["service"])?),
                endpoint,
                model: parse::<Option<_>>(&t["model"])?.map(ProviderModelId),
                credential: parse::<Option<_>>(&t["credential"])?.map(CredentialRef),
            })
        };
        channels.push(Channel {
            id: ChannelId(id),
            name,
            role: role(tag)?,
            enabled,
            priority,
            target,
        });
    }
    Ok(ProviderConfiguration {
        revision: Revision(revision),
        pipeline,
        local_asr_backup,
        channels,
    })
}
impl ChannelStore for Storage {
    fn load(&self) -> BoxFuture<'_, Result<ProviderConfiguration, ChannelStoreError>> {
        Box::pin(self.import_channels())
    }
    fn save(
        &self,
        mut desired: ProviderConfiguration,
    ) -> BoxFuture<'_, Result<ProviderConfiguration, ChannelStoreError>> {
        Box::pin(async move {
            let _guard = self.channel_writer.lock().await;
            let wire = portable::channels(self, &desired)
                .await
                .map_err(|e| match e {
                    CredentialError::Conflict => ChannelStoreError::InvalidConfiguration,
                    _ => ChannelStoreError::Unavailable,
                })?;
            self.write_db(|db| {
                if db.query_row("SELECT channel_import IS NOT NULL FROM profile", [], |r| {
                    r.get::<_, bool>(0)
                })? {
                    return Err(Failure::Unavailable);
                }
                desired.revision = Revision(check_revision(
                    desired.revision.0,
                    channels(db)?.revision.0,
                )?);
                portable::save_channels(
                    db,
                    &desired,
                    self.cipher.get().ok_or(Failure::Unavailable)?,
                    &wire,
                )?;
                Ok(desired)
            })
            .map_err(|e| match e {
                Failure::Conflict(v) => ChannelStoreError::Conflict {
                    current: Revision(v),
                },
                Failure::Invalid => ChannelStoreError::InvalidConfiguration,
                _ => ChannelStoreError::Unavailable,
            })
        })
    }
}

fn lang(tag: &Option<LanguageTag>) -> Option<&str> {
    tag.as_ref().map(|l| l.0.as_str())
}
pub(super) fn put_knowledge(db: &Connection, k: &KnowledgeState) -> Db<()> {
    if k.active_style
        .is_some_and(|id| !k.styles.iter().any(|s| s.id == id))
        || k.routing_rules
            .iter()
            .any(|r| !k.styles.iter().any(|s| s.id == r.style))
        || k.vocabulary_presets
            .iter()
            .flat_map(|p| &p.entries)
            .any(|id| !k.vocabulary.iter().any(|v| &v.id == id))
    {
        return Err(Failure::Invalid);
    }
    let styles = k
        .styles
        .iter()
        .map(|s| {
            let d = &s.document;
            let examples = d
                .examples
                .iter()
                .map(|e| (&e.input, &e.output))
                .collect::<Vec<_>>();
            json!([
                s.id.0,
                d.name,
                d.description,
                d.instruction,
                examples,
                lang(&d.output_language)
            ])
        })
        .collect::<Vec<_>>();
    let rules = k
        .routing_rules
        .iter()
        .map(|r| {
            let (app, domain) = match &r.destination {
                StyleDestination::Application(a) => (Some(&a.0), None),
                StyleDestination::BrowserScene { browser, domain } => {
                    (browser.as_ref().map(|b| &b.0), Some(domain))
                }
            };
            json!([r.id.0, app, domain, r.style.0, r.enabled, r.priority])
        })
        .collect::<Vec<_>>();
    let vocabulary = k
        .vocabulary
        .iter()
        .map(|v| {
            json!([
                v.id.0,
                v.term,
                v.pronunciation,
                lang(&v.language),
                v.enabled
            ])
        })
        .collect::<Vec<_>>();
    let presets = k
        .vocabulary_presets
        .iter()
        .map(|p| {
            json!([
                p.id.0,
                p.name,
                p.entries.iter().map(|e| e.0).collect::<Vec<_>>(),
                p.enabled
            ])
        })
        .collect::<Vec<_>>();
    let corrections = k
        .corrections
        .iter()
        .map(|c| {
            json!([
                c.id.0,
                c.original,
                c.replacement,
                lang(&c.language),
                c.enabled
            ])
        })
        .collect::<Vec<_>>();
    let suggestions = k
        .suggestions
        .iter()
        .map(|s| match &s.change {
            SuggestedChange::Vocabulary { term, language } => {
                json!([s.id.0, term, null, lang(language)])
            }
            SuggestedChange::Correction {
                original,
                replacement,
                language,
            } => json!([s.id.0, original, replacement, lang(language)]),
        })
        .collect::<Vec<_>>();
    save(
        db,
        "knowledge",
        Some(json!({
            "revision": k.revision.0,
            "active": k.active_style.map(|x|x.0),
            "styles": styles,
            "rules": rules,
            "vocabulary": vocabulary,
            "presets": presets,
            "corrections": corrections,
            "suggestions": suggestions
        })),
    )
}
pub(super) fn empty_knowledge() -> KnowledgeState {
    KnowledgeState {
        revision: Revision(0),
        active_style: None,
        styles: vec![],
        routing_rules: vec![],
        vocabulary: vec![],
        vocabulary_presets: vec![],
        corrections: vec![],
        suggestions: vec![],
    }
}
fn knowledge(db: &Connection) -> Db<KnowledgeState> {
    let Some(v) = fetch(db, "knowledge")? else {
        return Ok(empty_knowledge());
    };
    let mut k = empty_knowledge();
    k.revision = Revision(parse(&v["revision"])?);
    k.active_style = parse::<Option<_>>(&v["active"])?.map(StyleId);
    for (id, name, description, instruction, pairs, lang) in
        parse::<Vec<(_, _, _, _, Vec<(String, String)>, Option<_>)>>(&v["styles"])?
    {
        let examples = pairs
            .into_iter()
            .map(|(input, output)| StyleExample { input, output })
            .collect();
        k.styles.push(StylePack {
            id: StyleId(id),
            document: StyleDocument {
                name,
                description,
                instruction,
                examples,
                output_language: lang.map(LanguageTag),
            },
        })
    }
    for (id, app, domain, style, enabled, priority) in
        parse::<Vec<(_, Option<_>, Option<_>, _, _, _)>>(&v["rules"])?
    {
        let app = app.map(ApplicationId);
        let destination = match domain {
            Some(domain) => StyleDestination::BrowserScene {
                browser: app,
                domain,
            },
            None => StyleDestination::Application(app.ok_or(Failure::Invalid)?),
        };
        k.routing_rules.push(StyleRoutingRule {
            id: StyleRuleId(id),
            destination,
            style: StyleId(style),
            enabled,
            priority,
        });
    }
    for (id, term, pronunciation, lang, enabled) in
        parse::<Vec<(_, _, _, Option<_>, _)>>(&v["vocabulary"])?
    {
        k.vocabulary.push(VocabularyEntry {
            id: VocabularyId(id),
            term,
            pronunciation,
            language: lang.map(LanguageTag),
            enabled,
        })
    }
    for (id, name, entries, enabled) in parse::<Vec<(_, _, Vec<_>, _)>>(&v["presets"])? {
        k.vocabulary_presets.push(VocabularyPreset {
            id: VocabularyPresetId(id),
            name,
            entries: entries.into_iter().map(VocabularyId).collect(),
            enabled,
        })
    }
    for (id, original, replacement, lang, enabled) in
        parse::<Vec<(_, _, _, Option<_>, _)>>(&v["corrections"])?
    {
        k.corrections.push(CorrectionRule {
            id: CorrectionId(id),
            original,
            replacement,
            language: lang.map(LanguageTag),
            enabled,
        })
    }
    for (id, original, replacement, lang) in
        parse::<Vec<(_, _, Option<_>, Option<_>)>>(&v["suggestions"])?
    {
        let language = lang.map(LanguageTag);
        let change = match replacement {
            Some(replacement) => SuggestedChange::Correction {
                original,
                replacement,
                language,
            },
            None => SuggestedChange::Vocabulary {
                term: original,
                language,
            },
        };
        k.suggestions.push(KnowledgeSuggestion {
            id: SuggestionId(id),
            change,
        });
    }
    Ok(k)
}

fn upsert<T>(rows: &mut Vec<T>, item: T, matches: impl Fn(&T, &T) -> bool) {
    if let Some(row) = rows.iter_mut().find(|r| matches(r, &item)) {
        *row = item
    } else {
        rows.push(item)
    }
}
fn remove<T>(rows: &mut Vec<T>, matches: impl Fn(&T) -> bool) -> Db<()> {
    let i = rows.iter().position(matches).ok_or(Failure::Missing)?;
    rows.remove(i);
    Ok(())
}
impl KnowledgeStore for Storage {
    fn load(&self) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>> {
        Box::pin(async {
            self.read_db(knowledge)
                .map_err(|_| KnowledgeStoreError::Unavailable)
        })
    }
    fn commit(
        &self,
        commit: KnowledgeCommit,
    ) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>> {
        Box::pin(async move {
            self.write_db(|db| {
                use KnowledgeChange::*;
                let mut k = knowledge(db)?;
                k.revision = Revision(check_revision(commit.expected_revision.0, k.revision.0)?);
                for change in commit.changes {
                    match change {
                        SaveStyle(x) => upsert(&mut k.styles, x, |a, b| a.id == b.id),
                        DeleteStyle(id) => remove(&mut k.styles, |x| x.id == id)?,
                        SelectStyle(id) => k.active_style = id,
                        SaveRoutingRule(x) => upsert(&mut k.routing_rules, x, |a, b| a.id == b.id),
                        DeleteRoutingRule(id) => remove(&mut k.routing_rules, |x| x.id == id)?,
                        SaveVocabulary(x) => upsert(&mut k.vocabulary, x, |a, b| a.id == b.id),
                        DeleteVocabulary(id) => remove(&mut k.vocabulary, |x| x.id == id)?,
                        SaveVocabularyPreset(x) => {
                            upsert(&mut k.vocabulary_presets, x, |a, b| a.id == b.id)
                        }
                        DeleteVocabularyPreset(id) => {
                            remove(&mut k.vocabulary_presets, |x| x.id == id)?
                        }
                        SaveCorrection(x) => upsert(&mut k.corrections, x, |a, b| a.id == b.id),
                        DeleteCorrection(id) => remove(&mut k.corrections, |x| x.id == id)?,
                        AddSuggestion(x) => upsert(&mut k.suggestions, x, |a, b| a.id == b.id),
                        RemoveSuggestion(id) => remove(&mut k.suggestions, |x| x.id == id)?,
                    }
                }
                put_knowledge(db, &k)?;
                Ok(k)
            })
            .map_err(|e| match e {
                Failure::Invalid => KnowledgeStoreError::InvalidChange,
                Failure::Missing => KnowledgeStoreError::NotFound,
                Failure::Conflict(v) => KnowledgeStoreError::Conflict {
                    current: Revision(v),
                },
                _ => KnowledgeStoreError::Unavailable,
            })
        })
    }
}
pub(super) fn validate(db: &Connection, id: &str) -> Db<()> {
    match id {
        "preferences" => {
            preferences(db)?;
        }
        "knowledge" => {
            knowledge(db)?;
        }
        "channels" => {
            channels(db)?;
        }
        _ => {}
    }
    Ok(())
}
