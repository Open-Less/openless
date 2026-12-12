# PR #1276 原生 ArkUI 系统组件独立复审闭环

复审基线：`harmony-ime-alignment` / `6697ce0f23525d29b3b72087a189ddbf876e9a94`。接续会话时工作区干净，无遗留修改；原实现的验证记录位于 `harmony-arkui-system-components.md`。本记录覆盖独立复审后的修复与重新验证，不将之前的结果充作本轮结果。

## 发现与修复

### P1：普通 Toggle 会越过 owner 的持久化确认

`SettingSwitch` 原先只对 `requestOnly` 做请求门控，普通模式直接接收 Toggle 的原生 `onChange`。但 SettingsPage 的 `writeBool/writeString`、CredentialsPage 的渠道/自动润色开关、LibraryPages 的启停操作以及 ImeSettings 的 `put/flush` 都可能异步失败或因 busy/未 ready 拒绝请求。此时 `checked` 不变，并不能保证已被用户切换的原生内部状态恢复，存在假开启、假停用及重试方向错误。

修复为统一 owner-controlled 组合：真正的 `Toggle(Switch)` 负责显示，真正的外层 `Button` 负责唯一的点击、物理键盘及读屏激活。内层 Toggle 不参与触摸命中、键盘焦点或读屏节点；`isOn` 始终来自 owner，未确认不改变显示。外层保留 SWITCH role、checked 状态、已翻译的 label/hint 和至少 44vp 的整行触摸区域。没有手绘滑块、定时器或阻止默认事件的非兼容调用。`requestOnly` 保留原有同意流程的成功色。

### P1：SegmentButton 的双向选择可能假报保存成功

原有 `@Link indexes` watcher 只发出请求，owner 因 busy、错误或异步等待未改变 `selected` 时，内部选中项仍可能停留在请求值；凭据管线切换、外观设置会因此与真实设置不一致。

修复为 watcher 发出一次有效请求后，在 `finally` 中显式同步当前 owner 的 `selected`；同步前比较数组内容，避免同步 watcher 重入死循环。真正的异步 ACK 仍经 `@Prop selected` watcher 更新显示，不回写请求；非法、非整数、多选值不能进入单选 owner，失败后可重试同一选项。保留点击、键盘及滑动都经过同一 @Link 桥的结构。

### 同类遗漏与可访问性/布局加固

- `SettingsEntryRow` 是明显遗漏的同类设置导航行，已由 Row + 手动按压/键盘激活改为原生 Button；保留原有尺寸、文案、图标、分隔线及读屏标签，没有增加嵌套可点击项。
- `SegmentButton` 显式设置 API 14 的 `maxFontScale: 2`，不再采用默认 1 倍上限。超出官方 2–5 项范围的兜底仍保留全部选项；使用 Button 内的可换行 Text，避免 `Button(label)` 默认单行截断，且保留最小触摸高度。
- 两处原生 Search 明确给系统清除图标传入主题色，保留清除与独立关闭的不同语义、原有输入回调、展开回调和焦点 ID。
- 统一 Button 节点的读屏标签补回 action 行的 value，以及 meter 行的 hint/当前操作 label，避免只读标题而丢失动态状态。
- List 的直接子节点为 ListItem，内含单个 SettingsNavRow；列表分隔线、最大高度与滚动配置没有发现新增签名或父子约束问题。Progress 的 value/total、Linear 类型及 strokeWidth 声明有效。自适应布局和原有取消、过期选择、防重复等回归继续通过。
- 没有将定制 Dock、复杂业务卡片、只读展示和 IME 手势扩大改造成通用控件；未做无收益的全站重构。

## 本地 SDK API 23 核验

根目录：`/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/ets`。安装的是较新 SDK，核验依据为本次实际使用成员的签名及 `@since`，而非仅以构建成功推断低版本兼容。

