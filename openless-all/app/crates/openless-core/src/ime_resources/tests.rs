use super::*;

fn key(kind: &str) -> ResourceKey {
    ResourceKey {
        kind: kind.into(),
        locale: "synthetic".into(),
        content_hash: "test-only-not-production-hash".into(),
        format_version: 1,
    }
}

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
