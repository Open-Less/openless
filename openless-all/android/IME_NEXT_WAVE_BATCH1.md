# Android IME Next-Wave Batch 1

## 范围

基于 `1545fb906`，阅读指定建议文档 F01–F28 后，落地 Android 日常高频路径的有界增量。只修改 IME Kotlin、IME 测试和本验收记录；不修改主应用页面、Rust 或 native。未运行 AOCI，未覆写 `CARGO_TARGET_DIR`，只做本地提交，不执行 push。

本次覆盖 **F04、F06、F08、F12、F15、F17、F19 的 Android 子集**；F10/F11 的定位回改、F13/F14 的窗口适配沿用现有底座并增加回归，不把这些完整工作包或双端量化验收宣称为完成。

## 实现

### F08 / F12：结构化剪贴板与安全建议

- 通知监听仅检查平台元数据，不再自动读取正文或自动写入历史；用户点击“读取剪贴板建议”后才读取。在重新聚焦、通知已经消失时，也可从剪贴板面板点击新增“识别”入口主动导入。
- 本地解析输入上限 4096 字符：明确提示词且唯一的 OTP、HTTP(S) URL、带关键词的唯一快递单号、完整中国大陆手机号、完整邮箱。歧义、低置信地址、超长、非法 URL、带账号密码的 URL 不猜测拆分。
- 验证码要求明确语义提示，不把独立 4–8 位数字或普通 `source code` 当 OTP；保留前导零。链接插入保留原编码、query、fragment；预览只显示 host。手机号/邮箱/单号预览遮罩，并提供独立“脱敏填入”。最多 3 个 chip，不改变候选身份与排序，不自动外发/打开 URL/查询物流。
- 基础 Rime 路径只在无活动 composition 时允许显式 literal 写入；回调复核 editor epoch、可见性、敏感字段、隔离状态及有效期限。插入成功即清除；隐藏、结束输入、开始新 editor、剪贴板变化和 120 秒期限均撤销建议。OTP 不写新历史；历史持久化入口也拒绝带验证码提示或 4–8 位数字的内容。
- 密码、Unknown、禁止个性化等字段沿用严格敏感判定：在读取前拒绝；剪贴板面板渲染也在加载个人历史/词典前短路并禁用动作。系统验证码入口在 `take()` 前复核敏感字段。
- 实验 actor 仍由原协议授权，不用新基础路径绕过 actor；本次没有修改其后端解析/事务能力。既有磁盘历史的历史清理迁移不属于本次新数据不落盘保证。

### F04：语义反馈与弹泡

- TAP / FUNCTION / SELECTION / LOCK / DANGER 五类触觉意图，共享用户强度/时长主增益；强度与时长均有界，普通键轻、功能键与确认更清晰，锁定/危险态使用单次拥有的双脉冲波形。
- 普通键/功能键的 arbiter feedback、候选提交、长按弹窗、危险清除预览接入语义反馈。25ms 限频控制密集反馈；隐藏时拒绝调度，麦克风手势不再通过延迟 Handler 创建第二次震动。
- 弹泡仅执行 70ms alpha 微动效，不修改每键 layout；尊重系统动画关闭（Reduced Motion），取消触摸时取消动画并复位。
- 未声称完成硬件起振测量、用户盲测或多设备触觉调音。

### F06 / F10 / F11：拼音精确定位和长串回改基础

- 明确 raw Unicode code-point cursor 与显示 caret 的 UTF-16 offset 映射；真实文字 shaping 命中后转换，不再删除所有 `│` 字符来估算光标。
- 点击拼音只展开编辑，不隐式提交。提供左右步进、长按到首尾、分词点插入、显式原样上屏四个按钮；所有新增动作有读屏描述。
- 分词点走既有串行 Rime 编辑路径；没有创建第二个 decoder，也没有对宿主正文全选回删。
- 不宣称已实现后端可信 segment 锁定、只重转一个词、宿主 reconversion、字素选择或放大镜；这些仍依赖 B02/B10 等独立能力。

### F15 / F17 / F19：高频工具和无障碍

- 工具首屏新增“常用语”“常用符号”，均可通过现有工具栏定制固定；不强行重排用户已固定的工具栏。符号复用现有稳定符号布局。
- 常用语显示 10 条日常内置短语；用户显式打开后才读取本地配置短语，置顶优先，预先展开现有日期/时间占位，点击前可见最终文本。回调核验 editor/connection/敏感状态；不取联系人、位置、宿主上下文，不执行脚本。
- 新增识别、拼音编辑按钮、退出/确认等沿用现有 View 语义与焦点；不把新增关键路径语义标签等同于完成全产品 TalkBack 人工认证。
- 在既有单手/分体/窗口几何底座上，增加 320/360/600/840/1440 宽度和横屏尺寸下拼音动作的可达边界回归；未冒充折叠铰链/分屏拖拽真机矩阵验收。

## 测试与构建

新增 `ImeNextWaveBatchOneTest` **26 项，全部通过**，覆盖：保守结构识别/歧义拒绝、URL 字节保真、前导零/遮罩、OTP 不落盘、2000 个自写 URL 样例、五类触觉配方边界、raw/display 光标往返、显式拼音动作、敏感字段/历史面板禁用、主动导入仅内存、120 秒过期、窄宽屏/横屏边界、工具可发现性。2000 个生成样例不是独立真实精度数据集；不据此声称达到 F12 的 precision 指标。

同步调整旧测试中“正常字段自动保存剪贴板”、固定十个工具、旧预编辑朗读文本的过时预期；其余回归仍保留。

```sh
cd openless-all/android
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest :app:assembleDebug \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

最终 **BUILD SUCCESSFUL**：145 suites，1161 tests，**1093 passed、68 skipped、0 failures、0 errors**。68 个既有条件跳过不计为通过。

- 日志：`/tmp/ime-next-wave-build.log`
- 报告：`/data-win/openless-cache/android-native/6b0958d469f45711/app/reports/tests/testDebugUnitTest/index.html`
- APK：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`
- APK SHA-256：`f84f617857b961744b505804e68760ddd138c5f4d01626dcd246256cd000b3f2`
- debug 证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与原验收 debug keystore 一致。

复用已有 native stage，构建明确标记 local debug acceptance，`readyForDistribution=false`；不是后端最新能力或生产分发包的证明。

## 真机直接覆盖安装

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

设备回报 `versionCode=244`、`versionName=2.0.4-Beta.1-local-debug-acceptance`，`lastUpdateTime=2026-12-11 22:59:10`，`firstInstallTime=2026-12-01 09:33:54` 未变。没有卸载/清数据，没有通过 adb push 或其他命令将 APK 拷贝到 `/data/`。

安装成功不是 TalkBack、折叠屏实机、120Hz、Perfetto 延迟、功耗或触觉盲测验收；这些未执行，不报告推测性能数字。