| 声明 | 核验项 / 最低 API |
| --- | --- |
| `component/toggle.d.ts` | `ToggleOptions { type, isOn }`、Switch 类型、selectedColor、switchPointColor：8；switchStyle 及 unselectedColor：12。原声明允许 onChange，但本轮不再把它用作未确认的持久化开关。 |
| `component/search.d.ts` | Search(value/placeholder)、textFont、placeholderColor：8；fontColor、searchIcon(IconOptions)：10；cancelButton 的对象重整接口及 icon: IconOptions：12；onChange 的单个 string 参数可匹配 EditableTextOnChangeCallback。 |
| `api/@ohos.arkui.advanced.SegmentButton.d.ets` | SegmentButton、SegmentButtonOptions.tab、ItemRestriction、文字/颜色/内边距配置、@Link selectedIndexes：11；maxFontScale：14。不添加不支持的通用属性/事件，不使用 API 24 enableStateAnimation 或 API 26 材质。 |
| `component/button.d.ts` | Button(ButtonOptions) 内一个 Row/Text 子节点、ButtonType.Normal：7；不依赖新版本默认按钮类型。 |
| `component/common.d.ts` | hitTestBehavior：9；focusable：8；accessibilityLevel：10；accessibilityChecked：13；accessibilityRole 与 SWITCH：18；onClick/onKeyEvent/尺寸/背景/hover/禁用均在 23 以前存在。原生 Button 执行激活，helper 仅隔离按键冒泡，不重复执行 action。 |
| `component/list.d.ts`、`component/list_item.d.ts` | List 可省参数、divider(strokeWidth/color/startMargin)：7；ListItem(value?: ListItemOptions)：10。每个 ListItem 保持单个子组件。 |
| `component/progress.d.ts` | Progress(value/total)、Linear 类型：不晚于 8；LinearStyleOptions.strokeWidth：10。未采用高版本新样式。 |

最低运行版本仍为 `6.1.0(23)`，没有提高版本。CardPressModifier 保持原样，禁止 `instance.animation()` 的运行时回归继续通过。未使用 `any/unknown` 或类型断言绕过新代码检查。

## 本轮重新执行的门禁

日志：`/data-win/openless-cache/agent/scratch/harmony-system-components-review/`。

| 门禁 | 结果 |
| --- | --- |
| `node --test openless-all/app/scripts/harmony*.test.*` | **324 passed / 0 failed / 0 skipped**。新增同步 @Watch 重入、异步 ACK、busy/拒绝、同项重试、异常恢复、无效索引、语言/项数变化以及开关不越过 owner 的可执行回归。旧正则只同步必要的 maxFontScale/清除图标参数，不删除原行为测试。 |
| `devecocli check lint openless-all/harmony/entry/src/main/ets --format json` | **0 errors / 132 warnings**，CLI 汇总 37 files。相对基线增加的两条是透明 Button 背景的 color-value 建议；未禁规则、未改配置，未扩大重构既有性能/颜色建议。 |
| 原生 `assembleHap --no-daemon` | **BUILD SUCCESSFUL，34 executed / 0 up-to-date**。重建前删除 staging 的 entry/build、build、.hvigor 及旧 ETS 树，逐文件核对重新复制的当前 ETS；复用上一轮原生/Rime资产，不触发 Rust 重编。 |
| `verify-harmony-resource-ids.py <staged-project>` | **75 references match restool**。校验的是本轮新构建资源与 ABC。 |
| `audit-harmony-ipc.mjs --check` | 通过；既有覆盖清单 112/210 wired、98 unimplemented，不声称全部 IPC 已实现。 |
| `git diff --check` | 通过。 |

复用的 staging 工程：`/data-win/openless-cache/agent/scratch/harmony-system-components/project/`。本轮输出为未签名 HAP；构建/签名脚本没有修改，签名前资源 ID 门禁完整保留。`PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 相对基线均无 diff。未修改或覆写 `CARGO_TARGET_DIR`，未跑 AOCI，未执行 git push。

## 结论与边界

发现的 P1 已修复，静态签名、行为回归、lint、原生编译及资源 ID 门禁复审通过，仅做本地提交，后续由协调者处理 PR #1276。

没有 API 23 真机触控、原生 SegmentButton 内部动画/滑动、读屏及大字体视觉验收记录；本轮没有签名、安装或设备启动验证。Node 中的 @Watch 重入执行是控制器模型，不替代设备上的 ArkUI 运行时验证。Linux 的 DevEco compat 扫描不受支持，不能将本次声明核验冒充该扫描或真机验收。
