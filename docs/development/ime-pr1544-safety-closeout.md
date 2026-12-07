# PR #1544 安全收尾与明确未交付范围

审计输入：独立只读报告 `pr1544-full-audit-v1`（HEAD `eb47f40f`）。本次只关闭
P1-1～P1-7，不将竞品调研、全部产品能力或设备验收宣布为完成。实验开关继续默认关闭。

## 安全出口

| ID | 修复契约 | 行为回归 |
| --- | --- | --- |
| P1-1 | Android 全文必须包含原始 Spanned 证据；不能将 String 包装成 span 来证明无 composing | `ImeLiveInputConnectionTest.strippedComposingEvidenceAndRichEntitiesAreNeverAdmitted`：宿主确有 composing 而提取剥离 styles 时拒绝 |
| P1-2 | 鸿蒙语音结果在排队前消费一次性交付权；写入回执不是成功证据；完整独立读回与光标匹配才能确认，800ms 后不明隔离，不能重开 review | `test-ime-privacy-bypasses.cjs`：实际已写入但 Promise 永不返回、独立读回缺失、重复点击与取消后再确认 |
| P1-3 | Android 普通文本、已知字段、no-personalized-learning 统一保守准入；异步草稿/最终 provider/确认重新检查；鸿蒙开始、排队 PCM 发送、最终处理、写入均检查，安全模式变化撤销 voice owner | `ImePrivacyBypassTest`、`ImeSpeechDraftTest.privateFieldChangeRevokesFinalProviderAdmission`、`test-voice-privacy.cjs`、`test-ime-privacy-bypasses.cjs` |
| P1-4 | Android 旧 listener 在读取 payload 前拒绝私密/未知字段、敏感来源和实验 actor 开启/隔离；payload 自身再校验来源；两端显式建议尊重敏感标记 | `ImePrivacyBypassTest.oldListenerRejectsPrivateUnknownSensitiveSourcesWithActorOnAndOff` |
| P1-5 | HarmonyApi 同步/异步 Web bridge 都拒绝 remote_microphone；原生专用入口保留 | `test-ime-privacy-bypasses.cjs`：status/stop/unbind/pcm/connect 全部不能到达 native |
| P1-6 | 活跃重连先取消旧 UUID/连接并提升 epoch，再以保留的内存配对重新认证；不发送 stop，不自动开始新录音 | `RemoteMicrophoneActivityTest.reconnectCancelsActiveRecordingWithoutFinalizingOrRestarting`；Core 真实 TLS `explicit_reconnect_of_live_socket_cancels_without_finalize` |
| P1-7 | Android 对提及、嵌入对象、未知 span 保守拒绝事务接管，不发普通文本替换授权；只豁免系统选区 marker 与精确类型的单行显示变换 marker | `ImeLiveInputConnectionTest.strippedComposingEvidenceAndRichEntitiesAreNeverAdmitted`：Annotation 提及与 ReplacementSpan |

新增鸿蒙行为测试由 `scripts/test-ime-live-integration.sh` 接入。测试执行生产 Kotlin/
ArkTS/Rust；OS/provider fixtures 不等同实体设备验收。无法证明纯文本的 Android 富文本
宿主降级不接管，而非以“Undo 不保富文本”为覆盖授权。

## 合并

合入 `origin/beta` `a57d6475`；五份冲突 lockfile 合并保留 `rusqlite` 与 `rustls`。
Linux TLS accept 冲突保留上游连接总额/每 IP 配额、受限握手及 JoinSet 关闭治理，同时保留
原生 PAKE 所需的 TLS exporter 绑定。没有采用整文件 ours/theirs 丢弃另一方功能。

新鲜生产 cdylib 的真实 JNI/C ABI 验证还发现：上游 FileSystemPort 隔离后，独立 IME
入口可早于通用 backend init，不能依赖测试的 `test-filesystem` feature。双端 actor
入口现在幂等安装真实 host filesystem；未以开启生产测试 feature 绕过。真实 JNI 的
资源加载/输入事务与 C ABI 跑在非测试 cdylib 上，覆盖这一合并接线回归。

## 本地验证口径

日志根目录：`/data-win/openless-cache/agent/scratch/pr1544-p1-closeout/`。保留外层
`CARGO_TARGET_DIR` 与 `RUSTC_WRAPPER=sccache`，不替换 target 缓存，不推 origin。

