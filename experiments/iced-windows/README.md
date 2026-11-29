# OpenLess · Iced Windows Probe

这是独立的 Windows 框架可行性 demo，位于 `experiment/iced-windows-probe` 分支。使用 Iced 0.14、tiny-skia 软件渲染和 Win32，不链接 Tauri、WebView 或生产 Core，不读取生产配置或账号。ASR、LLM、问答、历史初始内容均使用 mock。

## 在 Windows 上使用

1. 从本分支的 **Iced Windows probe** Actions 下载 `openless-iced-windows-x64-<提交>` 制品，解压整个文件夹。无需安装 Node、Rust 或 WebView2。
2. 双击 `install.cmd`，按当前用户安装到 `%LOCALAPPDATA%\Programs\OpenLess-Iced-Probe`，之后从桌面或开始菜单启动。无需管理员权限。也可直接双击解压目录里的 `openless-iced-probe.exe` 便携运行。如需将报告保存在应用目录，在 PowerShell 运行 `./run.ps1`；直接启动 exe 的报告在 `%TEMP%/openless-iced-probe-<进程号>.jsonl`。
3. 在主窗口修改模拟识别结果；默认包含中文和 emoji。将焦点放到记事本等外部输入框，按下并松开 **Ctrl+Alt+F8**。经过约 4.2 秒的模拟录音、转写与润色，结果通过真实 `SendInput` 写入输入框。
4. 按 **Ctrl+Alt+F9** 取消。选中外部输入框中的文本，按 **Ctrl+Alt+F11**，使用固定 mock 改写结果替换真实选区。
5. **Ctrl+Alt+F10** 打开可输入的独立问答窗口；输入问题后回车，显示 mock 回答。问答窗口会主动获取焦点；语音浮窗应一直保留原输入框焦点，包括点击浮窗空白区域或取消按钮时。
6. 主窗口支持中文/英文切换、100%—150% UI 缩放、可调整窗口尺寸、滚动历史与复制结果。继续按 F8 会取消当前任务，待任务完成后可再次输入。

快捷键均需同时按 Ctrl+Alt。请先退出生产 OpenLess，避免快捷键冲突。主窗口出现 `Hotkey` 错误表示注册失败，不能当作通过。

## 安装与卸载脚本

解压后双击 `install.cmd` 安装；双击 `uninstall.cmd`、开始菜单的 `Uninstall OpenLess Iced Probe`，或 Windows 设置 → 应用 → `OpenLess Iced Probe` 卸载。脚本兼容系统自带的 Windows PowerShell 5.1，`.cmd` 仅为本次进程设置执行策略，不修改机器的长期策略。

也可在解压目录的 PowerShell 中执行：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\uninstall.ps1
```

安装脚本校验包内 exe 的 SHA256，复制独立 Demo 文件，创建当前用户的快捷方式与卸载条目。卸载只停止该安装路径下的 Demo 进程，删除有归属标记的 Demo 文件和对应快捷方式/注册项；额外放入的文件及 `reports` 目录保留。便携运行无须安装，退出后直接删除解压文件夹即可。重装前先关闭已安装的 Demo。

结果完成前切换应用或切换到同一窗口内另一个原生输入控件时，写回被阻止，结果仍保存在本次运行的内存历史里，可复制恢复。程序不自动抢回焦点，也不改动剪贴板来完成输入；复制历史是显式的剪贴板操作。按住 Ctrl/Alt/Shift/Win 到完成时也会阻止写回。

## 如何判断迁移是否可行

先看 [TEST-MATRIX.md](TEST-MATRIX.md) 的真实实现、mock 和未覆盖边界，再在 Windows 实机逐项验收。云端的成功只证明对应 runner 与测试控件的行为。浏览器 DOM 输入框、管理员窗口、中文输入法、跨屏 DPI 与特定编辑器需要实测。

浮窗使用 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`、`SWP_NOACTIVATE`、`WM_MOUSEACTIVATE → MA_NOACTIVATE`，并通过窗口子类保护被 winit 重写的扩展样式。窗口以隐藏状态创建，完成配置后才显示。显示位置使用目标窗口所在显示器的工作区，避开任务栏。独立问答通过统一 `Popups` API 创建、聚焦、关闭与释放。

`SendInput` 返回成功表示系统接受输入事件，不等于任意软件已经消费文本。因此报告使用 `input_sent`；自动烟测会额外读取外部文本框的最终内容，核对中文、emoji 和选区替换。

## 云端构建与证据

[独立 Windows workflow](https://github.com/Open-Less/openless/blob/experiment/iced-windows-probe/.github/workflows/iced-windows-probe.yml) 只构建这个 crate，在 `windows-latest` 上运行状态机测试、Windows PowerShell 5.1 安装/重装/卸载检查与真实桌面烟测，上传 exe、安装/卸载脚本、锁文件、源码 SHA、exe SHA256、JSONL 事件、逐项结果、截图及单次内存样本。测试产物和 Cargo 下载/编译目录使用带归属标记的临时目录，上传证据后清理。

内存样本没有同条件的 Tauri 基线，不能据此声称降低了多少内存；tiny-skia 与未来 wgpu 的性能也需要分别测量。现阶段不发布正式版本、不替换原应用、不修改生产工作区。

云端命令：`cargo test --release --locked`、`cargo build --release --locked`，随后执行 `scripts/smoke.ps1`。`Cargo.lock` 首次由云端生成并作为证据上传，再纳入分支；后续使用 `--locked`。
