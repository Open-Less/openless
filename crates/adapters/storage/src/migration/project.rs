use super::*;
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use openless_history_contract::*;
use openless_knowledge_contract::*;
use openless_providers_contract::*;
use std::{collections::HashSet, io::Read, time::Duration};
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
fn migrated_icon(root: &Path, key: &str, raw: &str) -> Option<Vec<u8>> {
    use openless_domain_knowledge::{MAX_ICON_BYTES, import_icon};
    use std::io::Read;
    if matches!(key, "." | "..")
        || !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return None;
    }
    // Official paths can be absolute or stale after moving the data directory.
    // Only use the leaf name, inside this profile's own pack directory.
    let name = raw.rsplit(['/', '\\']).next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    if stem != "icon"
        && !stem.strip_prefix("icon-").is_some_and(|s| {
            !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    let assets = root.join("style-pack-assets");
    let directory = assets.join(key);
    if assets.is_symlink() || directory.is_symlink() {
        return None;
    }
    let path = directory.join(name);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_ICON_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_ICON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    import_icon(&bytes, extension)
}
fn knowledge(src: &mut Legacy, prefs: &Value, root: &Path) -> KnowledgeState {
    let mut k = documents::empty_knowledge();
    for (id, v) in rows(src, "dictionary.json", Dictionary) {
        let Some(term) = text(&v, "phrase") else {
            src.count(Dictionary, false);
            continue;
        };
        k.vocabulary.push(VocabularyEntry {
            learned: v["source"] == "learned",
            id: VocabularyId(stable("word", &id)),
            term,
            note: v["note"]
                .as_str()
                .or_else(|| v["notes"].as_str())
                .map(str::to_owned),
            hits: v["hits"]
                .as_u64()
                .or_else(|| v["hitCount"].as_u64())
                .unwrap_or_default(),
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
            learned: v["source"] == "learned",
            is_regex: v["isRegex"] == true,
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
                Some((
                    StyleExample {
                        input: e["input"].as_str()?.into(),
                        output: e["output"].as_str()?.into(),
                    },
                    text(e, "title"),
                ))
            })
            .unzip();
        let (examples, example_titles) = examples;
        let metadata = StyleMetadata {
            author: text(&v, "author"),
            version: text(&v, "version"),
            base_mode: parse(&v["baseMode"]).ok(),
            recommended_model: text(&v, "recommendedModel"),
            compatible_app_version: text(&v, "compatibleAppVersion"),
            origin_pack_id: [
                "originPackId",
                "orionPackId",
                "origin_pack_id",
                "orion_pack_id",
            ]
            .iter()
            .find_map(|k| text(&v, k)),
            origin_author_login: [
                "originAuthorLogin",
                "orionAuthorLogin",
                "origin_author_login",
                "orion_author_login",
            ]
            .iter()
            .find_map(|k| text(&v, k)),
            tags: v["tags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(str::to_owned))
                .collect(),
            example_titles,
            voice_edit_prompt: text(&v, "voiceEditPrompt"),
            updated_at: v["updatedAt"]
                .as_str()
                .and_then(timestamp)
                .map(WallTimestamp),
            icon_png: v["iconPath"]
                .as_str()
                .and_then(|path| migrated_icon(root, &key, path)),
        };
        let document = StyleDocument {
            selection_prompt: text(&v, "selectionPrompt"),
            name,
            description: text(&v, "description").unwrap_or_default(),
            instruction: text(&v, "prompt").unwrap_or_default(),
            examples,
            output_language: text(&v, "outputLanguage").map(LanguageTag),
        };
        k.styles.push(StylePack {
            metadata: metadata.into(),
            id,
            document,
            builtin: v["kind"] == "builtin",
        });
        if prefs["selectionPolishStylePackId"].as_str() == Some(&key) {
            k.selection_style = Some(id);
        }
        if selected.as_ref() == Some(&key) || (k.active_style.is_none() && v["active"] == true) {
            k.active_style = Some(id)
        }
        src.count(StylePacks, true);
    }
    if let Some(routing) = src.docs.get("app-style-routing.json") {
        let mut groups = BTreeMap::new();
        for (name, pack) in routing["categories"].as_object().into_iter().flatten() {
            let style = pack
                .as_str()
                .map(|key| StyleId(stable("style", key)))
                .filter(|id| k.styles.iter().any(|s| &s.id == id));
            groups.insert(name.clone(), style);
        }
        for name in routing["clearedCategories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            groups.insert(name.to_owned(), None);
        }
        for (app, value) in routing["memberships"].as_object().into_iter().flatten() {
            if app.trim().is_empty() {
                continue;
            }
            if let Some(name) = value.as_str().filter(|s| !s.trim().is_empty()) {
                groups.entry(name.to_owned()).or_default();
                k.memberships
                    .push((ApplicationId(app.clone()), name.to_owned()));
            } else if value.is_null() {
                k.unassigned.push(ApplicationId(app.clone()));
            }
        }
        k.categories = groups
            .into_iter()
            .filter(|(id, _)| !id.trim().is_empty())
            .map(|(id, style)| RoutingCategory {
                name: id.clone(),
                id,
                style,
            })
            .collect();
        for (app, v) in routing["apps"].as_object().into_iter().flatten() {
            if let Some(key) = text(v, "stylePackId") {
                let style = StyleId(stable("style", &key));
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
                                learned: false,
                                id,
                                term: phrase.into(),
                                note: None,
                                hits: 0,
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
fn recording_dir(parent: &Dir, name: impl AsRef<Path>) -> Db<Option<Dir>> {
    let name = name.as_ref();
    match parent.symlink_metadata(name) {
        Ok(meta) if meta.is_dir() => parent
            .open_dir_nofollow(name)
            .map(Some)
            .map_err(|_| Failure::Invalid),
        Ok(_) => Ok(None),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Failure::Invalid),
    }
}

fn legacy_recording(root: &Path, key: &str) -> Db<Option<Vec<AudioFrame>>> {
    if !key
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Ok(None);
    }
    let Some(name) = root.file_name() else {
        return Ok(None);
    };
    let parent = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = match Dir::open_ambient_dir(parent, cap_std::ambient_authority()) {
        Ok(parent) => parent,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Failure::Invalid),
    };
    let Some(profile) = recording_dir(&parent, name)? else {
        return Ok(None);
    };

    let filename = format!("{key}.wav");
    'archive: for segments in [&["recordings"][..], &["quick-notes", "recordings"][..]] {
        let mut dir = profile.try_clone().map_err(|_| Failure::Invalid)?;
        for name in segments {
            let Some(next) = recording_dir(&dir, name)? else {
                continue 'archive;
            };
            dir = next;
        }
        match dir.symlink_metadata(&filename) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => continue,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(Failure::Invalid),
        }
        let mut file = dir
            .open_with(
                &filename,
                OpenOptions::new().read(true).follow(FollowSymlinks::No),
            )
            .map_err(|_| Failure::Invalid)?;
        if !file.metadata().map_err(|_| Failure::Invalid)?.is_file() {
            continue;
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|_| Failure::Invalid)?;
        if let Some(frames) = recording::wav(&bytes) {
            return Ok(Some(frames));
        }
    }
    Ok(None)
}

fn recording(
    db: &Connection,
    root: &Path,
    key: &str,
    id: RecordingId,
    src: &mut Legacy,
) -> Db<Option<RecordingId>> {
    let Some(frames) = legacy_recording(root, key)? else {
        src.count(Recordings, false);
        return Ok(None);
    };
    recording::publish(db, id, &frames)?;
    src.count(Recordings, true);
    Ok(Some(id))
}
fn import_rankings(db: &Connection, src: &mut Legacy) -> Db<()> {
    let mut counts = BTreeMap::new();
    if let Some(days) = src
        .docs
        .get("activity-apps.json")
        .and_then(Value::as_object)
    {
        for (day, apps) in days {
            for (app, count) in apps.as_object().into_iter().flatten() {
                if let Some(n) = count.as_u64() {
                    counts.insert((day.clone(), app.clone()), n);
                }
            }
        }
    }
    for row in src
        .docs
        .get("legacy/activity_app_count")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if row["apps_file"] != "activity-apps.json" {
            continue;
        }
        if let (Some(day), Some(app), Some(n)) =
            (text(row, "date"), text(row, "app"), row["count"].as_u64())
        {
            counts.insert((day, app), n);
        }
    }
    for ((day, app), count) in counts {
        if let Some(stamp) = timestamp(&format!("{day}T12:00:00Z"))
            && !app.trim().is_empty()
            && count > 0
            && count <= u32::MAX as u64
        {
            db.execute(
                "INSERT INTO imported_app_activity(stamp,app,tally) VALUES(?,?,?)",
                params![stamp, app, count],
            )?;
            src.count(ActivityAndUsage, true);
        } else {
            src.count(ActivityAndUsage, false);
        }
    }
    Ok(())
}

