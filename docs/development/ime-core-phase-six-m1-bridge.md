# IME 第六批：M1 重排与拒绝记忆接入单写者桥接

**仅面向 Android 与鸿蒙的共享 Core，不涉及 iOS / 桌面，不接线真实宿主。**

实现：`openless-all/app/crates/openless-core/src/ime_host_bridge.rs`。
协议前置：[第四批串行桥接](ime-core-phase-four.md)；重排 / 拒绝语义：[第五批 M1](ime-core-phase-five-m1.md)。

本批在第四批 `HostBridge<E: HostExecutor>` 上增加版本化命令与事件，**不改变旧命令、旧字段或旧夹具行为**。仍是同步 actor reducer + 注入式唯一执行器，不自建线程、网络、模型加载或真实 JNI / N-API 导出。

## 1. 新命令与事件

### 重排（一次性票据）

```json
{
  "version": 1,
  "request": "41",
  "command": {
    "command": "reserve_rerank",
    "input": "nihso",
    "candidates": [
      { "id": "0", "text": "nihso", "origin": "raw" },
      { "id": "1", "text": "你好", "origin": "local", "lexicon_hit": true },
      { "id": "2", "text": "拟好", "origin": "touch" }
    ],
    "context": null
  }
}
```

响应事件：

```json
{ "event": "rerank_queued", "ticket": "7", "scope": { "session": "…", "generation": "…", "revision": "…" }, "external_allowed": true }
```

`reserve_rerank` 只做结构校验与票据预留，**不读取个人词频 / 拒绝记忆 / 外部模型**：
- 输入必须等于当前 `snapshot.raw()`；否则 `StaleScope`。
- 恰好一个 `origin: "raw"`，ID `"0"`，文本等于 input；1..32 个候选，每个 ≤4096 scalar。
- 输入非空且 ≤4096；可选 context ≤128，且当前字段必须允许 Context，否则 `PrivacyDenied`。
- Pending / HostWrite / Retryable / OutcomeUnknown 返回 `Busy`。
- 票据最多 32 个，一次性；`expire`、输入、刷新、切框、候选发布都会清掉旧票据。

外部 worker（ASR / octagram / 轻量 LM）在**独立执行域**运行，完成后只回送分数：

```json
{
  "version": 1,
  "request": "42",
  "command": { "command": "rerank_scores", "ticket": "7", "scores": [0, 100, 0] }
}
```

- `scores` 可省略或为 `null`，表示只跑确定性基线。
- 长度必须等于候选数、每项 −100..100；否则一次性票据消费后返回 `InvalidInput`，不回退重排。
- 完成后重新核验完整 scope、raw 文本和 phase；旧票据 / 已切框 / 已刷新返回 `StaleScope` 或 `StaleHandle`。
- 响应为 `rerank_ready { ticket, ranked, external, raw_preserved }`。`ranked` 是**建议顺序**，不是写入授权；宿主仍须通过 `publish_candidates` 发布，并走 press → pending → host_write → ack。外部模型不能直接写宿主。

`RankedWire` 只含候选文本、来源、整数分数、拒绝标记和 `features`（特征名、值、权重、贡献），不携带 scope/token/正文上下文。分数在 Core 权重与输入上限下远小于 JS 安全整数范围；身份仍是字符串。

### 拒绝记忆

```json
{
  "command": "capture_rejection",
  "revision": "12",
  "chosen": "0"
}
```

- 只在“当前快照首选为非 raw 纠错，用户显式按下 raw”时成功；否则 `InvalidInput` / `StaleScope`。
- 必须在 `Learning` 允许的 Normal 字段；Password / Unknown / 禁止个性化在读取快照前即 `PrivacyDenied`。
- 不落盘，只保留到本次 raw 写入的 ack；`expire`、新 rerank、候选发布、取消、编辑、切框都会丢弃。
- raw 候选 **Applied ack** 后自动调用 `RejectionMemory::commit`，返回 `rejection_recorded { count }`。
- `OutcomeUnknown`、`NotApplied`、Preview、切框 / 旧 editor、写期间手动编辑、重复 / 错 token ack 都不写拒绝记忆；必要时返回 `rejection_rejected { code }`，但**不影响已经成功的文档 ack**。
- 同一 ack scope 只提交一次；计数最多 512 对，指纹存储，不含原文。

```json
{ "command": "forget_rejection", "input": "nihao", "correction": "你号" }
{ "command": "clear_rejections" }
```

