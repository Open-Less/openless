# OpenLess iOS 新 UI 架构与核心链路设计文档

- **适用范围**：OpenLess iOS 主应用（`openless-all/ios/App`）、键盘扩展（`openless-all/ios/Keyboard`，详见 [KEYBOARD.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/openless-all/ios/KEYBOARD.md)）、共享核心宿主（`openless-all/ios/CoreHost`）
- **关联可视化原型**：
  - 8 层等轴测 3D 分层视图：[ios-ui-exploded-view.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-ui-exploded-view.html)
  - 交互与动效真源：[mobile-ui-wireframe.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/mobile-ui-wireframe.html)
  - 动态模块数据架构图：[ios-architecture-dataflow.html](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/docs/design/ios-architecture-dataflow.html)
- **构建与验证**：遵循仓库 [AGENTS.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/AGENTS.md)，在本机使用 Xcode + `iPhone 18 Pro` 模拟器（兼容 iOS 26 API）逐模块构建、实机渲染与交互验收，并保证每次构建后系统盘可用空间 ≥ 50 GB；发布包与跨平台验证走项目 CI。

---

## 1. 新 UI 核心设计原则

1. **8 层正交空间骨架（`L0 → L7`）**：所有界面元素严格按 8 层空间职责分层挂载，边界互斥、安全区连续覆盖。
2. **iOS 26 原生组件与 Liquid Glass 优先**：左侧 4 项底栏、导航栏、全部下拉选择菜单、右上角 `···` 菜单与确认 Action Sheet 统一采用 iOS 官方原生组件与 Liquid Glass 材质。
3. **容器刚体化，文字锁定在卡片内**：所有列表卡片采用统一刚体合成容器（`RigidCardContainer`），内部文字、图标与底板共享同一局部坐标系与变换矩阵。
4. **前后端单向数据流**：UI 层只派发用户意图并渲染应用层确认后的不可变快照；语音采集采用「网页采集 + PiP 画中画」自动互补；端到端加密云同步按 8 类白名单与桌面端双向互通。

---

## 2. iOS UI 8 层空间骨架规范（`L0 → L7`）

从手机屏幕最底层向上，OpenLess iOS 完整 UI 划分为 8 个职责清晰的垂直层级：

```mermaid
flowchart BT
  L0["L0 手机机身与 iOS 桌面底座\nSpringBoard / Display Root · 393×852pt"] --> L1
  L1["L1 窗口基底与持久共享画布\nUIWindow Root Canvas · ignoresSafeArea(.all)"] --> L2
  L2["L2 页面布局结构与滚动视口\n安全区网格 · 104pt 底栏净空"] --> L3
  L3["L3 卡片固定容器与锁定文字\nRigid Composite Card · compositingGroup"] --> L4
  L4["L4 原生导航栏与液态玻璃底栏\nUINavigationBar + Native UITabBar + 原位搜索"] --> L5
  L5["L5 全视口暗遮与高斯模糊层\nRoot Scrim · 覆盖顶部 54pt 状态栏与底部安全区"] --> L6
  L6["L6 浮层 / 原生菜单 / 居中浮起弹窗\n右下 + 飞出 · Native Menu · Center Lift · DialogAPI"] --> L7
  L7["L7 系统状态栏 / 灵动岛与非阻塞提示\nStatus Bar · pointer-events:none Toast · 居中撤销"]
```

### 2.1 逐层架构契约表

