# OpenLess Linux 后端 API 全量清单与 Agent 执行总方案（P0–P3）

> 版本：2026-11-29 · **当前工作树校准版** · **任务范围仅 Linux 后端** · 不负责 Windows/macOS 与 iced 前端。
>
> 源码基准：当前工作树 `feat/linux-qt-host`（HEAD 及未提交改动）优先；Linux PR #1446（`d47443a26f98d4712b2b14bb784e28029a1c521c`）仅作为历史审查材料。当前已验证的发布基线为 package revision 244。旧 PR 问题必须先在当前工作树复核，不能直接按照旧提交改代码。

> **全量索引：** 第 12 章列 S01–S12 / B01–B09；第 13 章补全 S13–S28；第 14 章补全 B10–B17；第 15 章覆盖旧 PR 的 P0/P1/P2 全部已审查问题；第 16 章覆盖 Ask Host / 全字段 Voice Edit / 本地 ASR / Voice Activation / 应用路由等业务缺口；第 17–19 章覆盖 TTY/CLI、依赖打包、故障测试及所有 P0–P3 工作包；第 20 章为明确删除项；第 21 章是可直接粘贴给 Agent 的最终指令。**所有项目都进入跟踪表，但不是要求无条件引入所有候选库或一次性写完。**

## 0. 目标和硬性边界

**目标：** 在其他人开发 iced 前端期间，独立完善 Linux 的 Core Host 适配、录音、输入法/选区、系统集成、CLI/TTY 和稳定性，做到后续 iced 可以复用成熟的后端接口，且当前无 GUI 也能进行自动化和真实系统测试。

**绝对不做：**

- 不写 iced 组件、页面、样式、窗口、动画、主题、控件；不修改其他人负责的前端代码。
- 不研究或修补 iced 内部剪贴板、wgpu、winit、layer-shell 渲染逻辑；这些归前端负责人。若确实需要交互，只输出接口需求文档。
- 对处于迁移期的 Qt6 WebEngine、QWebEngine、React HTTP/SSE UI Bridge、Qt 剪贴板 alert、自定义 Scheme、CMake/Qt 打包与渲染逻辑不新增产品功能；若仍在发布链中，只做必要的安全、构建和退出修复，直到明确标记为 `Retired`。
- 不移植 Windows/macOS 平台 API，不把跨平台通用重构扩大成三端项目。
- 不重做现有 Core 的 ASR/LLM/历史/配置业务逻辑，不重复实现已存在的远程语音输入功能。
- 不新增需要 root 的常驻键盘监听，不将 `uinput`/`evdev`/XTest 作为中文输入主路径，不在 TTY 截获或模拟快捷键。
- 不引入大而全的后台桌面服务/新前端，只引入有明确收益的依赖。

**需要区分：**

1. **Linux 后端文本输出/外部应用插入**：本项目负责，包括 Fcitx5、AT-SPI、剪贴板回退、stdout。
2. **iced 窗口里的复制粘贴**：前端负责人负责，本项目只提供可选的 Host 接口契约。
3. **现存 Qt/HTTP 服务**：不做长期增强；如仍会向用户发布，应先禁用未鉴权的敏感 API 或补最小安全阻断，不能带漏洞过渡到新架构。

## 1. 实施前的必要审计（W0；先做）

### 1.1 当前工作树审查

- 记录 `git status --short`、`git branch --show-current`、`git rev-parse HEAD`、与目标基线的差异。不要覆盖未提交更改。
- 对照用户的 Linux API 清单，逐项验证 `openless-all/linux/web/src/ctl.rs`、`host/src/text_access.rs`、`clipboard_fallback.rs`、`native_insertion.rs`、Portal/IBus/TTY 等路径是否已经在**当前工作树**。PR #1446 的 GitHub 快照不含上述全部文件，切忌把「GitHub 上不存在」当成「本地未实现」。
- 追踪 `Core -> LinuxBackendBuilder -> LinuxNativeRuntime/Host -> 系统适配 -> CLI/IPC` 的实际控制流，记录谁持有 Tokio runtime、录音会话、输入焦点票据、socket 生命周期。
- 清理任务列表：标记 `已完成且验证 / 已实现但未测试 / 部分实现 / 不存在 / 前端相关跳过 / 旧宿主可删`。
- 检查 #1495 的平台抽取方案是否有本地 cherry-pick；该 PR GitHub 状态为 closed、未合并，不能假定主分支已有 `openless-platform`。

### 1.2 交付审查结果

输出 `docs/linux/backend-compat-audit.md`：每个问题附**文件:行号、现状证据、用户影响、改法、风险、测试路径**，不要直接一口气重构。

### 1.3 当前工作树已冻结的事实

以下结果已经在当前工作树和 package revision 244 上完成验证，不应作为新功能重复实现：

- CLI/API 矩阵 38 项通过；Web backend 26/26 通过；Clippy 通过。
- 多 UID 运行通过：不同 UID 使用独立 socket 和数据目录，跨 UID 私有数据访问被拒绝。
- GlobalShortcuts Portal 的 enable/status/disable 已实际运行成功。
- PipeWire 虚拟麦克风真实 ASR 已成功完成，包含中文转写、润色和历史持久化。
- 空麦克风/ASR 路径安全返回 `emptyTranscript`，不崩溃。
- `dictate --tty --json` 的错误结果已经输出为 stdout JSON，非 JSON TTY 保持安静。
- package 244 已构建并通过解包、生命周期、TTY、Bash/tmux、依赖和元数据检查。

冻结事实只说明当前实现和已执行证据；它不等于所有桌面环境都已兼容。后续状态必须使用 `Present+Tested / Present+Untested / Partial / Missing / Blocked / Deferred / Retired`，旧 PR 观察必须与当前源码证据分开记录。

## 2. P0：先处理会伤害用户数据、隐私或阻塞运行的可靠性问题

### 2.1 外部应用插入安全与结果一致性

**已有源码位置**：`linux/host/src/fcitx5.rs` (`Fcitx5InsertionSession`, `CaptureDictationTarget`, `CommitDictationTarget`)；`linux/fcitx5-plugin/openless.cpp`（dictationTargets/selectionTargets）；本地可能另有 `native_insertion.rs`。

- 目标必须绑定稳定的 session/ticket 和对应输入上下文，不得在 ASR 结束时重新选择**当前**焦点应用以替代原目标。
- 目标已销毁、切换会话、密码上下文、屏幕锁定、进程退出：明确拒绝危险插入，可回退为复制或 stdout，但不得误写其他应用。
- 定义 `Inserted`、`CopiedFallback`、`NotInserted`、`OutcomeUnknown`，必要时附原因。**D-Bus 超时或连接中断不等于目标绝对没插入**，`OutcomeUnknown` 不得自动重试提交/粘贴以免重复文本。
- 选区替换前复核 ticket、目标、焦点（若要求）、选区内容及 surrounding 快照；失败应提示并保留可恢复文本，不得静默误改。
- 处理字符串 Unicode 字符位移、组合字符、中文、Emoji、UTF-8/UTF-16/码点偏移差异；涉及删除/替换时必须按目标 API 的单位转换，不凭字节长度进行编辑。

**验收**：ASR 阶段主动切换到其他窗口、目标应用关闭、Fcitx5 重启、D-Bus 故障、重复 stop/cancel、输入前焦点丢失；所有情况不得插入错误窗口或重复插入。

### 2.2 剪贴板的安全回退（不是 iced 内部剪贴板）

**源码位置**：`linux/fcitx5-plugin/openless.cpp` 的 `copySelectionFromClient()`、`readSelectionText()`，`linux/host/src/selection.rs` 和本地回退模块。

- 优先用与**同一目标上下文**绑定的 surrounding/selection 或无障碍可编辑文本接口。
- 通过转发复制快捷键取选区只能是**显式允许的最后回退**；无法仅凭剪贴板内容变化认定读取到本次选区；应设置目标/时间/数据类型检查，并提供失败状态。
- 不承诺完整恢复用户已有剪贴板，尤其当其包含图片、HTML、文件列表或 Wayland ownership 不可恢复时。不可逆时不要伪称已恢复。
- TTY/终端不触发 Ctrl+C；不猜测所有终端的复制快捷键，更不能影响当前 shell 的 Ctrl+C/SIGINT 语义。
- 不为了这项任务新增一个完整的 Wayland clipboard manager；现有稳妥路径先做好。

**验收**：纯文本/图片/文件剪贴板、无选区、旧剪贴板内容不变、并发复制、GNOME/KDE Wayland 和 X11、焦点切换，确保不伪报成功。

### 2.3 敏感文档与光标上下文门禁

**源码位置**：`linux/host/src/host_context.rs`；`linux/fcitx5-plugin/openless.cpp` 的 `surroundingTextFor()`；`LinuxEditObservationAdapter`。

- 当前 PR 快照 Rust 的程序名过滤发生在 `reader.read()` 之后。Fcitx5 插件虽已检查 Password capability，但尚需在**读取敏感上下文之前**应用程序级/字段级策略，避免未经授权将文本带入进程内存。
- 优先用 input context 的 `Password`/`Sensitive`（如果对应 Fcitx5 版本提供）等真实标志；程序名称黑名单只作附加防护，不是安全证明。没有可靠信号则限制采集，避免依赖子串匹配作为唯一防线。
- 观察器必须绑定同一个目标及文档版本；窗口切换或 ticket 失效则停止，不继续采样另一个应用。`disarm()` 应真正停止后续采样及过期发布。
- 日志里只记状态、错误码、长度和经过脱敏的应用标识，不记 surrounding/剪贴板内容、录音样本、token。

**验收**：密码字段、浏览器登录字段、终端、焦点切换、观察任务取消，不泄露采样内容；测试应证明敏感场景下 `reader.read()` 未被调用。

### 2.4 IPC/单实例及可发布的旧 HTTP 风险控制

