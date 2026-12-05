# IME 输入事务契约（第一批底座）

实现：`openless-all/app/crates/openless-core/src/ime_transaction.rs`。
回归：`openless-all/app/crates/openless-core/src/ime_transaction/tests.rs`。
公开入口：`openless_core::ime_transaction`；本模块无平台、网络、时钟、运行时或新增依赖。

第二批共享能力见 [混输消费边界与完整音频 ASR 回退](ime-core-phase-two.md)：`ime_mixed` / `ime_asr` 只产生候选或本地 composition，不改变这里的唯一宿主写入与禁止自动重放契约。

第三批见 [有限触点容错与可撤销学习](ime-core-phase-three.md)：旁路快照可使用 `publish_raw_preferred` 保持原文为键盘首选；`LearningSample` 身份字段只读，`ime_learning` 同步消费 confirmed ack 授权并管理语义事件 / 删除墓碑。

第四批见 [单写者桥接 Actor 与 Fake-Host](ime-core-phase-four.md)：`ime_host_bridge` 独占上述状态与一个原生执行器，提供 versioned JSON / struct 命令与事件；运行态锁仍留在 Core，实际系统写入不通过 JSON 事件重放。

第五批 M1 见 [长句诊断、拒绝记忆与可解释重排](ime-core-phase-five-m1.md)：`ime_eval_harness` 只读取候选列表做归因评测；`ime_reranker` 只重排候选文本，不产生写入授权，也不能绕过这里的确认与恢复协议。

第六批见 [M1 重排与拒绝记忆接入单写者桥接](ime-core-phase-six-m1-bridge.md)：`reserve_rerank` / `rerank_scores` 只返回排序建议；拒绝记忆仅在 raw Applied ack 后自动提交，Unknown / NotApplied / 私密字段不写入。

第七批见 [Actor Registry 与原生 Rust 导出](ime-core-phase-seven-native-bridge.md)：有界多实例、销毁屏障、Android JNI / 鸿蒙 C ABI 灰度入口；默认执行器不写宿主、不上传音频。

第八批见 [Kotlin / N-API / ArkTS 灰度适配器](ime-core-phase-eight-host-adapters.md)：新增默认关闭的端侧 FIFO 与 Promise 原生方法注册，旧 IME 路径不变；真实 OS 客户端写入执行器仍未接线。

第九批见 [双端后端执行器能力对齐](ime-core-phase-nine-backend-parity.md)：输入客户端抽象、完整写入证据、scope/deadline guard、ASR relay 与隐私开关使用对称契约；默认关闭、无新增前端入口，部分失败只报告 OutcomeUnknown，不以反向写入冒充回滚。

第十批见 [高级后端与智能退格](ime-core-phase-ten-advanced-backend.md)：有界贝叶斯空间触控/校准、Glide、上下文预测/分词与显式空格建议；Smart Backspace 是唯一执行器中由原始写入证据授权的全新 Undo 事务，绝非 Unknown 后的补偿回滚。

第十一批见 [前后端联合接入](ime-core-phase-eleven-frontend-integration.md)：默认关闭的真实 InputConnection / inputSession lane，通过私有一次性grant邮箱、claim与ack执行，候选事件不可重建写入；新增同一仲裁器授权的普通grapheme退格 Delete，而非旧路径兜底。

本后端**仅用于 Android 和鸿蒙，不用于 iOS 或桌面**。本批提供可直接嵌入这两个宿主的 Rust 契约与确定性测试，**不改变现有 Android / 鸿蒙写入链路**，不宣称两端已接线。宿主适配器必须履行下列约束；Core 不能证明操作系统目标身份、跨进程写入原子性或持久化合规性。迁移现有链路时应让同一输入会话只有这一个提交仲裁器，不能同时运行旧的自动粘贴兜底。

## 1. 身份与偏移

