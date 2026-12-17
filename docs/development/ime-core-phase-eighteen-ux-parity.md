# IME 第十八批：本地公式、拼音中间编辑与双端原生体验

基线 `c2c28a0f`，分支 `feat/ime-tx-foundation`，继续更新 PR #1544，不新建 PR。
范围仅 Core 的移动端共享事务能力、Android Kotlin / Rust、鸿蒙 ArkUI / Rust；不修改 iOS。
只允许 `git push fork feat/ime-tx-foundation`，不推送 origin。

## 开关、宿主与实现边界

- 原有 actor、learning、calibration、glide 灰度默认值不变。计算、草稿中间编辑、
  双空格事务替换、自动空格和颜文字事务上屏，使用现有 opt-in actor 主人链路。
- 不满足普通字段、可验证宿主、有界全文读回等准入条件时，不通过新功能绕过旧路径。
  颜文字入口会提示先启用事务输入/确认已有草稿，不偷偷调用旧 commitText 写入。
- 保留旧 Rime/英文提交路径；Android 非 actor 的拼音预编辑点击仍确认原文。
  切换数字/符号页只重绘当前 actor 快照，不再让旧候选刷新盖掉事务公式/拼音候选。
- 新的输入框位置是**键盘内原生草稿框**，不是向宿主发送 OS composing region。
  候选栏位置则把同一草稿和光标编辑控件放进原生候选滚动区；两种位置都不写宿主。
- 鸿蒙只使用原生 ArkUI；API 23 兼容。没有改 `PanelLayout.ets`、`KeyHoldGesture.ets`、
  `SymbolGesture.ets`，没有增加 AttributeModifier 中的 `instance.animation()`。

## 1. 本地精确公式候选

`ime_host_bridge/calculator.rs`：手写有界 Pratt 解析器，ASCII 四则、括号、小数及一元正负号。
不使用 eval、浮点、网络、LLM 或外部表达式执行器。

- 最长 128 字节、递归深度最多 16；每一步使用 checked i128 运算，除零、非法语法、
  数值/中间值溢出均拒绝，不 panic、不生成虚假结果。
- 十进制转约分有理数，`0.1+0.2=` 得 `0.3`，`125*8=` 得 `1000`。
  有限小数精确展开；循环小数显示精确约分分数，如 `1/3`，不把截断值冒充精确结果。
- 两端在通用标点分支之前识别当前数字表达式。`125*(8+0.0)=` 的括号和小数点留在
  本地草稿，不触发逐次标点上屏。鸿蒙还将数学上下文中的全角括号、句号、乘除号和横线
  归一化为解析字符。不在空草稿抢走普通成对括号标点；自动识别从含数字的草稿开始，
  外层括号也可包含在一次传入的完整表达式中。
- `calculate` 只发布 Core 本地候选，不写宿主。点击结果仍然经过 revision 校验、
  lock/commit、native take/claim、execute、ack。非法表达式保留原文供编辑，没有结果候选。
- T9 纯数字仍进入原有 T9 解码，包含算符的表达式才转入计算，不破坏第十四批功能。

## 2. 拼音中间光标编辑

Core `edit_composition(position, delete_before, text)` 使用 Unicode scalar 索引，验证位置、
删除范围、总长度（4096）和当前事务状态；只改未提交草稿，刷新 revision，旧候选不可再写。

- Android 原生预编辑文本支持点击位置、可见光标；无障碍点击可逐位移动，长按仍可确认
  原文。空格滑动的 cursor delta 在有草稿时移动草稿光标，无草稿时保留原有宿主事务移动。
- 鸿蒙原生 Scroll / Button 显示逐字符位置、首尾光标及左右移动键；不使用 Web 编辑层。
- 在中间输入字母或退格调用相同 Core 编辑命令，再跑真实现有 Rime/pro 查询，而不是
  只移动视觉光标。异步返回仍受 sequence / raw / revision 约束。
- 外部文档 revision 不一致、焦点观察、提交后的空草稿均清除游标；坐标以 scalar 而非
  UTF-16 索引传输。编辑动作不触碰宿主文本，直到显式选词事务提交。

