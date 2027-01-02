# 鸿蒙 IME × Android IME 跨端视觉/交互复审（本轮）

基线参考：`/opt/openless-harmony/.agents/worktrees/android-native-main-ui/openless-all/android/kotlin/`
（`ImeTypingPanel.kt`、`ImeCandidateStrip.kt`、`ImeExpandedRows.kt`、`ImeOverlayInkGate.kt`、
`ImeTouchArbiter.kt`、`ImeKeyboardModels.kt`、`ImePalette`、`ImeKeyboardHeader.kt`、`ImeExpandedCandidates.kt`）。
本轮只改 `components/ime/*` 与键盘布局高度，不动 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，
不推送、不装机。

## 一、查明并按 Android 修平的差异

| # | 项 | Android 行为 | 鸿蒙原状 | 处理 |
|---|---|---|---|---|
| 1 | 展开候选长句 | `ImeExpandedRows`：4 列网格；宽度超过一格的候选独占整行，`maxLines=MAX`、`ellipsize=null`，必要时自动换行 | 展开面板只有 `Flex(wrap)` + `maxLines(1)`，长句被挤成一格后截断 | 重写展开布局为 4 列网格：按字号估算自然宽度，超过一格 → `width('100%')` + 不限行数 + 上下 padding，绝不省略号；未超宽项固定格宽 46 高、1 行 |
| 2 | 折叠候选 | 每项软底 chip（key 色 43% 叠加）、圆角 10、内边距 12、最小宽 42、首项 accent | 纯文字无底无最小宽 | 加 `ime_candidate_chip`（base/dark）软底 + 圆角 10 + `minWidth 42` + padding 12 + 项间 2 vp |
| 3 | 候选字号 | `candidateSp` = 16 / 18.5 / 22 | 17 / 19 / 23，设置页文案写 17·21·25 | 统一为 16 / 18.5 / 22，设置页文案同步（否则文案与实现不符） |
| 4 | 手写与 26 键长按冲突 | `ImeOverlayInkGate`：起手在字母键上的滑动先归键，离开键位超过 slop 才转墨迹；键已弹窗/上滑则永不转墨迹 | 叠加手写的 Canvas 直接 `stopPropagation` 吞掉整个字母区，长按/上滑字符完全失效 | 在 `ImeInk` 增加同一语义的门控：Down 转发给 arbiter（键正常按下 + 启动长按计时）；Move 时 `arbiter.pending()` 为假或向上主导 → 交回键（保证上滑字符/弹窗优先）；否则 `arbiter.cancel()` 转墨迹 |
| 5 | 底部空格行光标滑动 | 空格横滑移光标；墨迹在手时 `arbiter.suspendCursor()` 抑制空格滑动 | 空格横滑已实现，但手写笔画进行中仍可拖动空格光标 | 新增 `inkActive` 共享态（墨迹认领时置真），`ImeKey` 光标滑动分支读取并放弃 |
| 6 | 空格键面 | 麦克风图标；光标滑动时显示“◀ 移动光标 ▶”（accent） | 固定画一个空格条边框图形，滑动无反馈 | 改为 `sys.symbol.mic`；滑动中显示 `◀ 移动光标 ▶`（10 vp accent） |
| 7 | 键帽阴影 | `shadowHeight` 3 dp（数字层 1 dp）硬底条，帽体高度 = 行高 − 阴影 | `shadow radius 1 / offsetY 1` 软阴影，键显得扁平 | 键帽 + 底部硬条（`depth` prop，默认 3、数字层 1），按压下沉 1 vp 且底条消失 |
| 8 | 按压配色 | 功能键/回车按压 → key 色；普通键 → `pressed` 色 | 一律 `ime_key_action` | 按 `ImePalette` 规则区分 |
| 9 | 副字符位置 | 右上角（`Align.RIGHT`，约 9.3 dp，色 `secondaryLabel`） | 居中置顶、11 vp | 改右上角 10 vp + 主字下移 2.2 vp（Android `opticalShift`） |
| 10 | 长按/上滑气泡 | `PreviewBubble`：高 ≈30 dp、常规圆角 14（key 底 + separator 描边）；上滑态是 **accent 实底 + 白字**、圆角 11；单字母字号最大、数字次之、多字符最小；与键顶重叠约 8 dp | 54×50、圆角 10、深阴影、上滑态与常规态同样式 | 52×34、圆角 12（上滑态 11 + accent 底 + 白字）、inside border、字号按字形分级、与键顶重叠 8 vp |
| 11 | 顶栏按钮 | 30 dp 圆钮（oval 底），品牌键是圆角 7 的方钮，候选区高 36，展开/收起槽宽 44 | 36×32 圆角 8 的胶囊 | 32×32 圆钮（品牌键圆角 9）、图标 20 vp、品牌 26 圆角 6 |
| 12 | 屏幕顶部编码条 | 高 36、圆角 6、key 底、字号 15 | 高 19、圆角 6、**面板底色**（浅灰，比键暗一档）、14 vp | key 底 + 圆角 8 + 13 vp，落在 54 顶栏的透明上槽 |
| 13 | 数字行高度 | 数字行是同高的一整行键；网格等分 | 28 vp 细条 + 预留 34 vp | 数字行改为整行高，`keyHeight` 按 5 行等分（保留 6 vp 行距），键盘总高不变 |
| 14 | 符号分类选中底 | `palette.separator`（暗色渐变白） | 硬编码 `#1A000000`（暗色下几乎不可见） | 改用 `ImeTheme.separator` |
| 15 | 语言键配色 | `language` 键非 auxiliary → key 色（白） | 全键盘/T9/笔画都涂成功能灰 | 三处语言键改回 key 色；笔画页 符/回车/语音 归 auxiliary 灰 |
| 16 | 工具面板 | 弹窗 `surface` 底 + 圆角 16 + 48 高行 | 直接裸露 chip，无面板容器 | 工具/键盘面板加 `ImeTheme.panel` 容器 + 圆角 14 + 10 内边距，格子圆角 8→10 |
| 17 | 手写候选栏 | 右侧 48 宽候选列、按键样式 | 白字无底、无间距 | 加 key 底 chip + 圆角 6 + 2 vp 间距 + 16 vp 字号，列宽 48→56 |

