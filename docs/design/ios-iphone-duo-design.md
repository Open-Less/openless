# OpenLess · iPhone Duo 交互与自适应设计规范

- **文档状态**：已审定（Duo v2，原生 iPhone 产品规范与交互对照唯一入口；文中目标设计与交互展示稿不代表已实现，落地状态须以源码与真机/模拟器实测验收为准）
- **规范路径**：[ios-iphone-duo-design.md](./ios-iphone-duo-design.md) · 独立交互展示稿 [ios-iphone-duo-design.html](./ios-iphone-duo-design.html)
- **替代与归档关系**：本套规范**正式替代并归档**原有 [archive/ios-adaptive-layout.md](./archive/ios-adaptive-layout.md)、[archive/ios-adaptive-layout.html](./archive/ios-adaptive-layout.html)、[archive/ios-adaptive-preview.css](./archive/ios-adaptive-preview.css)、[archive/ios-adaptive-preview.js](./archive/ios-adaptive-preview.js)，并同步闭环 [ios-spec.md](./ios-spec.md) §1.2 中关于底栏实现的遗留设计冲突。
- **依据基准**：`openless-all/ios` 当前实现（`AdaptiveLayout.swift`、`AppDesign.swift`、`LiquidGlassChrome.swift`、`RootShellView.swift`、`HomeScreen.swift`、`VocabularyScreen.swift`、`StylesScreen.swift`、`SettingsScreen.swift`、`AccountSettingsScreen.swift`、`DeveloperSettingsScreen.swift`、`HistoryScreen.swift`、`SharedKeyboardModels.swift`、`KeyboardViewController.swift`、`GiellaKeyboardView.swift`、`KeyboardVoiceCoordinator.swift`、`VoiceSessionUseCase.swift`、`CoreHost/src/voice.rs`）与 Apple 官方 **iPhone Duo HIG** / **iOS 27.1–27.3 SDK**（`UIVerticalBarEdge`、`GeometryProxy.reservedRegions(kind:)`、`UIHingeInteraction` / `onHingeChange`、`UIKeyboardLayoutGuide`、Liquid Glass）。

> [!IMPORTANT]
> **跨端全局架构铁律与核心设计原则**
> 1. **零手动刷新按钮 · 纯状态驱动更新（桌面端 + 移动端全局统一）**：桌面端（macOS / Windows）与移动端（iOS / iPhone / iPhone Duo / iPad）**全局禁止出现任何手动「刷新 / Refresh / 重新拉取 / 手动同步」按钮或下拉刷新入口**。所有界面状态一律由**用户变更操作实时触发**，结合**窗口/生命周期/网络连通性转换**与 **Core 响应式状态流**自动更新。
> 2. **原生 Liquid Glass 导航 + 侧栏页面操作槽位 + 全套玻璃化 `+`**：4 项主导航（`概览 / 词典 / 风格 / 设置`）采用 Apple 官方原生 Liquid Glass 导航体系；iPhone Duo 侧边竖栏形态下，利用侧栏上部空白区承载**页面操作槽位**（词典 `···`、风格右上操作、设置搜索 `⌕`、历史 `···` 等，**词典搜索框继续保留在词典正文顶部原位置**）；独立 `+` 按钮及其展开后的**全部部件**升级为 Apple Liquid Glass。
> 3. **对标 Apple 官方 iPhone Duo 键盘（100% 贴边全宽 · 零右侧空白）+ 根治 `#1680`**：停靠键盘在任何姿态下均 **100% 铺满底部完整宽度（Edge-to-Edge）**，主应用侧边竖栏随 `UIKeyboardLayoutGuide` 自动退让，彻底消除键盘右侧留白；坚持轻量单栏听写覆层与 `50–70 MB` 内存红线，并以可恢复状态机根治 `#1680` `polishFailed` 后语音卡死与漏插文本问题。

---

## 1. Apple 官方 iPhone Duo 规范与本设计决策对照表

下表严格区分 **Apple 系统强制行为**、**Apple HIG 推荐实践**、**OpenLess 确认的产品决策**，以及**对照现有代码的差异整改项**：

| 规范维度 | Apple 系统行为 / SDK 机制 | Apple HIG 建议 | OpenLess 确认的产品决策 | 现有代码审计与整改边界 |
| --- | --- | --- | --- | --- |
| **状态驱动与零手动刷新**（跨端全局铁律） | SwiftUI / 现代桌面声明式状态流与操作系统生命周期通知天然支持按变更事件驱动视图重绘。 | 避免把底层缓存同步暴露为需要用户反复点击的「刷新」按钮，用即时反馈与状态指示替代手动拉取。 | **桌面端与移动端所有页面一律不设任何手动刷新按钮**（含概览、设置、账户与云同步、词典、风格、风格市场、翻译、历史、模型渠道等）；全部改为**由用户操作触发并据此自动更新状态**。 | 必须移除 `HomeScreen.swift:94–106`（`homeRefreshButton`）、`AccountSettingsScreen.swift:440–459`（`.refresh` 手动同步行）、`DeveloperSettingsScreen.swift:638–645`（`.refresh` 按钮）、各列表 `.refreshable` 修饰符及词典菜单内手动「同步至键盘」项，详见 §1.1。 |
| **侧边竖向控制与页面操作槽位**（Vertical controls） | iPhone Duo 合起外屏、展开内屏横屏、竖栏半开态及双应用分屏下，系统通过 `UITraitCollection.verticalBarEdge`（iOS 27.1+）指定侧边竖栏所在边（`.trailing` / `.leading`），与摄像头、状态区共享该侧边；内屏竖屏返回 `.unspecified` 恢复底部横栏。 | 侧边竖栏自上而下排布：摄像头与状态区 → 返回/关闭动作 → **当前页面工具控制项** → 弹性留白 → 底部主导航，充分利用侧栏空白并减轻窄幅正文顶栏拥挤。 | **将各页面右上角控件统一移入 Duo 侧边竖栏空白区的「页面操作槽位」**：包含**词典页 `···` 三点菜单**（**词典页「搜索词条」搜索框继续保留在词典正文顶部原位置**）、**风格页「选择风格 + 风格市场」**、**设置页搜索 `⌕`**、**历史页 `···`** 等；非竖栏姿态（`.unspecified`）保留在顶部导航栏右侧。 | 当前 `VocabularyScreen.swift`、`StylesScreen.swift:87–102`、`SettingsScreen.swift`、`HistoryScreen.swift:166–209` 在 Duo 竖栏态仍把右上角按钮留在正文内联标题行，挤占外屏窄标题行空间；须按 `verticalBarEdge` 迁移至侧栏页面操作槽位。 |
| **主标签栏与 Liquid Glass**（Tab bars） | iOS 26/27 原生 `TabView` / `UITabBar` 自动提供 Liquid Glass 折射材质、系统缩放、横竖平滑过渡、滚动最小化及 VoiceOver/大字查看器支持。 | 标签只代表顶级页面，保留各自导航栈，在普通二级详情中保持标签可见（iPhone Duo 尤为重要）。 | **统一采用 Apple 官方原生 Liquid Glass `TabView` / `UITabBar` 承载 4 项真实导航**（`概览 / 词典 / 风格 / 设置`），彻底闭环 `ios-spec.md` §1.2 中自绘底栏与原生底栏的冲突。普通详情页保持标签可见。 | `AdaptiveLayout.swift:425` 须改用 `UIHingeInteraction` / `onHingeChange` 与 `verticalBarEdge`（废除 `UIScreen.screens.count > 1`）；`RootShellView.swift:1196,1244` 全面统一为原生 Liquid Glass `TabView`。 |
| **独立 `+` 按钮与展开体验** | 系统允许在底部标签栏旁或竖栏上方承载独立工具按钮；纯系统 `Menu` 无法承载定制的 `+ → ×` 旋转与上下文分组飞出卡片。 | 保持独立工具动作与主标签视觉分离，避免把动作伪装成第五个标签，不与页面 `···` 菜单混淆。 | **保留 OpenLess 标志性圆形 `+` 按钮与 `+ → ×` 45° 旋转展开体验**，置于 4 项竖向标签上方 `8pt`（横栏置于右侧 `8pt`）；**展开菜单容器、滑动高亮胶囊、高光描边、过渡动画及拉起的轻编辑 Sheet 全部升级为 Apple Liquid Glass**。 | `RootShellView.swift:1624–1635` 当前 `FABFlyoutMenuCard` 硬编码为不透明 `AppDesign.surface`；`RootShellView.swift:269` `DuoRootPlusMenu` 退化为纯系统 `Menu` 丢失了 `+ → ×` 体验。两者须统一升级为全套 Liquid Glass 展开组件。 |
| **保留区域与折痕**（Reserved Regions） | iOS 27.1+ 提供 `GeometryProxy.reservedRegions(kind:)` 读取活动 `.occlusion`（摄像头/状态遮挡）与 `.division`（铰链折痕分隔带），返回的 `frame` 已含交互边距。 | 严禁按机型名称、物理分辨率、宽高比或屏幕中点猜测折痕；无活动 `.division` 时按连续窗口排版，不得凭空保留中缝。 | 半展开 `.division` 优先级高于连续宽度档位；所有卡片、搜索栏、侧栏 `···` 弹出菜单、`+` 展开菜单、居中浮起预览均限制在单个连续面板内，**零控件跨缝**。内屏摄像头 `.occlusion` 自动单侧避让。 | `AdaptiveLayout.swift:81–150` 已实现 `usableRect` / `verticalPanes` / `horizontalPanes`，但 `RootShellView.swift:1827` `RootCenterLiftView`、侧栏弹出菜单与 `+` 浮层须全部绑定单侧连续区域约束。 |
| **材质边界**（Materials） | Liquid Glass 自动适配浅/深色、降低透明度（Reduce Transparency）与增强对比度（Increase Contrast）。 | Liquid Glass 仅用于导航与控制层（L4/L6/L7），避免正文内容卡片玻璃化影响可读性。 | L3 内容卡片继续使用 `AppDesign.swift` 既定不透明表面（浅色画布 `#ECEEF2` / 卡片 `#F8F9FB` / 24pt 连续圆角；深色纯平 `#000000` / 卡片 `#1C1C1E`）。L4 导航栏、侧栏页面工具槽、4 标签栏、搜索栏及 L6 弹出菜单统一使用原生 Liquid Glass。 | `AppDesign.swift` 与 `LiquidGlassChrome.swift` 已有清晰分层；需将 `FABFlyoutMenuCard`、侧栏 `···` 浮层与 `RootCenterLiftView` 菜单面板统一切换至 `.liquidGlassFloatingPanel()`。 |
| **官方全宽键盘与扩展几何**（Keyboard） | 系统停靠键盘窗口（`UIInputWindowController`）在 iPhone Duo 全姿态下**100% 铺满屏幕/分配区底部全宽**；主应用通过 `UIKeyboardLayoutGuide` 感知键盘占位并自动退让侧边竖栏底部控件。 | 严禁在停靠键盘右侧保留应用侧栏空白槽，严禁依赖 `UIScreen.main.bounds` 或小屏横屏 `72pt` 硬编码侧边距挤压键面。 | **彻底消除 iPhone Duo 键盘右侧大块空白**：主应用在停靠键盘弹起时自动隐藏侧栏底部导航与工具槽，键盘 **100% 贴边全宽铺满**（对称紧凑边距 `6.5–10pt`）；竖向折痕下全宽跨屏并沿 `.division` 中轴分体避让，横向折痕下满铺下半面板；维持轻量单栏听写覆层与 `50–70 MB` 内存上限。 | 根因已精确定位至 `SharedKeyboardModels.swift:26,155–156,211,317`、`KeyboardViewController.swift:45,219,1114`、`GiellaKeyboardView.swift:832–839` 及宿主侧栏退让逻辑，详见 §5.1–§5.2。 |