## 3. 高频微交互与外观设置

| 项目 | 默认 | 生效链路 |
| --- | --- | --- |
| 双击空格句号 | 关 | 两次实际按键时间间隔 0–400ms；同一毫秒也识别；校验读回 revision；Core 替换前一空格或在中文确认结果后插入句号 |
| Shift 单击锁定 | 关 | Android Shift 状态机 / 鸿蒙 uppercase + capsLock；不改 Android 原有句首自动大写判定 |
| 上滑数字/符号 | 开 | 在实际原生 move/gesture 分支检查；关闭不禁用长按，不与 glide 开关混淆 |
| 中英 / 中数自动空格 | 分别关 | `configure_ux` 独立配置；Core 提交时处理 CJK 与 ASCII 字母/数字相邻边界，通过同一 commit grant 写入 |
| Key Popup | 开 | Android 原生 PreviewBubble / 鸿蒙原生触点气泡；关闭不再画气泡，仍保留符号手势反馈 |
| Key Sound | 关 | Android AudioManager FX_KEY_CLICK（遵循系统声音设置）；鸿蒙既有原生 KeySound 播放器（媒体音量） |
| 候选大小 | 中 | 小/中/大映射真实候选 TextView / ArkUI fontSize；包含展开候选；Android 已复用的相同文字视图也刷新字号 |
| 拼音位置 | 输入框 | 键盘内草稿框 / 候选栏，两处均为真实原生预编辑 UI，不更换宿主输入所有权 |

双空格避免数字结尾、小数、含 `.`、`:`、`/`、`@`、反斜线的 URL/邮箱 token、非折叠
选区及多余空白。新输入/删除/光标操作与焦点变化撤销双击资格；不将预测结果当成第一次
空格。替换范围仅前一空格，expected host selection 仍为真实光标，不能伪造宿主选区。
Unknown 不补偿、不自动重试；NotApplied 不改走直接写入。自动空格不改写 URL/邮箱候选，
也不在没有 CJK 边界的数字、小数、英文串内插空格。

## 4. Android 系统输入法入口

原生键盘新增 `🌐 系统输入法` 独立入口，调用
`InputMethodManager.showInputMethodPicker()`。不复用 `ImeKeyAction.Language`，不切换
内部中英状态。录音/处理锁定时不执行；系统选择器导致的隐藏/失焦保留现有 native revoke。

## 5. 独立颜文字面板

双端分别使用原生 LinearLayout / ScrollView 与 ArkUI Column / Scroll / Button，独立于
Emoji 建议和表情页。五个分类各八个精选四十条文本颜文字：开心、卖萌、无奈、惊讶、庆祝。
包括 `(＾▽＾)`、`ʕ•ᴥ•ʔ`、`┐(￣ヘ￣)┌`、`Σ(°ロ°)`、`(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧` 等实际可用内容。

- 最近选择去重，最多 24 项；读回只接受内置已知条目。不保存任意用户输入作为颜文字。
- Android 在键盘上直接进入；鸿蒙从键盘设置进入独立面板，不混进 Emoji 分类。
- `insertLiteral` 不把颜文字逐字符交给标点逻辑或 Rime，不依赖演示解码数据；整个字符串
  构造成 raw 候选，经 Core 同一事务上屏。已有草稿先确认；排队期间 focus 改变即丢弃。
- 面板关闭/隐藏不会保留按键触点或旧写入权限；Unknown 沿用隔离状态，不重复插入。

## 验证与复现

日志目录：`/data-win/openless-cache/agent/scratch/ime18-validation/`。

