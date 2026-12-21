# Building OpenLess

The repository root contains [the build CLI](../scripts/cicd/cli.mjs). Use `./build` on macOS or Linux and `build.cmd` on Windows. See [architecture](../docs/architecture.md) for the module map and [CI and releases](../docs/development/cicd-and-releasing.md) for packaging.

## Desktop development

The desktop clients share [one GPUI interface](desktop/ui/src/) and [OpenLess Core](app/crates/openless-core/). The native binaries load the same settings, history, vocabulary, models and style packs as the Beta hosts. Cargo compiles shared locale and configuration data with [the native catalog compiler](desktop/ui/build.rs). The desktop renderer and capsule run in the same process. Node.js 22+ (24 recommended) runs the repository build CLI.

Use Rust 1.99 or newer. Run commands from the repository root on a matching host.

| Host | Toolchain | Local check |
| --- | --- | --- |
| macOS | Xcode command line tools, Swift, macOS 14 or newer | `./build check macos` |
| Windows | Visual Studio C++ build tools, Windows SDK, x64 and x86 MSVC tools, PowerShell and Python 3 | `.\build.cmd check windows` |
| Linux | System libraries in [the Linux setup action](../.github/actions/setup-linux-deps/action.yml), Vulkan driver, CMake, Fcitx5 development packages | `./build check linux --no-package` |

### Run locally

For day-to-day testing, build only the native GPUI binary on the current host. This skips the frontend bundle, Tauri CLI, installers, signing, notices, IME DLLs and smoke checks. Cargo reuses the persistent `openless-all/desktop/target` (or `desktop/linux/target`) incremental cache, so only changed crates rebuild.

```sh
# macOS, Windows (build.cmd), or Linux — builds the host app in debug mode
./build local

# Build and launch with an isolated local identity (app data stays separate from an installed build)
./build local --run

# Optimized local build without ThinLTO
./build local --mode fast

# iOS Simulator app (macOS with Xcode; persistent DerivedData, no IPA)
./build local ios
```

`./build local` embeds the `com.openless.app.local` / `OpenLess Local` identity on macOS and Windows (and `top.openless.linux.local` on Linux) so local testing does not overwrite installed settings, credentials or TCC grants. Set both `OPENLESS_BUNDLE_ID` and `OPENLESS_APP_DIR_NAME` yourself to override it. On Linux, set `OPENLESS_DATA_DIR` to point runtime data at another directory. `--mode release` builds an optimized binary in the same target cache; use the package commands below when you need a DMG, installer, DEB/RPM or IPA.

### Manual cargo run

The equivalent manual launch, if you want to set the environment yourself:

```sh
# macOS
cd openless-all/desktop
OPENLESS_BUNDLE_ID=com.openless.app.local \
OPENLESS_APP_DIR_NAME="OpenLess Local" \
MACOSX_DEPLOYMENT_TARGET=14.0 cargo run --locked --bin openless
```

```powershell
# Windows, in Developer PowerShell
Set-Location openless-all\desktop
$env:OPENLESS_BUNDLE_ID = 'com.openless.app.local'
$env:OPENLESS_APP_DIR_NAME = 'OpenLess Local'
cargo run --locked --bin openless
```

```sh
# Linux
cd openless-all/desktop/linux
OPENLESS_DATA_DIR="$(mktemp -d)" cargo run --locked --bin openless
```

macOS and Windows embed the identity when compiling. Set both overrides together. Linux uses its own Cargo workspace for the PipeWire and PulseAudio version of CPAL. Its [launcher](linux/scripts/openless) also supports `--headless` and `ctl`. See the [Linux CLI guide](../docs/linux-cli-and-fallbacks.md) for data directories and installation options.

### Verify a change

Start with the affected workflow in the running client. For changes to the capsule, check recording, cancellation, text insertion and focus in the destination app. Check native text input and keyboard navigation at all three scale settings. Confirm that saved changes survive restart.

```sh
./build check capsule
./build version check
./build impact --base WORKTREE
```

The desktop checks build the actual binary. Use `./build check frontend` for changes to the Android and HarmonyOS web frontend. [The CI workflow](../.github/workflows/ci.yml) supports `platform=desktop` for all three native clients and the shared capsule library.

## Packages

Use Node.js 22+ (24 recommended) and npm. The macOS and Windows build installs the packaging CLI from [the installer lockfile](desktop/packaging/package-lock.json) when needed. The desktop process contains its own renderer. The packaging tools supply the platform bundle, installer resources and signing metadata.

Run the matching package command on each host. For every active platform at once without local toolchains, dispatch the cloud build: `./build all --cloud` (use `--wait --download ./artifacts` to collect outputs).

```sh
./build macos --mode fast --smoke
./build windows --mode fast --smoke
./build linux
```

- macOS builds for the host architecture. The default output is under `openless-all/desktop/target/release/bundle/`. The app and DMG use ad hoc signing when no Developer ID identity is supplied. Building leaves the installed application alone by default.
- Windows packages the GPUI executable and x86 and x64 TSF libraries. The NSIS installer and eligible stable MSI packages are under `openless-all/desktop/target/release/bundle/` for MSVC. Run the installer smoke check in a disposable Windows environment.
- Linux produces DEB and RPM packages. The desktop edition includes the Fcitx5 addon. The CLI edition shares the backend, configuration format and commands.

### Linux local speech recognition

The Linux GPUI client and headless daemon support Sherpa-ONNX CPU inference on x86-64 and AArch64. Preparing the engine or activating a Sherpa model installs pinned, SHA-256-verified Sherpa-ONNX 1.13.8 and ONNX Runtime libraries on demand. Startup does not download or link those libraries, and there is no CUDA, Candle, whisper.cpp, or Tauri dependency. Whisper models in the Sherpa catalog use ONNX; Foundry and Apple/MLX engines remain platform-specific.

In the UI, use **Local models** and add a **Sherpa-ONNX** ASR channel in Traditional mode. In a headless daemon, the same command arguments and results are available through `openless ctl config call`, for example:

```bash
printf '{}\n' | openless ctl config call sherpa_onnx_asr_catalog
printf '{}\n' | openless ctl config call sherpa_engine_prepare
```

Build `openless-linux-runtime` with `--no-default-features` to omit native local inference and the X11 clipboard adapter, or enable `x11-clipboard` separately.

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

The native SwiftUI/UIKit app, keyboard extension, and Rust `CoreHost` live under [`openless-all/ios/`](ios/). Build an unsigned device `.ipa` locally (requires macOS with Xcode) via `./build ios`, or dispatch on GitHub Actions via `./build ios --cloud`. See [docs/design/ios-ui-architecture-redesign.md](../docs/design/ios-ui-architecture-redesign.md), [ios/KEYBOARD.md](ios/KEYBOARD.md), and [ios/MATERIALS.md](ios/MATERIALS.md) for entry points, keyboard notes, and external materials.

## Third-Party Components

OpenLess adapts components from **Rare UI** (GitHub Activity, Password Input, Toast, AI Prompt Box / Streaming Response; Copyright (c) 2026 Swami Malode, MIT + Commons Clause + Attribution). Full attribution and license files are documented in [`docs/ATTRIBUTION.md`](../docs/ATTRIBUTION.md) and visible in-app under **Settings → About & updates → Component credits**.

## Local build outputs

These build outputs are intentionally untracked:

- `app/node_modules/`
- `app/dist/`
- `app/target/`
- `desktop/target/`
- `desktop/linux/target/`
- `desktop/packaging/node_modules/`
- `app/src-tauri/target/`
- `app/src-tauri/gen/`
- `.DS_Store`
