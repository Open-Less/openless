# IME 第九批：Android / 鸿蒙后端执行器契约对齐

**仅 Android / 鸿蒙，不涉及 iOS。后端优先，不新增 UI、不暴露新的前端入口、默认关闭。**

前置：[Core 事务契约](ime-transaction-contract.md)、[第四批串行 Actor](ime-core-phase-four.md)、[第八批灰度桥接](ime-core-phase-eight-host-adapters.md)。

## 1. 本批范围与安全前提

本批新增可注入、可测试的两端**后端执行器与原生输入客户端抽象适配**：

| 能力 | Android Kotlin | 鸿蒙 ArkTS / native-port contract |
| --- | --- | --- |
| 单次写入执行器 | `ImeBackendExecutor.kt` | `ImeBackendExecutor.ts` |
| 系统输入 API 适配 | `ImeInputConnectionAdapter.kt` / `ImeInputConnectionApi` | `ImeInputSessionAdapter.ts` / `InputSessionApi` |
| 音频与结果转交 | `ImeBackendAsrRelay.kt` | `ImeBackendAsrRelay.ts` |
| 当前策略门禁 | `ImeBackendSignals` / `ImeBackendOptions` | 同名 Signals / BackendOptions |
| 默认为关闭 | constructor enabled=false | constructor enabled=false |
| 前端 / N-API 写入导出 | **没有** | **没有** |

这些适配器不被当前 factory 或旧服务实例化。第七/八批 native Registry 仍用 PreviewExecutor，**没有替换真实系统写入执行器**。本批不宣称已连接 Android 设备 InputConnection 或鸿蒙设备 inputSession，也没有把 Core 的不可 Clone HostWrite 序列化为 UI 命令。

后续 native owner 必须从**真实 Core HostWrite / AsrAttempt**生成后端私有 DTO，放到原生编辑执行域；不能从普通前端 JSON / `WriteDispatched` 事件重建授权。本批的 DTO 是契约测试 / 私有适配边界，不是已完成的 Rust→Kotlin / N-API 写入 grant 通道。

`PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 和既有 IME 主路径未修改；没有用户开关或界面变化。Android staging 只把新后端类纳入编译，不调用它们；N-API 不增加 commitText / write / composing 等方法。

## 2. 与 Core 一致的写入语义

### 私有 grant / 状态

- scope：session + editor_generation + context_revision，身份均为规范十进制字符串；不经过 JS Number。
- token：session + transaction + attempt；同 attempt 只执行一次。
- expected：绑定的 native editor identity、document revision、scalar selection、field、是否 composing、是否 verified。
- text：Core 锁定的候选文本（非空、至多4096 scalar）。consumeEnd 只描述本地 buffer 前缀，不描述文档删除长度。
- offset 为 scalar，u32 范围；系统 UTF-16 转换须由捕获客户端的实现按**同一文档版本**完成，不能把 scalar 直接当作 InputConnection / ArkTS string.length。

### 两端执行流程

```text
default disabled → Disabled（0 native edits）
execute(trusted grant)
  → single-flight CAS / running gate
  → validate shape + bounded replay ledger
  → expected scope / editor / revision / selection / field / composing / verified check
  → beginBatchEdit
  → recheck current state + deadline
  → one guarded commitText / native equivalent
  → independent complete-write evidence
  → endBatchEdit（finally）
  → emit Applied / NotApplied / OutcomeUnknown to trusted native ack owner
