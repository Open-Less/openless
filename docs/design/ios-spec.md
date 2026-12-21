# OpenLess iOS 架构、前后端与键盘参考规格书

> [!IMPORTANT]
> **原生 iPhone 产品规范唯一入口已切换为 Duo v2**：[ios-iphone-duo-design.md](./ios-iphone-duo-design.md) · 独立交互展示稿 [ios-iphone-duo-design.html](./ios-iphone-duo-design.html)（展示稿仅作交互对照，不代表客户端已实现）。本文保留键盘离线引擎、上游物料、许可风险与历史分层基线参考；凡导航、侧栏页面操作槽、独立 `+` 展开、无手动刷新（纯状态驱动）、全宽键盘几何、`#1680` 恢复与验收条款与 Duo v2 冲突者，**一律以 Duo v2 为准**。

- **覆盖范围**：主应用（`openless-all/ios/App`）、键盘扩展（`openless-all/ios/Keyboard`）、共享领域包（`openless-all/ios/Packages/OpenLessShared`）、Rust 核心宿主（`openless-all/ios/CoreHost`）。
- **历史交互原型参考**：[mobile-ui-wireframe.html](./mobile-ui-wireframe.html)（保留旧版 32 项动效标记与 P01–P16 基线示意，非当前产品唯一规范入口；旧自适应提案已归档至 [archive/ios-adaptive-layout.md](./archive/ios-adaptive-layout.md)）。
- **构建与验证边界**：跨平台发布与模拟器测试走 GitHub Actions（`ios-dev-ipa.yml` / `build.yml`）；严格保持 `openless-all/app/**` 桌面共享源码零回归。

---

## 1. 空间骨架（`L0 → L7`）与 10 条移动端 UI 铁律

```mermaid
flowchart BT
  L0["L0 宿主窗口与系统桌面 (直板基线示意 393×852pt)"] --> L1
  L1["L1 持久共享画布 (ignoresSafeArea .all · 按当前窗口安全区)"] --> L2
  L2["L2 页面滚动视口 (横栏实测净空 / 竖栏侧向避让)"] --> L3
  L3["L3 卡片刚体容器 (RigidCardContainer + .compositingGroup)"] --> L4
  L4["L4 原生导航与侧栏槽位 (Liquid Glass 4 标签 + 独立 '+')"] --> L5
  L5["L5 全视口暗遮与高斯模糊 (覆盖所有面板与安全区)"] --> L6
  L6["L6 浮层 / 原生 Menu / 居中浮起预览 / DialogAPI"] --> L7
  L7["L7 状态栏 / 灵动岛 + 非阻塞 Toast + 居中撤销胶囊"]
```

> 注：旧图中的 `393×852pt`、`54/34pt`、`104pt` 净空与 `56×56pt '+'` 仅代表历史竖屏原型基线；多形态坐标求解、侧边竖栏与键盘停靠退让以 [ios-iphone-duo-design.md](./ios-iphone-duo-design.md) §2–§3 为准。

### 1.1 逐层空间契约与全局铁律

