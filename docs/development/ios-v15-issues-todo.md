# OpenLess iOS 真实设备问题清单与 v15 整改 Todo

- **工作分支**：`design/mobile-ios-ui-baseline`（集成工作树：`/Users/lvbaiqing/orca/workspaces/openless/ios-frontend-refactor`）
- **基线版本**：IPA `5f2a63a6`（`docs/development/dev-package-changes.md` 已记录于 `b9f23de7`）
- **交互设计稿**：`docs/design/mobile-ui-wireframe.html` / Magpie Artifact `bnivrjcd2l43kabuhymx2vxddy`（将先升级为 **v15** 并标注全部核心交互关系）
- **实测依据**：
  - 录屏 1：`/Users/lvbaiqing/Downloads/ScreenRecording_11-30-2026 14-58-49_1.MP4`（iOS 26 官方「照片」右上角菜单）
  - 录屏 2：`/Users/lvbaiqing/Downloads/ScreenRecording_11-30-2026 15-03-27_1.MP4`（43s，OpenLess 实测问题 + iOS 26 官方「设置」基准，设备逻辑分辨率 `402 × 874 pt @3x`）
  - 截图：`IMG_3513.PNG`、`IMG_3514.PNG`（翻译目标载入与跳变）、`IMG_3518.PNG`（删除词条撤销遮挡）、`IMG_3519.PNG`（按日期筛选顶栏挤叠）
- **执行工作流**：
  1. [x] 整理全部问题为本 Todo 清单（含根因定位与量化规范）
  2. [x] 修正交互设计稿至 v15，明确标注全部交互关系与状态流转，并同步发布 Artifact（v17）
  3. [x] 基于 v15 设计稿 1:1 实现 iOS 前端、动效、键盘闪退修复、发热治理与 GitHub 登录/云同步
  4. [x] 在本地 iOS Simulator（开发机）启动并完成 UI 验收及 5 项终稿细调 + 6 项 UX 规范落地
  5. [x] 使用 Chris 233 的 `GPT 6.2SOL`（通过 OpenCode）执行全量代码逻辑检查与 Review，修复全部 19 项问题（4 P0 + 11 P1 + 4 P2）
  6. [x] 清理本机缓存、推送分支、云端构建并校验新真机 IPA（`9b703108`，Run `#46402340331`），更新 `docs/development/dev-package-changes.md`

---

## 一、已确认的策略与架构边界

### 1. 第 4 步「本地 iOS 开发机（Simulator）」策略（已确认）
- **决策**：本次会话显式采用方案 B（临时例外）——在本机使用隔离临时目录构建并启动 `iOS 27.2` Simulator 供用户直接验收 UI；验证完成后清理全部本机临时构建缓存与派生数据，真机 IPA 仍由云端 CI 构建。

### 2. 云同步与后端（#11 / #14 / #17）实现范围（已确认）
- **决策**：采用路径 1——直接在 iOS `CoreHost` 启用 `openless-core` 现有完整端到端加密（E2EE）云同步（`https://apic.openless.top:9443`），与桌面端互通、三方合并自动保留桌面端字段、补齐冷启动 GitHub 登录态持久化，并严格保持 `openless-all/app/**` 零改动。

---

## 二、总览追踪表（共 20 项）

