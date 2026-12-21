# OpenLess HarmonyOS 平台代码

[English](README.md) | [简体中文](README.zh.md)

HarmonyOS 当前作为待接入原生平台（`openless.hm.com`）予以保全，并与四端默认构建（macOS / Windows / Linux / iOS）保持隔离，等待原生 ArkUI 主界面迁移完成。完整的 SDK、ABI、构建、签名、安装、无损升级与后续接入规范见 [未来平台保全与接入指南](../../docs/development/future-platforms.md)。

## 源码定位

| 路径 | 职责 |
| --- | --- |
| [`AppScope/app.json5`](AppScope/app.json5) 与 [`build-profile.json5`](build-profile.json5) | 包名标识（`openless.hm.com`）、HarmonyOS SDK 目标（`5.0.0(12)` .. `6.0.0(20)`）及从根目录 [`version.json`](../../version.json) 同步的 `versionName`/`versionCode` |
| [`entry/src/main/ets/inputmethod/`](entry/src/main/ets/inputmethod/) 与 [`entry/src/main/ets/pages/InputMethodPanel.ets`](entry/src/main/ets/pages/InputMethodPanel.ets) | 原生 ArkUI `OpenLessInputMethod`（`InputMethodExtensionAbility`）、Rime 客户端、语音听写客户端、剪贴板历史、布局管理与符号手势 |
| [`entry/src/main/ets/HarmonyApi.ets`](entry/src/main/ets/HarmonyApi.ets)、[`CredentialVault.ets`](entry/src/main/ets/CredentialVault.ets)、[`VoiceConfiguration.ets`](entry/src/main/ets/VoiceConfiguration.ets)、[`entryability/EntryAbility.ets`](entry/src/main/ets/entryability/EntryAbility.ets)、[`pages/Index.ets`](entry/src/main/ets/pages/Index.ets) | 原生 AssetStoreKit 凭据保险库、跨沙箱语音配置同步、SIWC 后台延迟、音频采集，以及 `EntryAbility` ArkWeb 主宿主（`$rawfile('web/index.html')` + `OpenLessHarmonyApi` 代理） |
| [`entry/src/main/cpp/`](entry/src/main/cpp/) | N-API C++ 桥接（`libopenless_harmony.so`），链接 `libopenless_harmony_host.so` 与 `openless_rime_engine` |
| [`rust/`](rust/) | 原生 HarmonyOS Rust 宿主（`openless-harmony-host` / `libopenless_harmony_host.so`，`aarch64-unknown-linux-ohos`） |
| [`scripts/`](scripts/) | SDK 准备、ArkWeb 产物校验（`harmony-web-dist.py`）、签名检查/签名、隔离暂存打包（`build-harmony-backend.sh`、`build-harmony-frontend.sh`、`package-harmony-hap.sh`）、fail-closed 校验（`verify-harmony-hap.sh`）与夹具回归测试（`test-harmony-packaging.py`） |
| [`../../platforms/mobile-ime`](../../platforms/mobile-ime/README.zh.md) | 共享 `librime` C++ 引擎与词库构建输入（由 [`scripts/mobile/build-mobile-rime.py`](../../scripts/mobile/build-mobile-rime.py) 构建） |

## 主界面输入契约（`OPENLESS_HARMONY_WEB_DIST`）

在原生 ArkUI 替代 [`entry/src/main/ets/pages/Index.ets`](entry/src/main/ets/pages/Index.ets) 之前，`EntryAbility` 加载 `$rawfile('web/index.html')` 并暴露 `window.OpenLessHarmonyApi`；所有原生能力（`AssetStoreKit`、`VoiceConfiguration`、音频采集、SIWC 与 ArkUI `OpenLessInputMethod` + Rime）均在原生侧运行。

- 打包脚本**不再**调用 `openless-all/app/package.json` 或读取 `openless-all/app/src`，且**禁止**生成伪成功的状态页替代品。
- 未通过 `OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist` 显式提供已校验的独立 ArkWeb 构建产物时，打包会直接失败退出（fail closed）。
- [`scripts/harmony-web-dist.py`](scripts/harmony-web-dist.py) 在暂存前及 `.hap`/`.app` 产物内复核：`index.html` 含 `id="root"`、全部资源为相对路径（禁止根绝对路径、远程 URL、`modulepreload`、越界符号链接或 `..`）、存在非空 IIFE 单包并引用 `OpenLessHarmonyApi`，且 `test`/`release` 通道与 `buildMode=release` 不得包含启动探针标记。

## 验证与打包

缺少 HarmonyOS SDK、`aarch64-unknown-linux-ohos` Rust target、JDK、有效签名材料及已校验的 `OPENLESS_HARMONY_WEB_DIST` 时，无法产出可安装设备包。

- **宿主侧测试**（无需 HarmonyOS SDK 或 JDK）：
  ```bash
  cargo test --locked -p openless-harmony-host
  python3 openless-all/harmony/scripts/test-harmony-packaging.py
  ```
- **使用已校验独立 Web 产物打包**（脚本默认路径更新前需显式传入以下环境变量覆盖）：
  ```bash
  bash openless-all/harmony/scripts/prepare-harmony-sdk.sh

  # 仅未签名校验构建（真机不可直接安装）：
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=none \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh

  # 调试真机侧载签名 HAP（debug buildMode，Profile 须含设备 UDID）：
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=debug \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/debug-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh

  # AppGallery 测试/正式签名 HAP + App Pack（.app）（release buildMode，禁止探针）：
  OPENLESS_HARMONY_CARGO_MANIFEST="$PWD/Cargo.toml" \
    OPENLESS_MOBILE_RIME_SCRIPT="$PWD/scripts/mobile/build-mobile-rime.py" \
    OPENLESS_MOBILE_IME_DIR="$PWD/platforms/mobile-ime" \
    OPENLESS_HARMONY_CHANNEL=release \
    OPENLESS_HARMONY_SIGNING_DIR=/abs/path/to/release-signing \
    OPENLESS_HARMONY_WEB_DIST=/abs/path/to/verified-web-dist \
    bash openless-all/harmony/scripts/package-harmony-hap.sh
  ```

`rust/` 暂引用 `openless-all/app/crates/openless-core` 与 `openless-all/app/hosts/`，待后续统一重定位。每次运行都在独立临时目录内暂存、仅在暂存副本写入 `versionName`/`versionCode`（不修改受跟踪文件或 `OPENLESS_HARMONY_WEB_DIST`），校验通过后原子交付到 `$OPENLESS_HARMONY_OUTPUT/<channel>/<versionName>-<versionCode>/`。

SDK 校验和、通道签名矩阵（`none` / `debug` / `test` / `release`）、`hdc`/`bm` 安装、AppGallery `.app` 要求与无损升级约束见 [未来平台保全与接入指南](../../docs/development/future-platforms.md)。
