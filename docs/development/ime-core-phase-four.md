# IME 第四批：单写者桥接 Actor 与 Fake-Host 故障注入

**仅用于 Android JNI 与鸿蒙 N-API 的共享 Core，不涉及 iOS / 桌面。**

入口：`openless_core::ime_host_bridge::HostBridge<E: HostExecutor>`。
实现：`openless-all/app/crates/openless-core/src/ime_host_bridge.rs`。
故障套件：`openless-all/app/crates/openless-core/src/ime_host_bridge/tests.rs`。

本批是可序列化的 Rust 桥接契约、同步 actor reducer 与注入式唯一执行器，**不是已接线的 JNI / N-API 导出函数或真实 IME 服务**。不自建线程、锁、网络或异步运行时；两端仍需原生串行消息队列和执行器适配。

相关契约：[第一批事务](ime-transaction-contract.md)、[第二批混输 / ASR](ime-core-phase-two.md)、[第三批容错 / 学习](ime-core-phase-three.md)。

## 1. 唯一所有者与执行器

`HostBridge` 独占：
- 一个私有 Controller / ImeTransaction；
- 当前本地 composition、编辑器绑定与文档版本；
- 有界 CandidateRequest / PressLock 句柄表；
- 至多一个完整音频 ASR 录音及其 queued / dispatched attempt；
- 一个 LearningStore 与当前提交的学习语义；
- **一个不可替换、没有公开 mutable getter 的 HostExecutor**。

只有 `handle(Envelope)` / `handle_json(frame)` 是操作入口；不导出可变事务、学习库、锁、音频授权或另一个写入口。`&mut self` 是 Core 单写者边界：JNI / N-API 必须先把键盘、焦点、指针、候选回包、ASR 回包、ack 等全部投递到**同一 actor / 编辑器线程**。它不是一个可以从多个 FFI 线程无锁同时调用的全局对象。

执行器回调不得同步重入桥接；异步完成必须排队为下一条命令。原生适配器应按需保持线程亲和性，不能假定任意 JNI / ArkTS 回调线程都能操作系统输入客户端。

### 串行状态域不承载长任务

串行化范围仅为**状态变更与有界编辑事务**，不是把网络 / ASR / 模型加载串在 actor 或 UI 主线程上：

- `HostExecutor::enqueue_asr` 只能把一次性 grant 投递到**外部独立执行域**并立即返回；禁止在该方法中跑 ASR、联网、加载模型、重采样或等待任务完成。worker 不持有 Core 可变引用，不持有 actor 锁；结束后仅携带 recording / attempt / scope 票据排队回送 `asr_result`。
- 候选网络 / 模型计算同样在外部 worker 运行，回送原始候选 ticket，不能持锁等待响应或回包时补票。
- `cancel_asr` 是非阻塞取消信号，不能 join / await worker；`recovery_ready` 只能读已完成的 native latch，排空 / 读回本身在外部编辑执行域完成，不能在 actor 中等待。
- `inspect` / `bind_scope` 必须是有限状态快照 / scope 更新；实际写入若可能阻塞，应由 `write_once` 有界入队后返回 Pending，原生编辑执行域执行最终 scope / 身份 guard，再将结果带 token 回送。不能在状态锁下等待跨进程 OS 调用。
- JNI / N-API 对 UI 暴露异步投递与事件回送，不在 UI 主线程直接执行大型 JSON 解析 / 快照合并或等待外部任务。此 Core API 是供 actor 线程调用的同步 reducer，不是 UI 主线程同步 FFI 的建议。

Fake provider 使用独立待执行队列；测试可以任意推迟 worker 调度，同时继续处理手动输入、取消和焦点事件，且不使用 sleep 或真实网络。

## 2. Wire v1

命令外层：

```json
{
  "version": 1,
  "request": "1",
  "command": {
    "command": "enter_editor",
    "editor": "17",
    "field": "normal",
    "allow_learning": true,
    "target": "verified"
  }
}
```

响应包含 `version`、同一字符串 `request` 与 `events`，最后总有 `state`（含 scope、phase、可选 immutable candidate snapshot）。错误为 `rejected {code}`，不附正文。文本承载的命令 / 事件没有 Debug；**可序列化不等于可日志记录**，禁止把 JSON 作为 telemetry、trace 或崩溃附件。

### 身份、重放与预算