| 编号 | 类别 | 问题描述 | 优先级 | 设计稿 v15 | iOS / CoreHost 实现 | 验证 |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: |
| **I-01** | 菜单与交互 | 记录/词典右上角 `···` 菜单对齐 iOS 26 官方「照片」Liquid Glass 液滴变形菜单 | P0 | [x] | [x] | [ ] |
| **II-01** | 稳定性 | 风格市场无法稳定打开/刷新（静默丢弃竞态 + 无重试 + 错误态陷阱） | P0 | [x] | [x] | [ ] |
| **II-02** | 视觉一致性 | iOS 端与设计稿存在多处结构/视觉/状态不一致 | P0 | [x] | [x] | [ ] |
| **II-03** | 转场动画 | 风格市场详情进入方式错误：应从卡片原位展开覆盖全屏，而非右侧滑入 | P0 | [x] | [x] | [ ] |
| **II-04** | 动效连贯 | 各展开/收起/切换动画位置不连贯、中途跳变 | P0 | [x] | [x] | [ ] |
| **II-05** | 数据与状态 | 翻译目标一直显示「正在载入」、随后无过渡跳变且空态按钮状态错误 | P0 | [x] | [x] | [ ] |
| **II-06** | 尺寸规范 | 按钮/导航栏控件未采用 iOS 26 官方典型尺寸（当前 39.3pt vs 官方 44–45.3pt） | P0 | [x] | [x] | [ ] |
| **II-07** | 导航动效 | 底部菜单左右/跨组切换整体闪烁、图标挤压重影、部分元素抽搐 | P0 | [x] | [x] | [ ] |
| **II-08** | 搜索动效 | 搜索展开/收起方向错误：应从触发球原位展开并原位收回，修复双 `🔍` 残影与透字 | P0 | [x] | [x] | [ ] |
| **II-09** | 设置规范 | 设置页整体元素偏小/层次偏弱，按 iOS 26 官方「设置」录屏实测尺寸对齐 | P0 | [x] | [x] | [ ] |
| **II-10** | 键盘崩溃 | 切换到 OpenLess 键盘闪烁一下立即退回系统键盘（Swift 6 MainActor 后台 XPC 崩溃） | P0 | — | [x] | [ ] |
| **II-11** | 云同步 | 完成端到端加密云同步（创建/解锁/锁定/立即同步/冲突预览与恢复/修改密码/自定义服务器） | P0 | [x] | [x] | [ ] |
| **II-12** | 撤销交互 | 删除词条撤销改为：下半屏居中（与 `+`/`🔍` 同水平中线）蓝色胶囊按钮，仅含图标 +「撤销」 | P0 | [x] | [x] | [ ] |
| **II-13** | 图标动效 | Tab 栏及界面图标接入 Kubai Line 真实 SVG 动效，点击 Tab 即触发图标本身动画 | P1 | [x] | [x] | [ ] |
| **II-14** | 账户与设置 | 保留与 Apple 官方一致的设置项行高，一并完善 GitHub 登录（含冷重启保持）与云同步 | P0 | [x] | [x] | [ ] |
| **II-15** | Kubai 双色 | 全站常规图标用 Kubai `line` 动效版；设置页左侧图标改用 Kubai `duotone` 双色动效版，进入动一遍、返回/撤销再动一遍 | P1 | [x] | [x] | [ ] |
| **II-16** | 返回手势 | 带 `>` 页面保持右滑返回；风格市场等卡片展开页改为原位展开全屏 + 右上角返回/关闭 + 补全从左往右滑返回手势 | P0 | [x] | [x] | [ ] |
| **II-17** | OpenLess 全链路 | 完善 OpenLess 主干功能及后端链路（CoreHost 同步/冷启验证/市场重试/状态一致性） | P0 | [x] | [x] | [ ] |
| **II-18** | 性能与发热 | 设备使用过程中微微发烫：清除 5 处叠加 CPU/GPU 耗电源 | P0 | — | [x] | [ ] |
| **II-19** | 弹窗布局 | 「按日期筛选」顶部「重置」「应用」紧贴顶角与抓手，改为原生 Sheet Toolbar 规范布局 | P1 | [x] | [x] | [ ] |

---

## 三、逐项根因分析与 1:1 整改规范

### I-01：右上角 `···` 菜单对齐 iOS 26 官方「照片」Liquid Glass 菜单
- **实测基准（录屏 1：`14-58-49_1.MP4` @ 402×874 pt）**：
  - 触发圆钮：`44 × 44 pt`（位置 `y = 62 pt`，右侧距屏幕 `16 pt`），按下时先有 ~100ms 玻璃高光与约 `1.1×` 微放大。
  - 展开态容器：**`250 pt` 宽**，顶部与触发圆钮 **同一 `y = 62 pt`**（向下、向左展开），连续大圆角（`~32–34 pt`），Liquid Glass 磨砂折射 + 顶部镜面高光边 + 柔和阴影，**零全屏暗色遮罩**（底层内容保持 100% 亮度）。
  - 变形轨迹（~330ms 开 / ~230ms 关）：触发圆钮本身隐藏并变形为菜单容器（不出现双按钮），前 ~100ms 先纵向拉伸为折射玻璃液滴胶囊，随后横向展开至 `250 pt` 并淡入行项；关闭时严格逆向回缩至原 `44 × 44 pt` 圆钮位置。
  - 内部排版：每行中心距 **`40 pt`**（可触控高度 `≥ 40–44 pt`），左侧预留 `✓` 勾选槽（约 `28 pt`）+ 左侧线性图标（`15–17 pt`）+ `12 pt` 间距 + `17 pt Regular` 文本；分组间用细分隔线隔开。
- **当前问题**：`LiquidGlassChrome.swift:442-588`（`CornerOriginMenuOverlay`）与原生 `UIMenu`/Photos 液滴变形不一致：按钮仅 `38/39.3 pt`、菜单从按钮下方 `anchor.maxY + 8` 独立缩放弹出（触发圆钮留在原地）、图标放在右侧、字号偏小（`.subheadline`）。
- **整改方案**：
  - iOS 26+ 优先在 `DialogAPI` 内封装原生 Liquid Glass `Menu` / `UIButton(showsMenuAsPrimaryAction: true)` 桥接（系统自带官方照片同款液滴变形、零遮罩、44pt 按钮与 250pt 菜单）；低版本（iOS 16–25）保留同坐标/同顶对齐/同尺寸自绘液滴变形降级，并保持 `DialogAPI` 统一 API 化调用契约。
  - 历史页 `···` 项：`按日期筛选`（激活态左侧勾选） / 分隔线 / `清空历史`（红色危险态）；词典页 `···` 项：`选择词条` / `全部确认用于键盘词典`。