| 层级 | 名称 | iOS 原生承载载体 | 空间与安全区契约 | 承载元素 |
| :--- | :--- | :--- | :--- | :--- |
| **L0** | **手机机身与 iOS 桌面底座** | SpringBoard / Display Window Root | 全屏物理坐标系（逻辑 `393×852pt`） | 系统桌面壁纸、图标网格、系统 Dock；退后台时 PiP 窗口由系统合成于此基准之上 |
| **L1** | **窗口基底与持久共享画布** | `UIWindow` Root Canvas（`ignoresSafeArea(.all)`） | 完整覆盖顶部 `54pt` 与底部 `34pt` 安全区，常驻不动 | 浅色 `#ECEEF2` 底色 + 顶部天蓝径向氛围；深色纯平 2D `#000000`；二级推入页自带同源不透明连续底板 |
| **L2** | **页面布局结构与滚动视口** | Native `TabView` 子页 `ScrollView` / `List` | 左右统一 `16pt` 外边距；根页底部预留 `104pt` 底栏净空 | 概览（首次启动与使用态骨架一致）、词典、风格、设置根列表 |
| **L3** | **卡片固定容器与锁定文字** | 刚体合成容器（`RigidCardContainer` + `.compositingGroup()`） | 每张卡片独立局部坐标系，文字、图标、底板、边框合为单一渲染单元 | 历史卡片、风格卡片、风格市场卡片、概览统计卡与快捷卡 |
| **L4** | **原生导航栏与液态玻璃底栏** | 原生 `UINavigationBar` + iOS 26 原生 `UITabBar` / `TabView` | 顶部 `44×44pt` 按钮；底栏左 4 项原生胶囊 + 右侧独立 `56×56pt` `+` 位；中央内容区镂空 | 左 4 项底栏 `[概览\|词典\|风格\|设置]`、官方 Kubai SVG 图标、设置页右侧原位展开搜索与独立 `×` |
| **L5** | **全视口暗遮与高斯模糊层** | 根窗口最外层 Backdrop（`ignoresSafeArea(.all)`） | 覆盖 `y = 0..852pt`（包含顶部 `54pt` 状态栏与底部 `34pt` 安全区） | 展开右下 `+` 菜单、风格长按居中浮起预览、词典编辑面板时激活；点击空白收起 |
| **L6** | **浮层 / 原生菜单 / 居中浮起弹窗** | `GlassEffectContainer` + 原生 `Menu` / `UIMenu` + `DialogAPI` | 挂载于 L5 之上；原生菜单由 UIKit 自动锚定防裁切 | 右下 `+` 液态飞出菜单、全站下拉与右上角 `···` 原生菜单、风格长按正中浮起预览、词典编辑面板、规范对齐的删除 Action Sheet |
| **L7** | **系统状态栏 / 灵动岛与非阻塞提示** | System Status Bar + Non-Blocking Overlay | 状态栏 `0..54pt`；顶部 Toast 位于 `safeTop + 56pt`；撤销胶囊位于下半屏居中 | 灵动岛、时间/信号/电量、非阻塞顶部反馈条、居中纯蓝色撤销胶囊 |

---

## 3. 卡片刚体容器与三轨删除机制（L3）

1. **统一刚体容器绑定（`RigidCardContainer`）**：
   - 每张卡片的底板、圆角描边、图标、元信息与正文全部作为直接子层包裹在同一容器内，并在容器外层施加 `.compositingGroup()`，确保卡片壳体与内部文字共享同一变换矩阵（平移 / 缩放 / 旋转 / 透明度）。
   - 过渡动画期间保持卡片内部字号、行数与内边距恒定，只对整个容器执行几何变换。
2. **三轨并行删除时序**：
   - **阶段 1（剥离上翻，`0 → 360ms`）**：被删除卡片提升 `zIndex`，整张刚体容器沿左下 → 右上剥离上翻并淡出，内部文字随容器同步离场。
   - **阶段 2（空间释放过半，`~180ms` 起）**：离场卡片底部空间释放过半后，下方每张卡片以刚体整体平移方式平滑上移补位，零重影、零闪烁。
   - **阶段 3（外层容器同步收缩）**：列表高度与下方卡片位移沿同一弹簧曲线同步收敛，并弹出底部居中纯蓝「撤销」胶囊。

```mermaid
sequenceDiagram
  participant Target as 被删卡片 (L3 刚体)
  participant Below as 下方卡片列表 (L3 刚体组)
  participant Undo as 底部居中撤销胶囊 (L7)

  Target->>Target: t=0ms: 置顶 zIndex，整卡(壳+字)同步剥离上翻
  Note over Target: compositingGroup 锁定文字与底板坐标 1:1
  Target-->>Below: t=180ms: 底部空间释放过半，触发补位信号
  Below->>Below: 下方每张卡片作为整体平移上移 (文字随卡片 1:1 刚体同步)
  Below-->>Undo: t=360ms: 弹出底部居中纯蓝「撤销」胶囊
```

