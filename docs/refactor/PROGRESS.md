# OpenLess 重构进度 · 2026-12-26

**Phase 3 已在本地完成实现与集中验证。Phase 4 未启动。** 工作分支 `refactor/openless-clean-architecture` 保留在原隔离工作树。原 Beta 为 `2179aa270`。接手时主仓已到 `b64c7fb4a`，比前次交接 `f15c999e3` 多一笔文档。未发布、未推送，未操作生产数据。

[目标与约束](GOAL.md) · [剩余验收](TASK_POOL.md) · [继续工作](HANDOFF.md) · [代码地图](../architecture.md)

## Phase 3 · 功能与决策

- **渠道、模型与授权**（#1700、#1071、#1581）。`2ba0f01dc`、`e8d79c4d7`、`cc1d65d59` 统一[渠道顺序与选择](../../crates/domain/src/channel.rs)。按渠道 ID 读取对应凭据，协议按类型路由。已管理目录全部禁用时不回退，旧配置无目录时保留旧指针或偏好。运行时、引导、设置和概览共享[就绪规则](../../crates/core/src/provider_rules.rs)。`958faa8f0` 识别原生 SenseVoice。`7e4c81db1` 统一 Realtime 授权与端侧模型状态，验证鸿蒙同名 ASR、LLM 和 Omni 凭据互不误删。`708c1242c` 保护 Android 旧凭据升级和中断写入。`fe9af6e1b`、`df6579b48`、`468f0c171` 接通每渠道的历史上限，保留用户覆盖，旧渠道继承全局。
- **连续输入、长录音与错误恢复**（#1439、#1701、#1301、#1563）。`9a24a646a`、`d41ede442`、`511d016ee`、`04ca0398f` 统一片段边界、节奏与按需重播，保留可恢复录音，测试含 31 分钟音频、子秒尾段、取消及读失败。`103d6c344`、`8c0699ee4`、`83868b462`、`e2eaaec1d` 将可处理的错误原因传到桌面和 iOS。`5e3c373cf` 统一真实和模拟剪贴板租约，普通粘贴无需同步等候 750 ms。29 项测试含中英文短句。实机编辑器和真实模型延迟仍待测。
- **共享 Core 与顺序交付**。`75a4a7633` 将原 2.3 万行入口按[组装](../../crates/core/src/api/composition.rs)、[录音](../../crates/core/src/api/dictation/)、[恢复](../../crates/core/src/api/restore.rs)等业务拆分。`070765e8f` 拆分识别、润色、问答和多模态适配器。`337b4ed60` 让 Application 保持交付顺序。`e9451ad3d`、`d9dc58445` 修复迟到取消与下一段录音等待 SQLite 的问题。实测暂停上段写入时下段可开始采集，润色仍等上段历史，正常关闭会等待已提交的写入。见[交付与历史决策](ADR/0012-input-lifecycle.md)。
- **润色、纠错与选区**（#1303、#1030、#1515、#1474）。`2754f704b`、`effbcfca8`、`3d68b8df0` 统一流式和非流式重试，保护正常重复和回译，拒收截断结果、推理文本及历史复读。`5e1eff17c`、`79ec47a30`、`6e48e5f60` 接通显式正则、捕获替换、空替换、跨片段处理、有界缓存与 iOS 词典入口。`342e7728b`、`9ebfd2fdb`、`2ef4dbbbf` 让文字、语音与问答保留原始选区和当前预览，取消首轮、续改及插入失败后都可恢复。
- **本地数据**。`35ce7ab06` 统一完成记录、词典命中、活动和通知。`937adff1a`、`a9e020263`、`e469eaaf2` 将[历史](../development/core-sqlite-store.md)改为按 ID 查询和增量写入，独立计算听写与问答保留量。超大旧天数不会溢出，删除前核验候选记录，保护材料、未知字段和损坏行。SQLite 视图可显示仍能读取的记录，完整同步与旧 JSON 只读回退均严格校验整份数据。保留 v1/v2、`source_document`、录音、风格包及个人配置。
- **V2 同步**（#1699、#1519、#1521）。`57f6aa658`、`f2d6a6c6e`、`6bf7f7573`、`86a969a76` 交付[独立协议、客户端与服务](ADR/0011-sync-v2.md)。首次启用须明确同意。桌面与移动设备交换授权范围内的文本和删除记录，录音与设备偏好留在本机。离线修复切换本机数据代次，保留未决提交、回执及最高版本，旧写入不能重放到修复后的资料。切换账号或服务须重新确认。网络与云缓存故障不阻塞本机听写。`20b572069` 删除旧明文同步路径。
- **同步范围与使用说明**。`5ca4deddb` 删除八种语言中已失效的旧同步说明，保留首次配置的恢复按钮原文。同步范围来自[统一告知](../../shared/sync-disclosure.json)。`c1d98d7ba` 修正中英文[纠正规则指南](../guides/correction-rules.zh.md)的捕获替换示例，并说明 V2 对已登记服务密钥和私密历史文本的处理。
- **风格市场**（#1090）。以稳定 GitHub 数字 ID 归属作者。历史库重放和模拟 OAuth 覆盖用户名复用，保留旧作者和租约排序。没有替真实用户登录或更改其线上账号。

