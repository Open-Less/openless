//! Official records can contain generated material URLs inside the transcript.
//! Keep the original local display, and publish only a filtered copy. The
//! private mapping is never part of the replica or a provider request.
use super::*;
const FIELDS: [&str; 4] = [
    "/original",
    "/final",
    "/pipeline/asrTranscript",
    "/pipeline/polishSource",
];

pub(crate) fn local_tokens(references: &Value) -> Vec<String> {
    let mut tokens = references
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            if !matches!(row["kind"].as_str()?, "file" | "image" | "directory") {
                return None;
            }
            let token = row["renderedToken"].as_str()?;
            let path = token.starts_with('/')
                || token.starts_with(r"\\")
                || token
                    .as_bytes()
                    .get(1..3)
                    .is_some_and(|s| matches!(s, b":\\" | b":/"))
                || token
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case("file:"));
            (path && token.len() > 1).then(|| token.to_owned())
        })
        .collect::<Vec<_>>();
    tokens.sort_by_key(|s| std::cmp::Reverse(s.len()));
    tokens
}

fn key(id: RecordId) -> String {
    format!("private-markers/{}", id.0)
}
pub(super) fn load(store: &Storage, db: &Connection, id: RecordId) -> Db<Vec<String>> {
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT protected FROM record_marker WHERE record=?",
            [record_key(id)],
            |r| r.get(0),
        )
        .optional()?;
    match bytes {
        Some(bytes) => Ok(serde_json::from_slice(
            &store.open_blob(key(id).as_bytes(), &bytes)?,
        )?),
        None => Ok(vec![]),
    }
}
fn hide_local(text: &mut String, token: &str) {
    let mut visible = String::new();
    let mut cursor = 0;
    for (start, matched) in text.match_indices(token) {
        let end = start + matched.len();
        let prefix = &text[..start];
        // The path of a public link may coincide with a local marker.
        if prefix
            .rsplit(char::is_whitespace)
            .next()
            .is_some_and(|word| {
                let lower = word.to_ascii_lowercase();
                lower.contains("https://") || lower.contains("http://")
            })
        {
            continue;
        }
        if token.starts_with('/')
            && prefix.ends_with(|c: char| c == '/' || c.is_ascii_alphanumeric())
        {
            continue;
        }
        if text[end..].starts_with(|c: char| c == '/' || c.is_ascii_alphanumeric()) {
            continue;
        }
        visible.push_str(&text[cursor..start]);
        visible.push('📎');
        cursor = end;
    }
    if cursor > 0 {
        visible.push_str(&text[cursor..]);
        *text = visible;
    }
}
pub(super) fn filter(r: &mut DictationRecord, tokens: &[String]) {
    for field in [
        Some(&mut r.original_text),
        Some(&mut r.final_text),
        r.pipeline.asr_transcript.as_mut(),
        r.pipeline.polish_source.as_mut(),
    ]
    .into_iter()
    .flatten()
    {
        for token in tokens {
            hide_local(field, token);
        }
    }
}
fn digest(original: &Value, wire: &Value) -> Db<Vec<u8>> {
    Ok(Sha256::digest(serde_json::to_vec(&(original, wire))?).to_vec())
}
pub(crate) fn publish(
    db: &Connection,
    cipher: &XChaCha20Poly1305,
    r: &DictationRecord,
    legacy: bool,
    tokens: &[String],
) -> Db<()> {
    let id = record_key(r.id);
    let mut original = record_json(r);
    if legacy {
        original["legacy"] = true.into();
    }
    if tokens.is_empty() {
        return save(db, &id, Some(original));
    }
    let mut external = r.clone();
    filter(&mut external, tokens);
    let mut wire = portable::outgoing(&id, record_json(&external))?;
    if legacy {
        wire["legacy"] = true.into();
    }
    let digests = FIELDS
        .iter()
        .map(|p| {
            digest(
                original.pointer(p).ok_or(Failure::Invalid)?,
                wire.pointer(p).ok_or(Failure::Invalid)?,
            )
        })
        .collect::<Db<Vec<_>>>()?;
    let sealed = replica::encrypt(cipher, key(r.id).as_bytes(), &serde_json::to_vec(tokens)?)?;
    project(db, &id, Some(&serde_json::to_vec(&original)?))?;
    db.execute("INSERT INTO record_marker(record,protected,digests) VALUES(?,?,?) ON CONFLICT(record) DO UPDATE SET protected=excluded.protected,digests=excluded.digests",
        params![id,sealed,serde_json::to_vec(&digests)?])?;
    replica::local(db, &id, Some(&serde_json::to_vec(&wire)?))
}

// A peer can send our own filtered representation back. Restore the local
// field only if both sides still match exactly the pair previously exported.
pub(crate) fn retain_local(
    db: &Connection,
    id: &str,
    prior: &Value,
    incoming: &mut Value,
) -> Db<()> {
    let raw: Option<Vec<u8>> = db
        .query_row(
            "SELECT digests FROM record_marker WHERE record=?",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(bytes) = raw {
        let digests: Vec<Vec<u8>> = serde_json::from_slice(&bytes)?;
        for (pointer, expected) in FIELDS.into_iter().zip(digests) {
            if let (Some(old), Some(next)) = (prior.pointer(pointer), incoming.pointer_mut(pointer))
                && old != next
                && digest(old, next)? == expected
            {
                *next = old.clone();
            }
        }
    }
    Ok(())
}