---

### II-01：风格市场无法正常打开与刷新（不稳定）
- **已定位 4 处叠加根因**：
  1. **静默丢弃竞态**：`StyleLibraryView.swift:143-148` 执行 `library.load(silent: true)` 置 `silentReading = true`（此时 `inFlight == true` 但 `blocked == false`）；`marketplace` 的 `.task(id:)`（`StyleLibraryView.swift:469-480`）只等待 `while library.blocked`，随即调用 `library.searchMarket`，被 `StyleLibrary.begin()`（`StyleLibrary.swift:54`）因 `inFlight == true` **静默返回 `nil`**，且 `.task(id:)` 不会重跑，导致市场永久停留在骨架屏（录屏 2 实测卡骨架 15 秒）。
  2. **下拉刷新与重试静默失效 + 非空错误态陷阱**：`StyleLibraryView.swift:481`（`.refreshable`）与 `484-491`（`retryMarket`）在 `blocked || inFlight` 时静默空操作；且市场页缺少 `StyleOperationSection`，第 406 行仅在 `error != nil && market.isEmpty` 时展示失败态——若已有旧列表后换搜索词失败，第 418 行会将其锁死在无限骨架屏；且 `library.error` 跨 3 个子页共享，造成错误串页。
  3. **Core `MarketplaceService::list` 缺少重试与超时保护**：`openless-core/src/marketplace.rs:947-1005` 是唯一未走 `public_get` / `send_with_retry` 的单次 10s GET 请求，移动网络一次 TLS/连接抖动即失败。
  4. **单槽串行无取消联动**：`CoreBridge.swift:177-207` 的 `withCheckedThrowingContinuation`（75s 超时）缺少 `withTaskCancellationHandler`；`StyleLibrary.cancelRead()`（`StyleLibrary.swift:48-52`）未清空 `operation`，导致取消后 `blocked` 滞留。
- **整改方案**：
  - 将 `StyleLibrary` 状态拆分为独立的 `installedState`、`marketState`、`translationState`（独立 `isLoading` / `error` / 串行请求队列，互不阻塞、错误不串页）。
  - 下拉刷新与重试使用“等待/取消前序请求后必执行”语义，支持有数据时顶部轻量错误条 + 重试，搜索变更失败绝不卡骨架。
  - 在 `CoreHost/Patches/ios-input-contracts.patch` 中为 `MarketplaceService::list` 接入 `send_with_retry`（退避重试）并在 `StyleLibrary` 增设内存短期缓存，秒开已加载列表、后台静默刷新。
  - `CoreBridge` 补齐 `withTaskCancellationHandler` 与超时清理；同时在 `我的风格` 已有缓存数据时禁止插入阻塞性 `"正在载入..."` 顶条（修复录屏 2 `00:29.53` 的布局跳变）。

---

### II-02 & II-06 & II-09 & II-14：视觉一致性、iOS 26 官方按钮尺寸、设置页尺寸对齐
- **实测偏差（录屏 2 对比 iOS 26 官方「设置」/「照片」，402×874 pt）**：

