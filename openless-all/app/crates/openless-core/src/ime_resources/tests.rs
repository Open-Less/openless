use super::*;

#[test]
fn native_rime_main_resources_singleflight_generation_and_pressure_leases() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RETIRED_1: AtomicUsize = AtomicUsize::new(0);
    static RETIRED_2: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn retire(generation: u64) {
        match generation {
            9001 => {
                RETIRED_1.fetch_add(1, Ordering::SeqCst);
            }
            9002 => {
                RETIRED_2.fetch_add(1, Ordering::SeqCst);
            }
            _ => panic!("unexpected generation"),
        }
    }
    let registry = Arc::new(ResourceRegistry::default());
    let sessions: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let registry = registry.clone();
                scope.spawn(move || native_rime_generation(&registry, 9001, 8192, retire).unwrap())
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(sessions
        .iter()
        .all(|owner| Arc::ptr_eq(owner, &sessions[0])));
    assert!(sessions[0].bytes(0, 1).is_none()); // never fabricate a Rust view of native memory
    let next = native_rime_generation(&registry, 9002, 16384, retire).unwrap();
    assert_ne!(sessions[0].key(), next.key());
    assert_eq!(registry.trim(MemorySignal::Critical).deferred_bytes, 24576);
    assert_eq!(RETIRED_1.load(Ordering::SeqCst), 0);
    drop(sessions);
    assert_eq!(RETIRED_1.load(Ordering::SeqCst), 1);
    assert_eq!(RETIRED_2.load(Ordering::SeqCst), 0);
    drop(next);
    assert_eq!(RETIRED_2.load(Ordering::SeqCst), 1);
    assert!(native_rime_generation(&registry, 0, 100, retire).is_err());
    assert!(native_rime_generation(&registry, 3, 0, retire).is_err());
}
#[test]
fn native_rime_idle_pressure_requests_retirement_without_claiming_unmap() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static RETIRED: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn retire(_: u64) {
        RETIRED.fetch_add(1, Ordering::SeqCst);
    }
    let registry = ResourceRegistry::default();
    drop(native_rime_generation(&registry, 77, 4096, retire).unwrap());
    let report = registry.trim(MemorySignal::Hidden);
    assert_eq!(report.native_retirement_bytes, 4096);
    assert_eq!(report.unmapped_bytes, 0);
    assert_eq!(report.cache_freed_bytes, 0);
    assert_eq!(RETIRED.load(Ordering::SeqCst), 1);
    registry.trim(MemorySignal::Critical);
    assert_eq!(RETIRED.load(Ordering::SeqCst), 1);
}

