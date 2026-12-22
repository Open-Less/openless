# Linux 会话生命周期、Voice Edit 与 Ask

配套阅读：[Linux 输入后端、兼容性与排障手册](input-backends-and-troubleshooting.md) · [Linux CLI、桌面入口与回退链路](../linux-cli-and-fallbacks.md)。

本文只描述当前分支（Linux #1655）的代码行为。状态标记：**已实测**（有自动化/契约测试或私有会话验证）、**条件支持**、**未验证**、**未支持/未接线**。隐私边界同前：不要公开转写正文、选区内容、附件文本、密钥、令牌、窗口标题或未脱敏日志。

先给结论：

- **登录/锁屏/休眠围栏**已实现并有单元/契约测试；桌面与无界面启动都先处于围栏状态，验证后才会放行。
- **选区润色**是用户可见路径（设置中有选区快捷键、直接替换/预览确认选项；桌面壳处理 `SelectionPressed` 并有预览界面）。
- **Voice Edit** 的运行时协调器与控制命令已实现，但 **Linux GPUI 桌面壳忽略 `VoiceEdit`/`HideVoiceEdit` 事件，不渲染专用 Voice Edit 面板**。不要把控制层能力写成“桌面已提供 Voice Edit 界面”。
- **Ask**（Ask Anything）的运行时宿主、撤销/隔离、附件和命令层已存在；但当前 **Linux 桌面壳明确拒绝 Ask 聚焦/展开**（`"Ask Anything is currently disabled"`），CLI 的 `ask`/`compose` 也返回不支持。它是**后端已接线、用户入口当前禁用**的状态，不是已完整验收的用户功能。

## 1. 登录、锁屏、休眠与恢复

源码：[session_lifecycle.rs](../../openless-all/linux/host/src/session_lifecycle.rs)、[lifecycle.rs](../../openless-all/linux/runtime/src/lifecycle.rs)。

### 1.1 观察对象与判定

- 通过系统 D-Bus 观察 `org.freedesktop.login1` 的所有者，并用 `GetSessionByPID(当前进程)` 获取登录会话；若查不到会话，使用 `XDG_SESSION_ID`（非空、≤256）回退到 `GetSession(id)`，随后核验 `Session.User` 的 UID 等于当前进程 euid。UID 不匹配、会话缺失、传输错误都不被当作“安全”。
- 监听：`org.freedesktop.login1.Manager.PrepareForSleep`、会话的 `Lock`/`Unlock` 信号、`PropertiesChanged`（`Active`/`LockedHint` 等），以及 `NameOwnerChanged`（login1 所有者消失/更替）。每次事件或约 5 秒的对账周期读取 `Session.Active`、`Session.LockedHint`、`Manager.PreparingForSleep`；D-Bus 读取有 2 秒超时。
- 状态由独立原因组成：`sleeping`、`locked`、`inactive`（`Active=false`）、`lost`。任一为真即进入封锁；恢复一个原因不会清除另一个原因（例如解锁但会话仍 `Active=false` 仍封锁）。重新绑定必须拿到新所有者/新会话/同 UID 的完整验证快照（`Rebound`），不会沿用旧代际。

### 1.2 启动围栏与无界面降级

- **所有模式启动时都先围栏**（内部 `lost=true`，`fence_capture(true)`），不会先开始录音再补验证。
- **桌面模式**（非 `--headless`）：必须获得已验证的 `Rebound` 快照才解除启动围栏；login1 不存在/不可用、传输失败、超时、会话缺失或 UID 失败都保持封锁。启动线程最多等约 8 秒的首次探测结果；超时会记录 `[login1] initial probe delayed; capture remains fenced until it completes`，之后探测什么时候完成、什么时候解除；观察线程无法启动则记录 `capture remains fenced`。
- **无界面模式**：只有在能证明 login1 **既没有运行所有者、也没有可激活服务**（`GetNameOwner` 返回 `NameHasNoOwner`，且 `ListActivatableNames` 不含 `org.freedesktop.login1`，复查仍无所有者）时，才通过 `Unavailable` 解除启动围栏。传输错误、D-Bus 不可用、字段读取失败等都不算“login1 不存在”，仍然封锁。无界面模式不会在启动后重新变成登录会话观察者。
- 登录会话观察线程会持续尝试重连（约 1 秒退避）；`Lost` 只能是封锁原因，只有新一轮验证过的 `Rebound` 才能清除 `lost`。这种重新绑定不会复活任何旧录音/旧会话。

