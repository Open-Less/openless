# Linux 输入后端、兼容性与排障手册

本文面向本分支（Linux #1655）的维护者、测试者和需要定位问题的用户。它只描述当前代码里真实存在的路径，并区分：**已实测**、**条件支持**、**未验证**、**未支持/未接线**。不要把“代码里有”理解成“所有桌面都已验证可用”。

> 隐私边界：排查时只收集时间、类别、计数和布尔状态。不要公开转写正文、录音、剪贴板内容、API Key/令牌、完整配置、窗口标题、文件名或未经脱敏的原始日志。本文的命令示例都避免打印正文；即使如此，分享前仍请人工检查输出。

相关文档：[Linux CLI、桌面入口与回退链路](../linux-cli-and-fallbacks.md) · [Linux 会话生命周期、Voice Edit 与 Ask](lifecycle-voice-edit-ask.md)

状态用词：

- **已实测**：本分支的自动化、契约测试或私有会话验证实际跑过，并注明了环境。
- **条件支持**：代码路径存在，但依赖正在运行的服务、显式授权、桌面协议或外部工具。
- **未验证**：有实现和单测，但本轮没有在对应真实桌面逐项验证。
- **未支持/未接线**：当前不能作为可用能力承诺。

## 0. 一页速查

| 能力 | 真实入口/默认顺序 | 前置条件 | 当前状态 |
| --- | --- | --- | --- |
| 桌面应用 | GPUI 可执行文件 `openless`，经 `/usr/bin/openless` 启动器启动 | UI 版包；桌面会话 | 已实测：CI 私有 X11 与 Sway Wayland 冒烟 |
| 无界面/CLI | `openless --headless`；CLI 版 `openless-cli` 默认无界面；`openless ctl ...` | 同一用户后端/控制套接字 | 已实测：控制命令与冒烟启动；`--headless` 不显示托盘/GUI |
| 文本插入 | `LinuxTextInserter`，默认优先级 `fcitx5 → remoteDesktop → atSpi → ibus`；`syntheticCtrlV` 仅手动启用 | 每个后端自己的目标/授权条件；见第 2 节 | 条件支持；无目标不再自动复制剪贴板 |
| Fcitx5 集成 | Fcitx5 包内插件 `libopenless.so` + `openless.conf`，会话 D-Bus 接口 `org.fcitx.Fcitx.OpenLess1` | 当前会话有运行的 Fcitx5、插件已加载、焦点目标可捕获且非敏感 | 已实测：Fcitx5 插件 CTest 契约、私有 D-Bus 加载与真实 `LinuxTextInserter` 插入（2.0.5 Beta 2 期间的一次本地私有会话；详见第 9 节） |
| AT-SPI 文本目标 | 桌面启动时自动尝试启用；写入需可编辑目标 | `org.a11y.Bus`/AT-SPI 可用，目标应用可访问 | 条件支持；CI 覆盖可访问性冒烟，具体应用支持程度不一 |
| RemoteDesktop 键盘 | 设置里显式授权 RemoteDesktop 键盘；插入还需 AT-SPI 键盘目标 | portal version≥2、用户授权、活跃会话 | 条件支持；启动时不会自动恢复/重新授权 |
| IBus 引擎 | 显式启用 IBus，并在 IBus 中选择 OpenLess 引擎 | `python3` + `gi`/`IBus` 可用；用户已选该引擎 | 条件支持；不自动注册/切换 |
| 全局快捷键 | Fcitx5 插件信号 + Wayland 全局快捷键 Portal + 纯 X11 `XGrabKey` 多通道并存 | Portal 仅在 Wayland+D-Bus 且 Fcitx5 热键未注册时才会自动请求授权；纯 X11 始终启动 `XGrabKey` | 条件支持；跨通道 120 ms 去重 |
| 悬浮窗/胶囊 | Wayland `zwlr_layer_shell_v1` → Wayland `xdg_toplevel`（GNOME/Mutter 等）→ 纯 X11 popup | 对应显示服务器/协议；Wayland 下永不回退到 XWayland | 条件支持；`Unavailable` 时不显示 |
| 麦克风与设备变化 | CPAL（PipeWire → PulseAudio → ALSA）；`pw-metadata --monitor`、`pactl subscribe`、`/dev/snd` inotify | 可用的音频服务与设备；订阅工具可选 | 条件支持；订阅失败会降级，正常退出回收子进程 |
| 本地 ASR | 仅 Sherpa-ONNX CPU（Linux 代码限定 x86_64/aarch64；当前打包产物为 x86_64） | 已下载模型与固定版本运行库，或可访问下载源 | 条件支持；本轮未做真实音频端到端验证 |
| 云端 ASR/LLM/Omni | 在设置或 `ctl config` 中配置渠道/凭据；`Omni` 含提示词回显保护 | 可用凭据库，且已配置渠道 | 条件支持；错误分类见第 6、8 节 |
| 日志 | `$XDG_DATA_HOME/OpenLess/logs/openless.log`（或 `OPENLESS_DATA_DIR` 下的 `logs/`） | 启动后初始化 | 已实现；默认 `info`，2 MiB 轮转保留 3 份 |

## 1. 真实进程、启动形态与数据位置

- **一份后端，两个入口**：GPUI 桌面壳、CLI、控制套接字命令最终都装配同一个 `openless-core` 后端和 `openless-linux-runtime`。Linux 主机适配器在 `openless-all/linux/host`（会话语义、输入法、热键、音频、剪贴板、凭据等），常驻运行时在 `openless-all/linux/runtime`。
- **Fcitx5 插件是独立的进程外用组件**：`openless-all/linux/fcitx5-plugin` 编译成 `libopenless.so`，由 Fcitx5 进程加载，不是 OpenLess 进程内模块。它通过会话 D-Bus 向 OpenLess 暴露提交目标、选区/材料、热键信号等；详见第 4 节。
- **安装版**（`openless-all/linux/scripts/package-linux.sh`）：
  - UI 版包：`openless` 桌面可执行文件、同一程序提供的 CLI/`ctl`、`/usr/bin/openless` 启动器、桌面入口、图标、Sherpa 运行库（构建时提供了 `OPENLESS_SHERPA_RUNTIME_DIR` 才会随包携带）、Fcitx5 插件 `libopenless.so`、`/usr/share/fcitx5/addon/openless.conf`、`/usr/share/openless/fcitx5-addon.sha256`。Debian 系插件在 `/usr/lib/x86_64-linux-gnu/fcitx5/`，RPM 系在 `/usr/lib64/fcitx5/`。
  - CLI 版包：`openless-cli`、启动器与桌面版本共用 `openless` 命令名；不含 GPUI、不含 Fcitx5 插件。两版互相 `Conflicts`，共用同一用户数据目录，不要同时安装。
  - 当前两个版本都只产出 `x86_64`（DEB `amd64`/RPM `x86_64`）。不要据此推断已提供 Linux arm64 安装包。
- **启动器**（`openless-all/linux/scripts/openless`）：
  - `openless ctl ...`、`openless cli ...`、`openless --ctl ...` 转成内部 `--ctl`；CLI 版强制 `--headless`。
  - UI 版支持 `--headless`、`--minimized`、`--toggle-dictation`、`--cancel-dictation`/`--cancel`、`--toggle-qa`、`--version`、`--help`。`--frontend=auto|gpui|qt|gtk` 都解析到同一个 GPUI 可执行文件；`qt`/`gtk` 是兼容旧用法的别名，不是独立 GUI。
  - 同一数据目录只允许一个后端实例；已有 UI 后端时再次启动会转发动作/显示主窗口，不再开第二个后端。`--headless` 严格遵守单实例数据锁（见 `docs/linux-cli-and-fallbacks.md` 的隔离说明）。
- **数据与运行时位置**（可用环境变量覆盖；不要把个人绝对路径写进问题报告）：
  - 数据目录：`$OPENLESS_DATA_DIR`，否则 `$XDG_DATA_HOME/OpenLess`，未设置 `XDG_DATA_HOME` 时为 `~/.local/share/OpenLess`。默认目录启动时校正为 `0700`，并持有 `.backend.lock`。
  - 控制套接字：`$XDG_RUNTIME_DIR/openless/openless-ctl.sock`，回退到 `$TMPDIR` 或 `/tmp` 下的 `openless-<uid>/`；父目录必须属当前用户且不可被同组/其他用户写（通常 `0700`），套接字 `0600`。
  - 后端单实例套接字：`$XDG_RUNTIME_DIR/openless/openless-web.sock`，无 `XDG_RUNTIME_DIR` 时回退到 `openless-<uid>/`。
  - 日志：`<data-dir>/logs/openless.log`。
- **启动顺序（概要）**：登录会话观察器先建立封锁（`session_lifecycle`，详见生命周期文档）→ 初始化日志/后端/控制套接字 → 麦克风设备观察线程 → 热键监听线程（**无界面模式也启动**）→ 桌面启动探测（仅非无界面模式）：
  - 如当前会话已有 Fcitx5，则核对/准备插件（不拉起 Fcitx5）；
  - 自动尝试启用 AT-SPI 文本访问；
  - 查询 IBus、RemoteDesktop 状态（**不会注册 IBus 引擎，也不会请求 RemoteDesktop 授权**）；
  - 探测全局快捷键状态（不会自行再建一个 Portal 会话，热键线程持有者负责）。
  - Ask 后端对象会装配，但见生命周期文档：当前 GPUI 壳拒绝 Ask 聚焦/展开，`ctl ask` 也不可用。

## 2. 文本发送与目标：真实行为

### 2.1 目标在听写会话开始时冻结

在 `openless-core` 的听写会话预留（`Starting`）阶段，如果本次听写要插入文字，会先捕获插入目标及其宿主上下文（前台应用标识、风格路由信息、需要时的 surrounding-text），然后才等待凭据、提示音或进入录音。这意味着：

- 之后用户切换窗口，**不会**把结果重定向到新窗口；最终提交仍以开始会话时绑定的目标为准。
- Fcitx5 路由用 ticket（默认是会话 UUID）绑定原始 `InputContext`。`CaptureFocusedDictationTarget` 捕获当前唯一焦点上下文；若捕获阶段未成功，开始会话时兜底可走 `CaptureDictationTarget`（使用热键上下文）。票不存在/过期/上下文已销毁都会拒绝。
- 插入了远端/AT-SPI 等路由时，同一会话也会在开始时各自捕获目标；AT-SPI 目标同时充当写入后的回读校验器（只读，不写入）。
- 窗口标题只在显式的活动应用元数据命令中读取（`get_active_app`）；听写和风格路由不读取窗口标题。若状态查询需要分享，标题字段先删除。

