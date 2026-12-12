# OpenLess 统一构建、缓存与 CI/CD 工程体系

本文档说明 OpenLess 的统一构建入口（`./build`）、单点版本同步机制、依赖图变更感知、跨平台缓存策略，以及 GitHub Actions 的正式版、Beta 版与 iOS 开发包交付流程。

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

    subgraph Workflows[".github/workflows"]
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

# 返回当前远端分支同一提交的 Linux 成品。加 --download DIR 可下载 DEB、RPM 和校验清单。
# 找不到仍可下载的成功 Build 时自动发起新构建；--wait 等到包就绪。
./build linux --cloud --ref beta --reuse --wait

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
| [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) | 版本门禁、纯 JS 依赖图变更判定、单次前端编译与全量契约测试、macOS/Windows/Android/HarmonyOS/Capsule/Linux 按需质量检查、统一 `CI Gate` 汇总 | `push` (`main`, `beta`)、`pull_request`、`workflow_dispatch` | 全局只读 `contents: read`；PR 不接触任何签名密钥 |
| [`.github/workflows/build.yml`](../../.github/workflows/build.yml) | 按需云端快速出包（默认 `fast`）、正式版依赖缓存预热及正式发版可复用构建模块；前端构建一次跨端共享 `dist/`，支持 macOS/Windows/Android/iOS/HarmonyOS/Linux 全平台 | `workflow_dispatch`、每天北京时间 04:00 的 `schedule`、由 `release.yml` 通过 `workflow_call` 调用 | 全局只读 `contents: read`；分支开发构建不注入正式更新私钥与商店发布凭据 |
| [`.github/workflows/release.yml`](../../.github/workflows/release.yml) | 校验 `v*-tauri` 标签受保护分支祖先关系与签名密钥、创建/复用共享 Draft Release、调用 `build.yml`（`mode=release, smoke=true`）或在只读隔离任务中校验/签名 `reuse_run_id` 产物、统一合并 `updater-signatures.json` + 全量 `SHA256SUMS`（含单平台增量修复保留项）+ CDN 更新清单并上传至 Draft | `push` tag `v*-tauri`、管理员 `workflow_dispatch`（支持 `reuse_run_id` 免重编晋级或单平台修复） | 构建与重签阶段只读；`preflight` 与 `publish` 仅使用官方 `actions/*` 与 Node 标准库（零 `npm ci`、零第三方 Action） |
| [`.github/workflows/distribute.yml`](../../.github/workflows/distribute.yml) | 已发布 Release 按 SemVer 选版、minisign + `SHA256SUMS` 双重校验与阿里云 OSS 镜像同步（先传不可变版本包与 `/releases/latest/` 兼容别名，再原子更新 `/updates/<stable\|beta>/latest-*.json`）、更新 `Casks/openless.rb`、每 6 小时清理关闭 PR 缓存并将总缓存控制在 8 GiB 内 | `release` (`published`, `edited`)、定时 `schedule`、`repository_dispatch`、`workflow_dispatch` | 按任务最小授权；执行默认分支受信脚本，将外部标签资产视为纯数据做 SHA-256 + minisign 校验 |
| [`.github/workflows/ios-dev-ipa.yml`](../../.github/workflows/ios-dev-ipa.yml) | iOS 开发自测和未签名 IPA | `workflow_dispatch`、指定开发分支的 iOS 变更 | `contents: read`，与 Build 的 iOS 任务共享设备端原生依赖和 Rust 缓存 |

CI 比较 PR 合并结果与其基线，或比较 `main` / `beta` 推送的前后提交。基线无法读取时运行完整矩阵。`platform=all` 始终运行完整矩阵。iOS 暂不纳入通用 CI 矩阵和 `CI Gate`，开发自测使用 `ios-dev-ipa.yml`，也可通过 `build.yml` 手动选择 `platform=ios` 出包。CI、开发打包和发版可复用同一源码提交的前端 bundle。前端 bundle 上传后，各平台检查与前端契约检查并行，`CI Gate` 汇总所有结果。

最新正式版发布后，`homebrew-cask` 会从 `automation/homebrew-cask` 向默认分支创建或更新配方 PR，由维护者审核合并。自动建 PR 需要在 **Settings → Actions → General → Workflow permissions** 开启 **Allow GitHub Actions to create and approve pull requests**。如果 GitHub 拒绝创建 PR，可从该任务的运行摘要打开已准备好的分支比较页，手动发起 PR。

## 5. 缓存分层、失效条件与安全隔离

