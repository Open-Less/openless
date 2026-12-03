# Linux Backend Compatibility Audit

> 审计基准：当前工作树 `feat/linux-qt-host`，HEAD `e90871b9` 及工作区改动；package revision 244 的已执行验证作为补充证据。旧 PR #1446 仅作为历史对照。
>
> 本文是 W0 事实审计，不表示所有条目已经修复。没有实机证据的项目标为 `Present+Untested`、`Partial` 或 `Not Run`。

## 1. 当前控制流

```text
openless ctl / frontend
        ↓
Linux Web control socket / dispatcher
        ↓
openless-linux-host::LinuxHost / LinuxBackendRuntime
        ↓
openless-core::OpenLessBackend
        ↓
CPAL、Fcitx5、AT-SPI、Portal、Secret Service、X11/Wayland 工具
```

关键入口：

- `openless-all/linux/web/src/ctl.rs`：CLI、控制 socket 请求、TTY/JSON 输出、配置命令白名单。
- `openless-all/linux/web/src/ctl_transport.rs`：Unix socket 传输和生命周期。
- `openless-all/linux/web/src/host.rs`：runtime socket、数据目录锁、单实例边界。
- `openless-all/linux/web/src/system.rs`：系统 dispatcher 和应用/文件/录音操作。
- `openless-all/linux/web/src/main.rs`：Web/headless host 启动、Core/Host 组装。
- `openless-all/linux/host/src/backend.rs`、`lib.rs`：Linux Host runtime。
- `openless-all/app/crates/openless-core/src/api.rs`：录音、听写、QA、设置和业务状态机。

## 2. 已确认完成

| 项目 | 当前证据 | 状态 |
|---|---|---|
| CLI start/stop/cancel/toggle/dictate | `linux/web/src/ctl.rs` 的 `handle_request` 和 `run_cli` | Present+Tested |
| `--json` 错误输出 | `linux/web/src/ctl.rs` | Present+Tested |
| Unix socket、私有 runtime、数据锁 | `web/src/host.rs`、`ctl_transport.rs` | Present+Tested |
| 多 UID 隔离 | 本地 multi-UID 实测记录 | Present+Tested |
| Portal GlobalShortcuts 基础授权 | enable/status/disable 实测记录 | Present+Tested |
| PipeWire 虚拟麦克风真实 ASR | package 244 验收记录 | Present+Tested |
| 空音频安全失败 | `emptyTranscript` 实测记录 | Present+Tested |
| Fcitx5 插件诊断、文本提交和热键 | `host/src/fcitx5.rs`、`global_shortcuts.rs` | Present+Tested/Partial |
| Portal/kdialog/zenity 文件选择 | `host/src/portal_picker.rs`、`web/src/system.rs` | Present+Tested |
| Secret Service status/unlock/read/write | `host/src/credentials.rs`、`linux_access.rs` | Present+Tested |
| 应用风格路由和应用图标 | `web/src/system.rs`、Core app style routing | Present+Tested |

## 3. 需要优先补证据或修复的项目

### A1：输入提交结果仍需明确区分 Unknown

- 位置：`openless-all/linux/host/src/fcitx5.rs`、`native_insertion.rs`、Core dictation completion path。
- 风险：D-Bus 超时或连接断开时，目标应用可能已经提交文本；如果直接转 clipboard 或重试，可能造成重复文本或写入新焦点。
- 现状：存在 Fcitx5/AT-SPI/clipboard 回退链，但需要核对每个 commit failure 的语义。
- 处理：形成 `Inserted / CopiedFallback / NotInserted / OutcomeUnknown` 的稳定 DTO 或等效 Core error；Unknown 禁止自动重试。
- 验证：提交后断开 D-Bus、切换焦点、重复 stop/cancel、目标进程退出。
- 状态：`Partial`。

### A2：敏感上下文读取门禁

- 位置：`openless-all/linux/host/src/host_context.rs`、`text_access.rs`、Fcitx5 插件 `surroundingTextFor()`。
- 风险：程序名过滤不能替代 Password/Sensitive input-context 标志；读取后再过滤仍可能把敏感内容带入进程内存和日志。
- 处理：在调用 reader/AT-SPI read 前拒绝敏感目标；日志只保留状态、长度、脱敏 app id。
- 验证：密码框、浏览器登录字段、焦点切换和取消观察任务，证明敏感场景不调用读取接口。
- 状态：`Partial/需源码逐行复核`。

### A3：PipeWire 生命周期不是完整事件订阅

