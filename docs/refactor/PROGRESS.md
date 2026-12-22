# OpenLess 当前进度

**Phase 2 应用壳层已收口，下一阶段为 Phase 3。** 接手时继续使用本地 `refactor/openless-clean-architecture` 分支的当前 HEAD。读取 [GOAL](GOAL.md) 和 [任务池](TASK_POOL.md)，再按需查 [架构地图](../architecture.md)。版本发布、线上切换和四端实机验收尚未完成。

## 开发起点

- 已核对的 Beta 起点为 `2179aa270`。本阶段改动在同一条本地提交链上。不要从该起点重新开工，不要重复创建工作树或重新挂载服务。
- 两个服务各自使用 `refactor/openless-v2`。主仓记录 [云同步](../../services/cloud-sync/) 的 `90edeacc2` 和 [市场](../../services/marketplace/) 的 `071630f08`。市场提交还在本机，其他机器暂不能直接拉取该指针。没有推送或清理生产数据。
- 下轮从 [渠道解析](../../crates/core/src/provider_resolution.rs) 着手。新手引导与[服务商目录](../../crates/core/src/provider_rules.rs)已关联，运行时解析、模型选择、授权状态和错误恢复仍待统一。核心仍有大型入口，V1 同步尚未迁出。禁止以市场路由清理代替 V2 交付。

## 已收口的实现

| 范围 | 当前代码与决策 |
| --- | --- |
| 工程基线 | [所有权](ADR/0001-boundaries.md)、[工作区](ADR/0002-workspace.md)。单根产品锁、共享资源、服务挂载、Web 运行栈迁出。Android 和鸿蒙保留[独立接入条件](../development/future-platforms.md)。 |
| 权限、录音、输入 | [采集](ADR/0003-capture.md)、[热键](ADR/0004-physical-hotkeys.md)、[TSF](ADR/0005-windows-text-service.md)、[写入回执](ADR/0006-native-text.md)。按会话管理提示音、开流、取消、选区、剪贴板与部分写入。回车结束和插入后回车均默认关闭，仅在本机选择。 |
| 凭据与推理 | [Linux 钱包](ADR/0007-linux-wallet.md)、[iOS 语音](ADR/0008-ios-speech.md)、[推理进程](ADR/0009-local-inference.md)。保留旧凭据与未知字段，隔离在线识别回退、超时、取消和工作进程重启。 |
| GPUI | [窗口管理](../../crates/desktop-ui/src/window_manager/)、[文件与播放](ADR/0010-desktop-and-recordings.md)。主窗、悬浮窗和工具窗分别管理。应用激活、账户和 Core 事件驱动刷新，保留失败重试与明确同步动作。桌面与 Linux 命令行共用本地文档及归档规则。 |
| iPhone | [Duo v2](../design/ios-iphone-duo-design.md)、[键盘](../../apps/ios/KEYBOARD.md)。原生四标签、独立加号、侧栏操作槽、宿主宽度键盘。润色失败保留原文，重新认领前复核目标和选区。未归档的暂存音频最多保留 8 条、1 小时，重试只写入历史。 |
| 远程输入与市场 | [浏览器配对](../guides/remote-input.md)使用一次性短码和可撤销会话。市场按 GitHub 不变标识核对作者，移除旧同步路由，依赖检查禁止 spin 0.9.8 与 SQLx 扩展加载。 |

## 验证记录

- **整合基线**为 `e99d363b5`。macOS 与 Ubuntu 的输入来自相同的 Git 树。Windows 使用当时相同的工作区文件。后续 `39e9f0679` 只修正 macOS 测试的固定等待假设，仍要求采到足量 CPU 计数。运行验收与编译检查的范围分别列在下方。
- **macOS ARM64** 使用 Rust 1.99.0。主程序 377 项通过、6 项按环境忽略，GPUI 58 项和桌面文档兼容 1 项通过。严格 Clippy 通过。合成旧库与隔离配置目录覆盖本地升级、未知字段、私有剪贴板、录音归档、长音频重转写和故障恢复。实际加载过本地模型并识别合成语音。未对个人数据目录或默认系统凭据做实验。
- **Ubuntu 24.04 ARM64** 在无宿主挂载的虚拟机运行。整合后运行时 65 项、严格 Clippy、桌面构建通过。[桌面听写](../../platforms/linux/scripts/test-desktop-dictation.sh)以隔离 PulseAudio、X11、GTK 和本地识别服务完成五轮准确输入，含 Toggle + Enter，另两次焦点切换拒写。此前宿主 305 项通过、14 项忽略，Fcitx5 插件与实际热键信号通过。还实测过虚拟显示、私有钱包、托盘重连、音频设备插拔、SenseVoice 与 [HTTPS 配对](../guides/remote-input.md)。
- **Windows** 通过 x86_64 GNU 严格交叉检查，35 项可移植用例在 macOS 通过。此前核对过 TSF 三种架构 DLL 导出和安装器契约。没有在 Windows 上注册或运行。
- **iOS** 在 Mac 上运行 Swift 共享包 66 项、语音用例与回调 24 项，CoreHost 41 项通过、1 项忽略。五分钟 WAV 到达原生回调，保留非 UUID 旧历史行的读取。临时 SQLite 连接验证跨实例恢复、损坏索引保护、撤销及重新录音。Swift 语法、资源、XcodeGen 通过。Catalyst 仅检查 37 个应用和 5 个键盘源文件的类型。没有完整 Xcode、iOS SDK 或真机验收。
- **市场与架构** 市场工作区 72 项，调整 SQLx 功能后重跑后端 51 项及全目标严格 Clippy、依赖检查。合成 SQLite 验证迁移和清理边界。`./build check arch` 在 macOS 通过依赖方向、供应商校验、cargo-deny 和严格 Clippy。检查覆盖 27 个工作区包与 6 个锁定源码目录，仍有 70 处路径引用。Chrono 停止维护、重复间接依赖和两个音频包缺少清单许可证字段仍有警告。收紧门禁和实机验证见[任务池](TASK_POOL.md)。

## 复审

原生能力和 iOS 已按独立复审意见修正。桌面复审曾指出 Windows 流式写入与 TSF 抢焦点，已在 `67663d201` 中改为复核原目标。Gemini 额度到限后，已按授权委托 Claude Code 的 DeepSeek V4.1 Flash 1214 对整合结果做只读复审。结果返回前不计为通过。