- 严格 lint 对齐 CI：Core 与鸿蒙 host `cargo clippy --all-targets --locked -- -D warnings`，无 `-A` 放宽。
- Android Rust 全量测试与生产 JNI cdylib、鸿蒙 Rust 全量测试与生产 C ABI cdylib 分别执行。
- 标准 Robolectric 与真实 JNI runner 分离；54 个 JNI 专用 skip 由新鲜 host 库独立执行，不把 skip 计通过。
- 鸿蒙使用独立外部 SDK 副本，compatible `6.1.0(23)` / compile `26.0.1`；复制生产 `.ets/.ts`，只移除验证副本 externalNativeOptions，与 Rust host build 分开。不冒充完整 OHOS 发布包或设备验收。
- 补充探索的 **Linux-host Android crate 全量 clippy** 未清零：存在 Android-only helper 在非 Android lib 中的 dead-code/unused，以及既有风格 lint（`android-clippy.log`）。本次没有用 suppress 掩盖，也不把它写成 Android strict-clippy 通过；CI Core/鸿蒙严格门禁与 Android Rust 测试/build 的结果分别列明。
- Core 并行复验曾遇新增上游 SQLite recovery lease 用例瞬态失败（`cannot recover a live database`）；保留失败日志；最终常规并行全量及 `--test-threads=1` 全量均通过（`core-delivery.log`、`core-verified.log`），不是仅重跑一个失败用例。

### 最终验证结果

| 验证 | 结果 / 日志 |
| --- | --- |
| Core 全量 | **2,446 通过、0 失败、14 ignored**（顶层 test summaries，不重复累计子进程用例）；`core-delivery.log` / `core-verified.log`，并行与单线程全量均通过。新增真实 TLS 活跃重连取消用例通过。ignored 不计通过，外部 JNI/C ABI fixture 单独执行 |
| Core / 鸿蒙严格 clippy | **通过**；`clippy-final.log`；all-targets、`-D warnings` |
| Android Rust | **145 通过**（142 单元 + 3 集成），生产 JNI build 通过；`android-rust-final.log` / `android-build-final.log` |
| 鸿蒙 Rust | **12/12**，生产 C ABI build 通过；`harmony-rust-final.log` / `harmony-build-final.log` |
| 真实 JNI / C ABI | **通过**；`live.log`：54 Kotlin JNI 用例、生产鸿蒙端口与新负面测试、TS/C ABI 协调器；远程真实 TLS/JNI/C ABI：8 PCM frames、2 显式 stop、3 cancel（含活跃重连）、0 残留连接 |
| 真实 Rime / 模型 / JNI | **通过**；`upstreams-native.log`：7 双拼、五笔86/98、Emoji、Core 事务、真实万象读取以及无模型回退，不是 mock JNI |
| 事务适配器 / speech preedit | **通过**；`adapters.log` / `speech-preedit.log` |
| Android Gradle / Robolectric | **542 项：488 通过、54 JNI 专用 skip、0 失败**；`:app:testDebugUnitTest :app:compileDebugKotlin --offline`，`gradle-delivery.log`；54 skip 由真实 JNI runner 补齐 |
| 鸿蒙 API 23 兼容 | **通过**；`arkts-delivery-final.log`；36 个生产 `.ets/.ts` 与 SDK 副本逐字节一致；保留既有 deprecated/syscap 告警 |
| 前端 / contracts | **通过**；`frontend-verified.log`：127 个 runner entries，含 `harmony-editor-compat.test.mjs`；`contracts-delivery.log`、`privacy-delivery.log`、`voice-privacy-delivery.log` |
| Linux 合并接线编译 | **通过**；`linux-merge.log`，`cargo check -p openless-linux-host --no-default-features --locked`，覆盖冲突处 TLS 服务组合 |
| 格式 / 禁改 | 修改 Rust 文件 rustfmt、`git diff --check` 通过；相对 `origin/beta`，iOS 与三个鸿蒙禁改文件零差异 |

## 正式 backlog（全部为未交付/有限能力，非本次验收项）

- **P2-1** 分段选词、消费范围与消除逐候选 replay。
- **P2-2** 真正英文上下文预测；当前 unigram 回退不等价。
- **P2-3** 空间打分产品消费、可信 prior、真实误触评测。
- **P2-4** T9 分段显示、边界锁定与编辑。
- **P2-5** 完整多字/叠写手写及停笔识别速度设置；当前有限模板。
- **P2-6** 五笔拼音混输；86/98 不等于混输。
- **P2-7** HostCapabilities/Quirks、系统压制静音分类及录音触摸配对故障矩阵。
- **P2-8** OTP/支付 hint/privateImeOptions 提升保护、跨端字段语义统一；本次保守字段门禁不冒充专项完成。
- **P2-9** 回点重选、纯文本局部改词。
- **P2-10** 双端常用语导入导出、Kaomoji 收藏、完整贴纸/图片剪贴板。
- **P2-11** 学习/符号频率/拒绝记忆跨会话持久化与同步；当前 session-only。
- **P2-12** 联系人自动增量、后台更新、多设备远程凭据仓库与管理。
- **P2-13** 真实语料 A/B、实体设备性能/宿主兼容矩阵、跨机器 LAN 实际编辑器交付。
- **P2-14** 全复用层 Rime 产物清单摘要、解包/stage-cache 完整性、资产版本迁移、可选模型及许可缺失拒绝；下载 SHA 固定不等于所有缓存完整性已闭环。

扩大灰度前仍须 Android/鸿蒙实体设备、真实宿主、付费 provider 与跨机器 LAN 交付验收。
iOS 与 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 继续禁改。