- 检查本地已有 CLI Unix Socket：Socket 所在目录私有化、Socket mode 0600、对等 UID（`SO_PEERCRED`）检验、命令类型白名单、限流/长度限制、请求 ID、超时、取消语义。Socket 权限与鉴别互为补充；同 UID 的恶意代码仍在同一用户信任边界内。
- 多实例不能争用同一数据目录；检查异常退出、陈旧 socket 回收时的竞态，不删除其他活跃服务的 socket。
- 旧 PR 快照的 `linux/web/src/main.rs` 使用无鉴权 localhost HTTP `/api/invoke`、`/api/events`、CORS `*`，并按客户端 `Content-Length` 直接分配内存。**若仍可发布/运行，必须立即关闭敏感 API 或做最低安全阻断、大小/连接限制**；不要为了被弃用的 Qt 桥继续开发通用 HTTP 平台。

**验收**：不同用户访问拒绝、超长帧拒绝、恶意客户端断连、并发双启、崩溃后的重启、重复命令、没有 GUI 时正常运行。

## 3. P1：Linux 音频、输入法与会话恢复

### 3.1 CPAL/PipeWire 设备与录音状态机

**源码位置（当前实现需以 W0 标注行号）**：`openless-all/linux/host/src/audio.rs`、`audio_mute.rs`、`audio_cue.rs`、`capabilities.rs`、`terminal_vad.rs`，以及 `openless-all/linux/web/src/main.rs` / `system.rs` 的设备监控。

- **不要重复升级 CPAL**：当前 Host 已使用 `cpal = 0.18.2`，显式启用 `pipewire` 和 `pulseaudio`。不要据此宣称 ALSA-only 已实现；ALSA 路径必须以当前 Cargo feature、实际枚举结果和实机证据为准。
- #1446 快照仅用 `/dev/snd` inotify 检测设备变化，无法覆盖蓝牙音频、虚拟 PipeWire 节点、默认音频源变更、PipeWire/WirePlumber 重启。引入 PipeWire registry/metadata 监听或 Pulse 兼容层订阅，保留 `/dev/snd` 和低频轮询作为兜底；避免新增常驻高频扫描。
- 不使用 `cpal:{index}:{name}` 作为持久化设备唯一身份；优先使用 HostId/设备原生 ID，设备被替换或跨后端时明确失效并回到「系统默认」，防止同名设备选错。
- 列表过滤基于已识别的 monitor/source 属性，不能以 `channels > 2` 断定不是麦克风；支持多通道 USB 接口并在录音链路中正确下混。
- 采集流断开要自动停止，并准确向 Core 报告 `RecordingEvent::Fatal` / 相应故障；在会话未明确终止前不要静默切换到另一麦克风继续录制。
- 遵守「先真正打开麦克风，再给用户开始提示」和「先停止采集，再播放结束提示」以防提示音被录进去；不要因提示音或网络握手丢失第一秒语音。
- 既有录音归档写失败不能只记日志后让上层以为保存成功；按录音类型区分必需归档与可选调试归档，并走 Core 故障/降级策略。
- 系统输出静音 guard 要在 sink/default 变化和异常停止后恢复**对应原始设备**，不能盲目把后来切换的默认输出改成旧状态。

**验收**：内置麦、USB 多通道、蓝牙耳机切入切出、虚拟麦、显示器音频 monitor、默认设备切换、PipeWire 重启、权限拒绝、磁盘写满、快速开始/取消、首次词不丢。

### 3.2 Fcitx5 插件/监听恢复

**源码位置**：`linux/host/src/hotkeys.rs`、`fcitx5.rs`、`linux/web/src/hotkeys.rs`、`linux/fcitx5-plugin/openless.cpp`。

- #1446 快照中热键监听收到 D-Bus 处理错误后退出，而上层 `spawn_headless` 也退出；需要为连接丢失/NameOwnerChanged/插件重启建立明确生命周期：`Disconnected → Reconnecting → Ready`。
- 重连后幂等恢复热键配置，不重复监听/重放旧按键，也不把一次长按拆成两次会话。
- 插件版本不匹配、未安装、后台服务不存在要可探测；状态检查不能自动激活用户未使用的 Fcitx5。
- 插件安装/更新时，不自动切换系统默认输入法、不覆盖用户已有非 OpenLess 配置；需要升级并重启服务时遵循明确告知与安全触发。

**验收**：`fcitx5 -r`、D-Bus 重连、插件安装/卸载、X11/Wayland、按下未松开时掉线、会话退出清理。

### 3.3 系统会话与权限变化

- 接入 `org.freedesktop.login1`：会话锁定/解锁、`PrepareForSleep`、active session 状态；按实际 logind 信号与会话对象语义实现，不能假设单一信号对所有桌面一致。
- 锁屏、睡眠、用户切换时停止/取消麦克风捕获，失效输入上下文票据，并清理或暂停敏感后续动作；恢复后重新检测设备和 D-Bus 所有者，而不是盲目延续旧会话。
- 遇到 systemd user bus 不存在（TTY/非 systemd 环境）时可返回 `Unavailable`，不能使 CLI 普通功能全部崩溃。
- Secret Service/钱包仍须显式解锁，状态探测不应弹框、自动解密或触发迁移。

**验收**：锁屏/解锁、睡眠/唤醒、切换用户、无 DBus、远程 SSH、密码库未解锁。

### 3.4 能力探测与错误语义

- 统一 Linux 独立能力状态：`Ready / Unsupported / NotInstalled / PermissionRequired / PermissionDenied / Disconnected / Reconnecting / Degraded`；每种状态附可选原因、后端名称、无敏感信息的诊断。
- #1446 的 `supports_overlay` 静态按 X11/Wayland 赋值，不能代表真实合成器支持。该能力属于 iced 窗口集成；Host **只报告可测到的协议可用性**，不负责实现 UI 悬浮窗。
- `supports_ime_input` 不能仅等于 Fcitx5 存在。要区分 `fcitx5-native / ibus-native / at-spi / clipboard-only / stdout-only` 实际可用通道。
- 诊断命令只读、低副作用，默认不访问敏感文档、录音、密码库内容。

**验收**：无桌面、GNOME IBus、KDE Fcitx5、没有麦克风、权限拒绝，均有准确提示、不能出现虚假成功。

## 4. P2：补齐可选的 Linux 系统 API（条件触发，不盲目加依赖）

### 4.1 IBus

- 当 Fcitx5 之外的用户需求明确时，实现 IBus Engine 集成方案，核实 `CommitText`、`SetSurroundingText`、`FocusIn/Out` 等接口与 Engine 激活机制；**不能向任意 IBus D-Bus 进程发一条 `CommitText` 就宣称可向目标应用输入**。
- 如果必须成为用户当前输入引擎才能工作，就把「安装/启用独立 IBus engine」作为可选方案，并先在 GNOME IBus 上完成最小闭环。不能强行切换用户输入法。
- 不允许因为 IBus 未实现导致 OpenLess 无法在 GNOME 安装、启动、录音、输出到 stdout。若 rpm/deb 当前 `Depends: fcitx5` 属强制依赖，应审视是否改为推荐依赖/可选特性。

### 4.2 AT-SPI 文本访问

- 仅作为当前真实目标可访问时的回退路径，按 `EditableText`/焦点/角色/只读/敏感状态判定。
- 严禁无目标身份地向无障碍树中寻找“任意可编辑组件”；无障碍 API 与 Fcitx5 目标身份需做一致性校验。
- 对不支持的应用明确返回 `Unsupported`，禁止强制改写其他控件。

### 4.3 Portal/桌面环境

- XDG Desktop Portal 用于 FileChooser、GlobalShortcuts、Notification 等**确有 Host 需求**的能力；GUI 按钮、窗口生命周期、渲染能力不在本项目。
- GlobalShortcuts Portal 要处理授权撤销、会话重建和桌面不支持；保留 Fcitx5/X11 可用路径，不添加不可移植的全局低层键盘钩子。
- `xdg-desktop-portal` 不存在时，文件选择可按用户设置回退 `kdialog`/`zenity`，或者让 CLI 接收显式文件路径；不要因对话框失败阻塞纯 CLI 操作。
- 可选系统通知可通过 Portal/通知 D-Bus，必须尊重 TTY、DND、无桌面状态，不把通知当录音流程必要条件。
- 应用识别使用 XDG Desktop Entry `StartupWMClass`、Desktop ID、Flatpak/Snap 标识，避免依赖进程显示名的脆弱匹配；但不为此引入整套新桌面框架。

## 5. P1：CLI / TTY / SSH（现有能力优先修复，不重复开发）

**据本地 Agent 清单，待核实已实现的命令：**

```bash
openless ctl dictate
openless ctl dictate --tty
openless ctl dictate --json
openless ctl toggle
openless ctl start
openless ctl stop
openless ctl cancel
openless ctl mics --json
openless ctl mic default
```

- `--tty` 不得注册全局快捷键、不注入终端输入、不覆盖正在执行的 shell 命令；使用明确的 CLI 启动方式及**提示音 + 长时间静默自动停止**。
- 录音提示音不能混入录音；如果声音输出不可用，应有明确定义的错误或静默策略，而不是伪报已提示。不要擅自追加用户已经拒绝的常驻 TTY 状态栏。
- `--json` 保证 stdout 仅完整机器可解析 JSON；提示/日志/音效状态送 stderr 或其他指定通道。错误要有非零退出码和可辨认的错误类型。
- SSH / tty 无 `DISPLAY`、`WAYLAND_DISPLAY`、`XDG_RUNTIME_DIR` 或远端没有麦克风时，不应尝试 GUI 能力，也不能假装访问到了本地客户端的麦克风。已经存在的远程语音输入保持原实现，不重复开发。
- `SIGINT`/`SIGTERM`、意外断线、重复 stop/cancel、超时都要释放音频流、锁和 socket；避免污染历史记录、留下音频文件句柄。
- 覆盖 Bash、Zsh、Fish、tmux、Neovim、纯 tty 和 SSH；CLI 不要把 shell integration 当强制依赖。

## 6. 与 iced 前端团队的唯一交界：接口契约（我们只写后端）

**建议提供** `docs/linux/backend-api-contract.md`：