### 1.3 进入封锁时发生什么

进入封锁时，`watch_login` 先切断采集围栏，随后：

- 拒绝新的麦克风/预卷/电平流，并停止已接纳的流（`CaptureFence`/`CaptureGuard`；守卫关闭时通知等待者）；超时关闭预算用来让音频线程退出。
- 禁用 AT-SPI 文本访问并递增代际，使旧焦点目标/选区目标失效；撤销远端授权会话（`remote_desktop::suspend`，会话关闭）；准备锁定 Secret Service 沙箱凭据状态（`sandbox_secret::begin_lock`/后续 `finish`）。
- 撤销 Voice Edit：取消进行中的操作/录音/选区，丢弃草稿，最终状态为 `Cancelled` 或（已发出写入时）`OutcomeUnknown`，绝不补写。
- `microphone monitor` 槽位被取走并在后台释放；清掉选区预览等待标志；向 GPUI 发 `HideVoiceEdit`。
- 向 Core 发出取消：当前听写会话被取消（不是 `stop`，**不调用转写/润色/插入**）；选区语音预览、Ask 面板（关闭/取消当前会话）、普通选区会话也按代际异步取消，且每个异步步骤都复查自己仍是当前代际，防止锁屏后清理动作误伤新会话。
- Ask 先执行快速撤销（取消活动轮次、作废 fence、阻止新提交），再在阻塞清理线程中完成 `finish_revoke`（清空当前会话/附件/引用）；锁屏状态下新的 Ask 命令返回 `askSessionChanged` 类错误，直到解锁并验证。
- 期间不会调用 `stop`/`transcribe`/`insert`；不确定的写入不重试、不撤销。

### 1.4 解锁/恢复后发生什么

从封锁转为未封锁（`was_blocked && !blocked`）时：

- 解除采集围栏（新录音才可重新进入）。
- 如果封锁前 AT-SPI 文本访问是开启的、当前是桌面模式、且本轮清理代际仍是最新，则重新探测并启用 AT-SPI；若探测期间又被封锁，立即再次禁用。
- 发布 `MicrophoneDevicesChanged` 事件，让 UI/列表重新读取麦克风（系统设备可能在睡眠/切换会话期间变化）。
- **不会恢复旧录音、旧 Voice Edit 草稿、旧 Ask 会话或旧选区会话**；这些会话已被取消/丢弃，需要用户重新发起。锁屏/休眠期间自然也不会插入任何文本。
- 解锁只是清除锁定/失活原因；只要还存在 `lost` 或其它原因，仍保持围栏，直到重新验证成功。

### 1.5 退出清理

收到 SIGTERM/SIGINT/SIGHUP、托盘退出、`ctl daemon stop` 或桌面退出时，走同一条有界退出路径（最多 10 秒）：

- 禁用 AT-SPI，挂起远端授权会话，锁定凭据状态，禁用 IBus 桥，撤销 Ask；
- 由 Core 关闭后端（取消记录/处理，不提交未完成文本）；
- 停止麦克风监视、释放 Portal 全局快捷键会话、播放停止提示音；
- 退出路径返回后，运行时取消并等待设备观察线程退出（桌面与无界面路径都会做）；控制套接字只清理本实例创建的 inode，最后释放数据锁。
- 超时或清理失败时退出码非零，不重试、不重放、不切换为“尽力插入”。SIGKILL 无法执行以上清理，下一次启动依靠安全陈旧套接字/锁检查。

验证状态：会话状态机、启动围栏/无界面降级、锁屏围栏与采集拒绝、独立原因不互相清除、重新绑定不复活旧代际等有主机/运行时测试覆盖；未在本轮真实登录会话的锁屏/休眠硬件事件上做逐项实测，**不要据此声称对任意显示管理器/桌面锁屏实现都等价**。最终判读以日志中的 `[login1]` 类别、进程是否继续存活和 `ctl status` 为准。

## 2. 选区快捷键、Voice Edit 与边界

### 2.1 选区润色的用户入口

