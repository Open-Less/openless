# OpenLess 当前进度

**Phase 1 文本写入、凭据与本地推理。** 目标见 [GOAL](GOAL.md)，剩余工作见 [任务池](TASK_POOL.md)。从远端核过的 Beta 基线为 `2179aa270`。主仓分支 `refactor/openless-clean-architecture`，两个服务各用本地 `refactor/openless-v2`。没有推送或操作生产数据。

## 当前批次

- 已提交服务挂载、[Duo v2](../design/ios-iphone-duo-design.md)、单根工作区与锁文件、Web 运行栈移除、共享原生音频与 TLS、图标、旧凭据恢复。参见 [模块所有权](ADR/0001-boundaries.md)、[工作区决策](ADR/0002-workspace.md)。
- 已迁出旧聚合目录。桌面与 iOS 的入口在 `apps/`，Rust 共享代码在 `crates/`，原生能力与未来平台在 `platforms/`，独立打包工具在 `packaging/`。已校验打包路径与签名，Windows 安装包从 TSF 双端契约读取协议号。DSH 事件适配固定 GitHub 来源和归档，六个供应商目录均与上游比对过。
- macOS 和 Windows 授权适配器已迁入独立原生包。状态查询不再试录，应用不重置系统权限；用户已启用的低延迟和语音唤醒仍可能在后台开流。iOS 采用统一权限快照，前台显式授权，键盘只报告最近确认。Linux 后台独立更新设备与权限快照，系统设置由显式操作打开。Wayland 快捷键仅在用户启用且 Portal 仍有绑定时自动恢复。旧版未保存启用记录，升级后需首次主动启用。

- 桌面录音改为[按会话管理](ADR/0003-capture.md)。统一提示音完成、按需静音、开流和恢复顺序，启动中断和设备故障会撤销未完成的录音。Linux 不再用全局媒体暂停代替按设备静音，终端断开会取消自己的录音。

- Core 已把热键解释和录音会话绑定，见[物理按键与会话归属](ADR/0004-physical-hotkeys.md)。按住说话期间改设置、语音唤醒联动、排队期间提前松键、丢失松键、组合键中断、旧会话取消和焦点读取阻塞均有独立回归。三端监听器、按键冲突和注册状态已统一。单实例命令不抢焦点，取消空闲实例不再拉起主窗。语音问答面板不可用时禁止启动隐藏录音，仍保留已保存的绑定、文字问答和选区编辑。

- 简繁转换按方向延迟加载并复用内置 OpenCC 词典。选区回显只解包一个完整的选区信封，保留代码首行缩进、换行和示例标签。14 项文本测试、28 项选区契约及严格 Clippy 通过。可运行 `cargo run --locked --profile test -p openless-core --example dictation_latency -- --text` 检查中英混排逐字转换和回显处理耗时，该测试不含网络、录音和原生写入延迟。

- Windows TSF 与 Core 共用[写入和回执规则](ADR/0005-windows-text-service.md)。宿主拒绝派发、异步等待、已提交和结果不明分别处理。连接中断时清理仍能结束，旧回执不会使新进程误判成功。复审后增加了预热忙碌、回调重入、服务停用、取消已空组合、丢弃调用方和未知结果的回归。Windows CI 已加入原生包和主程序测试。

- [流式写入和撤销](ADR/0006-native-text.md)已接入 Core 和 macOS。输入源恢复、取消和未知回执按会话处理。macOS、Windows 的整段回退会核对开始时捕获的光标与选区。

## 当前验证

- 写入批次的 Core 通过 2,376 项、忽略 12 项。macOS 主程序通过 425 项、忽略 6 项，GPUI 通过 41 项。Apple Silicon、Intel macOS 与 Windows GNU 目标严格 Clippy 通过。后两者为交叉检查，原生键盘、输入法与编辑器仍需授权宿主实测。

- 热键交付快照中的 Core 通过 2,374 项、忽略 12 项。macOS 主程序通过 399 项、忽略 7 项，GPUI 通过 41 项。macOS ARM 和 Windows GNU 目标严格 Clippy 通过。macOS 在独立标识和临时 HOME 核实冷取消与不支持的语音命令不打开数据库，故意阻断存储初始化时退出码为 1，未遗留实例套接字。正常启动后第二进程交接成功，SQLite v2 完整性检查通过。
- Ubuntu ARM64 通过宿主 268 项、运行时 64 项、命令转交 5 项及私有总线契约 5 项，另单独执行了 8 项 X11 测试。真实 Fcitx5 信号验证漏松键、组合键打断、翻译、AltGr、焦点和重启。X11 与 Fcitx5 交接、主窗关闭再开、四次准确写入和两次切换焦点拒写均通过。Portal 关闭、断线和改键竞态使用私有 D-Bus 服务模拟。见[环境和复测入口](ADR/0004-physical-hotkeys.md)。

