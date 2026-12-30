# IME 第五批 / M1：长句诊断、拒绝记忆与可解释重排

**仅面向 Android 与鸿蒙的共享 Core，不涉及 iOS / 桌面，不接线真实宿主。**

实现：
- `openless-core/src/ime_eval_harness.rs`
- `openless-core/src/ime_reranker.rs`

本批不新增依赖，不执行网络、模型加载、磁盘写入、宿主输入或自动纠错。所有评测夹具均为**合成数据**，只用于验证诊断 / 重排 / 门控逻辑；不宣称任何真实拼音引擎的长句准确率。

相关批次：[事务契约](ime-transaction-contract.md)、[第二批混输 / ASR](ime-core-phase-two.md)、[第三批容错 / 学习](ime-core-phase-three.md)、[第四批单写者桥接](ime-core-phase-four.md)。

## 1. 分层诊断评测框架

### 归因定义

对每个 fixture，在重排后的候选列表中定位 `expected`：

| 归因 | 定义 | Top-K | MRR |
| --- | --- | --- | --- |
| `Hit` | 排名第 1 | 计入 Top-1/3/6 | 1.0 |
| `RankMiss { rank }` | 正确文本存在，但排名 > 1 | 按 rank 计入 Top-3/6 | `1/rank` |
| `RecallMiss` | 正确文本**根本不在候选列表** | 全部不计 | 0 |

因此 Recall Miss 与 Rank Miss 不会混为一谈：前者需要改召回 / 生成阶段，后者才可由重排改善。只统计 Top-1 会把两者掩盖成同一个“失败”。

### 指标

- `top1 / top3 / top6`：命中数，以及 `*_rate_ppm()` 百万分之一比率。
- `mrr_micros()`：**平均** reciprocal rank × 1,000,000；`rr_sum_micros` 保留总和，避免整数除法丢失可比较性。
- `rank_misses` / `recall_misses`：分别计数。
- `clean_cases` / `clean_errors`：`expected` 恰好等于 raw 候选文本的干净输入中，Top-1 不等于 expected 的数量；`clean_error_rate_ppm()` 为错误率。
- `proper_cases` / `proper_errors`：`Tier::ProperNoun` 的 Top-1 错误数与比率。
- `rejected_top1`：被显式拒绝的候选仍占据 Top-1 的数量；目标是 0。

所有计数使用整数，MRR 使用微单位；无浮点、随机、时钟或并发，重复运行结果完全一致。

### 夹具分层

`fixtures()` 共 14 个 case，覆盖 8 个 tier；候选来源带 `Origin::{Raw, Local, Touch, Cloud, Learned}`、`raw_fidelity`、`lexicon_hit`、`context_match` 生成器信号。

| Tier | 覆盖点 | 代表样例 |
| --- | --- | --- |
| CleanFullPinyin | 干净全拼应正常解码 | `nihao → 你好` |
| LongAmbiguous | 长句歧义、多切分、Top-3 / Top-6 交界 | `jintiantianqi...` |
| ProperNoun | 大小写专名、英文品牌 | `OpenLess`、`PyTorch` |
| AbbreviatedMixed | 简拼 / 首字母缩写 | `bjdx → 北京大学` |
| KeySlip | 相邻错键 / 漏键纠正 | `nihso → 你好`、`nhso → 你好` |
| MixedCjkEnglish | 中英混输与 URL / 版本保护 | `用 Docker 部署`、`版本 v2.0.4 🙏` |
| UserNewWord | 用户个人新词 / 学习加权 | `openless → OpenLess` |
| RejectedCorrection | 用户拒绝过的纠错不得再被强推 | `nihao` 拒绝 `你号` |
| （LongAmbiguous 内）| 召回缺失 | expected 不存在于候选 |
| （LongAmbiguous 内）| 为外部模型预留的排序失败 | `aiqing` 被 learned 候选压过 |

### 固定参考基线

默认 `Weights::default()`、合成频率（`OpenLess` / `你号` 各 3 次）、拒绝记忆 `(nihao, 你号)=2`：

