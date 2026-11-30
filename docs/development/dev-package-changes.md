# Dev 安装包交付与变化

用户提到“新包”时，按实际交付顺序比较，说明新增行为、修复和验证结果。编译测试及打包仅使用云端；安装与真实编辑器消费需要单独确认。

## iOS 开发测试包：5edb99a6（2026-12-01，分支 `design/mobile-ios-ui-baseline`）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-iOS-Dev-5edb99a6-unsigned.ipa`，208,065,635 字节（未签名真机构建，需使用个人开发者证书重签后安装到 iPhone）。
- 制品对应提交：`5edb99a63affd8e576df5af65b7800cff3b83698`（基于上一交付包 `84bf725c`，累计包含 `fbf772fe`、`f554eaf9`、`5edb99a6`）。
- SHA256：`80f6e607b16cc985c804ad2d9ff6582f749ab0567add0431e4456ed92d532ad9`（已与云端 `SHA256SUMS.txt` 及下载副本逐字节核对一致）。
- 云端构建：[iOS Dev IPA #46463087262](https://github.com/Open-Less/openless/actions/runs/46463087262)（[云端 IPA 制品](https://github.com/Open-Less/openless/actions/runs/46463087262/artifacts/15402207972)）双任务全部通过：`iOS Tests`（6m14s，覆盖 OpenLessShared SwiftPM 契约单测、CoreHost Rust 单测、mobile Core `clippy -D warnings`、离线预测与原生音频测试）与 `iOS Unsigned Device IPA`（22m20s，Xcode 27.1 Release `arm64` 真机编译、`validate-project.py`、`validate-product.py --unsigned-device`、`validate-deployment.py`、`package-ipa.py`）。首轮 [46458740546](https://github.com/Open-Less/openless/actions/runs/46458740546)（`fbf772fe`）`iOS Tests` 通过但 `OpenLess` Swift 编译在 `AccountSettingsView` 参数顺序和 `OpenLessApp` 动画预设 2 处失败，已由 `f554eaf9` 修复，首轮不计为通过。
- 下载校验：在专用临时目录解压后通过 `validate-product.py --unsigned-device` 与 `validate-deployment.py` 全量校验（`OpenLess`、`OpenLessKeyboard`、`onnxruntime` 最高 `iOS 16.0`，`SherpaOnnxC` 最高 `iOS 13.0`，`PlugIns` 仅含 `OpenLessKeyboard.appex`，App Group、图标、Rime、预测词典及 SenseVoice 模型校验一致）；下载临时目录已自动清理。
- 后端与处理管线确认：`CoreHost/src/lib.rs` 直连 OpenLess 官方生产后端（`MarketplaceConfig::production()` + `DEFAULT_SYNC_SERVICE_ORIGIN` = `https://apic.openless.top:9443`）以及 `openless-core` 官方语音/润色/翻译处理管线（`PipelineDictationEngine`、`TranscriptionRouter`、`TextPolisherRouter`、`SharedOmniDictationEngine`），未改动 `openless-all/app` 后端源码。
- 相对上一交付包 `84bf725c` 的主要变更：
  - **修复 GitHub 登录态与云同步持久化、恢复卡死及写操作阻塞**：
    - `CoreHost/src/credentials.rs` 与 `App/CoreBridge.swift`：升级 Keychain 写入碰撞自愈（删除重试 + 明确 OSStatus 错误码）、启动时统一升级 Keychain 条目至 `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`，并新增跨标准/开发者模式的共享 GitHub 账户 Keychain 镜像（`app.openless.ios.corehost.account.v1`），退出/重进与切模式后登录态持续保留；修复 `replace_in_vault` 与 `accounts_and_configuration` 对空字符串凭据的无损往返，消除桌面端快照恢复时的 `replace_and_verify` 校验失配。
    - `CoreHost/src/lib.rs`、`App/AppController.swift`、`App/AccountSettingsView.swift`：启动前自动清理孤立的不可读 `encrypted-sync/protected/*.enc` 缓存（仅在无 `pendingRestore` 且本机包装密钥缺失时执行，不触碰本地数据）；在账户与云同步页处于 `recovery_required` 时提供「重置本机同步状态（保留本机数据）」入口，清除损坏同步日志后自动重载。
    - `CoreHost/src/control.rs`、`CoreHost/src/account_sync.rs`、`App/CoreBridge.swift`：为 GitHub 身份验证增加 6 秒超时与 30 秒离线退避；区分并发只读请求与串行独占写请求，`hasPendingControls` 仅在真实独占写操作期间置位，根治后台账户/风格市场请求导致「保存未完成，请重试」「无法载入翻译目标」「使用此风格无响应」以及语音输入长期提示「配置正在更新」的问题。
  - **统一顶层 `DialogAPI` 弹窗窗口与账户/头像/风格市场本地缓存**：
    - `App/DialogAPI.swift`、`App/OpenLessApp.swift`、`App/OverviewMetricsView.swift`：新增独立顶层 `PassthroughOverlayWindow`（`windowLevel = .alert + 10`）统一承载弹窗、警告吐司与浮层进度卡，确保始终显示在 `.sheet`、详情页、导航栏与底栏之上且非交互提示透传点击；概览最近记录详情页统一并入 `DialogAPI.sheet`；全局隐藏滚动条。
    - `App/AccountSettingsDTO.swift`、`AccountProfileHeader.swift`、`AccountSettings.swift`、`StyleModels.swift`、`StyleLibrary.swift`、`StyleTranslationSettingsView.swift`：为已登录账户信息、GitHub 头像（内存+磁盘）及已安装风格/风格市场/翻译配置建立持久化本地缓存，首进设置与风格市场零「未登录」/缺头像闪烁；翻译目标写入失败改为顶层 `DialogAPI` 提示，不再误覆盖为「无法载入翻译目标」整页报错；AI 风格在标准模式未配文字模型时弹出明确顶层提示，市场已安装风格支持直接激活。
  - **修复底栏闪烁/卡顿、右滑返回底栏消失及开关即时保存**：
    - `App/AppDesign.swift`、`App/StyleLibraryView.swift`、`App/HistoryView.swift`：风格页 3 个分段改为常驻三层 `ZStack`（消除切换重挂载闪烁与跳变）；新增 `NavigationRootObserver` 监听 `UINavigationController` 交互式转场与取消，修复点开「原文」等详情页后右滑返回导致底栏消失的问题。
    - `App/ProductDock.swift`：移除主线程 `layer.render(in:)` 离屏渲染与 80ms 双玻璃交叉淡入，消除底栏展开/收起卡顿与白闪。
    - `App/DeveloperSettingsView.swift`、`App/SettingsView.swift`、`App/AccountSettingsView.swift`：自动润色、管线模式、原生音频增强及自动同步开关均改为拨动即保存与即时生效。
  - **修复 iOS 26 键盘上半部分候选栏模糊并深度优化键盘触控/渲染引擎**：
    - `Keyboard/DictusEngine/DictusChrome.swift`：将候选条与展开候选网格由 SwiftUI `ScrollView` 替换为纯 UIKit `SharpCandidateStripView` / `SharpExpandedCandidatesGridView`，显式禁用 iOS 26 四向 `EdgeEffect` 边缘模糊与滚动条，解决候选条整体高斯模糊问题。
    - `Keyboard/DictusEngine/GiellaKeyboardView.swift`、`KeyView.swift`：禁用键盘 `collectionView` 的 iOS 26 四向 `EdgeEffect`；补齐 `activeTouch` 与 `spaceHoldTouch` 触控归属以优化多指快速连打与空格 2D 光标移动；修正双击 Shift 校验、第二行边缘 `.spacer` 容错、尺寸变更守卫、离窗清理及按键 `layer.shadowPath` 缓存。
  - **移除耗时 UI 检查 CI**：移除 `ci.yml` 的 `ui-motion-browsers` / `ui-motion`、`core-browser-validation.yml` 的 `browsers` 以及 `ci.yml`/`ios-dev-ipa.yml` 的 `test-interface-resources.py`，并同步清理/更新 `openless-all/app/scripts/ci-*.test.mjs` 契约测试。
- 边界与待真机确认项：未签名 IPA 需个人开发者证书重签后安装；真机 iOS 26 下重启/切模式后的 Keychain 登录态保持、云端替换本机恢复流程、顶层警告展示层级、右滑返回底栏稳定性以及候选条清晰度与键盘打字手感需真机安装实测确认。

## iOS 开发测试包：84bf725c（2026-11-30，分支 `design/mobile-ios-ui-baseline`）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-iOS-Dev-84bf725c-unsigned.ipa`，207,948,327 字节（未签名真机构建，需使用个人开发者证书重签后安装到 iPhone）。
- 制品对应提交：`84bf725c41cd5fbc882b25cbee64bb6a2be429df`（基于上一交付包 `b556313a`，累计包含 `a83e2b76`、`84bf725c`）。
- SHA256：`9dea5fa3e5cf15e14e309c796d8258b2bb5ad6af61b83f72c7454364d3049d01`（已与云端 `SHA256SUMS.txt` 及下载副本逐字节核对一致）。
- 云端构建：[iOS Dev IPA #46442988970](https://github.com/Open-Less/openless/actions/runs/46442988970)（[云端 IPA 制品](https://github.com/Open-Less/openless/actions/runs/46442988970/artifacts/15391269327)）双任务全部通过：`iOS Tests`（11m54s，覆盖 OpenLessShared SwiftPM 契约单测、CoreHost Rust 单测、mobile Core `clippy -D warnings`、中英文资源与离线预测/原生音频测试、`openless-all/app` 零修改校验）与 `iOS Unsigned Device IPA`（21m19s，Xcode 27.1 Release `arm64` 真机编译、`validate-project.py`、`validate-product.py`、`validate-deployment.py`、`package-ipa.py`）。首轮 [46438255123](https://github.com/Open-Less/openless/actions/runs/46438255123)（`a83e2b76`）因键盘扩展 `hasDictationKey` 只读重写与 `currentProposalGeneration` 类型不匹配失败，不计为通过。
- 下载校验：ZIP 573 个条目完整无损；`PlugIns` 仅含 `OpenLessKeyboard.appex`；主 App（`app.openless.ios` `0.1.0 (16)`）与键盘扩展（`app.openless.ios.keyboard`）均为 `MinimumOSVersion = 16.0`；键盘扩展包含 `NSMicrophoneUsageDescription`、`NSSpeechRecognitionUsageDescription`、`Rime/build/pinyin_simp.table.bin` 与 `Prediction/lexicon.sqlite3`，主 App 包含 `SenseVoice/model.int8.onnx` 与 `Licenses/Dictus-iOS-LICENSE.txt`、`Licenses/ios-keyboard-dictation-LICENSE.txt`、`Licenses/GlobalRefresh-PiP-NOTICE.txt`；本机临时下载目录与外部参考仓库克隆目录均已清理。
- 相对上一交付包 `b556313a` 的主要变更：
  - **修复「风格市场 / 我的风格 / 翻译目标」导航布局异常**：移除 `OpenLessApp` 包裹风格 Tab 的外层 `NavigationStack` 与 `StyleLibraryView` 的 `GeometryReader` 3 页横向 `HStack` 轨道，三个分段各自拥有独立的 `NavigationStack` + 原生滚动容器，大标题与下拉/内容排版对齐「词典」「历史」。
  - **直接移植 Dictus iOS 键盘引擎与交互 Chrome**：新建 `Keyboard/DictusEngine/` 直接移植 `getdictus/dictus-ios`（MIT）原生 UIKit 按键引擎（`GiellaKeyboardView`、`DictusKeyView`、`DictusKeyOverlayView`、`DictusLongPressCursorMovementController` + `TrackpadCursor`、`DictusTheme`、`KeyPlaneGeometry.apple`、`DictusKeyboardHeightProvider`）与 SwiftUI 顶栏/录音层（固定 52pt 顶栏、`DictusMicPill` + `DictusHalo`、30 柱 `KeyboardWaveformView`、`OpenLessRecordingOverlay`）；保留 OpenLess Rime 中文全拼、离线预测、`UILexicon` 与词典同步。删除左侧 OpenLess 图标、右侧收起键盘图标、帮写 UI 及会顶起键盘高度的 `noticeBanner`（所有提示改为固定 52pt 顶栏内联显示，零高度跳动）。
  - **统一「原文 / 翻译」二级子菜单与语音位置互换**：合并「原文与润色」「翻译」为单个带二级子菜单的胶囊按钮，紧贴语音按钮前；支持菜单内一键或设置中在「顶栏 / 键盘右下角」间互换位置，并设置 `hasDictationKey = true` 隐去 iOS 系统原生右下角听写按钮。
  - **修复语音交接报错与手势拦截**：`Mailbox.requestHostVoice(..., supersedeActive: true)` 与 `AppController.receiveHostActivation` 允许新的用户点按/长按请求直接接管残留激活，消除「无法创建录音请求，请稍后重试。」；彻底移除「输入位置已变化，结果保留在主应用供复制。」拦截与提示，回切时直接写入当前焦点输入框；移除「请轻点麦克风以连接 OpenLess」阻塞，点按与长按麦克风均可直接进入录音或自动连接。
  - **从零重写两套语音采集通道**：Mode 1 `KeyboardWebViewAudioCapture` 按 `stephancill/ios-keyboard-dictation`（MIT）重写（`viewDidLoad` 预挂载 1×1 `WKWebView`、`navigator.audioSession.type = 'play-and-record'`、延迟创建 `AudioContext`、`ScriptProcessorNode` 16kHz PCM、1s 原生心跳 + 3s 看门狗、进程终止重载、修复 `@MainActor @Sendable` 权限回调签名），`KeyboardSpeechRecognizer` 补齐离线 `SFSpeechRecognizer` 回退；Mode 2 `PiPCoexistenceAdapter` 与 `ExperimentalPiPKeepAlive` 按 `Yoroin/GlobalRefresh-PiP` 重写（原生 300×0.1 VideoCall PiP、有界就绪轮询、`didStart` 后再安装共存/隐藏控件、`setAllowHapticsAndSystemSoundsDuringRecording(true)`、主 App 前台自动武装保活）；「开源许可 → 特别鸣谢」补充 `ios-keyboard-dictation`（MIT）。
- 边界与待真机确认项：未签名 IPA 需个人开发者证书重签后安装；iOS 系统底部键盘下巴（`UIInputViewController` 之外的私有区域）不支持第三方键盘绘制自定义按钮，因此通过 `hasDictationKey = true` 隐藏系统听写键并提供顶栏 / 键盘右下角位置互换；真机 iOS 26 下 WKWebView 采集与离线识别回退、PiP 自动保活共存与免跳转体验、Dictus 键盘中英打字手感需真机实测确认。

## iOS 开发测试包：b556313a（2026-11-30，分支 `design/mobile-ios-ui-baseline`）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-iOS-Dev-b556313a-unsigned.ipa`，207,835,001 字节（未签名真机构建，需使用个人开发者证书重签后安装到 iPhone）。
- 制品对应提交：`b556313acc8b139cacf6e137fbcbcd5379478839`（基于上一交付包 `9b703108` / `18f067fb`，累计包含 `b6625d85`、`6f7a6c4b`、`b556313a`）。
- SHA256：`e3f5d501f1b066d2f096fb6d417db132ee7db3a875015dbd397f6d8f4cab5dfa`（已与云端 `SHA256SUMS.txt` 及下载副本逐字节核对一致）。
- 云端构建：[iOS Dev IPA #46420789974](https://github.com/Open-Less/openless/actions/runs/46420789974)（[云端 IPA 制品](https://github.com/Open-Less/openless/actions/runs/46420789974/artifacts/15379753657)）双任务一次全部通过：`iOS Tests`（6m6s，覆盖 OpenLessShared SwiftPM 契约单测、CoreHost Rust 单元测试、mobile Core `clippy -D warnings`、中英文资源与离线预测/原生音频测试、`openless-all/app` 零修改校验）与 `iOS Unsigned Device IPA`（19m9s，Xcode Release `arm64` 真机编译、`validate-project.py`、`validate-product.py`、`validate-deployment.py`、`package-ipa.py`）。中间提交 `b6625d85`（`#46408992384`）未单独交付、`6f7a6c4b`（`#46414738250`）应需求补充已主动取消，均不计为交付包。
- 下载校验：ZIP 572 个条目完整无损；`PlugIns` 仅含 `OpenLessKeyboard.appex`；主 App（`app.openless.ios` `0.1.0 (16)`）与键盘扩展（`app.openless.ios.keyboard`）均为 `MinimumOSVersion = 16.0`；键盘扩展包含 `NSMicrophoneUsageDescription`、`NSSpeechRecognitionUsageDescription`、`Rime/build/pinyin_simp.table.bin` 与 `Prediction/lexicon.sqlite3`，主 App 包含 `SenseVoice/model.int8.onnx` 与新增的 `Licenses/Dictus-iOS-LICENSE.txt`；本机临时下载目录与外部参考克隆目录均已清理。
- 相对上一交付包 `9b703108` 的主要变更：
  - **底栏、避让、切换方向与动效修复（`b6625d85`）**：底栏恢复 iOS 26 官方原生双 `UITabBar` 宿主（62pt 高度与原生横滑透镜，移除 `CIGaussianBlur`）；移除失效的 `DockSafeAreaBridge`，改为 `@Environment(\.productDockClearance)` 修复全站 `+`/`🔍` 掉入底栏下方问题；「我的风格 → 风格市场 → 翻译目标」改为 3 页横向平铺轨道修复滑动方向相反问题；收紧 `ProductMotion` 时长与按钮弹簧曲线对齐 iOS HIG；精简英文分段标签消除省略号截断。
  - **PiP 方案 A 重构、死占麦修复与 WebView 通道优化（`6f7a6c4b`）**：清理 `AVSampleBufferDisplayLayer` 残余与 `shouldProhibitBackgroundAudioPlayback = true`，恢复与 `GlobalRefresh-PiP` 对齐的 `VideoCall` PiP（私有 Hook 失败自动降级、开启 `backgroundKeepAlive` 时源视图常驻挂载、前台 0 Hz）；`AudioCapture.stopHardware` 补齐 `engine.reset()` 立即释麦，`NoJumpAudioSession` 改为方案 A 后台会话配 180 秒有界闲置自动释放；静默闪跳补齐 `originalTarget` 租约看门狗并移除 `KeyboardViewController.stopForDestinationChange()` 对 `activeHostActivationID` 的停麦豁免，根治切框/收起后后台死占麦克风；`WKWebView` 首帧超时放宽至 4.0s 并改为键盘存活期热复用（停麦立刻断轨熄灯）。
  - **全站空状态与加载项彻底整改（`6f7a6c4b`）**：清除 `AccountSettingsView`、`StyleLibraryView`、`VocabularyView`、`OpenLessApp` 全部竖排大菊花 `ProgressView("...")` 独立卡片；「账户与云同步」首次加载接入 `DelayedLoadingGate` 骨架屏，行操作改为右侧内联小菊花 + 20 秒超时与即时取消；修复 `StyleTranslationSettingsView` 在原生 `List` 内的嵌套卡片骨架与 `OverviewMetricsView`、`HistoryView`、`StyleLibraryView` 首载/搜索状态闪烁。
  - **迁移封装 Dictus 风格原生键盘 UI + 右下角原生麦隐藏 + iOS 26 编辑删除与开源鸣谢（`b556313a`）**：参考外部 `getdictus/dictus-ios`（MIT，含 `giellakbd-ios` 架构）提炼封装 iOS 26/16–25 按键视觉（10pt 圆角、无重影键帽、精准字号与 `-2pt` 小写视觉偏移、10 单位 QWERTY 行距、连续弧颈按键放大气泡、空格触控板隐藏键帽标签、`0.5s / 0.1s / 0.35s` 原生删词节奏、`UIInputView` 透明防闪灰），叠加 OpenLess 自有中文全拼与离线联想；设置 `hasDictationKey = true` 隐藏系统原生右下角听写按钮，并在「键盘布局与反馈」新增「语音按钮位置」（顶栏 / 键盘右下角）；按 iOS 26 系统设置落地 `TopBarEditToggleButton`（液态玻璃「编辑」胶囊 ↔ 实心蓝圆白勾 `✓`）到「翻译目标」（配下方蓝字「添加目标语言」分组行）与「我的风格」（编辑态红圆减号 `⊖` + 右侧圆角红底「删除」触发 Peel 离场与撤销）；在「开源许可」新增「特别鸣谢」并附 `Dictus-iOS-LICENSE.txt`（MIT）。
- 边界与待真机确认项：未签名 IPA 需个人开发者证书重签后安装；真机 iOS 26 下 PiP 方案 A 后台免跳转录音与 180 秒自动释麦、`WKWebView` 连续热复用、`hasDictationKey = true` 隐去原生麦标与顶栏/右下角双位置切换、新键盘中英文手感及 iOS 26 编辑删除交互需真机实测确认。

## iOS 开发测试包：9b703108（2026-11-30，分支 `design/mobile-ios-ui-baseline`）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-iOS-Dev-9b703108-unsigned.ipa`，207,666,938 字节（未签名真机构建，需使用个人开发者证书重签后安装到 iPhone）。
- 制品对应提交：`9b70310874c0ae5da922a7833e8013134495ddbd`（基于上一交付包 `5f2a63a6` / `b9f23de7`）。
- SHA256：`dfb4ed02809d1e0ce2a720821d04fb12520c6c988a71fa7b8b7e0f5d30d8a73a`（已与云端 `SHA256SUMS.txt` 及下载副本逐字节核对一致）。
- 云端构建：[iOS Dev IPA #46402340331](https://github.com/Open-Less/openless/actions/runs/46402340331)（[云端 IPA 制品](https://github.com/Open-Less/openless/actions/runs/46402340331/artifacts/15370669021)）双任务一次全部通过：`iOS Tests`（11m45s，覆盖 OpenLessShared SwiftPM 契约单测、CoreHost Rust 单元测试、mobile Core `clippy -D warnings`、中英文资源与离线预测/原生音频测试、`openless-all/app` 零修改校验）与 `iOS Unsigned Device IPA`（15m41s，Xcode 27 Release `arm64` 真机编译、`validate-project.py`、`validate-product.py`、`validate-deployment.py`、`package-ipa.py`）。
- 下载校验：ZIP 571 个条目完整无损；`PlugIns` 仅含 `OpenLessKeyboard.appex`；主 App（`app.openless.ios` `0.1.0 (16)`）与键盘扩展（`app.openless.ios.keyboard`）均为 `MinimumOSVersion = 16.0`；键盘扩展包含 `NSMicrophoneUsageDescription`、`NSSpeechRecognitionUsageDescription`、`Rime/build/pinyin_simp.table.bin` 与 `Prediction/lexicon.sqlite3`，主 App 包含 `SenseVoice/model.int8.onnx`；本机临时缓存与下载目录已清理。
- 相对上一交付包 `5f2a63a6` 的主要变更：
  - **v15 视觉与交互基线落地（20 项真机实测问题整改 + 模拟器终稿细调）**：对齐 iOS 26 官方尺寸与分组底色、顶级 Tab 34pt 大标题、44pt 顶栏玻璃圆钮、52pt 设置行高与 Kubai 双色矢量图标、卡片原位缩放全屏详情（含右滑与下拉跟手返回及 `DockSafeAreaBridge` 仅作用于根列表页修复底部主操作按钮过高问题）、翻译目标编辑态减号移除按钮、词典新增/编辑切换为 `DialogAPI.prompt` 居中弹窗、概览趋势指标菜单切换为 `DialogAPI.menu` 右侧勾选对齐、移除概览最近记录「全部」入口、居中纯蓝「撤销」胶囊及共享容器原位展开/收回搜索栏。
  - **键盘稳定性与发热治理（#10 / #18）**：新增 ObjC 桥接 `LexiconBridge.{h,m}` 修复 Swift 6 `@MainActor` 后台 XPC 回调导致的键盘闪退；清除空闲心跳定时器、统一邮箱与前台 PiP 定时器守卫并消除列表滚动每帧状态写入。
  - **端到端加密云同步与后端审查修复（#11 / #14 / #17 + GPT 6.2SOL 19 项修复）**：在 iOS `CoreHost` 启用 `openless-core` 完整 E2EE 云同步并打通桌面端互通；修复恢复优先启动与 `blocked_startup`（P0-1）、桌面 Omni 元数据与 ASR/LLM 顺序保真（P0-2）、Mode 2 PiP 闲置回切保活（P0-3）、单事务原子 Keychain `Vault::update`（P0-4），以及 `CoreBridge` 取消看门狗、风格市场独立三态加载与重试、翻译目标独立加载与乐观重排、键盘首击路由短路径、GitHub 冷启非破坏性 403/5xx/断网分类与离线缓存重验、OAuth 轮询对账与无会话同步事件转发、自定义同步登出、按 Tab 归属的 Dock 显隐、交互式收起键盘联动搜索栏与概览跨日缓存失效等 11 项 P1 与 4 项 P2。
  - **6 项 UX 专项打磨**：统一 7 条标准缓动曲线 token 与减弱动态回退；全站 4pt 网格同心连续圆角（`sheet 28 / card 24 / panel 20 / control 12 / inner 8 / chip 4`）；补齐音频 DSP 滑块与 EQ `.monospacedDigit()` + 不换行空格；统一 4 档空状态并修复词典/开发者设置无限转圈；落地 300ms/500ms 延迟骨架屏门控、顶部确认吐司、右上角浮层进度卡、乐观切换、预留高度 AI 重新润色卡与键盘分阶段处理文案；新增基于 Metal 的 3D 圆柱卷曲撕页删除动效（`DeletePeelEffect.swift`，含邻项磁吸回弹、撤销即刻中止、3 并发上限及减弱动态淡出回退）与键盘候选/帮写预览可打断连续转场。
- 边界与待真机确认项：未签名 IPA 需个人开发者证书重签后方可在真机安装；真机端 Mode 1/Mode 2 语音录制、E2EE 云同步跨端端到端实测与 Metal 撕页删卡真机帧率需安装后实测确认。

## iOS 开发测试包：5f2a63a6（2026-11-30，分支 `design/mobile-ios-ui-baseline`）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-iOS-Dev-5f2a63a6-unsigned.ipa`，206,411,894 字节（未签名真机构建，需使用个人开发者证书重签后安装到 iPhone）。
- 制品对应提交：`5f2a63a6e67067e371633a8ef59e480888d9d43c`（基于 `beta` `d0b4236b` 与设计基线 `63a24061`）。
- SHA256：`cf20b6c7840cabfb664882285b43de1e6a60e2010ca0d0a5e85248ad42bab957`（已与云端 `SHA256SUMS.txt` 及下载副本逐字节核对一致）。
- 云端构建：[iOS Dev IPA #46365133046](https://github.com/Open-Less/openless/actions/runs/46365133046)（[云端 IPA 制品](https://github.com/Open-Less/openless/actions/runs/46365133046/artifacts/15352154353)）双任务全部通过：`iOS Tests`（OpenLessShared SwiftPM 契约单测、CoreHost Rust 单测、mobile Core clippy、中英文资源与离线预测/原生音频测试、`openless-all/app` 未改动检查）与 `iOS Unsigned Device IPA`（Xcode 27.1 Release `arm64` 真机编译、`validate-project.py`、`validate-product.py --unsigned-device`、`validate-deployment.py`、`package-ipa.py`）。首轮 [46363600818](https://github.com/Open-Less/openless/actions/runs/46363600818)（`08707d77`）因两处 Swift 6 编译错误及只读 `openless-core` 的 Rust 1.99 `collapsible_if` 告警失败，不计为通过。
- 下载校验：ZIP 571 个条目完整无损；`PlugIns` 仅含 `OpenLessKeyboard.appex`（已移除 `OpenLessRecordingWidget` 与 `NSSupportsLiveActivities`）；主 App（`app.openless.ios` `0.1.0 (16)`）与键盘扩展（`app.openless.ios.keyboard`）均为 `MinimumOSVersion = 16.0`；键盘扩展包含 `NSMicrophoneUsageDescription`、`NSSpeechRecognitionUsageDescription`、`Rime/build/pinyin_simp.table.bin` 与 `Prediction/lexicon.sqlite3`，主 App 包含已校验的 `SenseVoice/model.int8.onnx`；本机未执行任何 Xcode/Cargo 编译，下载临时目录已自动清理。
- 相对基线 `63a24061` 的主要变更：
  - **主 App 前端重构（任务一）**：基于 v14 设计稿完成 5 Tab 伴侣应用高保真重构，落地 iOS 26 原生 Liquid Glass（`.glassEffect`）与 iOS 16–25 / 降低透明度一致回退、统一可编程 `DialogAPI`（确认框、输入框、角落形态菜单、中层模糊抬起卡片菜单、序列化+后台任务保护的 4.5 秒可撤销删除条）、Kubai Line 双色/线框矢量图标，移除应用内录音卡、试用键盘、`HostVoiceActivationView` 与 `RecordingWidget`；概览补齐 2×2 今日指标、7/30 天交互柱状图与日均、18 周 5 档年度热力图与最近 3 条记录，词典补齐对称底部 `+`/搜索球与多选批量删除，设置聚合账户卡与统一「键盘布局与反馈」子页并在开发者模式接入双模采集诊断。
  - **键盘重构与双模免跳转语音底层（任务二）**：移除 `KeyboardKit` SwiftUI 视图与独立语音面板，改用纯 UIKit `NativeKeyboardCanvasView`（中/英/数字/符号布局、有序多指 rollover、12pt 边缘容错、气泡与长按候选、44pt 统一顶栏工具/候选/实时语音波形条、空格+集成麦克风胶囊）；接入 `UILexicon` + `UITextChecker` + `OLRimeSession` + SQLite 离线预测/纠错；落地模式 1（iOS 26+ 隐藏 1×1 `WKWebView` `getUserMedia` + `AudioWorklet` 16kHz PCM + iOS 26 `SpeechAnalyzer` / 2 MB 有界 App Group PCM 中继 + 按系统版本熔断）与模式 2（iOS 16–26 `AVSampleBufferDisplayLayer` 内联自动 PiP + 私有 Hook 解耦 + 静默闪跳回切）。
  - **GPT 6.2SOL 全量审查与修复**：修复 4 项 P0（移除过期 `OpenLess.xcodeproj`、静默回切目标/上下文绑定防误写、按住空格/麦手势归属权、清空历史仅删确认快照 ID）与 13 项 P1（先提交拼音再冻结目标、终态幂等停麦与断流超时、Mode 1B 宿主空闲校验与晚发错误不重启、AudioWorklet `flush` 握手与严谨 EOF、Mode 2 严格等待首帧 PCM 再回切、PiP 音频租约超时收敛、`DialogAPI` 并发与 sheet/overlay 生命周期隔离、有序多指与按住隔离、UI 测试选择器刷新），并修复 `WKNavigationDelegate`/`WKUIDelegate` `@MainActor @Sendable` 签名与 `LiquidGlassSubpageNavBar` 尾随槽重载。
- 边界与待真机确认项：未签名 IPA 需重签后方可在真机安装；模式 1 在 iOS 26+ 键盘扩展内 `WKWebView` `getUserMedia` / 权限弹窗 / Jetsam 内存水位、模式 2 真机 PiP 自动切入与锁屏/来电中断恢复，以及 XCUITest 真机/模拟器交互验收仍需在真机/模拟器实测确认。

## Windows Iced 框架 Demo（2026-11-29，独立实验）

- 独立分支 `experiment/iced-windows-probe`，目录 `experiments/iced-windows`。这是首份 Windows Iced mock 迁移实验，与下方 macOS Tauri 开发包分别记录。
- 实际系统能力：Iced 原生多窗口、Win32 全局快捷键、非激活语音浮窗、Unicode SendInput、取消、目标窗口/原生输入控件保护、选区替换、问答窗口与退出清理。识别/润色/回答与历史数据为 mock；未连接生产配置或账户。
- [首轮 34ae9b56](https://github.com/Open-Less/openless/actions/runs/46236064076) 编译及两项状态机测试通过；烟测按标题查找浮窗失败。随后改用应用记录的实际 HWND，不将首轮记作通过。
- [第二轮 9b9d4ada](https://github.com/Open-Less/openless/actions/runs/46236415843) 七组桌面检查通过，在问答窗口主动取得前台焦点处失败。
- [aaf7a973](https://github.com/Open-Less/openless/actions/runs/46236960442) 修复问答窗口焦点后，两项状态机测试及九组真实桌面烟测全部通过。安装复制和两种快捷方式通过；安装检查在比较正反斜杠不同的路径时失败，不将该轮记作全部通过。
- [d101bed4](https://github.com/Open-Less/openless/actions/runs/46237577434) 修正路径比较与自定义安装目录的卸载默认路径；桌面烟测仍通过。在英文 Windows 的中文安装目录下，`WScript.Shell` 创建快捷方式失败，未记作可交付安装包。
- 实际交付源码 `7c18ce5377781e1d0712f36dcc6d530626a3b085`：[最终云端运行](https://github.com/Open-Less/openless/actions/runs/46238069303)成功；格式检查、两项状态机测试、九组真实桌面烟测、九项安装/卸载检查全部通过，云端临时编译/下载目录清理成功。安装检查使用 Windows PowerShell 5.1，覆盖含空格/中文的目录、重装、从实际快捷方式启动、卸载正在运行的 Demo 与额外文件保留。
- 此包已包含当前用户安装/卸载、桌面/开始菜单快捷方式和 Windows 应用卸载条目；使用支持 Unicode 的 `Shell.Application` 快捷方式接口，已修复早期制品中的问答窗口未主动聚焦和中文安装路径错误。
- 文件：`/Users/lvbaiqing/Downloads/OpenLess-Iced-Windows-x64-7c18ce53.zip`，1,991,630 字节；[云端 Demo 压缩包](https://github.com/Open-Less/openless/actions/runs/46238069303/artifacts/15300484833)。ZIP SHA256：`cdc0c84708b69fb03e4009b645f163b228307fc844068b5e53db6628c6fb36ba`。
- 包内 exe：4,761,600 字节，Windows x64；SHA256：`846610aa47078d90a25eceed2f73e50eebdbbf28b84526480697abc9f6cb2fae`。下载后 ZIP 完整性、包内十个文件、源码 SHA、exe 哈希及 PE 架构均已核对。本机没有构建或运行 Windows exe。
- [逐项结果、JSONL、截图与构建证据](https://github.com/Open-Less/openless/actions/runs/46238069303/artifacts/15300777910)保存在对应云端制品中，保留期 14 天。本机只保留最终 ZIP 与本简明记录，本轮下载/监视临时文件已清理。
- 边界：Windows 云端 WinForms 外部文本框的实际文字消费不等于所有编辑器兼容。浏览器 DOM 焦点/同 HWND 光标位置、输入法、混合 DPI、管理员目标与生产并发队列等，见 `experiments/iced-windows/TEST-MATRIX.md`。未做 Tauri 同机同场景资源对照，不据单次内存样本声称迁移收益。

## 最新开发包：883836da（2026-11-29）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Dev.1-883836da-macOS-arm64.dmg`，38,585,161 字节。
- 构建提交 `883836da2579f76e77309721d6e88132909f0fcb`，来自临时分支 `fix/dictation-material-position`。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46233072867)
- SHA256 `7b064fd3a67b56d2611cbcdbdab85cac87fd2ef2ba0e11baf292996eccdc0bd1`。DMG 完整性校验通过，下载文件与交付文件逐字节一致。安装和应用内验收未执行。

相对上一份 `5b855d02` 开发包：

- 独立 Ask Anything 暂时不可用：隐藏主界面中的相关设置入口，原生窗口打开、快捷键触发和会话请求使用已有统一可用性闸门拒绝；保留配置和数据。
- 解释此前教程不自动出现的原因：已配置或完成过引导的安装直接进入主界面，新增说明位于引导后面的快捷键页。现在在概览标题旁提供“重新打开入门引导”，并将两项新功能说明移到引导首页；原权限页入口保留。
- 修复截图中权限开关保存时的整组置灰闪烁及迟滞反馈：点击后立即更新本地受控状态，保存期间拦截重复操作且保持外观，失败时读回真实权限；原页选区所需的前置权限仍然限制开启。
- 保留权限控制的独立测试入口，增加反复开启/关闭、持久化、延迟保存与失败恢复回归；同时调整 Ask 暂时隐藏及新教程入口的断言。本轮没有执行浏览器测试或完整 CI，只构建当前 macOS 开发包。

## 上一份开发包：5b855d02（2026-11-29）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Dev.1-5b855d02-macOS-arm64.dmg`，39,300,299 字节。
- 构建提交：`5b855d0264d21ad71d0e76fd676b93627a90fe0b`，临时分支 `fix/dictation-material-position`，未合并统一分支。
- SHA256：`3b687b563128e7e3523c4628527e4947e3b2cbeecc1caed9b7fd3b5cab4a68bb`。
- [macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46228861018)成功，任务用时 11 分 26 秒；前端类型检查、前端打包、生产 Rust 编译及 DMG 打包完成。
- DMG 完整性校验通过，Downloads 文件与云端下载源的大小及 SHA256 一致；专用下载目录和本轮监视日志已清理。未安装或启动应用。

### 相对 1dec151d：语义素材位置、教程与意图重构 1.6

相对实际上一份 `1dec151d` 开发包，仅处理本轮明确要求：

- 教程的快捷键介绍页补充自动风格和自动插入素材。新配置与缺失字段默认开启素材收集；已有明确关闭的设置继续保留。
- 素材规则是系统提示词：先理解整段话、用户目标和素材的表达作用，再结合采集时间及前后语音选择位置。文字、图片及文件的标记均允许移动和调整顺序，完整且唯一即可，不再把复制坐标或采集顺序作为硬性约束。
- 模型请求附带完整复制文字、受支持文本文件内容、采集时间、录音总时长和附近语音。修复普通提示词 16,000 字符上限可能截掉末尾文字素材的问题；仍转义原始转写标签。新增捕获真实 HTTP 请求体的回归用例，检查长报错的尾部以及系统级定位规则。
- 支持音频与文本的批量多模态请求也提供文字素材及位置协议。专用转写模型只负责识别，不伪称它会理解素材；无润色请求或模型协议失败时，仍按采集位置恢复素材。图片二进制没有发给文字模型，模型只能依据语音和采集线索定位，不能宣称已阅读截图。
- “专为构建而生”升级至 1.6.0：要求重建目的、因果、条件、先后关系和改口后的有效要求，附两个正文示例，避免只分段。保留旧版 1.5.0 作为已交付迁移基线，仅自动升级可确认未修改的旧内置风格，保留用户编辑。
- 当前轻量素材契约、风格源文件一致性检查及 23 项比较报告脚本测试通过。新增 Rust HTTP/语义位置回归尚未执行。完整 CI、真实模型语义效果和真实编辑器插图体验尚未验证；本轮仅构建当前 macOS 开发包。
- 首次打包 [46228349514](https://github.com/Open-Less/openless/actions/runs/46228349514) 在 `e1b7d602` 的前端类型检查失败：教程新增翻译被后置的默认语言展开覆盖。已在 `5b855d02` 修正展开顺序，并仅重新构建 macOS arm64：[46228861018](https://github.com/Open-Less/openless/actions/runs/46228861018)。失败轮次不记录为成功。

## 上一份开发包：1dec151d（2026-11-29）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Dev.1-1dec151d-macOS-arm64.dmg`，39,272,756 字节。
- 构建提交：`1dec151dd12a76217d9112b4d380b31c7a58d575`，临时分支 `fix/dictation-material-position`；没有合并统一分支。
- SHA256：`60810a17b2ddf5ebbde0369122632ef3272b1e91a59868876e362ee69b4a4ec0`。
- [macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46222315189)成功；打包任务用时 17 分 44 秒。仅构建当前交付平台，没有为取包追加完整 CI。
- 下载后 DMG 完整性校验通过，Downloads 文件与下载源逐字节哈希一致；专用下载临时目录已清理。未替用户安装或启动应用。
- 相对上一份 `ef71e1e5`：素材标签不再显示数量；复制时记录当前流式文字位置并立即刷新，后续语音接在素材后；文字素材及支持的 UTF-8 文本文件提供给润色模型，素材原样还原。详细行为和定位边界见下方。

## 更早开发包：ef71e1e5（2026-11-29）

- 文件：`OpenLess-2.0.3-Dev.1-ef71e1e5-macOS-arm64.dmg`，位于用户 Downloads。
- 对应提交：`ef71e1e5355ab177cec7b34a1594eec3aea973f2`；应用标识 `com.openless.app`，Apple Silicon。
- SHA256：`d6131784fc38c398877de163d180440a7720b6964d6b9f416a0d0c3ae3e88d32`。
- 相对前一份 Dev：修复图片素材交付时原目标应用不可激活仍覆盖用户新剪贴板的问题。现在返回目标错误，将完整结果及素材路径保存在失败历史，供用户恢复。
- 该轮已包含录音期间从系统剪贴板采集文字、图片和文件，完整保留多行文本，以及原目标/原位置保护、进程素材副本清理、选区润色风格记录和桌面 Ask 入口修复。
- 此包素材仍按采集时间与句子线索定位，润色模型看不到后来加入的文字素材；它不包含下述新行为。
- 验证：[macOS CI](https://github.com/Open-Less/openless/actions/runs/46183954223)、[云端打包](https://github.com/Open-Less/openless/actions/runs/46183959744)成功；9 项素材交付回归通过；下载后的镜像完整性、应用身份、arm64 架构和代码签名已核对。没有替用户安装或启动。

## 1dec151d 包含的功能变更：流式素材位置与润色输入

相对 ef71e1e5：

本次功能范围仅限：素材标签去掉数量、复制内容在当前流式文字位置出现并保留后续语音顺序、让润色模型读取文字素材。位置标记、输出还原和失败回退是实现上述行为所需的内部处理。整体整理用于核对已有交付与记录，不作为追加架构调整、其他功能、平台适配或 CI 改造的依据。开发版先交付当前 macOS 包，完整 CI 等用户明确要求提交时再运行。

- 素材提示由“素材 1”等带数量的标签统一改为“素材”，保留过大、采集失败反馈。
- 复制时记录当前已识别语音的字符位置，并主动刷新流式原文；暂停说话也能显示素材。后续语音继续出现在素材之后，不再将这个已知位置移动到附近句末。
- 文字素材及支持的 UTF-8 文本文件作为参考内容送入用户配置的润色模型。图片和 PDF 的字节不发送给文字润色模型。
- 用位置标记保护素材；模型输出须完整保留标记且顺序一致，最终原样还原复制的内容。标记丢失、重复或乱序时回退到包含全部素材的原文，避免漏掉报错。自定义纠错及中文转换只作用于语音文字。
- 素材收集继续使用现有 100ms 轮询；定位以检测到复制时已经显示的识别文字为准，不承诺对尚未被识别的声音精确定位。没有流式识别文字时，当前位置为开头。
- 对含素材的润色输出，先等待完整标记校验再显示最终润色结果；录音过程中的素材预览实时刷新。

开发版按用户要求只做必要的逻辑检查和当前交付平台构建，先交付预览；完整 CI 等用户明确要求提交时再运行。

- 临时开发分支 `fix/dictation-material-position`，制品源码 `1dec151d`；未合并统一分支。
- [46221510335](https://github.com/Open-Less/openless/actions/runs/46221510335) 在 `2662bd76` 的两套完整 Core、Chromium/WebKit 和 macOS 素材采集/原生胶囊任务通过。用户要求缩小验证范围后已取消整轮，Windows 未完成；Linux X11 回归 2 通过/1 失败，失败点为 Xvfb 的 CLIPBOARD/XFixes 初始化，不能记录为全绿；没有追加重跑。
- [46222315189](https://github.com/Open-Less/openless/actions/runs/46222315189) 已成功打出当前 macOS arm64 开发包；真实制品与哈希见本文件开头。构建成功及上述测试不替代用户安装后对真实目标编辑器的试用反馈。

## 已整理但不属于上一个 macOS 制品的源码工作

统一分支先前已收口到 `7f68ebf21eb3ed71796fd2b752df67c42ff3dfa9`：Linux X11 大剪贴板传输增加空闲租约和窗口销毁回收；严格 clippy、CI 契约与 3 项真实 X11 回归在 [46189337878](https://github.com/Open-Less/openless/actions/runs/46189337878) 成功，Linux 任务 5 分 31 秒。Core 两种配置并行降低一次实测关键路径，但这属于 CI 改进。后续说明安装包时，不把这些 Linux/CI 改动误称为 macOS 新功能。
