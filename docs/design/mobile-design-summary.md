# OpenLess 移动端 UI 与动效设计规范（多端参考摘要）

> **原生 iPhone 产品规范与交互对照唯一入口（Duo v2）**：[ios-iphone-duo-design.md](./ios-iphone-duo-design.md) · [ios-iphone-duo-design.html](./ios-iphone-duo-design.html)（展示稿仅作交互对照，不代表客户端已实现）。
> **多端历史动效原型参考**：[mobile-ui-wireframe.html](./mobile-ui-wireframe.html)（32 项历史元素动效标记 · 10 条全局铁律 · P01–P16 总览；仍供 Android / HarmonyOS 及 iOS 既有动效参考）。
> **覆盖平台**：iOS（SwiftUI / Liquid Glass，以 Duo v2 为准）、Android（Kotlin Views）、HarmonyOS（ArkUI）
>
> **旧稿归档与冲突提示**：原自适应提案已归档至 [archive/ios-adaptive-layout.md](./archive/ios-adaptive-layout.md)（交互画板 [archive/ios-adaptive-layout.html](./archive/ios-adaptive-layout.html) 仍依赖 [mobile-ui-wireframe.html](./mobile-ui-wireframe.html)）。以下 §2–§3 中 `104pt` 净空、`56×56pt` 自绘 `+`、概览统计卡、`MKT-01` 下拉刷新等均为**旧原型历史标记**；按 Duo v2 全局准则，**桌面端与移动端一律禁止手动刷新按钮或下拉刷新（纯状态驱动更新）**，原生 iPhone 的导航、侧栏页面操作槽、词典正文顶搜与全宽键盘一律以 [ios-iphone-duo-design.md](./ios-iphone-duo-design.md) 为准。

---

## 1. 全局架构、动效与防跳变铁律（10 条）

| 编号 | 铁律 | 核心规则 | 红线禁止 |
| :--- | :--- | :--- | :--- |
| **铁律 01** | **全局持久共享背景与安全区彻底解耦** | 主画布底色层（`.nav2-shared-bg`）与浅色天蓝氛围层（`.nav2-shared-atmosphere`）独立常驻并覆盖完整视口及安全区（`top: 54pt / bottom: 24pt`），与导航栈彻底解耦。 | 禁止任何推入、返回、展开、下浮或手势拖拽期间出现白边、黑缝、`54pt` 横向接缝、矩形断层或背景闪烁。 |
| **铁律 02** | **转场模式严格互斥，禁止多层叠加与 CSS 抢权跳变** | 卡片进详情走纯几何 Container Transform + 独立未裁切阴影帧（`.nav2-tx-shadow-frame`）+ 同心圆角插值；层级设置页走纯 Navigation Push 单一时间轴，下层静态态禁止使用 `transform !important`。 | 禁止 Container Transform 叠加侧向 Push；禁止 `.under-stack` 写 `!important` 导致设置页第 0 帧直接跳变至 `-22%` 或手势锁死；禁止收拢尾帧白闪抽动。 |
| **铁律 03** | **单一全局 1:1 交互式手势与取消安全状态机** | 左缘滑返由 `.nav2-stage` 单一控制器接管，拖拽期间以 `.nav2-tx-managed` 托管过渡，松手按进度/速度提交或回弹；全局遵循 `prefers-reduced-motion`。 | 禁止子页重复绑定边缘手势；禁止 `pointercancel` / `touchcancel` 误提交返回或锁死翻译左滑删除行。 |
| **铁律 04** | **全局三轨并行重排与非穿插 Peel 剥离时序** | 离场元素置顶沿左下→右上剥离；底部空间释放过半（`computedClearMs`）后再触发剩余元素 FLIP 平滑补位与外层卡片高度同步收缩。 | 禁止后方卡片穿过未剥离卡片导致文字重影；Peel 截帧禁止绘制 `opacity:0` 隐藏祖先子树或 SVG `<defs>/<mask>/<clipPath>` 节点。 |
| **铁律 05** | **类弹窗全部 API 化与单层下浮边界契约** | 所有弹窗、半弹窗、确认框、选择器均封装为可编程 API；破坏性删除用官方 iOS Action Sheet；轻量输入（「添加/编辑新词」）无顶部抓手且不下浮背景；高配置弹窗仅下浮当前顶层（`transform-origin: center top` + `border-radius` 同步过渡）。 | 禁止页面内分散维护弹窗开关状态；禁止高弹窗打开或关闭过渡期间暴露下方二级设置页造成左侧穿帮或状态栏黑块。 |
| **铁律 06** | **全局 Portal 悬浮菜单与「···」独立原位液态变形** | 所有菜单挂载在顶层 Portal（`z-index: 66/68`）并自动防视口裁切；历史与词典「···」按钮以 `380ms` 弹簧原位直接变形为 `26px` 圆角菜单（`corner-shape: round` + 交叉淡出图标），关闭 `270ms` 逆向缩回圆钮。 | 禁止在 `overflow: hidden` 卡片内渲染局部绝对定位菜单；禁止跳过变形中间帧或恢复锚点时出现双影闪现。 |
| **铁律 07** | **零闪烁双阶段多选与原位微更新原则** | 历史与词典多选按「阶段一收起分组标题并统一间距 → 阶段二行右移露出勾选圆环」执行，零 DOM 撕裂；开关、滑块、键盘高度重置、云词库同步、音频播放、分段切换全部原位局部更新。 | 禁止为单个状态变更整页重建 DOM 导致滚动归零、焦点丢失或白屏闪动。 |
| **铁律 08** | **官方键盘 1:1 保真与纯平 2D 深色模式** | 键盘预览严格对齐官方 DictusEngine（玻璃模式胶囊、`#3D7EFF` 蓝麦按钮、iOS 26 `9–10px` 键帽与实时高度缩放）；深色模式全站纯平 2D（`#000000` 画布 / `#1C1C1E` 表面）。 | 禁止使用粗糙示意块替代官方键盘预览；禁止深色模式残留蓝光洗色或 3D 凸起阴影。 |
| **铁律 09** | **自动保存、非阻塞反馈与克制产品文案** | 所有设置项修改即自动保存并即时生效；顶部提示位于导航栏下方（`--safe-top + 56px`）且容器 `pointer-events: none`（仅撤销可点）；产品界面仅保留操作与结果所需文字。 | 禁止 Toast 遮挡返回钮或入侵状态栏；禁止在产品界面中写入实现说明、工程术语或填充解释段落。 |
| **铁律 10** | **严格前后端职责分离（生产落地约束）** | 正式客户端实现中，UI 视图层只负责派发用户意图与渲染 Core / 后端确认后的状态快照，不直接承载持久化、加密同步或跨端落盘逻辑。 | 禁止在前端视图代码内直接写入存储状态机或绕过后端校验的临时写盘逻辑。 |