| 指标 | Identity（生成器原序） | Weighted v1 | 变化 |
| --- | ---: | ---: | ---: |
| cases | 14 | 14 | 0 |
| Top-1 | 6 (42.9%) | **12 (85.7%)** | **+6** |
| Top-3 | 12 (85.7%) | **13 (92.9%)** | **+1** |
| Top-6 | 13 (92.9%) | 13 (92.9%) | 0 |
| MRR | 648,809 | **892,857** | **+244,048** |
| Rank Miss | 7 | **1** | **−6** |
| Recall Miss | 1 | 1 | 0（重排不能修复） |
| 干净输入错改 | 1 / 5 (200,000 ppm) | **0 / 5** | **−1** |
| 专名错改 | 0 / 2 | 0 / 2 | 0 |
| 拒绝候选 Top-1 | 0 | 0 | 0 |

Identity 的那 1 个干净输入错误正是“拒绝了纠错但原序仍把纠错排第一”的案例；Weighted 的保守门控消除它。Weighted 剩余的唯一 Rank Miss 是为外部模型预留的 `aiqing` 案例，stub scorer 可将其修复。Recall Miss 保持不变，明确说明**重排不应假装能提升召回**。这些数字由测试 `deterministic_reference_metrics_are_pinned` 锁定；夹具或权重变化会导致测试失败，必须显式更新基线。

### A/B 接入

- `compare(fixtures, signals, rankers)` 依次运行多个 `CandidateReranker`，返回各自 `Report`。
- `Report::delta(&baseline)` 给出 Top-1/3/6、MRR、Rank/Recall Miss、干净 / 专名错误、拒绝 Top-1 的有符号差值。
- 后续 octagram / 轻量语言模型通过 `WeightedReranker::with_external` 注入 `ExternalScorer`；测试用固定 stub 展示了从 Weighted 基线再提升 1 个 Top-1。
- 离线 A/B 必须固定夹具、随机种子（本批无随机）、模型版本与权重；真机日志不得包含候选正文或用户上下文。

## 2. 可解释轻量重排

### Trait 与不变量

```rust
pub trait CandidateReranker {
    fn name(&self) -> &'static str;
    fn rerank(&self, request: &RerankRequest<'_>) -> Result<RerankOutput, Error>;
}
```

提供：
- `IdentityReranker`：保持生成器顺序，作为 A/B 基线。
- `WeightedReranker`：确定性权重 + 可选外部打分。

硬不变量：
- 输入 1..4096 scalar；候选 1..32 个；ID 唯一；文本非空且至多 4096 scalar。
- **必须恰好有一个 raw 候选**（ID 0 / `Origin::Raw`）；输出每个输入候选恰好出现一次且 raw 永不丢弃。
- 排序完全确定：拒绝门控 → 总分降序 → raw 优先 → 原生成器顺序。
- 所有解释贡献求和等于总分（`Explanation.total`），无隐藏随机项。
- 文本承载类型无 `Debug` / `Serialize`；解释只含特征名、整数权重、贡献，不含用户上下文正文。

### 可解释特征

| 特征 | 含义 | 默认权重 |
| --- | --- | ---: |
| `Origin` | Local 20、Learned 30、Cloud 5、Touch 0、Raw 0 | 20 |
| `RawFidelity` | 生成器声明该 raw 是受保护 / 干净 token（专名、URL、版本、混输英文） | 60 |
| `Lexicon` | 生成器声明词典命中 | 10 |
| `Context` | 生成器声明该候选延续当前上下文，且策略允许 Context | 8 |
| `Frequency` | 个人 `FrequentWord` + 匹配 context 的 `Association` 次数（上限 64） | 15 |
| `Rejection` | 该 `(input, correction)` 被用户显式拒绝 | −1000 |
| `ExternalModel` | 可选外部模型分数，限定 −100..100 | ×1 |

- `raw_fidelity` 是**生成器提供的语法 / 词法事实**，不是重排器从文本猜测；非 Raw 候选声明该标志会被直接拒绝，因此不能把任意英文误标为受保护。受保护 raw 的 60 分足以压过普通 Local / Touch，避免专名和混输干净路径被“纠错”。
- 普通拼音 raw 不标记保护，Local / Learned 候选可以胜出；它仍是始终保留的原文逃生入口。
- 拒绝候选除了 −1000 分外，还会被**强制排到所有非拒绝候选之后**。即使未来外部模型强烈加分，也不会重新把被拒纠错推回 Top-1；这是保守门控，不是单纯调权。
- 如果生成器没有提供 `context_match`，重排器不会自行读取周围文本；周围文本的采集仍由 `ime_transaction` 的隐私门禁负责。