### 1.1 跨端架构原则：零手动刷新按钮与纯状态驱动更新契约

为保持桌面端（macOS / Windows）与移动端（iOS / iPhone / iPhone Duo / iPad）心智高度一致，制定以下全局硬性准则：

1. **界面禁令（Zero Refresh Controls）**：
   - 桌面端与移动端任何页面（概览、词典、风格、风格市场、翻译、历史、设置、账户与云同步、模型服务商/开发者设置、键盘扩展面板）**均不得渲染「刷新 / Refresh / 重新获取 / 手动同步」按钮、旋转刷新图标或下拉刷新控件**。
2. **三类确定性状态驱动源（State-Driven Triggers）**：
   - **用户操作即时触发（User Mutation Driven）**：用户执行任何数据或配置变更（如添加/编辑/启停/删除词条、切换/安装/导入/删除风格包、调整键盘高度或语音入口、编辑模型渠道 API Key / Endpoint、开启/关闭云同步、重新润色历史记录）时，事务落盘后**立即驱动本地 UI 状态更新**，并在后台自动投递跨进程 Darwin 通知（如实时同步键盘词库与偏好）及 E2EE 增量同步队列。
   - **生命周期与环境转换静默校准（Lifecycle & Connectivity Driven）**：应用启动、窗口重获焦点（`scenePhase == .active` / 桌面窗口激活）、键盘扩展唤起（`viewWillAppear`）、网络连通恢复（`NWPathMonitor`）或打开特定配置页时，后台静默完成键盘授权态校验、远端增量合并与风格市场缓存更新，仅在状态发生实质变化时无感刷新绑定视图。
   - **Core 响应式状态流展示（Reactive Status Projection）**：同步与连接状态统一呈现为**只读响应式状态文案或静态徽标**（如账户卡展示「已启用 · 端到端加密自动同步」或「正在同步变更…」），不再诱导用户手动点按刷新。

---

## 2. 原生 Liquid Glass 导航体系、侧栏页面操作槽位与 `+` 全形态规范

### 2.1 三种导航姿态与侧边竖栏完整控件层级

窗口可用宽度 `W` 决定正文列数，**系统 `UITraitCollection.verticalBarEdge` 决定导航横竖与所在侧边**。在 iPhone Duo 竖栏姿态下，侧栏自上而下严格遵循 Apple 官方 `Vertical controls` 五段式层级，充分利用侧栏上部空白收纳当前页面的右上角操作（当停靠键盘弹起时，侧栏下部控件自动退让，详见 §5.2）：

```text
姿态 A：Duo 合起外屏 / 内屏横屏 / 竖栏半开（.trailing）    姿态 B：Duo 双应用分屏左窗（.leading）
┌──────────────────────────────────┬──────┐             ┌──────┬──────────────────────────────────┐
│ 页面标题行（干净无右上角杂项）       │  ●   │ ← 1.摄像头   │  ●   │ 页面标题行（干净无右上角杂项）       │
│ [词典页保留原位：搜索词条输入框]     │ 9:41 │   与系统状态 │ 9:41 │ [词典页保留原位：搜索词条输入框]     │
│ [设置页点侧栏⌕后：顶部展开搜索框]   │  ‹   │ ← 2.返回键   │  ‹   │ [设置页点侧栏⌕后：顶部展开搜索框]   │
│                                  │ (⌕)  │ ← 3.页面操作 │ (⌕)  │                                  │
│ 正文内容区（按连续宽度或折痕分栏）   │ (··) │   槽位(44pt)│ (··) │ 正文内容区                         │
│                                  │      │ ← 4.弹性留白 │      │                                  │
│         ┌─────────────────┐      │      │             │      │      ┌─────────────────┐         │
│         │  Liquid Glass   │◄─10pt│ (×)  │ ← 5.独立 +   │ (×)  │10pt─►│  Liquid Glass   │         │
│         │  + 展开快捷菜单   │      ├──────┤   (上方 8pt) ├──────┤      │  + 展开快捷菜单   │         │
│         │  · 添加新词      │      │ 概览 │             │ 概览 │      │  · 添加新词      │         │
│         │  ───────────    │      │ 词典 │ ← 6.原生 4项 │ 词典 │      │  ───────────    │         │
│         │  · 风格市场      │      │ 风格 │   竖向标签   │ 风格 │      │  · 风格市场      │         │
│         │  · 翻译 / 历史   │      │ 设置 │             │ 设置 │      │  · 翻译 / 历史   │         │
│         └─────────────────┘      └──────┘             └──────┘      └─────────────────┘         │
└──────────────────────────────────┴──────┘             └──────┴──────────────────────────────────┘

姿态 C：Duo 内屏竖屏 / 标准直板 iPhone（.unspecified，底部横栏）
┌──────────────────────────────────────────────────────────┐
│ 页面标题                     [页面右上角操作：··· / 风格 / ⌕] │
│ [词典页固定原位：搜索词条输入框]                             │
│ 正文内容区（内屏竖屏 2 列分组 / 直板 iPhone 1 列）            │
│                                   ┌───────────────────┐  │
│                                   │   Liquid Glass    │  │
│                                   │   + 展开快捷菜单   │  │
│                                   └─────────┬─────────┘  │
│                                             │ 12pt       │
│            [ 概览   词典   风格   设置 ]  8pt (×)          │
└──────────────────────────────────────────────────────────┘
```

