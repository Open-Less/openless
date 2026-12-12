# Android 真机 UI 精调 Batch 2

## 范围

仅输入法实现、输入法设置页、对应测试和本验收记录。未修改非 IME 主应用页面。

## 八项变更

1. 删除常用语工具、管理面板及 IME 设置入口；过滤旧工具栏快捷项，运行时禁用旧配置中的 snippets / snippet_prefix。保留存储数据，不做破坏性迁移。
2. OpenLess 展开面板移除常用符号入口；独立符号键盘及用户自定义的符号快捷键仍可使用。
3. 悬浮键盘外层统一裁剪四个 12dp 圆角，覆盖底部子视图绘制。
4. 四角调整大小热区保留，去掉可见绿色角标。
5. 左、右单手模式的整个空出侧填充键盘底色，而不只是两个操作按钮。
6. 翻译独立向上扩展 240dp：内置草稿输入、语言选择、生成预览、可滚动完整结果、右侧发送、右上关闭。键盘保持可用。
7. 润色复用相同扩展区；关闭左侧为“选择风格包”，使用本地已安装风格列表和原生激活命令。生成前保留 provider 发送确认。结果只预览，发送沿用原事务写入凭据。
8. 中文键盘主分词键及拼音浮条分词按钮直接显示“分词”，动作仍插入拼音分隔符。

补充：扩展区内文字编辑、候选采用、连续中文分词、标点和粘贴均为草稿操作；空草稿退格、清空、游标及选删不能误操作宿主。修改源文会撤销旧预览；延迟的模型回显不能覆盖较新的输入框编辑。已调大小的悬浮键盘打开扩展区时增加总高度，关闭后恢复原键盘尺寸，不把扩展区高度存入键盘尺寸偏好。

## 验证方式

使用原有 JDK / SDK、`ANDROID_USER_HOME=/data-win/openless-cache/android-user` 中的 debug keystore，复用原真机 native stage。沿用现有 `I_ACCEPT_INCOMPLETE_NATIVE_DEBUG` 本地调试打包政策，未提升原生后端的发行就绪状态。未构建或替换 Rust 原生库，未覆写 `CARGO_TARGET_DIR`。

- 标准全量单测：`./gradlew :app:testDebugUnitTest`。
- 打包：`./gradlew :app:assembleDebug -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/ime-device-refinement/stage -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG`。
- 额外三个草稿事务 JNI 回归：候选连续组词且发送前零宿主写入、修改草稿撤销旧结果/空草稿不删宿主、翻译预览后显式发送；使用已有的归档 Host JNI 库进行独立验证。
- 日志：`/data-win/openless-cache/agent/scratch/ime-ui-batch2/`。

额外探测说明：曾尝试为整套单测启用归档 Host JNI 库，其中 `proDualSchemesConsumeOriginalCodeAndUndoRestoresCode` 在 `nihk` 的候选等待阶段未通过（1191 项中 1 项失败）。不将该额外探测冒充全绿，也不修改该双拼测试来掩盖结果。标准命令中的外置 JNI 用例仍按原有条件跳过；上述三个本批新增 JNI 草稿回归另外执行。

## 最终结果

- 标准全量单测：1192 项，1121 通过、71 项按既有外置依赖条件跳过，0 失败、0 错误；`verified.log` 为 `BUILD SUCCESSFUL`。
- 本批额外 JNI 草稿事务回归：3/3 通过，0 跳过；`native-verified.log`、`native-summary.json`。
- 新增 8 项设备 UI Robolectric 回归均通过，包括真实图形模式四角裁剪、左右单手底色、隐藏拖拽角标、两个扩展区的位置/重建/关闭/发送/风格入口、过期回显保护、悬浮扩展不缩小键盘和分词字样。另补主键盘分词标签断言与既有 IME 测试期望。
- `:app:assembleDebug`：成功。产物：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`。
- APK SHA-256：`2bdb33c5d926391ad76196090323524cb6eb59aae92b5b6d51aeef4b441eb194`。
- debug 签名证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与原真机调试包一致。
- 真机 `192.168.1.24:5555`：直接 `adb install -r`，返回 `Performing Streamed Install` / `Success`；见 `install.log`。无 APK 复制步骤。
- 未做人工真机逐像素验收或真实云 provider 端到端调用；本次真机交付证据为签名校验和覆盖安装成功。

## 交付边界

仅本地提交，不执行 push。APK 从 Gradle 产物路径直接执行 `adb -s 192.168.1.24:5555 install -r <apk>`，不复制到 `/data/`。未运行 AOCI。