- 所有跨桥 u64 身份使用 `Id`：**规范十进制字符串**，拒绝 JSON Number、前导零、负数、加号及溢出。session / generation / context revision / candidate revision / candidate ID / opaque handle / write attempt 均如此。
- 学习 ID 为 `{replica: 十进制字符串, sequence: Id}`；replica 为非零 u128，不能经 JS Number 中转。
- offset 为 Unicode scalar 的 `u32`，不是 UTF-16 单位。Android / ArkTS 适配器负责与已验证文档版本一致的映射；不能为了转换坐标读取整个敏感文档。无法可靠映射时不派发写入。
- `request` 是 **actor-facing transport** 为所有生产者统一分配的严格递增序号，不是模型请求票据。每条到达命令都使用新的 transport 序号；候选回包仍携带其发起时的原始 ticket。重复 / 旧 transport 序号返回 Replay，绝不重新执行系统操作。
- request / handle 计数器不回绕；耗尽后停用会话，先排空旧操作再创建新 session，不重新编号旧写入。
- 输入 JSON 最大 **16 MiB**；composition / 单候选文本最多 **4096 scalar**，上下文每侧最多 **128 scalar**，候选快照最多 **32 项**。
- CandidateRequest 与 PressLock 各最多 **32 个**。句柄在同 session 内不重用；输入 / 切框 / 取消等上下文事件清空句柄表。
- 每个 PCM frame 最多 **48,000 mono i16 samples**；整段仍受第二批最多 60 秒的预算限制。JSON PCM 是确定性 / 初期桥接契约，未来可用独立版本的有界二进制 transport 优化，不改变 token 或完整音频语义。
- malformed / 超限 JSON、未知 wire version 会 fail-closed 撤销本地授权，保留 HostWrite / OutcomeUnknown 屏障。合法命令的重复 transport 包只拒绝重放，不重新模拟编辑器事件。

### 命令组

| 命令 | 行为 |
| --- | --- |
| enter_editor | 失效旧上下文、锁、候选请求及 ASR；设置策略与 native editor identity |
| refresh_context | 采集门禁后的有限上下文、完整本地 composition、selection、document_revision；即使失败也撤权 |
| input_text | 只追加本地输入，立即取消旧 ASR / 异步授权；没有有效 snapshot 时必须先 refresh |
| cancel | 取消本地输入；在途写入返回 Busy 但仍撤销本地消费授权，不能撤回 OS 调用 |
| reserve_candidates / publish_candidates | Core 统一票据；完整快照发布；生产者不得重标晚到结果 |
| publish_mixed | 通过 MixedInput builder 校验边界及受保护文本，生成转换候选 |
| touch_suggest | 显式拼音段、有界近邻搜索；原文始终为 Space / Enter 首选 |
| press / commit_press | 按下捕获不可变映射，提交时消费一次性 opaque press handle |
| lock_and_commit | 键盘等同次操作，从显示 revision 锁定 preferred 或指定 candidate，再仲裁写入 |
| ack_host_write | 只确认精确 session / transaction / attempt，拒绝重复或迟到的无效 ack |
| reconcile_unknown | exact token + 排空 / 读回或用户确认 evidence + native recovery latch；不重放 |
| begin_asr / push_audio / start_asr | 创建唯一录音、缓冲第一帧起的全部 PCM、封口后选择通道并产生 queued grant |
| dispatch_asr | 实际提交 provider 前再次复核当前 scope / native identity / field / consent，消费 queued grant |
| asr_result | `final_text=null` 为失败；云失败可产生 queued local attempt，必须单独 dispatch 才执行；Final 仅安装本地 raw |
| cancel_asr | 释放 Core 录音 / grant，同时通知执行器取消对应 provider 任务 |
| pause_learning / undo_learning | 本地按类暂停与幂等单条反向事件 |
| delete_learning / delete_all_learning | 永久键删除墓碑 / dataset-wide 删除屏障 |
| export_learning / merge_learning | 显式个人数据管理；沿用第三批有界、原子、delete-wins 同步 |

`publish_candidates` 同样校验消费端点是 MixedInput 的合法段边界，不能从一般候选入口消费半个 URL / 版本 / Emoji。通用转换文本来自原有候选服务；需严格保护英文 / 空格等内容时使用 `publish_mixed`。

`LearningExport.json` 是第三批快照的**不透明 JSON 字符串载荷**：内部含 Rust 精确整型 ID，JS 不得先 JSON.parse 成 Number 再 JSON.stringify。它没有运行态授权，不能导入一个活动编辑器或 write token。

此协议是可信原生 actor 与可信输入法 UI / 服务之间的私有接口，**不是暴露给任意网页的权限 API**。尤其 ack / recovery / current Access 必须由可信 native 路径提供，UI 不得伪造“Applied”“已排空”或用户联网许可。Core 不能证明宿主提供的系统身份、确认结果或用户许可是真实的。

## 3. 唯一写入路径与双重验证

