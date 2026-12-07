# PR #1544 第二轮盲审收尾

审计输入：第二轮独立只读报告（审查 HEAD `d9db3144`），0 P0 / 3 P1 / 2 P2。
本次仅修复这五项，不将此前产品 backlog、设备兼容性或签名发布宣布为完成。

## 修复边界

| 项目 | 生产契约 | 故障注入 |
| --- | --- | --- |
| P1-1 Android 语音确认 | 删除确认入口的裸 `commitImeText`；`confirmOnce` 消费本地一次性确认权，重新读取原始文档/光标/span，并经已有 Core lease 的新 plan / 独立读回 / ack。Core lease 不重复 acquire。失败后若已触碰宿主则隔离，legacy 迟到语音也不能越过隔离。拒绝的租约仅预览或使用单独标注的复制按钮；确认按钮失效时不会把同一次点击悄悄变成复制。 | `AndroidSpeechPreeditTest`：第三方 composing、剥离 styles、锚点变化、false-after-write、throw-after-write、错误读回、单次确认与禁止重复 acquire；`ImePrivacyBypassTest`：服务确认零编辑器写入、另行显式复制、Unknown 后迟到 legacy 写入拒绝。 |
| P1-2 鸿蒙语义证据 | `EditorSemanticEvidence` 显式绑定 editor、完整文档、选区、纯文本证明、composing 状态和语义 revision；任一缺失/不匹配则拒绝。语义 revision 参与文档版本，不能把相同字符串当成相同语义。 | 生产 `HarmonyImeLivePort` 测试覆盖无 provider、缺证据、实体/富文本、composing、过期文档、空 revision，以及 claim 后能力撤销时零写入。 |
| P1-3 鸿蒙生命周期 | `ImeWriterOwner` 属于 session，而非 renderer。retire 在关闭前同步建立屏障，覆盖全部旧 actor 在途任务，等待 `closeAndWait` 后才释放 decoder 和关闭屏障；旧结果 Unknown 直接隔离 owner，先于任何 native state/ack/render。hide/show、toggle 或旧 writer 未排空时的新 attach 均不能准入新 actor/legacy writer；排队的 legacy 操作执行时也重新检查。 | 生产 session 的 hide/show + drain/Unknown/new-attach 测试；真实 C ABI/controller 的写出后 close、renderer 丢弃、state 回执失败、ack 回执失败；均保留宿主级 Unknown，零重复写入。 |
| P2-4 初始化 | C `openless_init` 与 AI/翻译 lazy init 都进入 `initialize_backend` 的 `BACKEND_INIT` 互斥，在锁内二次检查 `HOST`，构造/启动/发布只有一个初始化者。既有 `VOICE_CONTROL` 不再被误当作全入口初始化锁。 | 独立子进程中 8 线程同时走真实 C init 与 lazy 初始化路径，计数实际构造次数为 1。 |
| P2-5 源码缓存 | 复用目录前，从已验证 SHA-256 的压缩包重新计算完整文件集合及每个文件摘要，拒绝新增/修改/缺失文件与链接/特殊文件；不信任缓存目录自带清单。安全解包路径与成员类型检查适用于所有 Python 版本。Boost/Rime/Octagram 的可信兼容补丁只作用于重新生成的 build-local 副本，不污染共享 archive-bound 源码。真实 upstream runner 同样使用私有补丁副本。 | 4 个生产 fetcher 测试覆盖修改、删除、注入文件、symlink、坏 archive SHA、目录穿越、恶意链接、完整目录复用，以及补丁幂等且不修改已验证缓存。 |

**有意的 fail-closed 降级：** API 23 `InputClient` 没有可用的富文本/实体/composing
证明接口，因此生产宿主没有安装 semantic evidence provider。当前拒绝这些 live 事务替换，
不以 bundle 白名单、普通字段类型或纯字符串读回伪造证明。语音确认同样在缺少证据时保留
预览、零写入。测试中的完整证据 provider 是明确的编辑器 fixture，不代表 API 23 已有该能力。

## 验证与口径