### 2.2 插入路由、优先级与回退条件

默认优先级（`linux_insertion_backend_priority`，可在设置中重排）：

1. **Fcitx5**（`fcitx5`）
2. **RemoteDesktop 键盘**（`remoteDesktop`）
3. **AT-SPI 可编辑文本**（`atSpi`）
4. **IBus 引擎**（`ibus`）
5. **Synthetic Ctrl+V**（`syntheticCtrlV`，**不是自动回退**）

实现入口：`openless-all/linux/host/src/native_insertion.rs`（选择/捕获路由）、`routes.rs`（执行与校验）、`text_access.rs`（AT-SPI）、`fcitx5.rs`（Fcitx5）、`remote_desktop.rs`、`ibus.rs`。

- **一次提交最终文本**：`supports_streaming=false`，不把中间稿分块永久写入。`streamingRawPreview` 单独检查已加载的 Fcitx5 插件是否支持可替换预编辑；它不是当前应用或识别模型一定支持预览的保证。
- **失败才换下一条路由**：按用户优先级，插入会话依次尝试已捕获的路由；只有“明确没有写入”的情况才继续下一个：
  - 路由返回 `Unsupported`，或返回非 `OutcomeUnknown` 的 `target_unavailable`；
  - 路由声称 `Inserted`/`PasteSent`，但 AT-SPI 回读明确显示字段文本没有变化（`Missed`）。
  任何 `OutcomeUnknown`（请求已发出但没拿到确认）立即停止，不会重试或换路由，也不会自动复制剪贴板；界面/日志提示检查原字段后再说。多个路由都声称写入但回读全是 `Missed`，返回“没有插入路由写入文本，字段未变”。
- **无可用目标**：只返回目标不可用错误，**不会**自动把文本复制到剪贴板。以前旧文档中的“Session Clipboard Fallback 自动复制”已不存在。剪贴板只在以下显式路径使用：`setClipboardText`/`copy_to_system_clipboard` 的显式“复制”动作、`ctl dictate --copy`、参照材料交付中的剪贴板回退，以及 Synthetic Ctrl+V 的显式启用路径。

各路由条件与边界：

| 路由 | 捕获/写入条件 | 失败/安全边界 |
| --- | --- | --- |
| Fcitx5 | 当前会话中 `org.fcitx.Fcitx5` 有磁盘/运行中的插件，且其 `/openless` 提供 `CaptureFocusedDictationTarget` + `CommitDictationTarget`；目标上下文非 `PasswordOrSensitive` | 拒绝即不写；不改焦点、不切输入法；连续性/长度/编码校验见 2.3；未知写入不重试 |
| RemoteDesktop 键盘 | portal `version ≥ 2` 且支持 `Keyboard`；用户显式授权并已有活跃会话（`enable_linux_remote_desktop`）；捕获经由 AT-SPI 的 `KeyboardTarget`（不可读/敏感/有选区目标则捕获失败）；发 Unicode keysym（≤255 或 `0x01000000+码点`），拒绝控制字符，单次 ≤4096 字符 | 授权失效/会话关闭即失败；不自动请求或恢复授权；未验证目标前不会派发 |
| AT-SPI | `org.a11y.Bus` 与 `org.a11y.atspi.Registry` 可用；目标为可编辑、可访问、当前聚焦且非敏感的程序文本控件 | 目标丢失/变化/失焦就拒绝；不向密码/敏感程序读或写；不改变焦点 |
| IBus | 用户在设置/控制命令中显式 `enable_linux_ibus`；`/usr/bin/python3` 可启动 `gi`/`IBus` 桥；OpenLess 引擎已注册且用户实际选中；surrounding-text 可用且字段非密码 | 不会注册后就抢当前引擎；未选中即返回不可用，不切换输入法；提交回执丢失按未知处理 |
| Synthetic Ctrl+V | 仅当环境 `OPENLESS_LINUX_ALLOW_SYNTHETIC_PASTE=1` **且**它排在第 1 位；必须有已授权的 RemoteDesktop 会话；先写系统剪贴板，再发 `Ctrl+V` keysym；有 AT-SPI 键盘目标时先校验其聚焦且非敏感；无 AT-SPI 时会拒绝敏感活动程序 | 不是任何其他路由失败后的自动回退；会写入并覆盖系统剪贴板，Linux 的 Synthetic 路径不会自动恢复原剪贴板；写剪贴板阶段失败视为确定未写，派发后无确认按未知处理 |

说明：状态里的 `recommendedInsertion` 只是根据当前探针推荐的第一个可用路由，不消费目标，也不代表其他路由已被验证。

### 2.3 Fcitx5 D-Bus 契约与拒绝诊断

Fcitx5 插件源码：`openless-all/linux/fcitx5-plugin/openless.cpp`；主机客户端：`openless-all/linux/host/src/fcitx5.rs`。

- 会话总线名：`org.fcitx.Fcitx5`；对象路径：`/openless`；接口：`org.fcitx.Fcitx.OpenLess1`。控制器接口在 `/controller`，即 `org.fcitx.Fcitx.Controller1`。
- 主机调用使用 `set_auto_start(false)`：**不会因为没有运行中的 Fcitx5 而激活/拉起输入法**。插件自身只在被 Fcitx5 加载后才提供接口。
- 常用方法（均为会话 D-Bus 调用）：

| 方法 | 签名 | 用途/条件 |
| --- | --- | --- |
| `CaptureFocusedDictationTarget` | `(s ticket) → b` | 捕获当前唯一焦点输入上下文，建立会话目标；票据默认是会话 UUID |
| `CaptureDictationTarget` | `(s ticket) → b` | 兜底：使用热键保存的上下文建立目标 |
| `DictationTargetProgram` | `(s ticket) → s` | 读取目标关联的程序名（用于应用风格路由）；不读取窗口标题 |
| `DictationTargetSurrounding` | `(s ticket) → s` | 读取目标上下文：`valid\x1fprogram\x1fcursor\x1fanchor\x1ftext`；`valid=0` 时是无 surrounding-text 的自报 |
| `CommitDictationTarget` | `(s ticket, s text) → b` | 校验后向绑定的目标提交最终文本；失败返回 `false` 且不写 |
| `CommitLocalDictationTarget` | `(s ticket, s text) → b` | 仅本机普通口述最终稿；核对当前焦点和插入位置，写前消费票据 |
| `CancelDictationTarget` | `(s ticket) → b` | 释放/注销票据；目标销毁时插件也会清理票据 |
| `GetFocusedInputProgram` | `() → s` | 只读查询当前焦点程序名，用于活动应用识别 |
| `CaptureSelectionTarget` / `CaptureFocusedSelectionTarget` | `(s ticket) → s` | 选区相关；前置条件不同（前者可回退到热键上下文，后者要求当前焦点与 surrounding-text） |
| `ApplySelectionTarget` / `ApplyFocusedSelectionTarget` | `(sss ticket, source, replacement) → b` | 校验选区/上下文后替换；未知写入不可重试 |
| `RevertSelectionTarget` | `(s ticket) → b` | 撤销选区替换 |
| `RekeySelectionTarget` / `CancelSelectionTarget` | `(ss)` / `(s)` | 转移或释放选区票据 |
| `SetHotkeyRaw`、`SetQaHotkeyRaw`、`SetSelectionPolishHotkeyRaw`、`SetTranslationHotkeyRaw`、`SetSwitchStyleHotkeyRaw`、`SetSkipAutoStyleHotkeyRaw`、`SetOpenAppHotkeyRaw`、`SetLessComputer*HotkeyRaw` | 各 `(uu)` 或 `()` | 把偏好中的快捷键写入插件并持久化到插件配置；不启动输入法 |
| `SetStylePackHotkeys` | `(a(suu))` | 风格包快捷键 |
| `SetCustomDictationTrigger` | `(s)` | 自定义触发键 |
| `GetSelectionText` | `() → s` | 先取当前焦点上下文自报的有效 surrounding 选区（非空时）；否则读合成器 PRIMARY 探针；探针明确 `NoSelection`/`NoText` 返回空，探针 `Unsupported`/`ReadFailed` 时才回退 Fcitx clipboard addon 缓存（缓存可能过期） |
| `SetClipboardText` | `(s) → b` | 经 clipboard addon 写剪贴板 |
| `BeginMaterialDelivery`、`MaterialTargetStatus`、`CommitDictationMaterial`、`PasteDictationTarget` | — | 参考材料（图片/文本）交付与校验；与普通听写票相互独立 |
| `BeginShortcutCapture` | `() → ()` | 快捷键录制期间让插件把原始按键交给录制方，不注册新热键 |

- 注意插件文件头部注释把 `GetSelectionText` 概括为“只读 PRIMARY”，那是旧描述。当前实现中 `GetSelectionText` 与 `CaptureSelectionTarget` 共用 `readSelectionText`：有效 surrounding 选区优先，其后才是 PRIMARY 探针（`ext-data-control-v1`）；探针明确当前无选区/无 text mime 时返回空，不回退可能过期的缓存；只有探针不可用或读取失败时才回退 clipboard addon 的 PRIMARY 缓存。`CaptureFocusedSelectionTarget` 只接受当前聚焦上下文的 surrounding 选区，不读 PRIMARY。
- 信号（Fcitx5 → OpenLess）：`DictationKeyEvent(sym, states, isPress)`、`DictationKeyCombined(...)`、`QaShortcutEvent`、`QuickNoteEvent`、`SelectionPolishEvent`、`TranslationModifierEvent`、`SwitchStyleEvent`、`SkipAutoStyleEvent`、`OpenAppEvent`、`LessComputerEvent`/`LessComputerCombinedEvent`/`LessComputerPanelEvent`/`LessComputerQuickEvent`、`StylePackHotkeyEvent`。主机只接受来自当前 `org.fcitx.Fcitx5` 所属进程、`/openless` 路径的信号；所有者变化后旧持有的代际会失效，不凭空制造一次按键，也不重启/切换输入法。
- 敏感输入与焦点：插件在 `PasswordOrSensitive` 上下文上拒绝捕获/提交（包括旧的无票 `CommitText`），也不会为了写入而改变焦点；`CommitText` 在无焦点上下文时返回 `false` 而不是崩溃。
- `CommitLocalDictationTarget` 只用于本地普通口述的最终稿。在同一个 Fcitx 事件中检查当前焦点并提交。切换输入框或移动光标后，原目标仍需有效，新旧程序都须允许跟随，新目标须提供有效且未选中文字的光标位置。不会跟随到密码框或终端。新主机与新插件应配套使用；通信结果不明时不重复提交。远程输入、选区操作和素材交付不使用这个跟随路径。
- `CommitDictationTarget` 的拒绝条件（返回 `false`，只记录固定原因码，**不记录 ticket、程序名、偏移或正文**）：

