# OpenLess 架构、全平台形态与模块索引

OpenLess 采用 **界面层（UI）→ 平台宿主层（Host）→ 共享核心层（`openless-core`）** 三层架构：六个平台共享同一套框架无关的 Rust 核心库，各平台各自维护原生的窗口、快捷键、系统权限、输入法与凭据体验。

```mermaid
flowchart LR
  UI["React / ArkWeb 界面"] --> API["分域 API / 宿主传输"]
  Native["egui 桌面主窗（开发选项）"] --> Pipe["私有进程管道 / 命令白名单"]
  Pipe --> DesktopHost
  Pipe --> LinuxHost
  API --> DesktopHost["macOS / Windows Tauri 宿主\n(macos/src-tauri · windows/src-tauri)"]
  API --> MobileHost["Android（原生 JNI/Kotlin） / HarmonyOS 宿主\n(android · harmony)"]
  API --> LinuxHost["Linux Qt6 WebEngine / GTK / CLI 宿主\n(linux/host · linux/qt · linux/web)"]
  IOSUI["iOS 原生 SwiftUI / UIKit（重写中）"] --> Core
  DesktopHost & MobileHost & LinuxHost --> Core["openless-core (OpenLessBackend)"]
  Core --> Store["本地持久化（偏好 / 历史 / 词典 / 风格包）"]
  Core --> Providers["云端与本地服务（ASR / LLM / 多模态 / DeepSeek 大统一）"]
  Core --> Events["BackendEvent 语义事件"]
  Events --> DesktopHost & MobileHost & LinuxHost
```

> 开发者全平台构建与 CI/CD 规范见 [openless-all/README.zh.md](../openless-all/README.zh.md)（[English](../openless-all/README.md)）。

## 全平台客户端形态与子文档入口

