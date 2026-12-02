# OpenLess 统一构建、缓存与 CI/CD 工程体系

本文档说明 OpenLess 的统一构建入口（`./build`）、单点版本同步机制、依赖图变更感知、跨平台缓存策略、GitHub Actions 四大工作流，以及正式版/Beta 版签名、验签与多渠道分发链路。

## 1. 整体架构与调用关系

本地开发、AI 按需云端出包与 GitHub Actions 流水线共享同一套零外部依赖的 Node.js 构建编排层（`scripts/cicd/`），Workflow YAML 仅负责触发条件、权限隔离、凭据注入、缓存挂载与产物传输。

```mermaid
flowchart TD
    User["开发者 / AI 智能体"]
    GHA["GitHub Events<br/>(PR / Push / Tag / Dispatch / Release)"]

    subgraph Entry["统一入口层"]
        CLI["./build & build.cmd<br/>(scripts/cicd/cli.mjs)"]
        Bump["scripts/bump-version.sh"]
        VerFile["VERSION (单一版本真源)"]
    end

    subgraph Workflows[".github/workflows (4 个工作流)"]
        W_CI["ci.yml (CI 门禁)"]
        W_Build["build.yml (按需 & 可复用打包)"]
        W_Rel["release.yml (Tag 发版与草稿汇总)"]
        W_Dist["distribute.yml (OSS 镜像 / Homebrew / 缓存治理)"]
    end

    subgraph CoreLib["核心构建与发布模块 (scripts/cicd/lib/)"]
        M_Ver["version.mjs<br/>单点版本同步 & 无版本锁哈希"]
        M_Imp["impact.mjs<br/>纯 JS Cargo/cfg 依赖图影响分析"]
        M_Plat["platforms/*<br/>frontend / macos / windows / linux / android / ios / harmony"]
        M_Rel["release/*<br/>manifest / signatures / github-release / homebrew / mirror-oss.py"]
        M_Cache["cache/prune.mjs<br/>8 GiB 预算与过期 PR 清理"]
    end

    subgraph Retained["保留的平台原生构建脚本"]
        S_Mac["macos/scripts/build-mac.sh"]
        S_Win["windows/scripts/windows-ime-build.ps1 & smoke"]
        S_Lin["linux/scripts/package-linux-egui.sh"]
        S_And["android/scripts/*-manifest & scaffolding"]
        S_Ios["ios/scripts/bootstrap & build & package-ipa.py"]
        S_Har["harmony/scripts/prepare-harmony-sdk & package-harmony-hap.sh"]
    end

    User --> CLI
    User --> Bump --> M_Ver --> VerFile
    CLI -->|"--cloud"| W_Build
    GHA --> W_CI & W_Build & W_Rel & W_Dist
    W_Rel -->|"workflow_call"| W_Build
    W_CI & W_Build & W_Rel & W_Dist --> CLI
    CLI --> M_Ver & M_Imp & M_Plat & M_Rel & M_Cache
    M_Plat --> S_Mac & S_Win & S_Lin & S_And & S_Ios & S_Har
```

## 2. 一键构建与常用命令

### 2.1 本地按平台一键构建

无需记忆各端分散的前置初始化脚本，直接在仓库根目录执行 `./build <platform>`（Windows 下为 `.\build <platform>`）：

```bash
# macOS（默认匹配宿主机架构，ad-hoc 签名并自动清理 quarantine 扩展属性）
./build macos
./build macos --mode fast --smoke

# Windows（自动编译 x64/x86 TSF IME DLL、打 NSIS 包、稳定版打 MSI 包并修复 ICE80、校验 EXE/PDB 符号对）
.\build windows --smoke

# Android（自动完成 tauri android init、5 项 Manifest/Shizuku 合并、sherpa-onnx 与 Rime 准备及分包收集）
./build android                       # 默认 aarch64
./build android --abi all --mode fast # 全 4 架构快速构建

# iOS（自动复用或拉取 XcodeGen / Rime / SenseVoice / Core，产出并校验未签名 .ipa）
./build ios

# HarmonyOS NEXT（自动准备并校验 SHA-256 固定的命令行 SDK、审计 IPC、产出并校验未签名 .hap）
./build harmony

# Linux（编译 openless-linux-egui 与 Fcitx5 插件、运行 ctest、打包并校验 .deb / .rpm）
./build linux
```