fn import_history(
    db: &Connection,
    root: &Path,
    src: &mut Legacy,
    cfg: Option<&ProviderConfiguration>,
    cipher: &XChaCha20Poly1305,
    heic: Option<&HeicDecoder>,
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
        let source = v
            .get("source")
            .and_then(|value| parse::<RecordSource>(value).ok());
        let record = DictationRecord {
            pipeline: RecordPipeline {
                original_source: v.get("source").filter(|_| source.is_none()).map(|raw| {
                    raw.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| raw.to_string())
                }),
                recognition: PipelineStage {
                    provider: text(&v, "asrProvider"),
                    model: text(&v, "asrModel"),
                    latency_ms: v["asrMs"].as_u64(),
                    service: text(&v, "asrService"),
                },
                polish: PipelineStage {
                    provider: text(&v, "llmProvider"),
                    model: text(&v, "llmModel"),
                    latency_ms: v["polishMs"].as_u64(),
                    service: text(&v, "llmService"),
                },
                mode: text(&v, "pipelineMode"),
                error_code: text(&v, "errorCode"),
                style_mode: text(&v, "mode"),
                style_name: text(&v, "stylePackName"),
                translation_active: v["translationActive"] == true,
                app_bundle_id: text(&v, "appBundleId"),
                asr_transcript: text(&v, "asrTranscript"),
                polish_source: text(&v, "polishSource"),
            }
            .into(),
            delivery: match v["insertStatus"].as_str() {
                Some("inserted") => Some(DeliveryStatus::Inserted),
                Some("pasteSent" | "paste_sent") => Some(DeliveryStatus::Unknown),
                Some("copiedFallback" | "copied_fallback") => Some(DeliveryStatus::Copied),
                Some("failed") => Some(DeliveryStatus::Failed),
                _ => None,
            },
            source: source.unwrap_or_default(),
            application: text(&v, "appName").or_else(|| text(&v, "appBundleId")),
            id,
            revision: Revision(1),
            captured_at: WallTimestamp(time),
            duration: Duration::from_millis(v["durationMs"].as_u64().unwrap_or_default()),
            original_text: original.into(),
            final_text: output.into(),
            word_count: v["wordCount"]
                .as_u64()
                .unwrap_or_else(|| openless_domain_history::word_count(output)),
            style: text(&v, "stylePackId").map(|s| StyleId(stable("style", &s))),
            recognition_channel: text(&v, "asrProvider").map(|s| ChannelId(stable("asr", &s))),
            polish_channel: text(&v, "llmProvider").map(|s| ChannelId(stable("llm", &s))),
            recording,
        };
        let tokens = history::markers::local_tokens(&v["references"]);
        history::markers::publish(db, cipher, &record, true, &tokens)?;
        materials::archive(db, cipher, root, &key, id, &v["references"], heic)?;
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
            Some("omni" | "multimodal") => "omni",
            Some("tts") => "tts",
            _ => "llm",
        };
        let channel = [role, "asr", "llm", "omni"]
            .into_iter()
            .map(|tag| ChannelId(stable(tag, &name)))
            .find(|id| cfg.is_some_and(|c| c.channels.iter().any(|x| x.id == *id)))
            .unwrap_or(ChannelId(stable(role, &name)));
        let usage = UsageEntry {
            provenance: UsageProvenance {
                channel: v["channel"].as_str().and_then(UsageProvenance::identifier),
                protocol: v["protocol"].as_str().and_then(UsageProvenance::identifier),
                input_accounting: v
                    .get("inputAccounting")
                    .and_then(|accounting| parse(accounting).ok()),
            },
            role: match v["kind"].as_str() {
                Some("asr" | "recognition") => Some(UsageRole::Asr),
                Some("llm") => Some(UsageRole::LanguageModel),
                Some("tts") => Some(UsageRole::Tts),
                Some("omni" | "multimodal") => Some(UsageRole::Omni),
                _ => None,
            },
            speech_chars: v["synthesizedCharacters"].as_u64(),
            purpose: match v["purpose"].as_str() {
                Some("recognition" | "asr" | "dictation") => UsagePurpose::Recognition,
                Some("polish" | "dictationPostprocess" | "dictation_postprocess") => {
                    UsagePurpose::Polish
                }
                Some("voiceEdit" | "voice_edit") => UsagePurpose::VoiceEdit,
                Some("quickNote" | "quick_note") => UsagePurpose::QuickNote,
                Some("cloudNote" | "cloud_note") => UsagePurpose::CloudNote,
                Some("translation" | "translate") => UsagePurpose::Translation,
                Some("selection" | "selectionPolish" | "selection_polish") => {
                    UsagePurpose::Selection
                }
                Some("ask" | "question" | "qa") => UsagePurpose::Ask,
                Some("tts" | "speech") => UsagePurpose::Speech,
                _ if role == "asr" => UsagePurpose::Recognition,
                _ => UsagePurpose::Other,
            },
            cached_input_tokens: v["cachedInputTokens"].as_u64(),
            cache_write_tokens: v["cacheWriteInputTokens"].as_u64(),
            occurred_at: WallTimestamp(time),
            channel,
            service: UsageProvenance::identifier(&service).unwrap_or_default(),
            model: v["model"].as_str().and_then(UsageProvenance::identifier),
            record: text(&v, "sessionId").map(|s| RecordId(stable("history", &s))),
            input_tokens: v["inputTokens"].as_u64(),
            output_tokens: v["outputTokens"].as_u64(),
            input_audio: v["audioMs"].as_u64().map(Duration::from_millis),
            output_audio: v["outputAudioMs"].as_u64().map(Duration::from_millis),
        };
        history::put_usage(db, &format!("legacy/{}", stable("usage", &key)), &usage)?;
        src.count(ActivityAndUsage, true);
    }
    import_rankings(db, src)?;
    let activity = src.docs.get("activity.json").cloned().unwrap_or_default();
    if let Some(days) = activity.as_object() {
        for (day, v) in days {
            let v = v.get("total").unwrap_or(v);
            let (Some(time), Some(count)) = (
                timestamp(&format!("{day}T12:00:00Z")),
                v["count"].as_u64().or_else(|| v.as_u64()),
            ) else {
                src.count(ActivityAndUsage, false);
                continue;
            };
            let words = v["chars"].as_u64().unwrap_or_default();
            let duration = v["durationMs"].as_u64().unwrap_or_default();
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
    cipher: &XChaCha20Poly1305,
    heic: Option<&HeicDecoder>,
) -> Db<()> {
    if let Some(profile) = src.docs.get("expression-profile.json")
        && profile["version"] == 1
        && let Some(rows) = profile["evidence"].as_array()
    {
        let fields = [
            "lineBreaks",
            "exclamations",
            "terminalPunctuation",
            "listUsage",
            "courteousTone",
            "conciseWording",
        ];
        let mut seen = HashSet::new();
        let samples = rows
            .iter()
            .filter_map(|row| {
                let id = text(row, "sessionId")?;
                let day = parse(&row["day"]).ok()?;
                let mut signals = [0; 6];
                for (slot, key) in signals.iter_mut().zip(fields) {
                    if let Some(value) = row["signal"].get(key) {
                        *slot = parse(value).ok()?;
                    }
                }
                if signals == [0; 6] || signals.iter().any(|n| !(-1..=1).contains(n)) {
                    return None;
                }
                let record = RecordId(stable("history", &id));
                seen.insert(record).then_some(ExpressionSample {
                    record,
                    day,
                    signals,
                })
            })
            .take(1024)
            .collect::<Vec<_>>();
        if !samples.is_empty() {
            expression::save(db, Revision(0), &samples)?;
        }
    }
    let prefs = src.preferences();
    let ui = src
        .docs
        .get("ui-preferences.json")
        .cloned()
        .unwrap_or_default();
    let guide = src.docs.get("desktop-onboarding.json");
    let typography = src
        .docs
        .get("typography.json")
        .filter(|doc| doc["version"] == 1)
        .and_then(|doc| serde_json::from_value(doc.clone()).ok());
    if !prefs.is_null()
        || !ui.is_null()
        || guide.is_some()
        || src.search.is_some()
        || typography.is_some()
    {
        let p = openless_lifecycle_contract::Preferences {
            capture: preferences::capture(&prefs),
            desktop: DesktopSettings {
                typography: typography.unwrap_or_default(),
                search: src.search.clone().unwrap_or_default(),
                ..preferences::desktop(&prefs)
            },
            appearance: preferences::appearance(&prefs, &ui),
            language: LanguageTag(
                text(&ui, "locale")
                    .or_else(|| text(&prefs, "language"))
                    .or_else(|| text(&prefs, "locale"))
                    .unwrap_or_else(|| "system".into()),
            ),
            launch_at_login: prefs["launchAtLogin"].as_bool().unwrap_or(true),
            voice_activation: prefs["voiceActivationEnabled"].as_bool().unwrap_or(false),
            translation_language: prefs["translationTargetLanguage"]
                .as_str()
                .and_then(languages::tag),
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
        if !prefs.is_null() {
            history::set_retention(
                db,
                1,
                if p.desktop.debug_audio {
                    RecordingRetention::KeepIndefinitely
                } else {
                    RecordingRetention::Disabled
                },
            )?
        }
    }
    let mut k = knowledge(src, &prefs, root);
    if k != documents::empty_knowledge() {
        k.revision = Revision(1);
        documents::put_knowledge(db, &k)?
    }
    import_history(db, root, src, cfg.as_ref(), cipher, heic)
}