- 输入：用户动作（开始/停止/取消录音、设置更新、设备选择、权限提示）。
- 输出：版本化 DTO / 命令结果、`dictation:state`、设备事件、热键状态、后端诊断；所有事件定义 ID、会话 ID、顺序、错误码、重连语义。
- 权限与能力：界面只依赖 `get_capabilities`/诊断 DTO 判断支持状态，不硬编码桌面环境或猜测依赖是否安装。
- 进程模型：明确 Backend 是进程内 Rust API、Unix socket，还是由最终宿主包装；**不要强行规定必须保留旧 HTTP/SSE**。若 iced 团队未选定传输，仅固定核心 trait/DTO 和测试桩。
- 事件一致性：广播可能丢帧，客户端重新连接后应能读取完整当前状态快照，而不只能靠历史事件推导。
- 测试方式：提供 headless Rust 测试/小型 CLI harness，前端未合入也能端到端验证。

**不做的事：** 不替 iced 团队处理 GUI 窗口句柄、渲染线程、控件焦点或前端 clipboard 命令；需跨越窗口所有权的能力写明必需的宿主参数，等待对方适配。

## 7. 执行节奏与 PR 拆分

| 阶段 | 可独立交付的工作包 | 前置条件 | 完成标准 |
|---|---|---|---|
| W0 | 本地代码盘点 + 接口契约 | 无 | 文件/调用链/已有功能真实状态表 |
| W1 | 插入票据、选区与隐私、剪贴板回退 | W0 | 无误插入、无重放、敏感文本不采集 |
| W2 | PipeWire 事件、设备身份、故障上报 | W0 | 热插拔、服务重启、错误清晰 |
| W3 | Fcitx5 重连、logind 生命周期 | W1/W2 | 恢复会话不中断正常系统操作 |
| W4 | CLI/TTY 稳定性与安全 socket | W0 | Headless 完整闭环、异常可靠退出 |
| W5 | Portal/AT-SPI/IBus 可选兼容 | W1~W4 | 逐个能力有真实环境验收 |
| W6 | Linux Host DTO/契约与 CI | 可并行 | 无 iced UI 也能稳定测试 |

推荐 PR 小规模提交：一个工作包一个 PR/提交序列；不可用未经测试的跨平台平台重构代替修 bug。维护现有 Core 接口，必要修改仅新增非破坏性的 trait/DTO，不改 Windows/macOS 实现。

## 8. 必须通过的验证矩阵

| 环境 | 关键检验 |
|---|---|
| KDE Wayland + Fcitx5 | 真实中文听写/选区、热键恢复、剪贴板安全回退 |
| GNOME Wayland + IBus | 安装启动不依赖 Fcitx5；Host 能力准确探测；IBus 若实现则闭环 |
| Sway / Hyprland | 缺少某 Portal/IME 时稳定降级；不伪称成功 |
| X11（XFCE/KDE） | Fcitx5/剪贴板/回退目标一致性 |
| PipeWire + WirePlumber | 热插拔、蓝牙、默认源切换、服务重启 |
| PulseAudio / ALSA | 无 PipeWire 时可录音或明确拒绝 |
| 纯 tty / SSH | 无 GUI 依赖；静默停止；stdout/JSON 正确；SIGINT 清理 |
| 多用户、多实例 | 私有 socket/数据目录、无跨 UID 控制、无竞态 |
| 资源受限/故障注入 | 无设备/磁盘满/权限拒绝/超时/断网/输入法中断 |

所有未真实执行的测试必须标注 `Not Run`，不能写“兼容”或“通过”。

## 9. 禁止 Agent 自行扩大的范围

1. 不升级/重写 iced，也不为了适配 iced 在 Rust Host 中自行创建 GUI 事件循环。
2. 不把 Linux 平台能力抽取扩展到 Windows/macOS；这两平台由其他人负责。
3. 不以 `uinput`、安装守护程序、提升权限规避 Wayland/桌面权限模型。
4. 不主动修改用户默认输入法、不重启不相关系统服务、不触碰用户既有凭据。
5. 不为 Qt/React 即将淘汰的传输层添加新产品功能。
6. 不大规模添加 crate；新依赖要列出最低版本、license、二进制体积和系统动态库依赖。
7. 不替换尚未确认为过时的本地实现；不重置、推送、合并用户分支，除非获得独立明确指令。
8. 不将“预计能运行”写成实测通过。

## 10. 给 Agent 的启动指令（复制即用）

> 当前任务**只做 OpenLess Linux 后端**。Windows、macOS、iced 前端及其窗口/控件/渲染/内部剪贴板全部由其他人负责，不得修改。iced 已通过评估，不需要再次选型或验证框架。先对照本地工作树、GitHub #1446 与本地 Agent 清单，核实已经实现的 CLI/Portal/AT-SPI/输入法/音频能力。不要在将被删除的 Qt/React HTTP 宿主上继续加功能；如果旧无鉴权 HTTP API 仍可能随发布包暴露，则做最小安全阻断。随后按 W1→W6 分工作包提高 Linux 的可靠性和兼容性，特别是输入目标绑定、剪贴板/隐私安全、PipeWire 设备热插拔、Fcitx5 监听重连、logind 锁屏睡眠、TTY/SSH 稳定性与 Host DTO 契约。每个改动必须说明源码证据、自动测试和实机验收结果，未验证标记 Not Run。先输出 W0 审查报告与按优先级排序的变更计划，再逐批实现。不得推送或合并，且不得破坏未提交修改。

## 11. 已核查的源码参考

- Linux PR #1446：<https://github.com/Open-Less/openless/pull/1446>（head: `d47443a26f98d4712b2b14bb784e28029a1c521c`）
- 平台抽取 PR #1495（已关闭、未合并）：<https://github.com/Open-Less/openless/pull/1495>
- Linux Host 音频与状态：`openless-all/linux/host/src/audio.rs`、`audio_mute.rs`、`audio_cue.rs`、`capabilities.rs`、`terminal_vad.rs`
- Linux Host 能力与上下文：`openless-all/linux/host/src/host_context.rs`、`settings.rs`、`backend.rs`
- Fcitx5 Rust 适配：`openless-all/linux/host/src/fcitx5.rs`、`hotkeys.rs`、`global_shortcuts.rs`
- Fcitx5 插件：`openless-all/linux/fcitx5-plugin/openless.cpp`
- 光标上下文/自动学词：`openless-all/linux/host/src/host_context.rs`
- Linux 单实例、HTTP 旧桥：`openless-all/linux/web/src/host.rs`、`main.rs`
- Shared Core Host 接口：`openless-all/app/crates/openless-core/src/domains.rs`

> 重要：这些是当时 GitHub PR 的检查位置，不代表本地当前分支拥有完全相同的文件布局。Agent 必须先检查 HEAD 与文件现状。

---

## 12. 具体要补的 Linux API 清单（2026-11-29 补充；本节是 Agent 的逐项实现/验收清单）

> **阅读方式：** 下表的“当前状态”基于用户提供的本地 Agent 能力清单及 #1446 公开快照，尚未直接查看 Agent 本地未推送代码。`已有→增强` 表示禁止重写现有接口；`未完整` 表示优先读源码核实；`可选` 表示实际功能需要时才引入。这里的 D-Bus、Linux 接口名称是系统实际接口；下文 `LinuxHost` 的 Rust 名称是**建议增加的项目内部抽象**，不是宣称项目已存在这些函数。

### 12.1 操作系统级接口：真正值得在等待 iced 前端期间补齐的项目

> **状态语义：** 本表中已经存在的 Linux 协议、CLI 或 Rust 函数必须填写真实路径和证据；表中以 `capture_*`、`watch_*`、`begin_*` 等形式出现的名称，若当前源码不存在，只能标记为 `Proposed`，不能当作已暴露 API。建议在 `docs/linux/api-gap-matrix.md` 中分列 `Observed API`、`External Linux API`、`Proposed Host abstraction`。

