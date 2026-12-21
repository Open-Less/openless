# OpenLess 当前进度

**Phase 0 收敛中。** 目标见 [GOAL](GOAL.md)，剩余工作见 [任务池](TASK_POOL.md)。从远端核过的 Beta 基线为 `2179aa270`。主仓分支 `refactor/openless-clean-architecture`，两个服务各用本地 `refactor/openless-v2`。没有推送或操作生产数据。

## 当前批次

- 服务挂载、[Duo v2](../design/ios-iphone-duo-design.md) 设计归档与共享资源迁移已经提交。已统一根工作区与锁文件、移除旧应用、整合音频与 TLS、恢复未来平台的原生构建边界。参见 [模块所有权](ADR/0001-boundaries.md)、[工作区决策](ADR/0002-workspace.md)。
- 架构门禁、34 组构建契约、跨目标依赖许可及冷缓存校验通过。原生工程目录收敛后重跑宿主验证。

## 本地验证边界

- macOS ARM，Rust 1.99.0，Command Line Tools。Core 单元及集成测试 2,336 项通过、12 项忽略。SQLite 旧库、分库合并、未知字段、凭据与数据恢复测试使用合成样本。录音模块 125 项、Swift 共享包 40 项、音频转换 32 组通过。CoreHost 在 macOS 上 24 项通过、1 项忽略。
- 桌面测试 385 项通过、7 项忽略，剪贴板测试使用 AppKit 私有实例。桌面原生调试产物在独立应用标识和临时 HOME 下启动，SQLite v2 完整性检查与第二进程转交通过。没有默认钥匙串或辅助功能授权，未验证真实开麦及跨应用插入。
- Ubuntu 24.04 ARM64 虚拟机，未挂载本机目录。图形端与命令行端 DEB 和 RPM 的架构及内容检查通过，实装图形端 DEB 后复跑启动与退出。安装依赖后运行 Linux 宿主、运行时、CPAL、TLS 测试。X11 虚拟显示下实测 GPUI 主窗、胶囊焦点、状态查询、关闭重开和退出。修复了独立 CLI 帮助命令启动后台服务的问题。仍需桌面实体音频、输入法和 Wayland 核验。
- 旧版生成的合成 TLS 身份在新版可复用，换网只更换叶证书，原 CA 握手通过。Windows GNU 桌面跨目标 Clippy 严格模式通过，MSVC 目标 CPAL 与音频包已交叉检查，WASAPI 纯逻辑可在 macOS 执行，真实驱动及 COM 生命周期仍需 Windows。
- Android 本地保险库在 macOS 宿主上通过 165 项单元测试和 3 项集成测试。合成密钥与文件验证旧渠道、候选冲突、断电重启、硬链接及应用私有边界。真实 AndroidKeyStore、软件密钥回退与安装升级仍需设备。
- 原生 iOS 需要完整 Xcode、模拟器和设备。Android、鸿蒙均在开发中，不声称可直接安装。鸿蒙历史主界面已可从锁定的 Beta 归档独立构建并通过静态装配校验，未实装。
