# Linux CLI、桌面入口与回退链路

配套阅读：[Linux 输入后端、兼容性与排障手册](linux/input-backends-and-troubleshooting.md)、[Linux 会话生命周期、Voice Edit 与 Ask](linux/lifecycle-voice-edit-ask.md)。

本文只写当前分支（Linux #1655）真实存在的入口、命令与边界。标记含义：**已实测**、**条件支持**、**未验证**、**未支持/未接线**。隐私原则：排查时只输出类别、计数和布尔状态，不公开正文、录音、剪贴板、API Key/令牌、窗口标题、文件名或未脱敏日志。

## 1. 发行版与可执行入口

两版共用同一后端、同一用户数据目录和同一 `openless` 命令名，但安装内容不同，互相冲突，**一次只装一版**。

| 版本 | 包内程序 | 内容 | 入口行为 |
| --- | --- | --- | --- |
| UI 版 | `openless`（GPUI 桌面/CLI 同体） | GPUI 桌面壳、托盘、控制 CLI、Fcitx5 插件与配置、桌面入口、图标、Sherpa 运行库（构建时提供才随包） | `/usr/bin/openless` 启动器负责 `ctl`、`--headless`、`--minimized`、动作参数 |
| CLI 版 | `openless-cli` | 后端、无界面守护、启动器、CLI；**不含** GPUI、托盘、Fcitx5 插件 | 启动器检测到 `edition=cli` 后自动 `--headless` |

- 启动器支持：
  - `openless ctl ...`、`openless cli ...`、`openless --ctl ...` → 内部 `--ctl`（等价于 `openless ctl`）。
  - `openless --headless`：无界面前台运行；不显示托盘/GUI；当前会话状态中的 `presentation.tray=false`、`presentation.gui=false`。
  - `openless --minimized`：静默启动（用于自启动；在 UI 完成引导后才不弹主窗）；已有后端时再次带 `--minimized` 启动会直接成功返回。
  - `openless --toggle-dictation`、`--cancel-dictation`/`--cancel`、`--toggle-qa`：转成启动意图发给已有桌面后端（首次会启动后端；不打开新窗口）。
  - `openless --version` / `--help`。
  - UI 版接受 `--frontend=auto|gpui|qt|gtk`（也接受分开写法 `--frontend auto`）；`qt`/`gtk` 仅是旧别名，最终都运行同一个 GPUI 可执行文件。未知选项会以退出码 2 报错。
- **默认数据位置**：`$OPENLESS_DATA_DIR`，否则 `$XDG_DATA_HOME/OpenLess`，未设置时为 `~/.local/share/OpenLess`。默认目录启动时校正为 `0700`；自定义目录必须已属当前用户、私有（0700）、非符号链接。后端持有 `0600` 的 `.backend.lock`（`flock`），同一数据目录不能同时被两个后端写入（包括不同登录会话、不同 `XDG_RUNTIME_DIR`）。
- **套接字**：
  - 控制：`$XDG_RUNTIME_DIR/openless/openless-ctl.sock`（或 `$OPENLESS_CTL_SOCKET` 覆盖），无 `XDG_RUNTIME_DIR` 时回退到临时目录的 `openless-<uid>/`。
  - 后端单实例：`$XDG_RUNTIME_DIR/openless/openless-web.sock`（或回退目录中的 `openless-web.sock`）。
  - 父目录必须属当前用户、私有（不可被同组/其他用户写）、非符号链接；套接字为 `0600`，并带同路径锁文件（`*.lock`）。拒绝替换不活跃的非套接字/符号链接/外部文件。启动会检测更老版本留下的套接字位置；见第 4 节的旧实例说明。
  - 控制命令不带 `--auto-start` 时不会自行拉起守护进程（`ctl dictate --auto-start` 例外，见下）。
- **多用户/多配置**：不同 Linux 用户通常各自有 HOME/XDG 数据目录；不同配置可用不同 `OPENLESS_DATA_DIR`/`OPENLESS_CTL_SOCKET` 并行，但不能同时写同一数据目录。不要靠删除 `.backend.lock` 绕过占用；先正常退出原后端。

## 2. 回退链路总览

详细条件与安全边界见 [输入后端手册](linux/input-backends-and-troubleshooting.md)，这里给出入口级摘要。

### 2.1 文字插入（`LinuxTextInserter`）

默认优先级：`fcitx5 → remoteDesktop → atSpi → ibus`；`syntheticCtrlV` 只有在显式设置 `OPENLESS_LINUX_ALLOW_SYNTHETIC_PASTE=1` 且排在第一位时才会被使用。它不是其他路由失败后的自动回退。实际顺序可用偏好 `linuxInsertionBackendPriority` 调整，下一场听写生效。

- 会话开始时捕获/冻结目标及其宿主上下文；最终文本只提交一次（不流式写中间稿）。
- 只有明确未写（`Unsupported`、非未知的目标不可用、或声称写入但 AT-SPI 回读仍为原样）才尝试下一条路由；`OutcomeUnknown` 不会重试/改路由/复制到剪贴板。
- **没有自动剪贴板回退**。无目标时直接返回错误；剪贴板只用于显式 Copy/`--copy`、材料交付及手动 opt-in 的 Synthetic Ctrl+V。
- 旧文档的“6 步链”已过期：剪贴板不是第 5 步，终端输出也不是插入路由的自动回退，而是独立的 `ctl dictate` 使用场景。

