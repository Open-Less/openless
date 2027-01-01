use super::*;
use crate::fs_ops;
use std::path::PathBuf;
use SyncScope::{Core, Credentials, History};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("openless-ledger-{}", uuid::Uuid::new_v4()));
        fs_ops::create_dir_all(&dir).unwrap();
        Self(store::database_path(&dir))
    }

    fn ledger(&self) -> Ledger {
        let mut ledger = Ledger::open(&self.0, [9; 32]).unwrap();
        ledger.bind("vault", "device").unwrap();
        ledger
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs_ops::remove_dir_all(self.0.parent().unwrap());
    }
}

fn row(scope: SyncScope, id: &str, value: &str) -> LocalRecord {
    LocalRecord::new(scope, id, Some(value.to_owned()))
}

fn anchor(tag: &str, scopes: &Scopes) -> Anchor {
    Anchor {
        tag: tag.to_owned(),
        head: vec![0, 1],
        grants: vec![2, 3],
        scopes: scopes.clone(),
    }
}

fn freeze(ledger: &mut Ledger, scopes: &Scopes) -> Result<()> {
    ledger.save_intent(
        ledger.generation()?,
        &Intent {
            expected: ledger.anchor()?.map(|a| a.tag),
            head: vec![4, 5],
            grants: vec![6, 7],
            files: vec![("file".into(), vec![8, 9])],
            cut: ledger.outbox_cut(scopes)?,
            control: false,
            scopes: scopes.clone(),
            recovery: false,
            uploaded: Default::default(),
        },
    )
}

fn accept(
    ledger: &mut Ledger,
    scopes: &Scopes,
    rows: &[LocalRecord],
    outcome: Outcome,
) -> Result<()> {
    let g = ledger.generation()?;
    ledger.begin_pull_stage(g)?;
    for row in rows {
        ledger.stage_block_records(std::slice::from_ref(row))?;
    }
    ledger.commit_staged_pull(g, &anchor("next", scopes), outcome)
}

#[test]
fn migrates_existing_sqlite_without_touching_source_and_clear_replaces_settings_atomically(
) -> Result<()> {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Ledger>();
    let f = Fixture::new();
    let db = Connection::open(&f.0).unwrap();
    db.execute_batch(include_str!("../../store/migrations/0001_init.sql"))
        .unwrap();
    db.execute_batch(include_str!("../../store/migrations/0002_source.sql"))
        .unwrap();
    db.execute_batch(
        "PRAGMA user_version=2;
        INSERT INTO source_document VALUES('history.json','[  ]','[]');",
    )
    .unwrap();
    drop(db);
    let mut ledger = f.ledger();
    ledger.write(|db| {
        db.execute_batch("INSERT INTO sync_settings VALUES(1,X'01')")
            .stored()
    })?;
    ledger.ingest(&[Core].into(), vec![row(Core, "dict", "value")])?;
    ledger.clear(b"reset")?;
    let db = Connection::open(&f.0).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        3
    );
    assert_eq!(
        db.query_row("SELECT payload FROM source_document", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "[  ]"
    );
    assert_eq!(
        db.query_row("SELECT value FROM sync_settings", [], |r| r
            .get::<_, Vec<u8>>(0))
            .unwrap(),
        b"reset"
    );
    assert_eq!(ledger.counts(&[Core].into())?, (0, 0));
    Ok(())
}

#[test]
fn restart_settles_only_frozen_scope_and_retains_later_edit() -> Result<()> {
    let f = Fixture::new();
    let scopes = [Core].into();
    let mut ledger = f.ledger();
    ledger.ingest(
        &[Core, History].into(),
        vec![row(Core, "word", "one"), row(History, "item", "two")],
    )?;
    freeze(&mut ledger, &scopes)?;
    let cut = ledger.outbox_cut(&scopes)?;
    ledger.ingest(&scopes, vec![row(Core, "word", "three")])?;
    drop(ledger);
    let mut ledger = f.ledger();
    assert!(ledger
        .load_intent()?
        .is_some_and(|i| i.cut == cut && i.files[0].1 == [8, 9]));
    accept(
        &mut ledger,
        &scopes,
        &[row(Core, "word", "one")],
        Outcome::Published,
    )?;
    assert!(ledger.outbox_cut(&scopes)? > cut);
    assert!(ledger.materialize(&scopes)? == [row(Core, "word", "three")]);
    assert_eq!(ledger.counts(&[Core, History].into())?, (2, 0));
    freeze(&mut ledger, &scopes)?;
    accept(&mut ledger, &scopes, &[], Outcome::Published)?;
    assert!(ledger.load_intent()?.is_none());
    assert_eq!(ledger.counts(&[Core, History].into())?, (1, 0));
    Ok(())
}