| 字段 | 契约 |
| --- | --- |
| `session_id` | 宿主分配 `SessionId(u64)`，存活期内唯一；延迟回调未清理前不可复用 |
| `editor_generation` | `enter_editor` 自增；切框、失焦、清空、编辑器重建、隐私策略变化均调用，即使字段 ID 不变 |
| `context_revision` | `refresh` / `cancel` / 同编辑器成功 ack 推进；隔离快打、回删、选区与光标变化 |
| `candidate_revision` | Core 统一分配的候选请求 / 快照序号；本地、云请求与 raw 快照共用严格递增计数器；预留即作废更旧请求的发布权，但不修改当前显示或已按下锁 |
| `candidate_id` | 快照内唯一，`0` 固定保留给原始拼音 / 原始转写；不能以数组下标充当身份 |
| `consume_range` | 当前 composition 的半开前缀范围 `[0, n)`；只有成功 ack 才可消费，不是宿主文档删除范围 |
| `replace_anchor` | `Scope + start/end`，表示宿主文档选区 / 插入点；必须在实际写入前再次验证 |

所有偏移均为 **Unicode scalar（Rust `char`）数量**，不是 UTF-8 字节、UTF-16 code unit 或 grapheme 数。Android / 鸿蒙 ArkTS 宿主必须在边界转换，不能直接使用字符串 `length`。文档锚点与 composition 消费范围属于两个不同坐标系；周边文本窗口相对坐标也不能直接当作文档坐标。

### 第一批 Composing Region 边界：仅本地维护 composition

`refresh` 的 composition 是**尚未写入宿主文档的本地 buffer**，不是 OS composing region / 预编辑区。本批不支持将它通过 Android `setComposingText` / `setComposingRegion` 或鸿蒙系统预编辑接口同步进文档；不能把本地 buffer 与系统 composing region 同时当作同一份待提交文本。

- `HostWrite.replace_anchor` 是宿主文档的完整选区（或折叠插入点）。唯一一次宿主写入必须将**整个选区替换为候选文本**；`consume_range` 不是删除范围，也不参与计算文档替换长度。
- `consume_range = 0..n` 仅表示 Applied 后从**本地 buffer**移除前 n 个 scalar，保留后缀。例：本地 `nihao`、文档选区 `10..16`、候选 `你` 消费 `0..2`：将文档 `10..16` 整段替换为 `你`；确认成功后本地剩 `hao`，重新读回选区 / 上下文再 refresh。不能只替换文档 `10..12`，也不能把 `hao` 隐式写入文档。
- Android `InputConnection.commitText` 在存在 composing region 时可能优先替换该区域，而非 selection。适配器必须在授权写入前确认当前连接**没有活动的系统 composing region**，并重新验证实际 selection；无法确认时拒绝派发 / 使用 Preview。不能靠一次未经确认的 `finishComposingText` 再 `commitText` 冒充本事务的原子操作。
- 鸿蒙 `inputSession` 同样必须确认没有独立系统预编辑区，所用插入 / 替换 API 的实际作用范围恰为已验证选区；不满足时不得写入。若需先删除再插入，两步必须作为同一次尝试评估；部分成功只能报告 OutcomeUnknown，不能重试整组操作。
- 后续若支持 OS composing region，需另建包含 composing range、文档版本、选择优先级和部分提交语义的契约，不可沿用本批“仅本地 buffer”的授权。

## 2. 生命周期与候选所见即所得

