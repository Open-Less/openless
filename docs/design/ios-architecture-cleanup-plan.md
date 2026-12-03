# OpenLess iOS 架构清理与重构总方案

- **关联架构动图**：[ios-architecture-dataflow.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-architecture-dataflow.html)
- **关联 3D 爆炸视图**：[ios-ui-exploded-view.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-ui-exploded-view.html)
- **配套文档**：
  - 后端 PRD：[ios-backend-prd.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-backend-prd.md)
  - 前端 PRD：[ios-frontend-prd.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-frontend-prd.md)

---

## 1. 当前架构的 5 处核心混乱点（为什么要先删再写）

1. **应用层被撕裂成 7 个互相耦合的大类**：`AppController`（999 行）、`AccountSettings`（990 行）、`StyleLibrary`（687 行）、`KeyboardVoiceController`（711 行）、`ProductLibrary`、`DeveloperSettings`、`VocabularyBridge` 各自维护锁、重试、磁盘缓存和刷新标记，既调 `CoreBridge` 又直接操心 UI 生命周期与硬件对象，改一处动全身。
2. **领域层被外部采集实现污染**：`OpenLessShared/Contract.swift` 把底层外部手段（WebView / PiP）写死为互斥枚举 `VoiceCaptureMode`，导致网页采集绕过提供商配置且无法云端润色，PiP 与网页采集无法互补协同。
3. **主 App UI 适配层违背 8 层空间骨架**：`RootShellView` 使用 `.containerBackground(.clear)` 导致二级页黑屏与返回跳亮；`ProductDock` 手绘假底栏并将暗遮嵌套在底部 `VStack` 内导致状态栏一片白；`OriginMenuOverlay` 手绘菜单且多处漏绑锚点；`HistoryView` 在 `LazyVStack` 中未固定卡片合成容器导致文字脱离卡片闪烁。
4. **音频与 PiP 硬件适配层无统一抽象端口**：`PiPKeepAliveController`、`OnDemandAudioController`、`WebViewAudioCapture` 直接暴露 iOS 音频会话切换与保活细节，导致 PiP 窗口未隐藏、0:00 无音频流但占麦、PiP 消失及主 App 在后台被杀。
5. **`CoreHost` 策略层两处硬编码越界**：① 普通模式强行锁死 `ios-sensevoice` 且拦截一切非 `builtin.raw` 的润色/翻译意图；② E2EE 云同步未按最新白名单排除 `Preferences` / `UiPreferences` / `DeviceProfile`。

---

## 2. 整理后的目标三层架构

```mermaid
flowchart TB
  subgraph IN["入站适配层 (外部交互 → 内部意图)"]
    UI["App/UI (全新 8 层骨架 SwiftUI + 原生 UIKit 控件)"]
    KB["Keyboard/DictusEngine (保留打字/Rime/剪贴板)"]
  end

  subgraph APP["应用层 (全新 · 4 个单一职责用例编排器 · 可脱离真机单测)"]
    UC1["VoiceSessionUseCase\n(网页 ↔ 自动 PiP 互补 + 全路径润色翻译)"]
    UC2["ContentLibraryUseCase\n(历史 / 词典 / 风格 / 市场 / 翻译)"]
    UC3["AccountSyncUseCase\n(GitHub 授权 + 白名单 E2EE 同步)"]
    UC4["ProviderConfigUseCase\n(ASR / LLM / Omni 切换即时生效)"]
  end

  subgraph DOM["领域层 (保留主体 · 清除外部泄漏)"]
    DS["OpenLessShared\n(VoicePhase / Intent / Insertion / AudioCapturePort)"]
    DC["openless-core + CoreHost\n(跨端内核 · 解除硬锁 · 锁定同步白名单)"]
  end

  subgraph OUT["出站适配层 (外部系统 ↔ 内部端口)"]
    OA["AudioCaptureAdapter\n(WebViewCapture + PiPCapture 实现统一 AudioCapturePort)"]
    OI["保留基础设施适配\nCoreBridge FFI / Mailbox SQLite / Keychain / SenseVoice / AppleSpeech"]
  end

  UI --> UC2 & UC3 & UC4
  KB --> UC1
  UC1 --> DS & OA & OI
  UC2 & UC3 & UC4 --> OI
  OA --> DC
  OI <--> DC
```