已核对**无差异、无需改动**的项：字母区三行的 secondary 表（`1234567890` / `~@#!%&*()` / `'/-_:;?`）、
底行权重（1 / 1 / 1 / 2.8 / 1 / 1.1 / 1.6）、Shift 与 ⌫ 权重 1.5、符号页 6 个分类与默认页码位、
T9 的左标点列 46 / 音节列 58 / 4 vp 间距、`ImePalette` 明暗两套色值（`ime_*` 资源逐值一致）。

## 二、本轮改动文件

- `components/ime/ImeHeaderBar.ets`：展开候选网格（整行 + 换行 + 不省略）、折叠 chip、字号、顶栏圆钮、编码条。
- `components/ime/ImeKey.ets`：键帽硬底阴影 + `depth`、按压配色、副字符右上角、气泡重做、空格麦克风/光标提示、`inkActive` 抑制、语言键配色。
- `components/ime/ImeInk.ets`：叠加手写门控（键优先 / 向上滑动交回键 / 离开键位转墨迹）、`inkActive` 生命周期、手写候选栏样式。
- `components/ime/ImeTouchArbiter.ets`：新增 `pending(id)`（供门控判断键是否已认领手势）。
- `components/ime/ImeQwertyKeyboard.ets`：传入门控所需的 arbiter/草稿/阈值/延迟，数字行等高，字母字号 21→20。
- `components/ime/ImeSymbolKeyboard.ets`：分类选中底走主题色，数字页键用 1 dp 阴影与数字字号，符号页快捷行 padding 12。
- `components/ime/ImeT9Keyboard.ets` / `ImeStrokeKeyboard.ets`：语言键配色、笔画页字号/功能键配色、空格长按语音。
- `components/ime/ImeFunctionPanels.ets`：工具/键盘面板容器与格子圆角。
- `pages/InputMethodPanel.ets`：`keyHeight` 按 5/4 行等分与行距，数字行整行高。
- `components/settings/ImeSettings.ets`：候选字号文案与实现对齐。
- `resources/{base,dark}/element/color.json`：新增 `ime_candidate_chip`。