- `SelectionPolishPressed` 在运行时热键线程接收并做跨通道 120 ms 去重（Fcitx5/X11/Portal 可同时送达）。
- 若 Voice Edit 的选区捕获已被 `arm` 且偏好 `voice_edit_enabled` 开启，则调用 `voice_edit.capture()` 捕获当前选区作为 Voice Edit 源；否则：
  - 桌面模式：向 GPUI 发送 `DesktopEvent::SelectionPressed`，由桌面 UI/选区服务展示或执行选区润色；
  - 无界面模式：由运行时直接启动选区润色（`begin_polish`，选中文本由选区服务按其来源重新捕获），预览阶段自动确认；不弹出 GUI。
- 选区的来源/替换安全规则见输入后端手册第 2.4 节：默认 `fcitx5 → atSpi2 → primary`，PRIMARY 只读；替换失败不会自动复制剪贴板；`OutcomeUnknown` 不重试。设置中的选区润色交付方式有 `directReplace`/`previewConfirm`；预览确认/取消/还原由对应命令和 UI 操作驱动。
- 旧文档里的“voice instructions 启用时再按一次选区快捷键结束录音”**不是当前完整行为**：运行时没有通用的“选区快捷键第二次按压 = 停止 Voice Edit 录音”逻辑；录音的开始/停止/终结由 Voice Edit 控制命令（`start_voice_edit_instruction`、`stop_voice_edit_instruction`、`finalize_voice_edit_instruction` 等）驱动，且 `arm` 的窗口入口当前在桌面壳不完整。

### 2.2 Voice Edit 协调器：已实现的运行时语义

源码：[voice_edit.rs](../../openless-all/linux/runtime/src/voice_edit.rs)；可选用的文本目标来自 [text_access.rs](../../openless-all/linux/host/src/text_access.rs) 的 `EditableField`/`EditableSelection`。

- 状态机由 `VoiceEditSession` 阶段驱动（草稿听写 → 编辑/指令 → 应用/完成/失败/取消/未知）；最多一个活动会话。新的操作要求上一个已完成/终态或没有 pending，否则返回 busy。
- **全字段编辑**：`start_voice_edit_session` / `capture_voice_edit_field` 通过 AT-SPI `capture_field` 捕获当前可编辑字段；`record` 为真时启动一条 `output_target=VoiceEdit`、`insert_text=false` 的听写作为草稿/语音指令输入。支持 `commit_voice_edit_session`（或 `commit_voice_edit`）在文本与原始文本不同时，经 `replace_guarded` 用整段替换写回；文本未变时不写字段、只完成会话。
- **选区编辑**：`voice_edit.capture()` 通过选区运行时捕获当前选区，初始化源文本；后续由选区目标的守卫替换/还原。选区替换同样要求目标匹配，且不自动回退剪贴板。
- **提交/撤销守卫**：
  - 全字段写入前要求“预期文本 == 捕获原文”且当前字段快照（含文本与位置/选区信息）等于捕获快照，并检查焦点；写入后校验后像（postimage）。写入进行过（或结果未知）后，同一 `EditableField` 的再次写入/撤销不会重复派发。
  - `revert_voice_edit` 只在会话为 `Completed` 且存在全字段目标时允许；它要求当前整段字段与写入后的后像快照完全一致（文本及位置/选区），检查焦点后再恢复原文本，且是单次使用。若写入结果为 `OutcomeUnknown`，会清除可撤销/提交能力，不自动重试或自动恢复。
  - 撤销/提交失败若属于 `OutcomeUnknown`，会话进入未知状态；不要自动重试。
- **偏好与能力**：Linux 桌面能力快照中 `supports_voice_edit=true`，但具体操作仍受偏好 `voice_edit_enabled` 和会话状态门控；`start_full_field`/`start_voice_edit_instruction` 在偏好关闭时拒绝。当前设置界面没有把 `voice_edit_enabled` 作为独立可见开关展示；不要把它描述成“用户可在 Linux 设置里直接打开的功能”。
- **控制命令**（控制套接字/`config call` 层，不是 CLI 子命令）：`voice_edit_window_open`、`start_voice_edit_session`、`capture_voice_edit_field`、`finalize_voice_edit_dictation`、`start_voice_edit_instruction`、`stop_voice_edit_instruction`、`finalize_voice_edit_instruction`、`commit_voice_edit`、`commit_voice_edit_session`、`cancel_voice_edit_session`、`revert_voice_edit`、`get_voice_edit_state`、`voice_edit_window_close`。其中 `voice_edit_window_open` 在没有 AT-SPI 且配置了选区快捷键时设置 `arm`；状态下是否可撤销以 `get_voice_edit_state`/`can_undo` 所反映的运行时状态为准。
- **当前桌面缺口**：`openless-all/desktop/linux/main.rs` 对 `DesktopEvent::VoiceEdit` 和 `HideVoiceEdit` 直接 `continue`（忽略），所以运行时命令/事件不会自动变出 Voice Edit 面板或撤销按钮。当前可以验证的是后端状态机、守卫写入、撤销/未知语义和控制命令；**未验证/未接线**的是完整用户界面流程。不要承诺“Linux 上有 Voice Edit 撤销面板”。