| 序号 | 优先级 | 具体系统 API / 事件 | 本地清单状态 | Agent 要交付的行为与通过条件 |
|---|---|---|---|---|
| S01 | P1 | **IBus Engine**：`org.freedesktop.IBus.Engine` 的 `FocusIn`/`FocusOut`、`SetSurroundingText`、`CommitText`（依 Engine/输入上下文的实际方向实现）；必要时安装注册 Engine | 有 `scripts/linux-ibus-plugin/`，但生产闭环未完整 | GNOME IBus 上通过合法 Engine 上下文捕获目标并提交中文；不可以随意向 ibus-daemon 发送 `CommitText` 就称已支持；不得替换用户默认输入法 |
| S02 | P0 | **PipeWire**：Registry `global`/`global_remove` 事件、Node 属性、Metadata `default.audio.source` / `default.configured.audio.source` 变化；需要时监听 WirePlumber/兼容 PulseAudio 事件 | CPAL 录音已有，设备生命周期未完整 | 蓝牙、虚拟麦、默认输入改变或 PipeWire 重启后，重新枚举并发布设备状态；正在进行的会话明确中断，不偷偷改用另一支麦克风 |
| S03 | P0 | **Fcitx5 + session D-Bus**：`org.freedesktop.DBus.NameOwnerChanged`、插件的目标票据/提交结果、D-Bus disconnect/reconnect | 插件和热键已有，缺少完整自动恢复 | Fcitx5 重启/插件升级后自动重新握手和订阅；区分提交失败与结果未知，禁止重复插入 |
| S04 | P1 | **systemd-logind**：`org.freedesktop.login1.Manager.PrepareForSleep`；真实 Session 对象的 `Lock`/`Unlock`、`Active` 等属性/会话切换事件；按实际桌面锁屏信号补充 | 未完整 | 锁屏、用户切换、睡眠前停止麦克风并令输入票据失效；恢复后重新探测；不把 logind 的 Lock/Unlock 当所有桌面可靠锁屏通知 |
| S05 | P1 | **AT-SPI**：`org.a11y.atspi.Accessible`、`Text`、`EditableText`；如 `GetState`、`GetRole`、选区读取、`InsertText`、`DeleteText`/`SetTextContents` | 已有可选路径，需核查完整程度 | 无 Fcitx5 目标时，仅对已确认的当前可编辑控件操作；校验焦点、密码属性、文本偏移、目标一致性；全字段写入必须有快照与回滚判定 |
| S06 | P1 | **Portal GlobalShortcuts**：`CreateSession`、`BindShortcuts`、`Activated`、`Deactivated`、`ShortcutsChanged`、Session `Closed` | 本地已实现且授权实测通过 | **不重新开发**；只补授权撤销、Portal 后端重启、Session Closed 的状态恢复与重新授权引导 |
| S07 | P1 | **Unix Domain Socket**：`AF_UNIX`、`SO_PEERCRED`、0600 socket、0700 runtime 目录、限长帧、请求 ID、超时 | 本地已实现多 UID 隔离；细节再审计 | **不重写**；验证 UID 认证、崩溃重启、重复 start/stop、安全退出和陈旧 socket 回收；避免复活旧 HTTP 桥 |
| S08 | P2 | **Wayland Clipboard**：标准 `wl_data_device_manager` 和 `wl_data_device`（需有效 seat/focus/serial）；可选 primary selection 协议；不要误把 `ext-data-control` 当标准可用 | 现有 `wl-copy` / `wl-paste` 回退 | **暂不开发完整 manager**；若确有失败场景，先判断是无焦点权限、selection ownership 还是外部命令问题；不得为了绕过合成器限制乱引入特权服务 |
| S09 | P2 | **XDG Desktop Portal FileChooser**：`org.freedesktop.portal.FileChooser.OpenFile`、`SaveFile` | 本地 `portal_picker.rs` 已有 | **不重做**；仅检查 cancel/timeout、沙盒返回 URI 与文件权限；保证 headless CLI 使用路径参数即可运行 |
| S10 | P2 | **通知/外部链接**：`org.freedesktop.portal.Notification.AddNotification`/`RemoveNotification`；`org.freedesktop.portal.OpenURI.OpenURI` | 需确认是否有实际后台需要 | 按真实需求可选，不能成为录音/TTY 成功路径的强依赖；外部 URL 必须校验方案，不能执行 shell 拼接命令 |
| S11 | P2 | **XDG 应用身份**：Desktop Entry ID、`StartupWMClass`、Flatpak application ID、Snap 名称；X11 `_NET_ACTIVE_WINDOW` / `_NET_WM_PID` | 当前应用识别已有，多来源统一不足 | 新增可验证的 `ApplicationIdentity`，不得靠任意名称子串推断敏感字段或直接改写目标；Wayland 没有通用的全局活动窗口 API |
| S12 | P2 | **Secret Service**：`org.freedesktop.Secret.Service` 的安全读取/显式解锁（通过现有 keyring/secret-service 包） | 本地已有 wallet status/unlock 和凭据读写 | **不重做**；只补 locked/unavailable/denied 状态区别和凭据错误恢复；不可自动弹解锁框或泄露密钥 |

**具体依赖建议：** DBus/Portal 优先沿用当前依赖树中的 `dbus` 及已有适配；只有确认无法实现时才评估 `zbus` / `ashpd`，不得无理由并存两套 D-Bus 栈。PipeWire 事件优先比较 `pipewire` Rust bindings 与已有 PulseAudio 事件路径的系统依赖/打包复杂度；AT-SPI 优先沿用现有适配，只有缺失时再评估 `atspi` / `atspi-client` 等实现；UDS 用 Rust 标准库 + 必需的 Linux socket API；X11 复用现有 XGrabKey/窗口代码。**这些是候选技术，不是要求全部新增依赖。**

官方协议参考：

- IBus Engine：<https://ibus.github.io/docs/ibus-1.5/IBusEngine.html>，源码 <https://github.com/ibus/ibus/blob/main/src/ibusengine.c>
- PipeWire Registry：<https://pipewire.pages.freedesktop.org/pipewire-rs/pipewire/registry/index.html>，Metadata：<https://pvir.pages.freedesktop.org/pipewire/page_module_metadata.html>
- logind：<https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.login1.html>
- AT-SPI EditableText：<https://ubuntu.com/desktop/docs/en/24.04/reference/accessibility/dbus/org.a11y.atspi.EditableText/>
- GlobalShortcuts：<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html>
- FileChooser：<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html>
- Notification：<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Notification.html>
- Linux UDS 凭据：<https://man7.org/linux/man-pages/man7/unix.7.html>

### 12.2 OpenLess 自身尚需在 Linux 补齐的 Host / Core 功能 API

这些不是新的 Linux 内核/桌面协议，而是**Windows/macOS 或共享 Core 已有、Linux Host 没有完整接通的产品功能**，最初的 Agent 清单明确提到了。它们不归 iced 页面开发者，但要避免把 UI 操作搬进后端。下列方法名（除已核实的通用命令外）仅是**建议的逻辑接口/任务分类**；实际名称必须以 Core 和现有 IPC contract 为准。

| 序号 | 优先级 | 需要实现/接通的 Linux Host API | 验收条件 |
|---|---|---|---|
| B01 | P1 | **IBus 等价 Host 通道**：`capture_target`、`commit_text`、`read_selection`、`read_surrounding`、`watch_ownership` | GNOME+IBus 真正完成中文听写、选区及焦点安全；明确要求启用可选 Engine；不假装能注入任意应用 |
| B02 | P1 | **完整字段 Voice Edit**：`capture_editable_target`、`read_full_field`、`begin_edit_transaction`、`replace_if_unchanged`、`revert_if_owned` | 不止 selection-only；原文已变化/目标不一致/不可编辑/密码字段必须拒绝，不覆盖其他用户输入 |
| B03 | P1 | **录音与运行态事件**：`watch_microphones`、`watch_default_source`、`device_removed`、`recording_fault`、`session_suspended`、`session_resumed` | 无 GUI 也能订阅稳定事件；事件带 generation/session ID；断线后能读取状态快照 |
| B04 | P1 | **输入结果语义**：`capture_text_target`、`commit_target`、`get_insert_outcome`、`cancel_target` | 返回 `Inserted` / `NotInserted` / `CopiedFallback` / `OutcomeUnknown`，不自动重试未知结果 |
| B05 | P2 | **新版 Ask Host**：会话 create/update/cancel/snapshot、受授权的 `window_context` / `browser_tab_context`、`add_attachment`、`history` | 复用共享 Core；权限逐能力/逐请求；截图/浏览器集成可能需要用户许可或外部合作接口，不能伪造已有能力；无需写 Ask 的 iced UI |
| B06 | P2 | **本地 ASR Host**：`list_local_asr_models`、`download/install/verify_model`、`prepare_runtime`、`transcribe_local`、`unload_runtime`、失败回退状态 | 复用 Core 现有 Foundry/Sherpa 接口；实际核实 Linux 平台二进制支持、动态库依赖与内存；不可把安装完成写成加载成功 |
| B07 | P2 | **应用路由**：`resolve_application_identity`、`get_app_categories`、`watch_foreground_identity`、`resolve_style_route` | Flatpak/Snap/桌面 ID 统一，窗口更换后不把旧目标身份误用于新应用 |
| B08 | P3 | **Voice Activation**：`start/stop_voice_activation`、`get_voice_activation_state`、唤醒短语/结束短语、锁屏/睡眠策略 | 用户明确启用才常驻监听；资源消耗与隐私告知；锁屏不启动危险动作；不能返回成功 no-op |
| B09 | P3 | **可选附件与截图**：Portal ScreenCast/Screenshot、文件选择/存储、浏览器上下文权限 | 先核实产品要求与 Portal 用户确认模型；不开发 GUI，不进行无授权后台截图 |

**API 重要取舍：** B01/B02 和 S01/S05 互相依赖；可以先为 Voice Edit 做数据契约/仿真测试，再在有实际目标 API 时逐个开放。B05/B06/B08 是功能对齐项目，不应阻塞 P0/P1 的语音听写可靠性修复。如果团队暂时不计划在 Linux 上发布这些功能，应标记 `Deferred`，不能写成已实现。

### 12.3 明确**已经有**的 API：只查缺陷，不要新增同功能替身

原 Agent 清单称本地已经实现以下能力，Agent 应根据当前工作树逐个做 `Present + Tested` 或 `Present + Untested` 记录：

- `openless ctl dictate/start/stop/cancel/toggle`、`--tty`、`--json`，静默自动停止；不能另起一个 TTY 语音输入工具。
- `list_microphone_devices`、`start_microphone_level_monitor`、`stop_microphone_level_monitor`；只加设备变更/失效/恢复事件。
- Fcitx5 文本提交；AT-SPI 可选文本访问；`wl-copy`/`xclip` 复制回退；只补安全性与缺失目标类型。
- `get_linux_global_shortcuts_status`、`enable_linux_global_shortcuts`、`disable_linux_global_shortcuts`、X11 XGrabKey、Fcitx5 热键；只补重新授权、重连和状态。
- `pick_directory`、`pick_style_pack_zip`、`export_audio_recording`、`open_external_url`；已有 Portal→kdialog→zenity 路线，禁止重做。
- `keyring_state`、`unlock_keyring`、`read_credential`、`set_credential`；禁止新增不必要的自建明文密钥库。
- `openless ctl daemon start/stop/status`、私有 Unix socket、UID 隔离和锁文件；只做异常/竞态测试。

### 12.4 可交给 Agent 的精确执行次序

1. **盘点**：为 S01–S12、B01–B09 逐项标记 `已实现并通过测试 / 已实现未验证 / 部分实现 / 未实现 / Deferred`，注明 `path:line`、实际 API 名称和适用桌面。
2. **第一批 Linux API（建议优先）**：S01 IBus、S02 PipeWire 事件、S03 Fcitx5 owner/reconnect、S04 logind，外加 S07 IPC 安全复核；完成各自 headless 测试。
3. **第二批可靠写入**：S05 AT-SPI、B02 完整字段 Voice Edit 和 B04 OutcomeUnknown 语义；必须先解决目标绑定/隐私问题，不能为了功能覆盖放宽安全检查。
4. **第三批能力对齐**：B05 新版 Ask Host、B06 本地 ASR、B07 应用身份；每项有独立 feature gate，不影响基础听写构建。
5. **最后按产品需求**：B08 Voice Activation、B09 截图附件；S08 原生 Wayland 剪贴板仅在有可复现真实需求时做。
6. **交付**：`docs/linux/api-gap-matrix.md`（每条对应当前文件、API 名、依赖、权限、实测环境、失败回退、状态）和可独立运行的 `cargo test`/CLI 验收脚本。前端团队只拿契约，不需要等 iced 合入才能验证 Linux Host。