## 集中验收

2026-12-26 在 Apple silicon Mac 上运行，Rust 1.99.0。下列三组按顶层测试结果计数，不重复计入隔离子进程、专项重跑或其他语言的测试。

| 实际运行 | 通过 | 失败 | 默认跳过 |
| --- | ---: | ---: | ---: |
| Domain、Application、Core、存储适配器库测试 | 2,114 | 0 | 10 |
| Core 的 39 组集成测试 | 338 | 0 | 2 |
| GPUI、桌面、平台与共享宿主，共 33 组 | 934 | 0 | 7 |

- 宿主组含 Mac 上的 iOS CoreHost 52 项、Windows 可移植逻辑 35 项、Android 166 项、鸿蒙 9 项。默认跳过项涉及外网、付费 API、本地模型、真实授权、专用工具及基准。另行运行了 CoreHost 基准，在调试构建、模拟识别回调、150 条历史和合成音频条件下验证录音 UUID 一致及连续交接。不能推断手机端到端耗时。
- 集中验证后清除旧版同步文案，新增八种语言的编译后目录检查。GPUI 复测 73 项和严格 Clippy 通过，风格包本地化契约通过。
- 在独立临时目录复现 iOS 语音测试过早删除资料目录。改为等待 Core 正常关闭并核验最后一次听写已写入。9 项语音测试与 111 项历史、问答、选区和模型专项通过，退出后无测试目录残留。
- Swift 共享包 71 项和资源 4 项通过。Xcode 27.3 的 iOS 16 arm64 模拟器静态库、应用、键盘扩展及 `build-for-testing` 成功。没有可启动的测试设备，未运行模拟器应用或真机。Windows GNU 和 Linux GNU 的 x86_64 全目标交叉编译与严格 Clippy 已通过，均覆盖桌面和宿主。Windows 原生、Linux 最新整合版与四端实际落字仍需对应宿主。
- V2 协议与客户端 55 项通过，另运行默认跳过的双客户端测试，连接本机真实服务，完成独立固定向量、增量回放和轮换。`1923759ef` 仅在本地锁定两个服务。同步 `a673e35` 的 23 项 Rust 测试、18 份实际 OpenAPI 响应、两种认证的本地进程测试、备份、重启和 nginx 检查通过，最低 Rust 1.89 编译通过。市场 `17f4bf7`、`4826187` 的 79 项测试通过。两个服务的严格 Clippy 和 `cargo audit --deny warnings` 均通过。
- `./build check contracts` 36 项、PowerShell 7.7.1 的 5 项边界检查以及 `./build check arch` 全部通过。核验 29 个工作区包和 6 份锁定源码。`e201c84fe` 防止内层引入基础设施和跨目录载入源码。遗留路径引用由 70 处降至 58 处。Mac 上仍有 `rust-objcopy` 载入 `libLLVM.dylib` 失败的调试信息剥离警告、Swift 重复 rpath 和非 Android 构建的未使用项警告。
- Gemini Helium、Neon 和 Claude Code 的 DeepSeek 参与实现和独立复审。修复了复审指出的离线修复后旧写入、注销、取消竞争、选区版本与历史读取问题。跨模型代码复审不能替代协议上线前的独立安全评审。