| 元素 | iOS 26 官方实测 | OpenLess 当前实测 | 目标规范 |
| :--- | :--- | :--- | :--- |
| 分组页面底色 | `rgb(237, 236, 244)` (`.systemGroupedBackground`) | `rgb(246, 244, 250)`（卡片层次过弱） | 使用系统 `.systemGroupedBackground`（浅/深自适应） |
| 顶级 Tab 导航标题 | 左对齐大标题 `34 pt Bold`（滚动收起为 `17 pt Semibold`） | 设置/风格市场/我的风格/翻译目标降级为居中 `17 pt` | 全部顶级 Tab 统一左对齐可折叠 `34 pt Bold` 大标题 |
| 顶部圆形按钮（`<` / `···` / `+`） | `44–45 pt` 直径，`y = 62 pt`，边距 `16 pt` | `39.3 pt` 直径，`y = 68.3 pt`（偏小 5–6 pt） | 统一 **`44 × 44 pt`** 视觉与触控目标，顶部对齐 `y = 62 pt` |
| 顶部胶囊按钮（`编辑` 等） | `67 × 44–45 pt` | `[编辑 \| +]` 挤在 `95.7 × 39.3 pt` | 胶囊高度统一 **`44 pt`**，按钮内距充足，空列表时禁用/弱化 `编辑` |
| 分组卡片外边距 | 左右 **`16 pt`**（卡片宽 `370 pt`），圆角 `20–22 pt` | 左右 `20.7 pt`（宽 `360.7 pt`） | 统一左右 **`16 pt`**，连续圆角 `20–22 pt` |
| 设置页账户卡 | 高 **`89 pt`**，头像 **`60 × 60 pt`**，标题 `20–22 pt` / 副标题 `13–14 pt` | 高 `71 pt`，头像 `44 × 44 pt` | 对齐 **`≥ 88 pt`** 高、**`60 × 60 pt`** 头像 |
| 设置页标准行 | 行高 **`51–52 pt`**（保留 Apple 一致行高），标题 `17 pt Regular` | 行高 `50 pt`（翻译页仅 `45.5 pt`） | 全站分组行高统一 **`≥ 52 pt`**（双行 `≥ 58 pt`） |
| 设置页右侧说明值 | **`17 pt Regular`**（`.body`），次要标签色 | `12–13 pt`（偏小 ~30%） | 统一升级为 **`17 pt`（`.body`）** 次要色 |
| 设置页右箭头 `>` | **`6.7 × 11.3 pt`**（`~13–14 pt semibold`） | `4.3 × 8.0 pt`（偏小 ~35%） | 对齐苹果标准粗细与尺寸（`14 pt` semibold 等效视觉） |
| 设置页左侧图标 | **`29 × 29 pt`** 鲜明圆角方/双色体量 | `28 pt` 淡底 + 极细 15pt 线框（视觉显小） | 采用 **Kubai `duotone` 双色图标**（`28–30 pt` 饱满双色视觉，见 II-15） |
| 底部 Dock 高度与防遮挡 | 照片 Dock `~50–56 pt` 高；底部有渐隐防文字穿透 | `70 pt` 高 + 上叠 `53.3 pt` 搜索球占 `177 pt` 且无足够安全底距 | 精简 Dock 高度至 `~58–60 pt`，优化底部安全留白与 `DockScrim` 防内容穿透 |

---

### II-03 & II-04 & II-16：风格市场等卡片展开全屏 + 右上角返回 + 右滑返回 + 动效连贯
- **当前问题**：
  - `StyleLibraryView.swift:111-130` 对 `InstalledStyleDetailView` / `MarketStyleDetailView` 使用标准 `navigationDestination` 右侧推入，与设计稿“从卡片当前矩形原位展开覆盖全屏”的交互手法不符。
  - `MarketStyleDetailView` / `StyleDetailView` 缺少卡片原位展开/原位回缩，且用户反馈缺少从左往右滑返回手势。
- **目标规范**：
  - **两类页面导航严格区分**：
    1. **带右箭头 `>` 的列表项**（如设置各子页、详情内再钻取 `提示词`/`使用示例`）：保持原生水平 Push 转场 + 左上角 `<` 返回 + 边缘左向右滑返回。
    2. **无 `>` 的卡片内容页**（风格市场卡片 → 市场详情；我的风格卡片 → 风格详情；历史记录卡片 → 记录详情）：
       - **进入**：从被点卡片的精确屏幕矩形 `sourceRect` 直接平滑放大变形覆盖全屏（iOS 18+ 原生 `.navigationTransition(.zoom(sourceID:in:))` + `.matchedTransitionSource(id:in:)`，或统一几何展开容器；底层背景轻微缩放 `0.94` + 轻遮罩），**零右侧滑入**。
       - **返回按钮**：按用户 #16 要求，卡片展开全屏页在**右上角提供返回/关闭圆钮**（`44 × 44 pt` Liquid Glass `×`/返回，必要操作置其左侧或下方主操作区，不拥挤）。
       - **返回手势**：同时支持 **从左往右滑返回（interactive edge/horizontal swipe-back）** 与 **下拉收回**，手势跟手 1:1 缩放并平滑回缩到原卡片精确位置（iOS 18+ `.navigationTransition(.zoom)` 原生自带交互式左向右滑与下拉回缩到源卡片；自绘/低版本提供等价 `UIPanGestureRecognizer` 交互式跟手回缩）。

```mermaid
flowchart LR
    Card["列表卡片 (sourceRect)\n风格市场 / 我的风格 / 历史"] -->|"点击: 原位缩放展开\n440ms spring / zoom"| Full["全屏详情页\n右上角 44pt 返回/关闭"]
    Full -->|"点击右上角返回"| Card
    Full -->|"左→右滑动手势\n(1:1 跟手回缩)"| Card
    Full -->|"顶部下拉手势\n(1:1 跟手回缩)"| Card
    Full -->|"点击带 > 子项\n(提示词 / 示例)"| Push["二级子页\n原生右侧 Push + 左上角 < + 右滑返回"]
```

