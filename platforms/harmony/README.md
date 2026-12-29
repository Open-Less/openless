# OpenLess HarmonyOS Platform Code

[English](README.md) | [简体中文](README.zh.md)

Supply a verified standalone ArkWeb bundle. See [building and upgrading](../../docs/development/future-platforms.md#harmonyos) and [bundle validation](scripts/harmony-web-dist.py).

## Verification and Packaging

HarmonyOS is intentionally isolated from the default four-platform build (`macOS`, `Windows`, `Linux`, `iOS`). Without the HarmonyOS SDK, `aarch64-unknown-linux-ohos` Rust target, JDK, valid signing material, and a verified `OPENLESS_HARMONY_WEB_DIST`, scripts **cannot** produce an installable device package.

- **Host-only tests** (no HarmonyOS SDK or JDK required):
  ```bash
  cargo test --locked -p openless-harmony-host
  python3 platforms/harmony/scripts/test-harmony-packaging.py
  ```
- **Packaging with a verified standalone web dist** (requires HarmonyOS Command Line Tools, `aarch64-unknown-linux-ohos` Rust target, JDK for signed channels, and explicit env overrides until HarmonyOS shell defaults are updated):
  ```bash
  bash platforms/harmony/scripts/prepare-harmony-sdk.sh

  # Unsigned verification build only (NOT directly installable on HarmonyOS devices):
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=none \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash platforms/harmony/scripts/package-harmony-hap.sh

  # Signed local-device sideload HAP (debug buildMode, debug profile with device UDID):
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=debug \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/debug-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash platforms/harmony/scripts/package-harmony-hap.sh

  # Signed AppGallery beta / production HAP + App Pack (.app) (release buildMode, probes forbidden):
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=release \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/release-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash platforms/harmony/scripts/package-harmony-hap.sh
  ```