### 2.2 全局快捷键

多通道并存，由 `openless-all/linux/runtime/src/hotkeys.rs` 统一去重：

1. **Fcitx5 插件信号**（已加载插件时；这是 Fcitx5 输入法框架内的按键来源），主路径；
2. **XDG GlobalShortcuts Portal**：仅在 Wayland（`WAYLAND_DISPLAY` 非空）且存在会话 D-Bus、并且当前没有通过 Fcitx5 成功注册热键时，自动请求授权（每个回退周期最多一次）；也可由设置显式授权/撤销。Portal 返回无实际 trigger 的绑定不会“占用”Fcitx5 的同名事件；
3. **纯 X11 `XGrabKey`**：`WAYLAND_DISPLAY` 为空且 `DISPLAY` 非空时始终启动（即使 Fcitx5 可用），通过 `dlopen("libX11.so.6")` 动态加载；不用于 Wayland 会话；
4. **CLI / WM 快捷键**：`openless ctl toggle|start|stop|cancel`，不依赖上述任一通道（但仍需运行中的后端）。

跨通道 120 ms 去重可防止同一物理按键同时经 Fcitx5 与 X11/Portal 触发两次。所有者丢失/替换时旧代际失效，不伪造新按键；Fcitx5 热键监听每约 2 秒尝试重连，但不会启动 Fcitx5。`hotkeysReady` 只是更严格的自省诊断，运行时以插件 `loaded` 为热键门控。

### 2.3 活动应用识别

默认优先级：`fcitx5 → atSpi2 → foreignToplevel → compositor`（可在偏好中重排）。

- `fcitx5`：`GetFocusedInputProgram`（只读、150 ms 预算）；不改变焦点。
- `atspi2`：已启用 AT-SPI 文本访问且存在焦点目标时读取程序名/可选标题。
- `foreignToplevel`：`ext-foreign-toplevel-list-v1` 提供窗口清单；只有在**恰好一个**非 OpenLess 顶层窗口时才作保守候选，不猜焦点；`xdg-activation` 存在不等于窗口已激活。
- `compositor`：仅在对应环境变量存在且探针可用时：`HYPRLAND_INSTANCE_SIGNATURE` → `hyprctl activewindow -j`；`NIRI_SOCKET` → `niri msg -j focused-window`；`SWAYSOCK` → `swaymsg -r -t get_tree`；Wayland + `XDG_CURRENT_DESKTOP` 含 GNOME → `org.gnome.Shell.Introspect`（当前用户允许时）；有 `DISPLAY` 且非 Wayland → X11 `_NET_ACTIVE_WINDOW`/输入焦点（通过 x11rb，需启用 `x11-clipboard` 特性）。
- 这些子进程探针有 250 ms 超时与 1 MiB stdout 上限；超限/缺命令/失败只让该来源不可用，不重启桌面。
- Wayland 下不使用 XWayland 的陈旧根焦点；GNOME Shell 扩展/合成器脚本不会安装；KDE Wayland/GNOME 拒绝 Introspect 时用其它来源，认不出就返回 `null`。
- **标题只在显式的 `get_active_app` 元数据命令中读取**，不参与听写/风格路由。分享该命令输出前删除 `windowTitle`。

### 2.4 选区、剪贴板与文件选择器

- 选区来源默认优先级：`fcitx5 → atSpi2 → primary`；`foreignToplevel` 无选区文本，不参与归一化优先级。Fcitx5/AT-SPI 目标捕获失败或为空会继续尝试下一个；PRIMARY 只读。
- **选区内联替换失败不再自动复制剪贴板**：非 `OutcomeUnknown` 的失败直接报错；PRIMARY 只读，替换只返回明确 `Unsupported`。需要拿走结果时用显式复制动作。`OutcomeUnknown` 不重试。
- 系统剪贴板候选（状态中的兼容字段叫 `clipboardFallback`，不是自动回退链）：
  1. 有 `WAYLAND_DISPLAY`：`wl-copy`（`wl-clipboard` 包；不会自动安装）；
  2. 有 `DISPLAY`：`xclip` 优先，其次 `xsel`；
  3. 插件已加载：经 Fcitx5 `SetClipboardText`/clipboard addon；
  4. 末尾还有内部 Native 剪贴板路径（主要服务材料交付），不是外部工具替代品。
  每次外部工具写入预算 2 秒、文本上限 4 MiB；启动到交付开始前的失败可回退，开始交付后丢失确认返回 `OutcomeUnknown` 而不盲目尝试另一个工具。`toolPresent` 只表示可执行文件存在，不代表权限/合成器/写入成功。
- 文件选择器：优先 `org.freedesktop.portal.FileChooser`（原生 KDE/GNOME/wlroots 对话框），当且仅当 portal 不可用（未安装/接口不支持）才回退到 `kdialog`，再 `zenity`。访问被拒、超时/请求失败不会打开第二个对话框；显式取消与超时失败是不同结果（超时请求会被关闭并报告失败）。工具缺失时报“未安装文件选择器”，不会自动安装。
- 麦克风默认源探测：优先 `pactl`，缺少时用 `wpctl inspect @DEFAULT_AUDIO_SOURCE@`；两者都只做有界只读探测。