`Weights` 的每个字段限制在 −10000..=10000；非法权重直接拒绝，不静默裁剪。

### 隐私门禁

`Signals::new` 在构造时应用：
- `Context` 仅在 `policy.permits(DataUse::Context)` 时保留；
- 个人词频与拒绝记忆仅在 `policy.permits(DataUse::Learning)` 时保留（Normal 且允许个性化）；
- Password / Unknown 字段**丢弃全部个人 / 上下文查找与外部模型调用**，不是调用后过滤。

测试用会计数并断言 0 次调用的 spy 证明：受限字段不会读个人词频、不会读拒绝记忆、不会调用外部 scorer。`ExternalScorer` 还要求调用方只在 Normal 字段使用；`WeightedReranker` 自己再次检查并返回 `SkippedPrivacy`。

外部模型接口只接收 `ExternalCandidate { id, text, origin }`，不接收 Session、Scope、候选锁、上下文窗口、PCM 或学习快照。octagram / LM 若需上下文，应由宿主在隐私门禁后单独提供版本化输入，不能复用本 trait 偷读。

### 外部模型接入点

`ExternalScorer` 约定：
- 仅 Normal 字段、最多 32 个候选时调用；
- 返回与候选等长的 `Vec<i32>`，每项 −100..=100；长度或范围不符即 `ContractRejected`，保留确定性基线；
- M1 要求离线、确定性、无网络 / 无模型热加载；真实轻量模型应在外部执行域运行，Actor 只接收已算好的分数，不阻塞主线程；
- 模型版本、分片、量化与权重必须随 A/B 报告固定，不能把现场模型更新混入同一基线。

## 3. 显式拒绝纠错记忆

### 记录条件（严格）

`RejectionMemory::capture` 只接受一种显式手势：**当前快照首选是非 raw 纠错，用户却按下 raw**。

- 必须 `policy.permits(DataUse::Learning)`；Password / Unknown / 禁止个性化直接 `PrivacyDenied`，且在读取 snapshot 之前返回，**不读不写**。
- 必须在 `Idle / Acked / Cancelled` 等非写入态；Pending / HostWrite / Retryable / OutcomeUnknown 返回 Busy。
- 显示 revision 必须匹配当前快照；chosen 必须是 `CandidateId(0)`；首选必须不是 raw；raw 与纠错文本非空、不相等、均 ≤4096 scalar。
- capture 只保存短生命周期的 `Zeroizing<String>` 与 scope，不写存储，不 Clone、不 Debug。

`commit` 只在 raw 候选 **Applied ack** 之后成功：
- 再次检查当前 Learning 许可；
- phase 必须是 `Acked`；
- session / editor_generation 必须一致，且 context_revision 恰为 capture scope + 1（证明没有被手动编辑 / 刷新 / 切框插队）；
- 同一 ack scope 只能提交一次（防止重复 capture 双计）；
- 最多 **512** 个 pair；满额拒绝新 pair，不静默淘汰旧记忆。

`OutcomeUnknown`、`NotApplied`、取消、Preview、raw 学习样本缺失等都不会 commit。超时或迟到回调不能借此写入个人拒绝记忆。

### 存储与清除

- 存储键是域分隔 SHA-256 指纹（dataset + input + correction），只保留计数；**不保留原始文本**。
- 不是 `LearningStore` 语义快照的一部分，**不参与同步 / 导出**；这是当前 M1 的有意限制：拒绝记忆是设备本地、可随时清除的保守门控，避免把“用户拒绝过什么纠错”随个人词库传播。
- `count(input, correction)` 供重排使用；`forget(input, correction)` 删除单个 pair；`clear_all()` 清空。
- 撤销是直接删除，不保留“复活屏障”；用户可以重新明确拒绝同一 pair。没有跨设备重放，因此不需要第三批的同步墓碑。
- 不保存 Session / 编辑器 / 候选 / 学习事件 ID；`RejectionCapture` 提交后释放，字符串在 drop 时 zeroize。
- 指纹可被词典猜测，不能当作匿名化或远端隐私保证；所以不导出、不上传、不写日志。