---

## 3. 全仓库文件级「删 / 重写 / 定点修 / 保留」总清单

### 3.1 彻底删除并从零重写（共 33 个文件）

| 类别 | 现存文件（`openless-all/ios/`） | 处理方式 | 新归属 |
| :--- | :--- | :--- | :--- |
| **旧主 App UI 骨架（6 个）** | `App/RootShellView.swift`、`App/ProductDock.swift`、`App/AppDesign.swift`、`App/LiquidGlassChrome.swift`、`App/DialogAPI.swift`、`App/KubaiIcons.swift` | **彻底删除重写** | `App/UI/Shell/`、`App/UI/Design/`、`App/UI/Components/`、`App/UI/Dialog/` |
| **旧主 App 业务页面（15 个）** | `App/HomeView.swift`、`App/OverviewMetricsView.swift`、`App/HistoryView.swift`、`App/VocabularyView.swift`、`App/StyleLibraryView.swift`、`App/StyleMarketView.swift`、`App/StyleTranslationSettingsView.swift`、`App/SettingsView.swift`、`App/KeyboardSettingsView.swift`、`App/VoiceSettingsView.swift`、`App/TypingSettingsView.swift`、`App/AccountSettingsView.swift`、`App/DeveloperSettingsView.swift`、`App/InterfacePreferencesView.swift`、`App/HelpAboutView.swift` | **按模块逐个删除重写** | `App/UI/Screens/<Module>/` |
| **旧应用编排层（7 个）** | `App/AppController.swift`、`App/ProductLibrary.swift`、`App/StyleLibrary.swift`、`App/AccountSettings.swift`、`App/DeveloperSettings.swift`、`App/VocabularyBridge.swift`、`Keyboard/Voice/KeyboardVoiceController.swift` | **彻底删除重写** | `App/Application/`（4 大单一职责 UseCase）+ `Keyboard/Application/KeyboardVoiceCoordinator.swift` |
| **旧入口与散落胶水（5 个）** | `App/OpenLessApp.swift`、`App/KeyboardCapabilityProjection.swift`、`App/StyleArchiveImport.swift`、`App/InterfacePreferences.swift`、`App/HistoryAudioPlayer.swift` | **精简重写归位** | 分别归位至 `App/Bootstrap/`、`App/Application/`、`App/Adapters/` |

### 3.2 收口端口并定点修复（保留外框与已验证细节）

| 模块 | 现存文件 | 调整动作 |
| :--- | :--- | :--- |
| **音频与 PiP 出站适配** | `App/Voice/PiPKeepAliveController.swift`、`App/Voice/OnDemandAudioController.swift`、`App/Voice/HostAppReturner.swift`、`Keyboard/Voice/WebViewAudioCapture.swift` | 全部实现统一的 `AudioCapturePort` 协议；修复 PiP 隐藏、保活不断流、0:00 无音频与杀后台，允许 WebView 音频直连云端/核心引擎 |
| **领域协议清理** | `Packages/OpenLessShared/.../Contract.swift`、`VoiceIPCContract.swift` | 移除互斥 `VoiceCaptureMode`，升级为自动互补采集策略与云端/后处理能力快照协议 |
| **CoreHost 策略对齐** | `CoreHost/src/lib.rs`、`CoreHost/src/voice_intent.rs`、`CoreHost/src/account_sync.rs`、`CoreHost/src/control.rs` | ① 解除普通模式锁死 `ios-sensevoice` 与拦截润色/翻译；② 落地最终 E2EE 白名单（同步风格包、词典/预设/纠错、提供商与密钥、历史/统计；排除并透传保留桌面设置） |
| **键盘入口接线** | `Keyboard/KeyboardViewController.swift`（仅语音接入段） | 对接新的 `KeyboardVoiceCoordinator`，其余打字/剪贴板逻辑不动 |