### 2.2 侧边竖栏「页面操作槽位（Page Toolbar Slot）」全页面映射表

当 `verticalBarEdge` 为 `.trailing`（合起外屏、内屏横屏、竖向半开、分屏右窗）或 `.leading`（分屏左窗）时，位于「状态/返回区」与「弹性留白 + `+` 按钮」之间的侧边竖栏空白区作为标准 **页面操作槽位**（宽 `44pt` Liquid Glass 圆形或竖向双钮胶囊，最小热区 `44 × 44pt`）：

| 页面 | Duo 竖栏姿态（`.trailing` / `.leading`）侧栏页面操作槽位 | Duo 竖栏姿态下正文顶部区域 | 非竖栏姿态（`.unspecified`：直板 iPhone / Duo 内屏竖屏） |
| --- | --- | --- | --- |
| **概览**（Home） | **留空**（无任何手动刷新按钮，保持极简呼吸感）。 | 仅展示 44pt 玻璃品牌标 + `OpenLess` 标题，**移除原右上角刷新圆钮**。 | 顶部品牌标 + `OpenLess` 标题，**无刷新按钮**。 |
| **词典**（Vocabulary） | 承载 **`···` 词典管理圆钮**（`44 × 44pt` Liquid Glass；进入多选态时原位切换为高亮 `✓` 完成圆钮）。点击向画布内展开 Liquid Glass 词典管理菜单。 | 标题行仅保留「词典」（零右上按钮）；**「搜索词条」搜索框继续固定保留在词典标题下方原位置（全姿态位置不变）**。 | 标题行右侧保留 `···`（多选态为「完成」）；**「搜索词条」搜索框同样固定在标题下方原位置**。 |
| **风格**（Styles） | 承载竖向 Liquid Glass 双钮胶囊（`44 × 88pt`）：上为 **「选择风格」**（勾选圆环图标）、下为 **「风格市场」**（四宫格图标）；进入多选态时切换为 `✓` 完成圆钮。 | 标题行仅保留「风格」（或「选择风格」），移除标题行右侧胶囊，避免紧凑外屏标题拥挤。 | 标题行右侧水平 Liquid Glass 胶囊收纳「选择风格」与「风格市场」（多选态为「完成」）。 |
| **设置**（Settings） | 承载 **设置搜索圆钮 `⌕`**（`44 × 44pt` Liquid Glass；宽屏/半开「左目录 + 右详情」分栏态同样保留在侧栏以服务左目录搜索）。点击后侧栏按钮原位切换为高亮关闭态 **`×`**。 | 未开启搜索时标题行仅保留干净的「设置」；点击侧栏 `⌕` 后，**在设置正文顶部（分栏态仅在左目录列顶部）平滑展开内联 Liquid Glass 搜索输入框**（框内小 `×` 仅清空文字保焦点，点侧栏 `×` 或按 `Esc` 收起搜索框）。 | 未搜索时标题行右侧显示 `⌕`；点按后 `⌕` 原位变 `×`，搜索输入框在标题行内向左平滑展开。 |
| **历史 & 二级页**（History 等） | 侧栏返回槽显示 `‹` 返回圆钮；其下方 `8pt` 的页面操作槽位承载 **`···` 历史管理圆钮**（多选态切换为 `✓` 完成圆钮），点击向画布内展开管理菜单。 | 标题行仅保留「历史」，不再重复放置返回键或 `···` 按钮；底部 `48pt` 搜索胶囊保留在列表底部。 | 顶部导航栏左侧 `‹` 返回、标题「历史」、右侧 `···` 管理菜单；底部保留 `48pt` 搜索胶囊。 |

### 2.3 主导航与 `+` 几何不变量表

| 形态 | 4 项主导航（Apple 原生 Liquid Glass） | 独立 `+` 按钮 | 收起（Scrolled / Minimized）态 | 侧栏弹出菜单与 `+` 菜单展开边界 |
| --- | --- | --- | --- | --- |
| **Duo 右侧竖栏**（`.trailing`：合起外屏、内屏横屏、竖向半开、分屏右窗） | 位于右侧系统栏靠下，胶囊约 `54 × 216pt`（实际边距由系统托管）；展示 Kubai 矢量图标（`chart / book / sparkles / sliders`），提供完整标题与无障碍名称。 | 圆形 `54 × 54pt`，与 4 项竖栏及上方页面操作槽同竖轴对齐，**底边始终位于标签胶囊顶边上方 `8pt`**（`plus.maxY = tabs.minY - 8`）。 | 向下滚动长列表后标签胶囊收敛为当前标签单圆 `48 × 48pt`，`+` 同步缩至 `44 × 44pt` 并随同一弹簧曲线下移，上方页面操作槽保持 `44 × 44pt` 可达。 | `+` 原位顺时针旋转 45° 为 `×`；`+` 菜单与侧栏 `···` 菜单均采用 Liquid Glass **向左侧画布内展开**（右缘距侧栏内缘 `10pt`），**绝不覆盖顶部状态区、绝不跨越 `.division` 折痕**。 |
| **Duo 左侧竖栏**（`.leading`：双应用分屏左窗） | 镜像位于左侧系统外缘靠下，其余完全同上。 | 圆形 `54 × 54pt`，位于左侧 4 项竖栏上方 `8pt`；页面操作槽同样镜像位于左侧竖栏上部空白区。 | 同上，沿左侧竖轴同步收敛。 | `+` 菜单与侧栏 `···` 菜单均**向右侧画布内展开**（左缘距侧栏内缘 `10pt`），绝不越出当前分屏窗口。 |
| **Duo 内屏竖屏 / 标准直板 iPhone**（`.unspecified`） | 底部居中原生 Liquid Glass 4 项横栏（高 `62pt`，宽 `T = min(328, C - 60 - 8)`），图标 + `10.5pt` 标签文字，支持连续滑选透镜与重复点按回顶。 | 圆形 `60 × 60pt`（极窄 `C < 252` 时缩至 `44 × 44pt`），位于标签胶囊右侧 `8pt`，同一水平中线。 | 向下浏览长列表时收敛为当前标签 `48 × 48pt` + 右侧 `44 × 44pt` `+`，水平中线与 `8pt` 间距不变。 | `+` 原位旋转 45° 为 `×`；Liquid Glass 面板**正上方展开**（右缘与 `+` 对齐，底缘距 `+` 顶边 `12pt`）。 |

### 2.4 `+` 展开全套部件与侧栏浮层 Liquid Glass 升级规范

对标当前 `RootShellView.swift:1624–1635` 不透明菜单的升级要求，**`+` 展开后的每一层以及侧栏 `···` 弹出菜单统一纳入 Apple Liquid Glass 体系**：

1. **玻璃面板容器（L6）**：
   - iOS 26+ 使用 `.glassEffect(.regular.interactive(), in: RoundedRectangle(cornerRadius: 28, style: .continuous))`，搭配 `GlassEffectContainer(spacing: 12)` 与 `.glassEffectID` 使触发圆钮与展开面板共享连续物理折射与变形过渡。
   - iOS 16–25 降级为 `.ultraThinMaterial` + 顶部/侧边 `0.75pt` 镜面渐变高光描边（浅色 `white 0.92 → 0.42`，深色 `white 0.24 → 0.07`）+ 柔和环境影。
   - 增强对比度与降低透明度（`accessibilityReduceTransparency`）下自动回退高对比半实心表面并强化 `1pt` 描边，保障文字满足 WCAG AA 对比度。