#[test]
fn stale_writers_stages_and_projection_receipts_are_rejected() -> Result<()> {
    let f = Fixture::new();
    let mut a = f.ledger();
    let mut b = f.ledger();
    let scopes = [Core].into();
    let g = a.generation()?;
    a.begin_pull_stage(g)?;
    a.stage_block_records(&[row(Core, "abandoned", "unused")])?;
    b.begin_pull_stage(g)?;
    assert!(matches!(a.stage_block_records(&[]), Err(Fault::Busy)));
    b.commit_staged_pull(g, &anchor("initial", &scopes), Outcome::Pull)?;
    assert!(matches!(a.begin_pull_stage(g), Err(Fault::Busy)));
    assert!(a.materialize(&scopes)?.is_empty());
    let g = a.generation()?;
    a.begin_pull_stage(g)?;
    b.ingest(&scopes, vec![row(Core, "word", "new")])?;
    assert!(matches!(
        a.commit_staged_pull(g, &anchor("stale", &scopes), Outcome::Pull),
        Err(Fault::Busy)
    ));
    assert!(matches!(
        a.mark_applied(&scopes, vec![], "pin", b"settings"),
        Err(Fault::Busy)
    ));
    assert_eq!(a.anchor()?.unwrap().tag, "initial");
    b.clear(b"reset")?;
    b.bind("new", "new")?;
    assert!(matches!(a.generation(), Err(Fault::Busy)));
    Ok(())
}

#[test]
fn conflict_review_is_exact_and_credentials_are_never_plaintext_in_sqlite() -> Result<()> {
    let f = Fixture::new();
    let mut ledger = f.ledger();
    let scopes = [Credentials].into();
    let id = "private-provider-identifier";
    let secret = "sensitive-test-api-key";
    ledger.ingest(&scopes, vec![row(Credentials, id, secret)])?;
    freeze(&mut ledger, &scopes)?;
    let g = ledger.generation()?;
    ledger.begin_pull_stage(g)?;
    ledger.stage_block_records(&[row(Credentials, id, "obsolete")])?;
    ledger.stage_block_records(&[row(Credentials, id, "remote-secret-value")])?;
    ledger.commit_staged_pull(g, &anchor("other", &scopes), Outcome::LostRace)?;
    assert_eq!(ledger.counts(&scopes)?, (1, 1));
    assert!(ledger.materialize(&scopes)?.is_empty());
    let reviewed = ledger.conflicts(&scopes)?.pop().unwrap();
    assert_eq!(reviewed.versions.len(), 2);
    assert!(matches!(
        ledger.ingest(&scopes, vec![row(Credentials, id, "overwrite")]),
        Err(Fault::Busy)
    ));
    assert!(matches!(
        ledger.resolve(
            Credentials,
            id,
            &[None, Some(secret.into())].into(),
            Some(secret.into())
        ),
        Err(Fault::Busy)
    ));
    ledger.ingest_for_review(&scopes, vec![row(Credentials, id, "overwrite")])?;
    assert!(matches!(
        ledger.resolve(Credentials, id, &reviewed.versions, Some(secret.into())),
        Err(Fault::Busy)
    ));
    let latest = ledger.conflicts(&scopes)?.pop().unwrap();
    assert_eq!(latest.versions.len(), 3);
    ledger.resolve(Credentials, id, &latest.versions, Some(secret.into()))?;
    assert_eq!(ledger.counts(&scopes)?, (1, 0));
    for path in [&f.0, &f.0.with_extension("sqlite3-wal")] {
        let bytes = fs_ops::read(path).unwrap();
        for value in [id, secret, "remote-secret-value"] {
            assert!(!bytes.windows(value.len()).any(|w| w == value.as_bytes()));
        }
    }
    Ok(())
}

#[test]
fn invisible_and_normalized_mobile_records_do_not_produce_spurious_edits() -> Result<()> {
    let f = Fixture::new();
    let mut ledger = f.ledger();
    let scopes = [Core].into();
    accept(
        &mut ledger,
        &scopes,
        &[row(Core, "desktop", "only"), row(Core, "word", "Mixed")],
        Outcome::Pull,
    )?;
    assert_eq!(ledger.materialize(&scopes)?.len(), 2);
    ledger.mark_applied(
        &scopes,
        vec![row(Core, "word", "mixed")],
        "pin",
        b"settings",
    )?;
    ledger.ingest(&scopes, vec![row(Core, "word", "mixed")])?;
    assert_eq!(ledger.counts(&scopes)?, (0, 0));
    ledger.ingest(&scopes, vec![row(Core, "word", "edited")])?;
    assert_eq!(ledger.counts(&scopes)?, (1, 0));
    ledger.ingest(&scopes, vec![])?;
    let mut pending = vec![];
    ledger.scan(&scopes, false, &mut |r| {
        pending.push(r);
        Ok(())
    })?;
    assert!(pending == [LocalRecord::new(Core, "word", None)]);
    assert_eq!(ledger.materialize(&scopes)?.len(), 2);
    Ok(())
}