## 三、验证

- `hvigorw --mode module -p module=entry@default default@CompileArkTS --no-daemon`（先清 `entry/build` 与 `.hvigor`）：**BUILD SUCCESSFUL，0 ArkTS 错误**（188 条既有 warning 均为系统能力告警）。
- `scripts/verify-harmony-resource-ids.py`：**76 references match restool**（新增色值后重编译通过）。
- `scripts/test-ime-touch.cjs`：PASS（新增 `pending()` 未破坏仲裁回归）。
- `scripts/test-ime-privacy-bypasses.cjs`、`test-voice-privacy.cjs`、`test-ime-native-port.cjs`、`test-ime-system-data.cjs`：PASS。
- `git diff --check`：无空白错误。

## 四、留给下一轮

1. **展开候选的双侧轨**：Android `ImeExpandedCandidates` 有左侧拼音切分轨（60 dp，`ImePinyinRecall.boundaries`）与右侧动作轨（52 dp：返回/删除/单字·全字/上翻/下翻）。鸿蒙缺 `ImePinyinRecall` 等价物，先只做了整行展开；需先补切分 API 再接轨。
2. **顶栏手势**：Android 顶栏横滑切换 手写/剪贴板/英文（`swipeInputMode`），下滑收起。鸿蒙 `ImeHeaderBar` 拿不到布局状态，需要 `InputMethodPanel` 暴露 step 回调后再接，避免按钮手势与顶栏手势互相抢。
3. **候选横条虚拟化**：Android 只保留可见槽位 + 24 项分页；鸿蒙折叠条仍全量 `ForEach`，候选极多时（云端 + 学习）会有首帧成本。
4. **候选长按遗忘 / 选中态**：Android 长按候选可 `forget`、按压缩放 0.94；鸿蒙尚未接（需要 actor 侧 forget 授权链）。
5. **heights 与手势的联动**：`numbers()` 的 154 vp 门槛与 `keyHeight` 上限 46 是经验值，需真机（含折叠屏/大字体 2×）实测后再调。
6. **真机视觉复核**：键帽硬底 `depth`、气泡重叠 8 vp、`sys.symbol.mic` 视图在三方宿主上的实际像素呈现仍需装机确认（本轮不推送不装机）。

---

# 第二轮（HM-Parity-Loop-2）：复审 + 继续修平

## 一、复审上一轮改动（发现并修补的边界 bug）