| 原因码 | 含义 |
| --- | --- |
| `target_missing` | 票据不存在/已被释放/目标上下文已销毁 |
| `sensitive` | 目标当前为密码或敏感输入上下文 |
| `snapshot_missing` | 没有捕获时的初始位置快照 |
| `surrounding_lost` | 提交时 surrounding-text 变为无效，而捕获时有效 |
| `surrounding_appeared` | 捕获时无 surrounding-text，提交时出现了 |
| `surrounding_changed` | surrounding 文本本身发生变化 |
| `range_changed` | surrounding 仍有效但光标/锚点范围变化 |
| `payload_too_large` | 超过 256 KiB |
| `payload_nul` | 文本含 NUL |
| `payload_invalid_utf8` | 不是合法 UTF-8 |

插件以 Warn 级别记录 `CommitDictationTarget rejected: <原因>`。主机把插件的 `false` 统一映射为目标不可用/`InvalidState`；用户看到的可能是通用“目标不可用”提示。**这条日志只在 Fcitx5 的日志输出里**（通常是 Fcitx5 的标准错误/日志；是否落到 journal 取决于启动方式）。不要把“没有看到日志”当成“没有拒绝”；反之，不要为了复现去主动改焦点或重启他人输入法。

- 流式行为：Fcitx5 提交路由 `supports_streaming=false`；不把中间转写或反复修订的文本写进编辑器，只提交最终稿一次。插件不会将提交内容写入日志；不要开启包含正文的跟踪。
- **应用输入框**：打开「设置 → 高级 → 文字插入 → 实时原文显示在输入框」，关闭「稳定模式（先录音后识别）」。升级后主程序和 Fcitx5 都要加载新版。需要 Fcitx5 为首个可用路由、应用支持行内预编辑和有效的未选中光标。临时文字可被新识别替换；失焦或取消时清掉自己的组合文字，不覆盖其他输入法。密码框、终端、已有选区等不会显示。
- **悬浮预览**：「显示流式原文」控制胶囊，不代替上述输入框开关。在线引擎需返回中间结果；离线 Sherpa 在需要时用独立识别器估计最近 6 秒，每新增至少 1 秒音频才尝试刷新，最终识别仍用完整录音。智谱等停止后才上传的接口录音中没有中间文字；不会为预览额外上传。
- **历史复制**：列表、详情、历史版本和批量原文均由系统剪贴板后端确认；连续点击时旧请求不会覆盖新请求。它与听写失败后自动复制无关。
- 现有诊断缺口：`CommitDictationTarget` 的公开返回仍是 `bool`；细节只有上述固定原因码。不要因为主机提示笼统就放宽连续性/敏感检查。

### 2.4 选区、剪贴板与材料

- **选区来源优先级**默认：`fcitx5 → atSpi2 → primary`（`foreignToplevel` 不携带选区文本，规范化时会被剔除；不要把它当文字来源）。`capture_target` 对 Fcitx5/AT-SPI 逐个尝试，空文本会继续尝试下一条；PRIMARY 只在工具可读且非空时采用。
- **选区替换不会自动复制回剪贴板**：如果 Fcitx5/AT-SPI 替换失败（非 `OutcomeUnknown`），旧行为会 `copy_to_system_clipboard` 并返回 `CopiedFallback`；当前已移除——替换失败即返回错误（例如 Fcitx5 选区失败或只读 PRIMARY 时返回明确的 `Unsupported`/“使用复制动作复制结果”）。`OutcomeUnknown` 仍按不可重试处理。
- **PRIMARY 是只读来源**：从 `wl-paste --primary`（Wayland）或 `xclip`/`xsel`（X11）读取。即使读取成功，也不能借它替换；需要复制结果时请用显式复制动作。
- **系统剪贴板候选顺序**（设置/状态里的 `clipboardFallback` 名字是兼容字段，不代表自动回退）：
  1. 有 `WAYLAND_DISPLAY`：`wl-copy`；
  2. 有 `DISPLAY`：`xclip`，然后 `xsel`；
  3. Fcitx5 插件已加载：经插件 `SetClipboardText` 或 clipboard addon；
  4. 候选外部工具/Fcitx5 都失败后，代码还会尝试内部 Native clipboard 路径（仅部分材料交付/实现路径），但不是外部工具替代品。
  外部工具（`wl-clipboard` 的 `wl-copy`/`wl-paste`、`xclip`、`xsel`）**不会自动安装**；状态中的 `clipboardBackendStatus[].toolPresent` 只表示 PATH 中可执行文件存在，不表示权限、合成器连接或写入一定成功。
- **材料交付**：图片/文本等参考材料走 `BeginMaterialDelivery` 等独立票与校验；当图片写入/选区范围失效时，可能回退为复制文本到剪贴板（这是材料交付路径，不是普通听写目标失败的自动回退）。

### 2.5 从手机发送文字到 Linux

1. 电脑和手机接入同一可信局域网。在电脑设置的手机页面启用远程输入，显示配对二维码。二维码含临时配对码，请勿截图分享。手机端需使用支持文字输入的客户端，旧版远程麦克风连接不等于键盘已连接。
2. 安卓打开「输入与语音 → 连接电脑」扫码，或手动填写电脑界面所示的 IP、端口、六位配对码和完整 CA 指纹。鸿蒙从「输入到电脑」添加电脑，扫码配对。不记住电脑时，可直接在配对页的临时会话里发送；记住后才可从鸿蒙键盘重连。若校验失败，请从当前电脑重新扫码，不要跳过证书校验。
3. 在 Linux 普通文本编辑器中新建空白文档，将光标留在可编辑区域，确认 Fcitx5 插件已加载。在手机专用输入框内输入一行测试文字，点「发送」，同时检查手机回执和文档是否只新增了一次文字。不会自动转发手机上其他输入框的内容。

仅接受非空单行文字（不超过 4096 个 UTF-8 字节）。服务只使用 Fcitx5 聚焦目标，不向已识别的终端、敏感程序或无法确认的目标写入，也不退回剪贴板、模拟按键或命令。被拒绝时先检查焦点、插件、设备授权及采音状态。提示未确认时，请先检查文档，**不要立即再次发送**：第二次手动发送是新请求，可能重复上屏。

协议排查：WSS `/ws` 在 `hello` 与认证成功的 `auth` 中协商 `commit_text: true`。客户端发送 `commit_text`（`id`、`text`），只把同 ID 的 `commit_text_ack` 且 `ok: true` 视为成功。运行中的服务按来源 IP 和 ID 去重 10 分钟，包括结果未知的提交。排障时不要提供正文、二维码或配对码。

## 3. 兼容矩阵

以下矩阵区分“代码路径存在”和“本轮实际验证过”。CI 冒烟的环境是 Ubuntu 类 runner：X11 用 Xvfb + Openbox；Wayland 用 headless Sway；另有本地私有会话在 KDE Wayland 下用 GTK3 的 X11 后端编辑器和真实打包插件做过插入验证。**GNOME Wayland、Hyprland/Niri 原生会话、IBus 实际选中、RemoteDesktop 真实授权等尚未由本轮实机逐项覆盖。**

| 环境 | 会话/显示 | 悬浮窗 | 全局热键 | 文本插入 | 选区/剪贴板 | 说明/状态 |
| --- | --- | --- | --- | --- | --- | --- |
| Ubuntu/Debian X11（含 Xfce 等任意 X11 WM） | `DISPLAY` 有值、无 Wayland | `X11Popup`（override-redirect、空输入区域） | 纯 X11 下 `XGrabKey` 始终启动；Fcitx5 热键同时可用 | Fcitx5 → RemoteDesktop → AT-SPI → IBus；无 Fcitx5/IBus 时主要靠 AT-SPI 等条件 | `xclip`/`xsel` 为外部候选工具；AT-SPI/PRIMARY | 条件支持；CI 的 Xvfb+Openbox 冒烟覆盖启动/胶囊/无障碍/关闭重开 |
| KDE Plasma Wayland | `WAYLAND_DISPLAY` 有值 | 合成器提供 layer-shell 时为 `WaylandLayerShell`，否则 `xdg_toplevel`（不使用 XWayland） | Fcitx5 + GlobalShortcuts Portal（仅当 Fcitx5 热键未注册时自动请求授权）；不启动 X11 `XGrabKey` | Fcitx5 为主；RemoteDesktop/AT-SPI/IBus 按条件 | Wayland 用 `wl-copy`/`wl-paste`（若安装）；无 X11 根焦点推断 | 条件支持；X11 后端编辑器在 Wayland 下已做过私有会话插入实测（历史修订，见第 9 节）；原生 Wayland 应用需逐应用验证 |
| GNOME (Mutter) Wayland | 无 layer-shell（通常） | `WaylandXdgToplevel`（无边框、不抢焦点） | Fcitx5 或 GlobalShortcuts Portal（若 portal 实现且无 Fcitx5 热键）；不依赖 GNOME Shell 扩展 | Fcitx5 / AT-SPI / IBus / RemoteDesktop 按条件 | 同 Wayland；活动应用依赖 `org.gnome.Shell.Introspect`（若当前用户被允许）或 AT-SPI/Fcitx5 回退 | 条件支持/未验证；不安装 GNOME Shell 扩展，Introspect 被拒绝时需靠后续来源 |
| Sway / Hyprland / Niri (wlroots 系) | Wayland | 通常 `WaylandLayerShell`（提供 layer-shell） | Fcitx5 或 XDG GlobalShortcuts Portal；活动应用可由 `swaymsg`/`hyprctl`/`niri` 探针读取（有超限与 250 ms 预算） | 同 Wayland 条件 | 同 Wayland | 条件支持/未验证；需要 `xdg-desktop-portal` 实现（若用 Portal）或 Fcitx5/CLI 路径 |
| 纯 X11 的 XWayland 应用 | 桌面是 Wayland 时，`DISPLAY` 也可能存在 | 仍走 Wayland 后端，不会选 XWayland popup | 不因存在 `DISPLAY` 就在 Wayland 下启动 X11 根窗口热键 | 应用本身可能是 XWayland 客户端，但注入走上面四条路由 | 选区按 Wayland 环境优先；不要依赖 X11 根焦点 | 条件支持；XWayland 的 X11 根焦点在 Wayland 会话中不用于推断焦点 |
| 无显示/TTY/SSH/系统服务 | 无 `WAYLAND_DISPLAY`/`DISPLAY` | 不显示（`Unavailable`） | 控制套接字/CLI；**热键线程仍会启动**：Fcitx5 监听与纯 X11 `XGrabKey`（若对应服务/显示可用）；Wayland Portal 需要 Wayland+D-Bus 且 Fcitx5 热键未注册才会自动请求 | 依赖外部 Fcitx5/IBus/显式启用的后端；无界面启动不会自动启用 AT-SPI（需显式控制命令） | 剪贴板外部工具通常不可用 | CLI/无界面模式；听写与 `ctl dictate --tty` 可用，详见 CLI 文档 |
| CLI 版位于桌面会话 | 后端为 headless，不创建 GPUI/托盘 | 无 | **热键线程仍启动**（Fcitx5/Portal/纯 X11，按会话条件）；无托盘/GUI 事件 | 取决于你是否另行启用/服务是否可用；无界面启动不做插件准备/AT-SPI 自动启用探测 | 取决于环境 | 条件支持；需要插入文字时优先用 UI 版或显式启用相应后端 |