### 保守排序效果

测试与参考基线验证：
- 原序把用户拒绝的 `你号` 排第一 → 视为 `RankMiss`，且 `rejected_top1` 可观测；
- Weighted 将拒绝候选强制置于 raw 之后，`nihao` 回到 Top-1；
- 即使个人词频让被拒候选原本得分更高，拒绝门控仍生效；
- 干净输入与专名输入不因拒绝记忆产生新的错改。

## 4. 与现有模块的边界

- 本批不修改 `ime_transaction` 的唯一写入、候选票据、ack 或 Unknown 恢复语义。
- 不修改 `ime_learning` 的事件 / 墓碑快照；拒绝记忆独立存在。
- 不修改 `ime_host_bridge` 的 wire；M1 的 reranker / rejection 仍是 Core 原语。下一步原生接线需要在单写者 Actor 中增加：
  - `rerank` 命令（只接收生成器候选与信号，返回排序 + 解释）；
  - `capture_rejection` / 自动在 raw Applied ack 提交的 opaque capture handle；
  - 让 UI 明确区分“原文首选”与“被拒绝的纠错”，不能把任何普通点击都当成拒绝。
- 候选 worker 的网络 / 模型计算继续在独立执行域运行；Actor 只接收带票据的结果，不在主线程跑重排模型。候选请求前的当前隐私 / 网络许可检查仍必须由实际发起方完成。
- Rejection 只在 `Learning` 许可下生效；用户关闭个性化后，已有拒绝记忆不得继续影响排序（`Signals` 会丢弃 lookup）。

## 5. 测试与评测命令

```bash
cd openless-all/app
cargo test -p openless-core --lib ime_reranker --locked
cargo test -p openless-core --lib ime_eval_harness --locked
cargo test -p openless-core --locked
rustfmt --edition 2021 --check crates/openless-core/src/ime_reranker.rs crates/openless-core/src/ime_eval_harness.rs
# worktree 根目录
git diff --check
```

覆盖：
- 全部 tier 与 14 个夹具、Recall / Rank 归因分离、Top-1/3/6、MRR 微单位、干净 / 专名错误率；
- Identity vs Weighted 固定基线、重复运行确定性；
- 权重合法性、raw 唯一且不丢弃、候选 / 输入上限、重复 ID、解释贡献求和；
- 受限字段零个人查询 / 零外部模型调用、外部 scorer 合约违规回退；
- A/B `compare` / `delta` 与 stub 外部模型改善 1 个 Rank Miss；
- 拒绝 capture 的显式条件、Busy / Stale / NotExplicit / PrivacyDenied、Applied 后单次提交、重复 ack 拒绝、指纹清除与 512 上限；
- 被拒候选永不高于非拒绝 raw，干净输入与专名零回归。

**诚实边界**：合成夹具上的 85.7% Top-1 不是产品准确率；它只证明重排器能在给定候选上改善排序并正确归因。真实效果必须用脱敏真实语料、真实候选生成器、真机按键 / ASR 事件重新评测；本批不能作为“接入语法模型后必然提升”的证明。

## 6. 下一步

1. 已在 [第六批](ime-core-phase-six-m1-bridge.md) 接入单写者 Bridge 的 rerank 票据、external scores 回送、rejection capture 与 raw Applied 自动提交；JSON 往返与旧夹具兼容测试已加入。
2. 接入真实候选生成器后重跑同一 tier 划分，单独报告 Recall Miss（生成器问题）与 Rank Miss（排序问题）。
3. 以离线固定权重接入 octagram / 轻量 LM scorer，比较 `Weighted v1`、`+LM` 的 Top-1/3/6、MRR、干净 / 专名错误率与延迟 / 内存预算；模型运行在外部执行域。
4. 两端真机只保留一条宿主写入链路；拒绝记忆、学习、rerank 均不绕过第四批的准入与 Unknown 恢复协议。iOS 不接入。
