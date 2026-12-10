//! Wave 3 systems-hardening verification & reproducible storage/memory benchmarks.
//!
//! Covers:
//! 1. `HistoryStore` CRC32-framed WAL O(1) appends, O(1) `contains`/`read_entry`,
//!    O(limit) cursor pagination (`list_page`), and 10,000-row scaling benchmark.
//! 2. Crash recovery with a torn/corrupted WAL tail AND clean subsequent appends
//!    (truncating the torn tail before appending new frames).
//! 3. Stale WAL detection & ignore when `history.json` is replaced externally.
//! 4. Loading large local `history.json` snapshots (>15 MiB) without bricking.
//! 5. `DictionaryStore` & `CorrectionRuleStore` `FileStamp`-cached steady-state reads
//!    and automatic invalidation on external file replacement.
//! 6. `CapturedPcm` 30-minute hard memory cap, 2-byte s16le alignment, and zero-copy `take()`.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use openless_core::correction::CorrectionRuleStore;
use openless_core::history::HistoryStore;
use openless_core::ports::{AudioConsumer, CapturedPcm, MAX_CAPTURED_PCM_BYTES};
use openless_core::types::{DictationSession, HistoryInsertStatus, HistorySource, PolishMode};
use openless_core::vocabulary::DictionaryStore;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "openless-wave3-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn quick_note_session(index: usize, body: &str) -> DictationSession {
    DictationSession {
        id: format!("qn-{index:06}"),
        created_at: format!("2026-12-10T10:{:02}:{:02}Z", (index / 60) % 60, index % 60),
        source: HistorySource::QuickNote,
        raw_transcript: body.to_string(),
        asr_transcript: None,
        final_text: body.to_string(),
        mode: PolishMode::Light,
        style_pack_id: None,
        translation_active: false,
        polish_source: None,
        app_bundle_id: Some("com.openless.test".into()),
        app_name: Some("OpenLessTest".into()),
        insert_status: HistoryInsertStatus::Inserted,
        error_code: None,
        duration_ms: Some(1200),
        dictionary_entry_count: None,
        has_audio_recording: None,
        asr_provider: Some("local".into()),
        asr_model: Some("whisper".into()),
        llm_provider: None,
        llm_model: None,
        pipeline_mode: None,
        asr_ms: Some(120),
        polish_ms: None,
        references: Vec::new(),
    }
}