### 2.5 悬浮窗/胶囊

解析顺序：Wayland 有 `zwlr_layer_shell_v1` → `WaylandLayerShell`；否则 Wayland → `WaylandXdgToplevel`（GNOME/Mutter 等无 layer-shell 合成器；客户端无边框、不抢焦点）；纯 X11 → `X11Popup`；Wayland 显示消失/无显示 → `Unavailable`（**永不**回退到 XWayland popup）。默认优先级可按用户偏好在 `linuxOverlayBackendPriority` 中重排，但不可用的后端会被跳过。

## 3. 无界面与 CLI 控制

### 3.1 启动、停止与状态

```sh
openless --headless             # 前台无界面后端（适合 systemd --user 或脚本）
openless ctl daemon start       # 后台拉起同一可执行文件的 --headless，并等就绪
openless ctl daemon status      # 等价于 openless ctl status
openless ctl daemon stop        # 请求优雅退出（别名 openless ctl quit）
openless ctl status             # 人类可读摘要
openless ctl status --json      # 机器可读 JSON（完整对象）
openless ctl ping               # 同 status 请求（用于探活）
openless ctl --help             # 子命令帮助
```

- `daemon start`：先 ping；若已有后端直接成功返回。否则以 `--headless` 启动当前可执行文件（stdin/stdout/stderr 为空），最多等 12 秒；成功时打印人类可读状态，失败/超时退出 1。它不安装 systemd 单元，也不改配置。
- `daemon stop` / `quit`：发送 `shutdown` 请求后打印“shutdown requested; cleanup completion is not yet confirmed.” 并退出 0。**收到请求不等于完成清理**，信号也无法撤回已经完成的写操作/远端请求；观察进程退出可用 `ctl status`（连接被拒绝/无 socket）或系统进程状态。
- **退出语义**：SIGTERM、SIGINT、SIGHUP、托盘退出、`ctl daemon stop` 共用同一条有界清理路径：拒绝新的控制/HTTP 操作，撤销可访问性/语音/选区目标，Core 取消录音/处理而不转写或提交未完成文本；释放麦克风监视、受权快捷键会话；等待清理最多 10 秒，失败/超时以非零退出，不重试、不重放未知文本。正常结束只清理本实例创建的套接字文件并释放数据锁；SIGKILL 无法优雅清理，下次启动依靠安全陈旧套接字检查。
- **双重启动**：
  - 已有 UI 后端时再次启动 UI：若带 `--minimized` 直接成功；否则通过控制套接字转发“显示主窗口”或 CLI 动作意图（最多等待 3 秒）。没有可用控制套接字时才继续启动流程。
  - 无界面第二实例或数据目录被占用：报 `backend ownership refused`；若错误为地址占用（`AddrInUse`）退出码为 0，一眼看去像“成功”，但实际没有启动新后端。脚本需要明确检查 `ctl ping/status` 或进程，而不是只看退出码。
- 状态 JSON 字段（`ctl status --json`）：`ok`、`version`、`session`（`wayland`/`x11`/`headless`，由 `WAYLAND_DISPLAY`/`DISPLAY` 是否非空决定）、`headless`、`presentation.{tray,gui}`、`credentials.{available,status/errorCode}`、`sessionBusAvailable`、`dictationPhase`、`activeSessionId`、`activeStylePackId`、`microphoneDevice`、`keyring`（Debug 枚举字符串）、`socket`、`adapters`：
  - `adapters.fcitx5`（仅 `/openless` 自省成功）、`globalShortcutsPortal`、`ibusEngine`、`remoteDesktopKeyboard`、`recommendedInsertion`、`x11Hotkeys`、`atspiTextAccess`、`clipboardFallback`（候选后端名）、`clipboardBackendStatus`（`backend`/`toolPresent`）。
  - 人类可读模式把 `clipboardBackendStatus` 里存在的工具显示为 `clipboardTools=[...] (presence only)`；旧后端没有该字段时显示 `unknown: older backend`。
  - 这些是**被动探针**，不会为目标申请授权、不会选择输入法、不会打开 Portal 会话。分享前去掉 `socket` 和凭据详情。
- 控制传输：请求必须换行结尾的 UTF-8，单请求 ≤64 KiB、整请求读取超时 10 秒，服务端最多并发 32 个客户端；普通响应 ≤4 MiB（`status`/`ping` 客户端等待 3 秒，`tty_dictate` 最长约 31 分钟，其它约 120 秒）；服务端写超时 120 秒；每次连接校验对端 UID 为当前用户。只有同用户本机 IPC，不是远程 API；显式的 LAN 远程输入是另一个需用户开启的 HTTPS 服务。
- 日志：见第 6 节；状态探针/控制命令本身不启动监听工具（除正常后端初始化）。

### 3.2 `openless ctl dictate`：终端听写

核心区别在“安静终端路径”和“交互/桌面终端路径”：