### 最后一轮独立复核与修正

- 对照历史读取、导出和清理调用方，确认界面可见列表不作为同步快照，清理附件依据实际删除的 ID。旧 JSON 只读回退保留整份校验，详见[存储说明](../development/core-sqlite-store.md)。
- `450201b08` 修复恢复无效 Realtime 选项时已有 API 密钥导致的就绪误报。[客户端构建与状态对照](../../crates/core/src/cloud_providers/omni/tests.rs)和 iOS、鸿蒙凭据测试均先复现失败。缺省配置继续用 Bearer，无法解析的配置保留原值并显示未就绪，非 Realtime 渠道不受影响。独立复核追加的 iOS 边界用例确认按原始字节数检查选项，8,192 字节空白值按缺省处理，8,193 字节拒绝使用。
- 此补丁在 Mac 上单独复测，按测试目标和用例名去重后 263 项通过，0 项失败。含 Core 142、Domain 1、桌面凭据 17、iOS 宿主 52、Android 46、鸿蒙 5。iOS 性能基准默认跳过。`./build check arch --structural-only` 与 Core、Domain、桌面、iOS 宿主全目标严格 Clippy 通过。以上专项与集中验收存在重叠，不累加。先前的 Windows 和 Linux 交叉检查、iOS 应用构建早于这次修正。

## 原草稿的六类 CI 失败

