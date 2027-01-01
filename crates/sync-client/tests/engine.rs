mod support;
use openless_sync_client::{SyncScope::*, *};
use support::*;

#[tokio::test]
async fn inline_and_idle_each_use_one_request_and_never_leak() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    let tip = a.address().tip.clone();
    let count = dav.server().objects.len();
    dav.calls();
    a.local.edit(
        Core,
        "dictionary:private-term",
        Some("never expose this text"),
    );
    a.sync().await?;
    assert_eq!(dav.calls(), [("PUT", tip.clone())]);
    assert_eq!(dav.server().objects.len(), count);
    b.sync().await?;
    assert_eq!(dav.calls(), [("CONDITIONAL", tip.clone())]);
    assert!(a.local.working == b.local.working);
    b.sync().await?;
    assert_eq!(dav.calls(), [("CONDITIONAL", tip)]);
    a.local
        .edit(Credentials, "secret-id", Some("synthetic-secret-value"));
    dav.server().stop = Some(Stop::Before);
    assert!(matches!(a.sync().await, Err(Fault::Offline)));
    let journal = serde_json::to_vec(&a.local.pending).unwrap();
    let anchor = serde_json::to_vec(&a.local.anchor).unwrap();
    let frozen = a.local.pending.as_ref().unwrap();
    let server = dav.server();
    assert!(server
        .objects
        .keys()
        .all(|path| protocol::vault::decode(path).is_ok_and(|v| v.len() == 16)));
    for bytes in server
        .objects
        .values()
        .map(|(_, bytes)| bytes)
        .chain([&journal, &anchor, &frozen.head, &frozen.grants])
        .chain(frozen.files.iter().map(|(_, bytes)| bytes))
    {
        for secret in [
            "dictionary:private-term",
            "never expose this text",
            "secret-id",
            "synthetic-secret-value",
            a.identity(),
            b.identity(),
            &root.phrase(),
        ] {
            assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
        }
    }
    Ok(())
}

#[tokio::test]
async fn cold_pull_stages_two_batches_exceeding_34_mib_and_filters_scopes() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let text = "x".repeat(192 * 1024);
    for batch in 0..2 {
        for i in 0..92 {
            a.local
                .edit(History, &format!("history-{batch}-{i}"), Some(&text));
        }
        a.sync().await?;
    }
    a.local.edit(Credentials, "secret", Some(&text));
    a.local.edit(Core, "visible", Some("yes"));
    a.sync().await?;
    let t = tip(&a, 1)?;
    assert!(t.blocks.len() > 34);
    let private = t.blocks.iter().find(|p| p.scope == Credentials).unwrap();
    assert!(!private.compressed);
    assert!(dav.server().objects[&private.pointer.path].1.len() > text.len());
    for block in t.blocks.iter().filter(|p| p.scope == History) {
        assert!(
            block.compressed && dav.server().objects[&block.pointer.path].1.len() < text.len() / 4
        );
    }
    {
        let cold = peer(&root, &dav, &mut a, 3).await?;
        assert!(
            cold.local.total_staged > 34 * 1024 * 1024
                && cold.local.largest_stage <= protocol::TARGET_BLOCK
        );
        assert!(cold.local.working == a.local.working);
    }
    let mut b = attach(&root, &dav, 2, Memory::default())?;
    b.set_scopes([Core].into())?;
    let receipt = a
        .approve(b.pairing_request(&a.pin()?)?, b.identity())
        .await?;
    dav.calls();
    b.enroll(&receipt).await?;
    assert_eq!(b.local.working.len(), 1);
    assert!(dav
        .calls()
        .iter()
        .all(|(_, path)| !t.blocks.iter().any(|block| &block.pointer.path == path)));
    b.local.edit(Core, "visible", Some("updated"));
    b.local.edit(Credentials, "local-only", Some("private"));
    b.sync().await?;
    assert_eq!(b.local.outbox_cut(&[Credentials].into())?, 2);
    assert!(matches!(b.checkpoint().await, Err(Fault::State)));
    a.sync().await?;
    assert!(a.local.values(Credentials, "local-only").is_none());
    b.set_scopes(SyncScope::ALL.into())?;
    b.sync().await?;
    assert!(b.local.total_staged > 34 * 1024 * 1024);
    assert!(b.local.largest_stage <= protocol::TARGET_BLOCK);
    a.sync().await?;
    assert!(a.local.working == b.local.working);
    Ok(())
}