补充：

- **不安装合成器扩展/脚本**：无 GNOME Shell 扩展、无 KWin/Sway 脚本；活动应用识别只用既有 D-Bus/命令/AT-SPI/Fcitx5 来源与 `ext-foreign-toplevel-list-v1`（仅在有唯一非 OpenLess 顶层时作保守回退，绝不猜焦点）。
- **无界面不关闭热键线程**：`--headless`/CLI 版只关闭托盘、GPUI 与桌面启动探测（插件核对、AT-SPI 自动启用、IBus/RemoteDesktop 状态查询）；`hotkeys::spawn` 仍会创建 Fcitx5/X11/Portal 监听并按偏好注册快捷键。无界面下按选区快捷键会直接启动选区润色并在预览阶段自动确认，不显示预览 UI。不要写“无界面没有全局快捷键监听”。
- **无自研 Wayland 协议注入**：Wayland 下的全局快捷键走 XDG GlobalShortcuts Portal 或 Fcitx5 插件；文字插入走 Fcitx5/IBus/RemoteDesktop/AT-SPI，不通过发送合成 X11 按键到 Wayland。
- **Fcitx5 与 IBus 二选一**：OpenLess 既不会自动注册 IBus 引擎，也不会切换当前输入法或输入法组。不要在没有理解冲突的情况下同时把 Fcitx5 和 IBus 都设为活动输入法框架；具体桌面如何切换输入法由用户/发行版配置决定。
- **X11 根窗口回退**：Wayland 会话里即使 `DISPLAY` 存在（XWayland），活动窗口识别也不会拿 XWayland 的陈旧根焦点当真实焦点；悬浮窗也不会退化到 XWayland。
- **打包/发行版依赖**：UI 版 DEB/RPM 依赖 Fcitx5 与 D-Bus 模块（以及音频/图形/输入库），推荐 Python GI + IBus 绑定（用于显式 IBus 路径）、字体、Vulkan 驱动等；CLI 版依赖精简（libc、stdlib、ALSA/Pulse/PipeWire、D-Bus 等），不含 Fcitx 插件和 GUI 库。安装/卸载脚本不重启 OpenLess 或 Fcitx5、不切输入法、不设系统默认。详见 `openless-all/linux/scripts/package-linux.sh` 与 `verify-linux-host-packages.sh`。

## 4. 输入法选择、Fcitx5 插件与重载时序

### 4.1 选择权在用户

- UI 包会安装 Fcitx5 插件，但**不会把 Fcitx5 设为系统输入法**，也不会在无 Fcitx5 时启动它。系统输入法框架、当前输入法组和引擎由用户在桌面/发行版设置中选择。
- **Fcitx5 路径**：用户先把 Fcitx5 设为输入法（发行版工具/会话配置），再确保 OpenLess 附加组件在 Fcitx5 中启用。插件是普通 Fcitx5 addon（`OnDemand=False`，依赖 `core` 与 `dbus`），无需切换到某个特定 OpenLess 引擎；它通过热键信号/目标票在 Fcitx5 的输入上下文上工作。
- **IBus 路径**：需要在 OpenLess 设置/控制命令里显式启用 IBus（`enable_linux_ibus`），随后在 IBus 首选项里选择 **OpenLess** 引擎。OpenLess 不会自动注册成默认 IBus 引擎，也不会在注册后替你切换引擎；没有显式选择时 IBus 插入路由返回不可用。IBus 桥需要 `/usr/bin/python3` 以及 GI/IBus 绑定（Debian 推荐 `python3-gi`、`gir1.2-ibus-1.0`）。
- 启动流程**不会**自动注册 IBus 或自动恢复 RemoteDesktop 授权；这两件事在启动探测中被有意跳过，避免抢走 Fcitx5 的焦点/并发弹 90 秒授权对话框。

### 4.2 插件安装位置与查找顺序

- 系统位置（包管理器安装）：`/usr/share/fcitx5/addon/openless.conf`、`/usr/lib/x86_64-linux-gnu/fcitx5/libopenless.so`（DEB）或 `/usr/lib64/fcitx5/libopenless.so`（RPM）。其它架构/发行版目录由代码搜索 `/usr/lib*/fcitx5`、`/usr/lib/fcitx5`、`/usr/lib64/fcitx5`、`/usr/local/lib/fcitx5` 等。
- 用户位置（兼容旧安装/手工安装）：`~/.local/lib/fcitx5/libopenless.so` 与 `~/.local/share/fcitx5/addon/openless.conf`。
- 系统包优先于用户副本：启动时若系统插件存在，检测到用户目录里同名副本（会遮蔽系统插件）会尝试移除该用户副本，并记录日志；`/usr/local` 下的陈旧手工插件如果内容指纹与当前不同，也会尝试移除并记录警告。因此不要手工往这些目录再放一份旧版插件；升级后若加载了旧行为，先检查是否存在历史手工副本。
- 插件构建依赖（`openless-all/linux/fcitx5-plugin/CMakeLists.txt`）：CMake ≥ 3.12、C++20、Fcitx5Core/Fcitx5Utils/Fcitx5Module（DBus、Clipboard）、Wayland client 开发库、`wayland-scanner`。`libopenless.so` 始终链接 Wayland client（用于 `ext-data-control-v1` 选区探针）。Fcitx5 ≥ 5.1.16 时使用 `setClipboardV2` 签名，旧版本使用传统 `setClipboard` 签名（Ubuntu 24.04 一类较旧 Fcitx5 走旧分支）。本分支的 CMake CTest 包含 `input_target_contract` 与 `hotkey_match_contract`。
- 状态查询的安全入口：`printf '%s' '{}' | openless ctl config call get_linux_input_plugin_status`，返回 `installed`、`daemonRunning`、`loaded`、`insertionReady`、`hotkeysReady`、`metadataReady`。其中 `installed` 只说明文件存在；`daemonRunning` 说明会话总线上有 `org.fcitx.Fcitx5`；`loaded` 说明 `/openless` 接口可自省到；`insertionReady` 要求 `CaptureFocusedDictationTarget` + `CommitDictationTarget` 存在；`hotkeysReady` 是更严格的热键方法/信号清单，仅作为诊断（热键运行时的就绪门控用 `loaded`）。

### 4.3 插件更新后的实际重载/恢复时序

安装包和升级脚本本身**不重启任何服务，不查询用户会话**（postinst/postrm 仅退出 0）。自动核对发生在应用启动的桌面探测阶段，且**只针对当前会话里已经在运行的 Fcitx5**（Fcitx5 没运行就不会启动它）：

1. 若 Fcitx5 正在运行，应用核对已安装插件指纹（`<data-dir>/fcitx5-plugin.sha256`）和 Fcitx5 进程实际加载的插件路径/内容（`/proc/<pid>/maps`），并比较插件文件 mtime 与 Fcitx5 启动时间。
2. 若记录内容变化、插件比正在运行的 Fcitx5 新，或 Fcitx5 持有不同副本，日志记录 `[fcitx] addon ... fingerprint=... loaded=... recorded=... newer_than_daemon=...`，类别为 `ContentChanged` / `NewerThanDaemon` / `DaemonHoldsOtherCopy` 之一（日志文本只展示截断指纹）。
3. 先尝试**只重载 OpenLess addon**：通过 Fcitx5 控制器 `SetAddonsState` 把 `openless` 禁/启，等待接口消失/重新出现（各至多约 2 秒）。成功时日志为 `[fcitx] reloaded only the OpenLess addon`；此时不会重启 Fcitx5，也不会改输入法。
4. 若只重载超时/失败，记录 `OpenLess addon-only reload failed; trying a graceful fcitx5 restart`，并尝试通过 Fcitx5 控制器 `Restart` 优雅重启（若不可用则回退到脱离的 `fcitx5 -r`）。**会话明确禁止 Fcitx5 自替换时（`CanRestart=false`）不强杀/不重启**，沿用当前插件副本，并记录下次 Fcitx5 启动才会加载新插件。
5. 仅优雅重启时，尝试恢复重启前捕获的输入法选择：先等新的 D-Bus 所有者出现（至多约 15 秒）；之后 2 秒窗口、每 100 ms 轮询。只有观察到**同组**且**连续一致**的空回落或 `keyboard-*` 回落时，才用 `SetCurrentIM` 重试原方法（最多 5 次）；一旦观察到用户切到其它方法、其它组或稳定新选择立即停止。**不会调用 `SwitchInputMethodGroup` 强切组**，也不能保证恢复成功。最后失败记录 `[fcitx] input method restore unconfirmed after N attempts`。
6. 重启窗口内，Fcitx5 D-Bus 暂时不可用可能导致 `registration FAILED ... fcitx5 DBus service is unavailable`、`deferred hotkey registration failed` 等日志；在正常重启场景中随后 2 秒左右会重新注册成功，这是**瞬态**，不代表日常热键持续损坏。若日志在数秒后仍无重新注册成功，再按热键问题排查。

注意：

- 该自动核对是应用启动时触发的，不是安装完成即热更新。如果应用启动时 Fcitx5 没在运行，应用不会拉起它；之后 Fcitx5 自己启动时会直接从已安装文件加载插件（不经过 OpenLess 的重载流程）。若应用与 Fcitx5 都一直在跑且 Fcitx5 持有旧副本，新插件要到下次应用启动核对或你手动重启 Fcitx5 后才生效；热键监听线程会每 2 秒尝试重连 Fcitx5，但不会自动启动它。
- 更新后如果输入法选择/输入法组变了，这是上述**尽力恢复失败**的结果；请手动在输入法设置里选回所需输入法。不要把历史文档里的“绝不会改输入法”当作保证。
- 不要为触发重载而反复开关记录、重启 Fcitx5 或强杀进程；先看 `get_linux_input_plugin_status` 和日志类别。