CI 先应用明确的路径规则，在需要判断 Cargo 包归属时才读取 Rust 工作区清单。以 `df1f4e47` 及之前 100 个一阶父提交的实际变更列表回放，新旧算法选择的任务完全一致。在同一 Node 进程中交替计时七轮，100 个变更列表平均每次判定的中位数从 408 µs 降至 339 µs。纯文档提交 `6a420ecc` 从 363 µs 降至 0.64 µs。这组数据只覆盖给定变更列表后的任务选择，不包含 Git、runner 启动或构建耗时。

| 缓存层级 | 缓存 Key 组成 | 复用与写入策略 | 工程收益 |
| --- | --- | --- | --- |
| **Node / npm 依赖包** | `node-cache-<OS>-<arch>-npm-<deps_hash>`（剥离根包 `version` 后计算锁文件依赖哈希） | `main`/`beta` 读写；PR 只读恢复 | 改版本号**绝不击穿**三端 npm 缓存；前端 `dist/` 在 Ubuntu 编译一次后通过 Artifact 分发给 macOS/Windows/Android，消除每轮 5–7 次重复 `tsc + vite build` |
| **Rust 编译缓存** | `v2-rust` + 固定 `1.99.0` 编译器 + 目标三元组与 Profile 环境变量哈希 | `main`/`beta` 读写；PR 只读恢复 | 统一固定 `1.99.0` 同时覆盖 MSRV 门禁与常规测试/发版，消除旧体系双倍 MSRV 虚拟机与 1.65 GiB 重复缓存 |
| **iOS 原生依赖缓存** | `ios-native-v5-<arch>-<xcode>-<inputs hash>` | Build 和 iOS Dev IPA 共享 XcodeGen、`SettingPresets`、设备端 `libOpenLessRime.a`、librime 头文件、Rime 词表、预测词源及本地语音框架 | 热缓存跳过 XcodeGen 和 Rime 重编；缓存不完整时从固定提交重新准备依赖 |
| **Android Rime** | `rime-android-stage` 加 Ubuntu 版本、NDK、ABI 与 Rime 输入指纹 | Android CI 和 Build 共用 x86_64 缓存；四个发布 ABI 分开保存已编译 JNI 库和词表 | 命中后直接暂存 JNI 和词表，跳过 CMake、依赖下载与词表生成 |
| **Gradle / HarmonyOS** | Gradle 依赖缓存与按输入哈希划分的 HarmonyOS Rime 缓存 | `main`/`beta` 写入，PR 和标签只读；Harmony SDK 通过配置的 URL 下载并校验 SHA-256 | 复用依赖，控制缓存空间 |

默认分支 `beta` 每天北京时间 04:00（UTC 20:00，`0 20 * * *`）运行 `release-cache`，预热 Windows x64、macOS 双架构和 Android 四个 ABI 的发布配置。精确命中时跳过编译，未命中时使用发布配置构建并保存依赖缓存。发布标签可读取默认分支 `beta` 的缓存。仓库变量 `OPENLESS_MACOS_ARM_RUNNER` 可统一指定桌面预热和发版的 ARM64 runner，也可手动为单次发版选择 `xcode-27`。Android 四个 ABI 可用 `gh workflow run build.yml --ref beta -f platform=android -f android_abis=all -f warm_release_cache=true` 提前预热。

`distribute.yml` 每 6 小时独立清理缓存（`17 */6 * * *`），按 8 GiB 预算优先保留 `main` / `beta` 每个缓存类别的最新一代。Android 验收仍使用固定构建号的模拟器和 API 35 系统镜像，每次由 runner 安装，腾出约 1.85 GiB 缓存配额。

Linux CI 并行运行 Rust 测试与原生打包。CI 和 Build 调用 `linux-packages.yml`，只编译一次 GTK 前端，再分发给独立的 Ubuntu DEB 和 Fedora RPM 任务。Fedora 的构建容器和全新安装验收容器共用本轮下载的 RPM。两个发行版各自验收后，汇总任务逐包核对原始 SHA-256，再生成下载别名和总清单。Linux 检查和 Ubuntu 打包的 Cargo 缓存分别维护。

### 2026-12-02 至 12-03 云端耗时基线

