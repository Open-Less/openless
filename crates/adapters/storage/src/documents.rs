use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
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
            step,
            p.capture,
            p.appearance,
            p.desktop
        ])),
    )
}
fn preferences(db: &Connection) -> Db<Option<SavedPreferences>> {
    let Some(v) = fetch(db, "preferences")? else {
        return Ok(None);
    };
    let mut v = v;
    let row = v.as_array_mut().ok_or(Failure::Invalid)?;
    // Six-field rows predate device-local input and appearance settings.
    let desktop = if row.len() == 9 {
        parse(&row.pop().ok_or(Failure::Invalid)?)?
    } else {
        DesktopSettings::default()
    };
    let (mut capture, appearance) = match row.len() {
        6 => (CaptureSettings::default(), Appearance::default()),
        8 => {
            let extra = row.split_off(6);
            (parse(&extra[0])?, parse(&extra[1])?)
        }
        _ => return Err(Failure::Invalid),
    };
    let (revision, language, launch_at_login, voice_activation, translation, step): (
        u64,
        String,
        bool,
        bool,
        Option<String>,
        u8,
    ) = parse(&v)?;
    capture.working_languages = capture
        .working_languages
        .iter()
        .filter_map(|tag| languages::tag(&tag.0))
        .collect();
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
            capture,
            appearance,
            desktop,
            language: LanguageTag(language),
            launch_at_login,
            voice_activation,
            translation_language: translation.as_deref().and_then(languages::tag),
            onboarding,
        },
    }))
}
impl PreferenceStore for Storage {
    fn guide_checkpoint(&self) -> BoxFuture<'_, Result<Vec<u8>, PreferenceError>> {
        Box::pin(async { Storage::guide_checkpoint(self) })
    }
    fn save_guide(
        &self,
        expected: Revision,
        settings: Preferences,
        checkpoint: Vec<u8>,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>> {
        Box::pin(async move { Storage::save_guide(self, expected, settings, &checkpoint) })
    }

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
    fn local_document(&self, name: &str) -> Db<Option<Vec<u8>>> {
        self.read_db(|db| {
            let blob: Option<Vec<u8>> = db
                .query_row("SELECT data FROM extension WHERE document=?", [name], |r| {
                    r.get(0)
                })
                .optional()?;
            blob.map(|b| self.open_blob(name.as_bytes(), &b))
                .transpose()
        })
    }
    /// The server selection is local to this installation and never comes from a peer.
    pub fn marketplace_base_url(&self) -> Option<String> {
        let bytes = self.local_document("preferences.json").ok()??;
        let settings: Value = serde_json::from_slice(&bytes).ok()?;
        settings["marketplaceBaseUrl"].as_str().map(str::to_owned)
    }
    /// Restore the exact device-local guide checkpoint together with the coarse lifecycle stage.
    pub fn guide_checkpoint(&self) -> Result<Vec<u8>, PreferenceError> {
        self.local_document(GUIDE)
            .map(Option::unwrap_or_default)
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
fn handles(config: &ProviderConfiguration) -> HashSet<[u8; 32]> {
    use sha2::{Digest, Sha256};
    config
        .channels
        .iter()
        .filter_map(|channel| {
            let ChannelTarget::Cloud(target) = &channel.target else {
                return None;
            };
            let key = target.credential.as_ref()?;
            Some(Sha256::digest(key.0.as_bytes()).into())
        })
        .collect()
}
fn check_retired(db: &Connection, keys: &HashSet<[u8; 32]>) -> Db<()> {
    let mut query = db.prepare("SELECT 1 FROM retired_credential WHERE digest=?")?;
    for key in keys {
        if query.exists([key.as_slice()])? {
            return Err(Failure::Invalid);
        }
    }
    Ok(())
}
fn validate_change(db: &Connection, next: &ProviderConfiguration) -> Db<Revision> {
    let current = channels(db)?;
    let revision = Revision(check_revision(next.revision.0, current.revision.0)?);
    for channel in &next.channels {
        openless_domain_providers::validate_binding(&current, channel)
            .map_err(|_| Failure::Invalid)?;
    }
    check_retired(db, &handles(next))?;
    Ok(revision)
}

pub(super) fn put_channels(db: &Connection, c: &ProviderConfiguration) -> Db<()> {
    // Local commits and imported snapshots retire old handles atomically.
    // Migration can import incomplete legacy channels without relaxing edits.
    let incoming = handles(c);
    check_retired(db, &incoming)?;
    let previous = handles(&channels(db)?);
    for retired in previous.difference(&incoming) {
        db.execute(
            "INSERT OR IGNORE INTO retired_credential VALUES(?)",
            [retired.as_slice()],
        )?;
    }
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
        if !ids.insert(ch.id) {
            return Err(Failure::Invalid);
        }
        let target = match &ch.target {
            ChannelTarget::Cloud(cloud) => {
                if cloud.service.0.trim().is_empty()
                    || !cloud.advanced.valid_headers()
                    || cloud
                        .endpoint
                        .as_deref()
                        .is_some_and(|s| !valid_endpoint(s, false))
                {
                    return Err(Failure::Invalid);
                }
                json!({
                    "service": cloud.service.0,
                    "advanced": cloud.advanced,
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
                advanced: t
                    .get("advanced")
                    .map(parse)
                    .transpose()?
                    .unwrap_or_default(),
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
fn channel_error(error: Failure) -> ChannelStoreError {
    match error {
        Failure::Conflict(v) => ChannelStoreError::Conflict {
            current: Revision(v),
        },
        Failure::Invalid => ChannelStoreError::InvalidConfiguration,
        _ => ChannelStoreError::Unavailable,
    }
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
            // Validate before privileged reads, then recheck inside publication.
            self.read_db(|db| validate_change(db, &desired))
                .map_err(channel_error)?;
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
                desired.revision = validate_change(db, &desired)?;
                portable::save_channels(
                    db,
                    &desired,
                    self.cipher.get().ok_or(Failure::Unavailable)?,
                    &wire,
                )?;
                Ok(desired)
            })
            .map_err(channel_error)
        })
    }
}

fn lang(tag: &Option<LanguageTag>) -> Option<&str> {
    tag.as_ref().map(|l| l.0.as_str())
}
pub(super) fn put_knowledge(db: &Connection, k: &KnowledgeState) -> Db<()> {
    let mut groups = HashSet::new();
    let mut members = HashSet::new();
    if k.categories.iter().any(|category| {
        category.id.trim().is_empty()
            || !groups.insert(&category.id)
            || category
                .style
                .is_some_and(|id| !k.styles.iter().any(|style| style.id == id))
    }) || k
        .memberships
        .iter()
        .any(|(app, group)| app.0.is_empty() || !groups.contains(group) || !members.insert(&app.0))
        || k.selection_style
            .is_some_and(|id| !k.styles.iter().any(|s| s.id == id))
        || k.active_style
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
    let mut metadata = serde_json::Map::new();
    for pack in &k.styles {
        let mut value = serde_json::to_value(&pack.metadata)?;
        if let Some(icon) = &pack.metadata.icon_png {
            if !openless_domain_knowledge::valid_icon(icon) {
                return Err(Failure::Invalid);
            }
            value["iconPng"] = STANDARD.encode(icon).into();
        }
        value["updatedAt"] = json!(pack.metadata.updated_at.map(|t| t.0));
        metadata.insert(pack.id.0.to_string(), value);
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
    // Keep the original five-field tuples readable by peers without dictionary metadata.
    let vocabulary_metadata = k
        .vocabulary
        .iter()
        .filter(|v| v.note.is_some() || v.hits != 0)
        .map(|v| (v.id.0, (&v.note, v.hits)))
        .collect::<std::collections::BTreeMap<_, _>>();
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
    let encode = |s: &KnowledgeSuggestion| match &s.change {
        SuggestedChange::Vocabulary { term, language } => {
            json!([s.id.0, term, null, lang(language)])
        }
        SuggestedChange::Correction {
            original,
            replacement,
            language,
        } => json!([s.id.0, original, replacement, lang(language)]),
    };
    let suggestions = k
        .suggestions
        .iter()
        .filter(|s| s.record.is_some())
        .map(encode)
        .collect::<Vec<_>>();
    let offers = k
        .suggestions
        .iter()
        .filter(|s| s.record.is_none())
        .map(encode)
        .collect::<Vec<_>>();
    db.execute(
        "INSERT OR REPLACE INTO offers VALUES (1,?)",
        [serde_json::to_vec(&offers)?],
    )?;
    save(
        db,
        "knowledge",
        Some(json!({
            "revision": k.revision.0,
            "active": k.active_style.map(|x|x.0),
            "selection": k.selection_style.map(|x|x.0),
            "selectionPrompts": k.styles.iter().filter_map(|s|s.document.selection_prompt.as_deref().map(|v|(s.id.0,v))).collect::<std::collections::BTreeMap<_,_>>(),
            "builtins": k.styles.iter().filter(|s|s.builtin).map(|s|s.id.0).collect::<Vec<_>>(),
            "learnedTerms":k.vocabulary.iter().filter(|v|v.learned).map(|v|v.id.0).collect::<Vec<_>>(),
            "learnedRules":k.corrections.iter().filter(|c|c.learned).map(|c|c.id.0).collect::<Vec<_>>(),
            "regex":k.corrections.iter().filter(|c|c.is_regex).map(|c|c.id.0).collect::<Vec<_>>(),
            "styles": styles,
            "styleMetadata":metadata,
            "rules":rules,
            "unassigned":k.unassigned.iter().map(|id|&id.0).collect::<Vec<_>>(),
            "categories":k.categories.iter().map(|c|(&c.id,&c.name,c.style.map(|s|s.0))).collect::<Vec<_>>(),
            "memberships":k.memberships.iter().map(|(app,group)|(&app.0,group)).collect::<Vec<_>>(),
            "suggestionRecords":k.suggestions.iter().filter_map(|s|s.record.map(|r|(s.id.0,r.0))).collect::<std::collections::BTreeMap<_,_>>(),
            "vocabulary": vocabulary,
            "vocabularyMetadata": vocabulary_metadata,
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
        selection_style: None,
        unassigned: vec![],
        categories: Vec::new(),
        memberships: Vec::new(),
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
    let ids = |key: &str| -> Db<HashSet<u64>> {
        Ok(v.get(key).map(parse).transpose()?.unwrap_or_default())
    };
    if let Some(unassigned) = v.get("unassigned") {
        k.unassigned = parse::<Vec<String>>(unassigned)?
            .into_iter()
            .map(ApplicationId)
            .collect();
    }
    if let Some(rows) = v.get("categories") {
        for (id, name, style) in parse::<Vec<(_, _, Option<u64>)>>(rows)? {
            k.categories.push(RoutingCategory {
                id,
                name,
                style: style.map(StyleId),
            });
        }
    }
    if let Some(rows) = v.get("memberships") {
        for (app, group) in parse::<Vec<(_, _)>>(rows)? {
            k.memberships.push((ApplicationId(app), group));
        }
    }
    let builtins = ids("builtins")?;
    let learned_terms = ids("learnedTerms")?;
    let learned_rules = ids("learnedRules")?;
    let regex = ids("regex")?;
    k.selection_style = parse::<Option<_>>(&v["selection"])?.map(StyleId);
    k.active_style = parse::<Option<_>>(&v["active"])?.map(StyleId);
    for (id, name, description, instruction, pairs, lang) in
        parse::<Vec<(u64, _, _, _, Vec<(String, String)>, Option<_>)>>(&v["styles"])?
    {
        let examples = pairs
            .into_iter()
            .map(|(input, output)| StyleExample { input, output })
            .collect();
        let stored = &v["styleMetadata"][id.to_string()];
        let metadata = if stored.is_null() {
            StyleMetadata::default()
        } else {
            let mut metadata: StyleMetadata = parse(stored)?;
            metadata.updated_at = stored["updatedAt"].as_i64().map(WallTimestamp);
            if let Some(icon) = stored["iconPng"].as_str() {
                if icon.len() > openless_domain_knowledge::MAX_ICON_BYTES.div_ceil(3) * 4 {
                    return Err(Failure::Invalid);
                }
                metadata.icon_png = Some(STANDARD.decode(icon).map_err(|_| Failure::Invalid)?);
            }
            metadata
        };
        k.styles.push(StylePack {
            metadata: metadata.into(),
            id: StyleId(id),
            builtin: builtins.contains(&id),
            document: StyleDocument {
                selection_prompt: parse(&v["selectionPrompts"][id.to_string()])?,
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
        parse::<Vec<(u64, _, _, Option<_>, _)>>(&v["vocabulary"])?
    {
        let (note, hits) = v["vocabularyMetadata"]
            .get(id.to_string())
            .map(parse)
            .transpose()?
            .unwrap_or_default();
        k.vocabulary.push(VocabularyEntry {
            note,
            hits,
            id: VocabularyId(id),
            learned: learned_terms.contains(&id),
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
            learned: learned_rules.contains(&id),
            is_regex: regex.contains(&id),
            original,
            replacement,
            language: lang.map(LanguageTag),
            enabled,
        })
    }
    let mut suggestions = parse::<Vec<(_, _, Option<_>, Option<_>)>>(&v["suggestions"])?;
    let offers: Option<Vec<u8>> = db
        .query_row("SELECT payload FROM offers WHERE singleton=1", [], |r| {
            r.get(0)
        })
        .optional()?;
    if let Some(bytes) = offers {
        suggestions.append(&mut serde_json::from_slice(&bytes)?)
    }
    for (id, original, replacement, lang) in suggestions {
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
            record: parse::<Option<u64>>(&v["suggestionRecords"][id.to_string()])?.map(RecordId),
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
    fn expression_profile(&self) -> BoxFuture<'_, Result<ExpressionProfile, KnowledgeStoreError>> {
        Box::pin(async {
            self.read_db(expression::read)
                .map_err(|_| KnowledgeStoreError::Unavailable)
        })
    }
    fn save_expression(
        &self,
        expected: Revision,
        samples: Vec<ExpressionSample>,
    ) -> BoxFuture<'_, Result<(), KnowledgeStoreError>> {
        Box::pin(async move {
            self.write_db(|db| expression::save(db, expected, &samples))
                .map_err(|e| match e {
                    Failure::Conflict(n) => KnowledgeStoreError::Conflict {
                        current: Revision(n),
                    },
                    Failure::Invalid => KnowledgeStoreError::InvalidChange,
                    _ => KnowledgeStoreError::Unavailable,
                })
        })
    }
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
                        SaveCategory(category) => {
                            upsert(&mut k.categories, category, |a, b| a.id == b.id)
                        }
                        DeleteCategory(id) => {
                            remove(&mut k.categories, |c| c.id == id)?;
                            k.memberships.retain(|(_, group)| group != &id);
                        }
                        SetMembership {
                            application,
                            category,
                        } => {
                            k.memberships.retain(|(app, _)| app != &application);
                            k.unassigned.retain(|v| v != &application);
                            if let Some(group) = category {
                                k.memberships.push((application, group))
                            } else {
                                k.unassigned.push(application)
                            }
                        }
                        SetStyleIcon { style, png } => {
                            k.styles
                                .iter_mut()
                                .find(|p| p.id == style)
                                .ok_or(Failure::Missing)?
                                .metadata
                                .icon_png = png
                        }
                        SaveStyle(x) => upsert(&mut k.styles, x, |a, b| a.id == b.id),
                        DeleteStyle(id) => remove(&mut k.styles, |x| x.id == id)?,
                        SelectStyle(id) => k.active_style = id,
                        SelectSelectionStyle(id) => k.selection_style = id,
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
            let incoming = knowledge(db)?;
            if incoming
                .styles
                .iter()
                .filter_map(|p| p.metadata.icon_png.as_deref())
                .any(|png| !openless_domain_knowledge::valid_icon(png))
            {
                return Err(Failure::Invalid);
            }
        }
        "channels" => {
            channels(db)?;
        }
        _ => {}
    }
    Ok(())
}