| 编号 | 铁律 | 核心规则 | 红线禁止 |
| :--- | :--- | :--- | :--- |
| **01** | **持久共享背景与安全区解耦（L1）** | 浅色 `#ECEEF2` + 顶部天蓝径向氛围、深色纯平 2D `#000000` / 表面 `#1C1C1E`；完整覆盖顶部 `54pt` 与底部 `34pt` 安全区；二级推入页自带同源不透明连续底板。 | 推入/返回/展开/拖拽出现白边、黑缝、`54pt` 接缝或背景闪烁；深色模式残留蓝光洗色或 3D 阴影。 |
| **02** | **转场严格互斥** | 卡片进详情走纯几何 Container Transform（原生 `.navigationTransition(.zoom)`）+ 独立未裁切阴影帧；设置二级页走纯 Navigation Push，下层静态态禁用 `transform !important`。 | Container Transform 叠加侧向 Push；`.under-stack` 写 `!important` 导致跳变或手势锁死；收拢尾帧白闪。 |
| **03** | **单一交互式手势与取消安全** | 左缘滑返由单一控制器托管，松手按进度/速度提交或回弹；遵循 `accessibilityReduceMotion` / `prefers-reduced-motion`。 | 子页重复绑定边缘手势；`pointercancel`/`touchcancel` 误提交或锁死左滑删除行。 |
| **04** | **卡片刚体容器与三轨删除（L3）** | `RigidCardContainer` + `.compositingGroup()` 锁定底板、边框与文字 1:1 同步变换，过渡期间冻结字号/行数/内边距。删除分三轨：① `0→360ms` 置顶沿左下→右上剥离上翻；② `~180ms`（空间释放过半）下方卡片整体平移补位；③ 容器高度沿同弹簧曲线收缩并弹出底部居中纯蓝「撤销」胶囊。 | 后方卡片穿过未剥离卡片导致文字重影；Peel 截帧绘制隐藏子树或 SVG `<defs>/<mask>/<clipPath>`。 |
| **05** | **类弹窗全部 `DialogAPI` 化** | 弹窗、半弹窗、确认框、选择器统一走 `DialogAPI` 管理生命周期。破坏性删除用官方居中 iOS Action Sheet；词典轻输入贴键盘顶部且不下浮背景；高配置弹窗（添加提供商/云同步）原生 Sheet 仅下浮当前顶层。 | 页面分散维护弹窗布尔状态；高弹窗过渡暴露下方二级页或产生状态栏黑块。 |
| **06** | **全站原生菜单与系统锚定（L6）** | 历史/词典右上角 `···` 与语音/增强/键盘/打字/翻译下拉全部使用 iOS 26 原生 `Menu` / `UIMenu` / `Picker(.menu)`；右下 `+` 飞出菜单保留 `GlassEffectContainer` 液态变形。 | 在 `overflow: hidden` 卡片内渲染绝对定位菜单；自建菜单 Portal/z-index；按钮原位变形为菜单。 |
| **07** | **零闪烁双阶段多选与原位微更新** | 历史/词典多选按「先收分组标题 → 再行右移露勾选环」执行；开关、滑块、高度重置、词库同步、音频播放、分段切换全部原位局部更新。 | 单状态变更整页重建导致滚动归零、焦点丢失或白屏。 |
| **08** | **官方键盘 1:1 预览与纯平深色** | 键盘设置页用 Swift 按真实 DictusEngine 键帽比例、52pt 工具栏、风格胶囊、`#3D7EFF` 蓝麦按钮、圆角与 4 档吸附高度滑块 1:1 实时绘制预览。 | 用示意色块替代真实键盘预览。 |
| **09** | **自动保存、非阻塞反馈与克制文案（L7）** | 设置项修改即自动保存；顶部 Toast 位于 `safeTop + 56pt` 且 `allowsHitTesting(false)`（仅撤销可点）；界面仅保留操作与结果文字。 | Toast 遮挡返回钮或入侵状态栏；界面出现工程术语或填充说明段。 |
| **10** | **前后端单向数据流** | UI 层只派发用户意图并渲染应用层确认后的不可变快照，不直接承载持久化、加密同步或跨端落盘逻辑。 | 视图代码内直写存储状态机或绕过后端校验落盘。 |

> **原型动效标记索引（对应 `mobile-ui-wireframe.html` 32 项）**：基础/导航 `BG-01..02` `NAV-01..02` `TOAST-01` `ACT-01`；底栏/概览 `DOCK-01` `FAB-01` `HERO-01` `HOME-01`；历史/词典 `HIST-01..06` `VOC-01..04`；风格/市场/翻译 `STY-01..02` `MKT-01` `TRN-01..02`；设置/开发者 `SET-01..05` `DEV-01..02`。

### 1.2 设计冲突闭环结论（已由 Duo v2 裁定）

1. **概览页统计项数量（已替代）**：[ios-iphone-duo-design.md](./ios-iphone-duo-design.md) §4 已定稿概览页为品牌标 + `OpenLess` 标题（无刷新按钮）+ 3 张轮播画报 + 2×2 设置快捷卡，移除旧统计卡占位；[mobile-ui-wireframe.html](./mobile-ui-wireframe.html) 中 `DESIGN_SPEC.copy.home.stats` 仅保留作历史原型参考。
2. **L4 底栏实现形态（已闭环）**：[ios-iphone-duo-design.md](./ios-iphone-duo-design.md) §1–§2 已定稿统一采用 Apple 官方原生 Liquid Glass `TabView` / `UITabBar` 承载 4 项真实导航（`概览 / 词典 / 风格 / 设置`），搭配独立 Liquid Glass `+` 按钮（45° 旋转为 `×`；竖栏置于 4 项上方 `8pt`，横栏置于右侧 `8pt`），且 `+` 展开菜单与侧栏浮层全部升级为 Liquid Glass。原自绘 `.nav2-capsule` 方案不再作为原生 iPhone 产品规范。

