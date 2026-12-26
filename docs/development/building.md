# Building OpenLess

The repository root contains [the build CLI](../../scripts/cicd/cli.mjs). Use `./build` on macOS or Linux and `build.cmd` on Windows. See [architecture](../architecture.md) for the module map and [CI and releases](cicd-and-releasing.md) for packaging.

## Desktop development

The desktop clients share [one GPUI interface](../../crates/desktop-ui/src/) and [OpenLess Core](../../crates/core/). Rust crates use the unified root [`Cargo.toml`](../../Cargo.toml) and `Cargo.lock`; default builds require no private credentials, and `services/cloud-sync` and `services/marketplace` keep independent build boundaries. Shared product resources live in [`shared/`](../../shared/) (`assets`, `locales`, `contract`, `licenses`), vendored deps in [`vendor/`](../../vendor/) (`gpui`, `cpal`, `rime-stroke`, `foundry-local-sdk`, `sherpa-onnx-sys`), core/UI/shared crates in [`crates/`](../../crates/) (`core`, `adapters-desktop`, `capsule-core`, `ask-host`, `desktop-ui`, `desktop-audio`, `micyou-dsp`, `micyou-infer`, `remote-tls`, `sherpa-engine`, `xattr-compat`), shared host helpers in [`platforms/shared/`](../../platforms/shared/), and mobile Rime in [`platforms/mobile-ime/`](../../platforms/mobile-ime/). Cargo compiles locale and configuration catalogs via [the native catalog compiler](../../crates/desktop-ui/build.rs). Node.js 22+ (24 recommended) runs the repository build CLI.

Use Rust 1.99 or newer. Run commands from the repository root on a matching host.

| Host | Toolchain | Local check |
| --- | --- | --- |
| macOS | Xcode command line tools, Swift, macOS 14 or newer | `./build test macos` |
| Windows | Visual Studio C++ build tools, Windows SDK, x64 and x86 MSVC tools, PowerShell and Python 3 | `.\build.cmd test windows` |
| Linux | System libraries in [the Linux setup action](../../.github/actions/setup-linux-deps/action.yml), Vulkan driver, CMake, Fcitx5 development packages | `./build test linux` |

### Run locally

For day-to-day testing, build only the native GPUI binary on the current host. This skips the standalone installer packaging CLI, installers, signing, notices, IME DLLs and smoke checks. `./build` keeps per-platform Cargo caches at `apps/desktop/target` (or `apps/desktop/linux/target`) so only changed crates rebuild.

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

Local rebuildable caches are capped at **30 GiB** (see [local.mjs](../../scripts/cicd/lib/cache/local.mjs)). After a successful local build/check/test, the CLI automatically prunes least-recently-used cache entries when the total exceeds 30 GiB, preserving the cache just built. Use `./build cache local report` or `./build cache local prune` to inspect or prune manually; `--dry-run` skips cleanup, `--no-cache-cleanup` disables it for one command, and `--limit-gb`/`OPENLESS_LOCAL_CACHE_LIMIT_GB` override the limit. GitHub Actions caches have their own budget (`./build cache report|prune`).

### Manual cargo run

The equivalent manual launch, if you want to set the environment yourself:

```sh
# macOS
cd apps/desktop
OPENLESS_BUNDLE_ID=com.openless.app.local \
OPENLESS_APP_DIR_NAME="OpenLess Local" \
MACOSX_DEPLOYMENT_TARGET=14.0 cargo run --locked --bin openless
```

```powershell
# Windows, in Developer PowerShell
Set-Location apps\desktop
$env:OPENLESS_BUNDLE_ID = 'com.openless.app.local'
$env:OPENLESS_APP_DIR_NAME = 'OpenLess Local'
cargo run --locked --bin openless
```

```sh
# Linux
cd apps/desktop/linux
OPENLESS_DATA_DIR="$(mktemp -d)" cargo run --locked --bin openless
```

