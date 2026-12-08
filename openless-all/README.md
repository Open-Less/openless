# OpenLess All-Platform Build Guide

[English](README.md) | [简体中文](README.zh.md)

This directory contains the cross-platform OpenLess source tree. Start with the [documentation index](../docs/index.md) and [architecture & data-flow guide](../docs/architecture.md) to orient yourself before building. Official user and setup documentation lives at <https://openless.top/en/docs/>.

## Repository Layout

| Path | Role |
| --- | --- |
| `app/crates/openless-core` | Framework-independent shared Rust core (dictation engine, ASR/LLM/Multimodal/DeepSeek-suite pipelines, style packs, dictionary, cloud sync, backend contract `2.0.0`). |
| `app/crates/micyou-dsp`, `app/crates/micyou-infer` | Audio DSP preprocessing and inference crates. |
| `app/crates/openless-capsule`, `macos/native-capsule`, `windows/native-capsule` | Shared recording capsule state and standalone desktop helpers. |
| `app/src` | Shared React + TypeScript frontend for Tauri desktop/Android and HarmonyOS ArkWeb. |
| `macos/src-tauri`, `windows/src-tauri` | Standalone macOS and Windows Tauri hosts and native adapters. |
| `app/src-tauri` | Android Tauri shell and native adapters. |
| `app/ask-window` | Standalone Ask Anything desktop window assets and bridge. |
| `linux/host`, `linux/qt`, `linux/web` | Native Linux Rust host, Qt6 WebEngine frontend (with `linux/gtk` fallback), and `linux/fcitx5-plugin`. |
| `android` | Android host packaging, manifest merges, and native glue. |
| `harmony` | HarmonyOS ArkTS + ArkWeb host and `harmony/rust` Node-API bridge. |
| `app/mobile-ime` | Shared native input-method core for Android and HarmonyOS. |
| `windows/ime` | Windows TSF/IME integration scripts and helpers. |
| `windows/nsis`, `windows/wix`, `windows/scripts` | Windows installer assets and build/acceptance tools. |
| `macos/dmg`, `macos/scripts`, `macos/*.plist` | macOS installer layout, build/acceptance tools, and application permissions. |
| `linux/fcitx5-plugin` | Fcitx5 addon used by the Linux host for text insertion. |
| `ios/` | Native Swift iPhone app, Chinese/English keyboard extension, recording widget, and `CoreHost` Rust bridge. |

> **No Git submodules required:** Patched crates under `app/vendor/` (`cpal`, `tauri-runtime-wry`) are vendored directly in the repository, so a fresh clone is ready to build.

## Unified One-Command Build (`./build`)

From the repository root, `./build` (or `.\build` on Windows) runs the same build, verification, and version-sync logic locally and in GitHub Actions:

```bash
./build macos                       # Build & ad-hoc sign macOS DMG (strips quarantine xattr)
.\build windows --smoke             # Build Windows TSF IME + NSIS/MSI + installer smoke check
./build android                     # Init scaffolding, merge manifests & build Android aarch64 APK
./build ios                         # Bootstrap/reuse Rime & Core, validate & package unsigned IPA
./build harmony                     # Verify HarmonyOS SDK, audit IPC & build unsigned HAP
./build linux                       # Build Linux Qt6 host + Fcitx5 addon & verify .deb/.rpm
./build macos --cloud --ref beta    # Trigger fast cloud build on GitHub Actions
./scripts/bump-version.sh 2.0.4     # Sync VERSION + all 5 manifest/lockfile locations
```

See [`docs/development/cicd-and-releasing.md`](../docs/development/cicd-and-releasing.md) for CI/CD workflows, caching, and release distribution.

## Prerequisites & Quick Start (Desktop Tauri)

- **Node.js**: 22+
- **Rust**: 1.99+ (`rust-version = "1.99"` across workspace crates)
- **Platform Tauri prerequisites**: Xcode Command Line Tools on macOS; Visual Studio Build Tools + Windows SDK (or MinGW) on Windows.

Install the shared frontend dependencies from the repository root:

