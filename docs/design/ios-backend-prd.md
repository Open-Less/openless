# OpenLess iOS 后端产品需求文档（Backend PRD）

- **覆盖范围**：领域层（`OpenLessShared` + `openless-core` 边界）、iOS 应用编排层（`App/Application` + `Keyboard/Application`）、出站硬件/通信适配层（`AudioCapturePort` / PiP / WebView / `CoreBridge` / `Mailbox`）与 Rust 宿主（`CoreHost`）
- **关联架构图与规格**：[ios-architecture-dataflow.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-architecture-dataflow.html) · [ios-ui-architecture-redesign.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-ui-architecture-redesign.md) · [KEYBOARD.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/openless-all/ios/KEYBOARD.md)
- **构建与验证**：遵循 [AGENTS.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/AGENTS.md)，支持在本机进行 iOS 本地构建与 `iPhone 18 Pro` 模拟器调试（构建后系统盘剩余 ≥ 50 GB）；全量 CI 与发布构建走 GitHub Actions。

---

## 1. 核心目标

1. **语音提供商切换 100% 生效**：用户在设置或开发者模式切换 ASR、LLM 或多模态（Omni）提供商后，网页采集与 PiP 两条采集路径均立即按所选本地/云端提供商执行，重启后持久保持。
2. **双路径支持云端识别、风格润色与实时翻译**：网页采集与 PiP 采集均完整打通「采集 → 识别（本机/云端）→ 风格润色 / 实时翻译 → 事务校验上屏 → 写入历史」。
3. **网页采集与 PiP 自动互补**：日常由网页采集无跳转响应，PiP 作为自动后台保活与长会话协同通道；全程确保音频会话稳定、无 `0:00` 空录占麦、无后台被杀、键盘扩展严控在 JetSam 内存安全线以内。
4. **E2EE 云同步按 8 类白名单双向互通**：手机端与桌面端双向同步风格包、词典（含预设词库与自动纠错）、API 提供商与密钥、历史记录与统计；隔离本机设置与设备画像，并透传保留远端桌面端设置。
5. **清晰可单测的应用层**：4 个单一职责用例编排器通过抽象端口与底层交互，可脱离 UI 和真机硬件独立单测。

---

## 2. 领域层规范（`OpenLessShared`）

### 2.1 自动互补采集策略与统一 `AudioCapturePort`
- 采集策略默认 `.automatic`，内部按环境健康度在 `webView` 与 `pipHost` 间自动协同与降级，兼容读取历史 JSON 偏好字段。
- 统一出站音频采集端口 `AudioCapturePort`：
  - 契约：`start(sessionID:onPCM:onLevel:onElapsed:onFailure:)`、`stopAndDrain()`、`cancel()`、`isAvailable`。
  - 统一输出 `16 kHz / 16-bit / Mono PCM` 数据流，上层编排器不感知底层采集实现。

### 2.2 能力快照与意图协议
- `KeyboardVoiceCapabilities` 携带当前活跃语音提供商摘要（本机/云端 ASR/Omni）与润色/翻译可用能力（敏感 API Key 仅停留在 Keychain / `CoreHost` 安全域内）。
- `VoiceIPCCommand` 与 `InsertionRequest` 绑定唯一 `sessionID` 与输入框锚点（`InputTarget`），确保事务认领、单次上屏与防错插。

---

## 3. 应用编排层规范

### 3.1 `VoiceSessionUseCase` 与 `KeyboardVoiceCoordinator`
- **自动互补调度**：
  1. 键盘触发语音时构造统一 `KeyboardVoiceIntent`（含 `dictation | translation`、`stylePackID`、`targetLanguage`）。
  2. **优先通道（网页无跳转采集）**：键盘具有完全访问权限且通道就绪时零跳转采集，输出实时电平与计时，并将音频按当前所选提供商送入本机或云端识别 + 风格润色 / 实时翻译。
  3. **互补接管通道（自动 PiP 保活）**：网页采集不可用或需要主端后台深度协同（DSP 增强、长录音）时，自动切换至已隐藏保活的主端 PiP 通道，通过 `Mailbox + Darwin` 瞬时启动录音；主端未运行时执行一次冷启动接力并返回宿主 App。
- **内存与崩溃防线**：
  - 严格控制键盘扩展内音频缓冲与 WebKit 生命周期（非录音态及收起/内存警告时立即释放），杜绝点击 `✓` 进入识别阶段时因峰值内存或 IPC 竞态触发 JetSam 崩溃。
- **结果落盘**：每次上屏成功后自动记录历史与活动统计，供概览页「总输入次数」与「节省时间」即时刷新。