macOS and Windows embed the identity when compiling; set both overrides together. Manual `cargo run` writes to the root `target/` directory, whereas `./build` keeps per-platform caches. Linux uses the same unified root Cargo workspace (with PipeWire/PulseAudio support from [`vendor/cpal`](../../vendor/cpal/)). Its [launcher](../../platforms/linux/scripts/openless) also supports `--headless` and `ctl`. See the [Linux CLI guide](../linux-cli-and-fallbacks.md) for data directories and installation options.

### Verify a change

Start with the affected workflow in the running client. For changes to the capsule, check recording, cancellation, text insertion and focus in the destination app. Check native text input and keyboard navigation at all three scale settings. Confirm that saved changes survive restart.

```sh
./build check contracts
./build check arch --structural-only
./build check capsule
./build version check
./build impact --base WORKTREE
```

Use `./build check <area>` when you only want quality, unit, contract, or architecture checks. (`scripts/contracts/` holds the contract suite run by `./build check contracts`; `./build check arch [--structural-only]` is the architecture gate entry point.) Use a single-parameter platform test when you also want that platform's artifact folder:

```sh
./build test macos       # checks + DMG/updater bundle -> artifacts/macos/
./build test windows     # checks + NSIS/MSI/provenance -> artifacts/windows/
./build test linux       # checks + DEB/RPM/checksums -> artifacts/linux/
./build test ios         # checks + unsigned device IPA -> artifacts/ios/
./build test-macos       # shorthand for ./build test macos
```

The desktop checks build the actual binary and package outputs land in `artifacts/<platform>/`. [The CI workflow](../../.github/workflows/ci.yml) supports `platform=desktop` for all three native clients and the shared capsule library.

## Packages

Use Node.js 22+ (24 recommended) and npm. The macOS and Windows builds retain the isolated desktop packaging CLI ([`packaging/desktop/`](../../packaging/desktop/), `@tauri-apps/cli`) and `-tauri` release tags as existing packaging contracts. The desktop process contains its own renderer; the packaging tools supply the platform bundle, installer resources and signing metadata.

Run the matching package command on each host; local outputs are copied into `artifacts/<platform>/`:

```sh
./build macos --mode fast --smoke
./build windows --mode fast --smoke
./build linux
./build ios
```

### Artifact folders

For every active platform at once without local toolchains, use the cloud commands:

```sh
./build all                       # build all platforms, wait, download into artifacts/<platform>/
./build artifacts                 # folders-only equivalent (default: all)
./build artifacts macos           # one platform folder
./build all --mode release        # production profile
```