2. **上下文动作与高亮胶囊**：
   - `+` 菜单内容随当前激活根页动态组合，单列宽度 `208pt`（不超过当前连续面板宽减 `24pt`），每项热区高度 `≥ 46pt`：
     - **词典页**：置顶强调色「**添加新词**」 + `0.5pt` 玻璃发丝分隔线 + 「风格市场」「翻译」「历史」
     - **风格页**：置顶强调色「**导入风格包**」 + `0.5pt` 玻璃发丝分隔线 + 「风格市场」「翻译」「历史」
     - **概览 / 设置页**：「风格市场」「翻译」「历史」
   - 静止态菜单项无嵌套边框；滑动/悬停/按下时以 `.glassEffect(.clear.interactive(), in: Capsule())` + `matchedGeometryEffect` 驱动平滑游走的玻璃选中胶囊，配合 `AppHaptics.selection()`。
3. **L5 根层暗遮与互斥闭环**：
   - 展开 `+` 菜单或侧栏 `···` 菜单时两者自动互斥，并在 L5 激活单次根窗口柔和暗遮，点按外部空白、原按钮或 `Esc` 键原路收回，不穿透底层列表；
   - 打开详情页、进入多选模式或系统停靠键盘弹起时，浮层自动收起且不误触发动作；
   - 由 `+` 拉起的「添加新词」轻输入面板与「导入风格包」Sheet 同步使用 `.liquidGlassSheetPresentation()` 连续圆角材质过渡，保存后即时状态驱动刷新列表。

```mermaid
flowchart LR
  Rail["检测 verticalBarEdge 与键盘停靠态"] -->|"键盘停靠弹起"| DockKB["侧栏底部导航与工具槽退让 键盘 100% 全宽贴边铺满"]
  Rail -->|".trailing 右侧竖栏"| Trail["右侧栏承载 页面操作槽位 + 独立 + + 4项竖向标签"]
  Rail -->|".leading 分屏左窗"| Lead["左侧栏镜像承载 页面操作槽位 + 独立 + + 4项竖向标签"]
  Rail -->|".unspecified 底部横栏"| Bot["顶栏右侧承载页面操作 底栏承载 4项横栏 + 右侧 +"]
  Trail --> InLeft["点 + 或侧栏 ··· 向左侧画布内展开 Liquid Glass 面板 避让折痕"]
  Lead --> InRight["点 + 或侧栏 ··· 向右侧画布内展开 Liquid Glass 面板 约束窗内"]
  Bot --> InUp["点 + 向上方展开 Liquid Glass 面板 点顶栏 ··· 向下展开"]
```

---

## 3. iPhone Duo 全形态自适应布局矩阵

### 3.1 坐标求解与 7 种形态全景矩阵

布局求解严格按以下顺序执行（单一数据源 `AdaptiveWindowGeometry`）：
1. 读取当前窗口坐标系下的 `windowSize`、`safeAreaInsets`、`traitCollection.verticalBarEdge` 与 `UIKeyboardLayoutGuide` 停靠状态（`0` 是合法顶部安全区值，严禁以 `54pt` 兜底覆盖 `0`）。
2. 在 iOS 27.1+ 读取 `GeometryProxy.reservedRegions(kind: .occlusion)` 与 `.division`（仅过滤 `isActive == true`）；扣除安全区与活动 `.occlusion` 的并集得到 `usableRect`（不重复扣减）。
3. 若停靠软件键盘处于激活态，键盘区域直接对齐窗口底部 **100% 全宽**（仅按活动 `.division` 分体或落入下半面板），侧边竖栏下部控件自动退让；否则若存在活动 `.division` 且与 `usableRect` 相交，**半展开双面板求解优先于连续宽度档位**；无活动 `.division` 时按连续可用宽度 `W = usableRect.width` 落入三档：`compact (< 640)`、`medium (640…799)`、`wide (≥ 800)`。正文居中限宽 `C = min(W - 2 × 边距, 1080)`。

| 形态 | 典型逻辑尺寸（示意） | `verticalBarEdge` | 物理/系统保留区 | 宽度档位 / 边距 | 主导航、页面操作槽与 `+` | 页面与官方键盘布局规则 |
| --- | --- | --- | --- | --- | --- | --- |
| **1. 直板 iPhone（基线）** | `393 × 852 pt` | `.unspecified` | 顶部灵动岛 `54pt` + 底部 Home 条 `34pt` | `compact` · `16pt` | 顶栏右侧放页面操作；底部原生 4 项横栏 + 右侧 `+` | 全部页面单列；词典搜索固定在标题下方；设置搜索在顶栏内左扩；停靠键盘 `393pt` 全宽贴边。 |
| **2. Duo · 合起外屏（Closed）** | `466 × 678 pt`（浏览有效宽 `~384pt`） | `.trailing` | **左侧铰链直边（左上/左下直角）** + 右侧圆角；右上摄像头与状态共享右侧竖栏 | `compact` · `16pt` | **右侧竖栏上部承载页面操作槽（词典 `···` / 风格双钮 / 设置 `⌕` / 历史 `···`），下部承载 `+` + 4 项标签** | 标题行纯净单列；**词典搜索框保留在词典正文顶部原位置**；设置点侧栏 `⌕` 在正文顶部展开搜索框；**唤起键盘时侧栏退让，键盘铺满 `466pt` 100% 全宽，零右侧空白**。 |
| **3. Duo · 内屏竖屏（Inner Portrait）** | `669 × 951 pt` | `.unspecified` | 顶部状态区 + 可选角部内屏摄像头 `.occlusion` | `medium` · `24pt` / 列距 `16pt` | 顶栏右侧放页面操作；**底部原生 4 项横栏 + 右侧 `+`** | 概览左右并排；词典/风格 2 列网格（词典搜索保留正文顶部）；设置根页 2 列分组；**停靠键盘铺满 `669pt` 100% 全宽宽幅键面**。 |
| **4. Duo · 内屏横屏（Inner Landscape）** | `951 × 669 pt`（浏览有效宽 `~869pt`） | `.trailing` | 右侧系统竖栏 + 可选内屏摄像头 `.occlusion` | `wide` · `24pt` / 列距 `24pt` | **右侧竖栏承载页面操作槽 + 下方 `+` + 4 项标签** | 概览并排；词典 2 列、风格 2–3 列；设置点选子项进入**左目录 `clamp(300, 0.36C, 360)` + 右详情 `≥ 408`（键盘 `≥ 344`）并排**（点侧栏 `⌕` 仅在左目录顶部展开搜索）；**停靠键盘铺满 `951pt` 100% 全宽，零右侧空白**。 |
| **5. Duo · 半展开（竖向折痕）** | `951 × 669 pt`（含中轴 `.division`） | `.trailing`（跟随系统） | 活动竖向 `.division`（约 `24pt` 含边距）切分 `left` / `right` 两独立面板 | 双面板独立求解 · `16pt` | 右侧竖栏承载页面操作槽 + `+` + 4 项标签（**弹出层全部约束在右面板内，绝不跨缝**） | 卡片按阅读序分落左右面板，零卡片跨缝；词典标题与原位搜索框、设置标题与展开搜索框均锁定在左面板内；**停靠键盘 `951pt` 全宽贴边并沿中轴 `.division` 对称分体避让，零按键跨缝、零右侧留白**。 |
| **6. Duo · 半展开（横向折痕）** | `669 × 951 pt`（含水平 `.division`） | `.unspecified`（随系统） | 活动横向 `.division` 切分 `top` / `bottom` 两面板 | 上下分工 · `24pt` | 浏览态底栏位于下半面板底部；键盘态下半面板归属键盘 | **上半面板**：标题、搜索框、列表或宿主消息输入区；**下半面板**：编辑控制项或 **`669pt` 100% 全宽贴边停靠键盘**（Tabletop 姿态）。 |
| **7. Duo · 双应用分屏（Split-Screen）** | 单窗约 `468 × 669 pt` | 左窗 `.leading` / 右窗 `.trailing` | 系统按窗口所在外缘分配单侧竖栏，另一侧邻接系统分屏把手 | `compact` · `16pt` | **页面操作槽、`+` 与 4 项标签严格随系统外缘镜像**（左窗在左向右扩，右窗在右向左扩） | 单列纯净标题行；**当键盘在分屏窗内唤起时侧栏退让，键盘 100% 铺满当前分配区全宽（`468pt`），绝不残留侧栏空白条**。 |