## 5. 音频、设备订阅与录音周边行为

### 5.1 采集与设备选择

- **采集后端顺序**：CPAL（随仓库的 Linux 版）按 `pipewire → pulseaudio → alsa` 尝试；某个 host/设备失败会继续尝试下一个（权限拒绝除外）。录音按接近源采样率捕获，再降成内部单声道 16 kHz s16le 供 ASR；原始采样写入 `raw` 归档（会话有录音保存需求时，WAV 写在数据目录对应记录附近；具体以历史/记录策略为准）。
- **麦克风枚举**：优先 CPAL 输入设备；同时参考 `pactl list sources`/`pactl get-default-source` 与 `wpctl inspect @DEFAULT_AUDIO_SOURCE@` 过滤/标注默认设备。名称中含 `.monitor`、`monitor of`、`loopback` 等回采/监视源的输入被过滤掉，不作为麦克风可选。`openless ctl mics` 使用同一枚举。
- **选择麦克风**：`openless ctl mic <name|default>`；偏好按名称保存在偏好中，空值即系统默认。选中的设备不存在时回退默认输入；重新插入同名设备或在 UI 重新选择以更新。麦克风权限在 Linux 上没有 TCC 式弹窗：设备打开成功即已授权，设备不存在为 `NoDevice`。
- **设备变化订阅**：常驻进程在后台持有最多三个订阅源：
  1. `pw-metadata --monitor --name default`（PipeWire 默认设备变化）；
  2. `pactl subscribe`（PulseAudio server/source/sink 事件）；
  3. 对 `/dev/snd` 的 inotify（热插拔/属性变化）。
  只有与默认源/sink 相关或事件类型匹配的行才会触发重新枚举；若工具缺失/启动失败，其他订阅与 inotify 继续工作，**不会自动重启失败订阅**。线程每 500 ms 检查一次事件，并在最多每 5 秒做一次兜底重新枚举；枚举结果名称集合变化时发布 `MicrophoneDevicesChanged` 事件（仅设备数量变化时日志 `[linux] 麦克风设备变化：N 个`，不打印设备名）。
  正常退出（桌面壳/无界面收到退出信号或 `ctl quit`）会取消并等待观察线程结束，销毁订阅对象时 kill 并回收 `pw-metadata`/`pactl` 子进程。**强制杀死、崩溃或旧版本可能遗留** `pactl subscribe`/`pw-metadata` 订阅子进程；新版本不会主动清理旧遗留进程，必要时由用户确认归属后自行结束。

### 5.2 录音期间的自动行为：优先静音，失败时才尝试暂停

关闭录音静音时，OpenLess 不主动暂停播放器。开启时先尝试静音输出；成功或原本已静音时，播放器继续运行，不发送暂停命令。

- **MPRIS 媒体暂停/续播**（仅在请求静音且静音失败时尝试）：
  - 开始：枚举 `org.mpris.MediaPlayer2.*` 名字（每次最多 16 个，按所有者去重），只处理 `CanControl=true`、当前为 `Playing`、`CanPause=true` 且 `CanPlay=true` 的播放器；安装监听后再次确认仍为 `Playing`，才发送 `Pause`。`Pause` 的结果是异步的：即使录音随后停止，仍会在最长约 300 ms 内继续确认；只有实际观察到 `PlaybackStatus=Paused` 才记为本次暂停（`acknowledged`），未确认或状态不符合的不参与恢复。
  - **满足哪些条件才续播**：录音租约全部释放（没有活动录音）、会话未被登录锁/休眠/失活围栏（`capture_blocked` 为假）、播放器 D-Bus 所有者仍是暂停前那一个、读取到仍为 `Paused`，**并且**暂停确认后没有发生任何撤销信号。程序会先排空/处理队列中的 PropertiesChanged、Seeked 等信号（总线出错或信号洪泛时保守放弃）。满足时只调用 `Play` 恢复原播放器；不会调用 Next/Previous/OpenUri/SetPosition 等，不会切换曲目或播放列表。
  - **哪些情况不恢复**：原本就暂停的播放器不会被启动。录音期间如果播放器更换所有者、发出跳转信号（`Seeked`）、报告属性失效（`invalidated` 非空）或更新曲目信息（`Metadata`）等其他属性，OpenLess 会放弃续播。`PlaybackStatus` 只接受首次预期的 `Paused` 通知；之后再次报告播放状态，也会撤销续播。
  - **通知例外**：播放器刷新 `Position`、`CanPlay`、`CanPause`、`CanSeek`、`CanGoNext`、`CanGoPrevious` 不会因此取消续播。停止录音时即释放媒体租约；恢复期间若又开始需要暂停的录音，未完成的恢复任务延后处理。
  - 因此“播放器停在暂停、没有自动续播”**不能仅凭现象归因**：它可能是上述任一撤销条件触发，也可能与旧版能力/属性通知误判、短录音与异步暂停确认的时序竞态有关，无法从“结果停住”倒推具体原因。需要继续播放时，直接手动播放即可；不要用“自动切歌”或“强制恢复所有播放器”来理解此功能。
- **录音时静音输出**（偏好 `mute_during_recording` 开启时才启用）：录音开始会读取默认输出（优先 `wpctl` 的 `@DEFAULT_AUDIO_SINK@`，否则 `pactl` 的默认 sink），只对**本次之前没有静音**的 sink 执行静音（`wpctl set-mute`/`pactl set-sink-mute`），并为同一 sink 维护进程内引用计数：重叠录音共用同一次静音/恢复。
  - **恢复只针对本次拥有（changed）的静音**：预先已静音的输出不会被解除；计数归零且本次确实改过静音时，先读回状态，必要时重试解除（最多 3 次），仍失败/无法读取才记录 `[audio-mute] restore output mute failed: ...`（不会去改别的 sink）。
  - 静音失败只记 `[audio-mute] failed to mute output; capture continues` 并继续录音，不阻止采集；`mute_during_recording=false` 时不会执行这段逻辑。
- **提示音（cues）**：录音/终端听写使用本地 PCM 提示音；终端安静听写默认需要开始提示音播完才开始采集（`--no-cues` 可显式关闭）。提示音实现依赖 CPAL 输出设备；没有输出设备或失败时，普通桌面录音仍可继续，终端安静模式则会拒绝开始（除非 `--no-cues`）。
- **扬声器回采/回声参考（AEC 参考）**：仅当平台回声消除未启用、增强已启用、AEC 模式非 `Off` 且参考设备配置不是 `off` 时，才会在可用时额外开一路回采输入；参考不可用日志 `[aec] speaker reference unavailable; continuing without it`，主采集继续。它失败不会阻止录音。
- **声学/输入故障区分**：`microphone audio stalled` 是采集进度超时（不是静音/静音判定）；`Volume stayed below threshold for ten seconds`、`Recording sustained above threshold then stopped after 15 seconds below` 是终端静音策略（见 CLI 文档），不要与“麦克风无设备”混淆。

## 6. 云端模型、本地模型与相关错误

### 6.1 管线与渠道

- 识别/润色管线由 Core 的渠道配置决定：传统模式 = ASR 渠道（再按需调用 LLM 润色/翻译）；多模态模式 = Omni 单模型（输入音频，直接产出整理后的文本）；另有 DeepSeek 大统一入口（按官网配置）。**首选项决定启用哪些渠道、当前 active provider 决定实际请求**；UI 的“AI 服务与模型”与 `openless ctl config call list_channels ...` 访问同一后端。
- 内置服务商类型随代码在 `openless-all/app/crates/openless-core/src/provider_rules.rs` 的 `ASR_PROVIDER_TYPES`、`LLM_PROVIDER_TYPES`、`OMNI_PROVIDER_TYPES` 定义。本文编写时的类型 ID 为：
  - ASR：`volcengine`、`elevenlabs`、`bailian`、`bailian-qwen3-realtime`、`bailian-fun-asr-flash`、`siliconflow`、`stepfun`、`zhipu`、`minimax`、`groq`、`whisper`、`deepseek`、`openrouter`、`orcarouter`、`zenmux`、`openai-compatible`、`xiaomi-mimo-asr`、`iflytek`、`tencent-cloud`、`gemini`、`foundry-local-whisper`、`local-whisper`、`sherpa-onnx-local`、`experimental-textstream`、`experimental-sensevoice`、`experimental-embedding-gemma`、`local-qwen3-mlx`、`local-qwen3-c`、`local-qwen3`、`apple-speech`。
  - LLM：`ark`、`deepseek`、`siliconflow`、`atlascloud`、`openai`、`gemini`、`codex_oauth`、`chatgpt_siwc`、`mimo`、`cometapi`、`openrouterFree`、`requesty`、`api-route`、`orcarouter`、`alibabaCoding`、`codingPlanX`、`minimax`、`stepfun`、`opencode`、`tencentTokenHub`、`lmstudio`、`ollama`、`custom`、`custom_responses`、`custom_messages`。
  - Omni：`openai`、`openai-realtime`、`dashscope-realtime`、`dashscope-realtime-legacy`、`gemini`、`dashscope-omni`、`custom`。
  其中有些是跨平台/实验/本地类型；在 Linux 上本地识别只支持 Sherpa-ONNX（见 6.2），`foundry-local-whisper`、`local-whisper`、`local-qwen3*`、`apple-speech` 等 Linux 本地运行时不可用。**不要依赖手工抄写这份列表做长期兼容判断**；用设置页或 `printf '%s' '{"kind":"asr"}' | openless ctl config call list_provider_descriptors`（`kind` 可取 `asr`/`llm`/`omni`）查询当前内置描述。
- 云模型调用需要显式配置渠道与凭据。凭据仅存于 Secret Service（系统 Keyring）或显式绑定的 systemd 主机密钥加密存储；没有环境变量、明文文件或云端密码回退。绑定关系、迁移与解锁见 CLI 文档“凭据与配置”节。`plain` 是 D-Bus Secret Service 的会话加密算法名，不是明文落盘。
- 本地**网络端点**模型：`ollama`、`lmstudio` 等 LLM 类型是用户配置的本地/自建 OpenAI 兼容端点（取决于用户填写的 endpoint/模型/API key 策略），不是内置在 OpenLess 进程里的本地 LLM；ASR 列表中的 `local-qwen3-mlx` 等 Apple/MLX 引擎在 Linux 不支持（能力矩阵中 `supports_local_qwen3_mlx=false`）。

