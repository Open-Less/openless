# OpenLess iOS 后端产品需求文档（Backend PRD）

- **覆盖范围**：领域层（`OpenLessShared` + `openless-core` 边界）、全新 iOS 应用编排层（`App/Application` + `Keyboard/Application`）、出站硬件/通信适配层（`AudioCapturePort` / PiP / WebView / `CoreBridge` / `Mailbox`）与 Rust 宿主（`CoreHost`）
- **前置架构依据**：[ios-architecture-cleanup-plan.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-architecture-cleanup-plan.md) · [ios-architecture-dataflow.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-architecture-dataflow.html)
- **构建与测试约束**：严格遵守 [AGENTS.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/AGENTS.md)，禁止在本地触发编译、打包或隐式构建测试；全部编译、Rust/Swift 单测与真机 IPA 构建均走云端 GitHub Actions CI。

---

## 1. 目标与核心指标

1. **语音提供商切换 100% 生效**：用户在设置/开发者模式切换 ASR、LLM 或多模态（Omni）提供商后，网页采集与 PiP 两条采集路径均立即按所选本地/云端提供商执行。
2. **双路径均支持云端识别、后处理润色与实时翻译**：无论是网页采集还是 PiP 采集，均可完整走通「采集 → 识别（本机/云端）→ 风格润色 / 实时翻译 → 准确上屏 → 写入历史」。
3. **网页采集与 PiP 改为自动互补（非互斥二选一）**：日常由网页采集即时无跳转响应，PiP 作为自动后台保活与长会话协同通道；彻底修复 PiP 未隐藏、唤起键盘停在 `0:00` 无音频流、占麦、PiP 消失与主 App 后台被杀。
4. **E2EE 云同步按最终白名单精确互通**：双向同步风格包、词典（含预设词库与自动纠错）、API 提供商与密钥、历史记录与统计；严禁同步任何设置与设备画像，并透传保留远端桌面端设置。
5. **全新应用层彻底解耦、可单测**：删掉旧的 7 个耦合编排类，拆为 4 个单一职责用例编排器，全部通过抽象端口交互，脱离 UI 和真机硬件即可跑单测。

---

## 2. 领域层改造需求（`OpenLessShared`）

### 2.1 移除互斥 `VoiceCaptureMode`，建立自动互补模型
- **现状问题**：`VoiceCaptureMode { webViewOnDemand, pipOnDemand }` 将采集手段强行设为互斥二选一，污染了偏好模型和路由策略。
- **需求**：
  - 定义统一采集策略模型（如 `VoiceCaptureStrategy`: 默认 `.automatic`，内部按环境健康度在 `webView` 与 `pipHost` 间自动协同与降级，不再暴露互斥开关）。
  - 保留向后兼容解码（读取旧 JSON 中已保存的 `voiceCaptureMode` 字段时不崩溃，平滑映射至 `.automatic`）。
- **定义统一出站音频采集端口 `AudioCapturePort`**：
  - 接口契约：`start(sessionID:onPCM:onLevel:onElapsed:onFailure:)`、`stopAndDrain()`、`cancel()`、`isAvailable`。
  - 统一输出标准 `16 kHz / 16-bit / Mono PCM` 数据流，上层应用编排器完全不感知底层是 `WKWebView` 还是 `AVAudioEngine + PiP`。

### 2.2 能力快照与意图协议增强
- `KeyboardVoiceCapabilities` 增加当前活跃语音提供商摘要（本机/云端 ASR/Omni）、当前是否可直接润色/翻译、以及网页采集云端直连所需的非敏感运行时元数据（敏感 API Key 仅停留在 Keychain / CoreHost 安全域内，按安全通道调度）。
- `VoiceIPCCommand` 支持完整音频/转写协同指令，确保主端保活与键盘侧在任意状态下都能一致回传 `InsertionRequest` 并精准去重上屏。

---

## 3. 全新应用编排层需求（全部删旧重写）

彻底删除 `AppController`、`ProductLibrary`、`StyleLibrary`、`AccountSettings`、`DeveloperSettings`、`VocabularyBridge`、`KeyboardVoiceController`，重建为以下 **4 个独立用例编排器** + **键盘侧语音协调器**：