---

## 2. 主应用逐页 UI 规范（历史基线摘要 · 现行以 Duo v2 为准）

> 以下为早期竖屏原型基线摘要。与 [ios-iphone-duo-design.md](./ios-iphone-duo-design.md) §1.1 / §2 / §4 差异处按 Duo v2 执行：**全局禁止任何手动刷新按钮或下拉刷新（含概览、词典「同步至键盘」、账户与云同步、开发者模式、风格市场、历史与翻译）**；Duo 竖栏态将词典 `···`、风格「选择 + 市场」、设置 `⌕`、历史 `···` 移入侧边竖栏页面操作槽位（**词典「搜索词条」输入框继续保留在正文顶部原位置**）；原生 Liquid Glass 四标签与独立 `+` 替代旧 `56×56pt` 自绘底栏口径。

- **图标体系**：常规导航/操作用官方 `kubai-icons` `line` 动效 SVG；设置行左侧用 `duotone` 双色动效 SVG（对齐 iOS 26 原生设置 `29×29pt`）。全面适配中英文、Dynamic Type、不同屏宽与减弱动效。
- **概览页（`HomeScreen`）**：首次启动与日常态骨架一致；3 张官方矢量 SVG 轮播画报 + 2×2 设置快捷卡（语音设置 / 键盘设置 / 打字设置 / 添加键盘）；无手动刷新按钮，键盘授权态与市场缓存由状态流自动更新（历史统计卡仅存在于旧原型）。
- **底栏、独立 `+` 与 L5 暗遮**：4 项原生 Liquid Glass 导航 `[概览 | 词典 | 风格 | 设置]`；独立 Liquid Glass `+`（竖栏 `54×54pt` 位于上方 `8pt`、横栏 `60×60pt` 位于右侧 `8pt`）旋转 45° 展开 Liquid Glass 菜单（词典「添加新词」、风格「导入风格包」及风格市场 / 翻译 / 历史），激活根层 L5 暗遮。
- **历史页（`HistoryScreen`）**：`RigidCardContainer` 三轨剥离删除 + 居中纯蓝撤销胶囊；右上 `···` 原生菜单（Duo 竖栏态移入侧栏返回键下方槽位）；点击原生 Zoom 进详情（支持右上关闭、左缘右滑、下拉 1:1 回缩）；底部 `48pt` 液态搜索栏在多选态平滑让位为 3 段操作栏。
- **词典页（`VocabularyScreen`）**：正文顶部常驻「搜索词条」输入框（全姿态位置不变）；右上 `···` 原生菜单（Duo 竖栏态移入侧栏操作槽位，移除手动「同步至键盘」项，变更即自动同步）；`DialogAPI` 贴键盘轻输入面板（大小写不敏感去重 + 字数校验）与官方删除 Action Sheet。
- **风格页 & 风格市场（`StylesScreen` / `StyleMarketScreen`）**：精简无长描述紧凑卡片；Duo 竖栏态右上「选择风格 + 风格市场」移入侧栏操作槽位；无刷新按钮与下拉刷新提示；编辑态整行右移露出勾选框；长按卡片浮起并约束在当前连续面板内呈现 Liquid Glass 上下文菜单；原生 Zoom 进详情返回即时同步状态。
- **设置根页与子页（`SettingsScreen` 等）**：大标题 `34pt Bold`（非竖栏态）、卡边距 `16pt`、账户卡高 `≥88pt` + `60pt` 头像、行高 `≥52pt`、右值 `17pt`。非竖栏态点击顶栏搜索圆钮向左平滑展开；Duo 竖栏态 `⌕` 移入侧栏操作槽位并在正文顶部（分栏态左目录列顶部）展开搜索框。子页覆盖：键盘设置（Swift 1:1 实时全宽预览 + 4 档高度吸附/重置 + 原生菜单选语音键位置与长按空格）、语音设置（自动互补与 PiP 状态）、开发者模式（ASR/LLM/Omni 管线切换与高配置添加 Sheet，无手动刷新）、账户与云同步（GitHub 登录、E2EE 状态与 8 类范围说明，无手动同步按钮）。

---

## 3. 后端架构、语音互补链路与 E2EE 云同步