---

### II-05：翻译目标页卡死「正在载入」与载入后异常跳变
- **截图与源码根因（`IMG_3513.PNG`、`IMG_3514.PNG`、`StyleTranslationSettingsView.swift:18,110-114`）**：
  - `StyleTranslationSettingsView` 只要 `library.translation == nil` 就渲染竖排 `ProgressView("正在载入...")` + `取消` 的高白卡片，叠在空状态上方且未禁用 `添加`/`编辑`/`+`，自身既没有 `.task` 拉取、没有 `.refreshable`，也没有失败重试态；一旦被市场页 `.task` 竞态或 `isBusy` 吞掉初始 `load(silent: true)`，就会长期显示「正在载入」，超时/消失后整页瞬间上跳 ~96pt 且 `编辑` 按钮在 0 语言时仍高亮可点。
- **整改方案**：
  - 拆分独立的 `translationState` 加载生命周期：进入翻译目标页即触发独立加载（有缓存零闪烁、无缓存时展示等高骨架占位而非顶部外挂卡片，杜绝 ~96pt 布局跳变）。
  - 加载期间禁用变更操作；加载失败时展示明确错误文案与「重试」按钮；目标语言为空时禁用并弱化右上角 `编辑`（或仅在 `count > 0` 时展示 `编辑`，保留独立 `44 pt` `+` 按钮）。
  - 翻译目标选择器（Sheet）遵循原生 `NavigationStack` + `.toolbar` + 置顶搜索栏，不显示多余浮动 `🔍` 球。

---

### II-07：底部菜单左右/跨组切换整体闪烁、图标挤压与抽搐
- **录屏 2 与源码根因（`ProductDock.swift:140-178,342-516`、`OpenLessApp.swift:125,141-166`、`DockSafeAreaBridge.swift`）**：
  1. 同组切换时 `UIView.performWithoutAnimation { ... bar.layoutIfNeeded() }` 粗暴打断 iOS 26 `UITabBar` 原生液态玻璃选中透镜动画，引发回弹/抽搐。
  2. 跨组切换（`4+1 ⇄ 1+3`）在主线程同步执行最多 8 次 `CIContext.createCGImage(CIGaussianBlur)` 造成掉帧卡顿；宽度变形时旧/新文字与图标在同一容器内重叠挤压（`"历史词典词典"` / `"风风格场"`）；交接期双层玻璃与灰底假透镜叠放闪烁。
  3. 页面内容 0ms 硬切而底栏延迟 1–2 帧变形；`DockSafeAreaBridge` 每次 body 刷新都 `DispatchQueue.main.async` 更新 inset。
- **整改方案**：
  - 同组切换完全交由原生选中态/单容器平滑过渡，**移除**同组切换中的 `UIView.performWithoutAnimation` 强制 `layoutIfNeeded` 与 `commitItems` 重建。
  - 重构 `4+1 ⇄ 1+3` 跨组变形：彻底移除主线程 `CIGaussianBlur` 离屏光栅化；采用固定宽度内部裁剪 + 错峰淡出（前 100ms 隐藏旧项）→ 胶囊弹簧变形（单一玻璃表面）→ 新项淡入（后 140ms）的干净两段式变形，绝不产生文字挤压与双层玻璃重叠；页面过渡与底栏变形在同一动画事务中同步。
  - `DockSafeAreaBridge` 仅在高度实际变化时幂等更新 `additionalSafeAreaInsets`，消除每帧异步抖动。

---

### II-08：搜索栏展开/收起动画方向错误、悬停右侧飞出与双 `🔍` 残影
- **录屏 2 与源码根因（`LiquidGlassChrome.swift:340-438`）**：
  - 当前 `FloatingBottomSearchBar` 用两个独立 `if !isOpen` / `else` 分支配合 `.transition(.move(edge: .trailing))`，导致展开时从右侧滑入再斜飞到键盘上方，收起时搜索条停留在屏幕中部水平向右滑出屏幕，同时底部新 `🔍` 圆钮已提前出现，形成同屏**双 `🔍`**；且展开态玻璃过度透明导致底层卡片文字穿透输入框。
- **整改方案**：
  - 使用**单一共享几何容器**（`@Namespace` + `matchedGeometryEffect` 或单视图宽度/位置弹簧变形，锚点锁定在右下角触发球圆心/右边）：
    - **展开**：底部 Dock 平滑收起，右下角 `52 × 52 pt` 搜索球原地向左拉伸为胶囊并随键盘高度平滑上移（单一 `🔍` 图标，绝不出现两个 `🔍`），展开态使用高可读性 Liquid Glass 表面（配合轻量底部背景遮罩/半透明背板防止卡片正文透字）。
    - **收起**：点击 `×` 或关闭键盘时，搜索胶囊**同步随键盘回落并沿原路径水平收缩回右下角 `52 × 52 pt` 搜索球原位**，绝不向右侧屏幕外滑走。