## 3. Ask（Ask Anything）在 Linux 的真实状态

源码：[ask.rs](../../openless-all/linux/runtime/src/ask.rs)、[openless-ask-host](../../openless-all/app/crates/openless-ask-host/src/)、[ask attachments](../../openless-all/linux/runtime/src/ask/attachments.rs)。

### 3.1 当前用户入口：禁用/未开放（必须明确）

- Linux GPUI 桌面壳对 `WindowCommand::FocusAsk` / `ExpandAsk` 直接返回错误 `"Ask Anything is currently disabled"`；CI 冒烟也断言禁用状态下 Ask 无法获得焦点（`chat_panel_focus_keyboard` 失败）。
- `openless ctl ask` 与 `openless ctl compose` 都返回退出码 2，提示 CLI 仅支持语音听写、聊天不是 CLI 功能，help-me-write 延后。
- `openless-all/linux/runtime/src/ctl.rs` 保留了一个仅供本地控制客户端使用的 `ask_stream` 流式入口（向通用的 `backend.services().qa` 提交问题/录音并转发其事件流），**没有**对应的公开 CLI 子命令；不要把它写成“CLI 支持 Ask”。
- 因此 Ask 的用户可见入口在当前 Linux 版本是**未开放**；以下内容是运行时/控制层的已实现能力与安全边界，供后续接线和排查测试使用，不构成“Ask 已可用”的承诺。

### 3.2 运行时已实现的行为

- AskHost 由 `openless_ask_host::NativeAsk` 与 Core 的 standalone QA 服务组成；`ask_*` 控制命令保留给本地客户端：
  - 会话/窗口类：`ask_window_open`、`ask_current`、`ask_new_conversation`、`ask_window_hide`、`ask_snapshot`、`ask_events`、`ask_submit`、`ask_cancel`、`ask_end_conversation`、`ask_expand_chat`、`ask_open_source` 等；
  - 权限/入口设置：`ask_get_context_permission`/`ask_set_context_permission`、`ask_get_read_permissions`/`ask_set_read_permissions`、`ask_get_entry_settings`/`ask_set_entry_settings`；
  - 引用：`ask_set_turn_reference`（用户提供的文本，临时会话）、`ask_revoke_turn_reference`；
  - 附件命令由 `openless-ask-host` 安全处理。