## 本地验证边界

- macOS ARM，Rust 1.99.0，Command Line Tools。SQLite 旧库、分库合并、未知字段、凭据与数据恢复测试使用合成样本。共享桌面音频与录音策略 31 项、Swift 共享包 65 项、音频转换 32 组通过。CoreHost 在 macOS 上 24 项通过、1 项忽略。
- 桌面主程序用例已纳入默认测试，构建辅助包统一命名空间。Intel macOS 通过跨目标严格 Clippy，保留 TextStream 的进程与协议测试入口，未在 Intel 宿主执行。权限模块另有 10 项通过，剪贴板测试使用 AppKit 私有实例。桌面原生调试产物在独立应用标识和临时 HOME 下启动，SQLite v2 完整性检查与第二进程转交通过。迁移后的桌面安装脚本通过真实本地临时密钥签名样本及 6 项 DMG 布局测试。没有默认钥匙串或辅助功能授权，未验证真实开麦及跨应用插入。
- Ubuntu 24.04 ARM64 虚拟机，未挂载本机目录。图形端与命令行端 DEB 和 RPM 的架构及内容检查通过，实装图形端 DEB 后复跑启动与退出。安装依赖后运行 Linux 宿主、运行时、CPAL、TLS 测试。X11 虚拟显示下实测 GPUI 主窗、胶囊焦点、状态查询、关闭重开和退出。修复了独立 CLI 帮助命令启动后台服务的问题。Sway 无头 Wayland 通过 layer-shell 无键盘交互、配置确认和正常退出核验。私有 PulseAudio 和 PipeWire 上运行[录音与设备插拔回归](../../platforms/linux/scripts/test-input-inventory.sh)，实测授权查询不试录、双音提示、输入样本、静音与用户改动、设备切换、输入移除和服务重启。复现并修复拔下麦克风后自动录入输出监视源的问题。Linux 宿主与运行时严格 Clippy、全目标测试、关闭默认特性和仅启用 X11 两种检查通过。仍需实体音频和输入法验证。
- 旧版生成的合成 TLS 身份在新版可复用，换网只更换叶证书，原 CA 握手通过。Windows GNU 桌面跨目标 Clippy 严格模式通过，MSVC 目标 CPAL 与音频包已交叉检查，WASAPI 纯逻辑可在 macOS 执行，真实驱动及 COM 生命周期仍需 Windows。
- TSF 状态机在 macOS Clang 与 Ubuntu ARM64 GCC 下通过地址和未定义行为检查。Windows GNU 严格 Clippy、12 项可移植 Windows 测试及协议、CI 影响范围和打包契约通过。使用 LLVM MinGW 与 Microsoft SDK 标头和 UUID 库交叉链接 x86、x64、ARM64 DLL，核对四个 COM 导出。另有 4 项语音服务状态测试、两项宿主策略测试，以及 PowerShell 的 6 个退出码和 14 个注册表模拟场景通过。尚未在 Windows 注册或向真实编辑器输入，不把 Codex 多行重复问题标记为已复现或已解决。
- Android 本地保险库在 macOS 宿主上通过 165 项单元测试和 3 项集成测试。合成密钥与文件验证旧渠道、候选冲突、断电重启、硬链接及应用私有边界。真实 AndroidKeyStore、软件密钥回退与安装升级仍需设备。
- XcodeGen 工程已生成，Rime 和预测词库在 macOS 原生构建并通过候选、词条、英文和中文预测测试。音频由共享会话协调器独占，空闲 PiP 不激活音频。Swift 6 Catalyst 类型检查在 CLT 上覆盖 App 28 个、键盘 5 个完整源文件，历史播放在模拟驱动下通过占用拒绝、文件缺失释放和双击取消测试。iOS SDK、UIKit、真实 PiP 与后台音乐、耳机路由和来电仍需完整 Xcode 和设备。Android、鸿蒙均在开发中，不声称可直接安装。鸿蒙历史主界面已可从锁定的 Beta 归档独立构建并通过静态装配校验，未实装。

- 新路径下 36 组 CLI 契约、依赖许可目标树与冷缓存、架构门禁、六目标文件适配器类型检查、生产态未注入拒绝访问与六项 PowerShell 边界门禁通过。合成签名未用发布身份，不代表公证、安装或更新验收。
