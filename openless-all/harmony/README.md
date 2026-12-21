# OpenLess HarmonyOS Platform Code

[English](README.md) | [简体中文](README.zh.md)

HarmonyOS is preserved as an isolated native platform (`openless.hm.com`) pending future native ArkUI main-app integration. The canonical preservation, SDK, ABI, signing, installation, upgrade, and re-integration guide lives in [Future Platforms Guide](../../docs/development/future-platforms.md).

## Source Map

| Path | Responsibility |
| --- | --- |
| [`AppScope/app.json5`](AppScope/app.json5) and [`build-profile.json5`](build-profile.json5) | Bundle identity (`openless.hm.com`), HarmonyOS SDK targets (`5.0.0(12)` .. `6.0.0(20)`), and `versionName`/`versionCode` synced from root [`version.json`](../../version.json) |
| [`entry/src/main/ets/inputmethod/`](entry/src/main/ets/inputmethod/) and [`entry/src/main/ets/pages/InputMethodPanel.ets`](entry/src/main/ets/pages/InputMethodPanel.ets) | Native ArkUI `OpenLessInputMethod` (`InputMethodExtensionAbility`), Rime client, voice dictation client, clipboard history, layout manager, and symbol gestures |
| [`entry/src/main/ets/HarmonyApi.ets`](entry/src/main/ets/HarmonyApi.ets), [`CredentialVault.ets`](entry/src/main/ets/CredentialVault.ets), [`VoiceConfiguration.ets`](entry/src/main/ets/VoiceConfiguration.ets), [`entryability/EntryAbility.ets`](entry/src/main/ets/entryability/EntryAbility.ets), [`pages/Index.ets`](entry/src/main/ets/pages/Index.ets) | Native AssetStoreKit credential vault, cross-sandbox voice config sync, SIWC background delay, audio capture, and `EntryAbility` ArkWeb main host (`$rawfile('web/index.html')` + `OpenLessHarmonyApi` proxy) |
| [`entry/src/main/cpp/`](entry/src/main/cpp/) | N-API C++ bridge (`libopenless_harmony.so`) linking `libopenless_harmony_host.so` and `openless_rime_engine` (`CMakeLists.txt` + `bridge.cpp`) |
| [`rust/`](rust/) | Native HarmonyOS Rust host (`openless-harmony-host` / `libopenless_harmony_host.so`, `aarch64-unknown-linux-ohos`) |
| [`scripts/`](scripts/) | SDK preparation, ArkWeb dist validation (`harmony-web-dist.py`), signing validation/signing, isolated staging/packaging (`build-harmony-backend.sh`, `build-harmony-frontend.sh`, `package-harmony-hap.sh`), fail-closed verification (`verify-harmony-hap.sh`), and fixture regression suite (`test-harmony-packaging.py`) |
| [`../../platforms/mobile-ime`](../../platforms/mobile-ime/README.md) | Shared `librime` C++ engine and dictionary build inputs (built via [`scripts/mobile/build-mobile-rime.py`](../../scripts/mobile/build-mobile-rime.py)) |

## Main UI Input Contract (`OPENLESS_HARMONY_WEB_DIST`)

Until native ArkUI replaces [`entry/src/main/ets/pages/Index.ets`](entry/src/main/ets/pages/Index.ets), `EntryAbility` loads `$rawfile('web/index.html')` and exposes `window.OpenLessHarmonyApi` to the main UI while all native capabilities (`AssetStoreKit`, `VoiceConfiguration`, audio capture, SIWC, and ArkUI `OpenLessInputMethod` + Rime) run natively.

- HarmonyOS packaging scripts **do not** invoke `openless-all/app/package.json` or read `openless-all/app/src`, and **never** synthesize a placeholder status page.
- Packaging **fails closed** unless you pass a verified, standalone HarmonyOS ArkWeb build output via `OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist`.
- Required contents of `OPENLESS_HARMONY_WEB_DIST` (checked before staging and re-checked inside the packaged HAP/App Pack by [`scripts/harmony-web-dist.py`](scripts/harmony-web-dist.py)):
  - Non-empty UTF-8 `index.html` containing mount container `id="root"`, with relative asset paths only (built with `--base=./`, no root-absolute `/...` paths, no remote URLs, no `<link rel="modulepreload">`, no escaping symlinks or `..` traversal).
  - Every referenced `<script src>` and `<link rel="stylesheet|preload" href>` exists locally and is non-empty.
  - At least one non-empty executable local application JS bundle (beyond `startup.js`) built as an ArkWeb-compatible single-bundle IIFE referencing `OpenLessHarmonyApi`.
  - No startup probe markers (`[OpenLess System Probe]`, `__test_*_roundtrip`) for `test`/`release` channels or `buildMode=release`.
- **How to supply a verified standalone bundle**: produce or retrieve a pre-verified HarmonyOS ArkWeb bundle built independently (with relative base `./`, IIFE format, `inlineDynamicImports`, `cssCodeSplit: false`, `modulePreload: false`), verify its directory with `python3 openless-all/harmony/scripts/harmony-web-dist.py validate-dist /abs/path/to/dist --forbid-probes`, and pass `OPENLESS_HARMONY_WEB_DIST=/abs/path/to/dist` (never mutated by packaging).

## Verification and Packaging

HarmonyOS is intentionally isolated from the default four-platform build (`macOS`, `Windows`, `Linux`, `iOS`). Without the HarmonyOS SDK, `aarch64-unknown-linux-ohos` Rust target, JDK, valid signing material, and a verified `OPENLESS_HARMONY_WEB_DIST`, scripts **cannot** produce an installable device package.

- **Host-only tests** (no HarmonyOS SDK or JDK required):
  ```bash
  cargo test --locked -p openless-harmony-host
  python3 openless-all/harmony/scripts/test-harmony-packaging.py
  ```
- **Packaging with a verified standalone web dist** (requires HarmonyOS Command Line Tools, `aarch64-unknown-linux-ohos` Rust target, JDK for signed channels, and explicit env overrides until HarmonyOS shell defaults are updated):
  ```bash
  bash openless-all/harmony/scripts/prepare-harmony-sdk.sh

  # Unsigned verification build only (NOT directly installable on HarmonyOS devices):
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=none \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh

  # Signed local-device sideload HAP (debug buildMode, debug profile with device UDID):
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=debug \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/debug-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh

  # Signed AppGallery beta / production HAP + App Pack (.app) (release buildMode, probes forbidden):
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=release \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/release-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh
  ```

`rust/` temporarily references `openless-all/app/crates/openless-core` and `openless-all/app/hosts/` pending workspace relocation. All runs stage inside a unique temporary directory, stamp `versionName`/`versionCode` only in staging without modifying tracked repo files or `OPENLESS_HARMONY_WEB_DIST`, verify identity/version/native ELFs/Rime/ArkWeb/probes/signatures before atomic targeted delivery, and isolate outputs under `$OPENLESS_HARMONY_OUTPUT/<channel>/<versionName>-<versionCode>/` without deleting unrelated files.

See [Future Platforms Guide](../../docs/development/future-platforms.md) for SDK checksums, channel build/signing rules (`none` / `debug` / `test` / `release`), `hdc`/`bm` installation, AppGallery `.app` requirements, and lossless upgrade guarantees.