- **不读当前选区**：`ask_submit` 的准备阶段显式将 `ExternalSelection::Unavailable`；Ask 不会自动把当前选区文本当作问题/来源，也没有针对当前选区的替换写作。问题内容来自用户输入；引用需走显式 `ask_set_turn_reference` 或附件。
- **上下文权限**：`ask_get_context_permission` 管理应用上下文捕获。`AskInput` 仅在允许应用元数据时、且活动应用在捕获前后未变化的前提下，记录当前应用及可见/最小化窗口所有者（排除名称含 OpenLess 的应用）；它不读取转写正文。窗口标题和选区不会自动提供给 Ask。
- **浏览器上下文在 Linux 不可用**：设置读取权限时若请求 `browser_tab` 或 `browser_selection`，返回 `Unsupported`（`"Linux browser context capture is unavailable"`）。不要写“Linux 支持浏览器标签页读取”。
- **附件**：`openless-ask-host` 支持图片（PNG/JPEG）与 PDF 附件；PDF 文字提取在受限 worker 中执行（Linux 传 `--ask-pdf-worker`，有内存/CPU 限制，限制值与 `ask_attachment::pdf` 契约一致），附件通过会话/对话作用域校验。扫描/纯图片 PDF 不保证有可提取文本；不要把 PDF 支持描述为 OCR。具体附件命令与结构由 ask-host 处理；当前桌面 UI 禁用 Ask，故用户实际不能通过它添加附件，直到 UI 接线。
- **会话生命周期与撤销**：
  - `ask_window_hide`：若未开启 `qa_save_history` 或当前是临时会话，会执行完整撤销（结束会话、关闭上下文、清空附件/引用）；否则仅隐藏。
  - 偏好 `qa_save_history` 从开启变为关闭时，运行时后台监听会主动 `revoke` Ask；`ask_new_conversation` 的 `fresh` 语义按该偏好决定保留历史会话或新建临时会话。
  - 登录会话封锁时先 `revoke_fast`（fence 作废、取消活动轮次），随后阻塞清理 `finish_revoke`，清空对话/附件；锁屏期间的 Ask 命令返回 `askSessionChanged`；解锁不会恢复旧会话。
  - 提交用 `AskSessionFence` 的 permit 和上下文提交守卫限制：应用上下文在提交前变化、会话被撤销、后端关闭或会话封锁，都会使旧提交失败；不把迟到的旧会话提交到新对话。`ask_snapshot` 的 `turnReference` 不返回引用正文（只给元数据），`ask_events` 用序号/截断机制回放，避免重复应用事件。
- **入口设置**：`ask_get_entry_settings`/`ask_set_entry_settings` 持久化 Ask 侧设置（与主设置分开）；意图模式取值包括 `SemanticHybrid`、`SeparateModel`、`MainModelTool`（对应 `AskEntryIntentMode`）。入口设置的读写失败会返回持久化错误，不应静默覆盖默认值。
- **AskHost 与 `ask_stream` 不是同一个会话实例**：`ask_*` 命令使用的 `AskHost` 通过 `backend.create_standalone_ask(...)` 持有自己的 standalone QA 服务（自身只有一个活动会话槽位）；控制套接字的 `ask_stream` 则直接驱动 `backend.services().qa` 并订阅该后端事件。两者在同一个后端进程内、共享部分基础设施（如历史 sink），但**不共享活动对话状态**，各自的撤销/取消也是各自服务的状态。当前 Linux 的 GPUI Ask 入口被禁用、CLI 也没有公开 `ask`/`compose` 子命令，因此这两类入口目前都不是可用的用户功能；不要把控制套接字上的 `ask_stream` 说成 GUI Ask 的共享对话，也不要把 `ask_*` 的撤销说成会撤销 `ask_stream` 的会话。

### 3.3 Ask 的验证边界

- `ask.rs` 测试覆盖 standalone 会话、过时 ID 拒绝、引用临时会话撤销、`ask_current` 等；`openless-ask-host` 有附件/PDF worker 的资源边界契约；CI 冒烟验证“禁用 Ask 时焦点请求被拒绝”。这些是**后端/拒绝路径**的验证，不等价于 Ask 对话/附件/回答链路的用户验收；当前 UI 禁用是设计状态而非遗漏的测试结论。
- 不要把 `ask_*` 控制命令的存在误写成桌面/CLI 可用；若后续接入 GPUI Ask，本文件第 3.1 节与第 2.2 节的“未接线”状态需要同步更新。

## 4. 验证与维护入口

- 主机/运行时测试：

```sh
# 在 openless-all/app 下
cargo test --locked -p openless-linux-host -p openless-linux-runtime --all-targets
```

覆盖登录状态机/围栏、Fcitx 输入法恢复判定、音频回收、Ask/选区撤销、Voice Edit 守卫及控制层行为；具体本轮已跑范围与未验证项以仓库 PR #1655 的验证记录为准。

- 桌面冒烟（`.github/actions/smoke-desktop/action.yml`）：X11（Xvfb+Openbox）与 headless Sway 下检查胶囊位置/不抢焦点、AT-SPI 入口、禁用 Ask 时的焦点拒绝、关闭/重开等；不含真实用户登录锁屏/休眠、Voice Edit 面板或 Ask 对话的 UI 验收。
- 手工/安全只读检查：`openless ctl status --json` 查看会话/后端存活与适配器；日志中只统计类别（`[login1]`、`ask`、Voice Edit 状态），不要输出正文、附件、选区或窗口标题。不要在排查时重启/切换他人的输入法或登录会话。
