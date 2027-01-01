# 桌面界面与后端的职责

[术语表](../../GLOSSARY.md) · [本地验证](building.zh.md) · [CI 检查](cicd-and-releasing.md#checks)

OpenLess 在同一进程内运行桌面界面和 Rust 后端。产品规则可以在没有 GPUI、窗口和真实设备的测试里运行。窗口负责收集意图、显示结果和管理交互状态。

## 从哪里读起

| 模块 | 职责与依赖 |
| --- | --- |
| [Domain](../../crates/domain/src/lib.rs) 和 [Application](../../crates/application/src/lib.rs) | Domain 定义录音、投递、词典纠错等规则。Application 定义文件系统、播放等接口以及跨步骤的用例。两者无需窗口或平台实现。 |
| [Core](../../crates/core/src/api.rs) | `OpenLessBackend` 持有运行状态，协调会话、存储和服务。查询返回快照，命令校验输入与当前状态，变化通过事件发布。 |
| [存储](../../crates/adapters-storage/src/filesystem.rs) 和 [原生服务](../../apps/desktop/src/core_adapters.rs) | 宿主安装文件系统，实现录音、输入、授权和凭据等能力。需要打开系统设置时，适配器提交 `HostAction`，[桌面宿主](../../apps/desktop/src/desktop_host.rs) 将其转换为窗口消息。 |
| [桌面窗口](../../crates/desktop-ui/src/lib.rs) 和 [录音浮层](../../crates/capsule-core/src/picker.rs) | GPUI 维护输入框、菜单和焦点。浮层的候选项与录音会话归属可在无窗口的环境里计算。 |

[iOS](../../platforms/ios-host/src/lib.rs)、[Android](../../platforms/android/rust/src/host_graph.rs) 和 [HarmonyOS](../../platforms/harmony/rust/src/lib.rs) 有自己的宿主入口。各宿主在装配入口注入平台实现。Android 和 HarmonyOS 共用[移动同步命令](../../platforms/mobile-sync/src/lib.rs)，各自管理原生调用和凭据。桌面教程版本、平台能力和可选文件解析功能由调用端显式提供，Core 不通过 GPUI 推测当前宿主。

## 一次启动怎样走到主界面

1. [桌面入口](../../apps/desktop/src/main.rs) 识别工作进程和命令行请求，安装文件系统适配器，创建运行时和实例锁。普通启动进入 [bootstrap](../../crates/desktop-ui/src/lib.rs)。主线程运行 GPUI，启动线程同时执行 `connect`。
2. `connect` 显式安装[平台策略](../../platforms/shared/src/platform_policy.rs)，再创建平台配置、存储、用量记录器和快捷键。读取配置本身不改变进程策略。启动线程读完缓存的字体、语言和缩放后才交给窗口。[Core 组合入口](../../crates/core/src/api/composition.rs) 构造 `OpenLessBackend`。macOS 和 Windows 由桌面入口组装，[Linux 入口](../../apps/desktop/linux/main.rs) 接入自己的运行时。
3. 桌面端先订阅事件，再启动或接入已运行的 Core。核对协议版本和就绪状态后，通过窗口消息传递启动结果。消息落后时先重放，无法完整重放时重新读取快照。
4. 开机启动标记与引导进度通过[同一个文档入口](../../crates/application/src/desktop_files.rs)合并。无法解析的记录保留原样。[引导状态](../../crates/core/src/onboarding.rs) 用桌面版本、教程清单、保存的进度和权限事实决定首次启动、恢复或继续。[界面](../../crates/desktop-ui/src/guide/mod.rs) 根据结果切换页面。被动检查不触发授权。用户操作后才可请求系统权限。
5. [工作区查询](../../crates/core/src/api/workspace.rs) 按范围读取外观、风格和历史。读取历史前先记录修订号。[Workspace](../../crates/desktop-ui/src/shell.rs) 接收快照并保留当前选择和滚动位置。如果加载期间又有提交，它会合并下一次刷新。引导和页面数据可以并行加载。
6. 退出时，窗口停止接收事件，宿主停止快捷键等平台任务，再等待 Core 关闭。macOS 和 Windows 入口还会处理待恢复的剪贴板内容并关闭运行时。

## 一次听写怎样完成

[录音启动](../../crates/core/src/api/dictation/capture.rs) 分配会话，绑定输入目标并记录本次配置。[录音选择器](../../crates/capsule-core/src/picker.rs) 依据当前会话和修订号提供语言和风格选项。GPUI 决定菜单位置、焦点和高亮。

[快捷键查询](../../crates/core/src/api/dictation/choices.rs) 在同一次读取中核对目标、会话和菜单版本。问答、语音编辑和提问输入框不响应这个风格菜单快捷键。鼠标选中候选项时，后端再次核对会话与版本，过期操作不能改变下一段录音。

停止录音后，[提交](../../crates/core/src/api/dictation/submission.rs) 和 [收尾](../../crates/core/src/api/dictation/finalization.rs) 推进识别与润色。[投递](../../crates/core/src/api/dictation/delivery.rs) 和 [写入](../../crates/core/src/api/dictation/insertion.rs) 通过宿主能力执行原输入框或当前光标策略。系统写入的结果决定后续状态。[历史持久化](../../crates/core/src/api/dictation/persistence.rs) 和 [反馈规则](../../crates/core/src/events/feedback.rs) 区分确认写入、已发送粘贴、复制兜底和未保存结果。界面呈现相应提示，不能从按钮点击或剪贴板内容推断写入成功。

## 改动应该放在哪里

| 用户动作 | 后端的责任 | 界面的责任 |
| --- | --- | --- |
| 看今日概览、应用排行与用量 | [历史快照和报表](../../crates/core/src/history/report.rs) 计算汇总与降级。[用量报表](../../crates/core/src/usage_ledger/report.rs) 计算服务、用途和时长 | 时间范围选择、数值格式、动画、榜单展开、悬停和图标 |
| 搜索、重润色或恢复输入 | [历史规则](../../crates/core/src/history/record.rs) 选择原稿、可用风格和投递状态。[选区恢复](../../crates/core/src/selection/preview.rs) 核对会话及可重试文本 | 输入、选择、复制、提示、窗口焦点和过期结果的显示位置 |
| 添加词条或导入表格 | [导入](../../crates/core/src/vocabulary/import.rs) 处理文本与去重。[词库命令](../../crates/core/src/api/vocabulary.rs) 按快照写入或拒绝冲突 | 选择文件、工作表和列，显示预览和确认框 |
| 添加渠道、测试服务、管理模型 | [渠道草稿](../../crates/core/src/provider_settings/draft.rs) 计算默认值和待写字段。[渠道校验](../../crates/core/src/provider_settings/channels.rs) 核对服务身份。[模型目录](../../crates/core/src/provider_settings/local_models.rs) 判断可用操作 | 绑定输入、遮盖密钥、显示进度、管理未提交编辑与回调代次 |
| 切换偏好、语言、快捷键或声音设置 | [偏好队列](../../crates/core/src/settings/patch.rs) 合并字段与修订。[快捷键](../../crates/core/src/shortcut_types/edit.rs) 和 [音频配置](../../crates/core/src/audio_dsp.rs) 约束输入 | 捕获按键、滑块手势、即时预览和防抖 |
| 更换风格、管理市场账号 | [风格编辑](../../crates/core/src/style_packs/editing.rs)、[路由](../../crates/core/src/app_style_routing/query.rs)、[市场目录](../../crates/core/src/marketplace/catalog.rs) 和 [登录状态](../../crates/core/src/github_identity/login.rs) 管理规则和操作 | 展示卡片、筛选控件、标签、倒计时和确认框 |
| 启动、检查权限或同步 | [权限决策](../../crates/core/src/permissions.rs)、[同步命令](../../crates/core/src/sync/workflow.rs) 与 [恢复操作](../../crates/core/src/local_store/recovery/actions.rs) 判断可用动作并执行前置检查 | 展示本地化状态，触发用户选定的动作，保留弹窗和导航状态 |

### 容易误判的边界

- [问答服务](../../crates/core/src/qa_service.rs) 决定会话状态与操作顺序。[桌面适配器](../../crates/adapters-desktop/src/qa.rs) 统一持有录音、选区和取消标识。宿主在取得会话所有权后才可请求选区。旧任务返回时必须再次核对所有权，即使两个请求的 ID 相同。[Linux](../../platforms/linux/host/src/qa.rs) 负责原生选区的移交和释放。
- 今日段数来自当前可见历史，趋势和年度排行来自独立活动数据。两份数据的保留期限与来源不同。清空用量账本仍需保留本地录音历史。未知时长与零时长分别表示。
- 确认删除时核对渠道 ID、名称和供应商。异步测试在提交时核对 ID 和供应商，重命名不影响测试结果。渠道保存按字段比较原值、当前值与目标值。底层存储逐字段写入。重试接受已经成功的字段，遇到外部改写时拒绝覆盖。调用者不能假设多个凭据字段具有跨字段事务。
- [设置保存](../../crates/core/src/api/settings.rs)返回本次写入的设置和修订号。系统执行期间若恢复了另一份设置，旧草稿不能覆盖它。外观读取失败时保留已加载的值。读取成功且无记录时才采用默认值。启动缓存只接受当前版本。读取、解析和失败处理归后端。用户切换页面期间发生的焦点变化和加载提示仍归界面。
- [历史附件与录音](../../crates/core/src/recording_retention.rs) 由后端定位。界面可以传入用户挑选的外部导出位置。预览前重新核对历史引用和实际文件，删除时在写入事务内比较原始引用。即使序号相同，旧确认也不能误删已更换的附件。

## 评审时如何决定归属

运行 `./build check arch --structural-only`。[依赖图](../../scripts/cicd/lib/dependencies.mjs)核对 Cargo 包的身份、位置、目标平台、依赖种类和启用所有可选功能后的依赖图。新增包或条件依赖时，先确认现有方向是否已满足需求。测试专用适配器只能走开发依赖。

[Rust 边界测试](../../crates/build-support/tests/architecture/main.rs)解析源码，在宿主装配处核对端口初始化，检查测试模块归属和 UI 调用。显式模块路径仅用于桌面平台分派和 Core 的平台配置测试夹具。后者必须由测试条件保护，才能让库内测试与平台配置使用同一个 Core 类型。过程宏生成的代码、跨包业务语义和多层包装仍需人工复核。

完整的 `./build check arch` 还会运行[带类型信息的文件访问检查](../../crates/build-support/tests/architecture/clippy.toml)。例如，`Path::exists` 访问本机文件系统，必须交给适配器。注入接口上的同名方法可以使用。只运行结构检查无法验证所有接收者类型。

提交前还要结合调用位置逐项确认。

- 同一项操作换成命令行或另一套界面，结果是否也应一致？检查已有领域规则或 Core 用例能否直接复用。
- 异步结果回来时，原会话、渠道或数据版本是否还存在？在持有写权限的位置比较，再决定是否提交。
- 新增接口能否让调用方少维护一份状态、少重复一条规则，或隔离真实的外部能力？如果接口只能把相同参数转交下一层，优先删除多余的入口。

## Maintainer summary

[Domain](../../crates/domain/src/lib.rs) owns portable decisions. [Application](../../crates/application/src/lib.rs) defines ports and shared operations. Core coordinates repositories and sessions. Native hosts install concrete adapters at startup. Constructing a platform profile has no registration side effects. Android and HarmonyOS share a mobile sync adapter, while each host owns its native transport.

The [question service](../../crates/core/src/qa_service.rs) owns session decisions. The [shared desktop adapter](../../crates/adapters-desktop/src/qa.rs) reserves a session before native selection capture and checks that each late result still belongs to the same owner. Linux handles selection handoff.

The desktop UI owns rendering, focus and transient edits. Core decides whether a command can commit against the current session, channel and revision. A failed appearance read keeps cached values. A successful read with no record selects defaults. A platform receipt determines the recorded delivery state. History, activity and usage have distinct retention policies.

The [dependency policy](../../scripts/cicd/lib/dependencies.mjs) checks identities, targets and edge kinds. [Rust syntax tests](../../crates/build-support/tests/architecture/main.rs) enforce module boundaries and host setup. The full architecture check uses [Clippy](../../crates/build-support/tests/architecture/clippy.toml) to distinguish native path operations from calls to storage ports. Review generated code and new rules against another client. Check which module can prevent a stale write and whether a new interface actually removes work from its callers. Run the [build checks](building.md#verify-a-change) on the affected hosts.