```text
press / preferred_press
  → pending_commit
  → HostExecutor.inspect() 独立采集实际 HostState
  → Core 校验 editor + document_revision + selection + field
  → composing region 必须为空
  → host_write(刚验证的 scope / anchor / target)
      ├─ Preview：仅发 UI 预览，不写编辑器 / 剪贴板
      └─ HostWrite：只交给桥接对象拥有的 executor.write_once
           → native 编辑器线程再次比较实际状态
           → 恰好一次 OS 尝试
           → Immediate(result) 或 Pending + 后续 ack 命令
```

`HostState` 包含 native editor opaque identity、文档版本、scalar selection、字段策略、目标可验证性与 composing-region 状态。editor identity 必须标识当前连接 / inputSession 实例，在迟到操作存活时不能重用；不能只用应用名 / 字段 ID。

`document_revision` 必须覆盖外部文档修改，哪怕 selection 没变。仅复核选区坐标不足以保证同一锚点。宿主如果不能证明这种绑定，应返回 verified=false；写入只产生 Preview。

### 原生执行器必须履行的约束

- inspect 不能回显 Core 参数冒充系统状态，必须独立获取当前连接。
- `write_once(expected, HostWrite)` 的**最终比较与派发必须相邻发生在编辑器线程**；若在 inspect 之后切框、改文档或出现 composing region，保证 NotApplied，不得改写新框。
- 每条 actor 命令结束、下一次 native dispatch 前，桥接调用 `bind_scope(Some(current_scope))`，没有有效 snapshot 时绑定为 `None`、撤销全部 queued grant（包括计数器耗尽导致 scope 无法推进的失败 refresh）。排队而尚未进入 OS 的写入 / ASR grant 必须在最终 guard 同时匹配该 scope；即使仍是同一个 InputConnection / inputSession、文档版本与 selection 都没变，新 editor_generation / context_revision 也会撤销旧队列授权。已实际进入 OS 的调用无法撤回，仍必须等待其 ack 或保留 Unknown barrier，不能谎报 NotApplied。
- Android 使用当前 InputConnection，确认没有系统 composing region；鸿蒙使用当前 inputSession 并确认精确选区替换语义。本地 composition 仍不镜像到 OS 预编辑区。
- 返回 Applied 必须足以确认整个操作成功；单一接口布尔返回值、断连、部分删除 / 插入、超时都不能盲目当作 Applied 或 NotApplied。
- `WriteDispatched` 事件只有 token，**没有 text / anchor / 可执行 HostWrite**。UI 不能收到事件后自行再调用 commitText / insertText / 剪贴板；实际操作已经由执行器接收。
- 当前桥接没有自动重试或 RetryHostWrite 命令。明确 NotApplied 后也不自动写第二遍；需要取消 / 刷新实际状态，用户再显式提交。ASR attempt 的重试绝不驱动 host_write。
- Applied 后仅返回当前 scope 的本地 consumed 前缀；桥接保留本地后缀，但要求 readback / rebase 后 refresh，`input_text` 不能绕过该要求沿用旧 anchor。
- 迟到的旧编辑器 ack 可以关闭旧写入，但不消费新 composition、不学习、不清掉新框 snapshot。

跨进程 OS API 若不能实现验证与修改的原子性，Core 不能提供魔法保证；原生适配器必须保守返回 Preview / OutcomeUnknown，不能以本套 Fake-Host 测试替代平台能力确认。

## 4. Unknown 恢复与 ASR 生命周期

### Unknown

超时或部分写入后 barrier 保留；迟到 Applied 不直接解锁、不消费或学习。

恢复需要两个条件同时成立：
1. command 携带原始精确 token 与 `DrainedAndReadBack` / `DrainedAndUserConfirmed`；
2. 执行器 `recovery_ready(token, evidence)` 的原生门闩确认旧写入已停止 / 排空，并已读回协调或完成显式用户确认。

仅一条 JSON“我已排空”声明不能解除屏障。成功恢复开启新代际、清除绑定并设为 Uncertain，发出 ReadBackRequired；必须重新 enter_editor / refresh_context 后才可提交。没有任何补发旧写入。

### ASR

桥接只持有一个 active recording，新录音替换、手动输入、焦点 / 策略变化、取消、显式提交都会取消旧录音并通知 native provider。执行器收到的 AsrAttempt 是一次性完整 PCM grant，不可序列化为运行态快照。

- 云失败只创建 queued local grant，不立即执行，给“回退前手动编辑 / 切框”一个可取消边界。
- dispatch 前核验 Core scope、实际 HostState、当前 Access；native provider 仍要在真正交出音频时最终复核身份 / 隐私 / 网络许可。
- Password / Unknown 默认不能 begin ASR；显式允许敏感本地语音时第一条 grant 就是 Local，不存在先云再本地。
- ASR result 也核验实际客户端；成功只安装 raw composition，不调用写入，不生成学习。complete 与 dispatch 的旧 token 均不能完成更新后的录音。
- queued / Core 音频在取消或权限校验失败时释放；执行器必须以非阻塞信号取消任务，并在外部执行域释放其持有的 grant / provider 副本。Core 无法收回已上传给服务器的数据。