#[tokio::test]
async fn three_stale_writers_preserve_edit_delete_and_credential_conflicts() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    a.local.edit(Core, "key", Some("base"));
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    let mut c = peer(&root, &dav, &mut a, 3).await?;
    b.sync().await?;
    for (actor, value) in [
        (&mut a, Some("left")),
        (&mut b, None),
        (&mut c, Some("right")),
    ] {
        actor.local.edit(Core, "key", value);
        actor.local.edit(Credentials, "account", value);
    }
    let (ar, br, cr) = tokio::join!(a.sync(), b.sync(), c.sync());
    ar?;
    br?;
    cr?;
    assert!(dav.server().collisions >= 2);
    a.sync().await?;
    b.sync().await?;
    c.sync().await?;
    assert!(a.local.working == b.local.working && b.local.working == c.local.working);
    let conflicts = a.conflicts()?;
    assert_eq!(conflicts.len(), 2);
    for record in &conflicts {
        assert_eq!(
            record.versions,
            Versions::from([None, Some("left".into()), Some("right".into())])
        );
        a.resolve(record, None)?;
        assert!(matches!(
            a.resolve(record, Some("left".into())),
            Err(Fault::Busy)
        ));
    }
    a.sync().await?;
    b.sync().await?;
    assert!(b.conflicts()?.is_empty());
    assert_eq!(b.local.values(Core, "key"), Some(&Versions::from([None])));
    Ok(())
}

#[tokio::test]
async fn frozen_bytes_survive_crash_before_after_and_intervening_writer() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    for stop in [Stop::Before, Stop::After] {
        let value = if matches!(stop, Stop::Before) {
            "first"
        } else {
            "second"
        };
        a.local.edit(Core, "key", Some(value));
        dav.server().stop = Some(stop);
        assert!(matches!(a.sync().await, Err(Fault::Offline)));
        let proposed = a.local.pending.as_ref().unwrap().head.clone();
        a = attach(&root, &dav, 1, a.local)?;
        a.sync().await?;
        assert_eq!(a.local.anchor.as_ref().unwrap().head, proposed);
        assert!(a.local.pending.is_none());
    }
    a.local.edit(Core, "key", Some("published"));
    dav.server().stop = Some(Stop::After);
    assert!(matches!(a.sync().await, Err(Fault::Offline)));
    b.sync().await?;
    b.local.edit(Core, "key", Some("peer"));
    b.sync().await?;
    a.local.edit(Core, "key", Some("later"));
    a = attach(&root, &dav, 1, a.local)?;
    a.sync().await?;
    b.sync().await?;
    assert_eq!(
        a.local.values(Core, "key"),
        Some(&Versions::from([Some("later".into()), Some("peer".into())]))
    );
    assert!(a.local.working == b.local.working);
    Ok(())
}

#[tokio::test]
async fn missing_empty_corrupt_swapped_and_racing_pull_never_advance_anchor() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    let baseline = b.pin()?;
    let path = a.address().tip.clone();
    let old = dav.server().objects.remove(&path).unwrap();
    assert!(matches!(b.sync().await, Err(Fault::Missing)));
    dav.server()
        .objects
        .insert(path.clone(), ("\"empty\"".into(), vec![]));
    assert!(b.sync().await.is_err());
    dav.server().objects.insert(path.clone(), old);
    a.local.edit(Credentials, "private", Some("alpha"));
    a.sync().await?;
    a.local.edit(Credentials, "beta", Some("bravo"));
    a.sync().await?;
    let t = tip(&a, 1)?;
    let p = &t.blocks[0].pointer.path;
    let q = &t.blocks[1].pointer.path;
    let second = dav.server().objects.remove(q).unwrap();
    assert!(matches!(b.sync().await, Err(Fault::Missing)));
    assert!(b.local.working.is_empty());
    let first = dav.server().objects[p].clone();
    dav.server().objects.insert(q.clone(), first);
    assert!(matches!(b.sync().await, Err(Fault::Integrity)));
    dav.server().objects.insert(q.clone(), second);
    dav.server().objects.get_mut(&path).unwrap().1[150] ^= 1;
    assert!(b.sync().await.is_err());
    dav.server().objects.get_mut(&path).unwrap().1[150] ^= 1;
    b.local.race = true;
    assert!(matches!(b.sync().await, Err(Fault::Busy)));
    assert!(b.pin()? == baseline && b.local.working.is_empty());
    b.sync().await?;
    assert!(b.local.working == a.local.working);
    Ok(())
}

