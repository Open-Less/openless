# Harmony ArkUI 系统组件化（PR #1276，初次实现记录）

> 下文为 `6697ce0f2` 的实现和初次验证记录。独立复审发现的受控状态缺陷、修复及最新门禁结果见 [独立复审闭环](harmony-arkui-system-components-review.md)；以该记录描述的最终行为为准。

## 盘点与本轮边界

扫描范围：`openless-all/harmony/entry/src/main/ets/`，主应用共享组件、设置/凭据、历史、风格库/市场、翻译、概览、模型页、输入法设置和弹层入口。

| 区域 / 原实现 | 本轮处理 |
| --- | --- |
| `Kit.ets / SettingSwitch`：Button + Stack + Circle，自管滑块位置和动画 | 改为 `Toggle({ type: ToggleType.Switch })`；保留主题色、51×31 尺寸、翻译和分隔线。密码/同意流程保留 request-only 门控，原生开关不接收触摸、焦点或读屏操作，由可访问的外层行发出请求，只有 owner/Core 的 checked 更新才能显示开启。 |
| `Kit.ets / SearchField`：Row + SymbolGlyph + TextInput + 条件清除按钮 | 改为 `Search`，系统管理搜索图标、编辑和清除；`PinnedSearchBar` 复用它，保留固定栏、gutter 和 hairline。 |
| `library/MarketSearchBar.ets`：图片图标 + TextInput + 清除按钮 | 改为 `Search`；保留 `market-search-input` ID、展开回调，以及始终独立于 query 是否为空的圆形关闭 Button。历史、翻译和市场共用该组件，原有 debounce、关闭清空和焦点撤销不改。 |
| `Kit.ets / Segmented`：Flex + 多个 Button 手绘选中背景 | 2–5 项改为官方 `SegmentButton`；状态通过 `selectedIndexes` 的 `@Link` 及 watcher 转发，不只监听 click，因此键盘/滑动选择也进入同一回调。owner 的外部更新不产生回写。官方限制以外保留换行原生 Button，绝不截断动态选项。 |
| `settings/AppearanceSegment.ets`：测量宽度 + translate 滑块 + 手动 animateTo | 改为本地化后复用上述系统分段组件，删除测量、滑块和动画状态；覆盖外观、画布和凭据模式。 |
| `Kit.ets / RowItem`：可点击 Row + 手动触摸动画、键盘激活 | 改为原生 Button 承载原有布局，系统管理按压、焦点和激活；保留键盘冒泡隔离、用户内容不翻译语义、标题/副标题/值的读屏内容。 |
| `settings/SettingsRows.ets`：profile/action/danger/meter 可点击 Row | 四类交互行改为 Button；action/danger 的 enabled 由系统执行，原有回调保护保留。麦克风电平的两个 Row 手画进度条改为 `Progress(Linear)`。 |
| `settings/SettingsControls.ets`：选项 sheet 的 Scroll + Column，单选 Row 自管键盘/按压 | 改为 `List` + `ListItem` + list divider；选项行改为 Button。保留 bindSheet、自适应居中/底部布局、返回取消、overlay owner、边界/过期选择检查。 |

### 已使用系统组件，保留而不重复重写

- `AppShell.ets` 已使用 `Tabs` / `TabContent`；`ProductNavigation.ets` 保留定制 dock 的布局与选择指示层，避免破坏已验证的返回路由、底部 inset、阴影及浮动导航行为。
- `SettingsPage.ets` 的音频增益/VAD 已使用 `Slider`；`HistoryPage.ets` 的记录列表已有 `List` / `ListItem`。
- 主应用的 sheet/抽屉已由 `bindSheet` 承载；IME 确认已有 `AlertDialog` / `ActionSheet`。`ConfirmDialog` 和表单 header 是 bindSheet 内的内容，不是自行实现的模态窗口。保留破坏性操作、密码输入和恢复预览的专用内容，避免无收益地迁移异步确认语义。
- `PrimaryButton` / `TonalButton` / `TextButton` / `IconButton` 已使用官方 Button；文本/密码编辑已有 `TextInput` / `TextArea`；分隔与符号已有 `Divider` / `SymbolGlyph`。保持现有主题资源与业务内容，不为替换而替换。
- 只读 tag/card、概览图表、录音状态视觉、历史/风格的业务卡片和键盘按键/手势继续作为业务展示层；不把复杂业务卡强行塞进 Select，也不把整个页面改成嵌套 List。

