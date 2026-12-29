# OpenLess HarmonyOS 平台代码

[English](README.md) | [简体中文](README.zh.md)

构建需要已验证的独立 ArkWeb 产物。参见[构建与升级](../../docs/development/future-platforms.md#harmonyos)和[产物校验](scripts/harmony-web-dist.py)。

## 验证与打包

缺少 HarmonyOS SDK、`aarch64-unknown-linux-ohos` Rust target、JDK、有效签名材料及已校验的 `OPENLESS_HARMONY_WEB_DIST` 时，无法产出可安装设备包。

- **宿主侧测试**（无需 HarmonyOS SDK 或 JDK）：
  ```bash
  cargo test --locked -p openless-harmony-host
  python3 platforms/harmony/scripts/test-harmony-packaging.py
  ```
- **使用已校验独立 Web 产物打包**（脚本默认路径更新前需显式传入以下环境变量覆盖）：
  ```bash
  bash platforms/harmony/scripts/prepare-harmony-sdk.sh

  # 仅未签名校验构建（真机不可直接安装）：
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=none \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash platforms/harmony/scripts/package-harmony-hap.sh

  # 调试真机侧载签名 HAP（debug buildMode，Profile 须含设备 UDID）：
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=debug \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/debug-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash platforms/harmony/scripts/package-harmony-hap.sh

  # AppGallery 测试/正式签名 HAP + App Pack（.app）（release buildMode，禁止探针）：
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=release \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/release-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash platforms/harmony/scripts/package-harmony-hap.sh
  ```