```sh
openless ctl dictate                 # 自动选择路径；结束后文本打印到 stdout
openless ctl dictate --tty           # 强制安静终端路径（绑定/编辑器/脚本使用）
openless ctl dictate --manual        # 强制交互路径
openless ctl dictate --raw           # 输出 rawText（不润色）
openless ctl dictate --translate     # 带翻译请求
openless ctl dictate --note          # 作为快速笔记目标（QuickNote）
openless ctl dictate --copy          # 显式复制结果到系统剪贴板
openless ctl dictate --json          # 输出 JSON 而不是纯文本
openless ctl dictate --auto-start    # 后端不在时先启动 headless daemon（不弹 GUI）
openless ctl dictate --no-cues       # 终端路径不播开始/结束提示音
```

- **自动选择**：stdin 是终端且既没有 `DISPLAY` 也没有 `WAYLAND_DISPLAY` → 安静终端路径；否则（包括桌面终端里）→ 交互路径。`--tty`/`--manual` 可强制。
- **`--auto-start`**：先试 ping；失败则用当前可执行文件启动 `--headless`，最多等 12 秒。它是 `ctl dictate` 中唯一会自动拉起后端的选项；其它 `ctl` 命令不会。
- **安静终端路径（`--tty`，或自动选中的无显示 TTY）**：
  - 使用 `tty_dictate` 控制流，不开 GUI、不打印录音/状态提示、不改终端 termios、不消费终端按键；只把最终显式结果（或 `--json` 的响应）写到 stdout，失败/取消不输出正文（`--json` 时有失败对象）。
  - 使用既有本地音量阈值检测（不是 WebRTC/Silero VAD，不下载模型、不发云请求）：连续 3 个块（每块 320 字节 16 kHz mono）音量达到阈值才认为“有说话”；**完全没有说话**时 10 秒后取消；**有说话后**连续 15 秒低于阈值即请求停止并处理；迟滞与阈值在本次终端会话内冻结，不修改桌面默认/已保存偏好。噪声可能被当成活动，这不等同于语义级语音识别。
  - 5 秒没有采集进度视为音频故障并取消（不当成静音）；总时限 30 分钟；客户端在录音期间断开/关闭连接会取消该客户自己的会话，不影响其他会话。
  - 提示音：开始提示音播完才开麦；若开始提示音无法播放，默认不开始录音（`--no-cues` 显式跳过）；完成/取消/错误有尽力提示音。使用既有本地 CPAL 输出路径。
  - 退出码：成功 0；失败 1；取消（`cancelled=true`）130。`--json` 输出包含 `ok`、`text`、`rawText`、`polishedText`（失败时含 `error`/`cancelled` 等）。
  - `ctl dictate --tty` 不会把文字注入任意终端；终端绑定由 shell/widget 自己把 stdout 插入。tmux 绑定只存到 `openless-<pane-id>`，需要显式粘贴。
- **交互路径（`--manual`，或有显示的桌面终端默认）**：
  - 通过 `dictate_start` 以“不自动插入”的方式启动普通听写，然后打开 `/dev/tty` 进入临时 raw 模式等待按键：Enter、空格 或换行结束；Esc、Ctrl+C、Ctrl+D、`q`、`Q` 取消并随后 `cancel`；无 `/dev/tty` 时退回到 stdin 读一行（以换行结束且不是 `q`/`Q`/`cancel` 即结束）。
  - 结果只打印到 stdout；`--raw` 选择 `rawText`，否则输出 `text`（`preferred_text`：润色为空时用 raw）；`--json` 输出完整响应；`--note` 将目标标记为快速笔记；`--translate` 请求翻译。
  - `--copy` 在成功后额外调用同后端显式复制命令（`copy_text_to_clipboard`），不会改变“无目标时不自动复制”的普通听写语义。
  - 退出码同样为 0/1/130；若后端 `dictate_start` 报错直接退出 1。
- `openless ctl toggle`：按当前阶段切换听写；若正处于 Starting/Recording 则停止并输出结果文本（若有），否则启动并返回 `sessionId`，不等待转写完成。适合 WM/DE 快捷键。`start` 立即启动；`stop` 停止并返回 `text`/`rawText`/`polishedText`；`cancel` 取消（控制协议可带 `sessionId`，CLI 的 `ctl cancel` 不传，取消当前会话）。这些命令**不自动启动**后端。
- 与桌面听写的区别：`ctl dictate` 是“不依赖桌面插入目标”的通道；如果桌面字母键/焦点已经不可靠，它仍可从终端/TTY 工作（前提是同一后端可连接，或 `--auto-start` 起 headless）。

### 3.3 监听事件：`openless ctl events --json`

OpenLess **不提供内置终端录音指示器**（没有 `ctl tui`；该命令返回用法错误）。使用外部消费者监听 NDJSON：

```sh
openless ctl events --json
```