```sh
cd openless-all/app
cargo test -p openless-core --locked -j 2
cargo test -p openless-harmony-host --locked -j 2
cargo build -p openless-harmony-host --locked -j 2
cd ../android/rust
cargo test --locked -j 2
cargo build --locked -j 2
# 仓库根；配置真实 Kotlin/JUnit/JSON、TypeScript、JNI/C ABI 动态库路径：
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# Android 完整 JDK 21 + 真实 SDK：
cd openless-all/android
./gradlew :app:testDebugUnitTest --offline
# 独立鸿蒙 staging，复制当前生产 .ets/.ts，不使用旧的 staging 源码：
# compatibleSdkVersion=6.1.0(23), compileSdkVersion=26.0.1
hvigorw --mode module -p product=default -p module=entry@default \
  -p buildMode=debug default@CompileArkTS --no-daemon
# 仓库根，仅新/改 Rust 文件：
rustfmt --edition 2021 --check \
  openless-all/app/crates/openless-core/src/ime_host_bridge.rs \
  openless-all/app/crates/openless-core/src/ime_host_bridge/{daily,calculator}.rs \
  openless-all/app/crates/openless-core/src/ime_live_host/{daily_tests,ux_parity_tests}.rs
git diff --check
```

真实 JNI/C ABI 测试加载本分支 Rust 动态库及生产 coordinator；宿主编辑器和 Rime 返回用
确定性 fixture 注入，不冒充实体手机测试。新增覆盖公式逐键小数/括号拦截、显式结果提交、
中间插删/旧候选失效、提交后光标清理、双空格/小数/URL/邮箱、独立空格偏好、颜文字整串
事务与忙草稿拒绝。Core 另测精确分数、除零/溢出/长度/深度和真实空格替换 claim。
Robolectric 新增真实 MotionEvent、气泡关闭、上滑开关、字号复用、独立系统入口、颜文字
分类/最近选择、拼音位置与无障碍光标回放。

## 最终结果

最终源码复跑结果如下；保留首轮失败日志，不以首轮通过代替最终源码验证。

| 检查 | 结果 |
| --- | --- |
| Core 全套 | **2318 通过、0 失败、12 忽略**；`core-final.log`，新增 2 个解析器测试 + 6 个 live mailbox 测试 |
| Android Rust / JNI 动态库 | **142 通过、0 失败**；`android-final.log`，真实 host cdylib 构建通过 |
| 鸿蒙 Rust / C ABI 动态库 | **9 通过、0 失败**；`harmony-final.log`，真实 host cdylib 构建通过 |
| 真实 JNI + Kotlin coordinator | **39/39 通过**；含新增 6 个方法、公式在云翻译开启时也不访问 provider、中文双空格与颜文字 Unknown 隔离 |
| 真实 C ABI + TS coordinator | **46 个 live 场景 + 7 个语音场景通过**；新增 12 个第十八批场景 |
| Android Gradle / Robolectric | **503 项：464 通过、39 个 JNI 专用 skip、0 失败**；39 项已在真实 JNI 单独运行，新增 4 个原生 UI 回放全部通过；`gradle-source-final.log` |
| 鸿蒙实际 SDK API 23 兼容编译 | **通过**；`arkts-delivery.log`；4 个修改/新增生产 `.ets/.ts` 与 staging 字节一致 |
| actor/backend/N-API 既有合同 | **通过**；Kotlin 13 项、backend 故障矩阵、TS controller 与 N-API/灰度合同；`adapters-final.log` |
| rustfmt 新/改文件、diff 空白检查 | **通过**；仅本批 5 个 Rust 文件，不改其他格式债务 |

失败及修正记录：初次 Core 编译暴露 InputLanguage 非 PartialEq、候选 ID 为 Option 的类型
使用错误，已修正并完整复跑；首次 Android 构建使用不含 javac 的系统 JRE，改用完整
JDK 21 后通过。C ABI 首轮发现两次空格在同一毫秒被排除，已改成有资格标记的 0–400ms
窗口，双端回放通过。SDK 内置 TypeScript 的 N-API 校验警告会令普通 adapter 编译退出 2，
普通 TS 合同改用锁定的上游 TypeScript 5.8.3，ArkUI 仍用真实鸿蒙 SDK 单独编译，不屏蔽
SDK 检查。保留已有 deprecated / unused / syscap 告警，不宣称零告警。

实体双端的触觉/音量、窄屏长串滚动、真实手指时延及多种宿主兼容性，不能仅凭编译和
fixture 回放宣称已全覆盖；本批没有伪造真机帧率、全编辑器覆盖或商业级体验指标。