### 2.2 云端一键出包（AI 与跨平台开发推荐）

在 `beta` 或任意开发分支上无需配置本地工具链，一条命令即可触发云端构建（默认 `mode=fast` 关闭 ThinLTO，大幅缩短等待时间）：

```bash
# 直接触发当前分支（或指定 --ref beta）云端构建
./build macos --cloud --ref beta
./build macos-aarch64 --cloud --wait --download /tmp/openless-pkg
./build windows --cloud --smoke
./build android --cloud --abi aarch64
./build ios --cloud
./build harmony --cloud

# 等价的 GitHub CLI 原生命令（仅需指定 platform）
gh workflow run build.yml --ref beta -f platform=macos
```

## 3. 单点版本同步机制

根目录 [`VERSION`](../../VERSION) 为唯一版本真源，支持正式版（`2.0.4`）、Beta 预发布版（`2.0.4-Beta.1`）与构建元数据（`2.0.4+build.20261201`），无需调用本地 Cargo 即可在毫秒级同步全部关联文件：

```bash
# 修改版本号并一次性同步全部 6 处清单（VERSION / package.json / package-lock.json / tauri.conf.json / Cargo.toml / Cargo.lock）
./scripts/bump-version.sh 2.0.4-Beta.1

# 同步递增 Linux deb/rpm 与 HarmonyOS versionCode 使用的 package-revision
./scripts/bump-version.sh 2.0.4 --bump-revision

# 手工编辑根目录 VERSION 后同步到各端，或仅做一致性校验
./build version sync
./build version check
```

## 4. 工作流职责与触发条件

| 工作流文件 | 职责边界 | 触发条件 | 权限模型 |
| --- | --- | --- | --- |
| [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) | 版本门禁、纯 JS 依赖图变更判定、单次前端编译与全量契约测试、macOS/Windows/Android/iOS/HarmonyOS/Capsule/Linux 按需质量检查、统一 `CI Gate` 汇总 | `push` (`main`, `beta`)、`pull_request`、`workflow_dispatch` | 全局只读 `contents: read`；PR 不接触任何签名密钥，Fork PR 禁止调度自定义 `xcode-27` 机器 |
| [`.github/workflows/build.yml`](../../.github/workflows/build.yml) | 按需云端快速出包（默认 `fast`）及正式发版可复用构建模块；前端构建一次跨端共享 `dist/`，支持 macOS/Windows/Android/iOS/HarmonyOS/Linux 全平台 | `workflow_dispatch`、由 `release.yml` 通过 `workflow_call` 调用 | 全局只读 `contents: read`；分支开发构建不注入正式更新私钥与商店发布凭据 |
| [`.github/workflows/release.yml`](../../.github/workflows/release.yml) | 校验 `v*-tauri` 标签受保护分支祖先关系与签名密钥、创建/复用共享 Draft Release、调用 `build.yml`（`mode=release, smoke=true`）或在只读隔离任务中校验/签名 `reuse_run_id` 产物、统一合并 `updater-signatures.json` + 全量 `SHA256SUMS`（含单平台增量修复保留项）+ CDN 更新清单并上传至 Draft | `push` tag `v*-tauri`、管理员 `workflow_dispatch`（支持 `reuse_run_id` 免重编晋级或单平台修复） | 构建与重签阶段只读；`preflight` 与 `publish` 仅使用官方 `actions/*` 与 Node 标准库（零 `npm ci`、零第三方 Action） |
| [`.github/workflows/distribute.yml`](../../.github/workflows/distribute.yml) | 已发布 Release 按 SemVer 选版、minisign + `SHA256SUMS` 双重校验与阿里云 OSS 镜像同步（先传不可变版本包与 `/releases/latest/` 兼容别名，再原子更新 `/updates/<stable\|beta>/latest-*.json`）、更新 `Casks/openless.rb`、每 6 小时清理关闭 PR 缓存并将总缓存控制在 8 GiB 内 | `release` (`published`, `edited`)、定时 `schedule`、`repository_dispatch`、`workflow_dispatch` | 按任务最小授权；执行默认分支受信脚本，将外部标签资产视为纯数据做 SHA-256 + minisign 校验 |

