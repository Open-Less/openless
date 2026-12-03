# Linux 后端 API Gap Matrix

> 基准：当前工作树 `feat/linux-qt-host`，package revision 244。此表只记录 Linux Host/Web/CLI 的实际接口；Core API 与建议新增抽象分开。旧 PR #1446 只作为历史证据，不作为当前状态证明。
>
> 状态：`Present+Tested` 已有源码和本地验证；`Present+Untested` 已有源码但缺少对应实机证据；`Partial` 有回退或仅部分路径；`Missing` 当前没有 Linux 实现；`Deferred` 有意不阻塞基础后端。

## 1. 对外入口

| API 家族 | 当前入口 | 实现位置 | 状态 | Linux 机制/限制 |
|---|---|---|---|---|
| CLI 控制 | `openless ctl dictate/start/stop/cancel/toggle` | `openless-all/linux/web/src/ctl.rs:862`、`handle_request` | Present+Tested | 私有 Unix socket；TTY 不抢占 shell |
| CLI JSON | `dictate --json`、错误 JSON | `linux/web/src/ctl.rs` | Present+Tested | stdout 为单个 JSON；诊断走 stderr/TTY 非 JSON 路径 |
| daemon/status | `daemon start/stop/status`、`ping/status` | `linux/web/src/ctl.rs` | Present+Tested | 用户级进程；无 root |
| 配置 | `config_get/set/call` | `linux/web/src/ctl.rs` | Present+Tested | `config_call` 只接受 dispatcher 白名单 |
| 图形/系统 dispatcher | `get_app_style_routing`、`pick_directory`、`open_external_url`、`export_audio_recording` 等 | `linux/web/src/system.rs:243-336` | Present+Tested | Portal → 桌面工具回退；URL 需方案校验 |
| SIWC | `siwc_status/models/action` | `linux/web/src/siwc_api.rs:6-46` | Present+Untested | 浏览器/账户动作依赖外部授权 |
| TTY UI | `tui`、终端录音 | `linux/web/src/tty_ui.rs`、`ctl.rs` | Present+Tested | 线性、安静、静默阈值停止 |

## 2. Linux 原生适配

| 能力 | Rust 实现 | 底层接口 | 状态 | 备注 |
|---|---|---|---|---|
| 麦克风枚举/录音 | `host/src/audio.rs`、`capabilities.rs`、`web/src/main.rs` | CPAL，PipeWire/PulseAudio features | Present+Tested | ALSA-only 不应宣称已支持；热插拔/daemon 重启仍需补强 |
| 音频提示/VAD | `host/src/audio_cue.rs`、`terminal_vad.rs`、`audio_mute.rs` | CPAL/外部音频工具/静默检测 | Present+Tested | 首字、提示音、异常恢复需继续做故障注入 |
| Fcitx5 目标提交 | `host/src/fcitx5.rs`、`native_insertion.rs`、`scripts/linux-fcitx5-plugin/openless.cpp` | Fcitx5 D-Bus/Input Context | Present+Tested | Fcitx5 优先；提交结果仍需细分 Unknown/NotInserted |
| AT-SPI 文本访问 | `host/src/text_access.rs` | AT-SPI Accessible/Text/EditableText | Partial | 仅对已确认目标操作；不等于任意窗口通用注入 |
| 剪贴板回退 | `host/src/clipboard_fallback.rs`、`fcitx5.rs` | `wl-copy`/`wl-paste`、`xclip`/`xsel`、Fcitx5 | Partial+Tested | 依赖焦点/ownership；不保证富剪贴板完整恢复 |
| 选区/全字段 | `host/src/selection.rs`、`text_access.rs` | Fcitx5 surrounding/AT-SPI | Partial | selection-only 可用；完整 full-field Voice Edit 尚未完整接通 |
| 活动应用 | `host/src/active_window.rs` | Fcitx5、AT-SPI、Hyprland/Sway、X11 | Partial+Tested | Wayland 无通用全局活动窗口 API |
| 全局快捷键 | `host/src/global_shortcuts.rs`、`x11_hotkeys.rs`、`settings.rs` | GlobalShortcuts Portal、X11 XGrabKey、Fcitx5 | Present+Tested | Portal 授权已测；重连/撤销需继续增强 |
| 文件选择 | `host/src/portal_picker.rs`、`web/src/system.rs` | FileChooser Portal、kdialog、zenity | Present+Tested | headless 应使用显式路径 |
| 外部 URL/文件 | `host/src/desktop.rs` | `xdg-open`/桌面 launcher | Present+Tested | 只允许受控 URL scheme；禁止 shell 拼接 |
| Wallet | `host/src/credentials.rs`、`linux_access.rs`、`passive_secret.rs` | Secret Service/keyring | Present+Tested | 显式 unlock；不导出明文凭据 |
| 单实例/锁 | `web/src/host.rs`、`host/src/single_instance.rs` | XDG runtime/data、lock、Unix socket | Present+Tested | 多 UID 已验证；自定义目录保持严格校验 |
| 生命周期 | `web/src/lifecycle.rs`、`host.rs`、`ctl_transport.rs` | SIGTERM/SIGINT/SIGHUP、socket cleanup | Present+Tested | logind/锁屏/睡眠感知尚未完整 |