---

## 4. 新 UI 各页面模块规范

### 4.1 概览页（`HomeScreen`）
- **统一页面骨架**：首次启动（零数据）与日常使用态展示同一套完整概览结构，零数据时数值显示 `0`。
- **2 列核心统计卡**：展示 **总输入次数** 与 **节省时间** 两列，点击直达历史页。
- **添加键盘入口**：在概览显要位置呈现「添加键盘」入口卡片，点击直达添加键盘引导页。
- **官方 SVG 矢量插画**：概览页 3 张轮播插画（键盘输入、润色与翻译、端到端加密云同步）及全站常规/设置图标均按官方设计稿使用矢量 SVG 精确绘制。

### 4.2 全局导航壳、底栏、右下 `+` 与二级页转场
- **官方原生 4 项底栏**：左侧 `[概览 | 词典 | 风格 | 设置]` 使用 iOS 26 官方原生 `TabView` / `UITabBar` 液态玻璃底栏，搭配官方 Kubai SVG 图标。
- **右下角独立 `+` 与全视口暗遮**：独立 `56×56pt` 液态玻璃 `+` 按钮及其飞出菜单挂在 L6；展开时激活根窗口 L5 全视口暗遮与高斯模糊，完整覆盖顶部 `54pt` 状态栏与底部 `34pt` 安全区。
- **全站官方原生菜单**：语音设置、语音增强、键盘设置、打字设置的所有下拉选择，以及历史页/词典页右上角 `···` 菜单，均采用 iOS 官方原生 `Menu` / `UIMenu`（自动锚定与 Liquid Glass 液滴展开）。
- **二级页连续不透明转场**：所有推入二级页（帮助中心与全部设置子页）自带与 L1 同源的不透明连续画布，推入与侧滑返回亮度与位移沿平滑曲线 1:1 过渡。

### 4.3 风格页与风格市场
- **精简无长描述卡片**：风格页与风格市场卡片均仅展示简洁标题（如「原文」「轻度润色」）与必要状态/操作控件，卡片紧凑轻快。
- **编辑态与居中长按浮起**：
  - 进入编辑态时，每行风格整体右移露出勾选框，支持多选删除；
  - 长按风格卡片时，卡片浮起在**整个页面正中央**，配合全视口暗遮呈现原生上下文操作菜单。

### 4.4 历史页、词典页与 `DialogAPI` 弹窗体系
- **历史页**：列表基于 `RigidCardContainer` 实现剥离上翻删除 + 刚体补位 + 居中纯蓝撤销胶囊；右上角 `···` 使用原生 `Menu`；点击卡片以原生 `.navigationTransition(.zoom)` 从原位展开全屏详情。
- **词典页与全站 `DialogAPI`**：
  - 全站弹窗、编辑面板、确认框、选择器统一经 `DialogAPI` 编程式唤起并管理生命周期；
  - 词典「添加/编辑新词」弹层紧贴键盘顶部精准对齐，不引起背景页下浮；
  - 全站破坏性删除确认框统一采用规范居中对齐的官方 iOS Action Sheet。

### 4.5 设置页搜索与键盘设置 1:1 预览
- **设置页原位展开搜索**：点击搜索圆钮后，搜索栏在顶栏右侧原位向左平滑展开，右侧出现独立 `×` 圆钮；收起时沿原路径平滑缩回，全程位置稳定不跳动。
- **键盘设置页 1:1 实时键盘预览**：使用 Swift 按真实 OpenLess 键盘（DictusEngine）的键帽比例、工具栏、风格胶囊、蓝麦按钮、配色与圆角 1:1 实时绘制预览，与高度滑块及语音按钮位置选项即时联动。

---

## 5. 核心功能链路架构（语音、PiP、后处理与云同步）