- 用法只接受 `events --json`（其它参数退出码 2）。连接同用户控制套接字，持续输出、每行一个 JSON、立即刷新；后端关闭或断开时结束；BrokenPipe 退出 0。每个连接独占一个有界订阅通道与 2 秒写超时，慢/死消费者不会拖住录音或监听。
- 首行是 `snapshot`，随后只在外部阶段或 `session_id` 变化时输出。字段：
  - `schema_version`：当前为 `1`。
  - `event`：`snapshot`、`starting`、`recording`、`processing`、`completed`、`cancelled`、`failed`、`idle`（以及 `lagged`）。
  - `seq`：后端实例事件序号/水位，不保证连续（其它后端事件也消耗序号），后端重启后归零；`snapshot`/`lagged` 可能复用当前水位。不是持久 ID。
  - `timestamp_ms`：发出时的 Unix 挂钟毫秒；不是单调时钟。
  - `session_id`：UUID 字符串或 `null`。
  - `phase`：七种外部阶段之一；`Transcribing`/`Polishing`/`Inserting` 合并为 `processing`；相同阶段/身份重复更新被抑制。
  - `error`（可选）：清洗后的错误分类；客户端必须容忍其缺失（包括 `failed` 行）。不转发原始服务商错误文本。
- 字段用显式白名单构造：**没有**转写正文、凭据、文档内容、snapshot 消息或原始错误文本；这是录音状态钩子，不是转写/历史/凭据导出。
- 丢失事件（订阅者太慢等）时发 `event:"lagged"` 和正整数 `dropped`（丢弃的后端事件数，不只是录音转换），随后发新的 `snapshot` 以重新同步；`lagged` 的 phase 可能已过时。消费者应采纳随后的 snapshot，不要补造缺失转换。超过写超时停滞的订阅者会被断开，需要重连获得新 snapshot；不承诺持久回放。
- 不启动采集/不拉起后端；断开事件订阅不会终结或重放录音；呈现完全由你的外部钩子负责。不要 `eval` 事件数据。
- 用户自备 tmux 状态示例（需要 `jq`、tmux 和运行中的后端；只在 tmux 状态中设置你自己命名的变量，不插入文字/不消费按键）：

```bash
#!/usr/bin/env bash
set -euo pipefail
trap 'tmux set-option -gu @openless_recording 2>/dev/null || true' EXIT
openless ctl events --json |
  jq --unbuffered -r 'select(.schema_version == 1) | if .event == "lagged" then "unknown" else .phase end' |
  while IFS= read -r phase; do
    case "$phase" in
      starting|recording) label='[MIC]' ;;
      processing)         label='[processing]' ;;
      failed)             label='[failed]' ;;
      unknown)            label='[resync]' ;;
      *)                  label='' ;;
    esac
    tmux set-option -g @openless_recording "$label"
  done
```

保存为你的路径、在 tmux 内运行，并把 `#{@openless_recording}` 加入现有 `status-right`；重启脚本需自行重连。

### 3.4 配置与凭据（无 GUI 管理）

```sh
openless ctl config get
printf '%s' '{"/autoUpdateCheck":false}' | openless ctl config set
printf '%s' '{"kind":"asr"}' | openless ctl config call list_channels
openless ctl wallet status       # 被动查询；不弹解锁
openless ctl wallet unlock       # 显式请求系统对话框解锁；可能弹出密钥环界面
```

- `config get` 读取当前设置快照（JSON，可能含本地偏好/远程输入等非机密信息，不要整份公开）。
- `config set` 从 stdin 读取 **JSON 对象**（≤48 KiB），键是偏好字段的 JSON Pointer（如 `/autoUpdateCheck`、`/linuxInsertionBackendPriority`），值是新值。Core 校验后通过既有的设置事务/运行时效果应用；未知或只读字段会报错。示例中的 `/autoUpdateCheck` 是通用偏好字段（是否可改仍取决于平台配置，见设置页/实际返回）；成功后输出 `preferences` 与 `revision`。
- `config call COMMAND` 从 stdin 读取 **JSON 对象参数**（不是位置参数），复用后端现有 dispatcher/校验（如 `list_channels`、`list_provider_descriptors`、`get_linux_capability_matrix`、`copy_text_to_clipboard`、`export_error_log` 等）。它是同用户管理 API 的逃生口，输出可能含敏感/破坏性结果（渠道、凭据元数据、历史、配置等）；不要把输出随手写日志。**不要把密钥/口令写进命令行参数或 shell 历史**；`config call` 参数在本地 stdin，但这仍不是机密展示接口。
- `list_channels` 的 `kind` 支持 `asr`/`llm`（`create_channel` 等同理）；`list_provider_descriptors` 还支持 `omni`。
- 凭据存储（Linux，桌面与 CLI 共用）：
  - 首选 **Secret Service / 系统 Keyring**（D-Bus 会话总线）或显式绑定的 **systemd 主机密钥凭据**（`systemd-creds encrypt --user --with-key=host`/`decrypt --user`，仅 stdin/stdout 管道；密文在数据目录 `credentials.encrypted/`，或由 systemd `LoadCredentialEncrypted=` 预置到 `$CREDENTIALS_DIRECTORY/NAME` 并以只读方式使用）。**没有**明文文件、环境变量、主密码库或云端密码回退；`plain` 只是标准 D-Bus Secret Service 会话算法名，不是明文落盘。
  - 配置目录的 `credential-backend` 文件（`keyring\n` 或 `systemd-creds\n`）持久绑定所有提供者/E2EE/SIWC 密钥的后端；它跨重启、跨最后一个密钥被删仍保留。临时不可达或环境变化不会自动换库；换库需要显式离线迁移，不要以删除绑定文件作“修复”。已有 `credentials.encrypted/`、`credential-metadata.json` 等旧数据但没有绑定文件时自动检测并拒绝重绑，不会猜回退。
  - 读取使用有界的 `SearchItems`/`OpenSession`/`GetSecrets`，不隐式解锁/建集合/弹框；锁定的集合或读取过程中锁定的项返回可重试的 `VaultLocked`。启动和初始凭据读取不初始化/显示密钥环 UI。只有显式 `wallet unlock`（或控制套接字上的 `desktop_ready` 路径）才会请求 `Secret.Service.Unlock(ao)`，在后台 worker 中执行，最长 120 秒，可取消/超时/出错时关闭提示。
  - `wallet status` 只读（`openless ctl wallet status`），已锁时提示可用 `wallet unlock`。解锁不会自动迁移凭据；如果没有 Secret Service，需要管理员预先配置 systemd 机器密钥/凭据；本程序不会自动创建。
  - 不要把密钥写入 shell 命令参数或历史；如果需要非交互设置，仍走受保护的 stdin/设置 UI，并注意 `config call`/`config get` 输出脱敏。
  - `wallet` 子命令只接受 `status`/`unlock`（多余参数/其它动作退出 2）。

