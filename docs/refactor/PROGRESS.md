# OpenLess 重构进度 · 2026-12-25

**Phase 3 进行中。** 保留既有隔离工作树、`refactor/openless-clean-architecture` 与 [暂缓草稿 #1712](https://github.com/Open-Less/openless/pull/1712)。原 Beta 为 `2179aa270`，接手时远端为 `b64c7fb4a`，比 `f15c999e3` 多一笔交接文档。按 [目标](GOAL.md) 和 [任务池](TASK_POOL.md) 继续，Phase 4 不在本次范围。

### 本地进展

- `2ba0f01dc` 将渠道顺序、禁用与旧指针选择放入 [领域规则](../../crates/domain/src/channel.rs)。凭据按 ID 读取，协议按类型路由。启动、状态事件、连接验证、概览与引导采用相同就绪判定，历史 Omni 只读原渠道模型。业务编排见 [渠道用例](../../crates/core/src/api/providers.rs)。
- 测试先复现旧指针导致的连接测试与运行时不一致、火山 API Key 读取错误及 iOS 误报 Apple 语音。修复后 Mac 上桌面凭据 16 项、iOS Host 43 项通过（1 项性能基准忽略）。解锁救回旧凭据时将旧选择落实到合并顺序，避免内建渠道抢占。
- [远端基线 CI](https://github.com/Open-Less/openless/actions/runs/50978908542) 有 8 项通过，6 项具体失败及汇总门禁失败。修复分于 `0ffa4ceef`（进程隔离的文件端口）、`e8af08bfe`（缓存契约）、`2ececcfce`（Windows）、`406dde5cc`（Linux）与 `314d08838`（iOS）。本地单线程文件契约 7 项、缓存和工作流脚本通过。宿主探测保留原 20 ms 上限。新提交未推送，不能视为远端 CI 已通过。
- 开始时云同步子模块为 `90edeacc2`，市场为 `071630f08`。两个已有子模块分支均为 `refactor/openless-v2`。保留其工作树，不重置或重新检出。
- `958faa8f0` 补齐真实 `sherpa-onnx-local` 协议。Swift 共享包 70 项通过。`6aa9bfd64` 修正 Xcode 27.3 的通知隔离。iOS 16 模拟器目标的 Core、Rime、应用、键盘及测试目标均完成构建。T3 设备清单为空，没有运行模拟器或真机。
- [同步 V2 决策](ADR/0011-sync-v2.md)与客户端见 `57f6aa658`、`f2d6a6c6e`、`422d2d80b`。`20b572069` 移除市场明文同步。`187c1821a` 收口历史、失败换钥和缓存隔离。新增跨端用例先复现旧桌面端遗漏文本历史，再验证移动端删除可回传、桌面设置不覆盖手机。67 项专项通过。
- `871439583` 隔离恢复故障，移除 iOS 启动清空同步目录的旧路径。恢复、设备 ID 与本地编辑等 106 项通过。`40af2660e`、`c058be29d` 分离登录与同意。iOS Host 48 项通过、1 项基准忽略，GPUI 64 项通过。`7194258af` 接通 Linux 钱包写入代次。Linux 宿主测试代码通过 x86_64 交叉编译与严格 Clippy，Windows GNU 桌面及测试通过交叉编译。
- `1923759ef` 锁定本地服务提交。同步 `a673e35` 通过 Rust 1.89 最低版本编译、23 项 Rust 测试、备份、nginx、OpenAPI 的 18 个真实响应、两种认证的进程测试及两客户端传输独立固定向量。市场 `17f4bf7` 验证旧库升级与模拟 OAuth，`4826187` 保留历史时间精度和租约排序。两个服务 `cargo audit --deny warnings` 通过。子模块新提交仅在本机，未经授权没有推送。
- `344d6c656` 纠错支持显式正则模式、捕获与有界缓存。`9950eed74` 移除退役明文同步遗留的存储操作。旧资料、风格包和缓存重置等 60 项通过。

## 已完成的 Phase 0–2

| 阶段 | 成果与代码入口 |
| --- | --- |
| 0 工程基线 | [职责和目录](ADR/0001-boundaries.md)、[根工作区和依赖](ADR/0002-workspace.md)。统一产品锁和共享资源，移除 Web/Tauri 运行栈，保留原生打包脚手架。Android 与鸿蒙[保全待接入](../development/future-platforms.md)。 |
| 1 原生能力 | 权限查询与申请分离。[音频](ADR/0003-capture.md)按提示音、按需静音、开流排序。[热键](ADR/0004-physical-hotkeys.md)、[TSF](ADR/0005-windows-text-service.md)、[写入](ADR/0006-native-text.md)绑定会话和目标，保护选区及剪贴板。[凭据](ADR/0007-linux-wallet.md)、[iOS 语音](ADR/0008-ios-speech.md)和[本地推理](ADR/0009-local-inference.md)处理恢复、取消及生命周期。 |
| 2 GPUI | [窗口管理](../../crates/desktop-ui/src/window_manager/)隔离主窗和悬浮窗。[文件与录音](ADR/0010-desktop-and-recordings.md)统一归档、播放、导出和重转写。Linux 排版保存后通知界面。移除手动刷新入口，保留失败恢复。回车结束与插入后回车默认关闭，自动回车要求输入监听连续有效。 |
| 2 原生 iOS | [Duo v2](../design/ios-iphone-duo-design.md)采用原生四标签、独立加号和侧栏操作槽。[键盘](../../apps/ios/KEYBOARD.md)按宿主宽度和折痕布局。沿用 Beta 的输入引擎、预测、触控板算法和按键音反馈。润色失败保留原文，插入前重新认领目标。未归档录音最多保留 8 条、1 小时，恢复只写历史。 |

[浏览器配对](../guides/remote-input.md)用一次性短码和可撤销会话。市场已修复作者映射、移除旧同步路由并更新依赖。未切换生产服务、删除云端数据或发布版本。保留所有本地数据、凭据和配置。

## Phase 0–2 的验证范围与当时的缺口

| 范围 | 已验证 | 留给对应宿主的验收 |
| --- | --- | --- |
| macOS ARM64 | 主程序 378 项通过、6 项按环境忽略。GPUI 58 项、配置兼容和窗口回归通过。实跑过隔离模型识别、合成旧库升级和长音频重转写。 | 真实 AX 授权、编辑器回显、键盘与输入法切换、旧钥匙串升级。 |
| Ubuntu 24.04 ARM64 | `418fd19dd` 在独立虚拟机中构建 GPUI，运行时 65 项和严格 Clippy 通过。[桌面听写](../../platforms/linux/scripts/test-desktop-dictation.sh)以隔离 PulseAudio、X11、GTK 和本地模拟识别服务完成五轮准确落字，含 Toggle + Enter，两次焦点切换均拒写。 | 纯 Wayland、GNOME/KDE 授权、不同 Fcitx5 版本及物理声卡。 |
| Windows | x86_64 GNU 严格交叉检查通过，35 项可移植用例在 Mac 上运行。此前核对三种架构的 TSF DLL 导出和安装器契约。 | Windows 安装、TSF 与中文 IME、WASAPI、GPU 回退、托盘和多屏窗口。 |
| iOS | Mac 上 Swift 共享包 66 项、语音与回调 24 项，CoreHost 41 项通过、1 项忽略。含五分钟音频、跨实例恢复。Swift 语法、XcodeGen、中英资源和音频归属检查通过。Catalyst 只覆盖应用 37 个、键盘 5 个 Swift 文件。 | 本机缺完整 Xcode 与 iPhoneOS SDK。需在同一设备对照 Beta 实测键盘触感、分屏贴边、连续听写与故障恢复、50–70 MB 内存预算、PiP 与音乐共存。 |
| 集成 | 36 项仓库契约和 `./build check arch` 通过。48 项相关 Core 用例在独立临时目录运行后零残留。市场工作区 72 项，调整 SQLx 后复测后端 51 项。 | 市场存量账号真实 OAuth。尚有 70 处 Rust 路径引用、Chrono 维护状态、重复依赖、两个音频包许可字段及 Rust 未来兼容性告警。 |

独立复审覆盖桌面焦点与回车、窗口、历史归档与远程配对、iOS 语音恢复和键盘布局。Windows 抢焦点已在 `67663d201` 修正，macOS 在 `8d02508d7` 将回车与单次写入回执绑定，输入变化或监听中断时跳过回车。代码核对不能证明真机手感或性能与旧版一致。

按改动范围复验即可。结构检查用 `./build check arch --structural-only`，集成用 `./build check contracts` 和 `./build check arch`。平台环境与安装步骤见[构建指南](../development/building.zh.md)。缓存可用 `./build cache local report` 查看。清理后首次编译会重建依赖产物。
