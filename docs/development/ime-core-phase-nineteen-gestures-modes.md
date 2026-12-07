# IME 第十九批：事务清空、简拼、符号常用槽与原生手势模式

基线 `5b2eb30b`，分支 `feat/ime-tx-foundation`，继续 PR #1544，不创建新 PR。
仅 Core 移动共享链路、Android Kotlin/Rust、鸿蒙 ArkUI/Rust 与对应测试；不修改 iOS。
只允许 `git push fork feat/ime-tx-foundation`，不向 origin 推送。

## 保持的边界

- actor / learning / calibration / glide 默认灰度不变。没有实验 owner 时，字母主手势仍走
  原路径，不显示不可用的事务符号常用槽，不把清空请求降级为绕过 Core 的宿主写入。
- 密码、私密、未知或不可验证字段不进入全文读取/恢复缓存；原生读回仍受有界全文限制。
- 鸿蒙只用原生 ArkUI、Canvas、InputClient 和 API 23 可用接口；不使用 Web 绘制。
  未修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`，没有在
  `AttributeModifier` 内调用 `instance.animation()`。

## 1. 删除键上滑清空与精确撤销

`clear_field` 优先级：清除本地 composition；否则删除非折叠选区；否则清除**完整字段**，
不是仅删除光标前的 prefix。全文最多 4096 scalar，并继续遵守两端原生 UTF-16 有界读回。

- 清宿主通过一次 `prepare_delete → host_write → native take/claim → execute → ack`。
  先验宿主状态仍是实际光标/选区，不能为了删全文伪造 expected selection。
- 两端 backend grant 校验允许 Core 授权的从字段起点覆盖当前光标的删除范围；普通 Undo
  仍保留原有位置约束。所有范围、待替换内容和最终选区都受 immutable native grant 校验。
- 只有 Applied 且精确读回新全文/光标后，`arm_clear_field` 才启用宿主恢复凭据。
  session-only 保存被删文本、原始选区、新文档与证据，单调时钟 **15 秒**硬过期。
- 恢复在一个 Suggestion 事务内插入原文并恢复原始非折叠选区或中间光标。Android 新增
  `selectionEndAfter` 并真正调用 InputConnection `setSelection(start,end)`；鸿蒙非折叠
  选区必须收到 `selectionChange` 范围回执，缺失/超时为 Unknown，不以 cursor endpoint
  冒充完整选区证明。鸿蒙执行期间让自己排队的 select/insert 回调先交付，再释放写入所有权；
  边界前后全文/选区、焦点或 deadline 不一致为 Unknown。
- 本地 composition 清空不写宿主；撤销恢复草稿文本与前端草稿光标，再重新查询真实 decoder。
  新输入/查询、外部编辑（含 ABA revision）、切框、关闭和过期都会使旧凭据失效。
- Unknown 不补偿、不自动重试，不改走 legacy 写入；失败不得展示可用的撤销按钮。
- 上滑在 release 执行；Cancel 不清空。长按重复删除已开始时不再升级为全框清空；左滑
  连续选删、右拉恢复和下滑恢复仍为独立的既有链路。

## 2. 字典约束的首字拼音 / 简拼

利用现有真实中文频率词库生成有界音节路径，而不是用示例词表或无限展开声韵母：

- 每个词最多 4 条合法切分、128 次切分预算，2–8 音节；输入 2–32 个小写 ASCII 字母。
  音节合法性表缓存为集合；路径索引只初始化一次。每词匹配预算 128，最多 7 条补充查询，
  加原始查询总计最多 8 条。复用双端现有 Rime decoder 和 ticket/revision 校验。
- 每音节可匹配全拼、单声母，`zh/ch/sh` 也可作为整体。可混用：`zg/zhg/zhongg → zhongguo`，
  `nh/nhao/nih → nihao`。命中最终由真实 decoder 返回中文，而不是直接上屏拼音。
- 原始查询在前且 cost=0；简拼成本使用现有 penalty，零成本全拼结果始终先于召回路径。
  英文模式不启用简拼；常见技术缩写 CPU/GPU/HTTP/URL/SDK/USB/PDF 等保留 raw-first
  逃生通道，若 exact decoder 提供 ASCII 拼写则保留它。URL、超长输入、非 ASCII 不展开。
- 召回覆盖受现有本地词库、音节数和分叉预算限制，不宣称所有生僻词/任意专名都可召回。

## 3. 两套符号频率

Core `symbols.rs` 持有两个独立的 session-only lane：`sidebar` 和 `page`。

- 两套布局各有 4 个固定基础位 `， 。 ？ ！` 和 4 个动态常用位。动态同频时保持基础顺序，
  饱和计数避免溢出；不统计任意用户文本。侧栏“更多符号”可选其余符号进入常用槽。
  音节选择与符号分别使用固定高度/独立原生滚动区域，不让新增常用槽挤掉 T9 音节入口。
- 九键侧栏和符号页常用行都是真实原生控件。Android 符号页原有网格、鸿蒙符号页的真实
  符号键也走 page lane；不是只有新加的常用行才计数。配对/右括号跳过行为继续走标点规划。
- intent 在实际 WriteToken 分派时绑定；只在同一 editor 的合法 Applied ack 更新。
  按下/预览、未提交草稿、NotApplied、Unknown、重复 ack、仅跳过右括号的 Cursor 写入不计数。
- `DataUse::Learning` 门禁关闭时不读个性化顺序、不计数。密码等字段拒绝进入实验 owner。
  不写磁盘、不上传；“清除学习/拒绝/校准/两套符号频率”及 `reset_symbol_frequency` 可重置并
  刷新显示。前端缓存切会话重置为基础顺序，异步布局回调绑定实际 owner，旧会话的晚到结果
  不得把旧个性化顺序带到新字段或学习关闭的会话。
- 手指按住期间冻结显示顺序；排队的布局更新等 Up/Cancel 后应用，避免按下一个符号却释放
  到另一个符号。计数和布局发布不是逐 Move 回调中的工作。

## 4. 高频配置、工具栏和语音模式

| 配置 | Android | 鸿蒙 |
| --- | --- | --- |
| 独立数字行 | `ime_number_row`，默认关；字母布局真实插入/移除顶部一行 | `numberRowEnabled`，默认保留已有数字行；与空间许可的 `showNumberRow` 同时满足才显示 |
| 长按延迟 | 250/350/500/650/800ms，缺省保留平台默认 | 同档位，缺省保留 350ms；不修改禁改的旧 KeyHoldGesture |
| 副字符预览 | 独立显隐；不禁用长按/上滑本身 | 独立显隐；辅助无障碍说明仍可用 |
| 上滑位移 | 18/26/36/48/64dp；独立于延迟与气泡 | 同档位 vp，原生 PanGesture 阈值 |
| 自定义工具栏 | 原生排序上下移、显隐；系统选择器/颜文字/语音主键盘/设置/数字/语言是真实 action | 既有四槽增加显式左右交换与隐藏槽；长按编辑和设置入口可重新显示 |

Android 保留原 InputMode.VOICE。鸿蒙新增持久化 `mainInputMode=voice`：从工具栏语音入口
进入常驻原生主键盘，点击开始/结束、长按说话松开发送、取消及返回文字键盘。识别/确认结束
仍回到语音主键盘，不退化成一次性录音弹层。密码、未验证宿主、写入/处理锁定继续受既有
语音准入门禁约束；已有 streaming speech draft 协议和 Core 写入所有权不变。

## 5. 字母区单一主手势

两端枚举统一为 `NormalTap / Glide / OverlayHandwriting / SwipeCursor`。

- Android SharedPreferences listener 和鸿蒙 LocalStorage Watch 在切换时立即取消旧 pointer、
  preview、轨迹和未完成手写笔画；不让旧 Up 变成新模式的点击或提交。
- Glide 从真实字母触点采集有界路径；SwipeCursor 横向锁轴后只移动草稿/宿主光标，不再提交
  起始字母；OverlayHandwriting 在字母区以透明原生笔迹层识别，不占用底部空格行。
  鸿蒙 overlay responseRegion 留出第三行 Shift/删除功能键。
- 选择 OverlayHandwriting 显式启用实验手写能力；鸿蒙无法安全交接已有草稿时拒绝改变配置，
  不偷偷丢稿。Android 专业设置仍遵循重新聚焦应用配置的既有规则。
- 旧 glide 布尔偏好只用于首次迁移，不作为与主模式并行的第二个字母手势开关。
  空格横滑光标、删除键连续选删独立保留。

## 6. 手写显示与识别数据隔离

两端原生 Canvas/Paint 使用独立 display samples，识别仍只接收归一化 `{x,y}` 笔画。

- 1/3/5/8dp(vp) 基础笔宽，蓝/黑/红笔色，可开关柔和淡化；700ms 后过渡，约 1300ms
  停在约 1/3 不透明度，不偷偷删除识别笔画。绘制帧不调用识别或写入宿主。
- 采用事件时间戳、dp(vp)/ms 笔速推导目标宽度，并使用 0.65/0.35 平滑避免跳变。
  Android 只在 stylus/eraser 且设备实际声明有效 AXIS_PRESSURE range 时采用归一化硬件压感；
  鸿蒙只采用 Pen 来源的有效压力证据；同笔确认非缺省压力后也接受 1.0 峰值，避免峰值
  突然回退变细；无效/缺失/整笔固定缺省压力自动回退笔速。
- 重复/非递增时间戳、缺失压力不产生 NaN。单点也画圆头；每笔 256 点、32 笔、总计 4096 点。
  多指/Cancel 丢弃未完成笔画；关闭视图停止绘制，识别结果回传不会重置正在书写的笔锋。
- 显示宽度、时间和颜色绝不混入识别 payload；既有轻量有限字形识别器的能力边界没有改变。

## 验证

日志目录 `/data-win/openless-cache/agent/scratch/ime19-validation/`。结果对应最终生产源码，
Android 9 个 Kotlin 文件、鸿蒙 6 个 `.ets/.ts` 文件与实际编译 staging 逐字节一致，
见 `source-integrity.log`。真实 ABI 测试使用该目录 `native-libs/` 下固定副本，
`native-libraries.sha256` 记录两个本分支 Rust cdylib 的摘要，避免共享 target 后续构建覆盖别名。

```sh
cd openless-all/app
cargo test -p openless-core --locked -j 2
cargo test -p openless-harmony-host --locked -j 2
cargo build -p openless-harmony-host --locked -j 2
cd ../android/rust
cargo test --locked -j 2
cargo build --locked -j 2
# 仓库根，配置真实 Kotlin/JUnit/JSON、TSC 和本分支 host cdylib：
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# Android 完整 JDK 21 / SDK 37.0；不在 Robolectric 加载 host JNI，另跑真实 JNI：
cd openless-all/android
unset IME_LIVE_JNI_LIBRARY IME_HARMONY_LIVE_LIBRARY
./gradlew :app:testDebugUnitTest --offline
# staging 复制当前生产源码，compatibleSdkVersion=6.1.0(23)：
hvigorw --mode module -p product=default -p module=entry@default \
  -p buildMode=debug default@CompileArkTS --no-daemon
