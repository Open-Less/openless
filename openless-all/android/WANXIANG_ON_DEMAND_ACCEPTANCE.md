# Android Wanxiang on-demand model (PR #1513)

## Implementation

- Keyboard settings and input-scheme settings expose a Simplified Chinese / English / Japanese model card: optional/offline explanation, official URL, pinned SHA-256, live byte/percentage progress, cancellation, retry, removal, and bundled upstream license/notices.
- `WanxiangModelDownload` owns one process-wide operation, independent of the Activity lifecycle. Network/disk work stays off the UI thread. Interrupted `.part` files are discarded after process death.
- `WanxiangModelStore` streams into a same-directory temporary file, checks size and SHA-256, flushes/fsyncs, and atomically renames. Unverified/truncated bytes never reach Rime.
- The canonical model is user data in `files/wanxiang-model-v1`, outside the replaceable bundled asset tree. Verified legacy data-directory models are adopted before an asset reset. Atomic symlinks expose the model to the selected Rime shared directory without consuming another ~384 MB. Corrupt/missing models are not exposed; corrupt files remain removable from the card.
- Install/delete runs on the Rime maintenance queue, removes obsolete snapshot links, reloads the engine and invalidates sessions. Native `reload_model` destroys sessions and finalizes/reinitializes Rime to release Octagram's cached memory mapping; schema-only redeployment would retain deleted model space. The live decoder now observes session generations, including safe close after a reload. A failed model application attempts model removal and base-decoder recovery.
- Android packaging rejects `.gram` in either generated or checked-in assets, even if a stage was previously built with `--wanxiang`. Only small license texts are bundled.

## Upstream verification

Official source (RIME-LMDG was renamed to rime-wanxiang-data):

`https://github.com/amzxyz/rime-wanxiang-data/releases/download/LTS/wanxiang-lts-zh-hans.gram`

The moving LTS release had changed from the old repository hash. The GitHub release API's asset digest and an independently downloaded file agreed at validation time:

- Size: **383,928,364 bytes**
- SHA-256: **9dee9f9135e46dd953cfd4d233d566d839f2447738503d6047211b2313ef8bf6**

`ime-assets.py` and Android use that same fixed digest. Later upstream replacements fail closed until the pin is intentionally reviewed and updated. License texts retain the existing commit/hash pins.

## Validation

- Android `:app:testDebugUnitTest`: **976 tests, 912 passed, 64 skipped, zero failures/errors**. Includes 12 model-store/state-machine tests and a Robolectric card test covering all three languages and download/failure/retry/install/delete controls; the existing settings test now checks the on-demand card.
- `python3 scripts/tests/test-ime-assets.py`: **9 passed**, including Android/source-pin consistency, initialization synchronization, packaging rejection, license integrity and native cache-release checks.
- `:app:compileDebugKotlin`, `:app:compileReleaseKotlin`, `:app:assembleDebug`, `:app:assembleDebugAndroidTest`: passed. Debug/release compilation was serialized with a 2560 MB Gradle heap after an initial parallel compile exhausted the default heap. An additional real-device test exposed SELinux's prohibition on app-created hard links; staging uses symlinks instead, and deletion tests explicitly check dangling-link cleanup.
- arm64 JNI/Rime rebuilt successfully with `build-mobile-rime.py android --abi arm64-v8a`; the APK uses the updated bridge, real native libraries and precompiled Rime assets.
- APK ZIP verified: **no `.gram` entries**, upstream model licenses present. APK size **94,034,430 bytes** (~89.7 MiB), SHA-256 **32d798449feb1703420069dd4e1c302697b521e3b24c94215faa291945d58f57**; signature and 16 KB ZIP alignment verified.
- Direct `adb -s 192.168.1.24:5555 install -r <build-output>/app-debug.apk`: **Success**. An initial signing mismatch was resolved by rebuilding with the existing `/data-win/openless-cache/android-user` debug key, not by uninstalling or resetting app data. The instrumentation APK was installed with the same key.
- Device `modelReloadRecreatesLiveSessionsAndKeepsBaseInputAvailable`: **passed**; two engine reloads and immediate `nihao` → `你好` decoding in the same decoder instance.
- Real `wanxiangOfficialDownloadInstallDecodeDelete` on `192.168.1.24:5555`: **passed**. The phone fetched all 383,928,364 bytes from the official HTTPS Release, verified and installed the model, decoded `nihao` → `你好`, deleted the model, reloaded Rime and decoded `你好` again without the model. Together with the reload test: **OK (2 tests)** in 86.609 seconds. No existing user model was removed (the test skips when one is already installed).

The APK remains the branch's explicit **local debug acceptance** build (debug key; native host distribution readiness remains false), not a production release package. Build artifacts/logs remain under `/data-win/openless-cache/agent/scratch/wanxiang-ondemand-validation/`. No APK was copied into `/data/`; `CARGO_TARGET_DIR` was not overridden; AOCI was not run.
