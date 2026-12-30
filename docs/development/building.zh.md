# 构建 OpenLess

[English](building.md) · [文档目录](../index.md) · [CI 与发布](cicd-and-releasing.md)

## 桌面开发

在仓库根目录执行命令。安装 Node.js 22 或更高版本、npm 和 Python 3。使用 rustup 安装 Rust，让 [rust-toolchain.toml](../../rust-toolchain.toml) 选择编译器和工具。默认构建无需拉取服务端子模块。

| 系统 | 还需准备 |
| --- | --- |
| macOS 14 及以上 | 包含 Swift 的命令行工具。构建 iOS 时还需要 Xcode 以及真机或模拟器 SDK。 |
| Windows | 开发者 PowerShell、Visual Studio 的 x64 与 x86 C++ 工具、Windows SDK。将 `./build` 替换为 `.\build.cmd`。 |
| Linux | CMake、Vulkan 驱动和[原生开发包](../../.github/actions/setup-linux-deps/action.yml)。打包桌面版时需要 Fcitx5 开发包。 |

### 本地运行

执行 `./build local` 编译本机版本。输出末尾会显示程序路径。加上 `--run` 可以直接启动，加上 `--mode fast` 可以构建关闭 ThinLTO 的优化版。本地桌面构建省去安装包、输入法动态库和签名步骤。

[本地构建脚本](../../scripts/cicd/lib/platforms/local.mjs)使用独立身份。数据目录名为 `OpenLess Local`。macOS 和 Windows 的标识为 `com.openless.app.local`，Linux 为 `top.openless.linux.local`。需要另一份隔离实例时，在编译前**同时**指定 `OPENLESS_BUNDLE_ID` 和 `OPENLESS_APP_DIR_NAME`。Linux 还可以通过 `OPENLESS_DATA_DIR` 指定运行时数据目录。直接使用 `cargo run` 不会自动设置本地身份。

桌面构建默认使用 `apps/desktop/target` 或 `apps/desktop/linux/target`。可通过 `CARGO_TARGET_DIR` 覆盖。多个工作区共用缓存前，先了解[本地缓存上限](cicd-and-releasing.md#local-cache)。

### 验证修改

```sh
./build version check
./build impact --base WORKTREE --jobs
./build check contracts
./build check core
./build check arch --structural-only
```

查看受影响的平台，在对应系统上执行 `./build check macos`、`./build check windows`、`./build check linux --no-package` 或 `./build check ios`。改动录音胶囊时，执行 `./build check capsule`。所需的工具和检查范围见 [CI 检查](cicd-and-releasing.md#checks)。

界面改动需要在运行中的应用内实际操作。逐档检查缩放和键盘导航，重启后确认设置保留。听写改动还要核对取消、目标应用焦点以及最终写入的文字。

Linux 界面测试需要安装[桌面验收依赖](../../.github/actions/smoke-desktop/action.yml)，包括 Xvfb 和长文本测试所需的 Noto CJK 字体。按[隔离验证指南](../../.agents/skills/verify-openless/SKILL.md)操作控件。

### iOS 模拟器冒烟测试

在 Apple 芯片的 Mac 上安装 Xcode 27 和支持 iPhone 15 Pro 的 iOS 17 或更新版本模拟器运行时，执行 `python3 apps/ios/scripts/test-simulator.py`。[脚本](../../apps/ios/scripts/test-simulator.py)构建模拟器应用，在新建的模拟器上运行六个用例，覆盖核心启动恢复、词典快照、纠错与历史同步、取消操作、麦克风权限被拒和从账号设置侧滑返回。脚本逐项核对测试结果，删除本次创建的模拟器，在本机 `apps/ios/Artifacts/` 保留 `.xcresult`。

手动运行 [iOS Dev IPA](../../.github/workflows/ios-dev-ipa.yml) 时，勾选 `simulator_smoke` 即可在 `./build check ios` 之后追加这组测试。通过后仍会构建未签名 IPA 并上传工作流产物。只跑冒烟测试时，使用本地命令。

运行[完整应用与界面测试](../../apps/ios/scripts/test.sh)时，使用已安装 OpenLess、启用其键盘并选用中文界面的专用测试模拟器。执行 `./build local ios` 后，将 `IOS_SIMULATOR_ID` 设为该模拟器的 UDID，再执行 `bash apps/ios/scripts/test.sh all`。真实麦克风采集和 SenseVoice 识别分别需要麦克风授权和本地模型。

## 打包

在对应的主机上执行 `./build test macos`、`./build test windows`、`./build test linux` 或 `./build test ios`，先检查再打包。仅打包时执行 `./build macos`、`./build windows`、`./build linux` 或 `./build ios`。在[产物目录](cicd-and-releasing.md#artifact-folders)查看结果。

- macOS 按本机架构生成 DMG 和更新包。没有 Developer ID 时使用临时签名。只有明确要求安装时，脚本才会安装应用。
- Windows 包含 x86 和 x64 的 TSF 动态库。Beta 生成 NSIS，符合条件的正式版还生成 MSI。在可丢弃的虚拟机中使用管理员终端验收安装，选择由管理员管理的目录，例如 Program Files。
- Linux 生成 DEB 和 RPM。桌面版带 Fcitx5 插件，命令行版共用后端。无界面模式和本地语音识别见 [Linux 指南](../linux-cli-and-fallbacks.md#local-speech-recognition)。
- 在 Mac 上运行 `./build local ios` 生成模拟器应用。运行 `./build ios` 生成未签名的真机 IPA。另见[键盘来源](../../apps/ios/KEYBOARD.md)和[外部材料](../../apps/ios/MATERIALS.md)。

Android 和 HarmonyOS 暂停分发构建。宿主验证、签名和升级要求见 [Android](../../platforms/android/README.zh.md)、[HarmonyOS](../../platforms/harmony/README.zh.md) 和[移动端构建](future-platforms.md)。

桌面应用由 GPUI 渲染。为兼容现有分发流程，[打包工具](../../packaging/desktop/)仍使用 Tauri CLI 和 `-tauri` 标签后缀。发布时保留[组件署名和许可文件](../ATTRIBUTION.md)。