```mermaid
flowchart LR
  KB["键盘语音触发"] --> Router["自动互补调度器\n(AudioCapturePort: 16kHz/16-bit/Mono PCM)"]
  Router -->|"优先无跳转"| Web["WebViewAudioCapture"]
  Router -->|"后台保活/长录音/DSP"| PiP["PiPKeepAliveController + OnDemandAudioController"]
  Web & PiP --> ASR["当前已选本地/云端 ASR 或 Omni"]
  ASR --> Post["风格润色 / 实时翻译"]
  Post --> Insert["事务校验上屏 (sessionID + InputTarget) + 写入历史"]
```

- **领域层（`OpenLessShared`）**：
  - 统一出站端口 `AudioCapturePort`：`start(sessionID:onPCM:onLevel:onElapsed:onFailure:)`、`stopAndDrain()`、`cancel()`、`isAvailable`，输出 `16 kHz / 16-bit / Mono PCM`；策略默认 `.automatic`，兼容历史 JSON 字段。
  - `KeyboardVoiceCapabilities` 仅携带提供商摘要与润色/翻译能力（API Key 仅留在 Keychain / `CoreHost`）；`VoiceIPCCommand` 与 `InsertionRequest` 绑定唯一 `sessionID` 与 `InputTarget` 锚点，单次认领并立即 ACK 防止重复或错插。
- **4 大应用编排器（纯用例，脱离 UI/硬件可单测）**：
  1. `VoiceSessionUseCase` / `KeyboardVoiceCoordinator`：构造 `KeyboardVoiceIntent`（`dictation | translation`、`stylePackID`、`targetLanguage`）；优先网页无跳转采集，不可用或需后台长会话/DSP 时切换主端隐藏保活 PiP（`Mailbox + Darwin`；主端未运行则冷启动接力返回宿主 App）；上屏后写历史与活动统计。
  2. `ProviderConfigUseCase`：管理 ASR/LLM/Omni 渠道增删改查、模型列表、连通测试与切换；提交 `CoreHost` 成功后立即刷新 App Group `Mailbox` 能力快照、发 Darwin 通知并失效旧预热缓存，使双路径下次听写立即命中新提供商。
  3. `ContentLibraryUseCase`：独立维护 `historyState`、`vocabularyState`、`installedStylesState`、`marketState`、`translationState`；每通道独立取消过期请求，词典用例层去重校验，删除支持可撤销延迟落盘（退后台强制提交）。
  4. `AccountSyncUseCase`：启动校验 Keychain Token（离线回退已缓存账户名）；设备码轮询仅在授权激活期间运行，结束后立即取消；编排 E2EE 密码设置/解锁/三方合并恢复与退出。
- **硬件适配层**：
  - `PiPKeepAliveController` / `OnDemandAudioController`：维持稳定保活会话，前台空闲不推送冗余帧（无 1Hz 空轮询）；启动 `AVAudioEngine` 前校验 `sampleRate > 0 && channelCount > 0`，安装 Tap 后启用 `1.2s` 首帧 PCM 看门狗（超时重建重试一次或报错释放）；结束/取消瞬间立即停止 Tap 归还麦克风。
  - `WebViewAudioCapture`：键盘收起或收到内存警告时立即释放 WebKit 资源。
- **`CoreHost` 与 E2EE 云同步白名单（手机 ↔ 桌面）**：
  - 首次冷启动且无活跃 ASR 通道时初始化默认 `ios-sensevoice`，后续保持用户选择；存在任意可用 LLM/Omni（含云同步取得）即放行润色与翻译意图。
  - **双向同步 8 类白名单**：`StylePacks`、`Dictionary`、`VocabularyPresets`、`Corrections`、`Channels`、`ProviderCredentials`、`History`、`Activity`（本地音频文件不上云）。
  - **本机隔离 3 类字段**：`Preferences`、`UiPreferences`、`DeviceProfile`——iOS 导出快照时原样透传保留远端桌面设置，恢复合并时忽略不覆盖本机值。

---

## 4. iOS 键盘权威规格（Dictus iOS + Rime + SymSpell）

### 4.1 架构分层与历史算法索引