### 3.3 完整保留不动（稳固基础设施底座）

- **跨端共享内核**：`openless-all/app/crates/openless-core/**`（除非需极小只读过滤钩子，严格保障桌面端零回归）
- **FFI & 存储 & Keychain**：`App/CoreBridge.swift`、`App/BridgingHeader.h`、`CoreHost/include/OpenLessCore.h`、`CoreHost/src/credentials.rs`、`CoreHost/src/recordings.rs`、`CoreHost/src/recording_maintenance.rs`、`CoreHost/src/style_library.rs`、`CoreHost/src/library.rs`、`Packages/OpenLessShared/.../Mailbox.swift`、`AppGroupResolution.swift`
- **本地离线语音引擎**：`Packages/LocalSpeech/**`、`App/Speech/**`、`App/Voice/OLObjCExceptionCatcher.{h,m}`
- **键盘打字引擎**：`Keyboard/DictusEngine/**`、`Keyboard/KeyboardStyle.swift`、`Keyboard/KeyboardClipboardPanel.swift`、`Keyboard/KeyboardClickSounds.swift`、`Keyboard/KeyboardPredictionEngine.swift`、`Keyboard/TranslationArcView.swift`、`Keyboard/LexiconBridge.{h,m}`、`Keyboard/Voice/HostAppResolver.swift`、`Keyboard/Voice/KeyboardOpenURLBridge.swift`、`Keyboard/Voice/KeyboardSpeechRecognizer.swift`
- **领域纯模型（整理移至 `App/Domain/` 复用）**：`App/AccountSettingsDTO.swift`、`App/HistoryModels.swift`、`App/StyleModels.swift`、`App/VocabularyModels.swift`

---

## 4. 整理后的新目录结构（清晰、易测、改一处不动多处）

```text
openless-all/ios/
├── CoreHost/                        # Rust 宿主（保留底座，仅修策略与白名单）
├── Packages/
│   ├── OpenLessShared/              # 领域层：共享值对象、IPC 契约、AudioCapturePort 协议
│   └── LocalSpeech/                 # 出站适配：SenseVoice ONNX（保留）
├── Keyboard/
│   ├── DictusEngine/                # 入站适配：打字与键盘 UI（保留）
│   ├── Application/                 # 应用层：KeyboardVoiceCoordinator（重写）
│   └── Adapters/                    # 出站适配：WebViewAudioCapture / SpeechRecognizer / OpenURL
└── App/
    ├── Domain/                      # 领域 DTO 与纯值对象（无 UI 文案耦合）
    ├── Application/                 # 应用层（全部重写 · 可脱离 UI/硬件单测）
    │   ├── VoiceSessionUseCase.swift
    │   ├── ContentLibraryUseCase.swift
    │   ├── AccountSyncUseCase.swift
    │   └── ProviderConfigUseCase.swift
    ├── Adapters/                    # 出站适配层（CoreBridge / PiP / OnDemandAudio / Speech）
    └── UI/                          # 入站适配层（全部按 8 层骨架重写）
        ├── Shell/                   # L1 持久画布 / L4 原生底栏 / L5 全视口暗遮 / 导航壳
        ├── Design/                  # AppDesign Token / 官方 SVG 与 KubaiIcons
        ├── Components/              # L3 RigidCardContainer / 原位搜索 / 键盘 1:1 预览
        ├── Dialog/                  # L6 DialogAPI（原生 Menu / Action Sheet / 轻输入面板）
        └── Screens/                 # Home / History / Vocabulary / Styles / Market / Settings
```