### 3.2 内屏摄像头 `.occlusion`、折叠连续性与 L0–L7 空间契约

- **内屏摄像头 `.occlusion` 单侧避让**：当 `reservedRegions(kind: .occlusion)` 激活时，仅从顶部可用区扣除该实际矩形，顶栏标题、Toast 与浮层自动单侧避开，**不为对称而在对侧强加黑边，也不缩窄底部全宽键盘**。
- **单一路由与折叠连续性**：`AppRouter.paths[tab]` 始终是唯一业务路径。窗口尺寸与姿态切换仅改变重排表现（单页推入 vs 双栏并排、顶栏控件 vs 侧栏页面操作槽）：**严禁在切屏时调用 `SettingsSearchStore.close()`、严禁以宽度作为视图 `.id()` 导致搜索框失焦、组合拼音丢失或语音会话中断**。
- **L0–L7 空间层级在 Duo 下的边界**：
  - **L0 宿主**：当前窗口实时坐标系、`safeAreaInsets`（允许 `0`）、`verticalBarEdge`、`UIKeyboardLayoutGuide`、`.occlusion` 与 `.division`；严禁读取 `UIScreen.main`。
  - **L1 画布**：`PersistentAppBackground` 全出血覆盖物理边缘（含外屏左侧铰链直角边与侧边竖栏底面），折叠转场零露底。
  - **L2 内容**：底部横栏形态注入实测底栏净空（标准 `80pt`）；侧边竖栏形态移除底部 `80/104pt` 净空（仅留 `16–20pt` 呼吸区），内容右/左缘对齐竖栏内缘；键盘停靠态对齐 `UIKeyboardLayoutGuide.topAnchor` 且水平铺满窗口安全区。
  - **L3 卡片**：沿用 `RigidCardContainer` 不透明表面，竖向折痕下整卡归属单侧面板。
  - **L4 导航与侧栏工具槽**：原生 Liquid Glass `TabView`（4 项）、侧栏页面操作槽（`···` / 风格双钮 / 设置 `⌕`）、独立 `+` 按钮、词典原位顶搜与底部搜索胶囊；空白区不拦截滚动手势。
  - **L5 遮罩**：单次窗口级柔和暗遮，覆盖所有面板与安全区。
  - **L6 浮层**：全套 Liquid Glass `+` 展开菜单、侧栏 `···` 管理弹出层、`DialogAPI`、居中长按预览；全部锚定并裁剪在单个连续可用区域内。
  - **L7 提示**：非阻塞响应式状态 Toast 位于标题行下缘，避开 `.occlusion` 与侧边竖栏。

---

## 4. 主应用各页面展示、侧栏移位与纯状态驱动规格

以下规格严格对齐 `openless-all/ios/App/UI/Screens/` 真实业务内容，并全面落实**无刷新按钮（状态驱动）**与**Duo 侧栏页面操作槽移位**：

| 页面（真实文件） | 窄窗 / 合起外屏（Compact & Duo Vertical Rail） | 展开内屏 / 半展开（Medium & Wide / Division） | 状态驱动更新与侧栏交互红线 |
| --- | --- | --- | --- |
| **概览**（`HomeScreen.swift`） | 顶部品牌行仅保留内联 `44pt` Liquid Glass 品牌标 + `30pt Bold` `OpenLess` 标题（**彻底移除右上角 `homeRefreshButton` 刷新圆钮**）；下方 3 张轮播画报 + 2×2 设置快捷卡（语音设置 / 键盘设置 / 打字设置 / 添加键盘）。 | 当可用宽满足 `左 ≥ 320 + 列距 + 右 ≥ 304`（或竖向折痕左右面板分别满足）时，画报置左、2×2 快捷卡置右；画报按动态字号自适应测高。 | **移除 `.refreshable` 与手动刷新按钮**；键盘扩展授权状态与风格市场静默预热在 `bootstrap`、`scenePhase == .active` 及用户操作返回时自动状态驱动更新。 |
| **词典**（`VocabularyScreen.swift`） | **「搜索词条」44pt Liquid Glass 输入框继续保留在词典正文顶部（标题正下方）原位置**，不移入侧栏、不随列表滚走；**右上角 `···` 三点管理菜单在 Duo 竖栏态移入右侧（或分屏左侧）竖栏空白区操作槽位**（多选态变为 `✓` 完成），正文标题行仅保留「词典」。独立词卡展示「自动添加」胶囊、非零使用次数、启停色点与停用删除线。 | 词卡按阅读序排 2 列；竖向半展开时左右面板各放 1 列，**标题与原位「搜索词条」搜索框锁定在左面板顶部**，`···` 位于右侧竖栏操作槽且弹出菜单严格落在右面板内不跨折痕。 | **移除 `.refreshable` 与菜单内手动「同步至键盘」按钮**：用户新增、编辑、点按启停或批量删除词条时，立即更新状态并经 App Group + Darwin 通知自动同步至键盘词库；搜索词、筛选源与勾选集合跨折痕零重置。 |
| **风格 & 风格市场**（`StylesScreen.swift`、`StyleMarketScreen.swift`） | **在 Duo 竖栏态将原右上角「选择风格」与「风格市场」移入侧边竖栏操作槽位**（竖向双钮 Liquid Glass 胶囊，进入多选态时切换为 `✓` 完成），正文标题行仅保留「风格」；导入 ZIP 位于 `+` 菜单上下文首项。紧凑风格卡展示名称、版本号、可选 `@author` 与「使用 / 当前风格」。 | 按最小卡宽 `288pt`、间距 `16pt` 自动排 1–3 列（竖向半开左右各 1 列）；长按卡片居中浮起预览（`RootCenterLiftView`）菜单升级为 Liquid Glass 并限制在单侧连续面板内。 | **移除风格页与风格市场一切刷新按钮及「下拉刷新」提示文案**；点「使用」切换风格、从市场点「安装」或导入/删除风格包后立即由状态流驱动列表与键盘当前风格同步；内置「原文」禁止勾选删除。 |
| **设置根页与侧栏联动搜索**（`SettingsScreen.swift`、`AccountSettingsScreen.swift`、`DeveloperSettingsScreen.swift`） | **在 Duo 竖栏态将设置搜索圆钮 `⌕` 移入侧边竖栏空白区操作槽位**，正文标题行仅保留「设置」，彻底根除外屏窄宽下标题与放大镜拥挤错位；**点击侧栏 `⌕` 后，侧栏按钮原位变为高亮关闭态 `×`，同时在设置正文顶部平滑展开 Liquid Glass 搜索输入框**。下方依次为账户卡、输入与文字、界面语言与外观、关于、版本号。 | 根页无搜索时 2 列分组；点选任一设置项进入**左目录 `300…360pt` + 右详情 `≥ 408pt`** 并排。分栏态或竖向半开态下点侧栏 `⌕`，**搜索框仅在左目录列顶部展开**，绝不挤动右列详情。非竖栏态（`.unspecified`）下 `⌕` 保留在顶栏右侧向左内联展开。 | **账户与云同步页移除 `syncNowActionRow`（`.refresh` 按钮），开发者模式移除模型列表 `.refresh` 按钮及 `.refreshable`**：登录授权、开关同步、修改配置或打开渠道编辑时自动触发同步与模型拉取，界面仅展示响应式同步状态；切屏绝不调用 `SettingsSearchStore.close()`。 |
| **键盘设置与 1:1 预览**（`KeyboardSettingsScreen.swift`） | 顶部 1:1 实时 `DictusKeyboardPreviewCard`（按真实官方全宽键面比例渲染，零右侧空白）；下方 4 档高度滑块（`90 / 100 / 110 / 120%`，非 100% 显示「重置」胶囊）+ 语音按钮位置 + 空格长按策略 + 震动强度 + 试用键盘。 | 宽屏或竖向半展开详情列宽 `≥ 344pt` 时与左目录并排（侧栏保留设置 `⌕` 供左目录即时检索）；若详情列宽小于自然全宽键盘，等比缩略并标注「缩略预览」，试用键盘时弹起真实 100% 全宽键面。 | 拖动高度滑块或修改语音入口即时状态驱动刷新 1:1 预览与共享偏好，无需刷新按钮；缩略预览比例严禁写回用户高度偏好。 |
| **历史 & 翻译**（`HistoryScreen.swift`、`TranslationScreen.swift`） | **在 Duo 竖栏态将历史页右上 `···` 管理菜单移入侧边竖栏操作槽位**（位于侧栏返回键 `‹` 下方 `8pt`），正文标题行仅保留「历史」；列表按「今天 / 昨天 / 日期」分组，保留底部 `48pt` Liquid Glass 搜索胶囊，`polishFailed` 条目展示「润色未完成，原文已保留」与「重新润色」胶囊。 | 宽屏支持双列或左列表 + 右详情对照；竖向半开底部搜索条经 `AdaptiveBottomSearchContainer` 约束在左面板内；翻译目标语言列表限宽 `680pt`。 | **移除历史页与翻译页 `.refreshable`**：语音听写落盘、点击「重新润色」、剥离删除或撤销操作实时触发响应式历史列表更新。 |

