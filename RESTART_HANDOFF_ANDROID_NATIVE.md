# Android native migration — reboot handoff

Saved: 2026-11-28 19:40 Asia/Shanghai. User plans to reboot approximately 19:47. **Do not reboot/install/grant permissions on their behalf.**

## Resume here

- Worktree: `/opt/openless-harmony/.agents/worktrees/android-native-main-ui`
- Branch: `android-native-main-ui`. Source checkpoint is a local commit after `2f137469`; inspect `git log -4 --oneline`.
- Persisted objective: `goal-cdae1907-4f55-43c3-bd4a-d03a6a7646a3`, paused/disarmed at revision22 for this reboot. Resume only after a direct human request to continue. The migration is **not complete**.
- No beta push, merge, replacement APK, device installation, permissions, default-IME changes or user-data cleanup.
- `readyForDistribution=false` remains mandatory. Main-app capture capability is implemented; overlay-wide distribution readiness is still false. Do not turn it on merely because compilation/tests pass.

## Committed history before this checkpoint

- `0e5e59e5`: Core reservation observer before context/engine preparation; existing API delegates through it.
- `a30d2d70`: identity-bound microphone foreground service.
- `1d69b5cb`: capture registry and cloud/Omni/arm64 Sherpa adapters.
- `1636fbdf`: exact unopened/resource-release outcomes and bounded recorder attempts.
- `2790df19`: CaptureHost, native gateway and one provider/model dependency graph.
- `9c95f388`: native main recording card, explicit runtime permission, real levels/results.
- `2f137469`: native IME producer, target revocation, request/Core-session acknowledgements and old-Application JNI fallback.

## Current checkpoint changes

1. Shared OverlayService has a native-Application-only producer branch and `OverlayProducerBinding`; legacy Application without the owner keeps its JNI/FGS path. Exact service/root/request/CoreID ownership, early STOP, pending CANCEL, foreign session mirrors, real attach/detach and lifecycle revocation are separated. Native recording=false never demotes the independent microphone service.
2. `NativeProducerCaptureRouter` isolates IME and overlay request spaces. The admitted producer implementation is generalized by source. Overlay stop options preserve absent raw/translation/quickNote rather than silently substituting false. Unsupported style/voice-edit returns a failed command without ending the owned capture.
3. Native strict captured insertion uses a non-exported receiver in `:accessibility`, opaque UUID tokens, and a bounded/expiring table in that process. Service instance/process changes invalidate tokens. Captured caret insertion preserves original prefix/suffix; selected ranges use existing exact replacement. Actual editable/type/password/package/window/focus/value/selection/generation are checked before writing. No clipboard/Shizuku fallback or latest-focus recapture.
4. Rust insertion adapter is installed in host_graph. Only a registry-origin OVERLAY can set insert_text=true; MAIN and IME remain false. TokenLease RAII finalization was added by the insertion child immediately before this checkpoint. It uses captured runtime spawn_blocking, not synchronous UI-thread IPC; TTL is the last-resort fallback.
5. Core capsule mirrors now keep warming until `recordingReady` (real first PCM) and carry exact Core session identity. Native overlay capability remains false pending complete integration/remaining effects.
6. Legacy staging needs both shared files. `copy-android-scaffolding.mjs` now includes `OpenLessProducerCaptureBridge.kt` and `OverlayProducerBinding.kt`; rerun its fixture after reboot.

## Verification boundaries

Stable pre-checkpoint full suite:
- JVM/Robolectric: **47 suites / 387 tests / 0 failures/errors/skipped**.
- Host Rust: **122 unit +3 integration tests**; real Android aarch64 check/link passed.
- Legacy staging fixture passed for the shared IME seam.
- Actual native distribution metadata fixtures: **62 checks**, actual library still readiness=false.