```bash
npm --prefix openless-all/app ci
```

Start the matching desktop host from its platform directory. Build the separate `native-capsule` helper before running the host in debug mode.

**macOS** (from the repository root):

```bash
cd openless-all/macos
TAURI_ENV_DEBUG=true bash scripts/bundle-native-capsule.sh
../app/node_modules/.bin/tauri dev
```

**Windows** (from the repository root in PowerShell):

```powershell
cd openless-all/windows
cargo build --locked --manifest-path native-capsule/Cargo.toml
..\app\node_modules\.bin\tauri.cmd dev
```

After launch, dictate a short sentence into an empty input field to confirm both transcription and cursor insertion work before making changes.

Common verification checks:

```bash
cd openless-all/app
npm test
npm run build
cargo test --locked -p openless-core
```

## Shared backend and Linux host

The root Rust workspace (`openless-all/app/Cargo.toml`) covers `openless-core`, `micyou-dsp`, `micyou-infer`, `openless-capsule`, `linux/host`, `linux/web`, and `harmony/rust`, excluding `src-tauri` so core and Linux checks run independently without Tauri.

`openless-linux-host` and `openless-linux-web` talk to `openless-core` in-process, serving the Qt6 WebEngine frontend (`linux/qt`) with GTK (`linux/gtk`) and CLI fallbacks. Text insertion uses Fcitx5 (`linux/fcitx5-plugin`) and multi-protocol fallbacks (see [docs/linux-cli-and-fallbacks.md](../docs/linux-cli-and-fallbacks.md)).

Run tests and local packaging on Linux:

```bash
cd openless-all/app
cargo test --locked -p openless-linux-host
OPENLESS_LINUX_VERSION="$(node -p "require('./package.json').version.split('+')[0]")-$(cat ../linux/host/package-revision)" bash ../linux/scripts/package-linux-qt.sh
bash ../linux/scripts/verify-linux-host-packages.sh
```

> Local scripts still produce verified `.deb` / `.rpm` packages and the Fcitx5 addon (AppImage is retired).

### Linux local speech recognition

The Linux web host and headless daemon enable Sherpa-ONNX CPU inference by default on x86-64 and AArch64. Preparing the engine or activating a Sherpa model installs pinned, SHA-256-verified Sherpa-ONNX 1.13.8 and ONNX Runtime libraries on demand. Startup does not download or link those libraries, and there is no CUDA, Candle, whisper.cpp, or Tauri dependency. Whisper models in the Sherpa catalog use ONNX; Foundry and Apple/MLX engines remain platform-specific.

In the UI, use **Local Models** and add a **Sherpa-ONNX** ASR channel in Traditional mode. In a headless daemon, the same command arguments and results are available through `openless ctl config call`, for example:

```bash
printf '{}\n' | openless ctl config call sherpa_onnx_asr_catalog
printf '{}\n' | openless ctl config call sherpa_engine_prepare
```

Build `openless-linux-web` with `--no-default-features` to omit native local inference and the X11 clipboard adapter, or enable `x11-clipboard` separately.

## macOS Build

Use the repository build script rather than invoking `tauri build` directly:

```bash
cd openless-all/app
INSTALL=0 ./../macos/scripts/build-mac.sh
```

Generated macOS outputs:

- `openless-all/macos/src-tauri/target/release/bundle/macos/OpenLess.app`
- `openless-all/macos/src-tauri/target/release/bundle/dmg/OpenLess_<version>_aarch64.dmg` (Apple Silicon) or `OpenLess_<version>_x64.dmg` (Intel)

To build and install locally during development, run `./../macos/scripts/build-mac.sh` without `INSTALL=0`. Local macOS builds fall back to ad-hoc signing when Apple signing credentials are absent.

## Windows Build

Run the preflight script first so missing MSVC, Windows SDK, or MinGW components fail with actionable guidance:

```powershell
cd openless-all/app
powershell -ExecutionPolicy Bypass -File .\..\windows\scripts\windows-preflight.ps1
```

### MSVC Route (Recommended)

