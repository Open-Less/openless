# 全平台 Beta 的 30 秒实验

**没有取得 30 秒内公开发布全平台签名 Beta 的样本。** 一个确实修改共享 Core 的新提交，在六个平台产生 10 份归档，到隔离镜像完整读回用时 **1 小时 23 分 31 秒**。Intel 构建经历两次托管资源分配失败，iOS 和 HarmonyOS 在该次演练中使用未签名包。可以归因的数量级改进出现在 Windows 入口编辑、共享网页和未变的原生组件上。[六平台提交](https://github.com/Open-Less/openless/actions/runs/47151211250) · [读回结果](https://github.com/Open-Less/openless/actions/runs/47162221516)

验收时钟从创建新产品源码提交之前启动。终点是该提交对应的公开 GitHub prerelease、全部安装包、CDN 版本目录和客户端实际使用的 14 个滚动清单均可读取并验证。排队、重试、签名和传输都在时钟内。历史 Beta 工作流用时 38 分 16 秒，终点是草稿附件就绪。当时未构建 iOS，也没有外部客户端读回时间。以这段 2296 秒作参照，30 秒要求消除 98.69% 的墙钟时间。[历史工作流](https://github.com/Open-Less/openless/actions/runs/46857962268)

## 本项目的计算图

```mermaid
flowchart LR
    A[新源码提交与 Beta 标签] --> B[固定版本、宿主源码和工具链]
    B --> C[共享前端]
    B --> D[GTK 前端]
    C --> E[两种 macOS 架构、Windows、四个 Android ABI]
    D --> F[Ubuntu DEB 与 Fedora RPM]
    B --> G[iOS App 与键盘、HarmonyOS HAP]
    E --> H[平台验收、汇总摘要、签名绑定源码 SHA]
    F --> H
    G --> H
    H --> I[GitHub 草稿附件与摘要核对]
    H --> J[OSS 不可变版本文件]
    I --> K[公开 GitHub Beta]
    J --> K
    K --> L[写入 14 份滚动清单]
    L --> M[外部匿名客户端完整读回]
```

| 观测到的工作 | 已实现的改动和验证方式 |
| --- | --- |
| 新提交使相同的前端失效 | 在专用工作目录只检出编译、预构建检查和许可证生成所需的输入。键包含文件路径、Git 对象、模式、Node/npm、宿主镜像、相关环境和输出类型。三个真实提交实测为首次 31 秒，修改 Windows 入口后 3 秒，修改网页后 19 秒。第二次逐文件核对输出相同，第三次核对修改确实出现在发出的 HTML。[失效边界实验](https://github.com/Open-Less/openless/actions/runs/47145502722) |
| 三个桌面目标在宿主之前重编胶囊 | 单独缓存未作分发签名的胶囊可执行文件。键含本地 crate、锁文件、编译环境、目标架构、SDK 和构建命令。macOS 在打包前及包内检查架构。Windows 安装程序验收和包签名继续针对新提交执行。 |
| 只改 Windows 入口仍为两种位宽启动 MSBuild | 按 TSF 项目、工具版本、SDK、构建设置和命令缓存 x86、x64 DLL，恢复后重新检查两个 PE 头。两台 Windows worker 的实验中，冷编译、检查并保存共 56 秒，新提交恢复并检查共 3 秒，两个输出 SHA-256 分别与父提交一致。[跨提交 DLL 验证](https://github.com/Open-Less/openless/actions/runs/47166793833) |
| Windows 入口变更导致数分钟的无关编译 | 原来 Windows 宿主库内有两处 `option_env!("OPENLESS_BUILD_ID")`。现在由最终可执行文件携带提交号，并在调用宿主前初始化共享诊断身份。Mac 也采用这一方式。 |
| iOS 对同一输入生成三份 SQLite 词库 | 旧路径在构建宿主 Rime、设备 Rime 和显式词库步骤时各生成一次。新路径生成一次，宿主部署表，设备复用。在两次设备构建中分别看到 3 次和 1 次相同的数据库 SHA-256，均通过包内资源校验。[旧](https://github.com/Open-Less/openless/actions/runs/47120110869) · [新](https://github.com/Open-Less/openless/actions/runs/47130287970) |
| Android 为 APK 生成未使用的静态归档，随后嵌套构建重复生成 JNI 库 | 移除 `staticlib`。在单 ABI 的签名 Linux 构建中，Tauri 仍负责初次编译和插件初始化，Gradle 消费本次产生的库。ARMv7 原为 7 分 05 秒加 3 分 44 秒，新样本只有一次 7 分 16 秒的 Cargo 编译。四个 ABI 均从最终 APK 核对 ELF 架构、Tauri JNI 符号、原始或 NDK strip 后的库字节及 APK 签名证书。[原路径](https://github.com/Open-Less/openless/actions/runs/47125136708) · [四个 ABI](https://github.com/Open-Less/openless/actions/runs/47143786320) · [上游初次编译](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.12.3/crates/tauri-cli/src/mobile/android/build.rs) |
| Maven Central 限流令整个 Android 分片重试 | Groovy 3.0.22 的 POM 和 JAR 按上游 SHA-256 缓存。Gradle 本地仓库只对这一坐标生效。首次构建和重试均出现过 429 的 ARM64，以及此前失败的 i686，在加入这项改动后均完成签名构建。[失败及重试](https://github.com/Open-Less/openless/actions/runs/47114545373) · [两个修复后的分片](https://github.com/Open-Less/openless/actions/runs/47126689751) |
| 多次下载、重压缩和上传相同发行文件 | 完整公开模式直接从本次源码构建。分发复用同一个暂存目录的 SHA-256 清单，上传不可变版本文件后才公开 GitHub 草稿及更新滚动清单。独立验收从匿名客户端完整读回。 |

Ubuntu DEB 和 Fedora RPM 共用 GTK 前端，两个发行版的 Qt、Fcitx 及系统库依赖各自构建并安装验收。新 iOS 路径只从固定提交获取移动宿主，在本次发布的共享 Core 上应用兼容补丁，编译 Core、Swift App 与键盘。移动 Core 和宿主单测、Clippy 和设备 IPA 均在云端通过。IPA 中的版本和构建号另由发行工作流读回。本次出包为 unsigned；用发行 P12 和 App、键盘双 profile 的签名导出仍需真实身份验收。[Linux](https://github.com/Open-Less/openless/actions/runs/47124464651) · [移动宿主](https://github.com/Open-Less/openless/actions/runs/47142273817) · [发布入口构建的 IPA](https://github.com/Open-Less/openless/actions/runs/47143021173)

## 编译与传输的实测

六组 Windows 配置的全部 24 条记录包含提交 SHA、包路径墙钟时间、Cargo 时间、失效单元数和产物大小。最后两组另外记录了宿主库实际生成的查询缓存文件数。[测量数据](beta-release-native-measurements.json)

一次 Windows 发布构建的 Cargo 主调用为 1217.5 秒，878 个单元全部失效。各单元经过时间之和为 2774.19 秒，因并行不能作为工作流墙钟时间。按 Cargo 记录的解锁边，最长观测链为 795.90 秒，含宿主库的 395.81 秒及最终可执行文件的 341.77 秒。ARM Mac 对应为 1126.90 秒、858 个失效单元、711.57 秒观测链。脚本按元数据产生时刻给流水线边计费，最终可执行文件单元包含编译器及链接器工作。精确的纯链接时长需要另外采集链接器跟踪。[Windows](https://github.com/Open-Less/openless/actions/runs/47114545373/job/144282471060) · [ARM Mac](https://github.com/Open-Less/openless/actions/runs/47114545373/job/144282471143) · [Cargo timings](https://doc.rust-lang.org/cargo/reference/timings.html)

Windows 增量实验以四个真实 Git 提交顺序驱动相同的构建入口。每组从父提交开始准备缓存，再顺序修改 Windows 入口、共享 Core 的错误信息及 `serde_json` 的 `arbitrary_precision` 特性。每次删除前次 NSIS 包，编译、打包、用临时更新密钥签名、验签、实际安装和卸载，检查可执行文件变化及新入口行为。缓存留在同一台云端 Windows 机器。下面的计时从切换相应源码开始，不含 runner 分配和公开分发。[源码及测量脚本](https://github.com/Open-Less/openless/tree/perf/beta-native-trials-20261203) · [云端运行和原始 HTML](https://github.com/Open-Less/openless/actions/runs/47128197569)

| 新提交的变更 | 原发布编译配置 | 16 个 codegen 单元、关闭 LTO | 后一组的 Cargo 主调用 | 两组各自失效的单元数 |
| --- | ---: | ---: | ---: | ---: |
| 父提交，用于准备缓存 | 984.875 秒 | 915.109 秒 | 691.7 秒 | 878 |
| Windows 入口 | 534.828 秒 | 261.313 秒 | 210.7 秒 | 2 |
| 共享 Core | 570.453 秒 | 341.422 秒 | 291.3 秒 | 4 |
| 依赖特性 | 598.953 秒 | 370.782 秒 | 326.2 秒 | 27 |

原实验的 `incremental` 组名保留在 Actions 日志中。工具链及依赖缓存 Action 设置了全局 `CARGO_INCREMENTAL=0`，覆盖了最初脚本请求的 profile 级设置。这 16 条记录测到了 Cargo 跳过完整未失效单元的收益，均未启用 rustc 的 crate 内查询缓存。[环境日志](https://github.com/Open-Less/openless/actions/runs/47139784011/job/144371774917) · [Cargo 对优先级的说明](https://doc.rust-lang.org/cargo/reference/profiles.html#incremental)

另一次实验将提交号移出宿主库，并把 NSIS 压缩改为 zlib。入口、Core、依赖的对应时间为 299.187、411.828、443.547 秒，分别重编 2、4、27 个单元。入口样本中 `makensis` 从 39.33 秒降到 14.75 秒，安装包从 26,908,070 字节增到 35,573,406 字节。两组使用不同的托管机器，单个样本不足以把总耗时差异归因于压缩器。完整公开 Beta 采用关闭 LTO、16 个 codegen 单元及 zlib。[对照](https://github.com/Open-Less/openless/actions/runs/47128197569) · [改动后的运行](https://github.com/Open-Less/openless/actions/runs/47130901550)

跟踪 Cargo 失效原因后发现，宿主库的 dep-info 记录了 Tauri 过程宏在编译时写入的一份哈希命名的 CSS。生成的文件时间戳比 Cargo 保存的输入快照晚 4 秒，导致下一次源代码修改只涉及 `main.rs` 时仍然重编整个宿主库。Windows 和 macOS 现通过 `tauri_build::CodegenContext` 在 `build.rs` 中提前生成资源，宿主通过 `tauri::tauri_build_context!` 读取结果。[失效原因日志](https://github.com/Open-Less/openless/actions/runs/47139784011) · [Tauri 官方实现](https://github.com/tauri-apps/tauri/blob/tauri-build-v2.7.3/crates/tauri-build/src/codegen/context.rs)

| 相同类型的源代码修改 | 原发布配置，含 Windows 验收 | 提前生成资源、关闭 LTO、16 个 codegen 单元和 zlib，含相同验收 | 后一组 Cargo 主调用 | 后一组实际重编单元 |
| --- | ---: | ---: | ---: | ---: |
| 父提交，冷编译准备缓存 | 984.875 秒 | 1116.719 秒 | 899.0 秒 | 878 |
| Windows 入口 | 534.828 秒 | **31.469 秒** | 6.4 秒 | 1 |
| 共享 Core | 570.453 秒 | **403.531 秒** | 379.9 秒 | 4 |
| 依赖特性 | 598.953 秒 | **438.656 秒** | 415.4 秒 | 27 |

两个独立托管 runner 上各有一组配对源码编辑样本。Windows 入口路径约 17.0 倍，Cargo 成功避开了宿主库。该样本的 Cargo 主调用用时 6.36 秒，其中唯一的 `rustc` 单元用时 5.44 秒。`makensis` 用时 14.74 秒，更新签名约 0.23 秒，EXE/PDB 验证 0.29 秒，安装、TSF 注册及卸载验收 5.08 秒。其余耗时包括切换提交、胶囊检查和两个 MSBuild 调用。共享 Core 样本中，`openless-core` 单元用时 170.73 秒，Windows 宿主库用时 311.64 秒。宿主库在主调用开始后的第 63.13 秒启动，与 Core 的代码生成重叠。三类样本均采用前一提交留在 worker 上的缓存，仅测 Windows 包路径。[原始编译配置](https://github.com/Open-Less/openless/actions/runs/47128197569) · [提前生成资源的四个提交](https://github.com/Open-Less/openless/actions/runs/47146514011)

### crate 内查询缓存

最后一组实验固定为上表最后一列使用的四个源码提交、zlib、16 个 codegen 单元和关闭 LTO，单独设置全局 `CARGO_INCREMENTAL`。每个样本都检查 `openless_windows_lib` 的 `query-cache.bin` 是否实际存在，再核对新二进制、签名和安装。启用组在 Windows 入口、Core 和依赖修改上分别用时 62.187、50.547、426.547 秒，Cargo 分别用时 9.6、28.2、403.7 秒。修改 Core 内部文案时，`openless-core` 和宿主库的单元耗时分别降到 22.29 秒和 9.65 秒，编译有重叠。更改外部依赖特性时，同样两个单元分别需要 189.21 秒和 295.08 秒。正式入口仅在显式配置持久化 Windows worker 时启用全局 `CARGO_INCREMENTAL=1`。[带查询状态实物检查的对照](https://github.com/Open-Less/openless/actions/runs/47162922498)

| 同一次 A/B、相同源码 | 查询缓存关闭的 Windows 包路径 | 查询缓存开启的 Windows 包路径 | Cargo 主调用，关闭 → 开启 |
| --- | ---: | ---: | ---: |
| 父提交 | 1140.672 秒 | 1152.062 秒 | 901.9 → 875.2 秒 |
| Windows 入口 | 35.032 秒 | 62.187 秒 | 7.1 → 9.6 秒 |
| 共享 Core | 418.109 秒 | 50.547 秒 | 391.9 → 28.2 秒 |
| 依赖特性 | 453.109 秒 | 426.547 秒 | 427.1 → 403.7 秒 |

共享 Core 样本的 Windows 包路径加速 8.27 倍，Cargo 主调用加速 13.90 倍。入口样本在开启组反而更慢。这次两台 runner 各跑一次，包含子工具和安装器波动，未测得该配置在所有改动上都占优。

Windows 的胶囊在一次冷运行用时 137 秒。后续提交命中同一输入键，跳过了该编译。ARM Mac 的同类观测是 178 秒到缓存命中。Windows 最终安装验收以及 ARM Mac 的包内检查通过。冷 Windows 对照在胶囊编译、保存后因后续调度取消，只计该已完成的子步骤。[Windows 冷](https://github.com/Open-Less/openless/actions/runs/47127731105) · [Windows 命中](https://github.com/Open-Less/openless/actions/runs/47130320339) · [Mac 冷](https://github.com/Open-Less/openless/actions/runs/47127708872) · [Mac 命中](https://github.com/Open-Less/openless/actions/runs/47130349204)

从两个 GitHub 托管的 Ubuntu 客户端分别匿名下载现网同一个 Android APK，147,637,847 字节。GitHub 两次完整响应为 1.097 和 0.777 秒，CDN 为 9.988 和 6.008 秒。四次都验证了正式 SHA-256。这些是指定客户端、时间和对象的下载样本。一次九制品隔离演练的版本文件共 823,323,687 字节，若必须通过同一条链路在 30 秒内搬完，仅净内容就要求平均约 219.6 Mbit/s。它没有给生产 OSS 上行、其他地区或全球缓存收敛设定下界。[真实公开下载](https://github.com/Open-Less/openless/actions/runs/47136293248) · [隔离演练](https://github.com/Open-Less/openless/actions/runs/47112612515)

已有生产镜像记录中，稳定版 `2.0.4` 与 Beta `2.0.3-Beta.6` 的联合核验及 OSS 同步步骤共 105 秒，包含选择版本、下载、验签、对象对账和滚动清单处理。日志没有将新二进制上传的净传输时间单列，因此不能以这 105 秒推算新版本的 OSS 上传带宽。[生产镜像记录](https://github.com/Open-Less/openless/actions/runs/47110279433/job/144266903349)

### 从创建同一个新 Core 提交开始

隔离实验在 2026-12-03 16:29:23.353 UTC 记录时钟，随后创建提交 `1b300953`。提交修改了共享 Core 中会进入二进制的错误文案。GitHub 在 16:29:38 创建推送运行。共享前端完成时距起点约 68 秒。第一次运行中，Windows 任务执行 16 分 45 秒，四个 Android ABI 执行 11 分 45 秒至 15 分 18 秒，ARM Mac 执行 21 分 55 秒，iOS 执行 25 分 32 秒。Intel Mac 分片排队 15 分 02 秒后未取得机器，GitHub 在该任务留下了 macOS ARM64 池容量不足的注记。该次运行不能出具全平台通过记录。定向重试沿用原提交并保留之前的等待时间。[新源码提交](https://github.com/Open-Less/openless/commit/1b3009534e7f9e09af684a8b7fcdb305cf214bd6) · [首轮与重试](https://github.com/Open-Less/openless/actions/runs/47151211250) · [runner 注记](https://github.com/Open-Less/openless/actions/runs/47151211250/job/144413510471)

第二次申请相同池也在约 15 分钟后被取消。改用原生 `macos-15-intel` 后，任务立即取得 runner，以原源码、原前端归档和原一次性更新密钥完成 Intel 包。最终核对六个平台的 10 份 Actions 归档、18 个发行文件、7 个更新目标和 14 份滚动清单，并完整读回隔离镜像。文件合计 **1,040,832,933 字节**，读回时间为 17:52:54.587 UTC。两端 UTC 时间戳之差为 **1 小时 23 分 31 秒**，包括提交、推送、调度、两次失败申请、重试操作间隔、编译、打包和隔离分发。从 GitHub 创建工作流事件到读回为 1 小时 23 分 17 秒。[Intel 补建及十份归档的最终验收](https://github.com/Open-Less/openless/actions/runs/47162221516)

在这次六平台提交中，Windows 主 Cargo 调用实际编译 878 个单元，用时 741.9 秒。ARM Mac 为 858 个单元、1061.1 秒。iOS 日志内不重叠的主要阶段为原生工具引导 322.86 秒、宿主 Rime 189.58 秒、设备 Rime 166.61 秒、设备 Core 558.93 秒、Xcode 产品构建 179.98 秒、IPA 打包与检查 21.84 秒。HarmonyOS 的 SDK 准备为 79.03 秒，HAP 构建与打包为 151.71 秒。这些平台的任务并行执行，不能把各平台秒数相加作为发布耗时。[Windows](https://github.com/Open-Less/openless/actions/runs/47151211250/job/144413510428) · [Mac](https://github.com/Open-Less/openless/actions/runs/47151211250/job/144413510597) · [iOS](https://github.com/Open-Less/openless/actions/runs/47151211250/job/144413156232) · [HarmonyOS](https://github.com/Open-Less/openless/actions/runs/47151211250/job/144413156287)

这一次给 macOS、Windows 和 Android 更新包使用了临时签名身份，Android APK 另有临时 keystore。iOS IPA 和 Harmony HAP 为 unsigned，镜像写入并读回 runner 本地存储。因此这一次形成的是完整平台集合的源码演练记录，公开发布目标仍没有成功样本。即使把此轮全部新文件只传一遍，要在 30 秒内传完也要求约 277.6 Mbit/s 的平均净带宽。

固定机器上的 31.469 秒 Windows 样本，已经把全平台目标的 30 秒用完。这里还能改变编译边界、压缩策略和硬件。物理约束是通过一个带宽为 `R` bit/s 的共享出口传完 `B` 字节至少要 `8B/R` 秒；独立出口可以并行。要给每一次提交提供硬性的 30 秒上限，需要约束新内容的大小，并给 runner、签名服务和发布入口的响应时间设定可兑现的上界。现有数据能定位本项目在这些具体配置下的瓶颈，无法给所有可选架构推导同一个耗时下限。

为区分日常调度和单次容量故障，还抽取了实验提交前最近 20 次已结束的 `beta` 分支 push CI，时间覆盖 12 月 1 日至 3 日。用工作流 `created_at` 到首次尝试中第一个实际取得 runner 的 job 的 `started_at`，最短 2 秒、中位数 3 秒、nearest-rank P95 为 511 秒、最大 625 秒。4/20 次单是进入执行阶段就超过 30 秒。该样本测的是常规 CI 的准入情况，尚未计入任一原生工具链或签名耗时。[最近一次](https://github.com/Open-Less/openless/actions/runs/47115462299) · [P95 样本](https://github.com/Open-Less/openless/actions/runs/46875555927) · [最早一次及最大值](https://github.com/Open-Less/openless/actions/runs/46624423329)

## 架构取舍

- 增量构建的最小性取决于任务实际读取的输入，以及输入或依赖输出是否发生变化。这里用“修改无关 Windows 文件时网页逐字节相同”和“修改 HTML 后成品出现新内容”验证缓存边界，用 Cargo 的失效日志定位虚假的源码依赖。[Build Systems à la Carte](https://doi.org/10.1017/S0956796820000088) · [OpenLess 的正反例](https://github.com/Open-Less/openless/actions/runs/47145502722)
- Bazel 把命令、环境、工具链及传递输入纳入动作缓存，用 CAS 存储输出。Buck2 可以通过 REAPI 在平台池中执行独立动作，DICE 在子结果相等时停止向上重算。本次把这两个原则用于前端和桌面胶囊。在 OpenLess 上使用了 GitHub 缓存，没有测得部署 REAPI 集群的加速比。[Bazel](https://bazel.build/remote/caching) · [Buck2 远程执行](https://buck2.build/docs/users/remote_execution/) · [DICE](https://buck2.build/docs/insights_and_knowledge/modern_dice/)
- 针对共享 Core，用三个独立 Ubuntu 24.04 虚拟机构建 `--release --features ask-attachments`。第一台编译父提交并写入 sccache，用时 228.609 秒。另两台并行编译同一个真实源码修改，远程对象缓存组 92.125 秒，对照 256.089 秒，提速 2.78 倍。两边都在新 rlib 中读到了修改后的内容。Rust 命中 314/316，包含 C/C++ 和汇编的可缓存请求命中 314/372。远程组中，修改过的 `openless-core` 自身编译用时 66.62 秒，其中 rustc 前端 23.19 秒、代码生成 43.43 秒。完整 Beta 的 Ubuntu 原生包已接入同一后端。`OPENLESS_LINUX_REMOTE_OBJECTS=true` 允许受保护分支的日常 Linux 任务提前积累对象。[跨机器对照](https://github.com/Open-Less/openless/actions/runs/47147345708) · [sccache 的 Rust 支持](https://github.com/mozilla/sccache/blob/main/docs/Rust.md) · [Cargo 编译缓存](https://doc.rust-lang.org/cargo/reference/build-cache.html)
- ThinLTO 的跨模块导入使局部编辑可能产生远处的代码生成和链接工作。LLVM 的并行后端和链接缓存能优化这一段。Windows 第一轮同时改变 LTO 和 codegen 单元数，无法单独估计这两个参数各自的贡献。[LLVM ThinLTO](https://clang.llvm.org/docs/ThinLTO.html) · [Cargo profiles](https://doc.rust-lang.org/cargo/reference/profiles.html)
- Rust 项目在 Linux 上把 ripgrep 的一次增量构建换用 LLD，链接约快 7 倍，整次编译缩短约 40%。OpenLess 的 Windows 入口实验中，包含链接的整个最终编译单元已经只有 5.44 秒，即使这一单元耗时归零，仍有安装包压缩和安装验收。换链接器的收益需要按各个本机格式及受影响单元重新测量。[Rust 的 LLD 实测](https://blog.rust-lang.org/2025/09/01/rust-lld-on-1.90.0-stable/)
- Gradle 的依赖缓存、任务输出缓存和配置缓存有不同的输入。命中 Gradle 缓存仍可能缺少指定 lint 工具的传递依赖。签名密钥和每次真实包的验收独立于依赖缓存。[Gradle dependency caching](https://docs.gradle.org/current/userguide/dependency_caching.html) · [Gradle build cache](https://docs.gradle.org/current/userguide/build_cache.html)

远程对象实验结束后，该隔离分支共占 373 个 Actions 缓存条目，合计 290,206,233 字节。命中读取平均 76 毫秒，有一次读取错误回退，构建成功。这些数据也计入与仓库 8 GiB 缓存预算的权衡。Windows 的 rustc crate 内查询状态保留在专用机器的磁盘上。[远程读写统计](https://github.com/Open-Less/openless/actions/runs/47147345708/job/144401901469)

若要把依赖变更也纳入 30 秒，现有编译单元边界仍需改变。启用 rustc 查询缓存后，Windows 在该样本中仍用 403.7 秒完成 Cargo 主调用，至少需要再缩短 13.5 倍才有机会进入单项预算。可检验的架构方向是将易变业务实现从大型宿主库分离，为宿主建立稳定接口，并直接比较接口不变、接口变化、工具链升级三组构建。引入独立链接模块还会改变装载方式、二进制大小及 Apple 包签名，必须在真实宿主上重新验收。本轮未对这种产品级模块拆分给出加速数字。

## 公开发布与复测

发布验收的计时结果须带源码 SHA、全部公开读回的文件数、14 份更新清单和 `commit_to_verified_seconds`。本轮有真实客户端对现网成品的传输数据，也有新提交的原生编译数据。仓库及向该仓库开放的组织级配置中未提供 iOS 分发身份、两份 provisioning profile 或此次 Linux 设备验收标签，因此尚无本轮新版本的生产发布计时。此前线上 Beta 清单返回 `Cache-Control: public, max-age=60`，更新后的写入策略要求每次重新验证，实际 CDN 是否遵守由匿名读回判定。

签名记录按交付物解读。Windows 样本验的是安装包的更新签名、EXE/PDB 配对和 TSF 安装。macOS 样本采用 ad-hoc 代码签名，具有更新密钥的样本另验 tar 包签名。Android 样本同时核对 APK 签名和更新签名。完整发布入口可验证 iOS 设备签名及 HarmonyOS 分发 HAP，并给含 Linux DEB、RPM 的整份 SHA-256 清单签名。本轮没有 Windows Authenticode、Apple 公证或签名 IPA 真机安装的成功样本。

完整 Beta 可由管理员在 `release.yml` 选择 `publish_beta=true`，或由受保护源码的 Beta 标签触发，仓库变量 `OPENLESS_AUTO_PUBLISH_BETA=true` 用于启用标签入口。该模式从本次标签构建所有目标，要求已有的 Linux 设备验收标签。iOS 使用发行 P12、可选 P12 口令、App 和键盘的分发描述文件，分别对应 `IOS_DISTRIBUTION_P12_BASE64`、`IOS_DISTRIBUTION_P12_PASSWORD`、`IOS_APP_PROFILE_BASE64` 和 `IOS_KEYBOARD_PROFILE_BASE64`。直装 IPA 要求两个描述文件允许同一设备。鸿蒙使用 release 凭据制作 HAP。发布者验签并比较 GitHub 草稿中每个附件的实际服务端摘要，写入 OSS 版本目录后公开 prerelease，再更新滚动清单。定时对账可以恢复已公开版本的镜像。

`OPENLESS_WINDOWS_BETA_RUNNER`、`OPENLESS_MACOS_BETA_RUNNER`、`OPENLESS_IOS_BETA_RUNNER` 可分别选择已注册的专用发布 runner 标签。桌面 Mac 池用 ARM64 原生或交叉编译，iOS 池需要对应的 Xcode 和设备 SDK。`OPENLESS_BETA_TOOLCHAIN_ID` 标识自托管工具链镜像，更换镜像时更新。独占可信 runner 上只跨提交保留 Cargo 中间目录，安装包在当次 checkout 输出。未配置这些标签时使用仓库已有的托管 runner。本次测量没有部署专属硬件。

托管 Windows 校验作业在独立中间目录下重建丢失的最终库，Cargo 重编单元为零，重新得到的文件摘要一致。Ubuntu 的远程编译配置已经从正常打包入口实际走通 DEB 和 RPM 安装验收。Android 则从 Actions 下载本次单次编译的 x86_64 签名 APK，在 API 35 设备镜像上安装，并用桌面图标相同的 MAIN/LAUNCHER intent 打开界面，读取已渲染的 WebView。[Windows 中间状态](https://github.com/Open-Less/openless/actions/runs/47150380271) · [Linux 包](https://github.com/Open-Less/openless/actions/runs/47150152076) · [Android 启动](https://github.com/Open-Less/openless/actions/runs/47152394418)

iOS 的静态 Core 和 Rust 许可证按发布树中的 crate、嵌入资源、固定的移动宿主及补丁、Xcode、SDK、编译器和环境建键。父提交的设备库编译用时 8 分 57 秒。只改 Windows 的子提交在另一台 macOS worker 命中同一个键，恢复 30,819,166 字节，继续编译 Swift、打包和检查 IPA。部署目标检查和最终产品验收仍读取本次构建所得文件。[两台机器的 iOS 设备构建](https://github.com/Open-Less/openless/actions/runs/47157011265)

独立客户端可在已暂存产品源码改动的工作区使用 `python3 scripts/cicd/lib/release/public-beta.py measure -m '<提交说明>' -- <提交投递和推送发布标签的命令>`。程序启动单调时钟后创建带随机观测标识的新 Git 提交，将 `OPENLESS_RELEASE_SHA` 和 `OPENLESS_RELEASE_TAG` 交给投递命令，随后核对公开标签 SHA、发行清单签名、两个入口的完整文件和原始滚动 URL。它也检查客户端使用的 GitHub Release 列表，以及 Linux 在 CDN 清单返回 404 后实际读取的 Atom feed，要求用户能发现同一版本。全部验证且耗时在 30 秒内返回 0，超过 30 秒返回 2，失败返回 1。对已经发布的版本使用 `observe <完整提交 SHA>` 只做公开读回。`python3 scripts/cicd/lib/cargo-timings.py <cargo-timing.html>` 可从 CI 原始文件复算编译链。