## SDK 声明核验

本地 SDK 根：`/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/ets/`。当前安装的 SDK 声明包含新版本 API，因此逐项检查实际签名及 `@since`，不以“当前 SDK 能编译”代替 API 23 兼容性判断。

| 声明文件 | 本次使用的签名 / 最低版本 |
| --- | --- |
| `component/toggle.d.ts` | `ToggleOptions { type, isOn }`、`onChange((isOn: boolean) => void)`、`selectedColor(ResourceColor)`、`switchPointColor(ResourceColor)`：API 8；`switchStyle(SwitchStyle)` 及 unselectedColor：API 12。 |
| `component/search.d.ts` | `Search({ value, placeholder })`：API 8；`textFont(Font)` / `placeholderColor`：API 8；`fontColor`、`searchIcon(IconOptions)`、`cancelButton({ style })`：API 10；`onChange` 的单个 string 参数兼容 API 23。 |
| `api/@ohos.arkui.advanced.SegmentButton.d.ets` | `SegmentButton`、`SegmentButtonOptions.tab`、`ItemRestriction<SegmentButtonTextItem>`、options 的颜色/字号/buttonPadding、`@Link selectedIndexes: number[]`：API 11。明确不使用 API 24 的 `enableStateAnimation` 或 API 26 material 属性；不向它附加不支持的通用属性。 |
| `component/list.d.ts`、`component/list_item.d.ts` | `List()`、`ListItem()`、`divider({ strokeWidth, color, startMargin })`；保留原有 scrollBar 和尺寸约束，均可用于 API 23。 |
| `component/button.d.ts`、`component/common.d.ts` | `Button({ type: ButtonType.Normal }) { ... }`、enabled、padding、背景、hover、无障碍及 onClick/onKeyEvent，均在 API 23 已存在；原生 Button 自己执行 Enter/Space，helper 只停止按键冒泡，不重复调用 action。 |
| `component/progress.d.ts` | `Progress({ value, total, type: ProgressType.Linear })`、color、backgroundColor、`style({ strokeWidth })`；LinearStyleOptions 的 strokeWidth：API 10。 |

没有加入 AttributeModifier 动画桥接调用；既有 CardPressModifier 的禁止 `instance.animation()` 约束及对应回归仍保留。

## 验证结果

- `node --test openless-all/app/scripts/harmony*.test.*`：**320 passed / 0 failed / 0 skipped**。原有回归保留，4 个既有测试文件中的旧外观契约更新为官方组件契约；新增 `harmony-system-components.test.mjs` 的 4 项测试覆盖原生选择状态桥、外部同步/语言刷新、无效下标、2–5 项边界与大列表兜底、搜索及 Button/Progress 结构。
- `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：**0 errors / 130 warnings**，36 个文件；未关闭规则或修改 lint 配置。
- 原生 `hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug assembleHap --no-daemon`：**BUILD SUCCESSFUL，34 tasks executed / 0 up-to-date**。构建前删除 staging 的 `entry/build`、`build`、`.hvigor`，完整同步当前 ETS；复用既有 Rust/Rime 产物，不修改 `CARGO_TARGET_DIR`，没有重编 Rust。
- `verify-harmony-resource-ids.py <staged-project>`：**75 references match restool**。构建/签名脚本及签名前资源 ID 门禁未改。
- `git diff --check`：通过；三个禁改文件无 diff。

构建和日志目录：`/data-win/openless-cache/agent/scratch/harmony-system-components/`（`node-tests.log`、`lint.log`、`assemble.log`、`project/`）。本轮 HAP 未签名；未进行 API 23 真机/视觉验收，不声称这些项目已通过。没有运行 AOCI，没有执行 git push；仅本地提交，后续由协调者独立复审后再处理 PR #1276。
