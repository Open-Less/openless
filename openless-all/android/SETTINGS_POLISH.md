# Android 真机设置反馈修复

本轮以真机反馈为准覆盖早期原型对齐文档中的限制。保留既有 `CARGO_TARGET_DIR`，豁免 AOCI 全库认知读取；不降低生产发布门禁，不改生产签名，不推送 origin。

## 七项修复

1. **移除语音采集方式**：语音页仅保留真实麦克风权限入口，不再展示按需/保活/常驻监听菜单。进入页面和授权均不会自动开始录音。
2. **语音增强端到端**：使用独立 `NativeAudioEnhancementView`，通过 `get_settings_snapshot` / `update_setting_fields` 读取与 CAS 保存 Core 配置：
   - 总开关：`/audioEnhancementEnabled`。
   - 背景降噪：`/audioDsp/noiseReduction`，`rnnoise` / `off`。
   - 音量均衡：`/audioDsp/agcEnabled`，真实软件 AGC。
   - 去回声/去混响：`/audioDsp/dereverbLevel`，开启为 35、关闭为 0；使用 Core 现有轻量梳状滤波，**不是**需要远端扬声器参考信号的 AEC，也不冒称神经网络房间去混响。
   - 恢复默认在一个版本化事务中恢复上述四个字段，不覆盖其他 DSP 参数；Android 白名单只开放这些字段，严格校验枚举、布尔与 0–100 整数。
   - 现有 Core `DictationContext` 在每次录音开始时冻结配置，Android 的 `AudioProcessor` 处理真实 PCM；修改在下一次录音生效。保存期间禁止重入，离页取消 UI 回调，回执不确定时禁止重复写入，需重进页面核对真实状态。
3. **L1 去重**：只保留一个「键盘设置」，其目录仍包含方案/词库、外观布局、反馈手势、智能辅助、实验能力。不再列出重复的打字设置或添加键盘入口；关键词合并到保留的键盘行。系统权限与输入法启用仍可通过开发者/系统权限页访问。
4. **强调色布局**：标题与调色板分层、自适应高度及独立内边距，去除空格定位和选中放大。色块至少 48dp 高，按可用宽度分配，选中使用勾而非放大越界。
5. **天空渐变**：真实四站点 `GradientDrawable`，根据当前强调色与浅/深色 canvas 混色，切换强调色或主题重新渲染；纯净灰白继续使用纯色。主 Activity 与原生键盘设置页使用同一背景实现。
6. **三语界面**：点击语言打开 `SETTINGS_PICKER`，可选简体中文 / English / 日本語，取消无写入。明确选择后持久化 locale 并重建 Activity；原生键盘设置页独立启动也加载相同语言。日语目录覆盖原生主界面 888 条静态双语文案，另有动态计数、日期天数、动作标签等模板；品牌名、模型名和用户内容不翻译。补齐日语系统资源，搜索支持当前显示语言。语言 Sheet 纳入导航与生命周期保护。
7. **CI 基础合并**：通过 merge 纳入 `fork/feat/ime-tx-foundation` 的 `1257ca68e`，保留候选展开界面断言、脚手架与 CI 修复，不使用 cherry-pick 丢失祖先链。

## 自动验证

- Android Rust：**165 单元测试 + 3 集成测试，0 失败、0 忽略**。
- 全量 `:app:testDebugUnitTest`：**100 suites / 790 tests / 0 failures / 0 errors / 0 skipped**。
- `IME_LIVE_JNI_LIBRARY` 指向本轮现有 target 中新编译的 host 库；真实 JNI 的 `ImeLiveSessionTest` **52 项**、`ImeSpeechDraftTest` **6 项**均通过，没有用 Assume 跳过。
- 新增 PCM 回归：修改设置、拒绝非法值和陈旧 revision、关闭/重建后读回；验证 RNNoise、AGC、去混响分别改变 PCM，总开关关闭时绕过全部 DSP。
- 新增 UI 回归：四开关及默认值实际提交/重进读回、回执不确定不重放、离页迟到回调、三语选择与取消、日语动态文案和搜索、200% 字号强调色几何、原生图形模式下渐变像素差异/强调色联动/纯色分支。
- Node 合约测试：工作流、Android 脚手架、overlay manifest、日语文案完整性 **4 项通过**；日语静态文案新增时缺少翻译会失败。
- `git diff --check` 通过。

外置验证日志：`/data-win/openless-cache/agent/scratch/android-settings-polish-{rust-tests,jvm-final,ci-contracts,apk-build}.log`；JVM XML/HTML 位于 `android-settings-polish-jvm/app/`。

## 交付与仓库边界

APK 输出：`/data-win/openless-cache/agent/scratch/OpenLess-android-settings-polish-arm64-debug.apk`。构建脚本验证固定 Sherpa 归档 SHA-256、ARM64-only、完整 ZIP、Debug 签名、16KiB zipalign、Rime 预编译数据以及 `readyForDistribution=false`，不包含 HTML/JS Web UI。

- APK：92,625,329 bytes；SHA-256 `5fea4e64f7eede2cd6ea8ba112566fe735af4b10cd65f0a5ce3788623af10fe7`。
- Debug 证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与原安装一致，不需要重新签名、卸载或清数据。
- `adb -s 192.168.1.24:5555 install -r` 返回 **Success**；设备包信息确认 `versionCode=244`、`versionName=2.0.4-Beta.1-local-debug-acceptance`，`lastUpdateTime=2026-12-07 22:56:48`。
- 安装后已成功请求启动原生设置 Activity 并确认应用进程存在。设备仍处于安全锁屏，未绕过锁屏、未更改设备权限、未声称完成解锁后的逐屏视觉验收。
- 原生完整重编译和 APK 验证日志：`/data-win/openless-cache/agent/scratch/android-debug-acceptance.Azc0RIQ8/`；安装日志 `android-settings-polish-adb-install.log`。

PR #1513 的 GitHub API 实际源仓库是 `Open-Less/openless`，不是 `aeoform/openless`。按用户限制只运行 `git push fork android-native-main-ui`；这不会自动修改上游 PR 的源分支。需要维护者将 fork 分支同步到上游，不能以此为由推送 origin。
