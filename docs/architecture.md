# OpenLess 架构、全平台形态与模块索引

OpenLess 采用 **界面层（UI）→ 平台宿主层（Host）→ 共享核心层（`openless-core`）** 三层架构：六个平台共享同一套框架无关的 Rust 核心库，各平台各自维护原生的窗口、快捷键、系统权限、输入法与凭据体验。

```mermaid
flowchart LR
  Main["共享 egui 主窗与辅助窗口<br/>openless-desktop-ui"] --> Bridge["私有管道<br/>openless-desktop-bridge"]
  Bridge --> DesktopHost
  Bridge --> LinuxHost
  UI["桌面回退界面与移动端页面<br/>React / ArkWeb"] --> API["分域 API / 宿主传输"]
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
| **macOS 14 Sonoma+** | Tauri 2 宿主（`macos/src-tauri/`）、egui 主窗与原生胶囊 | DMG / Homebrew | [全平台构建与 CI](../openless-all/README.zh.md) · [Homebrew 更新提醒](guides/homebrew.md) |
| **Windows 10+** | Tauri 2 宿主（`windows/src-tauri/`）、egui 主窗与原生胶囊、TSF 输入法（`windows/ime/`） | NSIS / MSI | [全平台构建与 CI](../openless-all/README.zh.md) |
| **Linux** | Rust 常驻宿主（`linux/host/`、`linux/web/`）、Qt6、egui 主窗与 `linux/fcitx5-plugin/` | `.deb` / `.rpm`、GTK 回退与 CLI-only 发行版 | [Linux CLI 与回退链路](linux-cli-and-fallbacks.md) |
| **Android 8.0+** | 原生 Rust JNI 宿主（`android/rust/`）+ Kotlin 服务（`android/kotlin/`）+ 共享 Mobile Rime（`app/mobile-ime/`） | **需回炉重造，暂停分发**（旧产物已清空） | [Android 与 Mobile Rime 规格](../openless-all/android/README.md) |
| **iOS 16+** | 原生 Swift 主应用 + Dictus/Rime/SymSpell 键盘 + `CoreHost`（`openless-all/ios/`） | 从零重写中，暂停分发 | [iOS 权威规格](design/ios-spec.md) · [交互原型](design/mobile-ui-wireframe.html) |
| **HarmonyOS** | ArkTS + ArkWeb + Node-API Core（`harmony/`）+ 共享 Mobile Rime（`app/mobile-ime/`） | 适配中（未签名 HAP） | [全平台构建与 CI](../openless-all/README.zh.md) · [Mobile Rime](../openless-all/android/README.md#4-共享移动端-rime-输入法核心openless-allappmobile-ime) |

## 分层与核心模块职责

三个桌面宿主共用 `openless-all/app/crates/openless-desktop-ui` 的页面、控件、翻译与视图状态。macOS 和 Windows 通过 `openless-native-capsule --desktop` 启动主窗，Linux 的 Qt 和 GTK 入口通过 Rust 后端启动同目录的 `openless-egui`。宿主负责托盘、权限、全局输入和进程生命周期。主窗和辅助窗口按需启动，按窗口类型限制可调用的命令。

宿主管理单实例、托盘、全局快捷键、系统权限和持久化。`openless-desktop-bridge` 在私有标准输入输出管道上使用带长度前缀的消息，核对协议版本和允许的命令。页面订阅宿主的数据变更通知，按需读取快照。主窗关闭后，宿主仍可响应托盘和快捷键。

原生模式按平台能力提供录音胶囊、语音编辑、选区意图、问答和写回失败卡片。`OPENLESS_DESKTOP_UI=web` 可用于对照原版。辅助进程不可用、启动握手失败或异常退出时，宿主可恢复 WebView 主窗。Linux 无界面模式独立运行。

| 模块 | 源码入口与职责 |
| --- | --- |
| **共享核心（`openless-core`）** | `openless-all/app/crates/openless-core/`：框架无关业务核心（禁依赖 Tauri/WebView/Qt/egui）。`api.rs`（`OpenLessBackend`）、`ports.rs`（宿主端口）、`events.rs`（`BackendEvent`）、`dictation_engine.rs`（单次与连续听写）、`prompt_compose.rs`（两平面提示词编译）、`polish_strategy.rs`（Rhai 策略引擎）。 |
| **音频与公共桌面 Crates** | `micyou-dsp` / `micyou-infer`（降噪/回声消除）、`openless-capsule`（原生胶囊状态机）、`openless-tauri-shared`（跨 Tauri 宿主命令与事件适配）。 |
| **React 共享前端** | `openless-all/app/src/`（`app/` 路由、`features/` 业务页、`data/` 快照缓存、`api/` 分域调用、`runtime/transport.ts` 契约校验、`preview/` 浏览器夹具）与 `openless-all/app/ask-window/`（独立问答窗口）。 |
| **跨层契约定义** | `openless-all/app/contract/backend-2.0.json` 固定启动快照、语义事件、枚举与宿主门面契约（版本 `2.0.0`）。修改跨层命令或事件时须同步检查 Rust、TypeScript 及各平台宿主。 |

## 核心数据流与安全边界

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
