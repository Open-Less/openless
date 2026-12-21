# OpenLess 当前进度

**Phase 1 录音所有权与时序。** 目标见 [GOAL](GOAL.md)，剩余工作见 [任务池](TASK_POOL.md)。从远端核过的 Beta 基线为 `2179aa270`。主仓分支 `refactor/openless-clean-architecture`，两个服务各用本地 `refactor/openless-v2`。没有推送或操作生产数据。

## 当前批次

- 已提交服务挂载、[Duo v2](../design/ios-iphone-duo-design.md)、单根工作区与锁文件、Web 运行栈移除、共享原生音频与 TLS、图标、旧凭据恢复。参见 [模块所有权](ADR/0001-boundaries.md)、[工作区决策](ADR/0002-workspace.md)。
- 已迁出旧聚合目录。桌面与 iOS 的入口在 `apps/`，Rust 共享代码在 `crates/`，原生能力与未来平台在 `platforms/`，独立打包工具在 `packaging/`。已校验打包路径与签名，Windows 安装包从 TSF 双端契约读取协议号。DSH 事件适配固定 GitHub 来源和归档，六个供应商目录均与上游比对过。
- macOS 和 Windows 授权适配器已迁入独立原生包。状态查询不再试录，应用不重置系统权限；用户已启用的低延迟和语音唤醒仍可能在后台开流。iOS 采用统一权限快照，前台显式授权，键盘只报告最近确认。Linux 后台独立更新设备与权限快照，系统设置由显式操作打开。Wayland 快捷键仅在用户启用且 Portal 仍有绑定时自动恢复。旧版未保存启用记录，升级后需首次主动启用。

## 本地验证边界

- macOS ARM，Rust 1.99.0，Command Line Tools。Core 单元及集成测试 2,339 项通过、12 项忽略。SQLite 旧库、分库合并、未知字段、凭据与数据恢复测试使用合成样本。录音模块 125 项、Swift 共享包 65 项、音频转换 32 组通过。CoreHost 在 macOS 上 24 项通过、1 项忽略。
- 桌面主程序用例已纳入默认测试，构建辅助包统一命名空间。迁移快照在本机通过 383 项、忽略 7 项。Intel macOS 通过跨目标严格 Clippy，保留 TextStream 的进程与协议测试入口，未在 Intel 宿主执行。权限模块另有 10 项通过，GPUI 测试 35 项通过，剪贴板测试使用 AppKit 私有实例。桌面原生调试产物在独立应用标识和临时 HOME 下启动，SQLite v2 完整性检查与第二进程转交通过。迁移后的桌面安装脚本通过真实本地临时密钥签名样本及 6 项 DMG 布局测试。没有默认钥匙串或辅助功能授权，未验证真实开麦及跨应用插入。
- Ubuntu 24.04 ARM64 虚拟机，未挂载本机目录。图形端与命令行端 DEB 和 RPM 的架构及内容检查通过，实装图形端 DEB 后复跑启动与退出。安装依赖后运行 Linux 宿主、运行时、CPAL、TLS 测试。X11 虚拟显示下实测 GPUI 主窗、胶囊焦点、状态查询、关闭重开和退出。修复了独立 CLI 帮助命令启动后台服务的问题。Sway 无头 Wayland 通过 layer-shell 无键盘交互、配置确认和正常退出核验；记录 PulseAudio 断连待音频批次查证。独立 PulseAudio 服务下运行 [输入设备插拔回归](../../platforms/linux/scripts/test-input-inventory.sh)，实测默认输入跟随接入和移除、播放监视源排除、授权查询不试录、进程正常退出。Linux 宿主与运行时严格 Clippy、全目标测试、关闭默认特性和仅启用 X11 两种检查通过。仍需实体音频和输入法验证。
- 旧版生成的合成 TLS 身份在新版可复用，换网只更换叶证书，原 CA 握手通过。Windows GNU 桌面跨目标 Clippy 严格模式通过，MSVC 目标 CPAL 与音频包已交叉检查，WASAPI 纯逻辑可在 macOS 执行，真实驱动及 COM 生命周期仍需 Windows。
- Android 本地保险库在 macOS 宿主上通过 165 项单元测试和 3 项集成测试。合成密钥与文件验证旧渠道、候选冲突、断电重启、硬链接及应用私有边界。真实 AndroidKeyStore、软件密钥回退与安装升级仍需设备。
- XcodeGen 工程已生成，Rime 和预测词库在 macOS 原生构建并通过候选、词条、英文和中文预测测试。音频由共享会话协调器独占，空闲 PiP 不激活音频。Swift 6 Catalyst 类型检查在 CLT 上覆盖 App 28 个、键盘 5 个完整源文件，历史播放在模拟驱动下通过占用拒绝、文件缺失释放和双击取消测试。iOS SDK、UIKit、真实 PiP 与后台音乐、耳机路由和来电仍需完整 Xcode 和设备。Android、鸿蒙均在开发中，不声称可直接安装。鸿蒙历史主界面已可从锁定的 Beta 归档独立构建并通过静态装配校验，未实装。

- 新路径下 36 组 CLI 契约、依赖许可目标树与冷缓存、架构门禁、六目标文件适配器类型检查、生产态未注入拒绝访问与六项 PowerShell 边界门禁通过。合成签名未用发布身份，不代表公证、安装或更新验收。