## 5. 缓存分层、失效条件与安全隔离

| 缓存层级 | 缓存 Key 组成 | 复用与写入策略 | 工程收益 |
| --- | --- | --- | --- |
| **Node / npm 依赖包** | `node-cache-<OS>-<arch>-npm-<deps_hash>`（剥离根包 `version` 后计算锁文件依赖哈希） | `main`/`beta` 读写；PR 只读恢复 | 改版本号**绝不击穿**三端 npm 缓存；前端 `dist/` 在 Ubuntu 编译一次后通过 Artifact 分发给 macOS/Windows/Android，消除每轮 5–7 次重复 `tsc + vite build` |
| **Rust 编译缓存** | `v2-rust` + 固定 `1.99.0` 编译器 + 目标三元组与 Profile 环境变量哈希 | `main`/`beta` 读写；PR 只读恢复 | 统一固定 `1.99.0` 同时覆盖 MSRV 门禁与常规测试/发版，消除旧体系双倍 MSRV 虚拟机与 1.65 GiB 重复缓存 |
| **iOS 原生依赖缓存** | `ios-native-v4-<xcode>-<hash(bootstrap, local-speech, build-rime, build-predictions, Rime/*.yaml)>` | 缓存编译产物与编译期必需头/预设/词源（`xcodegen` 及 `SettingPresets`、`libOpenLessRime.a`、`librime/src` 头文件、Rime 词表、预测词源、已校验本地语音框架），不缓存 Boost 源码包与 CMake 中间 `.o` | 热缓存跳过 XcodeGen 编译、Boost 解压与双端 C++ `librime` 重编 |
| **Android / Harmony 移动端缓存** | Gradle 只读恢复 + `mobile-rime-ndk26-<abi>-<hash>` + `harmony-rime-v1-<hash>`；Harmony 2.1 GB SDK 走高速直连校验不占缓存配额 | `main`/`beta` 写入；`distribute.yml` 每日及 PR 关闭时自动淘汰过期代数与空缓存，严守 8 GiB 水位线 | 避免突破 GitHub 10 GiB 上限导致核心 Rust 缓存被 LRU 驱逐 |

## 6. 签名、安装验收与苹果端隔离属性处理

- **macOS**：未配置付费 Developer ID 证书时统一采用 **ad-hoc 签名（`APPLE_SIGNING_IDENTITY="-"`）+ `xattr -cr` 清除隔离扩展属性**，构建与冒烟阶段强制校验 `Info.plist` 麦克风权限描述、录音 Entitlement、`codesign --verify --deep --strict` 及无残留 `com.apple.quarantine`；Release 说明自动附带首次安装执行 `xattr -cr /Applications/OpenLess.app` 的指引。若注入 `APPLE_CERTIFICATE` 与公证凭据，自动切换至临时独立 Keychain 签名公证并在任务结束时销毁 Keychain。
- **iOS**：通过 `validate-project.py`、`validate-product.py --unsigned-device` 与 `package-ipa.py` 严格校验 iOS 16/18 部署下限、App Group 一致性、扩展无越权依赖、SenseVoice SHA-256 与 ZIP 权限位，产出无签名污染的 `.ipa` 供用户自签或侧载安装。
- **Windows**：构建 x64 + x86 双架构 `OpenLessIme.dll`，两阶段打包 NSIS（自动更新载体）与 MSI（稳定版），通过 `windows-symbol-pair.py` 校验 `openless.exe` 与 `openless.pdb` 的 RSDS GUID/Age 一致性，并在验收阶段调用 `windows-ime-install-smoke.ps1` 实测静默安装、TSF 输入法注册表写入与卸载清理。
- **Android & HarmonyOS**：Android 在发版时强制校验 `ANDROID_KEYSTORE_*` 并在构建后立即删除临时 `.keystore` 文件，所有 ABI APK 经 ZIP CRC + 单 ABI 目录核验并用 `TAURI_SIGNING_PRIVATE_KEY` 生成 minisign 签名；HarmonyOS GitHub Release 仅附带未签名 `OpenLess_harmony_arm64.hap`，商店签名 `.app` 仅在配置 `HARMONY_<CHANNEL>_*` 时在临时 `0700` 目录生成并直传 AppGallery Connect。