### 3.1 `VoiceSessionUseCase` & `KeyboardVoiceCoordinator`（语音自动互补编排）
- **自动互补调度逻辑**：
  1. 用户在键盘触发录音（工具栏语音键 / 空格长按 / 翻译模式）→ 构造统一 `KeyboardVoiceIntent`（携带 `kind: dictation | translation`、`stylePackID`、`targetLanguage`）。
  2. **优先通道（网页无跳转采集）**：当键盘拥有完全访问且 WebView 采集通道就绪时，零跳转启动采集，实时输出波形电平与计时；采集到的音频按当前所选提供商路由：
     - 所选为**本机识别** → 本地转写后，若需要润色/翻译则通过云端后处理管线或活跃主端完成润色/翻译，**不再因为主端 550ms 未唤醒就直接放弃润色回退原文**；
     - 所选为**云端 ASR / 全模态（Omni）** → 直接将采集音频流/分片送入云端提供商管线完成识别 + 润色/翻译，结果直接插入当前输入框并异步同步历史记录。
  3. **互补接管通道（自动 PiP 保活）**：当网页采集不可用、被系统限制或需要主端后台深度协同（如音频 DSP 增强、长时录音）时，自动无缝切换至已隐藏保活的主端 PiP 通道，通过 `Mailbox + Darwin` 瞬时启动录音；仅当主端未运行（冷启动）时执行一次冷启跳转并自动返回宿主 App。
- **准确上屏与防重复保障**：
  - 任意模式结束后，最终文本经 `InsertionRequest` 校验 `sessionID` 与 `target`，确保「识别 → 润色/翻译 → 上屏」链路不吞字、不重复插字、不误回退原文。
  - 每次成功上屏后自动记入历史与统计（供概览页「总输入次数」与「节省时间」实时更新）。

### 3.2 `ProviderConfigUseCase`（提供商与模型配置）
- 统一管理 ASR、LLM、Omni 提供商的增删改查、模型列表拉取、连通性校验、活跃通道切换与自动润色开关。
- **生效铁律**：任意切换操作提交至 `CoreHost` 成功后，立即：① 刷新 `KeyboardVoiceCapabilities` 并写入 App Group `Mailbox`；② 广播 Darwin 能力更新通知；③ 失效旧语音预热缓存；确保键盘侧下一次点击语音**立刻使用新提供商**。

### 3.3 `ContentLibraryUseCase`（历史 / 词典 / 风格 / 风格市场 / 翻译）
- **状态完全隔离**：拆分为独立状态通道（`historyState`、`vocabularyState`、`installedStylesState`、`marketState`、`translationState`），互不阻塞、错误不串页。
- **防竞态与稳定性**：
  - 每个通道独立串行取消前序过期请求；下拉刷新与重试必然执行，绝不静默丢弃导致无限骨架屏。
  - 风格市场保留短期内存缓存与 `send_with_retry` 退避重试，秒开旧列表、后台静默更新。
  - 词典新增/编辑在用例层完成去重（大小写不敏感）与长度/合法性校验；删除支持可撤销延迟提交（切后台前强制落盘）。

### 3.4 `AccountSyncUseCase`（GitHub 登录与 E2EE 云同步）
- **冷启动登录态保持**：启动时校验已存 Keychain Token 并调用 `sync_identity`；离线时回退显示缓存的已验证账户名，绝不误退回「未登录」。
- **零空闲耗电**：彻底移除旧 `AccountSettingsView` 的常驻 1Hz `Timer.publish`；仅在设备码授权流程激活期间启动按需轮询 `Task`，流程结束立即取消。
- 完整编排：开启加密同步、设置/修改密码、解锁/锁定、立即同步、冲突预览与三方合并恢复、自定义同步服务器配置与退出登录。

---

## 4. 出站硬件适配层修复需求（PiP 与音频采集）

### 4.1 `PiPKeepAliveController` + `OnDemandAudioController` 联合重构
- **根因消除**：
  1. **修复 PiP 消失与主 App 后台被杀**：
     - 保持单一稳定的 `.playAndRecord` 兼容或无中断音频保活策略（在保活待机与录音采集切换期间，严禁粗暴停掉正在维持 PiP 活性的媒体会话或触发系统回收播放管线）；
     - 仅在需要保活时维持最小能耗心跳，禁止前台空闲时无意义 1Hz 渲染视频帧导致手机发烫。
  2. **修复 PiP 窗口未隐藏**：
     - 遵循自动隐藏至侧边规范，PiP 激活后自动以最小化/侧边收起状态运行，不遮挡用户打字与正常操作。
  3. **修复「正在聆听 / 0:00 无音频输入但麦克风被占」**：
     - 启动 `AVAudioEngine` 前强制校验硬件输入格式（`sampleRate > 0 && channelCount > 0`），安装 Tap 后设立**首帧 PCM 到达看门狗（如 1.2s）**；若未收到真实 PCM 帧，自动重建引擎重试一次或立刻上报错误并释放麦克风，绝不允许假装 `recording` 停在 `0:00` 死占麦克风。
     - 录音结束或取消瞬间立刻停止输入 Tap 并归还硬件麦克风（清除顶部橙点），保持 PiP 保活不断线。

