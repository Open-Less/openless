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
- 当前编辑器不重新授权、不替换上下文；下一次聚焦加载配置。主 App/扩展重开偏好缓存前等待旧剪贴板写入排空；键盘展示时在面板所有权/代际校验后重新绑定布局偏好，避免仅保存但布局从不刷新。
- 全拼、7 种双拼、五笔 86/98；10 组模糊音与后端位序一致；简繁与 T9。
- 万象 LTS 按随包真实资源列出安装状态；不提供无后端支持的假下载按钮。
- 分类常用语新增/编辑/删除/置顶，复用 `ImePhraseCatalog` 的触发码、模板、长度、重复与数量验证。
- 实验灰度、语音草稿、本机学习、触控校准、互斥字母主手势、形态、左右单手、上滑与长按阈值。
- 气泡、提示音（正确使用 `key_sound`，不是另一套 `keySound` 键）、数字行、副符号、候选字号、拼音位置、笔锋粗细/颜色/渐隐。
- 剪贴板及已保存本机历史自动推荐、Emoji、日期时间模板、短语前缀、AI/翻译显式授权偏好。
- 联系人最小姓名授权/整组替换/删除；`READ_CONTACTS` 的 inuse 场景补入主 App `EntryAbility`，仍仅在主动导入时请求。LAN 原生 TLS 麦克风配对入口。修正首页“打字设置”路由。

## 保留的安全与功能降级

**配置可保存不等于所有事务能力已在当前编辑器激活。** PR 的 `HarmonyImeLivePort` 要求编辑器原生提供纯文本/组合区语义证明。当前 `InputSession` 未安装这种证据提供者时，事务替换拒绝启动；语音可能仅预览，不能以字符串读回伪造证明。本次不放宽该屏障，不把已有盲审结论转称为对本次整合的独立审核。

保留 FULL/BASIC/未知模式、密码框、编辑器代际、writer retirement、Unknown 隔离、一次性语音交付、联系人来源撤销、剪贴板标签与 native-only IPC 门禁。合并产生的重复 securityModeChange 订阅已归并为一个代际保护回调，同时通知事务撤销。

### 6.3 复审：普通语音插入授权（API 23）

`InputSession` 的普通语音交付只调用一次 `InputClient.insertText`，不执行选区替换、组合区操作、事后修补或撤销。它不向 `HarmonyImeLivePort` 提供证明。生产环境仍未接入独立事务证据，因此实验解码器、AI 编辑、翻译、手写与滑行等配置可保存，但不会启动事务执行器。传统 Rime、布局与反馈不依赖该执行器。

- 录音启动时绑定 FULL 授权、输入客户端、会话和队列代际及已观察到的折叠光标。录音期间文本或选区变化撤销本次授权。密码框、未验证字段和非 FULL 不进入语音流程。
- 识别完成和实际发送前均复核 `PATTERN_TEXT`、非兼容宿主的包名、光标位置及无待提交的键盘草稿。无普通插入资格、非空选区或超过 4096 个 UTF-16 码元时为 `preview_only`，不消耗发送资格，不自动复制。
- `review` 允许确认；非流式保留结束即提交，实验语音草稿等待用户确认。`inserting` 阻止重复点击。只在实际调用前消耗资格；`true` 仅表示系统确认普通插入，不能作为事务证明。
- `false`、异常或 800 ms 未确认进入 `outcome_unknown`，隔离写入队列，不依据字符串猜测成功，不重试。与仅预览一样，用户可在当前安全会话内复制全文或主动丢弃；换框、失去权限时清除，不跨会话保留。

设备验收需在 API 23 普通 TextInput 观察 `selectionChange`、识别后实际落字及快速重复确认只写入一次，并在选区、密码框、切换焦点、撤销 FULL、超长及延迟回执场景验证降级。模拟客户端与 SDK 编译不替代该验收。

## 打包修复

- 原生入口继承 PR 旧前端脚本的 octagram / predict / Emoji / 双拼许可 / 五笔 / 中英词表资产检查。
- staging Rime 目录整树替换，避免旧文件混入；不恢复被删除的 ArkWeb 前端构建。
- 上游 Linux 平台目录已改名，版本号路径更新为 `linux/host/package-revision`。
- 官方 CLI 单独构建需要 `OPENLESS_RIME_PREFIX` 与对应 `HVIGOR_USER_HOME`；不得通过覆盖 Cargo target 绕过构建错误。
- 最终构建使用 `OPENLESS_HARMONY_BUILD_PROJECT` / `OPENLESS_HARMONY_RIME_DATA` / `OPENLESS_RIME_PREFIX` 指定本次任务的独立 staging、资产及原生依赖快照。共享 staging 的 Rust 一致性校验曾失败，且其他 Android 构建正在修复共享 Boost 源缓存；该混杂产物不安装。独立快照只在私有副本施加与上游 builder 相同的 OHOS Boost 兼容补丁，不修改共享原始源树。
- 最终工程目录：`/data-win/openless-cache/agent/scratch/harmony-ime-alignment/project`。`CARGO_TARGET_DIR` 仍为调用方原值，Rust 编译输出和 staging 文件必须按字节相同。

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

## 最终产物与真机结果（未达到完整放行）

- 独立 staging 的完整原生构建、官方 CLI 重建与重新签名均成功。
- HAP：`/data-win/openless-cache/agent/scratch/harmony-ime-alignment/project/entry/build/default/outputs/default/entry-default-signed.hap`。
- 版本：`2.0.4 / 244`。
- HAP SHA-256：`646ea6ff7cc44b34fdaf74de2d8c99a385c700a693a869f8a25dda120a75affd`。
- `verify-harmony-native-artifacts.py`：staging Rust 和调用方 Cargo 输出字节一致；HAP 中 Rust 的全部 allocated ELF sections 一致；N-API 和本次 stripped native 构建产物字节一致。
- `verify-harmony-hap.sh`：版本、Rust/N-API/Rime、无 ArkWeb 检查及签名验证通过。
- 指定真机 `192.168.1.3:38563` 已执行 `hdc install -r`，但系统拒绝安装：`9568289 install failed due to grant request permissions failed. PermissionName: ohos.permission.READ_CONTACTS`。**安装失败，不记作通过。** hdc 的传输进程返回 0 不能代表 bundle 安装成功，最终以消息为准。
- SDK `toolchains/lib/PermissionDefinitions.json` 明确将 READ_CONTACTS 列为 `system_basic`、`provisionEnable: true`。现有 debug profile 的 `acls.allowed-acls` 为空，且本机 `devecocli auth status` 为 Not logged in，无法签发获批 ACL。
- 未卸载旧应用、未清理真机数据、未删除联系人能力或伪造 ACL 来绕过系统校验。下一步需要获准的 READ_CONTACTS profile，或操作者批准另行设计无该权限的联系人 Picker 路径。
- 设备另处于锁屏，`aa start` 返回 `10106102`，因此页面真机视觉/交互验收未完成；不尝试绕过锁屏。
- 事务能力的真实语义证明边界与 API 23 真机认证边界仍如上所述，不能据此宣称“全部能力在 API 23 真机可用”或新的 0 P0/P1/P2 放行。
