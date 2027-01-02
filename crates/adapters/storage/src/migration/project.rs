use super::*;
use openless_history_contract::*;
use openless_knowledge_contract::*;
use openless_providers_contract::*;
use std::{collections::HashSet, time::Duration};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn timestamp(s: &str) -> Option<i64> {
    (OffsetDateTime::parse(s, &Rfc3339)
        .ok()?
        .unix_timestamp_nanos()
        / 1_000_000)
        .try_into()
        .ok()
}
fn rows(src: &mut Legacy, name: &str, scope: MigrationScope) -> Vec<(String, Value)> {
    let mut ids = HashSet::new();
    let mut result = vec![];
    let list = src
        .docs
        .get(name)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for v in list {
        if let Some(id) = text(&v, "id")
            && ids.insert(id.clone())
        {
            result.push((id, v))
        } else {
            src.count(scope, false)
        }
    }
    result
}
fn knowledge(src: &mut Legacy, prefs: &Value) -> KnowledgeState {
    let mut k = documents::empty_knowledge();
    for (id, v) in rows(src, "dictionary.json", Dictionary) {
        let Some(term) = text(&v, "phrase") else {
            src.count(Dictionary, false);
            continue;
        };
        k.vocabulary.push(VocabularyEntry {
            id: VocabularyId(stable("word", &id)),
            term,
            pronunciation: text(&v, "pronunciation"),
            language: text(&v, "language").map(LanguageTag),
            enabled: v["enabled"].as_bool().unwrap_or(true),
        });
        src.count(Dictionary, true);
    }
    for (id, v) in rows(src, "correction-rules.json", Corrections) {
        let (Some(original), Some(replacement)) = (text(&v, "pattern"), v["replacement"].as_str())
        else {
            src.count(Corrections, false);
            continue;
        };
        k.corrections.push(CorrectionRule {
            id: CorrectionId(stable("fix", &id)),
            original,
            replacement: replacement.into(),
            enabled: v["enabled"].as_bool().unwrap_or(true),
            language: text(&v, "language").map(LanguageTag),
        });
        src.count(Corrections, true);
    }
    let selected = text(prefs, "activeStylePackId");
    for (key, v) in rows(src, "style-packs.json", StylePacks) {
        let Some(name) = text(&v, "name") else {
            src.count(StylePacks, false);
            continue;
        };
        let id = StyleId(stable("style", &key));
        let examples = v["examples"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                Some(StyleExample {
                    input: e["input"].as_str()?.into(),
                    output: e["output"].as_str()?.into(),
                })
            })
            .collect();
        let document = StyleDocument {
            name,
            description: text(&v, "description").unwrap_or_default(),
            instruction: text(&v, "prompt").unwrap_or_default(),
            examples,
            output_language: text(&v, "outputLanguage").map(LanguageTag),
        };
        k.styles.push(StylePack { id, document });
        if selected.as_ref() == Some(&key) || (k.active_style.is_none() && v["active"] == true) {
            k.active_style = Some(id)
        }
        src.count(StylePacks, true);
    }
    if let Some(routing) = src.docs.get("app-style-routing.json")
        && let Some(apps) = routing["apps"].as_object()
    {
        for (app, v) in apps {
            let category = routing["memberships"][app].as_str();
            let style = text(v, "stylePackId")
                .or_else(|| category.and_then(|name| text(&routing["categories"], name)));
            if let Some(s) = style {
                let style = StyleId(stable("style", &s));
                if k.styles.iter().any(|x| x.id == style) {
                    k.routing_rules.push(StyleRoutingRule {
                        id: StyleRuleId(stable("route", app)),
                        destination: StyleDestination::Application(ApplicationId(app.clone())),
                        style,
                        enabled: true,
                        priority: 0,
                    });
                }
            }
        }
    }
    if let Some(presets) = src.docs.get("vocab-presets.json") {
        for list in ["custom", "overrides"] {
            for v in presets[list].as_array().into_iter().flatten() {
                let (Some(id), Some(name)) = (text(v, "id"), text(v, "name")) else {
                    continue;
                };
                let mut entries = vec![];
                for phrase in v["phrases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    let key = k
                        .vocabulary
                        .iter()
                        .find(|w| w.term == phrase)
                        .map(|w| w.id)
                        .unwrap_or_else(|| {
                            let id = VocabularyId(stable("preset-term", phrase));
                            k.vocabulary.push(VocabularyEntry {
                                id,
                                term: phrase.into(),
                                pronunciation: None,
                                language: None,
                                enabled: true,
                            });
                            id
                        });
                    entries.push(key)
                }
                let enabled = !presets["disabledBuiltinPresetIds"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&json!(id)));
                k.vocabulary_presets.push(VocabularyPreset {
                    id: VocabularyPresetId(stable("preset", &id)),
                    name,
                    entries,
                    enabled,
                });
            }
        }
    }
    k
}
fn recording(
    db: &Connection,
    root: &Path,
    key: &str,
    id: RecordingId,
    src: &mut Legacy,
) -> Db<Option<RecordingId>> {
    let dir = root.join("recordings");
    if dir.is_symlink()
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        src.count(Recordings, false);
        return Ok(None);
    }
    let Some(frames) = source::file(&dir.join(format!("{key}.wav")))
        .map_err(|_| Failure::Invalid)?
        .and_then(|b| recording::wav(&b))
    else {
        src.count(Recordings, false);
        return Ok(None);
    };
    recording::publish(db, id, &frames)?;
    src.count(Recordings, true);
    Ok(Some(id))
}
fn import_history(
    db: &Connection,
    root: &Path,
    src: &mut Legacy,
    cfg: Option<&ProviderConfiguration>,
) -> Db<()> {
    for (key, v) in rows(src, "history.json", History) {
        let (Some(time), Some(original), Some(output)) = (
            v["createdAt"].as_str().and_then(timestamp),
            v["rawTranscript"].as_str(),
            v["finalText"].as_str(),
        ) else {
            src.count(History, false);
            continue;
        };
        let id = RecordId(stable("history", &key));
        let recording = if v["hasAudioRecording"] == true {
            recording(db, root, &key, RecordingId(id.0), src)?
        } else {
            None
        };
        let record = DictationRecord {
            id,
            revision: Revision(1),
            captured_at: WallTimestamp(time),
            duration: Duration::from_millis(v["durationMs"].as_u64().unwrap_or_default()),
            original_text: original.into(),
            final_text: output.into(),
            word_count: v["wordCount"]
                .as_u64()
                .unwrap_or_else(|| output.split_whitespace().count() as u64),
            style: text(&v, "stylePackId").map(|s| StyleId(stable("style", &s))),
            recognition_channel: text(&v, "asrProvider").map(|s| ChannelId(stable("asr", &s))),
            polish_channel: text(&v, "llmProvider").map(|s| ChannelId(stable("llm", &s))),
            recording,
        };
        let mut value = history::record_json(&record);
        value["legacy"] = true.into();
        save(db, &format!("record/{:020}", id.0), Some(value))?;
        src.count(History, true);
    }
    for (key, v) in rows(src, "service-usage.json", ActivityAndUsage) {
        let Some(time) = v["occurredAtMs"].as_i64() else {
            src.count(ActivityAndUsage, false);
            continue;
        };
        let service = text(&v, "service")
            .or_else(|| text(&v, "provider"))
            .unwrap_or_default();
        let name = text(&v, "channel").unwrap_or_else(|| service.clone());
        let role = match v["kind"].as_str() {
            Some("asr" | "recognition") => "asr",
            Some("omni") => "omni",
            _ => "llm",
        };
        let channel = [role, "asr", "llm", "omni"]
            .into_iter()
            .map(|tag| ChannelId(stable(tag, &name)))
            .find(|id| cfg.is_some_and(|c| c.channels.iter().any(|x| x.id == *id)))
            .unwrap_or(ChannelId(stable(role, &name)));
        let usage = UsageEntry {
            occurred_at: WallTimestamp(time),
            channel,
            service,
            model: text(&v, "model"),
            record: text(&v, "sessionId").map(|s| RecordId(stable("history", &s))),
            input_tokens: v["inputTokens"].as_u64(),
            output_tokens: v["outputTokens"].as_u64(),
            input_audio: v["audioMs"].as_u64().map(Duration::from_millis),
            output_audio: v["outputAudioMs"].as_u64().map(Duration::from_millis),
        };
        history::put_usage(db, &format!("legacy/{}", stable("usage", &key)), &usage)?;
        src.count(ActivityAndUsage, true);
    }
    let activity = src.docs.get("activity.json").cloned().unwrap_or_default();
    if let Some(days) = activity.as_object() {
        for (day, v) in days {
            let v = v.get("total").unwrap_or(v);
            let (Some(time), Some(count), Some(words), Some(duration)) = (
                timestamp(&format!("{day}T12:00:00Z")),
                v["count"].as_u64(),
                v["chars"].as_u64(),
                v["durationMs"].as_u64(),
            ) else {
                src.count(ActivityAndUsage, false);
                continue;
            };
            save(
                db,
                &format!("activity/{day}"),
                Some(json!({"time":time,"count":count,"words":words,"duration":duration})),
            )?;
            src.count(ActivityAndUsage, true);
        }
    }
    Ok(())
}
pub(super) fn import(
    db: &Connection,
    root: &Path,
    src: &mut Legacy,
    cfg: Option<ProviderConfiguration>,
) -> Db<()> {
    let prefs = src.preferences();
    let ui = src
        .docs
        .get("ui-preferences.json")
        .cloned()
        .unwrap_or_default();
    let guide = src.docs.get("desktop-onboarding.json");
    if !prefs.is_null() || !ui.is_null() || guide.is_some() {
        let p = openless_lifecycle_contract::Preferences {
            language: LanguageTag(
                text(&ui, "locale")
                    .or_else(|| text(&prefs, "language"))
                    .or_else(|| text(&prefs, "locale"))
                    .unwrap_or_else(|| "system".into()),
            ),
            launch_at_login: prefs["launchAtLogin"].as_bool().unwrap_or(true),
            voice_activation: prefs["voiceActivationEnabled"].as_bool().unwrap_or(false),
            translation_language: text(&prefs, "translationTargetLanguage").map(LanguageTag),
            onboarding: if let Some(guide) = guide {
                if guide["finished"] == true || guide["guideProgress"]["finished"] == true {
                    Onboarding::Complete
                } else {
                    match guide["guideProgress"]["step"].as_str() {
                        Some("microphone" | "accessibility") => Onboarding::Permissions,
                        Some("welcome") | None => Onboarding::Welcome,
                        _ => Onboarding::ProviderSetup,
                    }
                }
            } else {
                match prefs["onboarding"].as_str() {
                    Some("welcome") => Onboarding::Welcome,
                    Some("permissions") => Onboarding::Permissions,
                    Some("providerSetup") => Onboarding::ProviderSetup,
                    _ => Onboarding::Complete,
                }
            },
        };
        documents::put_preferences(db, 1, &p)?;
        src.count(Preferences, true);
        if let Some(enabled) = prefs["recordAudioForDebug"].as_bool() {
            history::set_retention(
                db,
                1,
                if enabled {
                    RecordingRetention::KeepIndefinitely
                } else {
                    RecordingRetention::Disabled
                },
            )?
        }
    }
    let mut k = knowledge(src, &prefs);
    if k != documents::empty_knowledge() {
        k.revision = Revision(1);
        documents::put_knowledge(db, &k)?
    }
    import_history(db, root, src, cfg.as_ref())
}