### 5.1 网页采集与 PiP 画中画：自动互补协作
- 采用**自动互补协作机制**（单一默认策略，无需用户手动切换采集模式）：日常优先由网页采集即时无跳转响应，PiP 自动隐藏保活作为后台常驻与复杂链路的无缝兜底。
- 音频会话与 PiP 管线解耦：维持稳定的保活会话，启动录音前校验输入格式并配置首帧 PCM 到达看门狗（1.2s），录音结束或取消瞬间立即释放硬件麦克风。

### 5.2 语音提供商切换与后处理润色 / 翻译全链路
- 用户选择的本地/云端 ASR、LLM 或全模态（Omni）提供商在全链路即时生效并持久化。
- 网页采集与 PiP 两条路径均完整支持云端识别、风格润色与实时翻译，最终经事务化校验准确上屏并写入历史记录。

```mermaid
flowchart LR
  KB["键盘语音触发"] --> Router["自动互补调度器\n(网页采集 ↔ PiP 保活)"]
  Router -->|"优先无跳转采集"| Web["网页音频采集"]
  Router -->|"后台保活 / 协同接管"| PiP["自动 PiP 隐藏保活采集"]
  Web --> ASR["当前已选语音提供商\n(本机 / 云端 ASR / 全模态)"]
  PiP --> ASR
  ASR --> Post["后处理引擎\n(风格润色 / 实时翻译)"]
  Post --> Insert["事务校验上屏并写入历史"]
```

### 5.3 端到端加密云同步范围（8 类白名单）
- **双向同步白名单（手机端 ↔ 桌面端 E2EE 加密互通）**：
  - **风格与风格包**：`StylePacks`
  - **词典完整体系**：`Dictionary`、`VocabularyPresets`、`Corrections`
  - **API 提供商与密钥**：`Channels`、`ProviderCredentials`
  - **历史记录与统计**：`History`、`Activity`（本地音频文件不上云）
- **本机隔离字段（不同步）**：`Preferences`、`UiPreferences`、`DeviceProfile`。
- **跨端透传保护**：iOS 端在导出与三方合并中不读取、不应用、不覆盖上述本机隔离字段，并原样透传保留远端加密备份中桌面端已有的设置字段。

---

## 6. 分阶段开发与模拟器验收路线

每个阶段完成后必须在本机 `iPhone 18 Pro` 模拟器实机安装、操作并截图验证通过，方可进入下一阶段：

| 阶段 | 模块 | 核心交付与实机验收点 |
| :--- | :--- | :--- |
| **Phase 1** | **底层骨架与导航壳（L1 / L4 / L5 / L6 / L7）** | 持久不透明画布、官方原生 4 项液态玻璃底栏、右下 `+` 与覆盖状态栏的全视口暗遮、全站原生 `Menu`、统一 `DialogAPI` 对齐弹窗 |
| **Phase 2** | **卡片刚体容器与核心列表页（L2 / L3）** | `RigidCardContainer`、历史页剥离删除与刚体补位、精简风格页 & 风格市场（编辑右移勾选、居中长按浮起）、词典页与键盘贴合编辑弹层 |
| **Phase 3** | **概览页、官方 SVG、设置搜索与键盘 1:1 预览** | 统一概览页（2 列统计 + 添加键盘入口 + 官方 SVG 轮播）、设置页原位展开搜索与 `×`、键盘设置页 Swift 1:1 真实键盘预览 |
| **Phase 4** | **键盘扩展（Dictus + Rime + SymSpell）与语音互补链路** | 按 [KEYBOARD.md](file:///Users/lvbaiqing/orca/workspaces/openless/ios-consolidated/openless-all/ios/KEYBOARD.md) 重建键盘与低内存语音交接、提供商切换全链路生效、双路径润色/翻译上屏零崩溃 |
| **Phase 5** | **8 类白名单 E2EE 云同步与全量验证** | 双向加密同步与本机设置隔离透传验证；本机模拟器全路径回归 + 云端 CI 测试与 IPA 打包验收 |