This checkpoint:
- Parent targeted Gradle suite: **5 suites /41 tests /0 failures/errors/skipped** covering overlay ownership/service routing, strict insertion target table, producer router and existing native IME producer.
- Log: `/data-win/openless-cache/agent/scratch/native-overlay-insertion-first-tests.log`
- XML summary: `/data-win/openless-cache/agent/scratch/native-overlay-insertion-targeted-summary.json`
- Insertion child's isolated real Rust module: **9 tests pass** after RAII update. Log `/data-win/openless-cache/agent/scratch/native-target-insertion-tests/rust-test-raii.log`.
- Parent reboot Rust regression finished **exit0: 131 unit tests +3 integration tests PASS**, and actual Android aarch64 `cargo check --tests` PASS after the RAII update. Log `/data-win/openless-cache/agent/scratch/native-overlay-insertion-reboot-rust.log`; job `bash-202a039f03644b3d` was collected. The full combined JVM suite and final Android link after all newest insertion changes are still required. All root/child jobs relevant to this checkpoint have finished; no server or terminal was started for this feature.
- Early parent production compile failed on `NativeCapturedInsertion.kt` missing `clear` while child was still authoring; this was fixed before the 41-test parent PASS. Do not treat that stale log as current failure.

No phone microphone, recognition, provider request, actual external editor, clipboard, permission dialog or background/OEM behavior has been validated by these local tests.

## First steps after reboot

1. Confirm this directory/branch/commit and worktree status. There may be an untracked Android `.kotlin/` build cache: do not commit it and do not delete unrelated caches/user data.
2. Read the reboot Rust log and run full integrated Gradle unit tests, Cargo host tests, actual Android check/link and distribution fixtures against the final source. Review final diff, particularly strict accessibility branch and producer ownership.
3. Add any missing regression for optional overlay stop flags / direct producer source routing and maintain the no-resource/release/quarantine contract.
4. Finish overlay style switching, voice-edit and native settings/show-hide/preference transitions before enabling broad overlay readiness. Preserve current gesture meanings and foreign session mirrors. Do not claim full overlay functionality from source retention alone.
5. Complete native channel editing/activation/provider tests, model UI, styles, history paging/audio/export/reprocess, login/restore/update/file entry points.
6. Only once all retained Android functionality has migrated, remove the old Android Tauri/WebView/React build/resource chain (desktop Tauri untouched), switch CI, measure same-profile/ABI/assets APK sizes and create an independent PR. No direct beta push/merge.

## Collaborators and task board

- task54 `native-host-safety-review`: completed/frozen, shared OverlayService + helper +20 tests. No remaining jobs.
- task55 `native-target-insertion`: completed/frozen after RAII addition, isolated Rust9 pass. No remaining child jobs. Source hashes: `/data-win/openless-cache/agent/scratch/native-target-insertion-tests/source-sha256.json`.
- Earlier task51/52/53 and main recording tasks are completed/inactive. Do not wake obsolete audits merely to check their status.
- Old task16 “核对跨平台已添加渠道展示原则” was explicitly stopped/closed at user's request; its worker was already inactive. Do not resume it.

## Toolchain/cache

- JDK21: `/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2`
- Android SDK: `/data-win/openless-cache/mobile-rime/android-sdk` (platform directory `android-37.0`).
- NDK26b: SDK `android-ndk-r26b`.
- Gradle home: `/data-win/openless-cache/gradle`; build root `/data-win/openless-cache/agent/scratch/android-native-main-ui-parent-build`.
- Cargo home: `/data-win/openless-cache/cargo`; target `/data-win/openless-cache/agent/scratch/android-native-main-host-target`.
- Sherpa: `SHERPA_ONNX_LIB_DIR=/data-win/openless-cache/android-target/sherpa-onnx-prebuilt/jniLibs/arm64-v8a`, pinned1.13.8. Official archive/libraries were hash checked earlier; receipt `/data-win/openless-cache/agent/scratch/android-native-sherpa-link-input-receipt.json`.
- Put large artifacts/logs on mechanical `/data-win/openless-cache/agent/scratch`, not SSD or tmpfs. No cache/model/user-data cleanup.

## Data/collaboration constraints

Keep package `com.openless.app`, Core `filesDir/OpenLess` and its `cache/`, v2 encrypted credential AAD/Keystore aliases, model paths/catalog/licenses and Rime. Never copy uncommitted IME/compact tooling from `/opt/openless-spare`. Original `/opt/openless-harmony` AOCI dirty files were not approved; AOCI service points there, not this worktree. No governance writes/unqualified whole-system claim.

Harmony clipboard P1 frozen commit `1cfde870bd53848856b6613c87e43e38e3b74942` was independently reviewed, not integrated; later geometry/gesture commits are not covered. PR1276 comment7235832348 records review, device window reply7235497215. No HDC authority carries into this session.