---

## 5. 对标 Apple 官方 iPhone Duo 键盘布局修复（消除右侧空白）与 `#1680` 根因修复

### 5.1 现有 iPhone Duo 键盘「右侧大块空白」根因与代码逐行审计

> **问题定位**：现有 iPhone Duo 上键盘右侧出现一大块空白、键帽偏窄挤压在左侧、布局失衡且视觉不适，是由 **「宿主侧边竖栏占位未退让」** 与 **`openless-all/ios` 键盘几何层 6 处全局屏幕/边距硬编码缺陷** 共同导致的。

| 根因层级 / 文件与行号 | 现状实现代码 | 在 iPhone Duo 上引发右侧空白与比例失调的具体机制 | 对标 Apple 官方实现的整改方案 |
| --- | --- | --- | --- |
| **宿主层侧栏退让缺失**（`RootShellView.swift` / 应用内输入态） | 竖栏形态固定为内容区扣除右侧/左侧竖栏宽度（`~70–84pt`），未在停靠键盘弹起时让出全宽底部带。 | 在 Apple 官方 iPhone Duo（iOS 27 / 27.3）上，系统停靠键盘窗口横跨屏幕底部 **100% 物理全宽**；若主应用或预览仍保留右侧竖栏留白，键盘右侧就会出现一整条刺眼的空白带。 | 监听 `UIKeyboardLayoutGuide`（`KeyboardVisibilityStore`）：**一旦停靠软件键盘弹起，侧边竖栏底部的「4 项标签 + `+` + 页面操作槽」自动平滑退让隐藏**，键盘独占底部 **100% 全宽（Edge-to-Edge）**，仅在键盘上方编辑区顶部保留状态与收起/返回入口。 |
| `PlatformShared/SharedKeyboardModels.swift:26` | `let bounds = UIScreen.main.bounds.size`（`DictusDeviceContext.current`） | 折叠/展开切换与双应用分屏时 `UIScreen.main.bounds` 滞后或返回错误的屏幕基准（如展开 `951pt` 内屏仍按外屏窄宽排版，右侧直接空出一半空白）。 | **彻底废弃无参 `DictusDeviceContext.current`**；改为显式接收宿主实时分配的 `allocatedWidth = inputView.bounds.width` 与局部 `UITraitCollection`。 |
| `PlatformShared/SharedKeyboardModels.swift:155–156` | `let total: CGFloat = sizeClass == .small ? 170 : 175`<br>`let sideInset: CGFloat = sizeClass == .small ? 72 : 4` | Duo 合起外屏（`466×678`）及紧凑分屏窗满足 `max(w, h) < 700`（`sizeClass == .small`）；一旦 `verticalSizeClass == .compact` 或宽高比触发 `isLandscape`，**左右两侧被强行塞入 `72pt` 巨额空白 `sideInset`**，严重挤压键面！ | **废除按 `sizeClass == .small` 硬编码 `sideInset = 72` 的旧款刘海横屏假设**；改为对齐 Apple 官方 Duo 键盘对称贴边边距（外屏/分屏 `6.5pt`，内屏竖屏 `8pt`，内屏横屏 `10pt`），结合实际 `safeAreaInsets` 精确贴边。 |
| `PlatformShared/SharedKeyboardModels.swift:211, 317` | `KeyPlaneGeometry.current(... UIScreen.main.traitCollection)` 与 `DictusTheme.current` 内部读取 `DictusDeviceContext.current` | 全局屏幕 traits 与分屏/折叠局部容器脱节，导致键高、圆角、字号与实际容器宽度错配。 | 统一收敛为纯函数 `KeyPlaneGeometry.resolved(containerSize:safeAreaInsets:traitCollection:divisionRect:)` 与 `DictusTheme.resolved(traitCollection:containerWidth:)`。 |
| `Keyboard/KeyboardViewController.swift:45, 219, 1114–1119` | `hostDeviceContext` 读取 `windowScene?.screen.bounds.size ?? UIScreen.main.bounds.size`，并以 `screen.width > screen.height` 判横屏 | 用整块物理屏幕尺寸替代宿主真实分配给 `UIInputView` 的 `view.bounds.size`，在分屏、半开与内外屏切换首帧算错键面总宽与高度约束。 | 在 `viewDidLayoutSubviews` 与 `traitCollectionDidChange` 中**唯一以 `view.bounds.size`（当 `width > 0` 时）驱动高度约束与槽位重排**，尺寸变化时无动画即时同步 `heightConstraint.constant`。 |
| `Keyboard/DictusEngine/GiellaKeyboardView.swift:832–839` | `let device = DictusDeviceContext.current`<br>`guard device.isPhone, !shouldUseiPadLayout, bounds.width > 0 ... else { return nil }` | ① 内部再次读取全局 `DictusDeviceContext.current` 而非自身 `bounds.size`；② 在 Duo 7.6" 展开内屏 Regular size class 下若触发 `shouldUseiPadLayout` 或设备上下文失配，`keyPlaneSlots()` 返回 `nil` 回退旧式流式布局，造成右侧留白与最后一行功能键宽度失衡。 | 删除 `DictusDeviceContext.current` 调用与排他 `guard`；**无论外屏紧凑档还是内屏宽幅档，一律基于自身实测 `bounds.width`、`bounds.height`、局部 `traitCollection` 及活动 `.division` 生成 100% 满宽槽位矩阵 `[[KeyPlaneSlot]]`**。 |

### 5.2 对标 Apple 官方 iPhone Duo 键盘的全姿态几何契约

```text
Apple 官方 iPhone Duo 停靠键盘全宽契约（键盘弹起时右侧竖栏自动退让，零右侧空白）
┌──────────────────────────────────────────────┐  ┌─────────────────────║─────────────────────┐
│ 9:41  宿主编辑区（备忘录 / 试用键盘）       ● │  │ 左面板宿主上下文     ║ 右面板当前输入框     │
│ ┌──────────────────────────────────────────┐ │  │                     ║                     │
│ │ 正在输入正文...                          │ │  │                     ║                     │
│ └──────────────────────────────────────────┘ │  │                     ║                     │
├──────────────────────────────────────────────┤  ├─────────────────────╫─────────────────────┤
│ [📋] [撤销]                 [✨清晰结构] [🎤] │  │ [📋] [撤销]         ║    [✨清晰结构] [🎤] │ ← 52pt 工具条全宽
│ [Q][W][E][R][T][Y][U][I][O][P]               │  │ [Q][W][E][R][T]     ║     [Y][U][I][O][P] │
│  [A][S][D][F][G][H][J][K][L]                 │  │  [A][S][D][F][G]    ║      [H][J][K][L]   │ ← 竖向 .division
│ [⇧][Z][X][C][V][B][N][M][⌫]                  │  │ [⇧][Z][X][C][V]     ║     [B][N][M][ ⌫ ]  │   对称分体满铺
│ [123][中][       空格       ][  换行  ]       │  │ [123][中][  空格  ]  ║  [  空格  ][ 换行 ]  │   零按键跨缝
└──────────────────────────────────────────────┘  └─────────────────────╨─────────────────────┘
  ▲ Duo 合起外屏 / 内屏竖横屏 / 分屏：100% 贴边全宽     ▲ Duo 半开竖向折痕：100% 全宽 + 中轴折痕分体避让
```