#[tokio::test]
async fn long_gap_proofs_replay_revocation_and_root_recovery() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    let path = a.address().tip.clone();
    let stale = dav.server().objects[&path].clone();
    let receipt = a.receipt(b.identity())?;
    for n in 0..520 {
        a.local.edit(Core, "counter", Some(&n.to_string()));
        a.sync().await?;
        if n == 99 {
            b.sync().await?;
            assert!(b.pin()? == a.pin()?);
        }
    }
    let mut cold = attach(&root, &dav, 2, Memory::default())?;
    let proof = tip(&a, 1)?.trail.earlier()?.path.clone();
    let removed = dav.server().objects.remove(&proof).unwrap();
    assert!(matches!(cold.enroll(&receipt).await, Err(Fault::Missing)));
    assert!(cold.local.anchor.is_none());
    dav.server().objects.insert(proof, removed);
    cold.enroll(&receipt).await?;
    assert!(cold.pin()? == a.pin()?);
    b.sync().await?;
    let anchor = a.receipt(b.identity())?;
    let latest = dav.server().objects.insert(path.clone(), stale).unwrap();
    assert!(matches!(b.sync().await, Err(Fault::Rollback)));
    let mut c = attach(&root, &dav, 3, Memory::default())?;
    assert!(matches!(
        c.recover(&root, Some(&anchor)).await,
        Err(Fault::Rollback)
    ));
    dav.server().objects.insert(path, latest);
    assert!(a.member_ids()?.any(|id| id == b.identity()));
    a.revoke(b.identity()).await?;
    assert!(!a.member_ids()?.any(|id| id == b.identity()));
    assert!(matches!(b.sync().await, Err(Fault::Revoked)));
    assert!(c.recover(&RecoveryRoot::generate()?, None).await.is_err());
    c.recover(&root, Some(&anchor)).await?;
    assert!(c.local.working == a.local.working);
    assert!(attach(&root, &dav, 4, c.local).is_err());
    Ok(())
}

#[tokio::test]
async fn interrupted_recovery_rechecks_root_before_retrying_a_lost_cas() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let mut b = attach(&root, &dav, 2, Memory::default())?;
    dav.server().stop = Some(Stop::Before);
    assert!(matches!(b.recover(&root, None).await, Err(Fault::Offline)));
    a.local.edit(Core, "new", Some("concurrent winner"));
    a.sync().await?;
    b = attach(&root, &dav, 2, b.local)?;
    b.recover(&root, None).await?;
    assert!(b.local.working == a.local.working);
    Ok(())
}

#[tokio::test]
async fn compact_only_collects_after_all_active_writers_confirm() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    a.local.edit(Credentials, "private", Some("secret"));
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    let old = tip(&a, 1)?.blocks[0].pointer.path.clone();
    a.checkpoint().await?;
    assert_eq!(a.collect_garbage().await?, 0);
    assert!(dav.server().objects.contains_key(&old));
    b.sync().await?;
    b.acknowledge().await?;
    assert_eq!(a.collect_garbage().await?, 1);
    assert!(!dav.server().objects.contains_key(&old));
    let c = peer(&root, &dav, &mut a, 3).await?;
    assert!(c.local.working == a.local.working);
    Ok(())
}

#[tokio::test]
async fn spill_then_update_same_key_stages_only_the_final_value() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    a.local.edit(Core, "z", Some("tail"));
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    a.local.edit(Core, "a", Some(&"large".repeat(1200)));
    a.local.edit(Core, "z", Some("new"));
    a.sync().await?;
    b.local.edit(Core, "z", Some("local"));
    b.sync().await?;
    assert_eq!(
        b.local.values(Core, "z"),
        Some(&Versions::from([Some("new".into()), Some("local".into())]))
    );
    Ok(())
}

#[tokio::test]
async fn control_collision_requires_renewed_approval_and_preserves_user_changes() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    let mut b = peer(&root, &dav, &mut a, 2).await?;
    let mut c = attach(&root, &dav, 3, Memory::default())?;
    let request = c.pairing_request(&a.pin()?)?;
    b.local.edit(Core, "term", Some("concurrent"));
    b.sync().await?;
    assert!(matches!(
        a.approve(request, c.identity()).await,
        Err(Fault::Busy)
    ));
    assert!(a.local.pending.is_none() && a.local.working == b.local.working);
    let receipt = a
        .approve(c.pairing_request(&a.pin()?)?, c.identity())
        .await?;
    c.enroll(&receipt).await?;
    assert!(c.local.working == b.local.working);
    Ok(())
}