| 平台 | 客户端形态与核心模块 | 当前状态 | 对应规格文档 |
| --- | --- | --- | --- |
| **macOS 14 Sonoma+** | 独立 Tauri 2 宿主（`macos/src-tauri/`）+ 统一原生胶囊（`app/crates/openless-native-capsule/`）+ React | 完整桌面应用（DMG / Homebrew） | [全平台构建与 CI](../openless-all/README.zh.md) · [Homebrew 更新提醒](guides/homebrew.md) |
| **Windows 10+** | 独立 Tauri 2 宿主（`windows/src-tauri/`）+ 统一原生胶囊（`app/crates/openless-native-capsule/`）+ TSF 输入法（`windows/ime/`）+ React | 完整桌面应用（NSIS / MSI） | [全平台构建与 CI](../openless-all/README.zh.md) |
| **Linux** | Rust 常驻宿主（`linux/host/`、`linux/web/`）+ Qt6 WebEngine（`linux/qt/`，含 `linux/gtk/` 与 CLI 回退）+ `linux/fcitx5-plugin/` | 完整支持 `.deb` / `.rpm` 及 CLI-only 发行版 | [Linux CLI 与回退链路](linux-cli-and-fallbacks.md) |
| **Android 8.0+** | 原生 Rust JNI 宿主（`android/rust/`）+ Kotlin 服务（`android/kotlin/`）+ 共享 Mobile Rime（`app/mobile-ime/`） | **需回炉重造，暂停分发**（旧产物已清空） | [Android 与 Mobile Rime 规格](../openless-all/android/README.md) |
| **iOS 16+** | 原生 Swift 主应用 + Dictus/Rime/SymSpell 键盘 + `CoreHost`（`openless-all/ios/`） | 从零重写中，暂停分发 | [iOS 权威规格](design/ios-spec.md) · [交互原型](design/mobile-ui-wireframe.html) |
| **HarmonyOS** | ArkTS + ArkWeb + Node-API Core（`harmony/`）+ 共享 Mobile Rime（`app/mobile-ime/`） | 适配中（未签名 HAP） | [全平台构建与 CI](../openless-all/README.zh.md) · [Mobile Rime](../openless-all/android/README.md#4-共享移动端-rime-输入法核心openless-allappmobile-ime) |

## 分层与核心模块职责

| 模块 | 源码入口与职责 |
| --- | --- |
| **共享核心（`openless-core`）** | `openless-all/app/crates/openless-core/` 维护框架无关业务核心。`api/mod.rs` 定义 `OpenLessBackend`，`ports.rs` 定义宿主端口，`events.rs` 定义语义事件。听写、提示词和润色策略分别由 `dictation_engine.rs`、`prompt_compose.rs` 和 `polish_strategy.rs` 实现。 |
| **egui 桌面主窗（开发选项）** | `app/crates/openless-desktop-ui` 管理页面、草稿、查询缓存和交互。`openless-desktop-bridge` 负责进程、请求和事件。macOS 与 Windows 通过 `openless-desktop-tauri/src/native.rs` 调用既有宿主逻辑，Linux 通过 `linux/web/src/desktop.rs` 复用 Linux 命令分发。 |
| **音频与公共桌面 Crates** | `micyou-dsp` / `micyou-infer`（降噪/回声消除）、`openless-capsule`（原生胶囊状态机）、`openless-tauri-shared`（跨 Tauri 宿主命令与事件适配）。 |
| **React 共享前端** | `openless-all/app/src/`（`app/` 路由、`features/` 业务页、`data/` 快照缓存、`api/` 分域调用、`runtime/transport.ts` 契约校验、`preview/` 浏览器夹具）与 `openless-all/app/ask-window/`（独立问答窗口）。 |
| **跨层契约定义** | `openless-all/app/contract/backend-2.0.json` 固定启动快照、语义事件、枚举与宿主门面契约（版本 `2.0.0`）。修改跨层命令或事件时须同步检查 Rust、TypeScript 及各平台宿主。 |

## 核心数据流与安全边界

### 桌面主窗迁移

桌面开发版可通过 `OPENLESS_DESKTOP_UI=egui` 选择 Rust 主窗。macOS 和 Windows 用已打包的原生胶囊程序启动单独的主窗进程。Linux 需要[包含 egui 的 Qt 版开发包](../openless-all/linux/egui/README.md)。默认入口和辅助窗口仍保留原有实现，移动端沿用原来的界面框架。

宿主保持单一后端实例和数据库写入权。主窗通过父子进程的标准输入输出传递有长度上限的消息。宿主按白名单分发请求，不向界面返回已保存的服务密钥。主窗只在需要时加载对应页面的数据。事件丢失后重新读取有效快照，旧请求迟到的结果不能覆盖新请求。主窗退出后托盘和听写保持运行，渲染进程异常退出时回退到已有主窗。

`openless-desktop-ui` 使用 Node.js 22.6 及以上版本读取 `app/src/i18n/resources.ts` 的八种语言数据。新增界面文案后可用 `node --experimental-strip-types openless-all/app/crates/openless-desktop-ui/translations.mjs --check` 核对直接引用的文案键。

### 1. 启动、配置与持久化

1. 界面启动拉取 `BootstrapSnapshot`，随后仅通过增量语义事件同步变更，避免整页重刷。
2. 设置更新通过 `update_setting_fields` 字段补丁提交，Core 按修订号串行 CAS 持久化并广播 `prefs:changed`；失败仅回退未确认局部编辑。
3. 历史记录、活动热力图与服务用量台账分表存储，独立执行保留与清理策略。

### 2. 语音听写、连续队列与光标回填

`全局快捷键 / 触发按钮 → Coordinator（会话所有权） → 麦克风 PCM 采集 → openless-core 听写引擎 → 识别与后处理管线 → 宿主安全落字 / 剪贴板回退 → 历史与统计持久化`

- **三条管线**：传统模式（~30 ASR + 20+ LLM/本地模型）、多模态单模型（Gemini / OpenAI Audio / Qwen-Omni）、DeepSeek 大统一（单密钥承接听写/问答/联网搜索/朗读）。
- **连续后台队列**：支持 10–20 段连续语音，前段停止即冻结原 `sessionId`、目标应用与光标上下文进入异步队列，结果按提交顺序写回原输入框。
- **风格、词典与光标上下文**：按具体应用 → 应用分类 → 手动风格匹配风格包；词典注入热词与润色提示词；光标上下文自动排除密码框、安全输入与终端。

### 3. 桌面端 Ask 外部编辑器目标适配契约（`ask_window/target`）

- 桌面端启动时开启单一 `TargetTracker`、退出/重启时停止；激活 Ask 前调用 `capture_before_focus(pid, generation, access, browser_authorization)` 捕获原光标 A（浏览器授权 `CaptureAuthorization` 仅获取一次并克隆复用，不得在 `await` 后重新签发）；提交时调用 `capture_at_send` 捕获选区 B（A 与 B 持有独立租约，且无需 `spawn_blocking`，不合成剪贴板或键盘事件）。
- **平台边界**：macOS 依赖辅助功能与可写 `AXSelectedText`（不可写/失活即非写目标）；Windows 仅允许标准 Unicode Win32 `Edit` 且打包 `EM_GETSEL` 与 UIA `TextPattern` 一致时以 `EM_REPLACESEL` 写回（RichEdit/浏览器/自定义虚拟控件不支持范围改写）。
- **容量与验证**：拒绝密码框与不可验证目标；选区上限 4,000 Unicode 标量 / 8,000 UTF-16 单元，写回基线上限 20,000 UTF-16 单元，光标两侧各最多 300 字符进入上下文。切前台不撤销 A，但写回 A/B 均要求文档与原选区未变更；操作系统无原子比较替换，超时/变形/未验证后态一律返回 `Unknown` 且**不重试**，单次票据在首次投递尝试即消费。

### 4. 远程输入、加密云同步与凭据隔离

- **手机远程输入**：桌面端局域网 HTTPS 服务生成本机根证书与配对码，手机核对 64 位 SHA-256 指纹配对后上传语音（详见 [手机远程输入指南](guides/remote-input.md)）。
- **端到端加密云同步（`cloud_sync_e2ee`）**：客户端加密后再上传，快照覆盖 `DocumentKind` 全部 11 类文档（历史记录含文本与元数据，剥离录音音频文件；排除音频、模型权重、缓存、凭据库文件、同步密码、解密密钥、登录令牌、设备私钥与远程 PIN）；`Preferences` / `UiPreferences` 恢复合并时本机值优先。
- **凭据存储**：所有第三方 API Key 由系统凭据库保存（macOS Keychain / Windows Credential Manager / Linux Secret Service / iOS Keychain），绝不以明文落盘或入库。

## 分支与更新通道

- `beta` 为默认开发集成分支，`main` 为正式版分支（仅从 `beta` 合并）；所有贡献 PR 统一提交至 `beta`。
- 桌面更新清单托管于 `https://dl.aeoform.com/updates/{stable|beta}/latest-{target}-{arch}[-beta].json`，不附在 GitHub Release 资产中。
