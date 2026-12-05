# OpenLess GPUI Demo

Windows 迁移实验。主界面和语音悬浮窗使用 GPUI + GPUI Kit 0.12.0。概览数据、录音和识别结果使用 mock，系统托盘、全局快捷键和跨应用输入走 Windows 原生接口。

## 在 Windows 试用

双击 `OpenLess-GPUI-Demo-win-x86.exe`。关闭主窗口后，系统托盘里的「打开 OpenLess」可以重新打开主窗口，「退出」会结束程序。托盘也可以切换「悬浮窗鼠标穿透」。首次启动若快捷键注册失败，主界面下方会显示错误。

1. 打开记事本，切换到英文键盘，在已有文字中放置光标。
2. 按 `Ctrl+Alt+F8` 开始。仍可在原处打字，屏幕底部应出现胶囊。
3. 再按 `Ctrl+Alt+F8` 或点击「停止」。约 650 毫秒后应在记事本中看到 `OpenLess 模拟听写，测试 123 🎙️。`。
4. 按 `Ctrl+Alt+F9` 或点击「取消」，测试另一轮。鼠标穿透模式用快捷键结束或取消。
5. 点概览的「全部记录 →」查看页码和写回历史。输入目标变化或检测到输入法时，可从最近记录复制结果。历史随 Demo 退出清空。

日志在 `%LOCALAPPDATA%\OpenLess GPUI Demo\demo.log`。每行记录进程号 `pid`，相关事件还会记录窗口和输入控件标识，以及系统接受的输入事件结果。测试时以目标应用的最终文字、光标和候选框为准。完整项目见 [验收清单](TEST-MATRIX.md)。

## 0.1.2 复测

退出旧版 Demo 和占用 `Ctrl+Alt+F8` 的正式版 OpenLess，再运行新版。启动日志应出现 `demo started version=0.1.2`。

1. 用英文键盘在记事本起录，按 `Ctrl+Alt+F8` 停止后继续按住 Ctrl+Alt 约 1.6 秒。胶囊应提示「请松开修饰键…」，松开后在原光标处只写入一次。另起一轮在转写期间再按一次 `Ctrl+Alt+F8`，核对 `stop ignored`，放开后本轮仍能写入。
2. 分别在等待松键时取消、切换输入目标，或在停止后保持按住 4 秒触发超时。三种情况下都不应写入。取消不会产生识别记录，切换目标和超时的结果保存在最近识别。切回输入框后松键，确认没有迟到写入。
3. 启动第二个实例，检查主界面只显示中文快捷键占用提示。日志应保留错误详情，并可按 `pid` 区分两次启动和退出。首轮录音应看到 `overlay shown` 的 `native_visible=true` 与 `overlay frame callback`。胶囊是否实际显示以屏幕截图为准。
4. 回归 `en-IE`、`en-US` 和微软拼音。英文键盘下检查焦点、剪贴板和完整文字。保持拼音候选时应保留原组合及焦点，结果进入最近识别。

## 本地构建

从仓库根目录在 macOS 运行以下命令。需要 Rust 的 `i686-pc-windows-msvc` 目标、`cargo-xwin`、LLVM、Python 3 和 `patch`。SDK 和依赖从各自的上游下载，编译与链接在本机执行。

```sh
rustup target add i686-pc-windows-msvc
bash experiments/gpui-windows/build-x86.sh
```

产物在 `experiments/gpui-windows/dist/OpenLess-GPUI-Demo-win-x86.exe`。打包脚本在 `target` 中复制并补丁处理 GPUI Windows 0.3.15 的调试渲染器。它嵌入原版 HLSL 源码，由 Windows 的 `d3dcompiler_47.dll` 在运行时编译，同时嵌入 GPUI Kit 图标。Cargo 全局缓存无需改动。

有本地 Windows 开发机时，也可以从 VS 2022 Developer PowerShell 用带 Windows SDK `fxc.exe` 的 MSVC 环境运行 `cargo build --locked --release --target i686-pc-windows-msvc`。macOS 和 Linux 可用 `cargo run --locked` 预览概览与历史页面。