| # | 位置 | 问题（复审结论） | 修补 |
|---|---|---|---|
| R1 | `ImeInk.gate` | 门控对**任何**落点都 arm：落在空格行/空白处也会在拖动后转墨迹。Android `ImeOverlayInkGate.begin` 只允许**字母键**起手（`action is Text && length==1 && isLetter`） | 新增 `ImeTouchArbiter.letter(x,y)`（命中项必须是单字母 code）；真实 Down 才置 `armed`；非字母落点直接 `route=3` 全程交回键 |
| R2 | `ImeInk.gate` | `Up` 落在未决状态且超过 slop 时会“认领墨迹”，但认领后没有 `finishStroke`，笔画永久悬挂 + `inkActive` 卡住（空格光标被永久禁用） | Up 分支提前返回：未决状态下 Up 一律交回 arbiter 结算 tap/上滑，绝不新开笔画 |
| R3 | `ImeInk.gate` | 新手势 Down 调 `clear()` 会**丢弃已积累的笔画**，多字连写失效（Android 只在识别提交后清空） | Down 只清 timer/候选、保留 `strokes`；`strokes>=32` 时才禁止再认领墨迹 |
| R4 | `ImeKey` 空格 | 空格键面只看 `label==='空格'` 就画麦克风，导致 T9 / 数字页 / 笔画页的空格也变成麦克风（Android 仅字母层画 mic，其余显示“空格”） | 新增 `micSpace` prop，T9/数字/笔画/表情四处传 `false` |
| R5 | `ImeKey.ink()` | accent 键（回车/返回/←）文字恒为白色。Android `isEnter && !numeric` 时暗色用**黑字** | 新增 `ime_accent_foreground`（#FFFFFF / #000000），accent 键文字改走该资源；LTR 主文字覆盖 |
| R6 | `ImeKey` 阴影/描边 | 回车键暗色阴影应为 `shadow(highlighted)` = 0x3FFFFFFF；功能键描边应为更浅的 `border(auxiliary)` = 0x0D…（鸿蒙统一用 0x1A…） | 新增 `ime_enter_shadow`、`ime_function_stroke`，按 `ImePalette.shadow/border` 逐分支取值 |
| R7 | 气泡位置 | 上一轮记“与键顶重叠 8 vp”有误：Android 容器 `y = key.top - 146*scale + 16*scale`、绘制盒高 `92*scale`，**盒底在键顶上方约 38*scale（≈13 vp）**，并不重叠；且宽 = 键宽 + 72*scale，圆角常规态 `round(14*scale)≈5` | 气泡宽改为 `max(48, 键宽+24)`、高 32、`translate y = -45`（底部离键顶 13 vp）、常规圆角 5、暗色底 #535353（新增 `ime_key_popup_background`）；上滑态 accent 底 + `ime_popup_accent_foreground`（#DADCE0/#202020，同 `palette.surface`） |
| R8 | 语言键 | 上一轮半修：徽标仍渲染 `中/EN`。Android `drawLanguageBadge` 主字 中/英、副字 /英、/中 | 徽标改 `中 /英`、`英 /中`（间距按 15 vp + 11 vp） |
| R9 | Shift 态 | Android `isShiftActive → palette.key`（启用/锁定时的 Shift 是白键），鸿蒙仍是功能灰 | `cap()` 中 `shiftState > 0` 直接返回 key 色 |
| R10 | 数字层键帽 | Android 数字层键帽**内缩 2 × 1.5 dp**、1 dp 硬底、圆角 5.5；鸿蒙只改了 depth，没有内缩 | `ImeKey` 新增 `numeric` prop，按 2/1.5 vp 内缩（命中区不变） |
| R11 | 顶栏/工具栏面板高度 | 工具面板 `Swiper` 固定 `min(152, 4h+18)`，body 剩余留白；Android `toolsPanel` 铺满 body | 改为 `height('100%')` + 分页指示点 |

## 二、继续修平的跨端差异

1. **数字层结构重做**（`ImeSymbolKeyboard`）：Android 数字层不是三行等宽，而是 `ImeNumericGeometry` 五列键盘——
   左轨 `+ - * /`（各 18.75%）、中间 3×3 数字、右轨 `⌫ @ .`（各 25%），底行 `符号 空格 0 返回 回车`（25% 高、五等分）。
   现按该几何重写；`. ` 由“功能灰”改回 key 白，`返回` 改用 Android 专属 `ime_numeric_enter`（#C4C8CF / #54565A，不是 accent 绿），
   数字 17 vp、命令字 13 vp、`⌫` 画图标。
2. **`keyHeight` 行数**（`InputMethodPanel`）：数字页按 5 行 / 24 vp 行距计算，避免 5 行键盘溢出 body；行高上限 46→64（Android 网格铺满 body）。
3. **符号页分类行**：分类图标颜色改回 `palette.secondaryText`（Android 选中态只靠 separator 圆盘，图标不变色），字号 17→19 vp。
4. **⌫ 图标**：Android 全端用 `drawBackspaceIcon` 画箭头 + ×，鸿蒙一直是字体 `⌫`。`ImeKey.face()` 新增 Path 图标（26×18，1.8 vp 描边），
   数字层/笔画页/底行统一。
5. **T9 铺满 body**：行高改 `layoutWeight` 等分（原来固定 `h*4+18`，在 body 里居中留白）；`空格` 显示文字。
6. **笔画页按 `ImeStrokePanel.buildStrokeBody` 重写**：三列结构 = 左标点轨（13.5%，`，。？！`，auxiliary 圆角 6 容器）
   + 中间 3×3 笔划网格（`一丨丿 / 丶乙通配 / 123 分词 语音`）+ 右动作轨（17.5%，`⌫ 重输 ↵`），
   底行 `符号 空格(2.4) 中/英 回车`（3f : 1f 高度）。键改用 `ImeActionButton` 风格：`flat`（无硬底）+ 圆角 9，
   笔划键/空格 key 白、命令键 auxiliary 灰，笔划字号 26。补上 `通配 = 六*` 与 `分词 = '` 的实际动作。