1. **全姿态 100% 贴边满宽几何参数表（零右侧空白）**：
   - **Duo 合起外屏（Closed Cover, `466pt` 宽）**：键盘横跨完整 `466pt` 底部边缘，左右对称 `sideInset = 6.5pt`，单键高 `41–42pt`，`52pt` Dictus 工具条与 4 行 QWERTY 键帽均匀铺满全宽，**右侧零留白**。
   - **Duo 展开内屏竖屏（`669pt` 宽）& 内屏横屏（`951pt` 宽）**：键盘横跨完整 `669pt` / `951pt` 物理宽度，左右对称 `sideInset = 8pt`（竖屏）/ `10pt`（横屏），单键高 `45pt`（竖屏）/ `43pt`（横屏）；平滑采用 Apple 官方展开态宽幅功能键配比（两侧 `⇥ / ⇧ / ⌫ / 换行` 比例舒展协调），`52pt` 工具条、30 柱录音覆层与 `#1680` 恢复条全部全宽均衡对齐，**右侧零留白**。
   - **Duo 半展开竖向折痕（Half-Open Vertical `.division`）**：键盘容器仍横跨 `951pt` 100% 全宽，同时读取输入视图坐标系内的活动竖向 `.division` 矩形，将 `52pt` 工具条与 4 行按键沿折痕带精确切分为左右对称双区（左区 `Q–T / A–G / ⇧–V / 123·中·左空格` 满铺左面板，右区 `Y–P / H–L / B–⌫ / 右空格·换行` 满铺右面板），**既无按键跨压折痕，也无右侧偏斜空白**。
   - **Duo 半展开横向折痕（Half-Open Horizontal / Tabletop）**：上半面板承载宿主文本编辑区，水平 `.division` 折痕下方下半面板承载 `669pt` 100% 全宽贴边键盘（舒适桌面打字键高与底部掌托安全边距）。
   - **Duo 双应用分屏（Split-Screen，单窗 `~468pt` 宽）**：键盘 100% 铺满宿主当前分配输入宽度（左右对称 `sideInset = 6.5pt`），无论处于左分屏窗还是右分屏窗均不残留侧栏空白槽。
2. **严格克制的轻量听写形态（坚守内存红线）**：
   - 维持既有**轻量单栏 `52pt` 听写覆层**：`56 × 36pt` 蓝麦胶囊（`#3D7EFF`）、左侧 `×` 取消胶囊、中间实时波形 + 等宽 `MM:SS`、右侧绿色 `✓` 确认胶囊（竖向折痕态仅沿中轴自然分置左右区，不增加纵向高度或双栏复杂面板）；
   - 严格坚守 **`50–70 MB` JetSam 内存上限**（录音结束立即释放 `WKWebView`、卸载不可见面板宿主）。

### 5.3 GitHub Issue `#1680` 精确根因审计与可恢复状态机

> **问题现象（#1680）**：iOS 语音输入在发生 `polishFailed` 后卡死，且后续语音录音不再插入文本。

经对 `openless-core`、`CoreHost`、`VoiceSessionUseCase`、`KeyboardVoiceCoordinator`、`Mailbox`、`DictusChrome` 全链路逐行审计，定位出 **4 处叠加根因**：

1. **根因 1 · `CoreHost` 吞掉了 `polishFailed` 语义与已转写原文**
   - 软回退路径（`CoreHost/src/lib.rs:342` 默认 `PolishFailurePolicy::UseRawText` → `dictation_engine.rs:1636–1642` → `api.rs:11246`）：LLM 润色失败时核心层写入历史 `error_code = "polishFailed"` 并回退原文，但 `CoreHost/src/voice.rs:1035–1045` 返回给 Swift 的 JSON **缺失 `polishFailed` / `errorCode` 字段**，前端无法感知润色失败。
   - 硬失败路径（鉴权/配额/限流/超时/`context_changed` 失败，`dictation_engine.rs:1643–1660`、`api.rs:10471, 10681`）：核心层已转写并保留 `raw_text` 记入历史 `polishFailed`，但 `CoreHost/src/voice.rs:1050–1056` 直接返回 `Err(err)` **丢弃了 `raw_text`**，既不写 `InsertionRequest` 也不把原文回传键盘。
2. **根因 2 · 主端 `processPendingIPCCommand` 与 `.processing` 阶段互相阻塞，导致后续录音彻底卡死**
   - `App/Application/VoiceSessionUseCase.swift:574–590`：`processPendingIPCCommand()` 持有 `isProcessingCommandQueue = true` 并直接 `await handleIPCCommand(command)`（包括耗时 15–45 秒的 `processStagedAudio` 润色请求）。期间键盘新发的 `.startPiP` / `.cancel` / `.processStagedAudio` 指令全部被 `guard !isProcessingCommandQueue else { return }` **静默丢弃**。
   - `App/Application/VoiceSessionUseCase.swift:647–657`（`startSession`）与 `810–818`（`processStagedAudio`）：当 `phase.isBusy` 时，仅自动取消 `.recording` / `.preparing`，**对滞留的 `.processing` 既不取消也不抢占，直接 `return` 或返回「上一段语音仍在处理」**，造成持久卡死。
3. **根因 3 · 键盘端 `failVoice` 缺乏可恢复态且 `isToolbarVoiceHolding` 未复位**
   - `App/Application/VoiceSessionUseCase.swift:1122–1131`（`failSession`）将 `SharedMemoryVoiceChannel` 置为 `phaseCode = 5 (.failed)` 后清空 `activeSessionID`；`Keyboard/Application/KeyboardVoiceCoordinator.swift:1407–1420`（`failVoice`）仅弹出 4 秒不可点击的 `allowsHitTesting(false)` 文字条（`DictusChrome.swift:387`），既无法重试润色，也无法一键插入原文。
   - `Keyboard/KeyboardViewController.swift:527–547` 监听 `$phase` 时只清理了 `holdVoiceViaSpacebar`，**未在进入 `.failed` 时复位 `chromeModel.isToolbarVoiceHolding` 与 `isToolbarVoiceCancelArmed`**，异常中止可能锁死工具条交互。
4. **根因 4 · 投递竞态导致 `needsPendingInsertionCheck` 永久归零，后续文本不再上屏**
   - `App/Application/VoiceSessionUseCase.swift:1098–1101` 先 `storeInsertion` 再立刻 `resetToIdle()` 广播 `.hostStatus(.idle)`；`Keyboard/Application/KeyboardVoiceCoordinator.swift:714–736` 中，只要某次 `tryDeliverPendingInsertions()` 因焦点/上下文哈希瞬态漂移（`Mailbox.swift:517`）返回 `nil`，就会把 `needsPendingInsertionCheck = false`（`line 732`）；随后 `reconcileHostStatus(.idle)` 把 `phase` 复位为 `.idle`，此后 `textDidChange` 触发的 `tryDeliverPendingInsertionsIfNeeded()` 因 `guard needsPendingInsertionCheck || phase.isBusy` 恒为假而**再也不认领待插入文本**。

#### 修复后的 `#1680` 可恢复状态机与硬性不变量

```mermaid
stateDiagram-v2
  [*] --> Idle
  Idle --> Preparing : 点击或长按蓝麦与空格
  Preparing --> Recording : 采集首帧就绪
  Preparing --> FailedTransient : 权限或采集启动失败
  Recording --> Processing : 松手或点击确认
  Recording --> Idle : 取消录音
  Processing --> Inserting : ASR 与润色成功并写入待插队列
  Inserting --> Idle : 文本上屏并记录撤销
  Processing --> PolishFailedRecoverable : 润色失败保留 rawText 且先释放租约
  Processing --> FailedTransient : ASR 失败或空转写并复位状态

  state PolishFailedRecoverable {
    [*] --> ActionBar : 全宽 52pt 恢复条（重试润色 / 插入原文 / 取消）
  }

  PolishFailedRecoverable --> RetryingPolish : 点重试润色（仅调 polishText）
  RetryingPolish --> Inserting : 重试成功并事务上屏
  RetryingPolish --> PolishFailedRecoverable : 再次失败仍保留原文
  PolishFailedRecoverable --> Inserting : 点插入原文（立即上屏含撤销）
  PolishFailedRecoverable --> Idle : 点取消或直接键盘打字
  PolishFailedRecoverable --> Preparing : 直接点蓝麦开始新录音
  FailedTransient --> Idle : 3秒自动消隐或立即新录
```