```mermaid
sequenceDiagram
    participant Ball as 右下角搜索球 (52×52)
    participant Bar as 展开态搜索胶囊 (单共享容器)
    participant KB as 系统键盘 & 底部 Dock
    Ball->>Bar: 点击: 同容器锚定右边缘原地展开 + 随键盘上移
    Note over Bar: 高可读性玻璃背板，杜绝底层正文透字
    KB-->>Bar: 底部 Dock 同步退场
    Bar->>Ball: 点击 ×: 同容器随键盘回落并原位收缩回右下角球
    Note over Ball: 全程仅 1 个 🔍，严禁向右侧滑出屏幕
```

---

### II-10：键盘无法打开（闪烁后立刻退回系统键盘）
- **已定位 100% 根因（`5f2a63a6` 引入的回归 + 2 处次生风险）**：
  1. **直接崩溃（P0 必现）**：`OpenLessKeyboard` 开启了 `SWIFT_VERSION: 6.0` + `SWIFT_DEFAULT_ACTOR_ISOLATION: MainActor`。`KeyboardViewController.swift:274` 在 `viewDidAppear` 调用 `refreshSystemLexicon()`（`:909-934`），`5f2a63a6` 删除了原本的 `@Sendable` 封装，改为内联尾随闭包 `requestSupplementaryLexicon { [weak self] lexicon in ... }`（`:913`）。该闭包继承 `@MainActor` 隔离并插入运行时主线程断言；UIKit 在 `viewDidAppear` 后数毫秒于 **后台 XPC 队列** 回调此 ObjC block，直接触发 `EXC_BREAKPOINT` / `SIGTRAP` 导致扩展闪退回系统键盘。
  2. **次生启动风险 1**：`KeyboardViewController.swift:273` 在每次 `viewDidAppear` 无条件触发 iOS 26 `Speech.framework` / `AssetInventory` XPC 探测，增加键盘扩展启动期沙盒/内存（Jetsam ~60–70 MB）压力，应改为**惰性按需探测**（首次使用语音或用户手动触发时再查，且做好降级）。
  3. **次生启动风险 2**：`Keyboard/TypingKeyboard.swift:407` 将 `UIFont` 直接赋给 `CATextLayer.font`（Apple 规范要求 `CTFont` / `CGFont` / `CFString`），应改为 `uiFont as CTFont`。
- **整改方案**：
  - 使用 ObjC / `nonisolated` 桥接函数安全接收 `requestSupplementaryLexicon` 回调（仅在非隔离上下文提取纯 `Sendable` 字符串对，再 `DispatchQueue.main.async` 切回 `@MainActor` 更新词典，绝不在后台线程触碰 `@MainActor` 闭包），并补单测验证。
  - 将 `probeLocalSpeech` 移出 `viewDidAppear` 启动热路径，延迟至首次语音触发/显式诊断时执行。
  - 修复 `TypingKeyboard.swift:407` 的 `CATextLayer.font = uiFont as CTFont`。

---

### II-11 & II-14 & II-17：GitHub 登录（冷启动保持）、云同步与 OpenLess 后端完善
- **现状与缺陷**：
  - 冷启动登录后重启 App：`CoreHost/src/account_sync.rs:58-62` 的 `VerifiedLogin` 仅在内存，重启后 `status` 返回 `"unverified"`，设置页退回「登录 OpenLess」。
  - `CoreHost/src/lib.rs:529` 未启用 `.with_encrypted_sync(...)`，`account_sync.rs:161-173` 硬编码拒绝全部同步命令。
  - `openless-core/src/marketplace.rs:947` 的 `list()` 未走 `send_with_retry`。
- **整改方案（以确认路径 1 为默认蓝图）**：
  - **CoreHost 账户与冷启恢复**：持久化/自动校验已存 Keychain GitHub token（启动或刷新状态时调用 `marketplace.sync_identity()` 恢复 `github_id` + `login`，离线时回退展示缓存的已验证账户名并标注待联网校验，不再误显示「未登录」）。
  - **CoreHost 接入完整 E2EE 云同步**：在 `CoreHost/src/lib.rs` 启用 `MarketplaceConfig::production().with_encrypted_sync(...)`，连接 `https://apic.openless.top:9443`（同时支持自建服务器 URL + Token 配置）；在 `account_sync.rs` 完整桥接 `status`、`prepareEnable`、`create`、`unlock`、`lock`、`syncNow`、`previewRestore`、`applyRestore`、`changePassword`、`deleteRemote`、`setEnabled`、`configureServer`、`signOut` 等命令，并覆盖 Rust 单元测试（验证桌面端独有字段在三方合并中不被清空）。
  - **iOS 账户与云同步 UI**：在 `AccountSettingsView` 与 `SettingsView` 账户卡片（`89 pt` 高 + `60 pt` 头像）完整呈现登录态、同步状态摘要（已启用/已锁定/同步中/最近同步时间/冲突待处理）、开启加密同步（设置/确认同步密码）、解锁同步、立即同步、恢复与冲突选择 Sheet、修改同步密码、自定义同步服务器配置与退出登录（全部弹窗/确认走 `DialogAPI`）。
  - **Core 市场稳定性补丁**：通过 `CoreHost/Patches/ios-input-contracts.patch` 为 `MarketplaceService::list` 补齐 `send_with_retry`，确保不修改 `openless-all/app/**`。