1. 创建 `ImeTransaction::new(session_id)`，初始策略为 Unknown、目标 Uncertain。
2. 焦点事件调用 `enter_editor(policy, target)`；立即取消旧异步任务并清掉 UI 保留的快照、press handle、上下文和锚点。Core 的 scope 校验是第二道保险，不代替宿主任务取消。
3. 输入、回删、光标 / 选区移动、周边文档变化时调用 `refresh(selection, composition, before, after)`。**在任何参数、隐私或计数器校验之前**即作废旧 snapshot、lock、PendingCommit / Retryable 与学习授权；非溢出时即使返回错误也推进 scope，防止后续成功 refresh 复活旧请求。失败不能继续提交旧授权，须修正后重新 refresh；已发出 / 未知写入仍保留 barrier。成功时创建本地原文快照。清空输入应先 `enter_editor` 或 `cancel`；空 composition 不允许以原文提交删除选区；转换候选的文本一律不得为空，防止非空选区被隐式删除。
4. **所有候选生产者（同步本地、异步本地与云）**在开始计算之前调用 `reserve_candidates(source)`，获取不可 Clone 的 `CandidateRequest`。Core 统一预留 scope / revision / source，宿主不再维护独立计数器，不能在结果到达时重新取票。调用 `publish(original_request, candidates)`；只接受当前 scope 的最新预留且未发布票据，新预留立即废弃更旧请求（即使新结果还未完成）。raw refresh 同样占版本；迟到的云结果无法覆盖更新的本地候选。发布是完整快照替换，不是增量 merge；失败消耗票据，需新计算时重新预留，绝不能为旧结果补票。
5. UI 渲染同一份不可变 `CandidateSnapshot`，首选显示必须来自 `preferred()`；Space / Enter 均使用 `preferred_press(displayed_revision)`。若展示已过期，重绘而非悄悄提交最新候选。
6. 点击按下时调用 `press(displayed_revision, candidate_id)`，抬起时将得到的、不支持 Clone 的 `PressLock` 交给 `pending_commit`。取消手势直接丢弃 handle。锁保存完整文本、消费范围与版本；异步重排甚至同 ID 新文本都不能修改已经按下的映射。同 scope 新快照不会打破锁，但任何输入 / 光标 / 焦点变化都会使它失效。
7. 始终保留 `snapshot.raw()` 的显式“原文上屏”入口（ID 0），包括原始拼音和 ASR 原始转写。没有转换候选时原文也是首选，不得在提交时偷偷润色。

`press` 只接受 Core 当前快照版本。如果 UI 还停留在旧快照且未在更新前锁定，返回 `StaleRevision` 是预期行为，不能按新列表同一索引补提交。

## 3. pending_commit → host_write → ack

```text
Idle / Acked / Cancelled
  └─ pending_commit(valid lock) → PendingCommit
      ├─ cancel / refresh / enter_editor → Cancelled（无写入）
      └─ host_write(revalidated scope + anchor + target)
          ├─ Uncertain → Preview → Cancelled（不自动写编辑器或剪贴板）
          └─ Verified → HostWrite
              ├─ ack(Applied) → Acked
              ├─ ack(NotApplied) → Retryable → host_write（新 attempt）
              └─ ack(OutcomeUnknown) → OutcomeUnknown（禁止重放）
```

- `host_write` 返回一个不可 Clone 的 `HostWrite`，只授权**一次**实际写入。宿主必须在编辑器线程内重新确认身份、选区和文档版本，并紧接着执行写入，不能把 Core 存储的锚点直接当成重新验证结果。系统不支持原子验证时应保守使用 Uncertain。
- `WriteToken = session_id + transaction_id + attempt`。ack 必须使用实际那一次尝试的 token；旧 attempt、重复 ack、其它会话 token 均不能确认当前尝试。
- `Applied` 表示完整操作已确认生效。普通 Commit 仅当前 scope 返回 `Some(consume_range)`（Undo/Delete 不消费本地buffer）；宿主消费该 composition 前缀、保留后缀，然后从实际文档刷新上下文和锚点。
- 快打 / 移动光标期间已发出的写入不能撤销。Core 保留 HostWrite barrier，禁止第二次提交；成功 ack 若同编辑器 scope 已变化，返回 `None` 并清除候选，要求宿主先 read-back / rebase 后再 `refresh`，不能凭旧消费范围删除新 buffer。最简单的适配是提交在途时暂存输入事件，ack 后依次重放到本地 composition，**不是重放宿主写操作**。
- 切框后的旧 ack 可关闭旧写入，但永远不消费新框 composition、不产生学习样本，也不清除新框候选。
- `NotApplied` 只用于能够证明**完全没有修改文档**的失败；可在 scope / anchor 仍匹配时显式重试。下一次有新 attempt；重试前输入或切框会取消旧事务。
- 第十一批 `WriteKind::Delete` 仅以原生精确选区/完整前一字素证据授权普通退格；空文本只用于该特殊编辑，不产生学习、不创建撤销快照。第十批 `WriteKind::Undo` 只对已确认 Applied 的最近提交、精确版本/区间/读回证据授权；它可空文本替换撤销区间，普通 Candidate 仍不得空文本。Undo 不生成学习/拒绝样本，成功后再次读回才恢复本地 composition，任何编辑器事件失效 journal。
- 超时、响应丢失、部分替换、接口返回值不能证明文档未改：一律 `OutcomeUnknown`。不能自动 fallback 到剪贴板、再 commitText、补发粘贴或将其当 NotApplied。
- HostWrite / OutcomeUnknown 中 `cancel` 返回 Busy。切框和 refresh（包括报错）仍立即清掉旧建议 / 授权，但不能清掉未决写入 barrier。未知结果只能通过下列显式恢复协议解除，单纯超时或一个迟到回调都不足以解除 barrier。