- **四层结构**：`KeyboardViewController`（`UIInputViewController` 唯一总控）管理 ① **纯 UIKit 键面层**（`KeyPlaneView` 基于 `UICollectionView` + 直接 `UITouch`、`KeyCell`/`KeyPopupOverlay`、`TrackpadCursor`）；② **52pt 顶栏与状态覆层**（`ToolbarView`、`RecordingOverlay`、`ClipboardPanel`、`TranslationArcView`）；③ **零网络离线引擎层**（`RimeSession` ObjC++ → `libOpenLessRime.a` + `rime-ice`、`PredictionEngine` 只读 SQLite `lexicon.sqlite3`、`UILexiconBridge` 仅内存上限 2048 条）；④ **语音与宿主协同层**（App Group Mailbox 事务认领）。
- **只读 Git 历史算法参考**：旧代码已清空，需要参考纯算法或构建脚本时按只读快照 **`3c61552c`**（清理前最终状态；早于此的基线为 `1f3418ae`）查阅，切勿整块复制旧 UI/状态机：
  - `git show 3c61552c:openless-all/ios/scripts/{bootstrap.sh,build-rime.sh,build-predictions.py}`
  - `git show 3c61552c:openless-all/ios/RimeBridge/OLRimeSession.mm`
  - `git show 3c61552c:openless-all/ios/PlatformShared/SharedKeyboardModels.swift`
  - `git show 3c61552c:openless-all/ios/Keyboard/DictusEngine/TrackpadCursor.swift`

### 4.2 实测几何、配色与 4 页键位基准（Dictus iOS 26）

- **键面高度（`KeyPlaneGeometry`）**：4 行主键盘左右对称，`keyGap = 6pt`，顶栏固定 **`52pt`**（不随候选词跳动）；支持 `KeyboardSizing` 合法区间缩放取整。
  > **Duo v2 覆盖说明（关键修正）**：旧版「小屏横屏 `sideInset = 72pt`」与读取 `UIScreen.main` 的假设已废止。按 [ios-iphone-duo-design.md](./ios-iphone-duo-design.md) §5.1–§5.2，停靠键盘弹起时宿主侧边竖栏自动退让，键盘按实际分配 `inputView.bounds.width` **100% 贴边全宽铺满**（外屏/分屏对称 `6.5pt`、内屏竖屏 `8pt`、内屏横屏 `10pt`），竖向折痕态沿活动 `.division` 对称分体避让，维持轻量单栏 `52pt` 听写覆层与 `50–70 MB` 内存上限；`polishFailed` 恢复状态机见 Duo v2 §5.3。
  - 以下为历史基线高度参考（待按 Duo v2 全姿态实测复核）：
  - Small Portrait（长边 `< 700pt`）：`keyHeight 42 / rowPitch 54 / bottomInset 4` → 总高 `216pt`
  - Standard Portrait（`700..900pt`，含 iPhone 18 Pro）：`43 / 54 / 3` → `216pt`
  - Large Portrait（`>= 900pt`）：`45 / 56 / 5.5` → `224pt`
  - Landscape：Small `170pt`，Standard/Large `175pt`；iPad：Portrait `318pt`，Landscape `398pt`
- **色板与圆角**：按键圆角 iOS 26+ **`10pt`**（旧系统 `5pt`），弹窗 **`12pt`**；玻璃胶囊 iOS 26+ `.glassEffect(.regular, in: Capsule())`（低版本 `.regularMaterial`）。
  - 浅色：常规/iOS 26 功能键 `#FFFFFF`（旧功能键 `rgb(171,177,186)`）、按下 `rgb(231,232,236)`、长按选中 `rgb(0,136,255)`、文字 `#000000`。
  - 深色：常规/功能键 `rgb(61,61,61)`、弹层 `rgb(83,83,83)`、按下 `rgb(38,38,38)`、长按选中 `rgb(0,145,255)`、文字 `#FFFFFF`。
  - 语义色：语音主蓝 `#3D7EFF`、高亮蓝 `#6BA3FF`、渐变 `#6BA3FF → #2563EB`、录音红 `#EF4444`、确认绿 `#22C55E`。