# 仓库根；仅本批新/改 Rust 文件：
xargs rustfmt --edition 2021 --config skip_children=true --check \
  < /data-win/openless-cache/agent/scratch/ime19-validation/rust-files
git diff --check
```

联调加载本分支真实 JNI/C ABI 动态库，decoder 和编辑器为可控 fixture；另外执行生产
鸿蒙 `.ets` InputClient 端口代码（普通类转译运行，不用重写端口逻辑的模拟实现），验证完整
字段清空、UTF-16/标量选区恢复以及 selection 回执丢失后的 Unknown。Android Robolectric
使用真实 Editable/InputConnection，同时回放清空 release/Cancel、模式切换取消旧 pointer、
顶部数字行、工具栏排序显隐和显示笔锋与识别坐标隔离。

保留首轮失败日志：补齐真实 SDK 路径、Kotlin 局部函数换行语法、ArkUI ActionSheet 必填
message；前端 owner 隔离收尾时的 Kotlin 括号错误保留在 `gradle-owner-guard-failure.log`，
修正后重跑全套；发现并修复原生 grant 的 suffix 范围和选区终点遗漏；补齐 coordinator fixture 对
`selection_after.end` 的模拟，并以独立生产端口回放交叉验证；符号布局读回修正为不依赖
Applied 后已消费的 composition snapshot，保留字段隐私及未知结果隔离。不使用旧动态库的结果证明
新增协议；Robolectric JNI 专用测试跳过项须由单独真实 JNI 运行补齐。

### 最终结果

| 检查 | 结果 / 日志 |
| --- | --- |
| Core 完整测试 | **2326 通过、0 失败、12 忽略**（31 套）；`core-audit.log`；新增 8 项覆盖合法混拼、符号计数、全文/选区/草稿恢复、Unknown、硬过期与多字符符号 |
| Android Rust / JNI cdylib | **142 通过、0 失败**，动态库构建通过；`android-release.log` |
| 鸿蒙 Rust / C ABI cdylib | **9 通过、0 失败**，动态库构建通过；`harmony-release.log` |
| 真实 JNI + Kotlin coordinator | **44/44 通过**；`live-shipping.log`，包括新增 5 个方法（每个方法可含多个场景） |
| 真实 C ABI + TS coordinator | **55 个 live 场景 + 7 个语音场景通过**；第十九批新增 9 个场景；`live-shipping.log` |
| 生产鸿蒙 InputClient 端口 | **3/3 通过**：包含 suffix、恢复选区、缺 selection 回执 → Unknown；同时由真实 API 23 SDK 编译检查；`native-port.log` / `live-shipping.log` |
| Android Gradle / Robolectric | **513 项：469 通过、44 个 JNI 专用 skip、0 失败**；44 项在上述真实 JNI 中全部执行；新增 5 个原生 UI / InputConnection 回放方法；`gradle-shipping.log` |
| 鸿蒙 API 23 SDK 编译 | **通过**；`arkts-shipping.log`；compatible SDK `6.1.0(23)`，compile SDK `26.0.1`；6 个修改/新增生产文件与 staging 一致 |
| actor/backend/N-API 既有合同 | **通过**；Kotlin 13 项、20 项共享故障矩阵及生命周期/并发/隐私/C++ N-API 合同；`adapters-final.log` |
| rustfmt / diff | **通过**；仅本批 9 个 Rust 文件，不清理其他格式债务；`rustfmt.log` 与 `git diff --check` |

另有宿主 debug 构建的冷索引定向测试：单项合法简拼/混拼测试约 0.22s，
见 `initials-cold.log`；这不是手机端每次按键耗时或帧率指标。保留已有 deprecated / unused /
syscap 告警，不宣称零告警。首次 `core-release.log` 保留失败，最终验收使用修正后的
`core-audit.log`，不以旧构建或首次结果替代最终源码验证。

实体双端的手指时延/帧率、实际触笔压力曲线、系统语音权限与多宿主 selection 回调延迟
仍需在设备上验收；SDK 编译、host ABI 和 fixture 不冒充这些硬件体验指标。