### OutcomeUnknown 恢复协议

1. 宿主停止旧尝试对应的队列，取消尚未派发操作并等待已派发操作全部完成 / 排空；确保不会再有旧文档写入。切框不等于排空。
2. 在排空后读回实际文档、selection 并重新协调本地 buffer；若无法可靠读回，则必须让用户检查文档并**显式确认**如何保留 / 放弃本地输入。不能根据“接口超时”推断未写入，也不能自动重放。
3. 调用 `reconcile_unknown(original_write_token, evidence, policy, target)`，其中 evidence 为 `RecoveryEvidence::DrainedAndReadBack` 或 `DrainedAndUserConfirmed`。这是宿主对“已排空且已完成协调”的声明，Core 无法验证系统排空或读回真实性；未满足条件不得调用。token 必须匹配当前未知事务的 session / transaction / attempt，错误 token 保留 barrier。
4. 仅允许 `OutcomeUnknown → Cancelled`，开启新编辑器代际，清除旧事务、快照、上下文与学习授权；不返回消费范围、不生成学习、不派发任何写入。宿主必须根据实际状态重新 `refresh` 后才能发起全新提交。旧 ack 与重复恢复均不再有效。恢复计数器溢出时 barrier 保留，停用该会话。
- 目标身份不确定时使用 `Dispatch::Preview`，由用户显式选择复制；不自动写入、不自动复制密码、不向不确定焦点粘贴。
- 计数器溢出返回 `CounterExhausted`，不得截断 / 回绕重用身份；宿主停用该会话，待旧操作全部结束后建立新 session。

## 4. 光标上下文与隐私门禁

`refresh` 将前文保留最后 128 个 scalar，后文保留最前 128 个 scalar。移动光标 / 回删必须重新采集有限窗口，不复用句首或旧 selection 的上下文；切框 / 清空立即失效。候选/模型上下文只请求必要窗口，不因候选质量读取整个文档再裁剪。第十一批显式开关的短字段验证有独立native proof预算：仅Normal、完整可读且≤4096 UTF-16的字段临时读回，以核验文档/选区和完整写入；验证全文不传给模型/网络/个人学习/日志。私密或不支持验证的客户端不使用这个新lane；Core候选上下文仍限每侧128scalar。

| 字段策略 | 本地 / 云转换候选 | 光标上下文 | 个性化学习 | 正文日志 |
| --- | --- | --- | --- | --- |
| Normal + 允许学习 | 允许 | 有限窗口 | 仅 confirmed ack 样本 | 禁止 |
| Normal + 禁止学习 | 允许 | 有限窗口 | 禁止 | 禁止 |
| Password | 禁止，仅本地原文 | 禁止 | 禁止 | 禁止 |
| Unknown / 无法识别字段 | 禁止，仅本地原文 | 禁止 | 禁止 | 禁止 |

- 在**采集上下文 / 启动候选请求之前**调用 `policy().permits(DataUse::...)`，而不是采集后才拦截。Core 也拒绝受限字段非空上下文和转换候选发布；迟到任务通过 scope 双重隔离。Normal 的云调用仍须额外满足宿主的网络许可 / 用户云开关，Core 的 permits 不等于用户联网同意。
- 密码 / 未知字段不调用云 ASR、云润色或学习，也不读取 surrounding text；如需语音，只能使用符合本地隐私策略的来源。Core 无法追回调用 `refresh` 前已经上传的内容。
- `publish_raw_preferred` 的容错旁路快照始终以 raw（ID 0）为 `preferred()`，候选列表非空也不自动推广纠错；普通 `publish` 仍以首个候选为首选。UI 不能绕过快照自行用 candidates[0] 决定 Space / Enter。
- 学习只能消费 `take_learning()`：它只在当前 scope、允许学习、非 raw 候选 `Applied` 后生成一次性 `LearningSample`；NotApplied、OutcomeUnknown、Preview、过期 ack 均无样本。新输入 / 切框 / 取消清除未取样本。样本应同步消费，写库前重查当前字段策略和编辑器代际，禁止跨切框排队持久化。
- 任何字段 `ContentLog` 均为 false；Core 不执行日志、历史、学习存储或网络副作用。文本类型无 Debug / Serde，减少误打日志风险；这不阻止宿主主动打印 `text()`，宿主仍须禁止正文日志、trace、崩溃附件和敏感剪贴板缓存。
- UI 持有的 snapshot 克隆同样包含文本，焦点 / 策略变化必须及时释放；Rust String 释放不保证内存擦除，本批不声称提供安全内存容器。