> **禁止误读：** “引入新的 Linux API”不等于无条件“增加 Rust crate”。已经通过 CLI/原生协议解决的问题，不要因为看到了另一套库就重新实现。对 IBus 的支持必须遵循输入法激活/目标上下文机制；对 Wayland 的支持必须遵守合成器授予的能力边界。

---

## 13. 之前讨论过但 S01–S12 尚未逐条展开的 Linux 系统 API（全部保留）

> **重要**：下面是对第 12 章的补全，而不是推翻 S01–S12。`已提出` 不等于「本地没有」；Agent 必须按第 1 章审计。优先级用于排期，**P2、P3 同样在本计划范围内**。`条件实现` 指满足列出的真实环境需求后再实现，不是从任务清单删除。
>
> 本节涉及 Wayland、TTY、shell、输入模拟等接口必须遵守系统授权和当前输入目标的实际权限。不能通过安装依赖来绕过 compositor 的限制。

| ID | 等级 / 决策 | 具体 API / 协议 / 工具 | 需做的 Linux Host 工作 | 验收与限制 |
|---|---|---|---|---|
| S13 | P2 / 评估并条件实现 | **RemoteDesktop Portal** `org.freedesktop.portal.RemoteDesktop`：`CreateSession`、`SelectDevices`、`Start`、`ConnectToEIS`；`libei` / Rust `reis` | 仅在有用户授权的远程控制/兼容回退场景建独立 adapter；维护 session、permission 和退出销毁 | **不能代替输入法提交任意中文文本**；需要 Portal 后端支持及用户授权；不能用于偷偷注入终端、密码框；已存在的 OpenLess 远程语音输入不重做 |
| S14 | P2 / 能力探测 | Wayland **`zwp_text_input_v3`**、**`zwp_input_method_v2`**、`zwp_virtual_keyboard_v1` | 梳理客户端与输入法服务的角色；普通应用不可直接充当已授权输入法；作为 Fcitx/IBus 接口原理及可选协作参考 | `text-input-v3` 主要供应用与 compositor 协作；`input-method-v2` 需要 compositor 接受的 IME；virtual keyboard 仅可用于合规按键操作，**不作为中文字符串插入主通道** |
| S15 | P2 / 按需增加 | **X11** `XGrabKey`/`XUngrabKey`，EWMH `_NET_ACTIVE_WINDOW`、`_NET_WM_PID`，X selection/PRIMARY | 保留 X11 热键、活动窗口和剪贴板路径；处理 NumLock/CapsLock 修饰符和快捷键冲突 | 真实 XFCE/KDE X11；权限与焦点切换；**XTest/uinput 不作为中文输入通道** |
| S16 | P2 / 复用已有，补准确率 | **合成器窗口识别**：Hyprland IPC `hyprctl`、Sway IPC `swaymsg`、KWin/GNOME Shell/Niri 提供的受支持接口；可选 `ext-foreign-toplevel-list-v1` | 把窗口 ID、app_id、desktop 文件和登录 session 关联到可信 `ApplicationIdentity`；能力不足返回 unknown | 不要求所有 Wayland 合成器开放全局活动窗口；不依赖无授权的任意窗口监控；不为 UI 开发 layer-shell |
| S17 | P2 / 只报能力 | **Wayland `xdg-shell`、layer-shell**（如 `zwlr_layer_shell_v1`） | Host 仅检测合成器所宣称的协议与环境可用性，形成诊断 DTO | GNOME 不支持 layer-shell 时诚实报告；窗口创建、浮层交互由 iced 团队实现，不在本任务范围 |
| S18 | P1 / 核查并增强 | **POSIX 终端控制**：`isatty`、`termios`、`tcgetpgrp`、`SIGINT`/`SIGTERM`/`SIGHUP`；Linux VT `VT_GETSTATE`、`KDGETMODE`（仅必要时） | TTY/PTY/SSH 模式识别，安全取消录音/会话并恢复终端模式；避免把输入写进活跃 shell | 默认仅显式 CLI 触发；不拦截原终端快捷键、不占命令行、不常驻 TUI/状态栏；不可把 stdout JSON 混入提示 |
| S19 | P2 / 可选用户显式配置 | **Bash Readline、Zsh ZLE、Fish `commandline`** | 为选择使用的用户提供 shell 可选命令/绑定或脚本；只在用户确认的 shell buffer 中处理结果 | Bash 不等于 Zsh/Fish，旧版 shell、不同 locale、远端 SSH 需分别测；**不能影响既有 shell 编辑/命令执行** |
| S20 | P2 / 条件实现 | **PTY / tmux / Neovim**：tmux socket/`send-keys`、Neovim RPC、Bracketed Paste `CSI ? 2004 h/l` | 只为用户明确选定的会话提供外部终端文本接入，绑定 session/pane/buffer，先核目标可写与用户授权 | 不向任意前台终端、远端 shell 自动注入；默认 stdout 或专用 buffer；括号粘贴模式由目标终端声明，不推测 |
| S21 | P2 / 排障时引入 | **剪贴板 Ownership**：标准 `wl_data_device_manager`、`wl_data_source`，`zwp_primary_selection_device_manager_v1`；可选 `zwlr_data_control`、`ext-data-control` | 调查 `wl-copy`/`wl-paste` 的 owner、session/focus/serial、时序和 MIME；必要时引入原生适配 | 遵守 compositor 权限；CLIPBOARD 和 PRIMARY 分开；不能无焦点读取任意应用、不能宣称完整保留图片/文件剪贴板；优先不重做已有后端 |
| S22 | P1 / 复用修复 | **录音音效与 VAD**：CPAL / PipeWire / PulseAudio / ALSA + 本地语音活动检测；输出 sink 控制 | 录音开始/停止提示音、静默阈值、尾音保护、短语音与环境噪声区分；真实采集失败时准确报错 | 在真实 TTY/SSH 设备测试提示音与静默结束；首字不能被初始化/握手吞掉，提示音不能被当识别内容；无声卡不伪报播放成功 |
| S23 | P1 / 现有守护进程核查 | **XDG 运行时/文件**：`XDG_RUNTIME_DIR`、`XDG_DATA_HOME`、`XDG_CONFIG_HOME`、`flock`/`fcntl`、`SO_PEERCRED`、文件权限、`inotify` | 目录分离、锁冲突处理、事件监测恢复、单实例与多 UID；不能从共享 `/tmp` 弱权限运行 | 0700 目录、0600 socket/敏感文件、路径归属/符号链接检查；数据持久化及原子写入；崩溃重启安全 |
| S24 | P2 / 条件 | **systemd --user / D-Bus activation**（若已有则复用），loginctl 与会话感知 | 有需求时支持守护进程按用户启动、状态检查、优雅 stop，不自动创建 root 系统守护程序 | 无 systemd 的发行版/TTY 能以 CLI 运行；不会因为 user bus 未启动就导致基本语音功能不可用 |
| S25 | P3 / 按 Ask 需要 | **XDG Portal Screenshot / ScreenCast**：`org.freedesktop.portal.Screenshot`、`ScreenCast` | 只提供经明确同意的附件/采集 Host 接口；ScreenCast 处理 Session 关闭与流失效 | 区分一次性截屏与持续采集，必须保留用户同意/撤销语义；禁止无提示的后台屏幕读取 |
| S26 | P3 / 按产品需要 | **Portal Background / Inhibit** | 仅在后台处理、受明确授权的前台交互或业务必须时评估；系统睡眠默认采取安全停止 | 不因为录音而私自长期阻止用户休眠；不能将 Portal 可用性误认为已获授权 |
| S27 | P2 / 必做打包核查 | **deb / rpm 依赖、插件分包与 XDG Desktop Entry** | GUI 主程序与 Fcitx5 addon 解耦；GNOME+IBus 用户不应被强制安装 Fcitx5 才能使用普通 ASR/CLI；检验动态链接与可选库 | 在 Debian/Ubuntu/Fedora 干净环境安装/卸载；不篡改默认输入法/用户数据；打包不依赖已淘汰 Qt 模块 |
| S28 | P2 / 安全增强 | **OpenURI/桌面启动**：Portal OpenURI 或符合系统约束的打开方式，desktop `Exec` 解析 | URL scheme 白名单、错误分类、权限/沙盒路径核查，拒绝 shell 拼接 | 不执行来源不明的 `.desktop` 命令；文件路径和 URL 不通过任意 shell 字符串解释 |

### 13.1 S13/S14 的特殊判断（不要产生错误实现）

1. **RemoteDesktop Portal 与 libei/reis**：它们提供经授权的设备事件注入通道，不保证有「发送 Unicode 文本到任意窗口」这种高层功能；Fcitx5/IBus 提交仍是中文听写的主路径。先审查是否真的需要 RemoteDesktop 回退，再决定引入依赖。
2. **Wayland 输入协议**：`text-input-v3` 和 `input-method-v2` 的参与方和权限完全不同。即使某 crate 能连接 Wayland socket，也不意味着普通 OpenLess 后台进程能凭空控制所有应用输入框。
3. **窗口/浮层**：Host 只输出支持能力、应用身份和目标句柄契约，不编写 iced/window 代码；不要将 `layer-shell` 的缺失当作 Linux 后端无法录音/调用 Core。

## 14. 之前提出的 Linux 业务/后端 API 补充（B10–B17）

> 以下名字代表**推荐的能力边界**，不是要求改变 Core 的既有 API 形状；Agent 必须先检索现有 trait、DTO、命令及测试，保留旧版兼容接口。

