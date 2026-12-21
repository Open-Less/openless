# Android Capture Lease State Machine (`src/capture_lease/`)

Pure Rust admission and quarantine state machine wired via `capture_host.rs` (zero JNI or OS side effects; all 21 invariants enforced in `src/capture_lease/tests.rs` and `tests/capture_reservation.rs`).

## Trust Boundary Caveats (Non-Code)

- The Kotlin/JNI host is responsible for supplying truthful OS evidence (`MicrophoneCaptureService` promotion receipts and foreground activity state) and driving timeout ticks.
- Irreversible capture quarantine on an unconfirmed `AudioRecord.release` persists for the entire process lifetime and clears only on process restart.
- References: [Android foreground service types](https://developer.android.com/develop/background-work/services/fgs/service-types).