- **4 页键位与底行比例（总宽 `10.0`）**：`normal`、`shifted`/`capslock`、`symbols1`（中英区分全/半角）、`symbols2`（中英区分 `【】《》—·` 与 `[]<>•`）；长按支持拉丁重音（`a/e/i/o/u/c/n/s/y/z`）及 `- / $ ¥ & " ' ? ! . , 0` 变体。
  - 第 1 行 `10×1.0`；第 2 行 `0.5 + 9×1.0 + 0.5`；第 3 行 `1.5 + 7×1.0`（或 `5×1.4` 标点）`+ 1.5`。
  - 第 4 行按 `needsGlobe` 与 `voiceButtonPlacement` 动态分配：
    - 无底行麦、无地球：`123(1.25) + 中/EN(1.25) + space(5.0) + return(2.5)`
    - 无底行麦、有地球：`123(1.15) + 🌐(1.05) + 中/EN(1.15) + space(4.45) + return(2.2)`
    - 有底行麦、无地球：`123(1.25) + 中/EN(1.15) + space(3.9) + 🎤(1.5) + return(2.2)`
    - 有底行麦、有地球：`123(1.15) + 🌐(1.0) + 中/EN(1.05) + space(3.5) + 🎤(1.35) + return(1.95)`

### 4.3 核心交互、离线引擎与稳定性红线

- **按键交互**：`shift`/`backspace`/`symbols`/`shiftSymbols` 触下即触发；字符/空格/回车/切语言/语音抬起触发（支持滑离取消与长按变体）。Shift 单击单字大写、双击 CapsLock、输入后回落、英文句首自动大写。Backspace 按住 `0.5s` 起每 `0.1s` 连删，满 20 字切 `0.35s` 整词删除。空格键互斥：未启「长按空格录音」时按住 `0.35s`（容差 `10pt`）进 `TrackpadCursor`（`maxGain=4`，贴边 `40pt` 每 `0.1s` 滚动）；启用则直接按住说话上滑取消。按键音效遵循 `UIInputViewAudioFeedback`；Globe 绑定 `handleInputModeList`；回车键按 `returnKeyType` 与 `hasText` 高亮（兼容微信等滞后场景）。
- **离线输入与顶栏**：`RimeSession` 仅在主线程调用，`pinyin_simp` + `page_size: 30`，用户词典异步延迟重部署不阻塞首帧；英文查 `lexicon.sqlite3`（82,833 词 + 115,314 二元词组 + 178,855 中文续写，约 15.15 MB）+ 缩写规范化 + `UILexicon`（仅内存上限 2048）。候选条单元使用固有宽度 `fixedSize(horizontal: true, vertical: false)` 禁折行禁省略号、滚动不误触上屏。空闲顶栏（52pt）含剪贴板入口（仅 `hasFullAccess` 且非密码/验证码框）、撤销提示、风格/翻译菜单胶囊、56×36pt 蓝麦胶囊（单击切换 + 长按松手完成/上滑取消）；录音覆层含左侧 `×`、30 柱 `CADisplayLink` 波形 + `MM:SS`、右侧绿色 `✓`。
- **前版 P0 雷区根除与 JetSam 红线**：
  1. 键盘扩展硬内存上限约 **50–70 MB**：严禁无界缓存 PCM、严禁常驻未在 `viewWillDisappear`/`didReceiveMemoryWarning` 释放的重型 `WKWebView`；需验证连续录→停→`✓`→识→插循环 10 次以上零 OOM/闪退。
  2. 正交层级防触摸劫持：隐藏/空闲态覆层必须卸载或 `allowsHitTesting(false)` / `isUserInteractionEnabled = false`，禁止 SwiftUI 复杂手势叠在 UIKit 键面之上。

---

## 5. 上游物料、禁止回流项与发布前许可风险

| 物料 / 模块 | 上游与维护方 | 开源协议 | 可复现基线 SHA | 备注 |
| :--- | :--- | :--- | :--- | :--- |
| **Dictus iOS**（含 Giella Keyboard iOS、Hex 触控板） | PIVI Solutions / Giellatekno / anomalyco（`getdictus/dictus-ios`、`giellalt/giellakbd-ios`、`anomalyco/hex`） | MIT / Apache-2.0 | 直接源码移植（见 `3c61552c`） | 核心键盘 UI、键面几何、触控板光标 |
| **Rime (`librime` + `rime-pinyin-simp`)** | Rime 社区（`rime/librime`、`rime/rime-pinyin-simp`） | BSD-3-Clause | `1c23358157934bd6e6d6981f0c0164f05393b497` / `0c6861ef7420ee780270ca6d993d18d4101049d0` | 静态库 `libOpenLessRime.a`，含 `marisa-trie`/`yaml-cpp`/`leveldb`/`opencc`/`Boost 1.85.0` |
| **雾凇拼音 (`rime-ice`)** | iDvel（`iDvel/rime-ice`） | **GPL-3.0-only** | `da1fbe602e38f26db846fa10120ee64c2b0324c0` | 抽取 `8105` 常用字 + `base` 前 200,000 词（共 208,757 条） |
| **SymSpell** | Wolf Garbe（`wolfgarbe/SymSpell`） | MIT | `c239062ae02961df18ab7da1671d01b4388204e0` | 构建只读 `lexicon.sqlite3` |
| **SenseVoice + ONNX Runtime** | FunAudioLLM / Microsoft | MIT（权重许可待确认） | **无（待补 SHA）** | 主 App 本机离线 ASR `ios-sensevoice` |
| **GlobalRefresh-PiP / VivaDicta** | CaiWanFeng / Yoroin | 需保留署名（SPDX 待定） | `1b62341c1d62308962fb3656192d6783631aa00c` | 仅作背景参考；**禁止私有 KVC（如 `controlsStyle`）** |
| **Kubai Icons** | Kubai（`openless-all/app/package.json`） | MIT | `0.18.0`（见 `package.json`） | 动效图标；原型注释误写 `0.18.1` |

