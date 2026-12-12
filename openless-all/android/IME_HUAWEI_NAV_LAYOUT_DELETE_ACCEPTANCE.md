# PR #1513：华为手势导航、拼音布局与普通退格修复

## 根因与修复边界

1. **底部手势导航**
   - 旧根视图在每次布局后将整个键盘加入 `systemGestureExclusionRects`；停靠模式的 `onComputeInsets` 则直接返回，只有悬浮模式显式收窄触摸区域。
   - LYA-AL00 / Android 10 真机的 `GestureNavBottom` 窗口覆盖屏幕 `[0,2220][1080,2340]`，但导航 inset 可以为零。只处理标准 navigationBars inset 不足以覆盖该 OEM 情况。
   - 移除整块手势排除，给根宿主保留非交互底部空间；统一计算停靠/悬浮触摸区域，并在所有附加区域合并之后裁掉底部系统区域。华为开启 `secure_gesture_navigation` 且 inset 为零时读取系统手势窗口尺寸资源兜底（本机为 120px）。没有添加拦截系统手势的窗口 flags。
   - 单手侧控、悬浮上角缩放柄、草稿编辑区仍加入触摸区域；透明拼音上伸区仅可见拼音小条/状态提示接收触摸。

2. **打字时主体被压低**
   - 旧拼音条是纵向 LinearLayout 的普通 32dp 子项，加上 4dp 间距，空闲时 GONE，出现时直接挤压固定高度中的加权按键主体。
   - 旧背景也在拼音出现时切换到顶部 inset 为 36dp 的 InsetDrawable；其默认 padding 会再次影响布局。
   - 新增恒定的 52dp 透明上伸容器，位于工具栏之上；宿主额外提供对应空间，原键盘高度设置继续用于工具栏与按键，候选仍占用同一个顶部工具栏 FrameLayout 槽位。
   - 拼音条默认高 32dp、内容宽度，点击扩大到 48dp 和可用宽度的 94%，不改变上伸容器/工具栏/按键几何；编码清空后恢复折叠。背景 inset 只绘制，不提供布局 padding。错误状态提示也放在上伸容器中，避免另一个动态纵向子项。

3. **QQ @mention 普通退格**
   - 旧基础路径优先 `deleteSurroundingTextInCodePoints`，编辑器接受后就不会收到 DEL。事务会话空草稿则使用 plain-text 删除 grant，无法表达 App 原子 Span 的删除语义。
   - 无本地草稿的普通退格统一发出 `KEYCODE_DEL` DOWN/UP；有选区仍用空字符串替换，避免双删；不再追加 UTF-16 删除重试。
   - 事务会话没有草稿且没有待恢复 Undo 时，交给当前捕获的编辑连接发 DEL，不要求原子 Span 编辑器提供可验证 plain-text 文档。仍校验编辑连接存活和字段类型。
   - 有草稿的编辑、Unicode code-point 本地删除、Undo 恢复、事务 grant/回执/Unknown 隔离保持原路径。

## 回归覆盖

- `ImeDeviceFeedbackRegressionTest`：底部区域最终裁切；出现候选/拼音、点击扩大及编码清空前后的主体矩形完全相同；普通退格只发送 DEL；选区只替换一次。
- `ImeDeviceFeedbackInstrumentedTest`：真机拼音零位移和点击扩大、华为零 inset 兜底、根视图无系统手势排除、不可获取 plain-text 文档时普通/LivePort 退格仍发送 DEL。
- `ImeLiveSessionTest`：更新空草稿契约为交给编辑器处理，不再生成 plain-text replacement grant；其余事务/Undo 回归继续保留。
- `ImeTypingPanelInstrumentedTest`：明确点击是扩大编辑，长按才提交原始编码；测试偏好改为独立命名空间，避免真机用户开启数字行影响渲染计数；更新已过时的数字键 tag 和横滑移动光标断言（扩展运行时暴露的三项旧测试问题）。
- 真机额外执行 `ImeEditingSafetyInstrumentedTest` 和 `ImeResizeToolbarPolishInstrumentedTest`，覆盖选区、Unicode、草稿连接归属和悬浮缩放。
- 最终完整 Android JVM 单测：1009 项，0 失败、0 错误、0 跳过（包含 61 项真实 Host JNI 的 ImeLiveSessionTest）。
- 最终华为仪器测试：上述四个测试类共 40 项全部通过。`compileDebugAndroidTestKotlin`、`assembleDebug`、`assembleDebugAndroidTest` 通过。
- 最终 debug APK SHA-256：`815b9f37d4f1590bd07b1fd6e1d0115ee1b522e33d0034a9ca7be6ab3207d20f`。主 APK 流式覆盖安装返回 `Success`；APK ZIP、arm64 ABI、Rime 预编译数据和 debug 签名已校验。
- 初次构建发现系统 JDK 21 仅有运行时而无 javac，已改用现有完整 JDK 21（不修改仓库/调用者 Cargo target 配置）。

## 构建与装机约束

- 构建使用仓库原生 Gradle 工程，复用现有已准备的 arm64 JNI/Rime stage；该 stage 为显式 local debug acceptance，未将 native readiness 标为正式发行可用。
- Host JNI 从当前 `android/rust/Cargo.toml` 编译，用于解除事务单测的 JNI 条件跳过；不改调用者 `CARGO_TARGET_DIR`。
- APK 留在 `/data-win/openless-cache/agent/scratch/android-ime-nav-height-qqdel/gradle/app/outputs/apk/debug/app-debug.apk`，通过 `adb -s 192.168.1.24:5555 install -r <apk>` 流式覆盖安装；未向 `/data/` 复制 APK，未卸载/清除用户数据。
- 日志在 `/data-win/openless-cache/agent/scratch/android-ime-nav-height-qqdel/`。不运行 AOCI。
- 真机窗口取证（测量阶段兜底前）：主体触摸区顶部空闲/有拼音均为 y=1440，可见拼音独立上伸；触摸区止于 y=2220，系统底部 120px 在其外。随后发现框架父容器可消费 inset，最终版在宿主测量阶段也保留同一底部空间，避免仅裁切触摸却未抬起按键。最终真机测试验证 `host.paddingBottom == 120` 且 `keys.bottom == host.height - 120`，并重跑 1009 项单测与 40 项仪器测试全部通过。取证日志分别为 `gradle-final-safe-spacer.log` / `device-tests-safe-spacer.log`。
- 临时切换默认输入法取证后，已恢复设备原默认华为输入法，未更改用户键盘偏好。用户验收时可切换到 OpenLess。
- 未在真实 QQ 群聊创建/删除 @mention；DEL 事件契约及保留的事务/Unicode 路径有自动化验证，QQ/微信实际原子 Span 行为仍建议用户在原验收会话中复测。未将 adb 坐标注入当作“横滑丝滑”的主观体验证明。
