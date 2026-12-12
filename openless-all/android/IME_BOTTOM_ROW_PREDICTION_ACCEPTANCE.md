# PR #1513：底行触摸、联想退格、句号与候选左对齐

基线：`15bbd4690`；设备：`192.168.1.24:5555`（华为 LYA-AL00）。

## 修复

1. **触摸裁切和按键布局统一几何来源**
   - 旧 `onComputeInsets` 从 shell/content 生成 window 坐标触摸区，最终却按 `decor.height - bottom(decor)` 独立裁切；宿主另按自己的 inset 预留底部空间。两套高度/inset 来源没有绑定到实际按键布局，原测试也只验证静态裁切公式，没有验证按键边缘的触摸派发。
   - 最终裁切现在只使用已布局的 `ImeSurfaceHost`：`getLocationInWindow + host.height - host.paddingBottom`，与实际抬起按键的手势 spacer 完全一致，不再次查询 decor inset、不混入屏幕坐标。仍在所有辅助 UI union 之后裁切，仍不设置整块系统手势排除。
   - 自动化验证的是实际按键矩形、区域包含关系和事件派发；未将其冒充用户主观的底部横滑体验验收，也没有声称已在旧 APK 上捕获到 decor 错位的完整运行时快照。

2. **联想退格先消候选，不写正文**
   - `ImeLiveSession.backspace` 以前只区分草稿、Undo 和普通 DEL。已上屏的预测候选没有自己的退格分支，会落入 Undo/正文删除。
   - 空草稿且显示 `prediction` 时，仅清候选和撤销标志；本次操作不创建宿主写入、不执行 Undo、不发送 DEL。原有 epoch 失效机制阻止迟到的预测回调重新显示。下一次退格才交给编辑器正常删除。正在输入的编码和无预测时的 Undo 契约保持不变。

3. **恢复空格右侧句号**
   - 字母底行原为五键，缺失 `bottom_period`，英文逗号位置还被句点占用。
   - 底行恢复为 `123 / 逗号 / 空格 / 句号 / 中英文 / 回车`；中文句号 `。`、英文句点 `.`，紧邻空格右侧。英文左侧恢复 `,`。

4. **候选实际文本起点左对齐**
   - 候选槽构造时仍有 54dp logo 预留，虽后续修改 margin，却没有在构造时保证零预留；候选条另有 14dp 左 padding，首项还有 12dp 左 padding 和最小宽度居中留白。
   - 候选槽从创建起零左 margin；候选条零左 padding；首项零左 padding、明确 LEFT 对齐，保留右 padding 与最小触摸宽度。列表使用确定的左起方向，不影响候选文本自身的字符排布。

## 回归测试

- 新增 `ImeBottomRowAcceptanceTest`：中英文键盘每个按键的上/中/下部点击都恰好派发一次，所有按键下边缘都在最终触摸区内；带 window 偏移和 120px spacer 时仅排除底部 spacer；句号严格位于空格右侧；首候选文本起点为 x=0，覆盖首次提交、复用、候选更新和剪贴板过渡。
- 更新 `ImeLiveSessionTest`：真实 Host JNI/Core 下，选词上屏后首退格无正文写入、无 DEL；第二次退格只删一个正文字符。保留普通 Undo 和原子编辑器退格的独立契约。
- 新增 `ImeBottomRowAcceptanceInstrumentedTest`：华为真实 Android View 层级下验证全键盘点击和边界、句号与左对齐；真实 JNI + 聚焦 EditText/InputConnection 验证 `你好 → 首退格仍为你好 → 次退格为你`。
- 更新旧五键布局断言。全量单测还暴露了原 `ImeSpeechDraftTest` 的初始化竞态：fixture 在 native create 返回、Kotlin coordinator 保存 handle 之前就发 ready；改为使用 coordinator 自身的 ready 回调，仅修改测试同步，不改语音业务实现。

## 最终结果

- `:app:test`：**1012 项，0 失败、0 错误、0 跳过**，包括真实 Host JNI 测试。Host JNI 通过当前 `android/rust/Cargo.toml` 构建，使用调用者原有 `CARGO_TARGET_DIR`，未覆写。
- `:app:compileReleaseKotlin`、`:app:compileDebugAndroidTestKotlin`、`:app:assembleDebug`、`:app:assembleDebugAndroidTest` 全部成功；debug Kotlin 编译也由构建依赖完成。
- 华为仪器测试：新增验收 + 原设备反馈 **6/6**；原键盘、编辑安全、缩放工具栏 **37/37**，总计 **43/43**。
- `git diff --check` 通过。
- 复用上一版 arm64 JNI/Rime stage 和同一 local-debug-acceptance 构建边界；不是正式发行 native readiness 声明。
- 初次安装被系统拒绝，原因是当前默认 debug keystore 与既有安装不同。使用既有 debug 证书重新签名后，主包与测试包均流式覆盖安装成功；没有卸载、清数据或替换设备证书。
- 主 APK：`/data-win/openless-cache/agent/scratch/android-ime-bottomhalf-fix/openless-debug.apk`
- SHA-256：`81f95c3e5553e11ed0a7134155793548fe0b1316b36e468450404ba7fdc600da`
- 安装：`adb -s 192.168.1.24:5555 install -r <上述 APK>`，返回 `Success`。没有往 `/data/` 复制 APK。
- 日志：同目录 `full.log`、`final-build.log`、`test-build.log`、`device-focused.log`、`device-existing.log`、`install.log`。
- 未运行 AOCI，未修改设备键盘偏好、未留下测试用默认输入法切换；设备当前默认仍为原华为输入法。
