# OpenLess 阶段交接 · 2026-12-22

**Phase 0–2 的实现已集中在 `refactor/openless-clean-architecture`，目标分支为 `beta`。本轮到此暂停。** 下次继续用该分支和同一份暂缓草稿 PR，直接进入 [Phase 3 第一项](TASK_POOL.md)。实机验收与发布仍未完成。

## 接手只需三步

1. 核对工作树，保留现场。Beta 基线为 `2179aa270`，桌面集成为 `418fd19dd`，最后一笔功能修正为 `8d02508d7`。后续以分支最新提交为准，不要重建工作树或重置到基线。
2. 阅读 [目标和兼容边界](GOAL.md) 与[剩余任务](TASK_POOL.md)。模块归属按需查[架构地图](../architecture.md)和 [ADR](ADR/)。
3. 从 [`resolve_session_provider`](../../crates/core/src/provider_resolution.rs) 及同文件现有测试开始，沿 [Core 调用方](../../crates/core/src/api.rs) 对照[渠道目录](../../crates/core/src/provider_rules.rs)。先核验恢复旧配置、禁用全部渠道、渠道重排和模型覆盖，再让运行时、引导、设置和概览共用同一解析结果。

```sh
git status --short --branch --ignore-submodules=none
git log -5 --oneline
git submodule status
cargo test --locked -p openless-core --lib provider_resolution
```

[云同步](../../services/cloud-sync/) 锁定 `90edeacc2`，远端 `main` 可取。[市场](../../services/marketplace/) 锁定 `071630f08`，已在私仓 `refactor/openless-v2` 分支。两者都已在空仓库中按提交单独拉取验证。主仓常规构建无需市场权限。仅新检出且要修改服务时执行以下命令，私仓默认跳过，需具备读取权限。已有服务工作树应保留自己的分支与修改。

```sh
git submodule update --init --checkout -- services/cloud-sync
git submodule update --init --checkout -- services/marketplace
```

## 本轮交付了什么

| 阶段 | 成果与代码入口 |
| --- | --- |
| 0 工程基线 | [职责和目录](ADR/0001-boundaries.md)、[根工作区和依赖](ADR/0002-workspace.md)。统一产品锁和共享资源，移除 Web/Tauri 运行栈，保留原生打包脚手架。Android 与鸿蒙[保全待接入](../development/future-platforms.md)。 |
| 1 原生能力 | 权限查询与申请分离。[音频](ADR/0003-capture.md)按提示音、按需静音、开流排序。[热键](ADR/0004-physical-hotkeys.md)、[TSF](ADR/0005-windows-text-service.md)、[写入](ADR/0006-native-text.md)绑定会话和目标，保护选区及剪贴板。[凭据](ADR/0007-linux-wallet.md)、[iOS 语音](ADR/0008-ios-speech.md)和[本地推理](ADR/0009-local-inference.md)处理恢复、取消及生命周期。 |
| 2 GPUI | [窗口管理](../../crates/desktop-ui/src/window_manager/)隔离主窗和悬浮窗。[文件与录音](ADR/0010-desktop-and-recordings.md)统一归档、播放、导出和重转写。Linux 排版保存后通知界面。移除手动刷新入口，保留失败恢复。回车结束与插入后回车默认关闭，自动回车要求输入监听连续有效。 |
| 2 原生 iOS | [Duo v2](../design/ios-iphone-duo-design.md)采用原生四标签、独立加号和侧栏操作槽。[键盘](../../apps/ios/KEYBOARD.md)按宿主宽度和折痕布局。沿用 Beta 的输入引擎、预测、触控板算法和按键音反馈。润色失败保留原文，插入前重新认领目标。未归档录音最多保留 8 条、1 小时，恢复只写历史。 |

[浏览器配对](../guides/remote-input.md)用一次性短码和可撤销会话。市场已修复作者映射、移除旧同步路由并更新依赖。**客户端仍有 V1 同步，V2 尚未实现。** 未切换生产服务、删除云端数据或发布版本。保留所有本地数据、凭据和配置。

## 验证范围与缺口

| 范围 | 已验证 | 留给对应宿主的验收 |
| --- | --- | --- |
| macOS ARM64 | 主程序 378 项通过、6 项按环境忽略。GPUI 58 项、配置兼容和窗口回归通过。实跑过隔离模型识别、合成旧库升级和长音频重转写。 | 真实 AX 授权、编辑器回显、键盘与输入法切换、旧钥匙串升级。 |
| Ubuntu 24.04 ARM64 | `418fd19dd` 在独立虚拟机中构建 GPUI，运行时 65 项和严格 Clippy 通过。[桌面听写](../../platforms/linux/scripts/test-desktop-dictation.sh)以隔离 PulseAudio、X11、GTK 和本地模拟识别服务完成五轮准确落字，含 Toggle + Enter，两次焦点切换均拒写。 | 纯 Wayland、GNOME/KDE 授权、不同 Fcitx5 版本及物理声卡。 |
| Windows | x86_64 GNU 严格交叉检查通过，35 项可移植用例在 Mac 上运行。此前核对三种架构的 TSF DLL 导出和安装器契约。 | Windows 安装、TSF 与中文 IME、WASAPI、GPU 回退、托盘和多屏窗口。 |
| iOS | Mac 上 Swift 共享包 66 项、语音与回调 24 项，CoreHost 41 项通过、1 项忽略。含五分钟音频、跨实例恢复。Swift 语法、XcodeGen、中英资源和音频归属检查通过。Catalyst 只覆盖应用 37 个、键盘 5 个 Swift 文件。 | 本机缺完整 Xcode 与 iPhoneOS SDK。需在同一设备对照 Beta 实测键盘触感、分屏贴边、连续听写与故障恢复、50–70 MB 内存预算、PiP 与音乐共存。 |
| 集成 | 36 项仓库契约和 `./build check arch` 通过。48 项相关 Core 用例在独立临时目录运行后零残留。市场工作区 72 项，调整 SQLx 后复测后端 51 项。 | 市场存量账号真实 OAuth。尚有 70 处 Rust 路径引用、Chrono 维护状态、重复依赖、两个音频包许可字段及 Rust 未来兼容性告警。 |

独立复审覆盖桌面焦点与回车、窗口、历史归档与远程配对、iOS 语音恢复和键盘布局。Windows 抢焦点已在 `67663d201` 修正，macOS 在 `8d02508d7` 将回车与单次写入回执绑定，输入变化或监听中断时跳过回车。代码核对不能证明真机手感或性能与旧版一致。

按改动范围复验即可。结构检查用 `./build check arch --structural-only`，集成用 `./build check contracts` 和 `./build check arch`。平台环境与安装步骤见[构建指南](../development/building.zh.md)。缓存可用 `./build cache local report` 查看。清理后首次编译会重建依赖产物。
