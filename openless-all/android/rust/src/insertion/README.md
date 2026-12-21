# Android Captured Text Insertion (`src/insertion/`)

Strict single-shot captured-target text inserter wired via `host_graph.rs` -> JNI `com.openless.app.mainui.capture.NativeCapturedInsertion` -> non-exported `NativeCapturedInsertionReceiver` in `:accessibility` process.

- **Automated enforcement**: 9 Rust tests (`src/insertion/tests.rs`), 15 Kotlin tests (`NativeCapturedInsertionTest.kt`), and manifest isolation (`exported="false"`, `:accessibility`, zero `<intent-filter>`) in `openless-all/app/scripts/repo-docs-and-boundaries-contract.test.mjs`.
- **Non-code caveats**: Cross-process Android Accessibility focus checks are inherently non-atomic across IPC hops, and JVM string buffers cannot be deterministically zeroed in memory.