### 3.5 样式、麦克风、历史与初始化

```sh
openless ctl styles              # 列出输出风格包（* = 当前激活）
openless ctl styles --json       # 完整 JSON 响应
openless ctl style <pack-id>     # 切换激活风格包
openless ctl mics                # 列出麦克风（* 选中，d 系统默认）
openless ctl mics --json         # 完整 JSON 响应（含 ok/selected/microphones）
openless ctl mic "<device>"      # 选择设备名（名称按空格拼接传入）
openless ctl mic default         # 重置为系统默认
openless ctl history --limit 10  # 打印最近听写（会含正文，注意隐私）
openless ctl history --json      # 完整 JSON 响应
```

- `history` 输出转写内容（非纯元数据），**不要**把它当作可公开的自检输出。默认限制 10 条，范围 1–100；`--limit` 支持 `--limit 10` 或 `--limit=10`。
- `mics` 使用与录音相同的 CPAL/Pulse/`wpctl` 枚举与监视源过滤；`--json` 当前输出完整响应（含 `ok`、`selected`、`microphones[].id/name/isDefault/selected`）。`mic` 名称按参数用空格连接，不是带引号的设备 ID 映射。
- `init` 生成的片段（保存在 stdout，不自动写 shell 配置）：

```sh
# Zsh（默认 Alt+V）：
eval "$(openless ctl init zsh)"
# 自定义主键（合法字符有限；不要写 shell 代码）：
eval "$(openless ctl init zsh --key '^G')"

# Bash（默认 Alt+V，只替换当前 readline 缓冲区）：
eval "$(openless ctl init bash)"

# Fish（默认 Alt+V）：
openless ctl init fish | source

# tmux（默认 Prefix + v；只记录到 openless-<pane-id> 缓冲区，不自动粘贴）：
openless ctl init tmux >> ~/.tmux.conf

# Neovim（默认 Alt+V）：
openless ctl init nvim > ~/.config/nvim/plugin/openless.lua

# systemd --user 单元（默认 ExecStart=/usr/bin/openless --headless；不支持 --key）：
openless ctl init systemd > ~/.config/systemd/user/openless-headless.service
systemctl --user enable --now openless-headless.service
```

- 生成片段全部调用 `openless ctl dictate --tty --auto-start`，并在自身侧以字面量插入，不 `eval` 听写文本。
- 绑定参数会先校验：只允许目标 shell 对应键位字符集中的有限字符，拒绝空白、引号、命令替换、控制字符、重定向和注入；`systemd` 不接受 `--key`。这是“拒绝任意 shell 代码”，不是支持在 `--key` 中写脚本。`init` 同时接受 `--key <绑定>` 与 `--key=<绑定>`；其它子命令不解析它。
- Zsh/Bash/Fish/Nvim 的默认键是 Alt+V（`^[v`/`\ev`/`<M-v>`）；tmux 是 Prefix+v；它们只是生成片段的默认，若与你的键位冲突请传自己的 `--key`。
- Bash 5+ 的 readline 光标是字符偏移，旧 Bash 用字节偏移；生成的 Bash 助手按版本选择，并在旧版设置 `LC_ALL=C` 临时保护（在子 shell/局部范围），保留调用者原缓冲内容。Zsh/Fish/Nvim 片段也是字面量插入。非零听写退出不会改动原缓冲区（Bash 测试覆盖）。
- 自动化测试覆盖生成的 Bash 助手、tmux/Fish/Zsh/Neovim 结构与注入拒绝；真实安装版本的 shell 仍建议在目标机上手工验收一次。

### 3.6 不支持/已退役的 CLI 入口