#[test]
fn history_store_wal_o1_append_lookup_pagination_and_10k_benchmark() {
    let dir = TempDir::new("history-10k");
    let history_path = dir.0.join("history.json");
    let wal_path = dir.0.join("history.json.wal");

    // Seed a 10,000-row snapshot (newest-first on disk, matching canonical format).
    let base_count = 10_000usize;
    let seed: Vec<DictationSession> = (0..base_count)
        .rev()
        .map(|i| quick_note_session(i, "Benchmark dictation transcript payload"))
        .collect();
    let seed_bytes = serde_json::to_vec(&seed).expect("serialize 10k seed");
    fs::write(&history_path, &seed_bytes).expect("write 10k seed");

    let store = HistoryStore::at_path(history_path.clone());

    // Cold load + first O(50) page read.
    let first_page = store.list_page(None, 50).expect("first page");
    assert_eq!(first_page.total_count, base_count);
    assert_eq!(first_page.items.len(), 50);
    assert_eq!(first_page.items[0].id, "qn-009999");
    assert!(first_page.has_more);
    assert_eq!(first_page.next_cursor.as_deref(), Some("qn-009950"));

    // Benchmark 100 WAL appends onto the 10,000-row store (O(1) WAL frame per append).
    let append_count = 100usize;
    let t_append = Instant::now();
    for i in 0..append_count {
        store
            .append_with_retention(
                quick_note_session(base_count + i, "Incremental WAL entry"),
                0,
                None,
            )
            .expect("wal append");
    }
    let append_elapsed = t_append.elapsed();
    assert!(
        wal_path.exists(),
        "expected WAL sidecar to absorb incremental appends on a 10k-row store"
    );

    // Benchmark 1,000 O(1) lookups via id_index.
    let t_lookup = Instant::now();
    for i in 0..1_000usize {
        let id = format!("qn-{:06}", i * 10);
        assert!(store.contains(&id).expect("contains"));
        let entry = store.read_entry(&id).expect("read_entry").expect("present");
        assert_eq!(entry.id, id);
    }
    let lookup_elapsed = t_lookup.elapsed();

    // Benchmark 100 O(50) cursor page reads.
    let t_page = Instant::now();
    let mut cursor: Option<String> = None;
    let mut walked = 0usize;
    let mut seen = HashSet::new();
    for _ in 0..100 {
        let page = store
            .list_page(cursor.as_deref(), 50)
            .expect("cursor list_page");
        for item in &page.items {
            assert!(seen.insert(item.id.clone()), "duplicate page item {}", item.id);
        }
        walked += page.items.len();
        cursor = page.next_cursor;
        if !page.has_more {
            break;
        }
    }
    let page_elapsed = t_page.elapsed();
    assert_eq!(walked, 5_000);

    eprintln!(
        "[WAVE3-BENCH] history_10k: 100_wal_appends={:?} ({:.2}ms/op) 1000_lookups={:?} 100_pages_50={:?}",
        append_elapsed,
        append_elapsed.as_secs_f64() * 1000.0 / append_count as f64,
        lookup_elapsed,
        page_elapsed,
    );

    assert!(
        lookup_elapsed.as_millis() < 2_000,
        "1,000 indexed lookups should complete far under 2s, took {:?}",
        lookup_elapsed
    );
    assert!(
        page_elapsed.as_millis() < 2_000,
        "100 O(50) page slices should complete far under 2s, took {:?}",
        page_elapsed
    );

    // Fresh restart replays snapshot + WAL accurately.
    let reopened = HistoryStore::at_path(history_path.clone());
    let head = reopened.list_page(None, 5).expect("reopened head");
    assert_eq!(head.total_count, base_count + append_count);
    assert_eq!(head.items[0].id, format!("qn-{:06}", base_count + append_count - 1));

    // Explicit compaction folds WAL into history.json and removes WAL file.
    reopened.compact().expect("compact");
    assert!(!wal_path.exists(), "WAL should be removed after compaction");
    let after_compact = HistoryStore::at_path(history_path);
    let head_after = after_compact.list_page(None, 5).expect("after compact head");
    assert_eq!(head_after.total_count, base_count + append_count);
    assert_eq!(head_after.items[0].id, head.items[0].id);
}

#[test]
fn history_store_recovers_from_torn_wal_tail_and_appends_cleanly_after_crash() {
    let dir = TempDir::new("history-torn-wal");
    let history_path = dir.0.join("history.json");
    let wal_path = dir.0.join("history.json.wal");

    // Seed 40 rows (> SMALL_EAGER_SNAPSHOT_ROWS=32) so subsequent appends use the WAL.
    let seed: Vec<DictationSession> = (0..40)
        .rev()
        .map(|i| quick_note_session(i, "seed"))
        .collect();
    fs::write(&history_path, serde_json::to_vec(&seed).unwrap()).unwrap();

    let store1 = HistoryStore::at_path(history_path.clone());
    for i in 40..45 {
        store1
            .append_with_retention(quick_note_session(i, "pre-crash"), 0, None)
            .expect("pre-crash append");
    }
    assert!(wal_path.exists());

    // Simulate power loss mid-frame: append a truncated / garbage tail to the WAL.
    {
        let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
        wal.write_all(b"OP\x80\x00\x00\x00\xde\xad\xbe\xef{\"partial\":true")
            .unwrap();
        wal.sync_all().unwrap();
    }

    // Restart #1: all 45 committed rows must survive; torn tail ignored cleanly.
    let store2 = HistoryStore::at_path(history_path.clone());
    assert_eq!(store2.list().expect("list after crash").len(), 45);
    assert!(store2.contains("qn-000044").unwrap());

    // Append 3 new rows after crash recovery: must repair/truncate the torn tail first!
    for i in 45..48 {
        store2
            .append_with_retention(quick_note_session(i, "post-crash"), 0, None)
            .expect("post-crash append");
    }

    // Restart #2: all 48 rows (40 seed + 5 pre-crash + 3 post-crash) must survive!
    let store3 = HistoryStore::at_path(history_path);
    let rows = store3.list().expect("list after second restart");
    assert_eq!(rows.len(), 48);
    assert_eq!(rows[0].id, "qn-000047");
    assert_eq!(rows[2].id, "qn-000045");
    assert_eq!(rows[3].id, "qn-000044");
}