```

- Kotlin 使用 AtomicBoolean 防止同实例重入；鸿蒙 async executor 在首个 await 前设置 running，跨 Promise 悬挂期间同样拒绝重入。
- replay ledger 最多4096 token，不自动淘汰；达到上限返回 Limit，等待 owner 排空并换新会话，而不是清表后重放旧写入。
- 不同 editor / generation / revision、选区或字段变化，在派发前已可证明未写入时返回 NotApplied；Uncertain / composing region 拒绝修改，交由 Core 原有 Preview / 刷新协议处理。
- `stillAuthorized` 在实际 mutation 前最后核验 scope / deadline；API adapter 还须重验捕获连接的 identity / revision / selection。一个旧的 inspect 快照不能当成最终校验。
- Kotlin adapter 在同一 editor thread 紧接 final check 调用 InputConnection 抽象；鸿蒙 `commitGuarded` 是 native adapter 必须实现的**最终比较＋派发**操作。不能在 JS 上检查一次，再异步无条件 insertText 冒充原子操作。
- native 收到执行结果后，只有 Applied / NotApplied / OutcomeUnknown 可映射到 Core ack；Busy / Duplicate / Disabled / Limit / InvalidGrant 是本地拒绝，不得伪造成第二次 Core 确认。

### 布尔返回值不是成功证明

Android `ImeInputConnectionApi.commitText` 的 true / false 与鸿蒙 guarded native equivalent 的 returned_true / returned_false 都不足以单独确认结果：

| 原生证据 | 两端结果 |
| --- | --- |
| final guard blocked，保证0修改 | NotApplied |
| 返回 true **且** `confirmedApplied` 证明完整选区替换 | Applied |
| 返回 true 但无完整确认 | OutcomeUnknown |
| 返回 false（不能证明0修改） | OutcomeUnknown |
| 调用开始后抛异常 / 超时 / 部分修改 | OutcomeUnknown |
| mutation 后 endBatchEdit 失败 / 异常 | OutcomeUnknown |

`confirmedApplied` 必须是独立读回 / 完整系统回执，不能只是复述 commitText 的布尔值。两端都有对称的四组合测试（native bool × confirmed evidence），只有 true+confirmed 才 Applied。

## 3. composing / 删除 / 回滚边界

这里必须遵守前六批的安全红线，而不是为“接口齐全”改变事务含义：

| 操作 | Android | 鸿蒙 | 授权范围 |
| --- | --- | --- | --- |
| beginBatchEdit / endBatchEdit | API abstraction 支持 | API abstraction 提供等价方法 | 有界编辑操作分组，**不是数据库事务或回滚** |
| commitText / 选区替换 | 捕获 InputConnection 的 guarded commit | 捕获 inputSession 的 commitGuarded | 精确替换完整已验证选区，1次尝试 |
| 本地 composition 候选替换 | 支持 | 支持 | 文本写入后只由 Core Applied 消费本地前缀，后缀留本地 |
| 系统 composing region | 拒绝 | 拒绝 | 当前 Core 没有 OS composing-range 授权 |
| setComposingText | API 方法存在但 executor **不调用** | 等价接口存在但 executor **不调用** | 需要未来独立 composing 契约，不可把本地 buffer 偷写进文档 |
| deleteSurroundingText | API 方法存在但 executor **不调用** | 等价接口存在但 executor **不调用** | 当前候选 text 禁空、consumeEnd 不是文档删除范围；删除/回删事件应重新采集 selection / composition 并 refresh |
| 部分失败“回滚” | 不补写、不反向删除 | 相同 | OutcomeUnknown + native stop/drain/readback；不能安全撤回已被宿主接受的部分修改 |
| 焦点切换中止 | 写前 final guard NotApplied | 相同 | 已进入系统的调用不可撤回，保持 Core barrier，不写新框、不重试 |

如果 inputSession 实际替换需要“删除选区＋插入文本”，这两个系统步骤属于**同一个 grant 尝试**；部分成功只能 Unknown。不能在失败后再插原文当作回滚，更不能把本地 `consumeEnd` 用作 deleteSurroundingText 的长度。

测试明确断言所有故障序列没有调用 setComposingText / deleteSurroundingText 来补偿，实际修改次数≤1。所谓回滚能力在本批指**写前安全撤销**，不是对已发生系统修改承诺不可能的原子回滚。

## 4. deadline、恢复与执行域

- execute 接收注入式、非阻塞的 monotonic deadline probe；写前已过期且无派发可 NotApplied；写后过期一律保守 Unknown。
- Kotlin执行方法只能由原生 editor execution domain 调用；不能在 Actor 状态锁下或 UI 线程同步等待 OS / 网络。鸿蒙 Promise 同样不占用 Actor 锁，running gate 覆盖整个尝试。
- begin 后再次验证，commit adapter 再验证；finally 保证已尝试开启的 batch 会尝试 end。close 失败不会触发额外写入。
- Unknown token 存为本地屏障，拒绝后续写入；`reconcile(token)` 只有 exact token + `recoveryReady(token)`（外部已停止/排空/读回/用户确认）才清除屏障，同时清空 scope binding。
- 本地 reconcile 不等于 Core reconcile。native owner 必须同时履行 Core `reconcile_unknown`，取得新 editor_generation 后重新 bind，禁止重新标记旧 grant。
- ledger 不随 reconcile 清空，旧 token 仍然 Duplicate；recoveryReady 不等待 worker，不 join任务。失败/异常保留屏障。

## 5. ASR 音频 / 回调与功能开关对齐

### 完整音频 grant relay

两端 `ImeBackendAsrRelay` 具有相同状态规则：
- 仅接收 trusted Core sealed AsrAttempt 的完整 mono i16 PCM（Kotlin ShortArray / 鸿蒙 Int16Array），sample rate 8000..48000，最多该rate的60秒；不截头、不做环形尾段替换。
- 只有 gate 当前允许的 cloud_asr / local_asr 才 enqueue；一次只存在一个 active attempt，最多4096条已消费attempt，重复不能重跑。
- port.enqueue 只能入队并立即返回；worker必须在真正交出音频前调用 stillAuthorized，避免排队期间切入密码框后上传。
- callback携带 recording / attempt / backend / scope；完成前再次校验当前状态与gate。重复、旧代际、手动编辑后的结果直接丢弃并取消；不会调用 document commit。
- null结果表示失败，转回Core决定是否使用同一完整缓冲回退到Local attempt2；relay不自行补发音频、不拼接转写、不重试宿主写入。
- final text最多4096scalar；超限取消，不截断上屏。
- 音频缓冲的独占所有权交给外部port；调用者在enqueue后不得修改buffer，worker释放/清理副本。relay不会因取消就擦掉仍被native worker使用的PCM。

### 当前 scope + 字段 + opts

`ImeBackendSignals` 关闭时所有授权=false。绑定由可信native owner根据Core状态更新，不由UI JSON改写。

| operation | Normal | Password / Unknown |
| --- | --- | --- |
| learning / stats | 仅 learning=true | 始终拒绝 |
| rejection | learning && rejection | 始终拒绝 |
| rerank / external scorer | rerank=true | 始终拒绝 |
| cloud_asr | cloudConsent=true | 始终拒绝，即使consent=true |
| local_asr | localSpeech=true | 仅 localSpeech && sensitiveLocal显式opt-in |

scope不匹配或hostBusy（Core PendingCommit/HostWrite/Retryable/OutcomeUnknown）时所有新任务/读取拒绝。stat/read/learn/scorer回调须在授权后执行，不能先读个人数据再过滤。关闭learning同时关闭stats和rejection，但不暗中删除历史数据；显式清除仍沿用Core的删除/撤销命令。

这些门禁不取代Core二次校验。两端没有新增真实云连接，也没有把开关暴露到前端。

## 6. 共享故障夹具与验证

`scripts/fixtures/ime-backend-parity.tsv` 是两端直接读取的**同一份20场景**，逐项断言相同结果：

- 正常选区上屏 / 本地composition前缀上屏；
- 活动system composing拒绝；
- 部分写入 / 写后异常 / end失败 / end异常 → Unknown；
- 写前超时 / 焦点已变 / begin期间切框 / final commit前scope失效 / native final guard切框 → NotApplied；
- batch失败 / 已证明NotApplied / 未验证目标 / 非editor线程 / read异常 / 隐私字段变化 → NotApplied。

另有对称单测：默认关闭、非法grant、同实例并发拒绝、replay拒绝、Unknown屏障/恢复、两个native bool与独立证据组合、隐私关闭学习/统计、敏感字段零云授权、完整PCM两次转交、重复/迟到ASR callback丢弃。

测试使用明确latch/Promise gate，不使用sleep猜测竞态。Kotlin latch timeout只是测试故障时有界失败；不是业务超时实现。

执行：

```bash
# 使用第八批相同的缓存编译器环境变量
KOTLIN_LIB_DIR=/path/to/kotlin-or-gradle/lib \
JUNIT_JAR=/path/to/junit-4.13.2.jar HAMCREST_JAR=/path/to/hamcrest-core.jar \
TSC=/path/to/tsc bash scripts/test-ime-actor-adapters.sh

cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
# worktree根目录
rustfmt --edition 2021 --check openless-all/app/crates/openless-core/src/ime_actor_registry.rs openless-all/app/crates/openless-core/src/ime_host_bridge.rs openless-all/android/rust/src/ime_actor.rs openless-all/harmony/rust/src/ime_actor.rs
git diff --check
```

端侧总计Kotlin JUnit **12项**（保留第八批7项，新增后端5项，其中20条共享fault在一个测试内逐项执行）；TS strict / ArkTS facade语法检查、Node控制器、20条对称故障、绑定契约与C++ N-API测试同跑。没有新增N-API写入导出，不改变原有3个灰度actor方法。

本轮完整验证结果：Core **2236 通过、0 失败、12 忽略**；鸿蒙 Rust **8 通过**；Android Rust **140 通过**；Kotlin JUnit **12 项通过**；绑定契约 **4 项通过**；TS strict、ArkTS controller、双端20场景一致性、mock N-API C++（`-Werror`）均通过。`rustfmt --check` 与 `git diff --check` 通过。Core/鸿蒙零警告；Android Rust 有既有 Linux host 音频/捕获模块警告，Kotlin 工具链有 JDK Unsafe 弃用提示，本批后端源文件没有编译警告。

第十批 [高级后端](ime-core-phase-ten-advanced-backend.md) 已在该私有契约上扩展明确的 `kind=undo` 区间授权和高级功能隐私门禁；旧 commit 字段与默认关闭行为不变。Undo 不是本批禁止的失败后自动补偿，而是仅对原始 Applied 完整证据授权的全新用户编辑事务。

## 7. 不能省略的后续真机门禁

本批对齐的是**后端抽象能力、证据映射和失败语义**，不是宣布真实InputConnection/inputSession已连接或生产可用。

- 没有UI、没有UI入口、没有激活旧服务；native Registry仍默认PreviewExecutor。
- 真实Rust HostWrite → native-only后端grant、native scope latch与Core ack owner的跨语言连接仍需后续独立接线审查；不能从前端事件重建这些DTO。
- `InputSessionApi.commitGuarded` 的真正原生实现必须在编辑执行域持有正确客户端身份并最终复核；不能把JS回调通过N-API worker跨线程直接调用，也不能用Promise完成代替原子guard。
- Readback、document revision、UTF-16/scalar映射、native恢复门闩仍需平台SDK及真机证明；本地测试是JVM/TypeScript/Fake API与mock N-API，不是完整APK/HAP构建。
- 已有Android Linux host音频/捕获unused/dead-code警告与Kotlin编译器Unsafe弃用警告不由本批引入；新增后端源文件/测试没有源代码编译警告。
- 启用真实写入前必须保证唯一Core仲裁路径并关闭旧自动粘贴/输入兜底，不能把“能力对齐”解释为允许绕过Core。严格不涉及iOS。