#[test]
fn durable_upload_progress_checks_proposal_and_rejection_preserves_outbox() -> Result<()> {
    let f = Fixture::new();
    let mut ledger = f.ledger();
    let scopes = [Core].into();
    ledger.ingest(&scopes, vec![row(Core, "word", "new")])?;
    freeze(&mut ledger, &scopes)?;
    let g = ledger.generation()?;
    let cut = ledger.outbox_cut(&scopes)?;
    for (generation, head, path) in [
        (g + 1, [4, 5], "file"),
        (g, [6, 7], "file"),
        (g, [4, 5], "wrong"),
    ] {
        assert!(matches!(
            ledger.record_upload(generation, &head, path),
            Err(Fault::Busy)
        ));
    }
    ledger.record_upload(g, &[4, 5], "file")?;
    ledger.record_upload(g, &[4, 5], "file")?;
    drop(ledger);
    let mut ledger = f.ledger();
    assert!(ledger.load_intent()?.unwrap().uploaded.contains("file"));
    assert_eq!(ledger.generation()?, g);
    assert!(matches!(ledger.clear_intent(g + 1), Err(Fault::Busy)));
    ledger.clear_intent(g)?;
    assert!(ledger.load_intent()?.is_none());
    assert_eq!(ledger.outbox_cut(&scopes)?, cut);
    assert!(ledger.materialize(&scopes)? == [row(Core, "word", "new")]);
    Ok(())
}

#[test]
fn interrupted_host_write_merges_offline_edit_without_dropping_remote_change() -> Result<()> {
    let f = Fixture::new();
    let mut ledger = f.ledger();
    let scopes = [Core].into();
    ledger.ingest(&scopes, vec![row(Core, "word", "one")])?;
    freeze(&mut ledger, &scopes)?;
    accept(&mut ledger, &scopes, &[], Outcome::Published)?;
    accept(
        &mut ledger,
        &scopes,
        &[row(Core, "word", "two")],
        Outcome::Pull,
    )?;
    drop(ledger);
    let mut ledger = f.ledger();
    ledger.ingest(&scopes, vec![row(Core, "word", "three")])?;
    assert_eq!(ledger.counts(&scopes)?, (1, 1));
    let conflict = ledger.conflicts(&scopes)?.pop().unwrap();
    assert_eq!(
        conflict.versions,
        [Some("two".into()), Some("three".into())].into()
    );
    Ok(())
}

#[test]
fn damaged_stage_rolls_back_the_entire_commit_including_frozen_baseline() -> Result<()> {
    let f = Fixture::new();
    let mut ledger = f.ledger();
    let scopes = [Core].into();
    ledger.ingest(&scopes, vec![row(Core, "word", "original")])?;
    freeze(&mut ledger, &scopes)?;
    let g = ledger.generation()?;
    ledger.begin_pull_stage(g)?;
    ledger.stage_block_records(&[row(Core, "word", "remote")])?;
    ledger.write(|db| {
        db.execute_batch("UPDATE sync_stage SET payload=X'00'")
            .stored()
    })?;
    assert!(matches!(
        ledger.commit_staged_pull(g, &anchor("failed", &scopes), Outcome::Published),
        Err(Fault::Storage)
    ));
    assert_eq!(ledger.generation()?, g);
    assert_eq!(ledger.counts(&scopes)?, (1, 0));
    assert!(ledger.anchor()?.is_none());
    assert!(ledger.load_intent()?.is_some());
    assert!(ledger.materialize(&scopes)? == [row(Core, "word", "original")]);
    accept(&mut ledger, &scopes, &[], Outcome::Published)?;
    assert_eq!(ledger.counts(&scopes)?, (0, 0));
    Ok(())
}

#[test]
fn opting_out_suspends_even_a_previously_queued_channel_selection() -> Result<()> {
    let f = Fixture::new();
    let mut ledger = f.ledger();
    let scopes = [Core, Credentials].into();
    let core = [Core].into();
    let selection = row(Core, "activeChannel:llm", "private-channel");
    ledger.ingest(&scopes, vec![selection.clone()])?;
    ledger.ingest(&core, vec![row(Core, "dictionary:visible", "value")])?;
    let mut sent = Vec::new();
    ledger.scan(&core, false, &mut |item| {
        sent.push(item.id.clone());
        Ok(())
    })?;
    assert_eq!(sent, ["dictionary:visible"]);
    freeze(&mut ledger, &core)?;
    accept(&mut ledger, &core, &[], Outcome::Published)?;
    assert_eq!(ledger.outbox_cut(&core)?, 0);
    assert_eq!(ledger.counts(&core)?, (0, 0));
    assert_eq!(ledger.counts(&scopes)?, (1, 0));
    ledger.scan(&scopes, false, &mut |item| {
        assert!(item == selection);
        Ok(())
    })?;
    Ok(())
}