| ID | 等级 | 需保留/补齐的 Host API 家族 | 具体工作与验收 |
|---|---|---|---|
| B10 | P1 | **CLI/Daemon/TTY API**：`dictate`、`--tty`、`--json`、`toggle/start/stop/cancel`、`daemon start/stop/status`、`tui`（已有则检查） | 不改变 shell 命令行为；TTY 提示音 + 长静默自动停止；JSON stdout 纯净；SIGINT/SIGTERM/SIGHUP 无泄漏，`tui` 可选且不强制进入 |
| B11 | P1 | **Host Diagnostics / Capability API**：`get_linux_runtime_status`、`get_linux_global_shortcuts_status`、`get_hotkey_capability` 等已有方法 | 返回后端来源、权限、状态、错误码和恢复建议；探测只读不自动解锁、安装、重启或读取文本，支持前端未来 iced 接入 |
| B12 | P1 | **持久化与事件契约**：`get_settings_snapshot`、revision-aware patch、`runtime_snapshot`、`subscribe_events`、取消 token/会话代际 | 每个事件带 sequence/generation/sessionId；断线后可 snapshot reconcile；settings 更新避免整对象覆盖；历史/风格/凭据迁移不破坏数据 |
| B13 | P2 | **应用目标与选区 Voice Intent**：`get_selection_voice_intent_prompt`、`confirm_selection_voice_intent_prompt`、`get_selection_voice_preview`、`confirm/cancel/revert_selection_voice_preview` | 复用现有 Core 会话；对 ticket 失效、选区变化、undo 归属有确定错误；Unicode 正确，不能给当前不同窗口应用结果 |
| B14 | P2 | **Provider / Config / Style / History 接口覆盖**：channel CRUD、provider models、history、vocab、correction、style packs | 不重造业务 Core；核查 Linux Host 透传字段和错误完整性，覆盖字段级更新、云同步/凭据、历史和录音导出，命令/自动测试可验证 |
| B15 | P2 | **文件/系统操作 API**：`pick_directory`、`pick_style_pack_zip`、`pick_style_pack_zip_target`、`export_audio_recording`、`open_external_url` | 既有 Portal 优先、kdialog/zenity 备选；区分用户取消/拒绝/超时/失败；导出原子写入、检查 UUID 与历史归属；CLI 可传路径免 GUI |
| B16 | P3 | **凭据错误恢复 API**：`keyring_state`、`unlock_keyring`、`get/read/set_credentials`、`validate_provider_credentials` | 已有 Secret Service 只增强错误恢复；“钱包独立密码恢复”属于独立功能，须需求明确及安全设计，不为此引入明文密钥库 |
| B17 | P2 | **可配置 Shell/Editor Output Adapter**：`stdout/json`、用户明确选择的 Bash/Zsh/Fish/tmux/Neovim 目标 | 避免劫持原命令输入；先独立测试目标 identity/pane/buffer 和安全回退；没有目标就 stdout，远端没有麦克风要明确错误 |

### 14.1 已有命令及业务接口完整核查表（不要重写）

Agent 必须以原始清单为准在工作树查询下列真实命令/API；不存在或名称变化则用 `实际路径/接口名` 说明，不盲目新建同名包装：

- **CLI/录音**：`openless ctl dictate`、`dictate --tty`、`dictate --json`、`toggle`、`start`、`stop`、`cancel`；`mics --json`、`mic default`、`mic "<device>"`；`list_microphone_devices`、`record_channel_test`、`start_microphone_level_monitor`、`stop_microphone_level_monitor`。
- **全局热键**：`get_linux_global_shortcuts_status`、`enable_linux_global_shortcuts`、`disable_linux_global_shortcuts`、`get_hotkey_status`、`get_hotkey_capability`、`validate_shortcut_binding`、`set_dictation_hotkey`、`set_qa_hotkey`、`set_translation_hotkey`、`set_skip_auto_style_hotkey`、`set_switch_style_hotkey`、`set_open_app_hotkey`。
- **选区及文本**：`get_selection_voice_intent_prompt`、`confirm_selection_voice_intent_prompt`、`get_selection_voice_preview`、`confirm_selection_voice_preview`、`cancel_selection_voice_preview`、`revert_selection_voice_preview`、`copy_text_to_clipboard`、`debug_read_cursor_context`。
- **文件**：`pick_directory`、`pick_style_pack_zip`、`pick_style_pack_zip_target`、`export_audio_recording`、`open_external_url`。
- **凭据**：`openless ctl wallet status`、`wallet unlock`；`keyring_state`、`unlock_keyring`、`get_credentials`、`read_credential`、`set_credential`、`validate_provider_credentials`。
- **配置/风格/Provider**：`openless ctl config get/set/call`、`styles`、`style <id>`、`history`；`get_settings`、`get_settings_snapshot`、`list_channels`、`create_channel`、`delete_channel`、`set_channel_enabled`、`list_provider_descriptors`、`list_provider_models`、`list_history`、`clear_history`、`delete_history_entry`、`list_style_packs`、`save_style_pack`、`delete_style_pack`、`set_style_pack_enabled`、`set_active_style_pack`、`list_vocab`、`add_vocab`、`remove_vocab`、`list_correction_rules`、`add_correction_rule`、`remove_correction_rule`。
- **应用/生命周期**：`get_app_style_routing`、`get_input_app_icons`、`get_activity_app_icons`、`get_linux_runtime_status`、`restart_app`、`get_desktop_onboarding_state`、`set_desktop_onboarding_finished`；`openless ctl daemon start/stop/status`、`tui`。
- **旧 Ask**：`qa_start_voice`、`qa_cancel`、`qa_get_snapshot`、`qa_submit_text`、`qa_toggle_recording`，对照新版 `ask_*` 差异，旧功能在迁移期间不得无故回归。
- **远程语音输入**：原功能保留并做回归测试；**不再开发第二套远程输入通道**。

## 15. 之前讨论的源码问题：逐项保留，且区分迁移后是否需要执行

> 这是对第 2–4 章的逐项追溯。关联旧 PR 静态源码审查，**所有“确认”只限旧 PR SHA，实际修改前必须在 Agent 本地新工作树复现**。
>
> 源码审查依据：当前工作树优先；PR #1446 head `d47443a26f98d4712b2b14bb784e28029a1c521c` 仅用于追溯历史问题。所有旧 PR 结论必须在本地重新确认；当前已完成或已修复的 IPC、TTY、Portal、Wallet 和 ASR 事实以第 1.3 节及 W0 证据为准。

| 旧编号 | 旧源码问题/位置 | 新计划处理方式 | 理由与测试 |
|---|---|---|---|

> 本表中的“旧源码问题”只表示 PR #1446 的历史观察，不表示当前工作树仍存在。W0 必须增加“当前文件:行号、当前证据、当前状态”三列后再执行修复。
| P0-1 | PR #1446 的 `linux/web/src/main.rs` loopback HTTP `/api/invoke`/`/api/events` 缺少真实认证 | **先复核当前 `request_origin.rs`、HTTP 路由和发布入口；仅对仍暴露的入口做最小安全阻断** | 当前 CLI/Unix socket 已完成 UID/权限验证；不得把旧 PR 结论直接套到当前实现，也不得继续扩展旧 HTTP/SSE 桥 |
| P0-2 | HTTP 读取不限制 body/header/连接数，按 Content-Length 直接分配 | **安全最小阻断；随后移除** | 如果仍有入口，必须限制长度、连接/等待；旧桥退出后删除对应测试与依赖 |
| P0-3 | `qt/src/main.cpp` JS alert / `openless:` scheme MainWorld bridge 信任边界不清 | **在 Qt 仍发布时做最低安全隔离；Retired 后删除** | 不移植 Qt JavaScript 桥，不构建 iced 版网页特权桥 |
| P0-4 | 旧 `web/src/host.rs` `/tmp` fallback、socket 回收竞态、Qt 启动扫描 `/proc` 同名并 kill | **先核对当前 `host.rs`/`lifecycle.rs`；保留仍存在的通用问题，Qt 专属逻辑仅在 Retired 后删除** | UID/runtime dir、PID/starttime/lock ownership；不误杀正常 headless daemon |
| P0-5 | `host/src/host_context.rs` 敏感程序过滤发生在 `reader.read()` **之后**；Fcitx 插件有原文日志风险 | **必须修** | 敏感门禁读取前执行；日志不记录 surrounding/选区/用户语音文本 |
| P1-1 | `linux/web/src/main.rs` 只监听 `/dev/snd` inotify | **必须补事件** | PipeWire Registry/Metadata 或等效后端订阅+低频恢复，检测虚拟设备/蓝牙/daemon 重启 |
| P1-2 | `host/src/capabilities.rs` `cpal:{index}:{name}` 持久 ID、过滤 channels>2、按名称去重 | **必须修** | 后端级设备 ID、旧偏好迁移、多通道麦支持、同名设备区分 |
| P1-3 | `host/src/hotkeys.rs`、`web/src/hotkeys.rs` D-Bus 监听错误就退出 | **必须修** | NameOwnerChanged、代际状态和有界退避重连 |
| P1-4 | `host/src/fcitx5.rs` 任何 commit 失败都剪贴板 fallback | **必须修** | 区分 NotInserted/OutcomeUnknown，避免未知成功后双写/向新焦点误写 |
| P1-5 | `host/src/audio.rs` 录音归档 append 失败只 warning | **必须修** | 必需归档失败通知 Core，并可靠终止/降级；损坏归档不报成功 |
| P1-6 | `host/src/audio_mute.rs` 静音后恢复默认 sink，可能不是原设备 | **必须修** | 按 sink identity + 用户中途变更检测恢复，所有 `pactl/wpctl` 调用限时 |
| P1-7 | Qt `std::_Exit`、Rust `thread::park()`、常驻后端停机状态不清 | **通用退出问题必须修；Qt 实现不再扩展** | 取消录音、归档 finalize、任务/会话/socket 清理；Qt 退出 workaround 随旧宿主淘汰 |
| P1-8 | `capabilities.rs` `supports_overlay` 静态将全部 Wayland 标为 false | **Host 只改能力报告** | 报协议与权限支持，不替 iced 开发窗口/胶囊 |
| P1-9 | Fcitx 插件发 Ctrl+C 等待 clipboard 变化来猜测选区 | **必须修** | 最后回退、明确许可、不能保证富剪贴板恢复、TTY 严禁拦截 Ctrl+C |
| P2-1 | GitHub PR 的 `web/src/system.rs` 仍 kdialog→zenity | **若本地已有 Portal picker，只做验收** | 检查 `portal_picker.rs` 是否已落地；旧 PR 不是本地事实 |
| P2-2 | GNOME Wayland 无通用 layer-shell/活动窗口访问 | **只补 Host capability/fallback** | 窗口 UI 由前端负责；不伪造支持 |
| P2-3 | deb/rpm 强制依赖 `fcitx5` 与 `fcitx5-frontend-qt6` | **必须改装包边界** | Fcitx 插件应可选；不让 GNOME+IBus 安装 Qt 运行时才能用 CLI/ASR |
| P2-4 | File/IBus/AT-SPI/Portal/窗口/clipboard API 兼容宽度不足 | **S01–S28/B01–B17 逐项执行或记录阻断** | 每项指定测试环境、已实现状态/失败回退，不以新增 API 数量作验收 |

