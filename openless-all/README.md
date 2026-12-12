# OpenLess All-Platform Build & CI/CD Guide

[English](README.md) | [简体中文](README.zh.md)

This directory contains OpenLess's six-platform source tree and packaging scripts. See [docs/architecture.md](../docs/architecture.md) for the architecture and module map, and [docs/ATTRIBUTION.md](../docs/ATTRIBUTION.md) for third-party credits. Patched crates (`cpal`, `tauri-runtime-wry`) are vendored under `app/vendor/` — no Git submodules required.

## 1. Unified Build CLI (`./build`) & Single-Source Versioning

Local builds, cloud builds, and GitHub Actions share the zero-dependency Node orchestrator under `scripts/cicd/`. Prerequisites: **Node.js 22+**, **Rust 1.99+** (`1.99.0` pinned across workspaces), Xcode CLT on macOS, VS Build Tools + Windows SDK (or MinGW) on Windows.

```bash
# Platform builds (add --cloud to dispatch fast GitHub Actions builds)
./build macos                       # macOS DMG (ad-hoc signed, quarantine stripped)
./build macos-aarch64 --cloud --wait --download /tmp/openless-pkg
.\build windows --smoke             # Windows x64/x86 TSF IME + NSIS/MSI + symbol/install smoke
./build linux                       # Linux Qt6/GTK + Fcitx5 addon + verified .deb/.rpm
./build linux --cloud --ref beta --reuse --wait
./build android                     # Android (rebuild required; distribution paused)
./build ios                         # iOS unsigned IPA (rewriting)
./build harmony                     # HarmonyOS SDK/IPC verification + unsigned HAP

# Single-source VERSION sync (updates VERSION + 5 manifests/lockfiles without Cargo)
./scripts/bump-version.sh 2.0.4-Beta.1
./scripts/bump-version.sh 2.0.4 --bump-revision
./build version check               # Verify version parity
./build impact                      # Pure-JS Cargo/cfg dependency-graph impact matrix
```

## 2. Desktop Dev & Packaging

```bash
npm --prefix openless-all/app ci

# macOS dev (build native-capsule helper first)
cd openless-all/macos
TAURI_ENV_DEBUG=true bash scripts/bundle-native-capsule.sh
../app/node_modules/.bin/tauri dev

# Windows dev (PowerShell)
cd openless-all/windows
cargo build --locked --manifest-path native-capsule/Cargo.toml
..\app\node_modules\.bin\tauri.cmd dev

# Verification (run `node openless-all/app/scripts/frontend-test-runner.mjs` for non-compiling contract tests)
cd openless-all/app && npm test && cargo test --locked -p openless-core
```

- **macOS**: Use `INSTALL=0 openless-all/macos/scripts/build-mac.sh` rather than bare `tauri build`. Headless ARM DMG layout is written and verified via `macos/dmg/layout.json` and `macos/scripts/macos-dmg-layout.py` (`installer-background.tiff`). Falls back to ad-hoc signing (`APPLE_SIGNING_IDENTITY="-"` + `xattr -cr`) with `Info.plist` mic description, entitlement, and `codesign --verify --deep --strict` gates.
- **Windows**: Run `windows/scripts/windows-preflight.ps1` first; package with `windows-package-msvc.ps1` (recommended) or `windows-build-gnu.ps1`; hotkey gate uses `windows-hotkey-injection-smoke.ps1`; releases verify `openless.exe`/`openless.pdb` RSDS symbol pairs and silent install/TSF/uninstall smoke.

## Shared backend and Linux host

The root Rust workspace (`openless-all/app/Cargo.toml`) covers `openless-core`, `micyou-dsp`, `micyou-infer`, `openless-capsule`, `linux/host`, `linux/web`, and `harmony/rust`, excluding `src-tauri` for Tauri-free checks. See [docs/linux-cli-and-fallbacks.md](../docs/linux-cli-and-fallbacks.md) for Linux fallback chains, CLI-only/UI editions, and the vendored Fcitx5 Wayland protocol XML.

```bash
cd openless-all/app
cargo test --locked -p openless-linux-host
OPENLESS_LINUX_VERSION="$(node -p "require('./package.json').version.split('+')[0]")-$(cat ../linux/host/package-revision)" bash ../linux/scripts/package-linux-qt.sh
bash ../linux/scripts/verify-linux-host-packages.sh
```

The Linux web host and headless daemon enable Sherpa-ONNX 1.13.8 CPU inference by default on x86-64/AArch64 (pinned SHA-256 runtime fetched on demand; omit with `--no-default-features`).

## 3. Mobile Targets

- **Android**: Rebuild required; distribution paused. Standalone Rust JNI host contract, legacy Tauri build steps, and shared Mobile Rime core live in [android/README.md](android/README.md).
- **iOS**: Rewriting from scratch. Architecture, PRDs, keyboard spec, and external materials live in [docs/design/ios-spec.md](../docs/design/ios-spec.md) and [mobile-ui-wireframe.html](../docs/design/mobile-ui-wireframe.html). Validated via `validate-project.py`, `validate-product.py --unsigned-device`, and `package-ipa.py`.
- **HarmonyOS**: Requires `rustup target add aarch64-unknown-linux-ohos`; run `bash openless-all/harmony/scripts/build-harmony-frontend.sh` (verifies pinned SHA-256 SDK and IPC audit). GitHub Releases carry unsigned HAPs only.

## 4. CI/CD Workflows & Cache Policy

- **`ci.yml`** (`contents: read`): Version gate, pure-JS impact matrix, single shared frontend bundle (`dist/`), full contract suite, and per-platform checks (`CI Gate`; iOS runs separately).
- **`build.yml`** (`contents: read`): On-demand fast cloud builds, daily UTC 20:00 `release-cache` warmups, and reusable release builds without injecting production signing secrets on branch builds.
- **`release.yml`**: Validates `v*-tauri` ancestry/secrets, builds or promotes `reuse_run_id`, and consolidates `updater-signatures.json`, `SHA256SUMS`, and CDN updater manifests into a Draft Release (`preflight`/`publish` use only official `actions/*` + Node stdlib).
- **`distribute.yml`**: SemVer release selection, minisign + `SHA256SUMS` dual-verified Aliyun OSS mirroring, `Casks/openless.rb` sync, and 6-hourly cache pruning within an 8 GiB budget.
- **`ios-dev-ipa.yml`**: Dedicated iOS tests and unsigned device IPA delivery sharing native/Rust caches with `build.yml`.
- **Caching**: Node caches strip the root `version` before hashing lockfiles; Rust pins `1.99.0`; `main`/`beta` read-write, PRs/tags read-only.
- **Untracked local outputs**: `app/node_modules/`, `app/dist/`, `app/target/`, `{macos,windows,app}/src-tauri/target/`, `app/src-tauri/gen/`.
