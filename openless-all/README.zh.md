# OpenLess 全平台构建、缓存与 CI/CD 工程指南

[English](README.md) | [简体中文](README.zh.md)

本目录承载 OpenLess 六端源码与打包脚本。目录职责与三层架构见 [docs/architecture.md](../docs/architecture.md)，第三方署名见 [docs/ATTRIBUTION.md](../docs/ATTRIBUTION.md)。无需 Git 子模块（`app/vendor/` 已直接包含 `cpal` 与 `tauri-runtime-wry` 补丁）。

## 1. 统一入口（`./build`）与单点版本同步

本地开发、云端按需出包与 GitHub Actions 共享零外部依赖的 Node 编排层（`scripts/cicd/`）。环境要求：**Node.js 22+**、**Rust 1.99+**（workspace 固定 `1.99.0`）；macOS 需 Xcode CLT，Windows 需 VS Build Tools + Windows SDK（或 MinGW）。

```bash
# 按平台构建（加 --cloud 触发 GitHub Actions 云端快速出包，默认 mode=fast）
./build macos                       # macOS DMG（ad-hoc 签名并清理 quarantine）
./build macos-aarch64 --cloud --wait --download /tmp/openless-pkg
.\build windows --smoke             # Windows x64/x86 TSF IME + NSIS/MSI + 符号对与安装冒烟
./build linux                       # Linux Qt6/GTK + Fcitx5 插件 + .deb/.rpm 校验
./build linux --cloud --ref beta --reuse --wait
./build android                     # Android（当前需回炉重造，暂停分发）
./build ios                         # iOS 未签名 IPA（重写中）
./build harmony                     # HarmonyOS 校验 SDK/IPC 并打未签名 HAP

# 根目录 VERSION 为唯一版本真源（同步 6 处清单/锁文件，无需调用 Cargo）
./scripts/bump-version.sh 2.0.4-Beta.1
./scripts/bump-version.sh 2.0.4 --bump-revision
./build version check               # 仅校验版本一致性
./build impact                      # 纯 JS Cargo/cfg 依赖图影响分析
```

## 2. 日常桌面开发与测试

```bash
npm --prefix openless-all/app ci

# macOS 调试启动（先编独立 native-capsule）
cd openless-all/macos
TAURI_ENV_DEBUG=true bash scripts/bundle-native-capsule.sh
../app/node_modules/.bin/tauri dev

# Windows 调试启动（PowerShell）
cd openless-all/windows
cargo build --locked --manifest-path native-capsule/Cargo.toml
..\app\node_modules\.bin\tauri.cmd dev

# 常用检查（本地免编译仅运行前端契约测试可直接执行 node openless-all/app/scripts/frontend-test-runner.mjs）
cd openless-all/app && npm test && cargo test --locked -p openless-core
```

- **macOS 打包说明**：使用 `INSTALL=0 openless-all/macos/scripts/build-mac.sh`（不要裸跑 `tauri build`）。ARM DMG 布局由 `macos/dmg/layout.json` 与 `macos/scripts/macos-dmg-layout.py` 无头写入 Finder 布局并校验 `installer-background.tiff`，无需 Finder/AppleScript。未配置付费证书时采用 `APPLE_SIGNING_IDENTITY="-"` + `xattr -cr`，强制校验 `Info.plist` 麦克风描述、录音 Entitlement 与 `codesign --verify --deep --strict`。
- **Windows 打包说明**：先运行 `windows/scripts/windows-preflight.ps1`；MSVC 走 `windows-package-msvc.ps1`，无 MSVC 时走 `windows-build-gnu.ps1`；热键回归使用 `windows-hotkey-injection-smoke.ps1`；发版校验 `openless.exe`/`openless.pdb` RSDS 符号对一致与静默安装/TSF 注册/卸载冒烟。

## 共享后端与 Linux 宿主

根 Rust workspace（`openless-all/app/Cargo.toml`）包含 `openless-core`、`micyou-dsp`、`micyou-infer`、`openless-capsule`、`linux/host`、`linux/web` 与 `harmony/rust`，排除 `src-tauri` 以便无 Tauri 独立检查。Linux 运行时回退链、CLI-only/UI 双发行版与 Fcitx5 Wayland 协议详见 [Linux CLI 与回退链路](../docs/linux-cli-and-fallbacks.md)。