### 6.2 Linux 本地 ASR（Sherpa-ONNX CPU）

- Linux 只支持 **Sherpa-ONNX CPU** 本地识别（`openless-all/linux/host/src/local_asr.rs` 固定 `LocalAsrRuntime::SherpaOnnx`，并校验目标运行时）；Foundry/Apple/MLX 等平台运行时会返回不支持。编译特性 `local-asr` 在 Linux x86_64/aarch64 可用；当前打包脚本只产出 x86_64 包。
- 内置模型目录（`openless-all/app/crates/openless-core/src/model_store.rs` 的 Sherpa 条目；具体可用型号以目录/运行库输出为准）包括：
  - `sense-voice-small-zh`：SenseVoice Small，zh/en/ja/ko/yue，offline；
  - `paraformer-zh`：Paraformer 中文，offline；
  - `zipformer-bilingual-zh-en-streaming`：Zipformer 中英流式（online），用于流式/唤醒等流式识别；
  - `whisper-small-multi`、`whisper-large-v3-multi`：Sherpa 格式的 Whisper 多语种；
  - `qwen3-asr-0.6b-int8`：Qwen3-ASR 0.6B INT8 归档模型（多语种）。
  - 具体可用型号以 `sherpa_onnx_asr_catalog`/`local_asr_list_models` 输出为准；不要承诺目录之外的模型。
- 模型由 `local_asr_*` / `sherpa_onnx_asr_*` 控制命令和 UI 的本地模型页管理：`catalog`/`list_models`、`fetch_remote_info`（可选镜像 `huggingface`、`hf-mirror`、`modelscope`、`github-release`）、`download_model`、`cancel_download`、`delete_model`、`cleanup_incomplete`、`set_active_model`、`prepare`、`status`、`test_model`/`test_channel` 等（见 `openless-all/linux/runtime/src/local_asr.rs` 的 `COMMANDS`，两条命令族共用同一 Linux 引擎，参数名不同）。需要显式下载模型并选择；模型文件/运行库缺失时请求会报错或提示准备，不会凭空启用。
- 运行库：`sherpa_engine_*` 命令用于查询/准备固定版本（`v1.13.8`）的 Sherpa/ONNX 运行库（`sherpa_engine_status`、`sherpa_engine_prepare`、`sherpa_engine_cancel`、`sherpa_engine_delete`）；代码校验固定库的 SHA-256，版本不匹配不会加载。打包时若设置了 `OPENLESS_SHERPA_RUNTIME_DIR` 会随 UI 包携带，否则首次使用/准备时下载。
- 验证边界：Linux 本地 ASR 有单测与模型目录/下载/运行库校验测试，但本轮没有在真实麦克风与完整音频上做端到端听写验证；不要把“引擎存在”写成“离线听写已完成端到端验收”。

### 6.3 Omni 提示词回显保护与空输出

- Omni 模式下，最终输出会经过提示词回显检测（`PromptEcho`）。非纯转写模式下，清洗/翻译源若命中（例如返回了整段或近似整段的系统/用户提示词），会主动拦截而不是插入：
  - 日志 Warn：`[omni] reply repeats the prompt; nothing is inserted`；
  - 用户可见错误：“Omni 返回的内容疑似重复提示词，已拦截。请重新听写；若反复出现，请切换模型。”
- 空输出（`trim` 后为空）现在给出独立错误：“Omni 未返回有效文本。请检查麦克风输入后重新听写。”这是结果校验失败，不要与“服务端返回空 HTTP 响应”“回显保护误杀”混为一谈或重复计数。
- **纯转写模式**（`transcription_only`）跳过 Omni 的清洗与回显保护，直接输出原始 trim 文本；若只想核对语音内容，可先用仅转写模式重试，而不是关闭回显保护或修改提示词。翻译模式会检查翻译源与结果；不要把回显拦截当作模型服务端空输出。
- 排查数据只记录类别/时间（如是否出现 `[omni] reply repeats the prompt`），不要复制原始转写、提示词或返回体。

### 6.4 云同步的瞬态超时

- 同步传输创建时访问 `GET /v1/capabilities`（不是用户数据），连接超时 10 秒。当前实现仅对 `connect`/`timeout` 错误最多重试 2 次：延迟 300 ms、再 800 ms，即最多 3 次尝试；其他传输错误不重试。
- 日志类别：每次重试 Warn `[e2ee-transport] capabilities GET retry=N delay_ms=... connect=... timeout=...`；最终失败 Warn `capabilities GET failed retries=N ...`；重试后拿到合法响应 Info `capabilities GET recovered retries=N`；重试后响应解码失败 Warn `capabilities GET response failed retries=N`；普通请求失败 Warn `request failed: connect= timeout= status=...`；构造失败 Warn `[e2ee-token] Transport::new failed: ...`。
- 判读：偶发 `retry=1` 后出现 `recovered` 属瞬时网络抖动；出现 `failed` 或 `Transport::new failed` 是最终失败，检查网络/代理/DNS/服务可达性；不要读取或贴出同步配置、恢复令牌或云端正文。自动重试只覆盖能力探测，UI 显示失败后是否重试由用户操作/下一次同步触发。

## 7. 日志与只读自查

### 7.1 日志位置、轮转与级别

- 应用日志：`<data-dir>/logs/openless.log`，默认级别 `info`。启动时若文件超过 2 MiB 轮转为 `openless.log.1`，保留 `openless.log.1..3`（最多 3 个旧文件），旧于 3 的被丢弃。
- 级别来源（按优先级）：`OPENLESS_LOG` 环境变量 → `RUST_LOG` 环境变量 → `<data-dir>/logs/level` 文件 → 默认 `info`。环境变量/文件只在启动时读取；修改后需重启后端才生效。格式为 `debug` 或逗号分隔的 `target=level`，target 支持前缀匹配（如 `openless_core=debug,openless_linux_host=debug`）；`off/error/warn/info/debug/trace` 均有效。
- Fcitx5 插件的日志类别是 `openless`，经 Fcitx5 日志输出（不一定写入应用日志）；`CommitDictationTarget rejected: <原因码>`、`OpenLess plugin loaded`、`hotkey near miss` 等都在 Fcitx5 的日志通道。插件逐键跟踪：设置 fcitx5 进程环境 `OPENLESS_HOTKEY_TRACE=1`（或创建 `~/.config/fcitx5/openless-hotkey-trace`，5 秒内生效）会打印每键 `[trace] key sym=... states=...`；这是排障写入/改环境动作，用完请移除门标并重启 fcitx5，不属于只读自查。
- 导出：应用/控制命令 `export_error_log` 会把当前与轮转应用日志合并写入 `~/Downloads/<fileName>`（有写操作）；`openless ctl config get` 等不含凭据值。导出前删除个人路径/程序名等无关内容；公开问题中优先附计数与时间，而不是整份日志。

### 7.2 只读自查命令（先看这些，不要先重启）

以下命令只读取当前状态/日志，不启动守护进程、不重启 Fcitx5、不切换输入法。需要后端在运行时才有输出；后端未运行不代表故障，只是命令会提示无法连接。`jq` 为可选工具，没有时去掉管道并自行脱敏。

**A. 版本、会话与适配器状态**

```sh
# 只确认当前安装的版本；不修改包数据库
(dpkg-query -W -f='${Package} ${Version} ${Status}\n' openless openless-cli 2>/dev/null || true)
rpm -q openless openless-cli 2>/dev/null || true

# 状态摘要：去掉 socket 路径与凭据详情；保留布尔/类别
openless ctl status --json | jq '{
  ok, version, headless, session, presentation, sessionBusAvailable,
  dictationPhase, adapters, keyring
}'
```

判读要点：

- `session` 为 `wayland`/`x11`/`headless`，来自 `WAYLAND_DISPLAY`/`DISPLAY` 是否非空（不是从 `XDG_SESSION_TYPE` 推断）。
- `adapters.fcitx5` 仅在 `/openless` 接口自省成功时为 `true`；`atspiTextAccess` 是 AT-SPI 是否已启用（不等于任意应用都有可编辑目标）；`globalShortcutsPortal`、`x11Hotkeys`、`ibusEngine`、`remoteDesktopKeyboard` 同样只是各自适配器的状态，不代表已授权/已选中。
- `adapters.clipboardFallback` 是兼容命名的候选顺序；`clipboardBackendStatus` 的 `toolPresent` 只反映外部工具是否在 PATH 中，工具存在不等于写入成功。不要分享 `socket` 字段或个人路径。
- `keyring` 显示凭据库是否可用/已锁；它不包含密钥。不要打印 `credentials` 中可能含有的渠道/账户详情。

**B. 单项能力状态（全部在运行中的后端上只读查询）**

```sh
printf '%s' '{}' | openless ctl config call get_linux_input_plugin_status
printf '%s' '{}' | openless ctl config call get_linux_text_access_status
printf '%s' '{}' | openless ctl config call get_linux_ibus_status
printf '%s' '{}' | openless ctl config call get_linux_remote_desktop_status
printf '%s' '{}' | openless ctl config call get_linux_global_shortcuts_status
printf '%s' '{}' | openless ctl config call get_linux_capability_matrix
```

- 插件：`installed`（文件）、`daemonRunning`（会话总线所有者）、`loaded`（接口可自省）、`insertionReady`（有捕获/提交方法）、`hotkeysReady`（更严格的热键契约；环境/旧插件导致它暂时 `false` 不一定代表热键线程不能用，因为运行时以 `loaded` 为门控）、`metadataReady`。
- 文本访问：`enabled`、`targetAvailable`（可编辑目标）、`keyboardTargetAvailable`（键盘目标，供 RemoteDesktop/Synthetic）、`cursorContextAvailable`、`editObservationAvailable`；`streamingRawPreviewAvailable` 当前为 `false`。
- IBus：`registered`（桥已注册拿到组件）、`selected`（OpenLess 引擎正被选中）；未显式启用时可能两者皆 `false`，这不影响 Fcitx5/AT-SPI。
- RemoteDesktop：`enabled`（有活跃授权会话）、`authorizing`、`restoreTokenStored`（只表示保存了可复用令牌，**不表示当前已恢复会话**）、`requiresExplicitAuthorization: true`、`lastAttemptFailed`。
- 全局快捷键：`enabled`（Portal 会话存活）、`authorizing`、`reauthorizationRequired`、`recoveryReason`（如 `session_closed`/`bindings_changed`）、`shortcuts` 列表与 `error`。`enabled=false` 不等于没有快捷键：Fcitx5 插件、纯 X11 监听或 CLI 快捷键仍可能工作。
- 能力矩阵：只做能力声明/探针，不会为目标申请授权、不会切换输入法；`probeState`/`available` 用于区分“已验证”“不可用”“失败”，`recommendedInsertion` 是基于探针的推荐。矩阵里的 `backendGroups.*` 中除当前选中项外的 `available: null` 是“未独立探测”，不是失败。

