# IME 输入事务契约（第一批底座）

实现：`openless-all/app/crates/openless-core/src/ime_transaction.rs`。
回归：`openless-all/app/crates/openless-core/src/ime_transaction/tests.rs`。
公开入口：`openless_core::ime_transaction`；无平台、网络、时钟、运行时或新增依赖。

本批提供可直接嵌入宿主的 Rust 契约与确定性测试，**不改变现有 Android / 鸿蒙 / 桌面写入链路**，不宣称三端已接线。宿主适配器必须履行下列约束；Core 不能证明操作系统目标身份、跨进程写入原子性或持久化合规性。迁移现有链路时应让同一输入会话只有这一个提交仲裁器，不能同时运行旧的自动粘贴兜底。

## 1. 身份与偏移

| 字段 | 契约 |
| --- | --- |
| `session_id` | 宿主分配 `SessionId(u64)`，存活期内唯一；延迟回调未清理前不可复用 |
| `editor_generation` | `enter_editor` 自增；切框、失焦、清空、编辑器重建、隐私策略变化均调用，即使字段 ID 不变 |
| `context_revision` | `refresh` / `cancel` / 同编辑器成功 ack 推进；隔离快打、回删、选区与光标变化 |
| `candidate_revision` | 会话内严格递增的完整候选快照版本，拒绝乱序或重复发布；raw 快照也占版本 |
| `candidate_id` | 快照内唯一，`0` 固定保留给原始拼音 / 原始转写；不能以数组下标充当身份 |
| `consume_range` | 当前 composition 的半开前缀范围 `[0, n)`；只有成功 ack 才可消费，不是宿主文档删除范围 |
| `replace_anchor` | `Scope + start/end`，表示宿主文档选区 / 插入点；必须在实际写入前再次验证 |

所有偏移均为 **Unicode scalar（Rust `char`）数量**，不是 UTF-8 字节、UTF-16 code unit 或 grapheme 数。Android / ArkTS / Windows 等宿主必须在边界转换，不能直接使用字符串 `length`。文档锚点与 composition 消费范围属于两个不同坐标系；周边文本窗口相对坐标也不能直接当作文档坐标。

## 2. 生命周期与候选所见即所得

1. 创建 `ImeTransaction::new(session_id)`，初始策略为 Unknown、目标 Uncertain。
2. 焦点事件调用 `enter_editor(policy, target)`；立即取消旧异步任务并清掉 UI 保留的快照、press handle、上下文和锚点。Core 的 scope 校验是第二道保险，不代替宿主任务取消。
3. 输入、回删、光标 / 选区移动、周边文档变化时调用 `refresh(selection, composition, before, after)`。每次作废旧建议，创建本地原文快照。清空输入应先 `enter_editor` 或 `cancel`；空 composition 不允许以原文提交删除选区。
4. 启动异步候选任务**之前**记录 scope 和请求版本。宿主维护单调请求计数器：`next = max(last_reserved, snapshot.candidate_revision()) + 1`，在发起请求时预留，不能在响应到达时重新赋版本。调用 `publish(captured_scope, reserved_revision, source, candidates)`；旧 scope / 版本直接丢弃，不重标记为当前版本。发布是完整快照替换，不是增量 merge。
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
- `Applied` 表示完整操作已确认生效。仅当前 scope 返回 `Some(consume_range)`；宿主消费该 composition 前缀、保留后缀，然后从实际文档刷新上下文和锚点。
- 快打 / 移动光标期间已发出的写入不能撤销。Core 保留 HostWrite barrier，禁止第二次提交；成功 ack 若同编辑器 scope 已变化，返回 `None` 并清除候选，要求宿主先 read-back / rebase 后再 `refresh`，不能凭旧消费范围删除新 buffer。最简单的适配是提交在途时暂存输入事件，ack 后依次重放到本地 composition，**不是重放宿主写操作**。
- 切框后的旧 ack 可关闭旧写入，但永远不消费新框 composition、不产生学习样本，也不清除新框候选。
- `NotApplied` 只用于能够证明**完全没有修改文档**的失败；可在 scope / anchor 仍匹配时显式重试。下一次有新 attempt；重试前输入或切框会取消旧事务。
- 超时、响应丢失、部分替换、接口返回值不能证明文档未改：一律 `OutcomeUnknown`。不能自动 fallback 到剪贴板、再 commitText、补发粘贴或将其当 NotApplied。
- HostWrite / OutcomeUnknown 中 `cancel` 返回 Busy。切框和 refresh 仍立即清掉旧建议 / 可用锚点，但不能清掉未决写入 barrier。必须在宿主读回或用户确认、且所有旧写操作已停止后显式 `reconcile_unknown`；它开启新编辑器代际，绝不重放旧事务。单纯超时或收到一个迟到回调不足以直接解除 barrier。
- 目标身份不确定时使用 `Dispatch::Preview`，由用户显式选择复制；不自动写入、不自动复制密码、不向不确定焦点粘贴。
- 计数器溢出返回 `CounterExhausted`，不得截断 / 回绕重用身份；宿主停用该会话，待旧操作全部结束后建立新 session。

## 4. 光标上下文与隐私门禁

`refresh` 将前文保留最后 128 个 scalar，后文保留最前 128 个 scalar。移动光标 / 回删必须重新采集有限窗口，不复用句首或旧 selection 的上下文；切框 / 清空立即失效。宿主只请求必要窗口，不先读取整个文档再裁剪。