- `openless ctl tui`：**已退役**，返回退出码 2，提示使用 `openless ctl events --json` 加外部钩子；不提供内置录音指示器/仪表/终端 dashboard。
- `openless ctl ask`、`openless ctl compose`：返回退出码 2，明确提示 CLI 当前只支持语音听写，聊天/help-me-write 未实现；Linux 桌面 Ask 当前也处于禁用/未接线状态（见生命周期文档）。
- 不存在的 `ctl` 子命令：退出码 2，提示 `openless ctl help`。
- `--headless`/CLI 版**只关闭**托盘、GPUI 与桌面启动探测（插件核对、AT-SPI 自动启用、IBus/RemoteDesktop 状态查询）；它**仍然启动热键线程**（Fcitx5、纯 X11 `XGrabKey`、满足条件的 Wayland GlobalShortcuts Portal），也仍运行设备观察线程与自动更新检查。无界面模式不会显示选区预览 UI：按下选区快捷键会直接执行选区润色并自动确认结果。不要把“无界面”理解成“没有全局快捷键监听”或“不会请求 Portal 授权”。

## 4. 会话隔离与运行安全

- 后端单实例使用按用户私有目录中的套接字，不使用全局 `/tmp` 固定名（无 `XDG_RUNTIME_DIR` 时才回退到带 uid 的私有目录）。父目录权限不满足（属主不对、组/其他人可写、是符号链接）会拒绝启动或绑定；不要自行 chmod 管理员选择的共享运行时目录。若旧版本曾在临时目录创建 `0755` 的 `openless-<uid>`，先人工确认归属并改为 `0700` 再使用新控制套接字。
- 控制套接字文件 `0600`、持有同路径锁、内核 peer UID 校验；绑定拒绝活跃套接字/符号链接/普通文件；只替换属当前用户且连接被拒绝的陈旧套接字。清理只删除本实例创建的 inode。锁文件故意保留以避免 unlink/recreate 竞态。
- 后端数据目录在打开 Core 数据前就检查并持有 `.backend.lock`；两个登录会话即使 `XDG_RUNTIME_DIR` 不同也不能并发写同一数据目录，第二个会明确失败而不是破坏历史/凭据。支持的是不同配置目录并发，不是一个配置的跨会话共享。
- 不要把秘密写进命令行/复合命令历史；控制套接字是同用户本机 IPC，但同用户内所有进程理论上都能连接，按系统正常信任边界保护你的账户。远程输入（可选、显式开启的 LAN HTTPS 服务）与此本地控制面独立，见 [手机远程输入指南](guides/remote-input.md)。
- 登录/锁屏/休眠时，会话语义（登录会话观察器）会围栏麦克风/预卷/电平流、撤销 AT-SPI 代际、取消 Core 语音/选区、丢弃 Voice Edit 草稿并清理 Ask，不会在锁屏时调用 stop/transcribe/insert；锁屏期间不会恢复旧录音。详情与 strict 边界见生命周期文档。

## 5. 构建与打包（开发/维护者）

常规入口：

```sh
./build test linux          # 运行 Linux 检查/测试，产出并暂存 DEB/RPM 到 artifacts/linux/
./build check linux --no-package   # 只做检查/测试，不打包
./build linux               # 打包并暂存 artifacts/linux/
```

版本由根 `version.json` 的 `version` 与 `revision` 统一维护；`VERSION`、`openless-all/linux/host/package-revision`、`openless-all/linux/runtime/package-revision` 是由 `./build version sync` 生成的受控镜像。不要手改这些派生文件来做调试；发布修订要与受控 `package-revision` 一致。

**本地调试构建（显式本地修订）**：

```sh
# 从仓库根执行（默认 edition=ui, formats=all；N 必须是正整数）
bash openless-all/linux/scripts/package-linux.sh --formats deb --local-revision 1234
# 也可显式指定版本：
bash openless-all/linux/scripts/package-linux.sh --edition cli --formats deb --local-revision 1234
```

- `--local-revision N` **只接受分开写法**（不支持 `--local-revision=N`）；读取根 `VERSION`，拼接为 `<VERSION>-<N>`。它不能与 `OPENLESS_LINUX_VERSION` 同时设置，会在 CI（`CI=true`/`1` 或 `OPENLESS_LINUX_CI=1`）被拒绝。`--edition`（`cli|ui|all`）和 `--formats`（`deb|rpm|all`）支持分开或 `=` 写法；默认 `ui` 与 `all`。这是调试用途，不改变受控发布版本元数据。

**正式打包（批量、受控版本）**：

```sh
# 从仓库根执行；必须用 Bash
export OPENLESS_LINUX_VERSION="$(<VERSION)-$(<openless-all/linux/host/package-revision)"
bash openless-all/linux/scripts/build-linux-packages.sh all
```

- 更推荐的等价生成方式是从受控版本状态计算（CI 使用同一 helper，避免 `VERSION`/修订镜像不一致）：

```sh
export OPENLESS_LINUX_VERSION="$(node --input-type=module -e 'import {readLinuxPackageVersion} from "./scripts/cicd/lib/platforms/linux.mjs"; console.log(readLinuxPackageVersion())')"
bash openless-all/linux/scripts/build-linux-packages.sh all
```