```bash
cd openless-all/app
cargo test --locked -p openless-linux-host
OPENLESS_LINUX_VERSION="$(node -p "require('./package.json').version.split('+')[0]")-$(cat ../linux/host/package-revision)" bash ../linux/scripts/package-linux-qt.sh
bash ../linux/scripts/verify-linux-host-packages.sh
```

Linux Web 宿主与无头守护进程在 x86-64/AArch64 默认启用 Sherpa-ONNX 1.13.8 CPU 推理（按需下载 SHA-256 固定库，启动不预载；可用 `--no-default-features` 裁剪）。

## 3. 移动端构建入口

- **Android**：需回炉重造、暂停分发；独立原生 JNI 宿主契约、旧版 Tauri 构建步骤及共享 Mobile Rime 见 [android/README.md](android/README.md)。
- **iOS**：从零重写中；架构、前后端、键盘与外部物料规范见 [docs/design/ios-spec.md](../docs/design/ios-spec.md) 与 [mobile-ui-wireframe.html](../docs/design/mobile-ui-wireframe.html)。构建经 `validate-project.py`、`validate-product.py --unsigned-device` 与 `package-ipa.py` 校验部署下限、App Group、SenseVoice SHA-256 与 ZIP 权限。
- **HarmonyOS**：需 `rustup target add aarch64-unknown-linux-ohos`，运行 `bash openless-all/harmony/scripts/build-harmony-frontend.sh`（自动下载并校验 SHA-256 固定的命令行 SDK、审计 IPC）。GitHub Release 仅附未签名 HAP；商店签名 `.app` 仅在配置 `HARMONY_<CHANNEL>_*` 时于 `0700` 临时目录生成并直传 AppGallery Connect。

## 4. CI/CD 工作流与缓存治理

| 工作流 | 职责 | 触发条件与权限 |
| --- | --- | --- |
| `.github/workflows/ci.yml` | 版本门禁、纯 JS 依赖图变更判定、单次前端编译与全量契约测试、macOS/Windows/Android/Harmony/Capsule/Linux 按需检查与 `CI Gate`（iOS 不纳入通用矩阵） | `push` (`main`/`beta`)、`pull_request`、`workflow_dispatch`；全局 `contents: read` |
| `.github/workflows/build.yml` | 按需云端快速出包、每日 UTC 20:00 `release-cache` 预热、供 `release.yml` 复用；前端 `dist/` 编译一次跨端共享 | `workflow_dispatch`、`schedule`、`workflow_call`；全局 `contents: read`，分支构建不注入正式私钥 |
| `.github/workflows/release.yml` | 校验 `v*-tauri` 祖先关系与密钥、汇总 `updater-signatures.json` + 全量 `SHA256SUMS` + CDN 清单至 Draft Release（支持 `reuse_run_id` 免重编晋级或单平台修复） | tag `v*-tauri`、管理员 `workflow_dispatch`；`preflight`/`publish` 仅用官方 `actions/*` 与 Node 标准库 |
| `.github/workflows/distribute.yml` | SemVer 选版、minisign + `SHA256SUMS` 双验同步阿里云 OSS（先不可变包后原子更新 `/updates/<stable\|beta>/latest-*.json`）、更新 `Casks/openless.rb`、每 6 小时按 8 GiB 预算清理缓存 | `release`、`schedule`、`repository_dispatch`、`workflow_dispatch` |
| `.github/workflows/ios-dev-ipa.yml` | iOS 独立开发测试与未签名 IPA（与 Build 共享原生依赖和 Rust 缓存） | `workflow_dispatch` 与指定 iOS 分支变更；`contents: read` |

- **缓存策略**：Node 缓存剥离根包 `version` 计算锁文件哈希（改版本不击穿）；Rust 固定 `1.99.0`；iOS/Android/Harmony Rime 与原生依赖按输入哈希分代；`main`/`beta` 读写、PR 与标签只读恢复；`distribute.yml` 每 6 小时将总缓存控制在 8 GiB 内（Android 模拟器 API 35 每次由 runner 安装）。
- **忽略的本地构建输出**：`app/node_modules/`、`app/dist/`、`app/target/`、`{macos,windows,app}/src-tauri/target/`、`app/src-tauri/gen/`。