- 位置：`openless-all/linux/host/src/audio.rs`、`capabilities.rs`、`audio_mute.rs`、`linux/web/src/main.rs`。
- 风险：设备枚举成功不代表可以处理蓝牙 profile、虚拟节点、默认 source 改变和 PipeWire 重启。
- 处理：先复用当前 CPAL/Pulse 路径；必要时增加 registry/metadata 订阅或低频 reconciler。正在录音时设备消失必须明确失败，不自动换另一支麦克风。
- 验证：虚拟源、蓝牙、默认源切换、PipeWire/WirePlumber 重启、USB 拔插。
- 状态：`Partial`。

### A4：Fcitx5/GlobalShortcuts 重连

- 位置：`openless-all/linux/host/src/fcitx5.rs`、`global_shortcuts.rs`、`hotkeys.rs`、`web/src/hotkeys.rs`。
- 风险：D-Bus owner 变化、插件重载或 Portal Session Closed 后，监听可能退出或状态变为假成功。
- 处理：定义 `Disconnected → Reconnecting → Ready`；幂等恢复；授权撤销返回 `PermissionRequired`，不得自动替用户启用输入法或重启无关服务。
- 验证：`fcitx5 -r`、Portal 后端重启、Session Closed、长按期间断线。
- 状态：`Partial`。

### A5：logind/锁屏/睡眠

- 位置：当前 Host 尚未形成完整 login1 生命周期模块。
- 风险：锁屏、睡眠、用户切换时，麦克风和输入 target 可能继续存活。
- 处理：增加可选 login1 adapter；无 user/system bus 时返回 `Unavailable`，不阻塞普通 CLI；挂起前停止采集并使 target ticket 失效，恢复后重新探测。
- 验证：锁屏/解锁、Suspend/Resume、fast user switching、SSH/无 DBus。
- 状态：`Missing`。

### A6：IBus 生产闭环

- 位置：`openless-all/scripts/linux-ibus-plugin/`；当前生产 Host 路径主要在 `linux/host/src/fcitx5.rs`。
- 风险：不能通过向 ibus-daemon 任意发送 `CommitText` 宣称支持 GNOME IBus。
- 处理：合法 IBus Engine 的 FocusIn/Out、SetSurroundingText、CommitText 和可选安装注册；不得切换用户默认输入法。
- 验证：GNOME Wayland + IBus 安装、启用 Engine、中文听写和选区。
- 状态：`Missing/Deferred`，优先级 P1。

### A7：HTTP 与 Unix socket 的安全边界必须分别描述

- 位置：`openless-all/linux/web/src/request_origin.rs`、`main.rs`、`host.rs`、`ctl_transport.rs`。
- 风险：loopback、Origin 和 Fetch metadata 不是跨 UID 的 `SO_PEERCRED`。旧 PR 的无鉴权结论也不能直接套用当前实现。
- 处理：W0 记录实际绑定地址、HTTP 路由、请求大小/连接超时、发布入口；CLI 继续使用私有 Unix socket。旧 HTTP 不新增产品 API。
- 验证：不同 UID、恶意 Origin、超长 body、断开连接、无 GUI/headless。
- 状态：`Partial/需发布入口复核`。

## 4. 已有回退，不应误报为“完整原生支持”

| 能力 | 当前真实情况 |
|---|---|
| 文本插入 | Fcitx5 → AT-SPI → clipboard → stdout；不是任意 Wayland 应用通用注入 |
| 全局热键 | Portal → X11 → Fcitx5；Portal/Fcitx5 受桌面和输入上下文限制 |
| 活动窗口 | Fcitx5/AT-SPI/Hyprland/Sway/X11；GNOME Wayland 没有通用全局活动窗口 API |
| Wayland clipboard | `wl-copy`/`wl-paste` 工具回退；不是独立 native clipboard manager |
| Voice Edit | 当前以 selection-only 为主；full-field transaction 尚未完整实现 |
| Ask | 旧 QA 能力可用；新版 Ask context/attachment/consent 尚未完整接通 |
| 本地 ASR | Core 有相关方向，但 Linux 本地模型运行时未形成发布能力 |
| Voice Activation | Core 有状态机方向，但 Linux 常驻监听引擎未完成 |

## 5. W0 后的执行顺序

1. 先完成 A1/A2 的源码逐行复核和最小安全测试，不改变已验证 CLI 行为。
2. 补 A3 音频设备生命周期和 A4 Fcitx5/Portal 重连。
3. 增加可选 logind adapter，并保持无 DBus 的 CLI 可用。
4. 评估 IBus Engine；只有有真实 GNOME 需求时才引入可选安装/依赖。
5. 再处理 full-field Voice Edit、Ask Host、本地 ASR、Voice Activation 等独立工作包。

所有未执行的桌面测试保持 `Not Run`；不能用编译成功替代实机兼容性证据。