## 16. 所有此前提过的 Linux 功能缺口：P2/P3 不准遗漏

### 16.1 新版 Ask Host（B05，完整工作包，不只是函数名字）

- **复用**共享 Core：会话 `create/update/cancel/get_snapshot`、历史、对话状态、异步流事件、取消代际；保留旧 `qa_*` 行为直至新版接口经过测试。
- **受限上下文**：当前窗口 `window_context`、浏览器标签 `browser_tab_context`、选区/光标上下文必须逐来源授权；浏览器标签不能凭 Linux Host 直接读取网页，需浏览器端/用户授权配合。
- **附件**：文件 URI/导入、size/MIME、持久化归属、清理、安全打开；截图和屏幕流只通过有效 Portal 授权。拒绝/取消/无 Portal 返回明确结果。
- **测试**：文本会话、附文件、断网/取消、权限拒绝、敏感字段、切换窗口、旧 QA 回归、无 GUI/headless 的明确 Unsupported。
- **不做**：iced Ask 页面、聊天 UI、无授权 DOM 抓取、长期后台截图。

### 16.2 全字段 Voice Edit（B02，完整工作包）

- 保留 selection-only，**新增安全的 full-field capture/replace/revert**；使用 Fcitx/IBus/AT-SPI 能力按目标实际支持选择路径。
- transaction 包含 targetId、app identity、focus generation、field snapshot/hash、selection offsets 与失效条件；既有内容被修改时不覆盖。
- 替换与撤销需要目标仍属于本次事务；富文本/密码框/未知偏移单位不支持就拒绝，不以自动 Ctrl+A/Ctrl+V 模拟“全字段成功”。
- 测试中文、Emoji、组合字符、超长字段、光标移动、多窗口、撤销只撤自己更改、权限拒绝。

### 16.3 Linux 本地 ASR（B06，完整工作包）

- 审核 Core 已有的 Foundry / Sherpa-ONNX models API 与 Linux 支持情况；区分列出模型/下载/校验/解压/升级/删除/加载/卸载/推理，补取消及磁盘不足恢复。
- 模型运行时架构/CPU 特性/动态库/推理线程与内存预算按 x86_64/aarch64 实际矩阵核实；CPU-only 可用路径与不支持的后端明确标注，不能依赖开发机 GPU。
- `installed`、`runtime_ready`、`loaded`、`transcribing`、`fallback_used` 状态分离；云端回退需明确策略，不假装本地执行。
- 测试无网络、校验失败、模型不存在、运行时启动失败、长时间运行/多会话取消、升级与清理。

### 16.4 Voice Activation（B08，完整工作包）

- 支持用户主动启用的 wake phrase/finish phrase、状态、启停、模型就绪、低功耗门限、取消以及与普通快捷键录音互斥。
- 无麦克风、锁屏、切换用户、睡眠、设备断开/恢复时按安全策略暂停/停止；**默认不开持续监听**，后台常驻前有清晰的用户同意/提示。
- 明确隐私、资源/功耗和误触发测试；不可用时 `Unsupported`，不得始终返回成功的 no-op。

### 16.5 应用分类/自动风格路由（B07）

- 将 XDG Desktop Entry (`Categories`,`StartupWMClass`,`Icon`)、Flatpak app id、Snap 名称与 Fcitx/IBus/AT-SPI/X11/合成器 app id 合并成稳定 `ApplicationIdentity`。
- 不读取无授权文档内容，不借助易变窗口 title 猜用户具体任务；同名 App/多窗口要避免串会话，用户手工选择的风格优先。
- 目标不可识别时可关闭自动路由并返回 unknown，而不是误用上一次窗口。

### 16.6 凭据、钱包及云同步（B14/B16）

- 继续使用 Secret Service 与已有 `wallet status/unlock`；分清 `locked`、`service_unavailable`、`permission_denied`、`credential_missing`，状态探测不得弹解锁。
- 与 Core 的 E2EE/云同步、Provider credentials、风格包、历史保持数据迁移向前兼容；不能因为 iced 迁移改变密钥命名、账户及配置目录。
- “脱离 Wallet 的独立凭据恢复”属于此前提出的**潜在后续需求**；须先有密钥管理、安全模型、迁移与回滚方案，不能擅自新增明文持久化。

### 16.7 远程语音输入（回归而非重做）

- 已有远程语音输入功能继续保留，测试 Headless/SSH/前端未来接入时的会话归属、断线、取消和来源身份。
- **不另起新的手机→Linux 麦克风推流协议或第二套远程 ASR 服务**。RemoteDesktop Portal/libei 与此不是同一功能。

## 17. TTY/CLI 之前商定的所有限制与验收（详尽版）

1. **触发方式**：用户最初希望快捷键，但最终否决了会干扰现有命令行的拦截、常驻状态栏及光标操作。默认采用**显式 CLI 命令**（用户自行配置安全的 shell binding 属可选），不实现 TTY 系统级键盘 hook，不占 stdin 影响运行中的命令。
2. **语音开始**：识别 stdin/stdout 是否 TTY、终端前台进程组与本地音频可用性；立即建立可用的音频捕获/适当缓冲，开始提示短音；确定提示音不会被当作有效语音输入，且不能用固定延迟丢弃首字。
3. **录音结束**：本地 VAD/静默超时判定，满足持续无语音时停止；需配置语音起始/尾部静默、最短/最长录音和环境噪声保护；播放结束短音，然后进入 ASR/LLM。
4. **反馈**：只使用提示音和 CLI 退出结果；不实施永久占据终端的 TUI 录音状态、行内彩色动画、回车自动注入。音频无法播放时应返回状态/警告，不冒充提示成功。
5. **输出**：默认识别文本到 stdout（由 shell 用户决定是否插入当前 buffer）；`--json` stdout 必须是单个完整 JSON 对象、换行结束；提示和 debug 输出 stderr；支持 pipe/重定向与明确非零错误码。
6. **信号**：SIGINT/SIGTERM/SIGHUP、网络断开、TTY 关闭、重复 start/stop/cancel 必须幂等释放麦克风、音效、输出静音 guard、音频归档和 socket。
7. **SSH**：远端服务器进程只使用服务器实际可见的设备；若没有麦克风就错误或采用已有的远程语音输入功能（不再造），不能“自动调用连接者手机/电脑麦克风”。
8. **Shell 编辑器**：Bash Readline、Zsh ZLE、Fish、tmux、Neovim 均有可选集成/验收项，**不是**让后台进程给任意 foreground command 注入字符串；目标不明确时输出 stdout/私有 buffer。
9. **测试**：Linux VT 纯 tty、SSH 无桌面、tmux 多 pane、Neovim 多 buffer、Bash/Zsh/Fish、中文 locale、旧版 Bash、断开声卡/无音频输出、长静默/持续噪声、信号中断；原始命令及结果写入审计。

## 18. 依赖选择、构建、打包与跨桌面验收（P2/P3 全部包含）

### 18.1 依赖策略（候选，不是必须全部加入）

| 需求 | 优先选项 | 关键约束 |
|---|---|---|
| session D-Bus/Portal | 当前已有 `dbus` 及现有适配 | 先检查 Cargo.lock；只有必要时评估 `zbus`/`ashpd`，避免双 D-Bus client 栈 |
| Fcitx5 | 已有 C++ addon + Rust DBus adapter | 不重写输入法、不强制改用户默认引擎 |
| IBus | 既有 `scripts/linux-ibus-plugin/`，再比较 libibus/zbus | 原生 Engine 激活、focus/ticket、二进制依赖及可选安装 |
| 录音 | 既有 CPAL(PipeWire/Pulse/ALSA) | 不重做音频驱动，不只靠 /dev/snd inotify |
| 音频事件 | PipeWire Rust binding 或 PulseAudio subscribe | CPU/动态库/打包复杂度对比；保留低频 reconciler |
| AT-SPI | 已有 Linux text access，必要时 `atspi` | 强 target/focus/密码门禁；不能作为全文爬取接口 |
| Clipboard | 先 `wl-copy`/`wl-paste`、`xclip`、`xsel` | 若需要原生 Wayland 适配，必须先有真实 bug 与 compositor 支持证据 |
| Shell/TTY | 标准库、POSIX/termios、可选 shell scripts | 不截获命令行，不强制 GUI / libei |
| RemoteDesktop 输入 | Portal + libei/reis | 用户授权/能力检测，明确不支持任意中文提交 |
| window/app identity | XDG desktop entry、X11/Hyprland/Sway 等已存在路径 | 无统一 Wayland 活动窗口权限；可选 API 不强制安装 |
| 通知/文件 | Portal，必要时保留 kdialog/zenity | TTY 不依赖任何 GUI picker |
| 服务与生命周期 | logind + Unix Socket + SIGTERM | 不要求 root，不依赖桌面前端进程活着 |

**新增依赖审查**：每次新增记录版本锁定、许可证、最低 Rust/GCC、链接到的系统库、flatpak/snap 与普通 deb/rpm 下行为、二进制体积、失败回退；不要将可选 API 变成基础录音强依赖。

### 18.2 系统/发行版/桌面测试矩阵（不得凭编译通过宣称兼容）