### 3.2 `ProviderConfigUseCase`
- 统一管理 ASR、LLM、Omni 提供商增删改查、模型列表拉取、连通性校验、活跃通道切换与自动润色开关。
- 任意切换提交 `CoreHost` 成功后，立即刷新 `KeyboardVoiceCapabilities` 写入 App Group `Mailbox`、发送 Darwin 通知并失效旧预热缓存，使下一次语音输入立即命中新提供商。

### 3.3 `ContentLibraryUseCase`
- 按领域拆分独立状态通道（`historyState`、`vocabularyState`、`installedStylesState`、`marketState`、`translationState`），互不阻塞、错误不串页。
- 每个通道独立串行取消过期请求；下拉刷新与重试稳定执行；风格市场保留短期缓存与退避重试；词典增改在用例层完成大小写不敏感去重与长度校验，删除支持可撤销延迟落盘（退后台前强制提交）。

### 3.4 `AccountSyncUseCase`
- 启动时校验 Keychain Token 并刷新身份；离线时回退显示已缓存的已验证账户名。
- 仅在设备码授权流程激活期间启动按需轮询 `Task`，流程结束立即取消（无空闲常驻定时器）。
- 完整编排加密同步开启、密码设置/修改、解锁/锁定、立即同步、冲突预览与三方合并恢复、同步服务器配置及退出登录。

---

## 4. 硬件与音频适配层规范

### 4.1 `PiPKeepAliveController` 与 `OnDemandAudioController`
- 保持稳定的音频会话与保活管线，录音启停期间不中断 PiP 活性；前台空闲时不持续推送无意义视频帧。
- 启动 `AVAudioEngine` 前校验输入格式（`sampleRate > 0 && channelCount > 0`），安装 Tap 后启用 `1.2s` 首帧 PCM 看门狗；超时自动重建重试一次或报错释放麦克风。
- 录音结束或取消瞬间立即停止输入 Tap 并归还硬件麦克风。

### 4.2 `WebViewAudioCapture`
- 实现 `AudioCapturePort`，输出标准 `16 kHz Int16 Mono PCM` 流与 RMS 电平/计时；键盘收起或收到内存警告时立即释放 WebKit 资源。

---

## 5. Rust 宿主 `CoreHost` 规范

封装与桌面端共用的 `openless-core`（严格保持桌面端 `openless-all/app/**` 零回归）：

### 5.1 提供商与意图策略
- 仅在首次冷启动且无任何已选活跃 ASR 通道时初始化默认 `ios-sensevoice`；后续启动保持用户所选提供商。
- 只要存在可用的 LLM 或 Omni 提供商（含云同步获取的提供商与密钥），即放行风格润色与实时翻译意图。

### 5.2 E2EE 云同步白名单（手机 ↔ 桌面）
- **双向同步白名单（8 类）**：
  - `StylePacks`
  - `Dictionary`、`VocabularyPresets`、`Corrections`
  - `Channels`、`ProviderCredentials`
  - `History`、`Activity`（本地录音音频文件不上云）
- **本机隔离字段（不同步）**：`Preferences`、`UiPreferences`、`DeviceProfile`。
- **桌面端透传契约**：iOS 导出快照时原样透传保留远端桌面端已有的上述 3 类设置文档；恢复合并时完全忽略它们，不写入 iOS 本地设置。

---

## 6. 验收标准

| 编号 | 验收项 | 通过标准 |
| :--- | :--- | :--- |
| **BE-01** | 提供商切换 | 切换本地/云端 ASR/LLM/Omni 后，网页采集与 PiP 立即命中新提供商；冷重启后配置保持不变 |
| **BE-02** | 双路径润色与翻译 | 网页采集与 PiP 在中/英文输入下均能完成风格润色与实时翻译并准确上屏 |
| **BE-03** | 语音稳定性与零崩溃 | 连续录、停、点击 `✓` 识别、上屏 10 次以上无 JetSam 闪退回系统键盘、无 `0:00` 占麦、无后台被杀 |
| **BE-04** | 云同步白名单 | 手机与桌面互通 8 类白名单数据；两侧各自修改本机设置互不影响，桌面备份设置不被清空 |
| **BE-05** | 单元测试覆盖 | `OpenLessShared`、应用层 4 大 UseCase（Mock 端口）与 `CoreHost` 白名单/意图策略单测全部通过 |
| **BE-06** | 功耗与内存 | 主 App 前台空闲无常驻 1Hz 轮询或冗余帧推送；键盘扩展稳定运行在内存安全线内 |
