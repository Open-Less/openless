# Native IME platform protocol and integration status

> Status — Core implements `Command::QueryNativeCandidates` (`query_native_candidates` in JSON). Android JNI and Harmony Rust actor JSON/live transports can statically route the command through the shared Core dispatcher. Tracked platform callers and production decoder resources have not been shown to complete that integration. Platform execution and physical-device validation remain unverified.

## Implemented Core boundary

The authoritative wire definitions are Rust `Envelope`, `Command` and `Response` in `app/crates/openless-core/src/ime_host_bridge.rs`, together with `ime_transaction`. The native engine's internal `Reply` is defined in `app/crates/openless-core/src/ime_native.rs:71` and is distinct from the wire `Response`. `QueryNativeCandidates { scope, revision }` uses the current transaction composition and checks its scope and candidate revision before querying. The controller calls `NativeImeEngine::query_ranked` and publishes the result through the transaction. The command is synchronous and uses the existing transaction protocol.

The test `native_query_protocol_uses_ranked_engine_and_rejects_stale_revision` in `ime_host_bridge/tests.rs` exercises ranked native candidates and stale-revision rejection for Android and Harmony platform variants with fixture packs and a simulated host. This provides basic Core coverage. It does not establish execution through Android JNI or Harmony N-API on a platform.

## Transport and platform evidence

| Layer | Static evidence | Remaining verification |
|---|---|---|
| Android Rust/JNI | `android/rust/src/ime_actor.rs` exposes actor JSON dispatch and delegates live calls to shared Core | Tracked `android/kotlin/OpenLessNative.kt` and its controller call chain must actually invoke native query and install validated resources |
| Harmony Rust | `harmony/rust/src/ime_actor.rs` exposes actor JSON dispatch and a live-call C ABI | N-API bridge exports and ETS callers must connect this route end to end |
| Harmony application | Tracked `harmony/entry/src/main/ets/inputmethod/InputSession.ets` uses Rime requests | Native query production invocation and resource validation remain unproven |

Generic transport dispatch makes the command statically reachable without requiring a new command-specific transport format. That evidence alone does not establish a production mobile decoder. Generated Android controller files and build outputs cannot substitute for the tracked caller chain. The C ABI `openless_ime_validate_json` validates JSON and supplies no evidence of candidate execution. iOS is outside the current Core transaction integration scope.

## Synchronous query and safe commit

1. Admit the current editor through the existing verified-target path, retaining its scope, editor identity, document state and selection.
2. Refresh the transaction composition, then send `query_native_candidates` with its current scope and candidate revision. Reject stale scope or revision even when execution is synchronous.
3. Display the published snapshot and select by its stable candidate identity and revision. Preserve Core Unicode scalar ranges and explicitly convert platform UTF-16 offsets at the boundary.
4. Obtain the existing write grant and claim it against the current verified editor state before writing. Perform the authorized host write once, then send `AckHostWrite` with the actual outcome. Query success or candidate publication alone gives no permission to write.
5. Revoke stale work after editor, selection, composition or resource changes. Synchronous query must preserve the existing admission, claim, write and acknowledgement gates.

## Resource and validation limits

`HostBridge::load_lexicon_assets` has an optional OLX1 native-pack loading path. Missing optional packs can leave the native engine without those assets. Empty-asset startup or a raw/literal candidate proves no production non-raw decoding capability. Fixture packs prove only the behavior under test. Production acceptance requires packaged resources, validated installation and activation, and a non-raw query through the actual platform caller.

Keep four evidence levels separate in reports — static runtime transport reachability, simulated-host tests, execution through the actual platform bridge and controller, and physical-device validation with production resources. This documentation update checks source evidence only and runs no builds or platform tests. Rime remains the documented mobile decoding path until the tracked integration and resource evidence establish the native replacement.