---

### II-12：删除词条撤销按钮改为居中纯蓝色「撤销」胶囊
- **截图问题（`IMG_3518.PNG`、`LiquidGlassChrome.swift:721-758`、`OpenLessApp.swift:143-152`）**：
  - 当前 `LiquidGlassUndoBar` 是 ~90% 宽度的全宽玻璃横条（`已删除 2 个词条` + `撤销`），严重盖住底部左侧 `+` 与右侧 `🔍` 两个悬浮圆钮的上半 60%。
- **目标规范（严格按用户要求）**：
  - 删除词条（及同类延迟删除撤销）时，移除全宽提示条，在**全屏下半部分、与底部 `+` 和 `🔍` 圆钮同一水平中线的正中央**，放置一个**紧凑实心皇家蓝（`AppDesign.accent`）胶囊按钮**：
    - 内容**仅包含**：白色 Kubai `undo` 动效图标 + 白色 `撤销`（英文 `Undo`），**无长句文案**。
    - 尺寸：宽约 `96–112 pt`、高 `44–48 pt`（完全落在 `+` 与 `🔍` 中间 ~230 pt 的无遮挡净空区内，零遮挡、零重叠）。
    - 点击触发撤销时先播放 `undo` 图标动效再恢复条目；超时或操作其他区后平滑收起。

---

### II-13 & II-15：Kubai Icons 官方线性动效 + 设置页双色动效
- **官方规范依据（`kubai-icons@0.18.1`，MIT 许可）**：
  - **`icons-line/`（24×24，线性动效版）**：用于 Tab 栏、操作按钮、列表操作、工具栏等全部常规图标，内置阻尼弹簧物理动效（`chart-bar` 柱子依次长起、`history`/`clock` 指针回转、`book-open` 书页翻动、`sparkles`/`wand-sparkles` 星芒闪烁、`sliders` 滑块反向滑动、`search` 轨道扫描、`plus` 90° 旋转、`undo` 弧线回弹、`trash` 掀盖、`copy` 双页分离等）。
  - **`icons-duotone/`（16×16，双色实心填色动效版）**：用于 **设置界面各功能行左侧图标**（及通用/外观/语音/风格与翻译/键盘/布局/帮助/更新日志/隐私/开源许可/开发者模式等），采用主色（`tone: 'a'`）+ 浅辅色（`tone: 'b'`，40% 混白/深色模式自动适配）饱满双色造型，视觉体量对齐 iOS 26 官方设置图标（`29 × 29 pt` 容器，不再显小发虚）。
- **交互触发规则（严格按用户 #13 & #15）**：
  - **底部 Tab 栏（概览 / 历史 / 词典 / 风格 / 设置）**：在手机上**点击任意 Tab** 时，该 Tab 图标立即播放一遍完整的 Kubai `line` 矢量动效（即使重复点当前 Tab 也可轻触反馈），不再仅静态切色。
  - **常规按钮图标**：点击搜索、加号、复制、刷新、删除、撤销等按钮时播放一遍对应 Kubai `line` 动效。
  - **设置页双色图标**：
    1. 点击某设置行进入子页时，该行左侧 Kubai `duotone` 图标**播放一遍进入动效**（`480ms` 过冲弹性曲线）。
    2. 从该子页**返回设置页**（或在该设置页触发**撤销**操作）时，对应设置行的 Kubai `duotone` 图标**再播放一遍回位/确认动效**（`360ms`）。
  - 全部动效均尊重系统「减弱动态效果」（`accessibilityReduceMotion` / `prefers-reduced-motion`）。
- **实现策略**：编写离线脚本从 MIT 许可的 `kubai-icons@0.18.1` 精确提取 OpenLess 用到的 `line` 与 `duotone` 路径/关键帧，同时生成设计稿 v15 图标库与原生 SwiftUI `KubaiIcons.swift`（缓存静态 `CGPath` 避免每帧重建，仅在触发动画 token 变化时以轻量化动画层播放，兼顾动效还原与零发热）。

---