### 4.2 `WebViewAudioCapture` 适配升级
- 封装为 `AudioCapturePort` 标准实现，持续输出干净的 `16 kHz Int16 Mono PCM` 数据流（附带 RMS 电平与精确已录毫秒数），同时支持喂给本机识别器与云端 ASR / Omni 请求客户端。
- 键盘收起或收到内存警告时，非录音态立即释放 WebKit 媒体资源，严控键盘扩展在 iOS ~60MB Jetsam 安全线以内。

---

## 5. Rust 宿主 `CoreHost` 定点修正需求

保留 `CoreHost` 全部 FFI、Keychain、风格包校验、录音维护与 E2EE 加密底层，仅执行以下 **2 项精准修改**（严禁破坏 `openless-all/app/**` 桌面端行为）：

### 5.1 解除提供商与润色/翻译的硬锁
- **[CoreHost/src/lib.rs](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/openless-all/ios/CoreHost/src/lib.rs#L648-L664)**：
  - 仅在首次冷启动且无任何已选活跃 ASR 通道时，初始化默认 `ios-sensevoice`；**严禁在后续启动或普通模式下强行把用户已选择的 ASR 提供商覆写回 `ios-sensevoice`**。
- **[CoreHost/src/voice_intent.rs](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/openless-all/ios/CoreHost/src/voice_intent.rs#L116-L127)**：
  - 只要已配置可用 LLM 或 Omni 提供商（含通过云同步获得的提供商与密钥），允许执行风格润色与实时翻译意图，不再在普通模式下直接返回 `PermissionDenied`。

### 5.2 锁定 E2EE 云同步最终白名单（手机 ↔ 桌面）
- **双向同步白名单（必须完整参与导出、上传、拉取与三方合并）**：
  - `StylePacks`（风格与风格包）
  - `Dictionary`、`VocabularyPresets`、`Corrections`（词典、预设词库、自动纠错）
  - `Channels`、`ProviderCredentials`（API 提供商配置与加密密钥）
  - `History`、`Activity`（历史记录文本/元数据与活动统计；本地录音文件不上云）
- **严格排除黑名单（不同步，绝对隔离在本机）**：
  - `Preferences`（应用行为偏好设置）
  - `UiPreferences`（主题、强调色、界面语言、键盘高度/布局/触感等外观设置）
  - `DeviceProfile`（单机设备硬件画像）
- **桌面端透传保留契约**：
  - iOS 导出快照时，对远端备份里桌面端已存在的 `Preferences` / `UiPreferences` / `DeviceProfile` 文档原样透传保留，绝不清空也不覆盖；
  - iOS 恢复合并时，完全忽略远端这三类文档，绝不将其写入 iOS 本地设置。

---

## 6. 后端验收标准（CI 与真机双门禁）

| 编号 | 验收项 | 通过标准 |
| :--- | :--- | :--- |
| **BE-01** | 提供商切换 | 切换本地/云端 ASR/LLM/Omni 后，网页采集与 PiP 均立即命中新提供商；冷重启后所选提供商保持不变 |
| **BE-02** | 双路径润色与翻译 | 网页采集与 PiP 两条路径在中文/英文输入下均能完成风格润色与实时翻译并准确上屏，不回退原文 |
| **BE-03** | 自动互补与 PiP 稳定性 | 无互斥二选一；PiP 自动隐藏不消失；连续切换宿主 App 录音 10 次无 `0:00` 无声、无死占麦、无后台被杀 |
| **BE-04** | 云同步白名单 | 手机与桌面互通风格包、词典/预设/纠错、提供商与密钥、历史/统计；修改手机或桌面任一设置项互不影响，桌面备份设置不被清空 |
| **BE-05** | 单元测试覆盖 | `OpenLessShared`、新应用层 4 大 UseCase（Mock `AudioCapturePort` / Mock `CoreBridge`）、`CoreHost` 白名单与意图策略单测全部在云端 CI 通过 |
| **BE-06** | 功耗与内存 | 主 App 前台空闲无常驻 1Hz Timer/PiP 帧推送；键盘扩展稳定运行无 Jetsam 闪退 |
