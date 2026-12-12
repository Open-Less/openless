# PR #1513 item C — native Android toolchain acceptance

## Scope and protected boundaries

Unified Android build/check/CI/release now use `android/app` + `android/rust`, not a generated Tauri project. APK signing is native Gradle signing; detached release signatures retain the shared minisign envelope. No Android frontend bundle is built, downloaded or packaged by Android jobs.

The diff does not modify `macos/`, `windows/`, `linux/`, `app/crates/openless-tauri-shared/`, or `app/vendor/tauri-runtime-wry/`. Desktop npm dependencies and lockfiles remain unchanged. Harmony is unchanged. No AOCI commands or asset updates were performed. The inherited `CARGO_TARGET_DIR` was not overridden. No APK was copied to `/data/` and no device/app data was changed.

## Local validation

| Check | Result |
| --- | --- |
| `node scripts/cicd/cli.mjs check frontend` | Frontend TypeScript/Vite build and all 127 discovered Frontend & Contracts test files passed |
| `node scripts/cicd/cli.mjs check android` | Passed against the native project only |
| Native Rust suite | 175 unit tests + 3 integration tests passed, zero failures |
| ARM64 and x86_64 JNI | `cargo check --locked --manifest-path android/rust/Cargo.toml --target ...` passed for both targets |
| Full native JVM/Robolectric suite | 990 tests reported: 924 passed, 66 skipped, zero failures/errors; no suite filtering |
| Instrumentation sources | `:app:compileDebugAndroidTestKotlin` passed |
| Compiled host metadata example | Reports schema 1, `repository-bootstrap`, `readyForDistribution=false` without starting a backend; CI output `native_distribution_ready=false` verified |
| Explicit local native debug APK | Fresh Rust/Rime/Sherpa staging and `:app:assembleDebug` passed; rebuilt after the final Kotlin cleanup |
| APK verification | Android v2 signature, ZIP alignment, CRC, ARM64-only native payload, real Rime precompiled data, no Web assets or removed WebView-recreation JNI export: passed |
| Rime asset regression | All 9 Python tests passed, including explicit native-stage restaging/removal of optional model data |
| IME adapter contracts | All 6 tests passed against native Gradle staging and JNI declarations |
| Workflow YAML, shell syntax, version synchronization, `git diff --check` | Passed |

The first frontend run caught stale discovery/impact assertions and 15 existing missing Japanese native copy entries. These were corrected; the final full suite passed. Gradle reports existing deprecations and Rust reports existing unused-code warnings, not test failures.

## APK and evidence

Local acceptance artifact (standard debug key; **not a production upgrade**):

```text
/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/OpenLess-native-ui-debug-acceptance-arm64-v8a-final.apk
bytes: 93229608
SHA-256: ca2b191787d38b7571b0c4887ca301dcb82fae89c46a9983a6640dc62f543a9d
```

Validation logs: `/data-win/openless-cache/agent/scratch/android-toolchain-C-logs/`.

## Production and connected-test gate — deliberately not bypassed

The real unified `node scripts/cicd/cli.mjs android --abi aarch64 --mode debug` entry was exercised through Rust release compilation, verified native dependency/Rime staging and the native Gradle ABI-split build. It correctly stops at `:app:verifyNativePayload`:

```text
Native host phase 'repository-bootstrap' is not readyForDistribution;
partial backend APK distribution is forbidden
```

The same rejection was independently verified with the real acceptance stage and ABI splits enabled, **without** the local-debug acknowledgement. This is not a successful production/release build. Host readiness and release keystore/minisign signing with production secrets are not certified by local debug acceptance.

CI explicitly reports/skips connected tests while compiled host readiness is false; JVM/Rust tests and instrumentation compilation still run. An explicit `--emulator` request while unready fails rather than bypassing the validator. No simulator/device instrumentation execution is claimed here. Production release and connected-test packaging remain gated on genuine backend readiness.

## Retirement inventory

- Old Android Tauri build/dev wrappers, generated-project scaffolding copier, all manifest mergers, Shizuku dependency patcher and generated-project release-signing script/tests.
- Legacy Kotlin Application/WebView warmup/JNI declarations, WebView state mirroring, Tauri data-dir environment lookup and Tauri runtime-exit callback.
- `app/src-tauri/src/android/`, mobile runtime/stubs/handler macro, Android-only ZIP bridge, Android Tauri config/mobile capability/duplicate Android icons and legacy manifest snippets.
- The unused native `nativeEnsureMainWebviewWindow` rejection endpoint and old Android npm entry points.
- The ignored local generated Android directory was removed; native checks/builds did not recreate it. Wrapper source receipts retain immutable historical provenance only, not an operative build dependency.

Pure desktop compatibility responses and artifact-signature decoding were retained outside the removed Android host directory. Native warmup/service demand locks, JNI context registration, foreground-service behavior and IME maintenance remain in place.