**5 条防卡死工程硬约束（必须全部满足）**：
1. **租约先释放，再入恢复态**：进入 `PolishFailedRecoverable(sessionID, rawText, stylePackID, errorReason)` 前，硬件麦克风、`AVAudioSession`、`CoreHost` 会话租约、命令队列锁和 `isToolbarVoiceHolding` 必须 100% 释放。`PolishFailedRecoverable` 的 `isBusy` 必须为 **`false`**。
2. **协议透传 `polishFailed` 与 `rawText`**：`CoreHost/src/voice.rs` 的 `finalize_dictation` 在软回退与硬 `polishFailed` 两条路径均返回结构化 `{ rawText, finalText, polishApplied, polishFailed, errorMessage, historyId }`，严禁丢弃已转写 `rawText`。
3. **命令队列非阻塞调度 + 代际抢占**：`VoiceSessionUseCase.processPendingIPCCommand` 将耗时的 `processStagedAudio` / `finishRecording` 拆出 `isProcessingCommandQueue` 锁外执行；当收到更新 `sessionID` 的 `.startPiP` 或 `.cancel` 时，立即取消并淘汰旧 `.processing` 任务，绝不让超时润色阻塞下一轮录音。
4. **全宽对齐轻量 52pt 恢复交互条**：键盘 `DictusToolbarView` 在 `PolishFailedRecoverable` 状态沿完整键盘宽度原位展示单行 Liquid Glass 恢复条，包含三个清晰动作：**「重试润色」**（直调 `polishText`）、**「插入原文」**（即时写入并支持一键撤销）、**「×」**（放弃当前草稿回 `.idle`，历史仍保留原文）。
5. **待插队列防漏认领**：`KeyboardVoiceCoordinator.tryDeliverPendingInsertions()` 仅在 `mailbox.hasPendingInsertion() == false` 时将 `needsPendingInsertionCheck` 置为 `false`；并在 `viewWillAppear`、`textDidChange`、Darwin `.insertionReady` 及恢复态确认时保持幂等事务认领。

---

## 6. 原生 SwiftUI / UIKit 落地契约与真机/模拟器验收清单

### 6.1 分版本 API 与文件改造映射

| 能力层 | iOS 27.1–27.3（iPhone Duo 完整路径） | iOS 26.x（直板 iPhone / iPad） | iOS 16–25（向下兼容路径） | 涉及源码文件 |
| --- | --- | --- | --- | --- |
| **零手动刷新与状态驱动** | 移除所有刷新按钮与 `.refreshable`，统一由用户变更操作、`scenePhase` / `NWPathMonitor` 与 Core 状态流驱动更新（桌面端同步执行该全局准则） | 同左 | 同左 | `HomeScreen.swift`、`AccountSettingsScreen.swift`、`DeveloperSettingsScreen.swift`、`VocabularyScreen.swift`、`StylesScreen.swift`、`StyleMarketScreen.swift`、`HistoryScreen.swift`、`TranslationScreen.swift` 及桌面端对应模块 |
| **导航与侧栏页面操作槽位** | 原生 `TabView` + `traitCollection.verticalBarEdge` + 侧栏空白区承载词典 `···`（词典搜索保留原位）、风格「选择 + 市场」、设置 `⌕`（联动顶部内联搜索）、历史 `···` | 原生 Liquid Glass `TabView` 底部横栏 + 顶部导航栏右侧控件 | 原生 `TabView` + `.regularMaterial` 降级 | `AdaptiveLayout.swift`、`RootShellView.swift`、`VocabularyScreen.swift`、`StylesScreen.swift`、`SettingsScreen.swift`、`HistoryScreen.swift` |
| **独立 `+` 与全套展开** | 竖栏置于 4 项上方 `8pt`（`trailing` 向左内扩、`leading` 向右内扩）；横栏置于右侧 `8pt` 向上扩；全部使用 `GlassEffectContainer` + `.glassEffect(.regular.interactive())` | 横栏右侧 `8pt` 向上扩；全套原生 Liquid Glass | `.ultraThinMaterial` + 镜面高光细边降级 | `RootShellView.swift`、`LiquidGlassChrome.swift` |
| **官方全宽键盘与侧栏退让** | 键盘停靠时主应用侧栏自动退让；键盘扩展按 `inputView.bounds.width` 100% 全宽贴边排布（对称 `6.5–10pt` 边距，废除 `sideInset = 72` 与 `UIScreen.main`），竖向 `.division` 对称分体避让 | 按宿主 `inputView.bounds.width` 全宽贴边 + `UIKeyboardLayoutGuide` | 同左（零 `UIScreen.main` 依赖） | `SharedKeyboardModels.swift`、`KeyboardViewController.swift`、`GiellaKeyboardView.swift`、`DictusKeyboardPreviewCard.swift`、`RootShellView.swift` |
| **`#1680` 恢复链路** | `VoicePhase.polishFailed(Draft)` + 非阻塞命令队列 + `CoreHost` 透传 `rawText`/`polishFailed` + 全宽 52pt 恢复条 | 同左 | 同左 | `Contract.swift`、`CoreHost/src/voice.rs`、`VoiceSessionUseCase.swift`、`KeyboardVoiceCoordinator.swift`、`DictusChrome.swift` |

### 6.2 真机 / Device Hub 模拟器真实路径验收清单

每一项均须采集窗口尺寸、`verticalBarEdge`、活动 `.division`/`.occlusion` 矩形及首帧/操作后截图：

1. **跨端零刷新按钮与纯状态驱动验收**：逐页巡检移动端（全部 7 种姿态）与桌面端所有页面，确认 **0 处手动刷新按钮/图标**；执行添加/启停词条、切换/安装风格、修改键盘高度、重新润色历史记录，验证本地状态、同步指示与键盘扩展词库均由用户操作实时更新。
2. **Duo 侧边竖栏页面操作槽位验收**：在 Duo 合起外屏、内屏横屏、竖向半开、双应用分屏（左窗/右窗）验证：① **词典页 `···` 移入侧栏空白槽位且弹出菜单向画布内展开，词典页「搜索词条」搜索框保持在词典正文顶部原位置不变**；② **风格页「选择风格 + 风格市场」移入侧栏空白槽位**，正文标题行无多余胶囊；③ **设置页搜索 `⌕` 移入侧栏空白槽位**，正文标题行无 `⌕`，点侧栏 `⌕` 后按钮变 `×` 并在设置顶部（分栏态为左目录列顶部）平滑展开搜索框；④ **历史页 `···` 移入侧栏返回键下方**。切换至直板 iPhone 与 Duo 内屏竖屏时，上述控件自动归位顶部导航栏右侧。
3. **原生 Liquid Glass `+` 全形态展开与折叠连续性**：在 7 种姿态逐一点击 `+`，核验 `+ → ×` 旋转、玻璃折射容器、滑动高亮胶囊与展开方向（下栏向上、右栏向左、左栏向右），确认零跨缝、零遮挡状态区；执行 `Closed → Half-Open → Inner Landscape → Inner Portrait → Closed` 往返，验证路由、设置展开搜索词、词典筛选与编辑草稿 100% 连续保留。
4. **对标 Apple 官方 iPhone Duo 键盘全宽布局验收（零右侧空白）**：在 Duo 外屏（`466pt`）、内屏竖屏（`669pt`）、内屏横屏（`951pt`）、竖向半开（`951pt` 中轴 `.division` 对称分体）、横向半开（`669pt` 下半面板满铺）及双应用分屏（`468pt`）调起键盘，确认：**① 侧边竖栏底部控件自动退让，键盘 100% 贴边铺满底部完整宽度，右侧绝无任何空白留条；② 竖向折痕态零按键跨缝；③ 连续 10 次语音听写内存稳控 `50–70 MB` 以内**。
5. **`#1680` 故障注入验收**：在开发者模式注入 LLM 润色失败（模拟 401/429/超时与软回退两类错误），分别验证：① 全宽 52pt 恢复条立即出现且麦克风/队列锁已释放；② 点「重试润色」成功润色并上屏；③ 点「插入原文」立即上屏并可一键撤销；④ 不操作恢复条直接再点蓝麦或打字，新一轮录音与上屏连续 5 次 100% 正常，零卡死、零漏插。