#[test]
fn portable_asset_owner_singleflight_pressure_and_old_generation_lifetime() {
    let registry = ResourceRegistry::default();
    let k = key("dictionary");
    let a = registry
        .load(k.clone(), None, || {
            Ok(ResourceOwner {
                mapping: ResourceStorage::Owned(Box::from(&b"real dictionary bytes"[..])),
                key: k.clone(),
            })
        })
        .unwrap();
    let b = registry
        .load(k.clone(), None, || panic!("must share actual owner"))
        .unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(
        registry.trim(MemorySignal::Critical).deferred_bytes,
        a.len()
    );
    let c = registry
        .load(k, None, || panic!("referenced owner must not be reloaded"))
        .unwrap();
    assert!(Arc::ptr_eq(&a, &c));
    let mut next = key("dictionary");
    next.content_hash = "new revision".into();
    let n = registry
        .load(next.clone(), None, || {
            Ok(ResourceOwner {
                mapping: ResourceStorage::Owned(Box::from(&b"new bytes"[..])),
                key: next,
            })
        })
        .unwrap();
    assert_eq!(a.bytes(0, 4), Some(&b"real"[..]));
    drop(a);
    drop(b);
    drop(c);
    drop(n);
    let report = registry.trim(MemorySignal::Background);
    assert_eq!(report.deferred_bytes, 0);
    assert!(report.cache_freed_bytes > 0);
    assert_eq!(report.unmapped_bytes, 0); // heap release is never advertised as unmap/PSS
}
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Barrier,
};
struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("ime-mmap-{}", uuid::Uuid::new_v4()));
        std::fs::write(&p, b"TESTsynthetic-owned-data").unwrap();
        Self(p)
    }
    fn owner(&self, key: ResourceKey) -> Result<ResourceOwner, String> {
        let f = File::open(&self.0).unwrap();
        // SAFETY: private synthetic fixture, never mutated while any mapping exists.
        unsafe {
            ResourceOwner::map_installed(&f, key, 24, |header| {
                if header.starts_with(b"TEST") {
                    Ok(())
                } else {
                    Err("bad format".into())
                }
            })
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn key(kind: &str) -> ResourceKey {
    ResourceKey {
        kind: kind.into(),
        locale: "synthetic".into(),
        content_hash: "test-only-not-production-hash".into(),
        format_version: 1,
    }
}
#[test]
fn mapping_fd_close_bounds_and_parser_validation() {
    let fixture = Fixture::new();
    let owner = fixture.owner(key("dictionary")).unwrap();
    assert_eq!(owner.bytes(0, 4), Some(b"TEST".as_slice()));
    assert_eq!(owner.bytes(usize::MAX, 2), None);
    assert_eq!(owner.bytes(24, 1), None);
    let f = File::open(&fixture.0).unwrap();
    // SAFETY: immutable synthetic file exclusively managed by this test.
    assert!(unsafe { ResourceOwner::map_installed(&f, key("model"), 25, |_| Ok(())) }.is_err());
    assert!(unsafe {
        ResourceOwner::map_installed(&f, key("model"), 24, |_| Err("header".into()))
    }
    .is_err());
}
#[test]
fn concurrent_single_flight_shared_owner_and_trim_deferred() {
    let r = ResourceRegistry::default();
    let fixture = Fixture::new();
    let calls = AtomicUsize::new(0);
    let gate = Barrier::new(16);
    let owners = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..16)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    r.load(key("model"), None, || {
                        calls.fetch_add(1, Ordering::SeqCst);
                        fixture.owner(key("model"))
                    })
                    .unwrap()
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(owners.iter().all(|o| Arc::ptr_eq(o, &owners[0])));
    let weak = Arc::downgrade(&owners[0]);
    let report = r.trim(MemorySignal::Critical);
    assert_eq!((report.unmapped_bytes, report.deferred_bytes), (0, 24));
    let again = r
        .load(key("model"), None, || panic!("must reuse live owner"))
        .unwrap();
    assert!(Arc::ptr_eq(&again, &owners[0]));
    drop(again);
    drop(owners);
    assert!(weak.upgrade().is_none());
}
#[test]
fn trim_during_load_never_starts_second_loader_or_publishes_optional() {
    let r = ResourceRegistry::default();
    let fixture = Fixture::new();
    let ticket = r.optional_ticket(true, 200, false, true).unwrap();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let r = &r;
        let fixture = &fixture;
        let job = scope.spawn(move || {
            r.load(key("model"), Some(ticket), || {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                fixture.owner(key("model"))
            })
        });
        started_rx.recv().unwrap();
        assert_eq!(r.trim(MemorySignal::Critical).in_flight_loads, 1);
        let waiter = scope.spawn(|| r.load(key("model"), None, || panic!("duplicate load")));
        release_tx.send(()).unwrap();
        assert!(job.join().unwrap().is_err());
        assert!(waiter.join().unwrap().is_err());
    });
    assert!(r.load(key("model"), Some(ticket), || panic!()).is_err());
}
#[test]
fn canceled_optional_flight_can_retry_in_new_epoch_without_trim() {
    let r = ResourceRegistry::default();
    let f = Fixture::new();
    let ticket = r.optional_ticket(true, 200, false, true).unwrap();
    assert!(r
        .load(key("model"), Some(ticket), || {
            r.invalidate_optional();
            // Resume admission while the old flight is still Loading; trim cannot evict it.
            r.trim(MemorySignal::VisibleIdle);
            f.owner(key("model"))
        })
        .is_err());
    // No trim after completion: a cached Failed state would poison this fresh ticket.
    let fresh = r.optional_ticket(true, 200, false, true).unwrap();
    let owner = r
        .load(key("model"), Some(fresh), || f.owner(key("model")))
        .unwrap();
    assert_eq!(owner.bytes(0, 4), Some(b"TEST".as_slice()));
    assert!(r
        .load(key("model"), Some(ticket), || panic!("old ticket"))
        .is_err());
}
#[test]
fn delayed_loading_admission_and_lifecycle_tiers() {
    let r = ResourceRegistry::default();
    let f = Fixture::new();
    for args in [
        (false, 200, false, true),
        (true, 199, false, true),
        (true, 200, true, true),
        (true, 200, false, false),
    ] {
        assert!(r.optional_ticket(args.0, args.1, args.2, args.3).is_none());
    }
    let ticket = r.optional_ticket(true, 200, false, true).unwrap();
    r.invalidate_optional();
    assert!(r
        .load(key("model"), Some(ticket), || panic!(
            "stale task must not start"
        ))
        .is_err());
    let dict = r
        .load(key("dictionary"), None, || f.owner(key("dictionary")))
        .unwrap();
    let model = r
        .load(key("model"), None, || f.owner(key("model")))
        .unwrap();
    let dw = Arc::downgrade(&dict);
    let mw = Arc::downgrade(&model);
    drop(dict);
    drop(model);
    assert_eq!(r.trim(MemorySignal::Hidden).unmapped_bytes, 24);
    assert!(dw.upgrade().is_some());
    assert!(mw.upgrade().is_none());
    r.invalidate_optional();
    assert!(r.optional_ticket(true, 200, false, true).is_none());
    assert_eq!(r.trim(MemorySignal::Background).unmapped_bytes, 24);
    assert!(dw.upgrade().is_none());
    r.trim(MemorySignal::VisibleIdle);
    assert!(r.optional_ticket(true, 200, false, true).is_some());
    assert!(memory_signal_json("123").contains("invalid_memory_signal"));
}
#[test]
fn failed_and_panicking_loads_wake_waiters_and_can_retry_after_trim() {
    let r = ResourceRegistry::default();
    let f = Fixture::new();
    assert!(r
        .load(key("model"), None, || panic!("synthetic fault"))
        .is_err());
    assert!(r
        .load(key("model"), None, || panic!("cached failure"))
        .is_err());
    r.trim(MemorySignal::Moderate);
    assert!(r.load(key("model"), None, || f.owner(key("model"))).is_ok());
}
#[test]
fn shared_cache_interface_reclaims_real_buffers_and_reports_bytes() {
    let r = ResourceRegistry::default();
    assert!(r.cache_insert(CacheClass::Glyph, 1, vec![0; 1024]));
    assert_eq!(r.cache_get(CacheClass::Glyph, 1).unwrap().len(), 1024);
    assert_eq!(r.trim(MemorySignal::Moderate).cache_freed_bytes, 1024);
    assert!(r.cache_get(CacheClass::Glyph, 1).is_none());
    assert!(!r.cache_insert(CacheClass::Glyph, 2, vec![0; 1024]));
    r.trim(MemorySignal::VisibleIdle);
    assert!(r.cache_insert(CacheClass::Glyph, 2, vec![0; 1024]));
}
#[test]
fn key_mismatch_and_registry_metadata_are_bounded() {
    let r = ResourceRegistry::default();
    let f = Fixture::new();
    assert!(r
        .load(key("wanted"), None, || f.owner(key("wrong")))
        .is_err());
    for i in 1..128 {
        let mut k = key("model");
        k.locale = i.to_string();
        assert!(r
            .load(k, None, || Err("synthetic parse failure".into()))
            .is_err());
    }
    assert_eq!(
        r.load(key("overflow"), None, || panic!("must not start"))
            .err()
            .unwrap(),
        "resource registry full"
    );
    r.trim(MemorySignal::Critical);
    assert!(r.load(key("model"), None, || f.owner(key("model"))).is_ok());
}
#[test]
fn old_and_new_generations_are_independent_and_in_use_owner_survives_stopping() {
    let r = ResourceRegistry::default();
    let f = Fixture::new();
    let old = r
        .load(key("dictionary"), None, || f.owner(key("dictionary")))
        .unwrap();
    let mut new_key = key("dictionary");
    new_key.content_hash = "new-generation".into();
    let new = r.load(new_key.clone(), None, || f.owner(new_key)).unwrap();
    assert!(!Arc::ptr_eq(&old, &new));
    assert_eq!(r.trim(MemorySignal::ExtensionStopping).deferred_bytes, 48);
    assert_eq!(old.bytes(0, 4), new.bytes(0, 4));
}