**C. 进程、会话总线与焦点只读查询**

```sh
# 只输出 PID 与进程名；不要输出完整命令行/环境
ps -u "$USER" -o pid=,comm= | awk '$2 ~ /^(openless|fcitx5|ibus-daemon)$/ {print}'

# 查询总线上是否已有 org.fcitx.Fcitx5（只问 bus daemon，不触发 D-Bus 激活）
dbus-send --session --print-reply --dest=org.freedesktop.DBus \
  /org/freedesktop/DBus org.freedesktop.DBus.GetNameOwner \
  string:org.fcitx.Fcitx5
```

`NameHasNoOwner` 表示当前会话没有运行中的 Fcitx5；这时 `openless` 不会去拉起它，也不会有 Fcitx5 插入路径。若有所有者，以步骤 B 的 `get_linux_input_plugin_status` 为准；不要用 `gdbus call`/`busctl` 直接向 `org.fcitx.Fcitx5` 发调用，以免工具自动激活服务或改状态。

**D. 日志计数（不打印正文）**

```sh
DATA="${OPENLESS_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/OpenLess}"
LOG="$DATA/logs/openless.log"

# 应用日志的类别计数（固定短语，不含转写/路径）
grep -o 'target unavailable\|the captured dictation target is unavailable\|Fcitx write result is unknown\|reloaded only the OpenLess addon\|OpenLess addon-only reload failed\|input method restore unconfirmed\|\[omni\] reply repeats the prompt' "$LOG" 2>/dev/null | sort | uniq -c

# Fcitx 插件原因码（若 Fcitx5 日志被 journald 捕获；没有输出不代表没有拒绝）
journalctl --user -q --since '2 hours ago' _COMM=fcitx5 2>/dev/null \
  | grep -o 'CommitDictationTarget rejected: [a-z_]*' | sort | uniq -c

# 云同步瞬态/最终失败计数
grep -o 'capabilities GET retry=[0-9]*\|capabilities GET recovered retries=[0-9]*\|capabilities GET failed retries=[0-9]*\|capabilities GET response failed retries=[0-9]*\|Transport::new failed' "$LOG" 2>/dev/null | sort | uniq -c
```

判读：

- 应用日志出现 `target unavailable` / `dictation target is unavailable`：说明最终提交没有写出文本（见第 8 节分诊）；具体原因看 Fcitx 插件原因码或 AT-SPI/IBus/RemoteDesktop 的条件。
- Fcitx 原因码只出现 `target_missing`/`sensitive`/`surrounding_*`/`range_changed` 等就按原因处理；若完全没有插件原因码但用户看到失败，可能走的是其它路由或日志未留存，不要臆断。
- `capabilities GET retry=1` 与 `recovered retries=1` 同时出现通常是瞬时抖动；`failed`/`Transport::new failed` 才是最终失败。
- `[omni] reply repeats the prompt` 出现即表示触发了回显保护；不要把同一时间的 Omni 空输出再统计成第二个独立故障。
- 日志可能包含应用名/程序名/本地路径等元数据；不要整段粘贴。Fcitx5 日志留存取决于启动方式（journald/标准输出/文件重定向），没有日志不等于正常。

**E. 麦克风/设备只读检查**

```sh
# 列表；human 输出有关联标记：* 当前选中，d 系统默认
openless ctl mics
# JSON 便于过滤；只保留名称/默认/选中，避免转发无关字段
openless ctl mics --json | jq '{ok, selected, microphones: [.microphones[] | {name, isDefault, selected}]}'

# 仅在确认是自己的进程后用于检查旧版本遗留订阅；先看再决定，不要批量 kill
pgrep -u "$USER" -a -x pactl | grep -w subscribe || true
pgrep -u "$USER" -a -x pw-metadata | grep -w -- '--monitor' || true
```

`mics` 列表不含监视源（`.monitor`/loopback）；若桌面能播放声音但没有可用麦克风，检查系统默认输入源是否被设为 monitor/回采，而不是把 OpenLess 的过滤当故障。`pactl`/`pw-metadata` 的遗留进程只可能在强杀/旧版/崩溃后出现；不要因为看到别的音频工具进程就中断它。

## 8. 排障手册（按现象分诊）

### 8.1 听写结束却没插入，提示目标不可用/`input_target_changed`

**常见原因（不能只凭现象断言是哪一项）**：会话开始时捕获的目标在提交前失效或 surrounding 变化。可见触发包括录音中切换窗口、关闭/重建输入框、目标应用失焦、目标变为密码/敏感输入、编辑器在转写期间改动 surrounding 文本或选区、应用不支持 surrounding-text 导致捕获快照无效后又在提交时变化、或直接发送到游戏/画布等没有可编辑目标的控件。

1. 先确认是否真的结束于插入阶段；用第 7.2 节命令看状态与原因码，不要先重发/自动重试。
2. 若 Fcitx 日志有固定原因码，按 2.3 的原因归类。`sensitive`/`target_missing`/`surrounding_*` 都是**安全门禁**，不是程序崩溃，也不应该为了“让它能写”而放宽校验。
3. 文本是否被保留：本次不会写入目标，不会自动改剪贴板；错误作为失败结果返回（历史中可能保留失败听写记录）。先看原字段再决定是否重新听写。
4. 处理：本机普通听写可切到另一个可确认光标的普通文本框；提交前取消不希望被替换的选区。无法提供光标位置的自绘控件或终端不保证能跟随，可改用显式 `ctl dictate` 终端输出。重试前先确认原文是否已写入，不要重放旧票。
5. 若 `target unavailable` 来自 AT-SPI/IBus/RemoteDesktop，按相应小节确认其可用性。旧版本曾在失败时自动复制到剪贴板；当前版本不会，这是刻意移除的行为，不要靠“以前会自动复制”来判断当前故障。

### 8.2 Fcitx5 插件未加载或热键没反应

- 先用 `openless ctl status --json` 与 `get_linux_input_plugin_status`：
  - `installed=false`：包内插件文件/配置缺失；UI 版重装包。注意 CLI 版本来就不含插件。
  - `installed=true`、`daemonRunning=false`：Fcitx5 没运行；OpenLess 不会拉起它。需要你启动/登录启用 Fcitx5，或在桌面设置里选 Fcitx5 输入法。
  - `daemonRunning=true`、`loaded=false`：Fcitx5 在运行但 OpenLess 插件未启用/加载失败。检查 Fcitx5 配置的附加组件里 OpenLess 是否启用；查 Fcitx5 日志。不要只看“有没有装 fcitx5 包”。
  - `loaded=true`、`insertionReady=false`：加载的是旧接口/不完整插件（缺少捕获/提交方法），不是当前期望版本；检查是否残留旧的手工副本。`hotkeysReady=false` 但 `loaded=true` 时，运行时仍会尝试以 `loaded` 为门控注册；先看热键日志。
- 若插件在应用启动后才启动/重启：应用运行中的热键线程会重连（每 2 秒左右），但插件版本核对/重载只在应用启动探测时进行；新装/升级插件后若行为仍是旧的，重启 OpenLess（让其在 Fcitx5 已运行时执行核对），或按 4.3 的规则处理。
- **键位/热键注册**：热键是否注册看偏好和 Fcitx5 插件 `Set*HotkeyRaw` 是否被应用成功写入；仅保存了偏好而插件不可用不代表注册成功。自动核对期间或 Fcitx5 重启窗口中的 D-Bus/注册失败通常是瞬态；若持续，看 `[fcitx]` 日志和 Fcitx5 自身日志。
- **hotkey near miss**：在 Fcitx5 日志里看到 `hotkey near miss: ... registered sym=... but the key arrived as ...` 表示插件收到了不一样的键符/状态（布局、Shift/大小写/合成器到 Fcitx5 的转换）。必要时使用 `OPENLESS_HOTKEY_TRACE`/标记文件记录真实 `(sym, states)`（见 7.1），对照 Fcitx5 的键位映射调整快捷键；用完移除跟踪门标。不要把它当崩溃或自动改键。
- **Wayland 且没有 Fcitx5**：热键靠 GlobalShortcuts Portal。若设置/状态 `globalShortcutsPortal.enabled=false` 且 `authorizing=false`：
  - 后端日志若显示桌面不支持 Portal 或无会话 D-Bus，则该桌面环境无自动 Wayland 全局热键路径；用 Fcitx5（需要它作为输入法）或 CLI/WM 快捷键。
  - 若 `reauthorizationRequired=true` 或 `recoveryReason=session_closed|bindings_changed`，说明 Portal 会话关闭/绑定变化；在设置中重新授权（会弹系统对话框）。不要期待 OpenLess 自动重新授权或重复弹框。
- **纯 X11**：`adapters.x11Hotkeys=true` 表示 `XGrabKey` 监听已启动；若组合键被桌面/其它程序占用，`XGrabKey` 可能捕获不到（根据错误日志看注册失败）；可换键位或使用 Fcitx5。Wayland 会话下 `x11Hotkeys` 应为 `false`（即使存在 XWayland）。

### 8.3 输入法被切换/重启后回到默认，或看到 Fcitx D-Bus 警告

- 见 4.3：只有插件更新触发 Fcitx5 优雅重启时，才尝试恢复原输入法；恢复是有条件的尽力行为，失败会有 `input method restore unconfirmed` 警告，可能停留在当前/默认输入法。先看日志确认是否发生过重载/重启，再手动选回输入法。不要把每个 `fcitx5 DBus service is unavailable` 都归为持久故障——重启窗口内的瞬态会在恢复后结束；若之后持续出现，查看 Fcitx5 进程/总线并重启之后仍失败再报。
- 如果看到插件文件被移除/提醒清理旧手工副本（用户目录或 `/usr/local`），这是系统插件优先的逻辑；不要重新把手动副本放回。需要保住自己的手工插件时，先备份并明确它不会被系统包更新。

### 8.4 音频设备/订阅/录音问题