- `build-linux-packages.sh` 的位置参数是 `all|deb|rpm|collect`；它**不转发** `--local-revision` 等本地调试参数。正式路径调用 `package-linux.sh` 时不传 `--local-revision`，而由 `package-linux.sh` 校验 `OPENLESS_LINUX_VERSION` 最后一个 `-` 后的修订串等于受控的 `host/package-revision`；不匹配直接失败。`collect` 模式把已验证的 Linux 产物收集到输出目录并校验 `SHA256SUMS`。
- 构建输出目录可用 `OPENLESS_PACKAGE_OUTPUT` 指定（默认 `${CARGO_TARGET_DIR:-openless-all/app/target}/linux-host-packages`）。UI 构建会重新构建并运行 Fcitx5 插件 CTest（除非 `OPENLESS_SKIP_FCITX5_PLUGIN=1`），也可用 `OPENLESS_HOST_BINARY`/`OPENLESS_DESKTOP_BINARY` 复用预构建二进制；`OPENLESS_SHERPA_RUNTIME_DIR` 提供固定 Sherpa 运行库时会随 UI 包携带，否则提示首次运行下载。CLI 版本跳过 GUI 与 Fcitx5 插件构建。
- 打包后校验：

```sh
bash openless-all/linux/scripts/verify-linux-host-packages.sh --formats deb
```

校验包身份/版本、载荷、ELF 依赖（拒绝打包系统库/禁止的 GUI/WebEngine 依赖）、桌面/元数据、启动器版本、Fcitx 插件 SHA-256 等。`OPENLESS_LINUX_FAST=1` 使用快速压缩（仅适合本地验证，不改变功能）；`OPENLESS_LINUX_CI=1` 供 CI 使用。

- 安装/卸载脚本（postinst/postrm）只有 `exit 0`：不枚举用户会话、不激活 D-Bus、不重启 Fcitx5 或 OpenLess、不切换输入法、不设置系统默认。不要依赖升级包来即时热更新正在运行的插件；见输入后端手册第 4.3 节。
- 包布局与依赖：DEB 的 UI 版与 CLI 版分别依赖 Fcitx5/D-Bus/音频/图形库与精简库；RPM 的 UI 版/Fedora 容器构建同理。当前只输出 `x86_64`。`--local-revision` 仅用于本地验证，别把其产物当作正式版本或依赖它做版本升级路径。

## 6. 日志与排障入口

- 应用日志：`<data-dir>/logs/openless.log`（`$OPENLESS_DATA_DIR` 优先，否则 `$XDG_DATA_HOME/OpenLess`，否则 `~/.local/share/OpenLess`）。默认级别 `info`；启动时超过 2 MiB 轮转为 `openless.log.1..3`，只保留 3 个旧文件。级别来源优先级：`OPENLESS_LOG` → `RUST_LOG` → `logs/level` → `info`；只在启动读取，修改后需要重启后端。支持 `debug` 或 `target=level,...` 前缀匹配。
- Fcitx5 插件（`libopenless.so`）的日志走 Fcitx5 日志通道（类别 `openless`），不保证进入应用日志；`CommitDictationTarget rejected: <reason>` 只在 Fcitx5 日志里，reason 是固定码，不含正文。`get_linux_input_plugin_status` 是更可靠的只读状态入口。
- 插件逐键诊断：`OPENLESS_HOTKEY_TRACE=1`（作用于 Fcitx5 进程环境）或创建 `~/.config/fcitx5/openless-hotkey-trace` 后约 5 秒内生效，打印 `[trace] key sym=... states=...`；诊断完删除标记/环境并重启 Fcitx5。它是主动修改环境的排障动作，不是只读自查。
- 应用内/控制命令导出错误日志会把当前与轮转应用日志合并写到 `~/Downloads/<fileName>`（写入动作）；公开前请删掉程序名、本地路径等个人数据。完整的只读自查命令、判读与隐私边界见 [输入后端手册第 7 节](linux/input-backends-and-troubleshooting.md#7-日志与只读自查)。
- 常见排障结论见 [输入后端手册第 8 节](linux/input-backends-and-troubleshooting.md#8-排障手册按现象分诊)（目标不可用、Fcitx5 插件/热键、输入法恢复、音频订阅、Omni 回显、云同步超时、凭据锁）。

## 7. 验证覆盖与已知限制

- CLI 自动化测试覆盖：控制传输边界（64 KiB 请求/4 MiB 响应/10 秒读取/32 连接/UTF-8/换行）、套接字私有权限与陈旧检查、Bash 5 字符偏移与旧版兼容助手、生成绑定拒绝注入、`events` 的 NDJSON/刷新/关闭、`tui` 退役错误等；详见 `openless-all/linux/runtime/src/ctl.rs` 与 `ctl_transport.rs`。
- 真实 shell/编辑器版本（尤其老 Bash、非 UTF-8 区域设置、tmux 版本差异、Neovim 配置）仍需在目标机手工验收；测试并不等价于“所有版本均已实测”。
- 当前 Linux 手册的完整状态声明、已实测/未验证边界见 [输入后端手册第 9 节](linux/input-backends-and-troubleshooting.md#9-验证状态与旧文档校正)。
- 最常被误写的旧行为：自动剪贴板回退、单通道热键二选一、安装即热更新 Fcitx5 插件、Fcitx5/IBus 自动切换、Voice Edit/Ask 在桌面 UI 可用、CLI `ask`/`compose`/`tui` 可用、基于 `--local-revision=...` 或任意包版本号做正式调试——这些都不符合当前实现，详见配套手册。