#[test]
fn history_store_ignores_stale_wal_after_external_snapshot_replacement() {
    let dir = TempDir::new("history-stale-wal");
    let history_path = dir.0.join("history.json");
    let wal_path = dir.0.join("history.json.wal");

    let seed: Vec<DictationSession> = (0..40)
        .rev()
        .map(|i| quick_note_session(i, "seed"))
        .collect();
    fs::write(&history_path, serde_json::to_vec(&seed).unwrap()).unwrap();

    let store1 = HistoryStore::at_path(history_path.clone());
    store1
        .append_with_retention(quick_note_session(99, "wal-only-entry"), 0, None)
        .unwrap();
    assert!(wal_path.exists());

    // Externally replace history.json with a newer snapshot (e.g. cloud restore / backup),
    // leaving the stale WAL behind on disk.
    let external_snapshot = vec![quick_note_session(777, "external-snapshot")];
    fs::write(&history_path, serde_json::to_vec(&external_snapshot).unwrap()).unwrap();

    let store2 = HistoryStore::at_path(history_path);
    let rows = store2.list().expect("load replaced snapshot");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "qn-000777");
    assert!(!store2.contains("qn-000099").unwrap());
}

#[test]
fn history_store_loads_large_snapshot_over_15_mib_without_bricking() {
    let dir = TempDir::new("history-over-15mib");
    let history_path = dir.0.join("history.json");

    // Build a ~16.5 MiB valid JSON snapshot (> old 15 MiB MAX_JSON_BYTES cliff).
    let long_text = "x".repeat(8_000);
    let rows: Vec<DictationSession> = (0..1_100)
        .rev()
        .map(|i| quick_note_session(i, &long_text))
        .collect();
    let json = serde_json::to_vec(&rows).unwrap();
    assert!(
        json.len() > 16 * 1024 * 1024,
        "expected snapshot > 16 MiB, got {} bytes",
        json.len()
    );
    fs::write(&history_path, &json).unwrap();

    let store = HistoryStore::at_path(history_path);
    let page = store.list_page(None, 20).expect("load >16 MiB snapshot");
    assert_eq!(page.total_count, 1_100);
    assert_eq!(page.items.len(), 20);
    assert_eq!(page.items[0].id, "qn-001099");
}

#[test]
fn dictionary_and_correction_stores_cache_reads_and_refresh_on_external_replace() {
    let dir = TempDir::new("vocab-corr-cache");
    let dict_path = dir.0.join("dictionary.json");
    let corr_path = dir.0.join("correction-rules.json");

    let dict = DictionaryStore::at_path(dict_path.clone());
    let corr = CorrectionRuleStore::at_path(corr_path.clone());

    for i in 0..100 {
        dict.add(format!("Term{i:03}"), None).expect("add vocab");
        corr.add(format!("typo{i:03}"), format!("fixed{i:03}"))
            .expect("add rule");
    }

    let t = Instant::now();
    for _ in 0..200 {
        assert_eq!(dict.list().expect("cached dict list").len(), 100);
        assert_eq!(corr.list().expect("cached corr list").len(), 100);
    }
    let cached_elapsed = t.elapsed();
    eprintln!(
        "[WAVE3-BENCH] cached_reads: 200x(dict_100+corr_100)={:?}",
        cached_elapsed
    );

    // Replace both files atomically via rename (changes inode + length) and verify cache refreshes.
    let dict_tmp = dir.0.join("dictionary.json.ext");
    fs::write(&dict_tmp, b"[]").unwrap();
    fs::rename(&dict_tmp, &dict_path).unwrap();

    let corr_tmp = dir.0.join("correction-rules.json.ext");
    fs::write(&corr_tmp, b"[]").unwrap();
    fs::rename(&corr_tmp, &corr_path).unwrap();

    assert!(dict.list().expect("refreshed dict list").is_empty());
    assert!(corr.list().expect("refreshed corr list").is_empty());
}

#[test]
fn captured_pcm_enforces_30_minute_cap_and_zero_copy_take() {
    let pcm = CapturedPcm::default();
    let chunk = vec![0x2Au8; 1024 * 1024]; // 1 MiB (even, 2-byte aligned)
    for _ in 0..60 {
        pcm.consume_pcm_chunk(&chunk);
    }
    assert!(pcm.was_truncated(), "exceeding 30 min PCM must mark truncated");
    let taken = pcm.take();
    assert_eq!(taken.len(), MAX_CAPTURED_PCM_BYTES);
    assert_eq!(taken.len() % 2, 0);
    assert!(pcm.snapshot().is_empty(), "take() must leave buffer empty");
}