- 设备列表为空或没有可选麦克风：`openless ctl mics` 与系统录音设置对照；检查 PipeWire/PulseAudio 是否运行、`pactl`/`wpctl` 是否可用、默认源是否被设为 monitor/loopback。OpenLess 会过滤 monitor，不提供把回采当麦克风的入口。
- 录音后没有设备变化通知：设备观察线程依赖 `pw-metadata`/`pactl`/`/dev/snd`；缺少工具时仍有 inotify 和其它订阅、每 5 秒兜底枚举；UI 不更新可能只是名字/默认标志没变。长期没有事件时查应用日志错误（不包含设备名）与系统音频服务状态，而不是重启整个桌面。
- 升级/强制退出后残留 `pactl subscribe`/`pw-metadata`：先按 7.2 的 `pgrep` 确认归属（旧版本/同用户）；新版本正常退出会等待回收。需要手动结束残留时先确认不是当前 OpenLess 正常使用的订阅；不要批量 `pkill` 其它音频工具。
- 录音时输出被静音：检查偏好 `muteDuringRecording` 是否开启；它会在结束时恢复，失败有 `[audio-mute]` 警告（采集继续）。媒体被暂停：见 5.2 的 MPRIS 机制；用户手动播放/暂停会让恢复条件失效，必要时手动恢复。
- 提示音失败：桌面录音不受影响；`ctl dictate --tty` 在开始提示音无法播放时会取消（除非 `--no-cues`）。在无声卡/纯 SSH 会话中，终端安静听写请使用 `--no-cues` 或 `--manual`。

### 8.5 Omni 空输出/回显/云同步超时

- 先区分错误文案（第 6.3）：提示词回显 → 先重试，反复出现切换模型；不要修改提示词/关闭保护；纯转写模式可绕过清洗与回显检测，用于判断语音内容是否正常。
- 空输出文案 → 检查麦克风是否真的录到声音/是否静音设备；不要直接认定服务端空响应。
- 同步：`retry=1 + recovered` 是瞬时；`failed`/`Transport::new failed` 看网络/代理/服务可达性。日志不要带出同步配置、令牌或同步文档内容。
- 凭据库不可用/已锁：`openless ctl wallet status` 只读；需要显式 `openless ctl wallet unlock`（可能弹系统对话框）。不要删除 `credential-backend`、删除绑定文件或改环境变量绕过——这不会迁移凭据，只会让后续失败不可恢复；没有明文/环境变量/云端密码回退。

### 8.6 常见“不是故障”的状态

- `adapters.clipboardFallback` 为空或不含某工具：只说明该外部工具不在 PATH/不在当前会话候选，不代表文本插入故障。
- `recommendedInsertion=null`：当前没有自认为可用的路由；不代表目标一定不可写（某些路由在目标捕获时才失败），先看具体路由状态。
- `session=wayland` 同时 `DISPLAY` 存在：正常的 XWayland 环境，不代表 X11 悬浮窗/根焦点可用。
- 无 `XDG_RUNTIME_DIR` 时套接字回退到私有临时目录：功能上可用但权限仍要求当前用户私有；不要为了“修复”而把目录改成 0777。
- `--headless` 无托盘/无 GUI、`ctl tui` 返回用法错误、`ctl ask`/`ctl compose` 返回不支持：都是当前设计，不是崩溃。

## 9. 验证状态与旧文档校正

### 9.1 本分支已做的验证（截至本手册编写时）

- **单元/契约测试**：完整的 `openless-linux-host` 与 `openless-linux-runtime` 套件在 2.0.5 Beta 2 的历史验证构建上通过；后续安全、音频、同步等提交由各自的定向测试覆盖，最终修订仍需在 PR CI 重跑完整套件。覆盖范围包括 Fcitx 插件契约、路由回退/不可重复写入、会话回收、音频订阅回收、Fcitx 输入法恢复判定、Omni 回显/空输出区分等。在 `openless-all/app` 下可运行：

  ```sh
  cargo test --locked -p openless-linux-host -p openless-linux-runtime --all-targets
  ```

- **Fcitx5 插件 CTest**：`input_target_contract`、`hotkey_match_contract` 共 2 项；CMake 构建目录由 `openless-all/linux/fcitx5-plugin` 产出（`package-linux.sh` 的 UI 构建也会运行）。
- **CI 桌面冒烟**（`.github/actions/smoke-desktop/action.yml`）：打包后的 UI 版在私有 X11（Xvfb + Openbox）与 headless Sway（Wayland）下启动，检查胶囊位置/焦点不被抢、AT-SPI 入口动作、禁用 Ask 时拒绝聚焦、窗口关闭/重开与无 panic。该冒烟使用无真实用户会话的合成环境。
- **私有会话实测（历史构建）**：在一次隔离的私有 D-Bus 会话中，打包的 Fcitx5 插件被加载，GTK3（X11 后端编辑器）在 Wayland 桌面下经真实 `LinuxTextInserter` 完成中文/符号/emoji 文本插入并回读成功。同一轮也观察到旧构建在目标不可用时的剪贴板回退路径；该自动回退已在后续提交移除。**这不是当前修订在全新安装系统上的全面复验**。
- **未在本次验证中覆盖**：当前修订的全新系统安装后、真实 KDE/GNOME Wayland 桌面上的完整“麦克风→云端 ASR→润色→插入”端到端；GNOME Wayland/IBus 实际选中/RemoteDesktop 真实授权弹窗；Linux 本地 ASR 的真实麦克风端到端；纯 X11 下所有窗口管理器；arm64 Linux 包。发布前应至少在目标发行版上做一次干净安装后的手工听写+插入冒烟。

### 9.2 已校正的旧描述（相对此前 Linux 文档）

1. **不再有自动剪贴板回退**：无目标/目标失败时不再 `CopiedFallback` 到剪贴板；只有显式复制、材料和手动 opt-in 的 Synthetic Ctrl+V 使用剪贴板。
2. **不再自动用选区失败结果覆盖剪贴板**：选区替换失败直接返回错误，PRIMARY 只读；没有自动 `CopiedFallback`。
3. **预编辑与提交分离**：能提供中间识别的桌面听写可选用 Fcitx5 预编辑；无论是否显示临时文字，最终文本只提交一次。
4. **热键不是单一后端二选一**：Fcitx5、Wayland Portal、纯 X11 `XGrabKey` 可并存并做 120 ms 跨通道去重；Portal 仅在 Wayland+D-Bus 且 Fcitx5 热键未注册时自动请求授权；纯 X11 下 `XGrabKey` 始终启动。
5. **活动应用默认顺序**是 `fcitx5 → atSpi2 → foreignToplevel → compositor`（后者含 Hyprland/Niri/Sway/GNOME/X11 探测），不是“先合成器探测”。`ext-foreign-toplevel-list` 没有焦点状态，仅作保守回退。
6. **插件更新不会在安装后立即热更新，也不会自动切换/强切输入法**：只在应用启动且 Fcitx5 已运行时核对；先 addon-only 重载，失败才尝试优雅重启并尽力恢复原选择；输入法恢复可能失败且不会强切组。
7. **插件启用/输入法框架选择由用户完成**：安装时不会自动启用 Fcitx5，不会自动注册/选择 IBus，也不会拉起未运行的 Fcitx5。
8. **Voice Edit 后端与桌面壳不同步**：Linux 运行时存在 Voice Edit 协调器，但当前 GPUI 壳忽略 `VoiceEdit`/`HideVoiceEdit` 事件，不渲染专用面板；不要再写“已提供 Voice Edit 面板”。Ask 类似：运行时/控制命令存在，但桌面 UI 当前拒绝 Ask 聚焦/展开，`ctl ask` 不可用。
9. **CLI/构建规则更新**：本地调试用 `--local-revision N`（不能与 `OPENLESS_LINUX_VERSION` 同用，CI 拒绝）；正式用受控版本，详见 CLI 文档的构建/打包节。不要手改受控版本文件或写死包版本。
10. **`openless ctl tui` 已退役**：终端事件用 `openless ctl events --json` 交给外部消费者；CLI 只有听写，没有聊天/help-me-write 入口。
11. **请求凭据路由不是“可随便换后端”**：没有明文/环境变量/云端密码回退；不要删绑定文件或手工迁移作“降级”。`plain` 是标准 D-Bus 会话加密算法名，不是明文落盘。

### 9.3 相关源码与验证入口

- 输入路由/目标：[native_insertion.rs](../../openless-all/linux/host/src/native_insertion.rs)、[routes.rs](../../openless-all/linux/host/src/routes.rs)、[text_access.rs](../../openless-all/linux/host/src/text_access.rs)
- Fcitx5 插件/客户端：[openless.cpp](../../openless-all/linux/fcitx5-plugin/openless.cpp)、[fcitx5.rs](../../openless-all/linux/host/src/fcitx5.rs)、[CMakeLists.txt](../../openless-all/linux/fcitx5-plugin/CMakeLists.txt)
- 会话/生命周期：[session_lifecycle.rs](../../openless-all/linux/host/src/session_lifecycle.rs)、[lifecycle.rs](../../openless-all/linux/runtime/src/lifecycle.rs)
- 音频/设备：[audio.rs](../../openless-all/linux/host/src/audio.rs)、[audio_devices.rs](../../openless-all/linux/host/src/audio_devices.rs)、[mpris.rs](../../openless-all/linux/host/src/mpris.rs)、[audio_mute.rs](../../openless-all/linux/host/src/audio_mute.rs)
- 运行状态/矩阵：[capability_matrix.rs](../../openless-all/linux/host/src/capability_matrix.rs)、[ctl.rs](../../openless-all/linux/runtime/src/ctl.rs)、[lib.rs](../../openless-all/linux/runtime/src/lib.rs)
- 本地/云端模型：[local_asr.rs](../../openless-all/linux/host/src/local_asr.rs)、[local_asr_catalog.rs](../../openless-all/app/crates/openless-core/src/local_asr_catalog.rs)、[cloud_providers.rs](../../openless-all/app/crates/openless-core/src/cloud_providers.rs)、[transport.rs](../../openless-all/app/crates/openless-core/src/cloud_sync_e2ee_protocol/transport.rs)
- 打包/校验：[package-linux.sh](../../openless-all/linux/scripts/package-linux.sh)、[verify-linux-host-packages.sh](../../openless-all/linux/scripts/verify-linux-host-packages.sh)、[smoke-desktop/action.yml](../../.github/actions/smoke-desktop/action.yml)
- 相关文档：[Linux CLI、桌面入口与回退链路](../linux-cli-and-fallbacks.md)、[Linux 会话生命周期、Voice Edit 与 Ask](lifecycle-voice-edit-ask.md)