## 5. Android / 鸿蒙宿主接入清单

| 宿主 | 事件 / 身份桥接 | 写入 / ack 要点 |
| --- | --- | --- |
| Android IME | `onStartInput` / `onFinishInput` 建代际；EditorInfo 无法可靠识别则 Unknown；password / number-password / web-password 等按 Password；`onUpdateSelection`、回删、输入变化刷新 scope，UTF-16 转 scalar | 在当前 InputConnection 上复核连接身份、selection，确认无系统 composing region（本地 composition 不镜像进文档）；`commitText` 等适配为精确替换选区的唯一一次写入，batch edit 不等于事务回滚。仅接口返回成功但无法证实完整写入时不能武断 Applied；断连 / 部分操作按 Unknown；不以剪贴板补发 |
| 鸿蒙 IME | input client / 编辑器 attach-detach、属性与 selection 变化映射到代际；ArkTS 字符串边界按 UTF-16 转换；禁止将未知安全属性当普通框 | 在同一 `inputSession` 上验证锚点、无独立预编辑区，并确认系统输入接口精确替换该 selection；Promise / 跨桥回调携带完整 token；失联 / 超时不能再次 insertText 或退回粘贴；敏感字段禁止 context 查询 |

统一桥接顺序：

```text
focus → enter_editor → privacy gate → bounded read → refresh
reserve_candidates(source) → local/async computation → publish(original ticket) → render(snapshot)
pointer-down → press | Space/Enter → preferred_press
pointer-up → pending_commit → host revalidate → host_write
Write → one OS attempt → ack(token, result) → optional take_learning
Applied → consume/rebase composition → bounded read → refresh
OutcomeUnknown → host stop/drain → read-back/rebase OR explicit user confirmation
               → reconcile_unknown(original token, evidence, policy, target) → fresh refresh
Preview → explicit preview/copy UI only
```

所有 Core 调用应由宿主单线程 actor / IME 事件线程串行化；Core 不持有宿主锁，也不自建异步运行时。若通过 JNI / N-API / C ABI 接入，用会话内不可伪造句柄保存 `PressLock`，只跨桥传 opaque handle，不在 UI 端重建锁；64 位 ID / revision 不得经 JS 不安全整数传输（使用 BigInt / 十进制字符串）。本批不增加版本化 FFI wire DTO，后续桥接需要独立契约测试。

## 6. 确定性评测与回归命令

在隔离 worktree 的 `openless-all/app` 执行：

```bash
cargo test -p openless-core ime_transaction --locked
cargo test -p openless-core --locked
rustfmt --edition 2021 --check crates/openless-core/src/ime_transaction.rs crates/openless-core/src/ime_transaction/tests.rs
# worktree 根目录
git diff --check
```

新增测试不使用网络、时钟、随机数或 sleep。覆盖快打 / 在途输入、切框 / 清空、异步重排与点击 ID 锁定、键盘首选一致性 / 原文、光标 / 回删与 Unicode 窗口、部分前缀消费、旧 scope / 版本 / token、失败重试、OutcomeUnknown barrier / 显式协调、目标预览、隐私 / 一次性学习授权、空输入与溢出。

固定 1,000 轮事件序列基线：每轮先 publish → press → reorder，每 5 轮输入变化一次；精确期望 **800 次锁定原候选成功确认、200 次过期提交拒绝，0 次错误映射**。这是正确性基线，不是延迟 / 词频质量 benchmark；Android / 鸿蒙两端需另外验证真实编辑器事件排序、UTF-16 / grapheme 转换、selection 更新和系统写入回执能力。