[PR #1712](https://github.com/Open-Less/openless/pull/1712) 仍为暂缓草稿，目标 `beta`，自动合并关闭。[最近一次运行](https://github.com/Open-Less/openless/actions/runs/50978908542) 针对 `b64c7fb4a`，8 项通过，以下 6 项及汇总 CI Gate 失败。未推送本地修复，远端没有针对当前代码的结果。

| 检查 | 本地修复与当前证据 |
| --- | --- |
| Repository & Platform Contracts | `e8af08bfe` 在并行任务开始前准备 Rust 并隔离工具链指纹，仓库契约通过。 |
| Shared Core Lints & Boundaries | `0ffa4ceef` 将未安装文件系统端口的断言放入独立进程，7 项文件契约与完整集成测试通过。 |
| Windows Checks | `2ececcfce` 修复测试存储、监听器及宿主生命周期。跨平台单测和 Windows 编译通过，原生 5 项失败须在 Windows 复跑。 |
| Linux Host Contracts | `406dde5cc` 为隔离钱包安装存储端口，云端私有钱包往返和无活动 Omni 渠道恢复通过。 |
| Linux Checks | `406dde5cc` 为听写脚本隔离 D-Bus 和 login1，云端桌面听写脚本退出码为 0。 |
| iOS Checks | `314d08838` 在首次有效回调或取消时完成宿主探测，保留 20 ms 预算，Swift 全包通过。 |

Grok Cloud 的 Linux x86_64、Rust 1.99.0 只运行了远端基线加两份 Linux 修复文件。实际应用补丁的 SHA-256 为 `e01119782ead91ddb34ba56978dce800d044ffadd09900d19c6616b0a5678bed`。环境补齐 `libsecret-tools` 与 C++ 链接路径。未上传本地整合分支，不将该结果视作整合版的原生验收。

## 已完成的 Phase 0–2

| 阶段 | 成果与代码入口 |
| --- | --- |
| 0 工程基线 | [职责和目录](ADR/0001-boundaries.md)、[根工作区和依赖](ADR/0002-workspace.md)。统一产品锁和共享资源，移除 Web/Tauri 运行栈，保留原生打包脚手架。Android 与鸿蒙[保全待接入](../development/future-platforms.md)。 |
| 1 原生能力 | 权限查询与申请分离。[音频](ADR/0003-capture.md)按提示音、按需静音、开流排序。[热键](ADR/0004-physical-hotkeys.md)、[TSF](ADR/0005-windows-text-service.md)、[写入](ADR/0006-native-text.md)绑定会话和目标，保护选区及剪贴板。[凭据](ADR/0007-linux-wallet.md)、[iOS 语音](ADR/0008-ios-speech.md)和[本地推理](ADR/0009-local-inference.md)处理恢复、取消及生命周期。 |
| 2 GPUI | [窗口管理](../../crates/desktop-ui/src/window_manager/)隔离主窗和悬浮窗。[文件与录音](ADR/0010-desktop-and-recordings.md)统一归档、播放、导出和重转写。Linux 排版保存后通知界面。移除手动刷新入口，保留失败恢复。回车结束与插入后回车默认关闭，自动回车要求输入监听连续有效。 |
| 2 原生 iOS | [Duo v2](../design/ios-iphone-duo-design.md)采用原生四标签、独立加号和侧栏操作槽。[键盘](../../apps/ios/KEYBOARD.md)按宿主宽度和折痕布局。沿用 Beta 的输入引擎、预测、触控板算法和按键音反馈。润色失败保留原文，插入前重新认领目标。未归档录音最多保留 8 条、1 小时，恢复只写历史。 |

[浏览器配对](../guides/remote-input.md)用一次性短码和可撤销会话。市场已修复作者映射、移除旧同步路由并更新依赖。未切换生产服务、删除云端数据或发布版本。保留所有本地数据、凭据和配置。

## Phase 0–2 的历史验证记录

下表记录当时的环境。iOS SDK、架构门禁、路径引用与测试数量以本页 Phase 3 集中验收为准。

| 范围 | 已验证 | 留给对应宿主的验收 |
| --- | --- | --- |
| macOS ARM64 | 主程序 378 项通过、6 项按环境忽略。GPUI 58 项、配置兼容和窗口回归通过。实跑过隔离模型识别、合成旧库升级和长音频重转写。 | 真实 AX 授权、编辑器回显、键盘与输入法切换、旧钥匙串升级。 |
| Ubuntu 24.04 ARM64 | `418fd19dd` 在独立虚拟机中构建 GPUI，运行时 65 项和严格 Clippy 通过。[桌面听写](../../platforms/linux/scripts/test-desktop-dictation.sh)以隔离 PulseAudio、X11、GTK 和本地模拟识别服务完成五轮准确落字，含 Toggle + Enter，两次焦点切换均拒写。 | 纯 Wayland、GNOME/KDE 授权、不同 Fcitx5 版本及物理声卡。 |
| Windows | x86_64 GNU 严格交叉检查通过，35 项可移植用例在 Mac 上运行。此前核对三种架构的 TSF DLL 导出和安装器契约。 | Windows 安装、TSF 与中文 IME、WASAPI、GPU 回退、托盘和多屏窗口。 |
| iOS | Mac 上 Swift 共享包 66 项、语音与回调 24 项，CoreHost 41 项通过、1 项忽略。含五分钟音频、跨实例恢复。Swift 语法、XcodeGen、中英资源和音频归属检查通过。Catalyst 只覆盖应用 37 个、键盘 5 个 Swift 文件。 | 本机缺完整 Xcode 与 iPhoneOS SDK。需在同一设备对照 Beta 实测键盘触感、分屏贴边、连续听写与故障恢复、50–70 MB 内存预算、PiP 与音乐共存。 |
| 集成 | 36 项仓库契约和 `./build check arch` 通过。48 项相关 Core 用例在独立临时目录运行后零残留。市场工作区 72 项，调整 SQLx 后复测后端 51 项。 | 市场存量账号真实 OAuth。尚有 70 处 Rust 路径引用、Chrono 维护状态、重复依赖、两个音频包许可字段及 Rust 未来兼容性告警。 |

独立复审覆盖桌面焦点与回车、窗口、历史归档与远程配对、iOS 语音恢复和键盘布局。Windows 抢焦点已在 `67663d201` 修正，macOS 在 `8d02508d7` 将回车与单次写入回执绑定，输入变化或监听中断时跳过回车。代码核对不能证明真机手感或性能与旧版一致。

按改动范围复验即可。结构检查用 `./build check arch --structural-only`，集成用 `./build check contracts` 和 `./build check arch`。平台环境与安装步骤见[构建指南](../development/building.zh.md)。缓存可用 `./build cache local report` 查看。清理后首次编译会重建依赖产物。