#[tokio::test]
async fn quota_507_releases_only_unpublished_intent_and_allows_collection() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    a.local
        .edit(Credentials, "old", Some(&"a".repeat(32 * 1024)));
    a.sync().await?;
    a.checkpoint().await?;
    let baseline = a.pin()?;
    let used = dav
        .server()
        .objects
        .values()
        .map(|(_, bytes)| bytes.len())
        .sum::<usize>();
    dav.server().quota = Some(used);
    a.local.edit(Credentials, "new", Some("still queued"));
    let cut = a.local.outbox_cut(a.scopes())?;
    assert!(matches!(a.sync().await, Err(Fault::Status(507))));
    assert!(a.local.pending.is_none() && a.pin()? == baseline);
    assert_eq!(a.local.outbox_cut(a.scopes())?, cut);
    assert_eq!(a.collect_garbage().await?, 1);
    assert_eq!(a.local.outbox_cut(a.scopes())?, 0);
    dav.server().quota = None;
    a.checkpoint().await?;
    let b = peer(&root, &dav, &mut a, 2).await?;
    assert!(b.local.working == a.local.working);
    Ok(())
}

#[tokio::test]
async fn quota_does_not_discard_an_accepted_or_unverifiable_tip() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    a.local.edit(Core, "key", Some("accepted"));
    dav.server().stop = Some(Stop::After);
    assert!(matches!(a.sync().await, Err(Fault::Offline)));
    let path = a.address().tip.clone();
    dav.server().quota = Some(0);
    let saved = dav.server().objects.remove(&path).unwrap();
    assert!(matches!(a.sync().await, Err(Fault::Missing)));
    assert!(a.local.pending.is_some());
    dav.server().objects.insert(path, saved);
    a = attach(&root, &dav, 1, a.local)?;
    a.sync().await?;
    assert!(a.local.pending.is_none() && a.local.outbox_cut(a.scopes())? == 0);
    a.local.edit(Core, "key", Some("was never committed"));
    assert!(matches!(a.sync().await, Err(Fault::Status(507))));
    assert!(a.local.pending.is_none() && a.local.outbox_cut(a.scopes())? > 0);
    Ok(())
}

#[tokio::test]
async fn throttled_upload_resumes_after_restart_without_rechecking_prefix() -> Result<()> {
    let (root, dav, mut a) = setup().await?;
    for i in 0..5 {
        a.local
            .edit(History, &i.to_string(), Some(&"x".repeat(600 * 1024)));
    }
    dav.server().throttle_after = Some(2);
    assert!(matches!(a.sync().await, Err(Fault::Status(429))));
    let intent = a.local.pending.as_ref().unwrap();
    assert_eq!(intent.uploaded.len(), 2);
    assert_eq!(intent.files.len(), 5);
    let mut legacy = serde_json::to_value(intent).unwrap();
    legacy.as_object_mut().unwrap().remove("uploaded");
    assert!(serde_json::from_value::<Intent>(legacy)
        .unwrap()
        .uploaded
        .is_empty());
    let remaining: Vec<_> = intent
        .files
        .iter()
        .skip(2)
        .map(|(path, _)| ("CREATE", path.clone()))
        .chain([("PUT", a.address().tip.clone())])
        .collect();
    dav.calls();
    dav.server().throttle_after = None;
    a = attach(&root, &dav, 1, a.local)?;
    a.sync().await?;
    assert_eq!(dav.calls(), remaining);
    assert!(a.local.pending.is_none());
    Ok(())
}

#[tokio::test]
async fn competing_genesis_can_join_only_after_root_authenticates_winner() -> Result<()> {
    let root = RecoveryRoot::generate()?;
    let dav = Dav::default();
    let mut a = attach(&root, &dav, 1, Memory::default())?;
    let mut b = attach(&root, &dav, 2, Memory::default())?;
    a.local.edit(Core, "a", Some("first"));
    b.local.edit(Core, "b", Some("second"));
    let result = tokio::join!(a.create(&root), b.create(&root));
    let (winner, loser) = match result {
        (Ok(()), Err(Fault::Busy)) => (&mut a, &mut b),
        (Err(Fault::Busy), Ok(())) => (&mut b, &mut a),
        _ => panic!("expected one genesis commit"),
    };
    assert!(loser.local.pending.is_some() && loser.local.anchor.is_none());
    winner.local.edit(Core, "c", Some("later"));
    winner.sync().await?;
    assert!(loser
        .recover(&RecoveryRoot::generate()?, None)
        .await
        .is_err());
    assert!(loser.local.pending.is_some());
    loser.recover(&root, None).await?;
    assert_eq!(loser.local.working.len(), 3);
    assert!(loser.local.outbox_cut(loser.scopes())? > 0);
    loser.sync().await?;
    winner.sync().await?;
    assert!(winner.local.working == loser.local.working);
    Ok(())
}