| 路径 | 实测 | 主要耗时 |
| --- | --- | --- |
| [macOS ARM64 开发包](https://github.com/Open-Less/openless/actions/runs/46932903737) / [另一次构建](https://github.com/Open-Less/openless/actions/runs/46875622245) | 7 分 33 秒 / 28 分 17 秒 | 共享前端约 49 秒；较慢一次约 5 分钟在等待 macOS runner，打包任务 22 分 04 秒 |
| [Windows x64 开发包](https://github.com/Open-Less/openless/actions/runs/46875583944) | 29 分 36 秒 | 编译与打包 26 分 23 秒，Rust 缓存未命中 |
| [CI 成功样本](https://github.com/Open-Less/openless/actions/runs/46874035338) / [正式分支失败样本](https://github.com/Open-Less/openless/actions/runs/46907775333) | 17 分 42 秒 / 41 分 54 秒 | 成功样本受 Linux 的 17 分钟任务限制；正式分支样本的 macOS runner 排队和取消拉长了总时间 |
| [稳定版 2.0.4 Release](https://github.com/Open-Less/openless/actions/runs/46907821972) / [分发](https://github.com/Open-Less/openless/actions/runs/46927315633) | 触发到草稿制品 1 小时 37 分 41 秒；发布后的分发 3 分 08 秒 | 前两次 ARM64 任务在获取 runner 前取消。首轮 Intel 任务 49 分 16 秒，其中 Rust 46 分 14 秒；Windows Rust 编译 25 分 44 秒，Android ARM64 的 Tauri 插件初始化与 Gradle 原生构建分别编译 10 分 04 秒、11 分 49 秒。草稿制品汇总 59 秒 |
| [2.0.4-Beta.1 Release](https://github.com/Open-Less/openless/actions/runs/46857962268) | 38 分 16 秒 | 首次成功的发布样本，最后完成的是 ARM64 打包任务，约 9 分钟后取得 runner |
| [iOS Dev IPA](https://github.com/Open-Less/openless/actions/runs/47001611810) | 工作流 43 分 31 秒，IPA 任务 18 分 50 秒 | 该分支开启的模拟器依赖准备 18 分 15 秒，冒烟及单测 24 分 13 秒 |

验证分支 `ci/release-cache-reuse` 的 [Android CI](https://github.com/Open-Less/openless/actions/runs/47028718770) 在 14 分 01 秒通过前端契约、Rust 检查与模拟器验收。提交 `a16e2f82` 在 [CI](https://github.com/Open-Less/openless/actions/runs/47030450499) 首次生成前端 bundle 的任务用时 41 秒，[Build](https://github.com/Open-Less/openless/actions/runs/47030643049) 同提交命中缓存后用时 16 秒。两份制品解包后的文件逐字节一致。

[macOS ARM64 发版配置冒烟构建](https://github.com/Open-Less/openless/actions/runs/47027649984)在 `xcode-27` runner 上用时 24 分 12 秒，打包、临时签名与校验用时 22 分 22 秒。[iOS Dev IPA](https://github.com/Open-Less/openless/actions/runs/47028188158) 在 22 分 28 秒通过测试并产出未签名设备 IPA。这是 `beta` 的设备包工作流，昨晚用于模拟器测试的分支使用了额外任务。

同一 `xcode-27` runner 上的 macOS ARM64 快速配置构建用时 18 分 38 秒，产出 DMG。[构建记录](https://github.com/Open-Less/openless/actions/runs/47030643049)

iOS 设备 IPA 已核验 SHA-256 和 ZIP 完整性。此前通用 CI 的 iOS 界面资源检查曾报告 `beta` 上已有的本地化条目缺失。[iOS CI 记录](https://github.com/Open-Less/openless/actions/runs/47023483179)

Android x86_64 同一发布配置的两次缓存未命中验证中，[对齐前的构建](https://github.com/Open-Less/openless/actions/runs/47028719753)用时 30 分 19 秒，[对齐 NDK 链接目标后的构建](https://github.com/Open-Less/openless/actions/runs/47030167927)用时 18 分 16 秒。第二段 Rust 编译由 11 分 57 秒降到 4 分 02 秒。[Windows x64 发布配置预热验证](https://github.com/Open-Less/openless/actions/runs/47028187953)冷跑用时 34 分 37 秒。

Linux 定向 CI 在 32 分 29 秒通过。测试、打包及包验证用时 22 分钟，共享 Core 与宿主检查用时 7 分 59 秒，X11 剪贴板验收用时 1 分钟。工作流上传了 x86_64 的 `.deb` 和 `.rpm` 制品。[Linux CI 记录](https://github.com/Open-Less/openless/actions/runs/47032351377)

正式发布标签的缓存命中率和端到端耗时，需要在 `beta` 生成发布配置缓存后随下一次正式标签构建记录。验证分支的预热用例测量了发布配置的冷跑时间。

### 完整发布与同提交制品晋级

确定版本和源码后，可在 `main` 或 `beta` 上执行 `gh workflow run build.yml --ref beta -f platform=release-candidate`。这个入口强制使用 release 配置、桌面安装验收、Android 四个 ABI 及发布签名，同时构建 Harmony HAP 和 Linux DEB/RPM。构建耗时计入候选版本的准备时间。

给同一提交打发布标签后，Release 自动查找成功的候选构建。此前同一标签的完整签名构建也可用于修复草稿。查找要求提交、仓库、分支或标签事件、工作流及九个未过期的制品均匹配。发布任务按制品 ID 下载，校验归档摘要、安装包清单和更新签名，再更新草稿。查找未命中时走原有构建路径。商店上传继续通过正式的 Harmony 渠道构建完成，Linux 制品仍须满足该标签的设备验收条件。

macOS Intel 包可在 Apple Silicon 上以 `x86_64-apple-darwin` 为目标构建。发布冒烟检查主程序与原生胶囊的 Mach-O 架构，并验证应用签名。设置仓库变量 `OPENLESS_MACOS_INTEL_RUNNER=macos-15-intel` 可选择原生 Intel runner。Windows 和 macOS 安装程序只链接所需的 Rust 库，Android 保留 JNI 共享库。

分发按四路并发下载同一版本的制品，复用本次下载时计算的 SHA-256，并逐一做 minisign 验证。版本文件、稳定版别名、滚动更新清单分别批量写入，前一阶段成功后才进入下一阶段。定时对账继续覆盖两个渠道。

#### 2026-12-03 同制品对照

新源码提交到公开读回的验收口径、编译关键路径和逐类源码变更实验见[全平台 Beta 的 30 秒实验](beta-release-latency.md)。

| 测量范围 | 对照 | 优化后 | 倍数 |
| --- | ---: | ---: | ---: |
| 从同一个工作流触发到 2.0.4 的九个签名归档完成草稿暂存、清单与兼容别名上传 | 167 秒 | 43 秒 | 3.88× |
| 已发布 2.0.4 的下载、验签、校验及镜像写入，三次中位数 | 17.701 秒 | 9.254 秒 | 1.91× |

晋级两条路径同时触发。对照保留重新打包、上传和再次下载的中转任务，优化后按原始 ID 直接下载。两边暂存的 15 个文件中，`SHA256SUMS` 和 `updater-signatures.json` 分别与正式版的同名文件逐字节一致。独立复跑包含 runner 排队，用时 228 秒，取得 runner 后 55 秒。草稿附件使用 runner 上的隔离目录，兼容别名实际上传至 GitHub Actions。[同次 A/B](https://github.com/Open-Less/openless/actions/runs/47116427142) · [独立复跑](https://github.com/Open-Less/openless/actions/runs/47115595392)

镜像对照从 GitHub 下载真实签名制品，写入 runner 上的 rclone 本地目标。对照三次分别用时 17.701、15.211、18.528 秒，优化后三次为 16.078、9.254、8.537 秒。六次产出的 36 个文件总摘要一致。生产 OSS 的传输延迟需在下次正式分发时测量。[分发回放](https://github.com/Open-Less/openless/actions/runs/47113068393)

## 6. 签名、安装验收与苹果端隔离属性处理

- **macOS**：未配置付费 Developer ID 证书时统一采用 **ad-hoc 签名（`APPLE_SIGNING_IDENTITY="-"`）+ `xattr -cr` 清除隔离扩展属性**，构建与冒烟阶段强制校验 `Info.plist` 麦克风权限描述、录音 Entitlement、`codesign --verify --deep --strict` 及无残留 `com.apple.quarantine`；Release 说明自动附带首次安装执行 `xattr -cr /Applications/OpenLess.app` 的指引。若注入 `APPLE_CERTIFICATE` 与公证凭据，自动切换至临时独立 Keychain 签名公证并在任务结束时销毁 Keychain。
- **iOS**：通过 `validate-project.py`、`validate-product.py --unsigned-device` 与 `package-ipa.py` 严格校验 iOS 16/18 部署下限、App Group 一致性、扩展无越权依赖、SenseVoice SHA-256 与 ZIP 权限位，产出无签名污染的 `.ipa` 供用户自签或侧载安装。
- **Windows**：构建 x64 + x86 双架构 `OpenLessIme.dll`，两阶段打包 NSIS（自动更新载体）与 MSI（稳定版），通过 `windows-symbol-pair.py` 校验 `openless.exe` 与 `openless.pdb` 的 RSDS GUID/Age 一致性，并在验收阶段调用 `windows-ime-install-smoke.ps1` 实测静默安装、TSF 输入法注册表写入与卸载清理。
- **Android & HarmonyOS**：Android 在发版时强制校验 `ANDROID_KEYSTORE_*` 并在构建后立即删除临时 `.keystore` 文件，所有 ABI APK 经 ZIP CRC + 单 ABI 目录核验并用 `TAURI_SIGNING_PRIVATE_KEY` 生成 minisign 签名；HarmonyOS GitHub Release 仅附带未签名 `OpenLess_harmony_arm64.hap`，商店签名 `.app` 仅在配置 `HARMONY_<CHANNEL>_*` 时在临时 `0700` 目录生成并直传 AppGallery Connect。