`./build all` organizes outputs into `artifacts/macos`, `artifacts/windows`, `artifacts/linux`, and `artifacts/ios`. Use `--download <dir>` for a different root. See the [artifact folder layout](cicd-and-releasing.md#artifact-folders).

- macOS builds for the host architecture. The default output is under `apps/desktop/target/release/bundle/`. The app and DMG use ad hoc signing when no Developer ID identity is supplied. Building leaves the installed application alone by default.
- Windows packages the GPUI executable and x86 and x64 TSF libraries. The NSIS installer and eligible stable MSI packages are under `apps/desktop/target/release/bundle/` for MSVC. Beta builds produce only NSIS. Run installer smoke tests in an elevated shell on a disposable Windows VM. Choose a local administrator-managed install path such as Program Files. The [TSF registration helper](../../platforms/windows/ime/src/registry.cpp) checks both DLL paths before registration.
- Linux produces DEB and RPM packages. The desktop edition includes the Fcitx5 addon. The CLI edition shares the backend, configuration format and commands.

## Versions and releases

All version numbers live in [version.json](../../version.json): `version`, `revision`, and `iosBuildNumber`. `./build version sync` propagates them to `VERSION`, the desktop Cargo manifests and root `Cargo.lock`, Linux package revisions, iOS `Version.xcconfig`, and HarmonyOS `AppScope/app.json5`.

```sh
./build version check
./build version sync
./build version set 2.0.6-Beta.1 --bump-revision --bump-ios
./build release all               # complete release: tag, push, release.yml, download, publish
./build release all 2.0.6-Beta.1 --bump-revision --bump-ios
```

See the [CI/CD and release guide](cicd-and-releasing.md#full-release) for the full release sequence and options.

### Linux local speech recognition

The Linux GPUI client and headless daemon support Sherpa-ONNX CPU inference on x86-64 and AArch64. Preparing the engine or activating a Sherpa model installs pinned, SHA-256-verified Sherpa-ONNX 1.13.8 and ONNX Runtime libraries on demand. Startup does not download or link those libraries, and there is no CUDA, Candle, whisper.cpp, or Tauri dependency. Whisper models in the Sherpa catalog use ONNX; Foundry and Apple/MLX engines remain platform-specific.

In the UI, use **Local models** and add a **Sherpa-ONNX** ASR channel in Traditional mode. In a headless daemon, the same command arguments and results are available through `openless ctl config call`, for example:

```bash
printf '{}\n' | openless ctl config call sherpa_onnx_asr_catalog
printf '{}\n' | openless ctl config call sherpa_engine_prepare
```

Build `openless-linux-runtime` with `--no-default-features` to omit native local inference and the X11 clipboard adapter, or enable `x11-clipboard` separately.

## Android Build

Android (`com.openless.app`) is preserved as an isolated native platform pending integration (`readyForDistribution=false` in `platforms/android/rust/src/lib.rs`, so APK packaging is gated and cannot yet produce a distributable finished APK). See [`platforms/android/README.md`](../../platforms/android/README.md#build-and-verification) and [Future Platforms](future-platforms.md) for SDK/NDK versions, `scripts/mobile/build-mobile-rime.py` (`--stage` requires an absolute path and `rime_deployer`), release signing environment variables, and lossless upgrade rules.

## HarmonyOS Build

HarmonyOS (`openless.hm.com`) is preserved as an isolated native platform pending ArkUI main-app integration. Packaging requires an explicitly supplied, verified standalone `OPENLESS_HARMONY_WEB_DIST` bundle (no legacy `openless-all/app/package.json` call and no status-page fallback) and writes isolated outputs under `$OPENLESS_HARMONY_OUTPUT/<channel>/<versionName>-<versionCode>/` (default `${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/packages`). See [`platforms/harmony/README.md`](../../platforms/harmony/README.md) and [Future Platforms](future-platforms.md) for SDK preparation, `aarch64-unknown-linux-ohos`, signing channels, and `.hap`/`.app` verification.

## iOS Build

The native SwiftUI/UIKit app and keyboard extension live under [`apps/ios/`](../../apps/ios/), and Rust `CoreHost` lives under [`platforms/ios-host/`](../../platforms/ios-host/). Build an unsigned device `.ipa` locally (requires macOS with Xcode) via `./build ios`, or dispatch on GitHub Actions via `./build ios --cloud`. See [docs/design/ios-iphone-duo-design.md](../design/ios-iphone-duo-design.md), [`apps/ios/KEYBOARD.md`](../../apps/ios/KEYBOARD.md), and [`apps/ios/MATERIALS.md`](../../apps/ios/MATERIALS.md) for entry points, keyboard notes, and external materials.

## Third-Party Components

OpenLess adapts components from **Rare UI** (GitHub Activity, Password Input, Toast, AI Prompt Box / Streaming Response; Copyright (c) 2026 Swami Malode, MIT + Commons Clause + Attribution). Full attribution and license files are documented in [`docs/ATTRIBUTION.md`](../ATTRIBUTION.md) and visible in-app under **Settings → About & updates → Component credits**.

## Local build outputs

These build outputs are intentionally untracked:

- `target/` (root Cargo workspace)
- `apps/desktop/target/`
- `apps/desktop/linux/target/`
- `scripts/node_modules/`
- `packaging/desktop/node_modules/`
- `apps/ios/.build/`, `apps/ios/DerivedData*/`, `platforms/ios-host/target/`
- `platforms/linux/fcitx5-plugin/build/`
- `artifacts/` (per-platform build/test and cloud download folders)
- `.DS_Store`
