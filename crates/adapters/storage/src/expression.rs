//! Device-local nondiagnostic formatting evidence. Never part of the sync journal.
use super::*;
use openless_knowledge_contract::{ExpressionProfile, ExpressionSample};
use openless_values::{RecordId, Revision};
type Signals = (u64, i32, [i8; 6]);
pub(super) fn read(db: &Connection) -> Db<ExpressionProfile> {
    let stored: Option<(u64, Vec<u8>)> = db
        .query_row(
            "SELECT revision,signals FROM expression_evidence WHERE singleton=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((revision, bytes)) = stored else {
        return Ok(ExpressionProfile {
            revision: Revision(0),
            samples: vec![],
        });
    };
    let samples = serde_json::from_slice::<Vec<Signals>>(&bytes)?
        .into_iter()
        .map(|(id, day, signals)| ExpressionSample {
            record: RecordId(id),
            day,
            signals,
        })
        .collect();
    Ok(ExpressionProfile {
        revision: Revision(revision),
        samples,
    })
}
pub(super) fn save(db: &Connection, expected: Revision, samples: &[ExpressionSample]) -> Db<()> {
    let revision = check_revision(expected.0, read(db)?.revision.0)?;
    let mut identities = std::collections::HashSet::new();
    if samples.len() > 1024
        || samples.iter().any(|sample| {
            !identities.insert(sample.record)
                || sample.signals == [0; 6]
                || sample.signals.iter().any(|n| !(-1..=1).contains(n))
        })
    {
        return Err(Failure::Invalid);
    }
    let values: Vec<Signals> = samples
        .iter()
        .map(|s| (s.record.0, s.day, s.signals))
        .collect();
    db.execute(
        "INSERT OR REPLACE INTO expression_evidence VALUES(1,?,?)",
        params![revision, serde_json::to_vec(&values)?],
    )?;
    if samples.is_empty() {
        db.execute(
            "DELETE FROM extension WHERE document='expression-profile.json'",
            [],
        )?;
    }
    Ok(())
}