日志目录：`/data-win/openless-cache/agent/scratch/pr1544-r2-fixes/`。
沿用外层 `CARGO_TARGET_DIR`（SSD 临时目录）及 `RUSTC_WRAPPER=sccache`，没有重定向
Cargo target。Core/Harmony 用 `openless-all/app/Cargo.toml` workspace，Android 用
`openless-all/android/rust/Cargo.toml`；全部 Rust 命令带 `--locked`。

| 验证 | 结果 / 日志 |
| --- | --- |
| Core 全量 | 2,446 通过、0 失败、14 ignored；`core-delivery.log` / `core-serial.log`，默认并行与单线程全量均通过，不重复累计嵌套子进程测试。 |
| Core + 鸿蒙严格 clippy | `--all-targets -- -D warnings` 通过，无 lint suppress；`clippy.log`。 |
| Android Rust / 生产 JNI 库 | 145 通过（142 单元 + 3 集成），生产 build 通过；`android-rust.log` / `android-build.log`。Linux host 构建仍有既有 Android-only helper 等 warning，不冒充 Android 全 crate strict clippy。 |
| 鸿蒙 Rust / 生产 C ABI 库 | 13 通过，生产 build 通过；`harmony-rust.log` / `harmony-build.log`。嵌套 init-race 子进程不重复计数。 |
| 真实 JNI / C ABI | 54 Kotlin JNI 测试，以及 TS/生产端口/C ABI、真实远程 TLS/JNI/C ABI、迟到 Unknown 故障注入通过；`live-final.log`。库摘要见 `native-libraries.sha256`，使用本次新编译的生产库。 |
| Android Gradle / Robolectric | 546 项：492 通过、54 JNI 专用 skip、0 失败；`:app:testDebugUnitTest :app:compileDebugKotlin --offline`，`gradle-verified.log`。54 skip 由上述真实 JNI runner 单独执行，不计入普通 Gradle 通过数。最终两个变更 Kotlin 生产文件与 Gradle generated sources 逐字节一致。 |
| 鸿蒙 API 23 兼容编译 | 通过；`arkts-final.log`。外部 SDK 验证副本，compatible `6.1.0(23)` / compile `26.0.1`；17 个 imeactor / InputSession 生产源逐字节一致。仅验证副本移除 externalNativeOptions，与 Rust host build 分开；保留既有 deprecated/syscap 告警，不冒充设备验收或签名发布包。 |
| 真实 Rime / 模型 / JNI | 通过；`upstreams-native.log`。验证完整 pinned Octagram 源码后仅补丁私有副本；真实模型及无模型回退、7 双拼、五笔 86/98、Core C ABI 与生产 Rime/Core JNI 均通过。 |
| adapters / speech preedit | 通过；`adapters.log` / `speech-preedit.log`，包含 10 个鸿蒙 speech preedit 故障用例。 |
| 源码缓存完整性 | 4 个故障注入测试通过；`rime-integrity.log`，并接入 `test-ime-live-integration.sh`。 |
| 前端 / contracts | 127 个 frontend runner entries 全部通过；`frontend.log`；`contracts-final.log`、`editor-compat.log`、`privacy.log`、`native-port.log` 通过。 |
| 格式 / 禁改 | Rustfmt、`git diff --check` 通过；相对 `origin/beta`，iOS 及 `PanelLayout.ets` / `SymbolGesture.ets` 无差异；受跟踪树无 `KeyHoldGesture.ets`，没有将其表述为已读过的现存文件。 |

首次 Core 默认并行全量出现既有 SQLite recovery lease 瞬态失败
`cannot recover a live database`，失败日志保留在 `core.log`；随后完整默认并行与单线程复验均通过，
不是仅重跑失败用例，也没有修改/跳过该测试或放宽生产恢复门禁。

本次关闭的是已解包**源码树**复用完整性，不把此前 backlog 中所有 stage-cache、发布产物
清单、模型版本迁移或实体设备兼容测试一并宣称完成。仅推送 `fork` 的
`feat/ime-tx-foundation`，不推 `origin`。