7. **剪贴板页**：页签胶囊改居中（Android `tabPill` 居中 + 两侧留 60 dp），选中态 pill 在胶囊内滑动、标签置于 pill 之上；
   常用语页补右上 `＋`；列表行 padding 12/6、最小高 48、圆角 9、置顶前缀 `↑`（Android 用的是 ↑ 不是 ★）；
   删除色/粘贴键改走 `ImeTheme.error` / `ImeTheme.accent`。新增 `ime_error`（#D70015 / #FF453A）。
8. **顶栏手势**（上一轮遗留 #2）：`ImeHeaderBar` 现在接受 `onStep`，`InputMethodPanel` 用 `modeIndex/stepMode` 复刻
   Android `swipeInputMode` 的 `笔画 → 剪贴板 → 英文` 序列（两端夹紧）；横滑 >80 vp 切模式，下滑 >100 vp 收起键盘。
   按钮仍是点击、候选仍是横向滚动（子手势优先），只有空白顶栏区域响应模式切换。

## 三、验证

- 干净构建（`rm -rf entry/build .hvigor`）后
  `hvigorw --mode module -p module=entry@default default@CompileArkTS --no-daemon`：**BUILD SUCCESSFUL，0 ArkTS 错误**，
  187 条既有系统能力 warning，`components/ime/*`、`ImeTheme.ets`、`InputMethodPanel.ets` **0 新增 warning**。
- `scripts/verify-harmony-resource-ids.py .`：**77 references match restool**（新增 6 个色值 + `ime_error` 后重编译）。
- `test-ime-touch` / `test-ime-privacy-bypasses` / `test-voice-privacy` / `test-ime-native-port` / `test-ime-system-data`：全部 PASS。
- `git diff --check`：干净。

## 四、仍留在下一轮（附原因）

1. **展开候选双侧轨**：Android 左轨 60 dp 拼音切分 + 右轨 52 dp（返回/删除/单字·全字/上翻/下翻）。
   鸿蒙缺 `ImePinyinRecall`/`filterBoundary` 等价 API（`PanelPresentation.ts` 只有展示用切分，不能回灌解码器），
   先接轨会做出点不动的死 UI，故仍未实现；需要先补 actor 侧按前缀过滤的协议。
2. **候选横条虚拟化**：Android 只建可见槽 + 24 项分页；鸿蒙折叠条仍全量 `ForEach`。
3. **候选长按遗忘 / 按压缩放**：依赖 actor 侧 forget 授权链。
4. **长按字母多选气泡**：Android 长按弹出 `UPPER / secondary / lower` 三格气泡并可横向拖选；
   鸿蒙仍是单格 accent 气泡（松手即上副字符），语义等价但少拖选。
5. **手写板**：Android 手写页 = 画布（右 56 / 下 48 留白）+ 右轨 `⌫，。？！` + 底行 `符号 中/英 空格 半/全 123 回车(蓝#2878ED)` + “自由手写” chip。
   鸿蒙手写板仍保留右侧候选 chip 列与通用底行（候选替换依赖 `commitInk` 的本地回调，改写布局会丢失候选入口），需先让候选进顶栏。
6. **语音页**：Android `ImeVoicePanel` 有状态行、模式提示、`RAW/速记/云笔记/取消` chips、150 dp 居中录音钮、结果行与底部键组；
   鸿蒙仍是精简的“状态 + 键盘/录音/⌫”结构，属功能面较大的独立改造（本轮只统一了 accent/错误色）。
7. **真机复核**：数字层五列几何、`flat` 键圆角 9、气泡 13 vp 间距、⌫ Path 图标、顶栏滑动手感需装机（含折叠屏、2× 字体）确认。