| 字段策略 | 本地 / 云转换候选 | 光标上下文 | 个性化学习 | 正文日志 |
| --- | --- | --- | --- | --- |
| Normal + 允许学习 | 允许 | 有限窗口 | 仅 confirmed ack 样本 | 禁止 |
| Normal + 禁止学习 | 允许 | 有限窗口 | 禁止 | 禁止 |
| Password | 禁止，仅本地原文 | 禁止 | 禁止 | 禁止 |
| Unknown / 无法识别字段 | 禁止，仅本地原文 | 禁止 | 禁止 | 禁止 |

- 在**采集上下文 / 启动候选请求之前**调用 `policy().permits(DataUse::...)`，而不是采集后才拦截。Core 也拒绝受限字段非空上下文和转换候选发布；迟到任务通过 scope 双重隔离。Normal 的云调用仍须额外满足宿主的网络许可 / 用户云开关，Core 的 permits 不等于用户联网同意。
- 密码 / 未知字段不调用云 ASR、云润色或学习，也不读取 surrounding text；如需语音，只能使用符合本地隐私策略的来源。Core 无法追回调用 `refresh` 前已经上传的内容。
- 学习只能消费 `take_learning()`：它只在当前 scope、允许学习、非 raw 候选 `Applied` 后生成一次性 `LearningSample`；NotApplied、OutcomeUnknown、Preview、过期 ack 均无样本。新输入 / 切框 / 取消清除未取样本。样本应同步消费，写库前重查当前字段策略和编辑器代际，禁止跨切框排队持久化。
- 任何字段 `ContentLog` 均为 false；Core 不执行日志、历史、学习存储或网络副作用。文本类型无 Debug / Serde，减少误打日志风险；这不阻止宿主主动打印 `text()`，宿主仍须禁止正文日志、trace、崩溃附件和敏感剪贴板缓存。
- UI 持有的 snapshot 克隆同样包含文本，焦点 / 策略变化必须及时释放；Rust String 释放不保证内存擦除，本批不声称提供安全内存容器。

## 5. 三端宿主接入清单

| 宿主 | 事件 / 身份桥接 | 写入 / ack 要点 |
| --- | --- | --- |
| Android IME | `onStartInput` / `onFinishInput` 建代际；EditorInfo 无法可靠识别则 Unknown；password / number-password / web-password 等按 Password；`onUpdateSelection`、回删、输入变化刷新 scope，UTF-16 转 scalar | 在当前 InputConnection 上复核连接身份、selection、composing region；`commitText` 等适配为唯一一次写入，batch edit 不等于事务回滚。仅接口返回成功但无法证实完整写入时不能武断 Applied；断连 / 部分操作按 Unknown；不以剪贴板补发 |
| 鸿蒙 IME | input client / 编辑器 attach-detach、属性与 selection 变化映射到代际；ArkTS 字符串边界按 UTF-16 转换；禁止将未知安全属性当普通框 | 在同一输入客户端上验证锚点并使用系统输入接口；Promise / 跨桥回调携带完整 token；失联 / 超时不能再次 insertText 或退回粘贴；敏感字段禁止 context 查询 |
| 桌面 | TSF / IBus / Fcitx / macOS text client 或可验证的 accessibility target 身份映射到代际；窗口标题 / 进程名不构成可靠编辑器身份；焦点、caret、selection 变化均刷新 | 优先绑定 text client 的原生替换操作；键盘注入 / 剪贴板目标无法证明时返回 Preview。跨进程调用不确定结果保持 Unknown；不沿用录音开始时的旧光标 / selection |

统一桥接顺序：

```text
focus → enter_editor → privacy gate → bounded read → refresh
async request(scope, reserved revision) → publish → render(snapshot)
pointer-down → press | Space/Enter → preferred_press
pointer-up → pending_commit → host revalidate → host_write
Write → one OS attempt → ack(token, result) → optional take_learning
Applied → consume/rebase composition → bounded read → refresh
Preview → explicit preview/copy UI only
```

所有 Core 调用应由宿主单线程 actor / IME 事件线程串行化；Core 不持有宿主锁，也不自建异步运行时。若通过 JNI / N-API / C ABI 接入，用会话内不可伪造句柄保存 `PressLock`，只跨桥传 opaque handle，不在 UI 端重建锁；64 位 ID / revision 不得经 JS 不安全整数传输（使用 BigInt / 十进制字符串）。本批不增加版本化 FFI wire DTO，后续桥接需要独立契约测试。

## 6. 确定性评测与回归命令

在隔离 worktree 的 `openless-all/app` 执行：

```bash
cargo test -p openless-core ime_transaction --locked
cargo test -p openless-core --locked
# worktree 根目录
git diff --check
```

新增测试不使用网络、时钟、随机数或 sleep。覆盖快打 / 在途输入、切框 / 清空、异步重排与点击 ID 锁定、键盘首选一致性 / 原文、光标 / 回删与 Unicode 窗口、部分前缀消费、旧 scope / 版本 / token、失败重试、OutcomeUnknown barrier / 显式协调、目标预览、隐私 / 一次性学习授权、空输入与溢出。

固定 1,000 轮事件序列基线：每轮先 publish → press → reorder，每 5 轮输入变化一次；精确期望 **800 次锁定原候选成功确认、200 次过期提交拒绝，0 次错误映射**。这是正确性基线，不是延迟 / 词频质量 benchmark；三端需另外验证真实编辑器事件排序、UTF-16 / grapheme 转换、selection 更新和系统写入回执能力。