### II-18：设备使用过程中微微发烫（5 处叠加耗电源治理）
- **已定位 5 处代码级根因及对应修复**：
  1. **常驻 1 Hz PiP 帧推送（`ExperimentalPiPKeepAlive.swift:286-311` + `OpenLessApp.swift:26-34`）**：`backgroundKeepAlive` 默认为 `true`，导致主 App 只要在前台就永久挂载 `AVSampleBufferDisplayLayer` 并以 1 Hz 主线程 `Task` 不断推送视频帧。→ **修复**：仅在真正需要后台录音保活（模式 2 激活/切入后台前或显式启用 PiP 会话时）才创建和推送帧；正常浏览 App 前台空闲时停止 1 Hz 定时器与视频层渲染。
  2. **概览页每滚动帧 ~22 次 `DateFormatter` 分配 + >1,100 次 `Calendar` 计算（`OverviewMetricsView.swift:21,42-47,192-198` + `HistoryModels.swift:84-145`）**：`GeometryReader` 每帧写 `@State metricAnchor`，导致 `heatmap`（9×）、`points`（4×）、`today`（4×）重复全量重算。→ **修复**：静态复用 `DateFormatter` / `ISO8601DateFormatter`；将 `today`/`points`/`heatmap` 改为仅在 `history` 或选中日期变更时预计算缓存；移除滚动期 `@State metricAnchor` 写入，仅在点击指标时按需读取坐标。
  3. **列表每行 `GeometryReader` 写 `@State` + 全屏 `ScrollOffsetPreferenceKey` 60–120Hz 刷新 + `Canvas` 每帧重建（`HistoryView` / `VocabularyView` / `StyleLibraryView` / `LiquidGlassChrome.swift:159-165` / `KubaiIcons.swift:152-170`）**：→ **修复**：`LiquidGlassCircleButton` 移除常驻 `GeometryReader`（使用原生 `Menu` 或点击瞬间通过 UIKit 坐标读取）；列表卡片仅在长按/点击进入详情时读取视图 frame；标题折叠改用原生 `.navigationBarTitleDisplayMode(.large)`（消除 60–120Hz `ScrollOffsetPreferenceKey` 驱动顶层 `@State`）；`KubaiIconView` 静态态复用预建 `Shape`/缓存位图，仅动画触发期间开启渲染动画。
  4. **`AccountSettingsView` 常驻 1 Hz `Timer.publish`（`AccountSettingsView.swift:17,211-214`）**：无登录流程时仍每秒触发 `Task`。→ **修复**：仅在 `account.hasActiveFlow` 为 `true` 时启动轮询 `Task`（`Task.sleep`），流程结束立即取消。
  5. **键盘空闲态 1 Hz SQLite + Darwin 通知心跳（`KeyboardViewController.swift:2262-2278` → `AppController.swift:755-847,1598-1615`）**：每秒读写 SQLite 并改写 `@Published snapshot.updatedAt` 触发 `RootView` 全树刷新。→ **修复**：心跳仅在活跃语音会话或状态实质变化时触发，且未变更时禁止 `publish(force: true)` 刷新全树。

---

### II-19：「按日期筛选」顶栏「重置」与「应用」挤叠（`IMG_3519.PNG`）
- **截图与源码根因（`HistoryView.swift:514-599`）**：
  - Sheet 直接把裸文本 `Button("重置")`、`Text("按日期筛选")`、`Button("应用")` 放在 `y = 0` 的 `VStack` 顶部，没有 `NavigationStack` + `.toolbar`，紧贴 iOS 26 大圆角顶角与居中抓手；`重置` 在已选中 `自定义日期` 时仍呈灰暗禁态；上下两张卡片分隔线左右缩进不一致；`.large` 高度留出近半屏空白。
- **整改方案**：
  - 改用原生 `NavigationStack` + `.navigationTitle("按日期筛选")` + `.navigationBarTitleDisplayMode(.inline)` + `.toolbar`：
    - 左侧（`.cancellationAction` / `.topBarLeading`）：`重置`（非默认筛选时为正常主色可点，仅当已为 `全部时间` 时禁用）或遵循设计稿 `×` 关闭 + 底部「重置为全部时间」（两者在设计稿 v15 中统一确定并在 iOS 1:1 对齐）。
    - 右侧（`.confirmationAction` / `.topBarTrailing`）：突出胶囊 `应用`（`AppDesign.accent`）。
  - 统一所有卡片分隔线缩进（左 `16 pt`、右 `0 pt`）；使用适配内容的 detent（`.medium` / `.height(...)`，展开自定义日期选择器时平滑扩展）。

---

## 四、后续补充区（用户新增问题均追加于此）

- *(暂无新增；后续补充将按编号 `ADD-01` 起追加，先同步核对设计稿 v15 再落地 iOS 端)*
