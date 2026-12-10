# OpenLess · Iced Windows Probe

独立的 Windows 原生 UI 框架可行性实验 Demo（Iced 0.14 + tiny-skia 软件渲染 + Win32），不链接 Tauri、WebView 或生产 `openless-core`，不读取生产配置/账号，ASR/LLM/问答/历史均使用 mock。现阶段不发布正式版、不替换原应用。

## 运行、安装与验证

- **本地参考命令**（仅在 Windows 云端/目标机运行）：`cargo test --release --locked`、`cargo build --release --locked`、`scripts/smoke.ps1`。
- **便携运行 / 安装卸载**：解压后可直接运行 `openless-iced-probe.exe`（日志输出 `%TEMP%/openless-iced-probe-<pid>.jsonl`，用 `./run.ps1` 则写回应用目录）；或运行 `install.cmd`（兼容 PowerShell 5.1，校验 exe SHA256 后安装至 `%LOCALAPPDATA%\Programs\OpenLess-Iced-Probe`），通过 `uninstall.cmd` 或 Windows「设置 → 应用」卸载（保留 `reports` 目录）。
- **快捷键**（请先退出生产 OpenLess 避免冲突）：`Ctrl+Alt+F8` 模拟录音并经真实 `SendInput` 落字；`Ctrl+Alt+F9` 取消；`Ctrl+Alt+F11` 替换真实选区；`Ctrl+Alt+F10` 打开独立问答窗口（聚焦输入；语音浮窗全程保活原输入框焦点）。

## 核心 Win32 机制与边界矩阵

- **非激活浮窗**：隐藏创建 + `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`、`SWP_NOACTIVATE`、`WM_MOUSEACTIVATE → MA_NOACTIVATE` + 窗口子类防止 winit 覆写样式；按 `MonitorFromWindow`/`GetMonitorInfo` 工作区定位避开任务栏。
- **写回安全**：完成前切应用、切同窗口原生控件（`GetGUIThreadInfo` 焦点 HWND）或按住修饰键时阻止写回，结果保留在内存历史可手动复制；`SendInput` 非原子事务，同 HWND 下的浏览器多 DOM 控件需靠后续 UIA 集成区分。

| 维度 | 当前 Demo 实现 | 验证状态与未覆盖边界 |
| :--- | :--- | :--- |
| 快捷键 / 浮窗不抢焦点 / 取消与过期校验 / 独立问答窗口 | 真实 Win32 `RegisterHotKey`、非激活工具窗复用、generation 校验与 `Popups` API | 云端烟测覆盖单屏/WinForms；需实机核对多屏混合 DPI、负坐标、400px 窄窗与 100–200% 缩放 |
| 文本与选区落字 / 中文排版 | 真实 Unicode `SendInput` + Iced `advanced-shaping`（Microsoft YaHei UI） | 云端验证中文/emoji 消费；微软拼音候选窗、VS Code、浏览器 DOM、Word 与 UIPI 管理员目标需实机 |
| 生产能力与桌面shell | 业务阶段/问答/历史均 mock；无连续并发队列、按住说话低级钩子、托盘/开机自启、透明胶囊、真实音频/ASR/LLM/云同步、签名与 ARM64 | 本 Demo 仅验证 Win32 窗口与输入基座，不替代生产链路验收，内存样本亦不与 Tauri 直接类比 |