候选 reserve / publish 仅是计算票据与结果仲裁，**不是启动云请求的联网授权**；本批不内置候选网络服务。未来候选 worker 仍须在实际请求前检查当前 scope、字段和独立网络同意，并在策略变化时取消。不能把一次 normal 字段的旧 ticket 当作切入密码框后的上传许可。

## 5. 学习、撤销和同步

学习语义在显式提交时固定，只有真实当前 scope Applied ack 后才同步消费 LearningSample。手动编辑 / 切框立即清除未决语义；NotApplied、OutcomeUnknown、Preview 和 raw 都不产生学习事件。

第三批 LearningStore 的按类暂停、128 scalar 语义项、4096 条总预算、幂等 ID、反向墓碑、永久键删除和全库删除语义不变。桥接没有导出 runtime 或伪造本地 sample 的命令；merge 只导入已认证的个人语义历史。

本批不自动持久化 Learned 事件；真实适配器必须按第三批协议原子保存语义快照及事件 ID 高水位，不能只保存累积词频，也不能丢墓碑后复活离线旧数据。

## 6. Fake-Host 故障注入与硬指标

同一套序列分别运行 Android `InputConnection.commitText` 与鸿蒙 `inputSession.insertText` 的 fake 执行器。纯内存 document、selection、native identity 与 revision 可以在 inspect / mutate 之间显式变化，异步写入通过待处理队列控制完成时机；provider 独立队列只在 actor handle 返回后由测试驱动 pump，模拟外部 worker / 模型加载延迟。没有网络、设备、随机数、真实线程调度或 sleep。

覆盖：
- 慢写入期间切框、最终比较后阻止错框修改、旧 Applied 不消费新 composition；同一 native identity / 文档 / selection 不变但代际重置时，scope guard 仍拒绝旧队列写入；
- 完整写入但回执未知、部分写入、在途超时后真实迟到成功、未排空恢复拒绝、显式恢复不重放；
- 错 session token、重复 ack、请求重放、一次性 press、同 ID 候选重排、旧云候选被新本地票据压过；
- ASR 全 PCM 云→本地回退、queued / running local 期间手动编辑、成功安装不自动上屏；worker 尚未调度时 actor 仍处理手动输入 / 撤权，入队后切敏感字段由独立 worker 最终 guard 再次拦截；
- 密码 / Unknown 字段零云 grant、native 已切框而 enter 事件尚未到达时仍拒绝 dispatch；
- confirmed 学习、单条撤销、删除墓碑、旧离线快照反复合并不复活；
- mixed / touch 原文首选、文档 revision / composing region / Uncertain 目标、失败 refresh、malformed wire、ID 精度与句柄预算。

固定 1000 轮跨平台故障基线，每 5 轮包含 Applied、全写 Unknown、部分写 Unknown、写前切框、NotApplied 各一次：
- 系统实际修改共 **600 次**，不重复执行；
- 非 Applied 场景学习 **0**；
- 错框写入 **0**；重复写入 **0**；敏感云上传 **0**；Unknown 学习 **0**。

另有专门 ASR 隐私测试统计 fake provider 云调用，受限字段场景为 0。以上是**遵守执行器契约的 Fake-Host 正确性指标**，不是已部署 Android / 鸿蒙 的系统安全证明；也不代表 Core 已实现候选云服务的网络许可管理。

## 7. 验证与下一步

在 `openless-all/app`：

```bash
cargo test -p openless-core --lib ime_host_bridge --locked
cargo test -p openless-core --locked
rustfmt --edition 2021 --check crates/openless-core/src/ime_host_bridge.rs crates/openless-core/src/ime_host_bridge/tests.rs crates/openless-core/src/ime_transaction.rs crates/openless-core/src/ime_transaction/tests.rs crates/openless-core/src/ime_asr.rs crates/openless-core/src/ime_mixed.rs crates/openless-core/src/ime_touch_tolerance.rs crates/openless-core/src/ime_learning.rs
# worktree 根目录
git diff --check
```

后续 M1 已提供 [长句诊断、拒绝记忆与可解释重排](ime-core-phase-five-m1.md)，并已在 [第六批](ime-core-phase-six-m1-bridge.md) 接入本桥接；JNI / N-API actor-owned opaque bridge registry、原生 executor 的最终复核 / document revision / recovery latch、候选 worker 的当前许可门禁与真实持久化仍待实现。先跑 bridge 协议 roundtrip 与平台 fake-client，再接真机。必须关闭旧自动写入 / 粘贴兜底，避免两条写路径并存。iOS 不接入。