## 3. Core 已有但 Linux 未完整接通

| 能力 | Core/前端证据 | Linux 状态 | 后续动作 |
|---|---|---|---|
| 新版 Ask Host | `openless-core` QA/Ask 相关 API、前端 Ask/附件调用 | Partial | 保留旧 `qa_*`；新版 session、attachment、context consent 单独设计 |
| full-field Voice Edit | Core voice-edit/session 相关接口 | Missing/Deferred | 先完成 target transaction/快照契约，再接 AT-SPI/IME |
| 本地 ASR | Foundry/Sherpa 相关 Core API | Deferred | 独立 feature gate；区分 installed/runtime_ready/loaded |
| Voice Activation | Core `voice_activation` 与 `stop_voice_activation` | Deferred | Linux engine/权限/锁屏策略未完成；不能返回成功 no-op |
| IBus | `scripts/linux-ibus-plugin` 与 GNOME 需求 | Missing/Partial | 合法 Engine 上下文闭环；不向 ibus-daemon 随意发送 CommitText |
| PipeWire 事件 | 当前仅以设备枚举/恢复路径为主 | Partial | Registry/Metadata 或等效订阅；设备消失时明确终止，不偷偷换麦克风 |
| logind/session | 当前无完整 login1 生命周期适配 | Missing | 锁屏、睡眠、用户切换、恢复后重探测 |
| HTTP 跨 UID 认证 | Unix socket 已有 UID 边界；图形 HTTP 另有来源校验 | Partial | 不把 loopback/origin 校验描述成 SO_PEERCRED；明确发布边界 |
| Wallet-independent cloud credentials | Core 云同步需要凭据 | Missing/Deferred | 先定义密钥模型、迁移和回滚；不落明文 |

## 4. 明确不属于 Linux Host 当前交付

- iced 窗口、渲染、layer-shell、wgpu/winit 和窗口内 clipboard。
- Windows/macOS 平台 API。
- Qt/GTK/React 迁移期间的新产品功能；仍在发布链的旧入口只做必要安全修复。
- RemoteDesktop/libei 作为中文输入主通道。
- 无授权截图、浏览器 DOM、屏幕流或跨应用隐形监控。

## 5. 证据缺口

优先补充而非重复实现：

1. PipeWire/WirePlumber 重启、蓝牙 profile、默认 source 变化；
2. Fcitx5 重启、Portal Session Closed、授权撤销后的恢复；
3. logind 锁屏/睡眠/用户切换；
4. GNOME+IBus 安装和能力探测；
5. AT-SPI 密码字段、焦点切换、Unicode/Emoji；
6. Zsh/Fish/Neovim 和纯 SSH/TTY；
7. HTTP 发布入口的真实绑定、来源检查和大小限制。
