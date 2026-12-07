# PR #1544 × Harmony 原生设置兼容整合

## 来源与边界

- 工作分支：`harmony-ime-alignment`，原始主界面 HEAD `18c8eae5`。
- `origin/beta`：`a57d6475`，本地合并提交 `27c6b05d0`。
- `fork/feat/ime-tx-foundation`：`1e610e16`，本地合并提交 `aceadef12`。
- 初始浅克隆缺少共同历史；通过 `git fetch --unshallow origin beta` 补全后正常合并，没有使用 `--allow-unrelated-histories`。
- 未推送任何远端；保留本地 `backup/harmony-ime-alignment-pre-ime-*`。
- `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 相对原主界面 HEAD 字节不变。
- 不改变调用方 `CARGO_TARGET_DIR`。原生 staging 从该目录取本次 Rust cdylib。

## 原生设置接线

`components/settings/ImeSettings.ets` 嵌入既有 `SettingsPage.ets` 的键盘/打字两个原生页面。
复用 `SettingsSection`（24vp 卡片）、`SettingSwitch`（自绘确认态）、`SettingsSheetHeader` 与统一 Sheet 半径；无 ArkWeb、无新的 AttributeModifier 动画路径。

- `ime_cloud_candidates` 为主 App 和 IME 扩展共用偏好，`actorPro` 为专业输入配置；`ime_panel_layout` 为既有形态存储。
- 成功提示与显示态仅在 `put` + `flush` 成功后发布；保存失败不显示成功，离页后的异步完成不回写 UI。
- 当前编辑器不重新授权、不替换上下文；下一次聚焦加载配置。
- 全拼、7 种双拼、五笔 86/98；10 组模糊音与后端位序一致；简繁与 T9。
- 万象 LTS 按随包真实资源列出安装状态；不提供无后端支持的假下载按钮。
- 分类常用语新增/编辑/删除/置顶，复用 `ImePhraseCatalog` 的触发码、模板、长度、重复与数量验证。
- 实验灰度、语音草稿、本机学习、触控校准、互斥字母主手势、形态、左右单手、上滑与长按阈值。
- 气泡、提示音（正确使用 `key_sound`，不是另一套 `keySound` 键）、数字行、副符号、候选字号、拼音位置、笔锋粗细/颜色/渐隐。
- 剪贴板及已保存本机历史自动推荐、Emoji、日期时间模板、短语前缀、AI/翻译显式授权偏好。
- 联系人最小姓名授权/整组替换/删除；LAN 原生 TLS 麦克风配对入口。修正首页“打字设置”路由。

## 保留的安全与功能降级

**配置可保存不等于所有事务能力已在当前编辑器激活。** PR 的 `HarmonyImeLivePort` 要求编辑器原生提供纯文本/组合区语义证明。当前 `InputSession` 未安装这种证据提供者时，事务替换拒绝启动；语音可能仅预览，不能以字符串读回伪造证明。本次不放宽该屏障，不把已有盲审结论转称为对本次整合的独立审核。

保留 FULL/BASIC/未知模式、密码框、编辑器代际、writer retirement、Unknown 隔离、一次性语音交付、联系人来源撤销、剪贴板标签与 native-only IPC 门禁。合并产生的重复 securityModeChange 订阅已归并为一个代际保护回调，同时通知事务撤销。

## 打包修复

- 原生入口继承 PR 旧前端脚本的 octagram / predict / Emoji / 双拼许可 / 五笔 / 中英词表资产检查。
- staging Rime 目录整树替换，避免旧文件混入；不恢复被删除的 ArkWeb 前端构建。
- 上游 Linux 平台目录已改名，版本号路径更新为 `linux/host/package-revision`。
- 官方 CLI 单独构建需要 `OPENLESS_RIME_PREFIX` 与对应 `HVIGOR_USER_HOME`；不得通过覆盖 Cargo target 绕过构建错误。

## 回归证据

日志目录：`/data-win/openless-cache/agent/scratch/harmony-ime-alignment/`。

- Harmony Node 全套（含新设置行为测试）：181 passed / 0 failed。
- Rust `openless-core` + `openless-harmony-host`：2476 passed / 0 failed / 14 ignored（不重复计入带过滤条件的隔离子进程报告）。
- PR 跨宿主 wiring contract：9 passed / 0 failed。
- PR Harmony 真实生产代码的 InputClient port、联系人、本机权限撤销、隐私 bypass、VoiceClient、LAN 麦克风行为测试通过。
- Rime source integrity：4 passed；stage cache：2 passed。
- 官方 `devecocli check lint`：0 errors / 132 warnings；未关闭规则。
- 官方 `devecocli build --product default --modules entry@default --build-mode debug`：成功。CLI 无独立 test 子命令，行为测试通过仓库 Node/Rust 执行。
- 最低兼容版本仍为 API 23；本机 `devecocli check compat versions --format json` 明确返回 Linux 不受支持。SDK 编译不等于 API 23 真机认证，指定真机报告 API 26。

签名、最终产物一致性和真机安装结果在最终验收段记录。
