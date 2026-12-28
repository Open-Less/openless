# OpenLess 重构进度 · 2026-12-28

## Beta.5 · 标准 WebDAV + 后量子混合 E2EE 云同步重构与全端交接（PR #1738）

- **唯一汇总 PR**：[#1738](https://github.com/Open-Less/openless/pull/1738)（分支 `feat/webdav-e2ee-cloud-sync` → `beta`，取代原草稿 [#1712](https://github.com/Open-Less/openless/pull/1712)）。完整包含 Clean Architecture 四端原生重构、多房间智能麦克风合入（`ce16b7deb`）、Epsilon+ 标准 RFC 4918 WebDAV + 后量子混合端到端加密云同步（`4154e5dd3`、`1e4f08f11`，见 [ADR 0014](ADR/0014-webdav-pq-e2ee-sync.md)）及全端过期 GitHub 令牌重登与会话恢复修复（`55a83e8b6`）。
- **关联服务子模块与配套 PR**：
  - `services/cloud-sync@8eca62d` → [openless-cloud-sync#22](https://github.com/Open-Less/openless-cloud-sync/pull/22)：标准 RFC 4918 WebDAV（`/dav/{tenant}/...`）+ 解耦 GitHub OAuth/PKCE 代理（`/auth/sync/*`）+ 独立 `STORAGE_KEY_HEX` 落盘加密 + 零明文日志，彻底清除旧 V1/V2 协议（净减 4,387 行）。
  - `services/marketplace@acc5b42` → [openless-marketplace#20](https://github.com/Open-Less/openless-marketplace/pull/20)：新增 `0008_retire_user_cloud_sync.sql` 退役旧表并移除 `/me/sync` 代理。
- **生产切换与旧服务退役（`https://apic.openless.top`）**：
  - 新服务 `openless-cloud-sync-webdav.service`（`127.0.0.1:8790`）与 `openless-cloud-sync-webdav-prune.timer` 已在 `hkg1icfka8ye` 上线并通过 nginx 443 提供服务；公网实测 `OPTIONS/HEAD/GET/PUT/DELETE/MKCOL/PROPFIND` 全部 7 种方法、`/auth/sync/capabilities`（`Ov23liyv3nEucG7oMHNE`）、`/auth/sync/github` 真实 GitHub 校验、`/auth/sync/pkce/start`、`/sync-meta/*` 及商城 `/healthz` `/packs` 均正常。
  - 原 V1（`:9443`/`:8788`）、V2（`:9444`/`:8789`）及 staging 服务、配置、旧数据库、旧备份目录、旧 nginx 配置、UFW `9443/9444` 规则及商城旧 `user_cloud_sync` 表与 `/me/sync` 路由已彻底清除；`journalctl` 与 nginx 日志复核零明文/零令牌泄漏。
- **验证与四端发布构建（基于 `55a83e8b6`）**：
  - PR #1738 全量 CI **15/15 项通过**，Codex 自动代码审查无问题；本地复测覆盖 Core 同步 31/31、桌面 UI 云同步、严格 Clippy `-D warnings`、iOS Swift 宿主/设备类型/双语资源、37/37 契约测试、29 包架构门禁、跨二进制真实对抗 E2E（9/9 场景、DB/WAL/日志零明文命中）及隔离 macOS 桌面升级实跑。
  - 四端 Release 构建（提交 `55a83e8b6`）：[macOS aarch64 (`52298743447`)](https://github.com/Open-Less/openless/actions/runs/52298743447)（`OpenLess_2.0.5-Beta.5_aarch64.dmg`，SHA-256 `8cbe8d4615205e161d043c621aa5d584f2e8fb825cc67aebfee4614d5ac7ce49`，构建成功且本机已验 DMG 与包内 `arm64` 二进制）、[Windows x64 + Server 2022 TSF (`52298780699`)](https://github.com/Open-Less/openless/actions/runs/52298780699)（成功）、[Linux .deb/.rpm + 3-session 听写 (`52298791297`)](https://github.com/Open-Less/openless/actions/runs/52298791297)（成功）、[iOS Unsigned IPA (`52298803105`)](https://github.com/Open-Less/openless/actions/runs/52298803105)（成功）。

## Beta.5 听写与桌面交互

- 录音准备和麦克风就绪分别显示。首次注册监听失败时按授权状态重试，引导、设置变更和退出共享同一监听生命周期。可选输入场景读取与文档上下文并行，场景读取预算为 250 毫秒。普通录音提示音从 265 毫秒缩至 100 毫秒，保留输出排空和静音顺序。免手动操作的终端仍使用完整提示音。
- Mac 普通粘贴独立于自动回车核对编辑器回显，发送快捷键只标记未确认。固定模式核对原控件与选区，跟随光标模式在投递前定位。Windows 组合输入在等待期间复核目标，普通投递核对 UTF-16 文本、选区与光标。一次投递结果不明确时保留记录，禁止自动重发。
- 通知入口恢复到侧栏品牌右边，词典操作栏移至页面底部。云端桌面检查读取真实列表与按钮区域，分别核对筛选、全选、滚动和退出。
- 使用同一提交的 PR 与独立安装包验证。隐藏窗口绘制只衡量界面耗时，首次物理按键至麦克风采集仍需对应设备实测。交付记录保留运行链接及安装包散列。

## Beta.4 稳定性与交互

Linux 云机把历史页留在 GTK 编辑器后面，直接读取 OpenLess 窗口的无障碍控件。前五次输入逐字比对结果，随后验证两次切窗拒写。第八次让测试库拒绝归档，再从收件箱依次复制成稿、原文和成稿。编辑器内容、系统剪贴板、界面反馈、记录入库和重启恢复分别检查。实际通过情况以交付提交的 CI 和独立安装验收日志为准。

- 云机侦测到应用自身的无障碍焦点信号可能早于或晚于输入目标冻结。X11 环境只在确认前台窗口和键盘焦点仍属于原编辑器时保留控件标识。切窗、目标改变或权限撤回后不能再次使用它。
- 远程输入页面以简中、英文、德文三个窄屏尺寸检查空码提示、长结果、复制失败和重试。分别验证普通与减少动效下的最终可见性、布局位置、屏幕坐标及溢出，保留自然入场截图。八种语言另验复制反馈、过期异步响应和失败回退。
- iOS 的共享包和宿主测试未编译配置页，曾漏掉对解锁页局部状态的引用。PR 现在先用 [iPhoneOS SDK 类型检查](../../apps/ios/scripts/check-catalyst-types.sh)覆盖主应用和键盘的全部 Swift 源码，再运行宿主测试。独立设备构建继续验证 Xcode 链接、资源、主应用和键盘扩展。
- 外部存储使用独立 Apache WebDAV、S3 兼容服务和 Azure Blob 模拟器。GitHub 私库用受控 HTTP 应答验证条件写与核验期间暂停。明确拒写、未决回执、重启断开与同目标凭据更新分别验证。

### 集成与验收记录

后续开发与评审统一回到 [#1712](https://github.com/Open-Less/openless/pull/1712)。`21acdd85b` 曾将三项功能拆出评审。[增量审核 #1733](https://github.com/Open-Less/openless/pull/1733) 基于 `d91783919`，保留了听写约束与同步重启修复，依次恢复逐项冲突选择（`7917c9e35`）、Mac 胶囊复用（`5cd3d0b2e`）及云端测量（`733833951`）。可查看[增量差异](https://github.com/Open-Less/openless/compare/d91783919badb1a9c7ae13a6e6ebc66773f67cc6...98e10854bddf06868c9665cba1166c37c924c39e)。

Beta.4 已交付包对应 [`98e10854b`](https://github.com/Open-Less/openless/commit/98e10854bddf06868c9665cba1166c37c924c39e)。该提交的[增量 CI](https://github.com/Open-Less/openless/actions/runs/52012985239) 15 项通过，[macOS](https://github.com/Open-Less/openless/actions/runs/52013769126)、[Windows](https://github.com/Open-Less/openless/actions/runs/52013752547)、[Linux](https://github.com/Open-Less/openless/actions/runs/52013760418) 及 [iOS](https://github.com/Open-Less/openless/actions/runs/52013777928) 构建通过。桌面安装包经过独立云机验收，Mac 为临时签名，iOS 仅验证未签名设备包。#1712 对 `beta` 的检查以[当前提交的运行](https://github.com/Open-Less/openless/pull/1712/checks)为准。

- `cf33b9ec5` 更新版本。历史按本机提交代次刷新，深链能清理筛选并跟随最后一次请求。归档失败与主动排除分别处理，未成功归档且插入失败或只有分发回执时，提供最多四条、最长十分钟的内存恢复。普通通知和复制结果进入收件箱或原位反馈。
- T3 编辑器使用单次受保护的投递。Mac 先取得获准应用的焦点，再核验进程、窗口、控件与原光标。支持保留多项剪贴板数据。等待编辑器回显期间禁止重发，自动回车要求文字与光标确认。引用目录使用隐藏路径，旧引用保留。
- 按当前平台提供权限指引和旧记录修复。受保护登录外点时继续轮询，须明确决定取消或继续。精简自动风格和翻译选择，保留登录警告、统计数字、卡片标题与操作的空间，避免同一时刻叠绘两层页面文字。
- 选用[外部对象同步](ADR/0013-portable-sync.md)时，桌面和 iPhone 复用同一套记录与恢复事务。检查三端时间、删除、换代、条件写、断线回读、后台唤醒和逐项审核。V2 与存量服务保持原隔离。
- 用量以服务明确返回且能比较的 token 汇总，未报告与零命中分开。优化高频词筛选、流式事件解析和胶囊复用。CI 保留实际时间的分段用例，记录合成请求字符与字节，真实计费与模型准确率另验。

## Beta.3 交付分支

主仓沿用 [#1712](https://github.com/Open-Less/openless/pull/1712)。当前受测版本看 PR head，服务版本以 gitlink 为准。下方 Phase 3、4 均为历史记录，不能作为本次构建的验收结果。

- `6021da9c7` 同步 2.0.5-Beta.3、包修订 245 和 iOS 构建 31。`324e9d22d` 将默认客户端指向独立 V2 地址。用户自选地址和原本机数据保持不变。
- `00b7dd563` 使发版命令契约跟随版本并修正未检出服务时的文档链接。`b341d1e2b` 隔离 HTTP 重定向策略和超时缓存，消除回环测试中已识别的探测连接和初始化竞争。原构建缺少三项失败的完整输出，不能断定各项历史失败的根因。腾讯语音用例保持真实时序、50 秒分段和 23 秒尾段。
- `f9ef932e0` 在两客户端联调里加入真实进程中断与恢复。提交确认后断开，核对连接失败，再用同一数据库重启、查回执并验证重放结果。`c0ee4a0ee` 在另一台云端 Mac 上从工作流下载原始 DMG 验证。
- `066fd4edc` 修正 Linux 连续听写检查的时序。录音回到空闲与历史提交有先后，现以完整记录为准，重启后再核对七个独立会话。`f66237c4c` 为三端交付物增加独立安装检查。`381f0c5f6` 补充 Windows 到 macOS 的恢复测试，Windows 本地模型、设备和执行路径必须留在来源档案。
- 两个服务 PR 已合入各自的主分支，合并后按 gitlink 比对文件树。市场升级逐项核对业务记录、上传文件及目录，旧同步接口仍由原实例提供。V2 已分端口安装并通过公网 TLS、未授权拒绝、受控断线、回执和备份恢复检查。公开登录状态与实际账号验收以交付时记录为准。
- 服务升级和回退边界见[交接说明](HANDOFF.md)。工作流链接、最终 SHA、原始产物和实际验收记录随交付包提供。

[目标与约束](GOAL.md) · [剩余验收](TASK_POOL.md) · [继续工作](HANDOFF.md) · [代码地图](../architecture.md)

## Phase 4 · 工程与本地证据

- **依赖和时间。** `01975495b` 至 `003331f8b` 把工作区的直接时间依赖统一到 Jiff，保留旧 UTC 精度、负时间与历史索引边界。GPUI 组件仍间接依赖 Chrono。`e0a778fa2`、`0e3620970` 保留 MicYou 授权，重建 iOS 的 285 项 Rust 许可。离线 cargo-deny 在 `26952ee4a` 上的公告、许可、来源和禁用依赖检查均无错误，保留 104 条重复版本警告。
- **源码归属。** `1b2ada5e9`、`76335b78f`、`08884163d` 把实时设置、窗口点击测试、系统原语和必须访问应用私有状态的适配器移到各自功能下。`d57ff8130` 让下游热键测试也能调用平台的 Core Graphics 字段接口。[架构门禁](../../scripts/cicd/lib/arch.mjs)覆盖 29 个工作区包与 6 份固定来源，核对实际路径、符号链接、平台依赖和缺失文件。33 处显式模块路径中，只有 Core 的 Host Profiles 单测夹具跨包，生产代码无跨包源码引用。该例外仅限 `cfg(test)` 下的固定路径，避免复制平台策略或向外暴露测试入口。
- **桌面输入。** `0b2f13327`、`709028c03` 将三端的浏览器资源、证书地址快照、TLS 和 WebSocket 连接管理归入[同一监听器](../../crates/adapters-desktop/src/remote_server/transport.rs)，删除 Axum 0.7 分支。经独立复审复现页面资源占满握手槽的问题。使用真实回环 TLS 同时保留六个页面请求和四个 WebSocket，验证第五个升级按限额拒绝。共享宿主库 43 项、严格 Clippy 通过。`e7aed5293` 移除失效测试入口，把写入确认迁入共享适配器。Core 选区 32 项、直接投递 3 项、值写入 6 项在 Mac 通过。`41eda1021` 让测试先释放后端数据库再删除临时目录。
- **本地兼容与 V2。** `d10c5f110`、`06bed4df2` 让连接和显式重置共用完整身份检查。损坏的本地同步基线在明确重置后隔离，拒绝恢复和移除密钥失败时原内容保持不变。Mac 上存储与兼容测试 228 项通过。SQLite 迁移树与 Beta `2179aa270` 相同，树 ID 为 `eba7a8cac`。测试使用合成旧数据。`f5d205331` 修复测试服务器收到外部端口探针后退出的问题，V2 服务夹具 70 项通过。未改协议算法或云端数据。
- **原生 iPhone。** `d5176b0a5`、`4bacf0292`、`2753c8f0d`、`f32ac2b2e`、`0ca18bdd1`、`f33225a23` 统一 Duo 页面操作与停靠键盘避让，保留失败原文。挂起时撤销尚未发出命令的重试，保留已交给宿主的有效命令。恢复后仅靠相同上下文无法重新取得落字权限。Mac 串行运行共享包 74 项、语音运行时 34 项、双语资源 4 项通过。另通过 Swift 语法、音频归属及工程检查。
- **打包与 Windows。** `f41371e86`、`da825af2d`、`f8622e8b9` 使用实际构建目录、产品身份、版本和所选格式来确定安装包。安装冒烟不再修改全局 Windows Installer 策略。`2944e6dec`、`0a7bb48e1`、`26952ee4a`、`91aac4912` 统一 TSF 注册事务，处理两种位宽、安装路径、并发接管和中途失败的元数据恢复，详见[安装决策](ADR/0005-windows-text-service.md)。便携 C++ 会话与注册用例在地址和未定义行为检查下通过。Beta 保持 MSI 关闭。
- **验证入口。** `2acc37b43` 修正 Linux 环境语言隔离、存储断言与 Xvfb 重置。`62ee70d11` 将 TLS 检查迁到共享实现，按生产路径检查两端调用，补齐桌面宿主测试与独立 SwiftPM 语音套件依赖准备。PowerShell 的 Core 和 Linux 边界检查 6 项、存储适配器 2 项、文件系统端口与虚拟文件系统 7 项通过。
- **退出时释放数据库。** Windows 原生测试在关闭临时目录时报共享冲突。仅释放后端对象后仍有 4 项失败。Mac 上用独占存储租约复现相同的 4 项。根因是启动时排队的应用目录刷新仍持有 SQLite。`240a67b0a` 在无端点时跳过刷新，只有真正开始的任务取得存储引用，关闭时取消下载并等待引用释放。保留手动刷新和最近一次有效缓存。暂停调度和悬挂 HTTP 两项回归修前失败，修后生命周期、样式与应用目录合计 25 项通过，选区值写入 6 项及 Core 全目标严格 Clippy 通过。`654588dc8` 同时消除 Windows 资源编译入口在原生 Clippy 下的多余借用。

### Grok Build 云端验证

各虚拟机校验主仓与两个服务的完整输入清单。不同提交分别记账。测试数字按外层执行文件统计，避免重复计算子进程。

#### 收敛构建 `9eb10686c3`

主仓与两个子模块合计 2,763 个文件。各机收到的同一源码归档 SHA-256 为 `2419f7e0259d46595f8b1886e84417ea60e0d4dc93facef445beeb0858c08288`。下列结果与远端旧草稿的 CI 分开记录。

- **Apple silicon。** macOS 26.6.2、Rust 1.99.0、Xcode 27.2。优化构建、DMG 冒烟、严格 Clippy 和 9 个选区集成用例通过。Core 在 Mac 宿主运行 2,087 项通过、10 项忽略，iOS 宿主 52 项通过、1 项忽略，Swift 共享包 74 项、语音运行时 34 项通过。iPhoneOS Release 生成 2.0.5（30）未签名 IPA。构建机一次额外检查使用签名模式，因缺少签名权限返回 2。构建流水线、本地和独立云机均以 `--unsigned-device` 核实应用、键盘扩展、iOS 16 部署下限及资源。未签名包不能证明可安装。
- **Mac 独立验包。** 第二台云机只读挂载原始 DMG 并安装。核对临时签名、许可与执行文件摘要。验证首屏、单实例转交、取消、五次连续启动、强制终止后的重启及 SQLite 完整性。首次脚本无法确认正常退出，补测实际应用菜单退出两次，分别用时 0.568 秒和 0.462 秒，第二次在四次快速取消之后。结束时无遗留进程。外观选项的持久化未得到 UI 证据。
- **Windows Server 2022。** 使用原生 MSVC 环境和 Rust 1.101.0。补齐链接器路径后 `check windows` 通过。桌面宿主共享测试 184 项、Windows 库 36 项、主程序 349 项通过，主程序另忽略 2 项。选区值写入 6 项在 Windows 全部通过。另验应用目录 5 项、严格 Clippy、x86 与 x64 TSF。原生助手在 Program Files 返回 0，在用户可写目录返回 5。优化构建、暂存和回传的 NSIS 摘要一致，管理员安装、两个 COM 视图、语言配置与卸载清理通过。Beta 未生成 MSI。
- **Linux x86_64。** 修正云机临时执行器读取 Cargo JSON 的方式后，在仅回环网络中实际执行测试文件。Core 2,087 项通过、10 项忽略，桌面共享宿主 22 个测试程序合计 185 项通过，Fcitx5 两个用例、Clippy 和焦点脚本通过。`OPENLESS_LINUX_CI=1` 将优化级别设为 0，该 DEB 仅作诊断。

构建后增加的回归仅在本机执行。`514d2ef75` 验证未显式关闭时排队任务可释放，以及自动刷新失败后等待中的手动刷新可以成功。`dee1f0efc` 保持客户端连接，确认四个已升级的 WebSocket 都响应服务端关闭。两组各 6 项通过。36 个契约、完整架构门禁与严格 Clippy 通过。重复依赖仍有 104 条警告。

#### 前序验收

- **Apple silicon，`26952ee4a`。** macOS 26.6.2、Rust 1.99.0、Xcode 27.2。桌面可执行目标 384 项通过、6 项忽略。桌面共享宿主、iOS 宿主、macOS、UI 四个库分别通过 43、52、9、79 项，iOS 宿主另忽略 1 项。选区集成 9 项、Core 2,085 项、Swift 74 和 34 项通过。模拟器 Release 构建及无签名设备 IPA 构建通过。独立云机从原始 DMG 安装，校验安装前后可执行文件，验证首屏、单实例转交、空闲取消、进程终止后重启与 SQLite 完整性。DMG 使用临时签名。IPA 仅复核结构和最低部署版本，未进行签名安装或真机测试。
- **Linux 独立验包，`26952ee4a`。** 第二台云机确认已安装主程序和 DEB 载荷逐字节一致，验证隔离配置重启、卸载后合成目录大小不变。首轮 GTK 辅助程序错误使用 `Gtk.timeout_add`，截图仅捕获焦点测试窗口，均未用作验收。补测在已安装程序上执行仓库的焦点和桌面听写脚本，验证五次逐字落字及两次切焦拒写，独立 GTK 中英混合文本往返通过。使用 Xvfb、软件 Vulkan、合成音频和回环 ASR。另启动本地同步服务进程，通过双客户端固定向量、增量重放和轮换联调。
- **Linux x86_64，`26952ee4a`，Rust 1.99.0。** 2,763 份文件在运行前后均匹配。独立网络命名空间中 45 个测试程序合计 2,528 项通过、13 项忽略，其中 Core 库 2,085 项通过、10 项忽略。共享桌面宿主、Linux 宿主、运行时、UI 合计 498 项通过、14 项忽略。另验选区 9 项、钱包与配置恢复、X11 引用 3 项和热键 8 项、Fcitx5 切换、焦点、五次 GTK 精确落字和严格 Clippy。已安装的 DEB 完成 X11 启动与状态查询。Sway 无头合成器的层壳测试用调试二进制。发行构建 DEB 的 SHA-256 为 `f8c9a887b8a085e5a432482e2b54fc78953589e2bad751e08f64e8d4e0d33fa0`。
- **Windows Server 2022，`2944e6dec` 阶段验证。** 2,765 份文件校验通过。x86、x64 原生构建、MSVC 状态机、PowerShell 5.1 和 7、桌面 349 项及 Windows 36 项通过。NSIS 在管理员权限下实测安装、服务注册、卸载和应用启动。非提权的旧冒烟脚本因尝试写入机器策略失败，额外锁定 DLL 流程超时，未计入通过。

## Phase 3 · 功能与决策

- **渠道、模型与授权**（#1700、#1071、#1581）。`2ba0f01dc`、`e8d79c4d7`、`cc1d65d59` 统一[渠道顺序与选择](../../crates/domain/src/channel.rs)。按渠道 ID 读取对应凭据，协议按类型路由。已管理目录全部禁用时不回退，旧配置无目录时保留旧指针或偏好。运行时、引导、设置和概览共享[就绪规则](../../crates/core/src/provider_rules.rs)。`958faa8f0` 识别原生 SenseVoice。`7e4c81db1` 统一 Realtime 授权与端侧模型状态，验证鸿蒙同名 ASR、LLM 和 Omni 凭据互不误删。`708c1242c` 保护 Android 旧凭据升级和中断写入。`fe9af6e1b`、`df6579b48`、`468f0c171` 接通每渠道的历史上限，保留用户覆盖，旧渠道继承全局。
- **连续输入、长录音与错误恢复**（#1439、#1701、#1301、#1563）。`9a24a646a`、`d41ede442`、`511d016ee`、`04ca0398f` 统一片段边界、节奏与按需重播，保留可恢复录音，测试含 31 分钟音频、子秒尾段、取消及读失败。`103d6c344`、`8c0699ee4`、`83868b462`、`e2eaaec1d` 将可处理的错误原因传到桌面和 iOS。`5e3c373cf` 统一真实和模拟剪贴板租约，普通粘贴无需同步等候 750 ms。29 项测试含中英文短句。实机编辑器和真实模型延迟仍待测。
- **共享 Core 与顺序交付**。`75a4a7633` 将原 2.3 万行入口按[组装](../../crates/core/src/api/composition.rs)、[录音](../../crates/core/src/api/dictation/)、[恢复](../../crates/core/src/api/restore.rs)等业务拆分。`070765e8f` 拆分识别、润色、问答和多模态适配器。`337b4ed60` 让 Application 保持交付顺序。`e9451ad3d`、`d9dc58445` 修复迟到取消与下一段录音等待 SQLite 的问题。实测暂停上段写入时下段可开始采集，润色仍等上段历史，正常关闭会等待已提交的写入。见[交付与历史决策](ADR/0012-input-lifecycle.md)。
- **润色、纠错与选区**（#1303、#1030、#1515、#1474）。`2754f704b`、`effbcfca8`、`3d68b8df0` 统一流式和非流式重试，保护正常重复和回译，拒收截断结果、推理文本及历史复读。`5e1eff17c`、`79ec47a30`、`6e48e5f60` 接通显式正则、捕获替换、空替换、跨片段处理、有界缓存与 iOS 词典入口。`342e7728b`、`9ebfd2fdb`、`2ef4dbbbf` 让文字、语音与问答保留原始选区和当前预览，取消首轮、续改及插入失败后都可恢复。
- **本地数据**。`35ce7ab06` 统一完成记录、词典命中、活动和通知。`937adff1a`、`a9e020263`、`e469eaaf2` 将[历史](../development/core-sqlite-store.md)改为按 ID 查询和增量写入，独立计算听写与问答保留量。超大旧天数不会溢出，删除前核验候选记录，保护材料、未知字段和损坏行。SQLite 视图可显示仍能读取的记录，完整同步与旧 JSON 只读回退均严格校验整份数据。保留 v1/v2、`source_document`、录音、风格包及个人配置。
- **V2 同步**（#1699、#1519、#1521）。`57f6aa658`、`f2d6a6c6e`、`6bf7f7573`、`86a969a76` 交付[独立协议、客户端与服务](ADR/0011-sync-v2.md)。首次启用须明确同意。桌面与移动设备交换授权范围内的文本和删除记录，录音与设备偏好留在本机。离线修复切换本机数据代次，保留未决提交、回执及最高版本，旧写入不能重放到修复后的资料。切换账号或服务须重新确认。网络与云缓存故障不阻塞本机听写。`20b572069` 删除旧明文同步路径。
- **同步范围与使用说明**。`5ca4deddb` 删除八种语言中已失效的旧同步说明，保留首次配置的恢复按钮原文。同步范围来自[统一告知](../../shared/sync-disclosure.json)。`c1d98d7ba` 修正中英文[纠正规则指南](../guides/correction-rules.zh.md)的捕获替换示例，并说明 V2 对已登记服务密钥和私密历史文本的处理。
- **风格市场**（#1090）。以稳定 GitHub 数字 ID 归属作者。历史库重放和模拟 OAuth 覆盖用户名复用，保留旧作者和租约排序。没有替真实用户登录或更改其线上账号。

## Phase 3 · 集中验收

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
| Windows Checks | `2ececcfce` 修复测试存储、监听器及宿主生命周期。阶段云端原生检查已通过，后续变更单列。 |
| Linux Host Contracts | `406dde5cc` 为隔离钱包安装存储端口，云端私有钱包往返和无活动 Omni 渠道恢复通过。 |
| Linux Checks | `406dde5cc` 为听写脚本隔离 D-Bus 和 login1，云端桌面听写脚本退出码为 0。 |
| iOS Checks | `314d08838` 在首次有效回调或取消时完成宿主探测，保留 20 ms 预算，Swift 全包通过。 |

Phase 3 早期的 Linux x86_64、Rust 1.99.0 云任务只运行了远端基线加两份 Linux 修复文件。实际应用补丁的 SHA-256 为 `e01119782ead91ddb34ba56978dce800d044ffadd09900d19c6616b0a5678bed`。环境补齐 `libsecret-tools` 与 C++ 链接路径。未上传本地整合分支，不将该结果视作整合版的原生验收。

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

## Phase 4 · 最终收敛与独立交付证据

本轮最终本地提交为 7f3d6cce1bbe8c3f4adde55c20ad7e6af82cc9bc。工作树分支仍未推送，PR #1712 仍保持暂缓。两个服务子模块仍为 a673e3520 和 4826187a0。本节只记录已回传且按 SHA-256 核验的证据，旧草稿 CI 不代表本地 HEAD。

- **Linux opt3 DEB。** 源码 44ca3c0843，DEB b45f9634…f7971453e0e4，版本 2.0.5-Beta.2-244 amd64。构建机的 release opt3、Fcitx5 ctest 2/2、生命周期测试 4/4、严格 Clippy、焦点和桌面听写均通过。独立 Ubuntu VM 从原始 DEB 安装后，两个官方脚本和 post-apps.sh 的 Geany、Geany-stream、Geany-refocus、Geany-no-grant、Terminal 五种路径均退出 0。Geany 两轮 11,693 字节缓冲和保存后的单个换行摘要与期望一致，未授权或切焦均保留历史而不写入。安装后截图在 2、6、12 秒非黑，合成偏好重启后保持，SQLite 完整性通过，卸载后合成数据摘要不变。
- **Windows NSIS。** 源码 f394702c82，安装包 09914118…35cefd4f3，NSIS 内置 CRC、源清单 2,764/2,764、x64/x86 TSF、安装与卸载通过。独立 Server 2022 VM 用原始安装包验证两种 stderr 模式、空闲及实时取消、五次二次启动、单实例、WM_NULL、前台 Ctrl+Q 50ms、SQLite 完整性和卸载清理。补充 WINPRESS9 在高日志量管道中收到 3,940 字节，退出前无 RefCell/panic，数据库/WAL 摘要在卸载前后保持。WINFULL10 预灌满管道补测已完成，预灌控制证明退出、SQLite、WAL 摘要和卸载均通过。
- **macOS DMG。** 构建和独立验包均使用源码 f394702c82，DMG da2b8661…24467b01。hdiutil、布局、arm64、临时签名、许可、应用窗口、单实例转交、五次启动、空闲/实时取消、SQLite 和两次菜单退出均通过。独立验包的应用截图已保留。无法替代真实账号、麦克风或签名设备。
- **iOS 音频与 IPA。** 本地 7f3d6cce 将历史播放器的回调、租约和播放器实例绑定到同一 Playback 对象，避免旧回调在对象地址复用时误停新播放。旧脚本在 5 秒闸门下稳定失败，修复后的严格 Swift 6.4.4 测试连续 25 次通过，覆盖立即重试、激活中取消、迟到错误、代理复用、deinit 释放和 check-audio-ownership.py。Cloud iOS 任务先因 ./build 入口权限和 3 个 Core 环境测试失败中止，随后用 bash build ios 完成未签名 device IPA。IPA SHA-256 为 5384cfa884c2855ea2141b859f05bc77c24980244cba3c94b8087add5e4498d1，build 30，validate-product、ZIP CRC 和 arm64 结构通过。新增历史音频严格 smoke 10/10 通过。失败的 3 个 Core 测试和无设备/签名缺口均保留在交接证据中，未运行模拟器或真机。
- **工程门禁与边界。** 之前的 36 项契约、架构门禁、严格 Clippy 与 29 包/6 固定源码检查仍有效。仅在最终证据收齐后清理项目自己的 rust/、cargo-home、临时回传目录，不触碰全局缓存、用户数据或生产数据。