Install Visual Studio Build Tools with `Microsoft.VisualStudio.Workload.VCTools`, MSVC v143 x64/x86 build tools, and a Windows 10/11 SDK providing `kernel32.lib`. From Developer PowerShell (or after calling `vcvars64.bat`):

```powershell
cd openless-all/app
powershell -ExecutionPolicy Bypass -File .\..\windows\scripts\windows-package-msvc.ps1
```

### GNU / MinGW Route

When MSVC/Windows SDK is unavailable, use the GNU helper script (the space-free `openless-all` path avoids MinGW quoting issues):

```powershell
cd openless-all/app
scoop install rustup mingw
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup target add x86_64-pc-windows-gnu
powershell -ExecutionPolicy Bypass -File .\..\windows\scripts\windows-preflight.ps1 -Toolchain gnu
powershell -ExecutionPolicy Bypass -File .\..\windows\scripts\windows-build-gnu.ps1
```

Generated GNU artifacts:

- `%TEMP%\openless-windows-gnu\app\src-tauri\target\x86_64-pc-windows-gnu\release\openless.exe`
- `%TEMP%\openless-windows-gnu\app\src-tauri\target\x86_64-pc-windows-gnu\release\bundle\msi\OpenLess_*_x64_en-US.msi`
- `%TEMP%\openless-windows-gnu\app\src-tauri\target\x86_64-pc-windows-gnu\release\bundle\nsis\OpenLess_*_x64-setup.exe`

### Hotkey Injection Gate & Runtime Notes

Before/after Windows hotkey changes without a physical keyboard regression, run the dry-run injection gate:

```powershell
cd openless-all/app
powershell -ExecutionPolicy Bypass -File .\..\windows\scripts\windows-hotkey-injection-smoke.ps1 -ExePath .\.artifacts\windows-gnu\dev\openless.exe
```

- Windows does not require macOS Accessibility permission; inspect listener health under **Settings → Permissions → Global hotkey**.
- Microphone permission is verified by opening a short-lived input stream rather than querying device formats alone.
- `Ctrl+V` insertion is reported as a clipboard fallback unless insertion is confirmed.

## Android Build

See [`android/README.md`](android/README.md#build-and-verification) for Android SDK/NDK versions, generated Tauri Android scaffolding, APK builds across ABIs (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`), and device verification.

## HarmonyOS Build

Requirements: HarmonyOS Command Line Tools (`../harmony/scripts/prepare-harmony-sdk.sh` fetches the pinned archive with SHA-256 verification), Python 3, Node.js 22+, and `rustup target add aarch64-unknown-linux-ohos`.

```bash
cd openless-all/app
bash ../harmony/scripts/build-harmony-frontend.sh
```

Unsigned HAP output is placed under `${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/openless-project/entry/build/default/outputs/default/`. The packaging script stages deliverables in `app/target/harmony-packages/`.

## iOS Build

The legacy iOS host and keyboard implementation under `ios/` has been cleared for a clean-slate rewrite. See [docs/design/ios-ui-architecture-redesign.md](../docs/design/ios-ui-architecture-redesign.md), [ios/KEYBOARD.md](ios/KEYBOARD.md), and [ios/MATERIALS.md](ios/MATERIALS.md) for the rewrite architecture, keyboard specification, and external materials list.

## Third-Party Components & Fonts

OpenLess adapts components from **Rare UI** (GitHub Activity, Password Input, Toast, AI Prompt Box / Streaming Response; Copyright (c) 2026 Swami Malode, MIT + Commons Clause + Attribution) and bundles **Open Runde** fonts (SIL Open Font License 1.1). Full attribution and license files are documented in [`docs/ATTRIBUTION.md`](../docs/ATTRIBUTION.md) and visible in-app under **Settings → About and updates → Component credits**.

## Ignored Local Output

These build outputs are intentionally untracked:

- `app/node_modules/`
- `app/dist/`
- `app/target/`
- `macos/src-tauri/target/`
- `windows/src-tauri/target/`
- `app/src-tauri/target/`
- `app/src-tauri/gen/`
- `.DS_Store`