- `forget_rejection` 需当前 Learning 许可；返回 `rejection_forgotten { removed }`。
- `clear_rejections` 是显式用户清除，不读取 / 输出任何 pair 文本；返回 `rejections_cleared`。
- 拒绝记忆仍**不进入** `LearningStore` 同步快照，不跨设备导出。

## 2. 隐私与长任务边界

- `reserve_rerank` 返回 `external_allowed = (field == Normal)`。Password / Unknown 必须为 false，宿主**不得**调用外部模型。
- 私密字段即使伪造 `rerank_scores` 带分数，Core 也返回 `PrivacyDenied`，不会应用外部分数；省略分数时只做确定性基线。
- `Signals` 仍按当前策略在构造时丢弃 Context / Learning / Rejection 查找，私密字段不会读已有拒绝记忆；测试专门验证“已有拒绝记忆在密码字段不生效且计数不变”。
- 私密字段发送 context 直接 `PrivacyDenied`，不会静默保留。
- 外部 scorer / ASR / 模型加载不得在 Actor 或 UI 主线程执行；`rerank_scores` 只是回送已算好的有界数组，不持有 Core 状态。
- 拒绝 capture / commit 只在 Normal + Learning 许可下；未确认的 raw 写入绝不产生个人拒绝数据。

## 3. 与既有协议兼容

- 第四批的 `enter_editor` / `refresh_context` / `input_text` / `cancel` / `reserve_candidates` / `publish_candidates` / `publish_mixed` / `touch_suggest` / `press` / `commit_press` / `lock_and_commit` / `ack_host_write` / `reconcile_unknown` / ASR / 学习命令字段和事件保持不变。
- `Candidate { id, text, consume_end }` 未改；旧 JSON 不需要新字段。
- 新增 `RerankCandidateWire` 只用于 `reserve_rerank`；`RankedWire` 只出现在新事件。
- 新命令的 `context` / `scores` / `raw_fidelity` / `context_match` / `lexicon_hit` 都有默认值，可省略。
- 测试覆盖旧 `enter_editor` JSON 与旧 `Candidate` JSON 仍可解析；第四批 18 项 Fake-Host 回归全部保留。
- `request` 仍是 transport 分配的全局递增序号；新增命令同样受 replay / malformed / 版本校验约束。

## 4. Fake-Host 端到端回归

同一 fake 执行器分别模拟 Android `InputConnection` 与鸿蒙 `inputSession`，所有新增场景都经过完整 serde JSON 往返：

1. `reserve_rerank` → 外部分数回送 → `rerank_ready`，验证 Top-1、解释特征、`external` 状态、raw 保留；重复使用票据被拒。
2. 拒绝 capture → raw `Applied` → 自动 `rejection_recorded` → 下一次 rerank 中被拒纠错排到最后 / 非首选；`forget_rejection` 后恢复其正常排序。
3. raw `OutcomeUnknown` → 不产生 `rejection_recorded`，计数为 0，且 Unknown barrier 保持。
4. 密码字段：capture / forget 被拒、context 被拒、`external_allowed=false`、伪造外部分数被拒；已有拒绝记忆不被读取、不改变计数。
5. 上下文变化后旧 rerank 票据失效；旧 wire 帧仍解析。

硬断言仍保持：错框写入 0、重复写入 0、敏感云上传 0、Unknown 学习 / 拒绝记忆写入 0。

## 5. 验证命令

```bash
cd openless-all/app
cargo test -p openless-core --lib ime_host_bridge --locked
cargo test -p openless-core --locked
rustfmt --edition 2021 --check crates/openless-core/src/ime_host_bridge.rs crates/openless-core/src/ime_host_bridge/tests.rs crates/openless-core/src/ime_reranker.rs crates/openless-core/src/ime_eval_harness.rs
# worktree 根目录
git diff --check
```

## 6. 局限与下一步

- 本批仍是 Rust 协议与 Fake-Host；没有 JNI / N-API 导出、真实 InputConnection / inputSession 适配、真实候选生成器或真实 LM。
- `rerank_ready` 只是排序建议；宿主必须自行决定是否采用，不能变成第二条写入路径。
- 拒绝记忆只识别“首选纠错 + 用户按原文”这一种显式手势；不是任意候选拒绝，也不替代用户设置里的“清除全部个人数据”。
- 外部 scorer 的模型版本、量化、离线确定性与延迟需在真实执行域单独评测；本批只验证有界票据和隐私门禁。
- 下一步：原生 actor registry / opaque handle、候选 worker 当前许可门禁、真实 rerank 结果发布、拒绝记忆持久化与用户可见清除入口，再分别进行两端真机单路径接线。iOS 不接入。