| 测试组合 | 项目 | 实际结果（Agent 填） |
|---|---|---|
| Debian 13/14、Ubuntu 24.04/26.04、Fedora GNOME/KDE | 装包、可选插件、无 Qt 主依赖、无 Fcitx 可 CLI | `Not Run` |
| KDE Wayland+Fcitx5 | 中文听写、选区、热键、clipboard owner、插件重启 | `Not Run` |
| GNOME Wayland+IBus | 可安装、IBus Engine opt-in、失败回退、无强制 Fcitx | `Not Run` |
| Sway/Hyprland/Niri | compositor IPC 身份、GlobalShortcuts 支持/拒绝、缺少协议降级 | `Not Run` |
| X11/XFCE/KDE | XGrabKey、X11 clipboard/PRIMARY、焦点票据 | `Not Run` |
| PipeWire + WirePlumber | 虚拟源、蓝牙 Profile、默认源变化、重启及恢复 | `Not Run` |
| PulseAudio-only / ALSA-only | 仅存路径可用，音频故障明确上报 | `Not Run` |
| GNOME/KDE 无 Portal | FileChooser 回退、Hotkey 无假成功、headless 可用 | `Not Run` |
| 纯 tty、SSH、tmux、Bash/Zsh/Fish/Neovim | 提示音、静默停止、首字、JSON、焦点安全 | `Not Run` |
| 多 UID/双实例、数据目录锁、恶意本地客户端 | 0600/0700、SO_PEERCRED、限长、崩溃重启 | `Not Run` |
| 功能 P2/P3 | VoiceEdit full-field、Ask/附件、本地 ASR、Voice Activation | `Not Run` |

### 18.3 故障注入完整列表

- **音频**：PipeWire/WirePlumber restart、USB 拔插、蓝牙 profile 变更、虚拟源热插拔、双同名麦、`channels > 2`、采样格式改变、录音 `ENOSPC`、挂起/恢复、队列溢出、ASR 连续超时。
- **输入**：焦点在 ASR 期间变化、目标窗口关闭、文档并发更新、撤销前文本修改、D-Bus 响应丢失但文本已提交、Fcitx5/IBus 重启、密码字段、Emoji 与 Unicode 组合、Wayland clipboard owner 丢失。
- **热键**：GlobalShortcuts Session Closed、授权撤销、Portal 后端重启、Fcitx 重启、X11 热键冲突、长按到一半 D-Bus 断线。
- **会话**：锁屏、活动 session 切换、fast user switching、Sleep/Resume、用户注销、无 DBus/systemd、SSH 掉线。
- **IPC**：不同 UID、同 UID 第二进程、假 socket、共享 `/tmp`、超长请求、并发大连接、破损帧、`SIGKILL` 重启、旧 HTTP 过渡路径的恶意请求。
- **文件/凭据**：Secret Service 锁定、服务不存在、文件权限拒绝、Portal FileChooser cancel、导出路径切换、包卸载/升级、云同步与配置版本迁移。
- **资源**：小内存、CPU 高负载、网络异常、磁盘满、超大历史、模型下载中断、无输出声卡；不得假装做过实机测试。

## 19. 执行拆分：P0/P1/P2/P3 都要有交付，不因排序而删除

| 工作包 | 涵盖 ID | 何时交付 | 必须产出 |
|---|---|---|---|
| W0 / 事实审计 | S01–S28、B01–B17、旧 PR 的所有风险 | 第一步 | `docs/linux/api-gap-matrix.md` + `docs/linux/backend-compat-audit.md`，含每项源码证据、状态/优先级/依赖 |
| W1 / 安全 | S03,S05,S07,S21,S23,B02,B04 | 先做 | 输入 ticket、隐私、unknown outcome、clipboard 回退、IPC / 最小旧 HTTP 处理 |
| W2 / 音频 | S02,S22,B03 | W0 后并行 | 设备事件、稳态 ID、归档失败、mute guard、VAD/提示音 |
| W3 / 生命周期 | S04,S06,S18,S24,B10,B11 | W1/W2 | Fcitx/Portal 重连、logind、CLI/TTY、daemon 有序退出、诊断状态 |
| W4 / IME 广度 | S01,S05,S14,S15,B01,B02,B13 | W1 之后 | GNOME IBus 真正提交、AT-SPI 安全适配、Voice Edit 全字段及 X11 测试 |
| W5 / 桌面服务 | S08–S12,S16,S17,S21,S27,S28,B07,B14,B15,B16 | 不阻塞 W1 | 应用身份、Portal、Clipboard、钱包、依赖分包和风格路由 |
| W6 / CLI/编辑器 | S18–S20,B10,B17 | 可并行 | Bash/Zsh/Fish/tmux/Neovim/SSH 证据矩阵及安全降级 |
| W7 / 业务对齐 | S25,B05,B06,B07 | 基础稳定后 | Ask Host、附件、Linux 本地 ASR、应用路由独立 PR/测试 |
| W8 / 后续能力 | S13,S25,S26,B08,B09,B16 | 最后 / 条件触发 | Voice Activation、ScreenCast/Screenshot、RemoteDesktop 评估/授权测试 |
| W9 / 交付验收 | S01–S28、B01–B17 | 每一批及收尾 | 后端契约、release/installation CI、能力表，未完成/Deferred 逐项解释 |

**这不是让 Agent 一次性把 45 项在同一个 PR 中全部写完**：要让 Agent **全部纳入范围并逐项追踪**，但以独立可回滚小 PR 推进。可以先交付审计及现有已有能力的验收，然后实现新能力。不得因 P2/P3 优先级低就从需求文档删掉。

## 20. 明确“不做”的旧任务（要写在 Agent 的排除表里）

- iced 前端任何 UI/样式/窗口、内部 clipboard/wgpu/winit/layer-shell 实现：其他开发者负责；**iced 框架已选定并通过测试，不再重复选型**。
- Windows/macOS Host API、三端公用 GUI 工程与迁移：不由此 Agent 执行。
- Qt6 WebEngine、旧 `QWebEnginePage` JS alert、自定义 Scheme、Qt Process Manager/CMake/渲染器、React HTTP/SSE UI Bridge 的长期维护：计划废弃；仅留对仍发布入口的最低安全修复。
- 重造远程语音输入、重写成熟 Core ASR/LLM/Provider/历史、独立 GUI 守护进程：不做。
- root/evdev/uinput 常驻键盘监听、无授权 Wayland 文本注入、TTY 抢占快捷键、随意改用户默认输入法、自动解锁 Secret Service：不做。
- 未经明确授权截图/屏幕流/浏览器标签读取，或跨应用隐形监控：不做。

## 21. 给 Agent 的最终完整执行指令（可直接复制）

> **任务：OpenLess Linux 后端全量兼容与 API 补齐（不开发前端）**。团队已确定 Windows、macOS、Linux 的前端统一由其他人迁移 iced，我们只负责 Linux 原生 Host/Core adapter、音频、输入法、选区与安全插入、桌面 API、CLI/TTY/SSH、后端产品功能的 Linux 对齐。**严格覆盖本文件 S01–S28 与 B01–B17（包含 P0/P1/P2/P3），以及旧代码风险表与测试矩阵；不得因低优先级删除条目。**
>
> **第一步必须审计本地工作树**，逐项寻找真实源码/测试，核对原 Agent 能力清单与 PR #1446 快照：标记 `Present+Tested / Present+Untested / Partial / Missing / Blocked / Deferred / Retired`，附文件与行号；未查证只能写 `Unverified`。不要覆盖未提交更改，不因为 GitHub PR 缺文件就重复开发。
>
> **实现原则**：已实现只补缺陷；优先修隐私/目标误写/录音丢首字/音频热插拔/Fcitx 重连与端到端稳定性；再扩展 IBus、AT-SPI、Voice Edit、Portal、应用身份、CLI/shell；后续 Ask Host、本地 ASR、Voice Activation、附件截图、原生 Wayland Clipboard、RemoteDesktop 依本文件逐项评估、实现或留下明确阻断与测试。明确区分“实际系统 API”、“建议 Rust 抽象”和“业务 API”，不要把无权限场景的功能伪称成功。
>
> **交付**：小 PR/小提交、可运行 headless/CLI harness、带版本号的 Host DTO/能力报告、安装依赖表、真实系统兼容矩阵、故障注入结果、未执行测试 `Not Run`、未实现项与阻断原因。不得推送、合并、修改其他开发者的 iced 代码或擅自引入 root 常驻服务。完成一批仍要保留下一批所有 P2/P3 条目，不得遗忘。

## 22. 原始文档、源码与事实来源（供 Agent 复核）

1. 本文件第 0–12 章：整合此前 Linux 后端范围、S01–S12 / B01–B09，以及 CLI/安全/音频测试。
2. 用户提供的本地 Agent 原始能力清单（2026-11-29）：本地声称具备 CLI、Unix socket、Fcitx5、Portal、AT-SPI、TUI/TTY、密钥库、配置/风格、部分 Voice Edit 及音频；需本地逐项证实。
3. 公开源码：<https://github.com/Open-Less/openless/pull/1446>，已核查 head `d47443a26f98d4712b2b14bb784e28029a1c521c`；#1495 <https://github.com/Open-Less/openless/pull/1495> 已关闭未合并。
4. 推荐 Agent 阅读：`openless-all/linux/host/src/{fcitx5.rs,host_context.rs,audio.rs,audio_mute.rs,audio_cue.rs,capabilities.rs,terminal_vad.rs,hotkeys.rs,global_shortcuts.rs}`、`openless-all/linux/fcitx5-plugin/openless.cpp`、`openless-all/linux/web/src/{main.rs,host.rs,ctl.rs,ctl_transport.rs,system.rs,request_origin.rs}`、`openless-all/app/crates/openless-core/src/{domains.rs,api.rs,dictation_engine.rs}`；本地实际 API 与行号以 W0 审计为准。
5. **证据级别**：`GitHub 静态已核查` / `Agent 清单所述未独立验证` / `建议新增设计` / `待真实环境验证`；任何一项都不得跨级虚报。