- **硬性禁止回流（已由 `platform-doc-rules-contract.test.mjs` 静态门禁拦截）**：
  1. 禁止重新引入已弃用的 **`KeyboardKit`**（纯 SwiftUI 按键树在扩展内触摸延迟、内存开销高且几何偏差）。
  2. 禁止使用私有 KVC（如 **`controlsStyle`**）。
- **发布前必须处置的 5 项合规风险**：
  1. `rime-ice` 为 **GPL-3.0-only**，与 App Store 条款存在冲突风险（需替换 permissive 词库、取得授权或剥离移动端分发）。
  2. `librime` 5 个传递子库（`marisa-trie`、`yaml-cpp`、`leveldb`、`opencc`、`Boost 1.85.0`）需逐一登记版本与协议。
  3. SenseVoice 模型权重与 ONNX Runtime 需固定版本 SHA 并核验权重许可。
  4. 统一 `kubai-icons` 版本号（`0.18.0` vs 原型注释 `0.18.1`）并归档全部第三方许可文本至 `openless-all/app/public/licenses/`，与 `docs/ATTRIBUTION.md` 保持一致。
  5. 确认 GlobalRefresh-PiP / VivaDicta 明确 SPDX 协议标识。

---

## 6. 历史分阶段验收基线（Duo v2 验收见主规范）

> 以下为早期直板基线阶段划分，不代表已完成验收。现行原生 iPhone（含 7 种姿态、零手动刷新、侧栏页面操作槽、100% 全宽键盘、`#1680` 恢复与实测内存/PiP 共存）验收清单以 [ios-iphone-duo-design.md](./ios-iphone-duo-design.md) §6.2 为准；任何 HTML 展示稿均不得视作已实现或验收通过的证据。

| 阶段 | 范围 | 核心验收门禁 |
| :--- | :--- | :--- |
| **Phase 1（壳层与导航）** | L1 / L4 / L5 / L6 / L7、`DialogAPI`、Kubai 图标 | 4 根 Tab 零穿透、L5 暗遮覆盖状态栏、二级页无黑屏侧滑顺滑、全站原生菜单自动锚定、Action Sheet 规范对齐 |
| **Phase 2（刚体与核心列表）** | `RigidCardContainer`、历史、风格/市场、词典 | 三轨剥离删除 1:1 同步零闪烁、风格精简卡片/编辑右移/长按居中浮起、词典弹层贴键盘 |
| **Phase 3（概览与设置）** | 概览页、官方 SVG、设置原位搜索、键盘 1:1 预览 | 零数据/有数据骨架一致、搜索原位展开出 `×` 零抽搐、键盘预览 1:1 实时联动、多语言/缩放/深浅色/减弱动效通过 |
| **Phase 4（键盘与双路径语音）** | Dictus+Rime+SymSpell 键盘、网页/PiP 互补、提供商切换 | 切换本地/云端 ASR/LLM/Omni 双路径立即生效且重启保留；中英文润色/翻译准确上屏；连续 10 次录→停→`✓`→插零 JetSam 闪退、无 `0:00` 占麦 |
| **Phase 5（E2EE 与全量回归）** | 8 类白名单 E2EE、单测与云端 CI | 手机↔桌面互通 8 类白名单且不覆盖/清空桌面本机设置；`OpenLessShared` + 4 大 UseCase + `CoreHost` 单测及云端 `ios-dev-ipa.yml` / 模拟器回归全部通过 |