---

## 2. 导航架构与模块映射（历史原型基线）

```mermaid
flowchart LR
  Dock["底栏左 4 项胶囊 (72.8×48pt)"] --> Home["概览"]
  Dock --> Vocab["词典"]
  Dock --> Styles["风格"]
  Dock --> Settings["设置 (L1 根页 · 104pt 底栏净空 · 顶栏搜索)"]

  FAB["右下独立「+」(56×56pt · 全根页常驻)"] --> Market["风格市场 (L2 · 底部 48pt 搜索)"]
  FAB --> Trans["翻译 (L2 · 底部 48pt 搜索)"]
  FAB --> History["历史 (L2 · 底部 48pt 搜索)"]

  History --> HistDetail["记录详情 (L3 · Container Transform)"]
  Settings --> Voice["语音设置 (L2)"]
  Settings --> KB["键盘设置 · DictusEngine 预览 (L2)"]
  Settings --> Typing["打字设置 (L2)"]
  Settings --> Appear["界面语言与外观 (L2)"]
  Settings --> Dev["开发者模式 (L2)"]
  Settings --> Acc["账户与 E2EE 云同步 (L2)"]
  Dev --> ProvSheet["添加/配置提供商高弹窗 + 半屏选择"]
```

---

## 3. 元素动效标记索引（对应历史交互原型 `mobile-ui-wireframe.html`）

- **全局基础与导航**：`BG-01`（持久共享背景）、`BG-02`（天蓝氛围与纯平深色）、`NAV-01`（滚动联动大标题与渐进模糊顶栏）、`NAV-02`（左缘 1:1 交互滑返）、`TOAST-01`（导航栏下方非阻塞提示）、`ACT-01`（官方 iOS Action Sheet 与三轨重排）
- **底栏与概览**：`DOCK-01`（`[概览|词典|风格|设置]` 4 项底栏弹性滑块与 104pt 净空）、`FAB-01`（`+` 液态 Metaball 飞出菜单：全根页统一含 风格市场 / 翻译 / 历史）、`HERO-01`（3 滑块画报原位切换）、`HOME-01`（统计卡直达历史与 2×2 设置快捷卡）
- **历史与词典**：`HIST-01`（历史底部 48pt 液态搜索栏）、`HIST-02`（`···` 原位变形菜单 · `fill: forwards` 零尾帧闪烁）、`HIST-03`（卡片容器形变展开至三级详情与独立阴影帧）、`HIST-04`（双阶段多选 · 底部搜索平滑让位 3 段操作栏）、`HIST-05`（长按抬起与 Peel 剥离）、`HIST-06`（按日期筛选校验）、`VOC-01`（添加新词轻量弹层）、`VOC-02`（词典 `···` 原位变形 · 零尾帧闪烁）、`VOC-03`（分段滑块与 FLIP 重排）、`VOC-04`（图库式连续框选）
- **风格、市场与翻译**：`STY-01`（风格卡片容器形变与状态同步）、`STY-02`（编辑态整行右移露出选择框与 Peel 剥离）、`MKT-01`（下拉刷新与详情返回静默增量更新）、`TRN-01`（备忘录式滑动删除）、`TRN-02`（输出语言 Portal 菜单与空态联动）
- **设置与开发者模式**：`SET-01`（设置底栏根页净空与二级/三级导航栈无跳变推入返回）、`SET-02`（设置顶栏液态搜索与二级页底部 48pt 搜索栏）、`SET-03`（语音引擎切换、原位检查模型与采集方式菜单）、`SET-04`（DictusEngine 官方键盘预览与 4 档吸附滑块）、`SET-05`（外观、强调色与多语言原位生效）、`DEV-01`（管线平滑折叠与提供商原位增删）、`DEV-02`（添加提供商高弹窗、半屏选择与单层下浮）
