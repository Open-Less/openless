# IME 第三批：有限触点容错与可撤销个人学习

**仅面向 Android 与鸿蒙的共享 Core，不涉及 iOS / 桌面，不接线真实宿主。**

实现：`openless-core/src/ime_touch_tolerance.rs`、`ime_learning.rs`。
依赖 [事务契约](ime-transaction-contract.md) 与 [第二批混输 / ASR 契约](ime-core-phase-two.md)。本批不新增依赖、不执行网络、磁盘写入、宿主输入或自动学习持久化。

## 1. 有限触点容错

### 输入必须是显式拼音路径

`suggest(mixed_input, segment_index, lexicon, limits)` 是**旁路假设生成器**，不是自动纠错或中文解码器。调用者必须明确指定正在处理的拼音段，不能将任意小写英文推断为拼音。返回的 alternatives 是拼音假设，可交给既有解码器或显式展示；本批不实现拼音到汉字转换。

前置条件：
- 以当前 raw composition 构造 `ime_mixed::MixedInput`，只选择完整的一个 Word segment。
- 该段只能包含 **1..32 个 ASCII 小写字母**。含大写的英文专词、数字 / 版本、URL、标点连接词、空白、Emoji、组合字符、汉字均拒绝，不拆开或跨段纠错。
- 拼音词表最多 **2048 项**，每项也须满足上述 ASCII 规则；不截断非法词表。`v` 可由调用方用于既有拼音约定；本批不接受或归一化 Unicode `ü`。
- ASCII 范围之外或第二批未识别的 Unicode URL 不能借此接口转成可纠错词；宿主仍须正确标识拼音模式。显式指定错误的小写英文词会产生旁路建议的风险，因此绝不能默认推广为首选。

### 几何和预算

固定 QWERTY 26 键对称近邻表采用半键宽整数坐标：
- 顶排 `qwertyuiop`：x=0,2,...18，y=0；
- 中排 `asdfghjkl`：x=1,3,...17，y=2；
- 底排 `zxcvbnm`：x=2,4,...14，y=4；
- 不同键满足 `|dx|<=2 && |dy|<=2` 时互为近邻。

这是一份确定性标准布局近邻模型，不宣称拟合具体手机的触点概率。横屏、分裂键盘、自定义布局应另建显式模型，不偷偷套用本表。

仅允许相邻键**替换**，最大 1 或 2 个不同位置；没有插入、删除、跨 token 交换或多次修改同一位置。以固定近邻顺序广度优先搜索，位置严格递增，避免重复路径。

| 预算 | 默认 | 硬边界 |
| --- | --- | --- |
| 最大替换位置数 | 2 | 1..2 |
| 总生成分支数 | 512 | 1..1024 |
| 输出候选数 | 8 | 1..32 |

每生成一个分支即消耗预算，即使不命中词表也计数；候选必须命中给定词表。预算耗尽就停止并返回 `Stats::truncated=true`，不在后台继续枚举。没有随机数、概率重排或时钟预算；队列和中间字符串同样受分支数与 token 长度约束。

### 原始路径不可丢弃或自动替换

- `Suggestions::original()` 始终是原始、完整 composition。若原 token 已在词表中，立即返回 0 个建议 / 0 个分支，干净输入不被更改。
- `Suggestions::publish(ime, original_ticket, first_id)` 核验 raw 输入仍完全匹配，并使用原始预留票据。错误 scope / 旧票据仍由事务拒绝，不能回包时补票。
- 发布的修正候选只替换指定拼音段，保留此前字节不变，消费前缀到该段结束；后续空格、英文、URL、Emoji 都留在本地 buffer 中。该修正不跨段编辑，不代表文档替换长度。
- 新增 `ImeTransaction::publish_raw_preferred`：可以展示触点备选，但 `preferred()` / Space / Enter **仍返回 ID 0 的未纠错原文**。修正只有显式点击其稳定 candidate ID 才可提交。普通 `publish` 的原有首选语义不变。
- UI 必须从不可变快照渲染并使用 preferred_press，不得自己把 alternatives[0] 当首选。若后续先解码成中文候选，同样需要明确的旁路展示策略和独立质量评测，不能借容错功能悄悄改变既有干净输入首选。

### 确定性旁路评测

固定 1000 轮损坏输入，循环四条人工夹具：`nihso→nihao`、`nohso→nihao`、`zhomg→zhong`、`pinyon→pinyin`。

- 原始路径精确召回：0/1000；
- 默认预算内旁路召回：1000/1000；
- 另跑 1000 轮词表内干净输入：误改 0/1000，且不产生容错备选；
- 另有键表全部 26×26 几何 / 对称性校验、1 处与 2 处距离区分、受保护 token、极小预算截断、混输前缀消费与原文首选不变测试。

这只是小型正确性夹具的召回增益，**不是通用拼音词表准确率或真实触点 benchmark**。布局 / 词表接线后仍需真实误触与干净输入旁路语料评测；不允许据此宣称生产环境 100% 召回。

## 2. 可撤销学习与个人词频

### 本地学习授权

`LearningStore::record(sample, current_ime, semantics)` 只接受 `ack(Applied)` 后 `take_learning()` 返回的**不可 Clone 一次性 LearningSample**。其 scope / candidate_id 改为只读 getter，宿主无法通过修改字段把旧授权重标为新授权。

必须在成功 ack 后、下一次编辑器事件前同步消费：
- 当前字段仍须 `policy.permits(DataUse::Learning)`，也就是 Normal 且允许个性化；
- session 与 editor_generation 必须匹配；当前 context_revision 必须恰为 sample revision + 1（成功 ack 的推进），且 phase 为 Acked；
- scope 溢出、手动编辑 / 刷新、切框、隐私变化后拒绝旧 sample；
- OutcomeUnknown、NotApplied、取消、Preview、raw、密码、Unknown、禁止学习字段不会由事务产生有效学习样本。本模块也再次检查，不能把“恢复完成”当作学习确认。

### 三类语义，不混淆计数

每条有效样本的目标文本来自 confirmed candidate，调用者不能另传一个无关目标词。

| 类别 | 语义键 | 计数 |
| --- | --- | --- |
| FrequentWord | 已确认目标词 / 短语 | 每条有效事件 +1 |
| PersonalCorrection | 显式原文 → 已确认目标词 | 每条有效事件 +1 |
| Association | 显式前词 → 已确认目标词 | 每条有效事件 +1 |

原文 / 前词是调用者明确提供的个人语义数据，不是 Core 自动采集的 surrounding text，宿主须有使用许可；每个字段非空且至多 **128 scalar**，个人纠错不允许原文等于目标。按原始字节匹配，不做大小写折叠 / Unicode 归一化。

`pause(class, true)` 只暂停该类新学习，不删除已有词频、不影响其它类别；暂停时 record 消费并拒绝样本，不排队到以后补学。暂停属于本地当前策略，**不进入同步快照**，恢复时由宿主偏好独立设置，远端不能通过同步取消本地暂停。

### 幂等事件与撤销

- 每个本地事件 ID 为 `(replica: u128, sequence: u64)`；replica 必须非零、稳定且唯一。sequence 使用持久高水位递增；合并后推进到已见 clock，溢出拒绝，绝不回绕。
- dataset ID 标识一个个人数据命名空间；不同 dataset 的快照拒绝合并。运行中的 store 不提供 public Clone，避免意外复制可写 replica / 计数器。
- 词频由当前有效事件数量推导，不导入一个可被重复相加的累积 count；同一事件重放 / 同一快照重复合并不重复加频。
- `undo(event_id)` 移除恰好一条 +1 事件，并保留目标 ID 的反向墓碑；重复撤销无操作，不会减成负数。反向墓碑可先于原事件到达，之后的旧事件不能复活。
- 本地撤销未知 ID 返回 NotFound；同步快照可携带离线设备生成的反向墓碑。已撤销事件正文不再保留在 store 的事件集合中。

### 彻底删除的 delete-wins 语义

- `delete_key(key)` 清除该**完整语义键**的全部事件，保留仅含域分隔 SHA-256 指纹与删除 ID 的墓碑，不保留原词 / 前词 / 纠错原文。三个类别是不同语义键，删除一个不暗中删除其它类别。
- 键墓碑是本 dataset 内**永久屏障**：即使晚到离线事件的计数器更大，也不能复活该键；未来本地对该键重新学习同样拒绝。不是容易被新 timestamp 覆盖的 LWW 删除。
- `delete_all()` 清除全部个人事件、单条撤销与键墓碑，留下 dataset-wide `erased=true` 永久墓碑；任何旧快照合并都不能恢复正文，当前 dataset 不能再学习。若用户明确要求从头重建，需新 dataset ID 并协调全部同步端，不能静默抹掉删除屏障。
- 不会安全地自动 GC 墓碑：所有事件 + 反向墓碑 + 键墓碑最多 **4096 条**；到上限明确拒绝新记录 / 超预算合并，不丢旧墓碑腾空间。
- “彻底删除”指当前 store / 新导出中不再含对应正文且重放不复活，**不承诺 String 内存安全擦除，也无法召回用户已导出或远端仍保留的旧副本**。指纹可被词典猜测，不是匿名化方案；同步端必须落实删除和加密保存。

### 语义同步结构与合并

`Snapshot` v1 可 encode / decode / merge，包含 dataset、durable clock、有效事件（语义键 + EventId）、撤销目标 ID、键删除墓碑和全库删除标志。**不包含 session、editor、scope、candidate revision、press lock、ASR / PCM、active policy 或暂停状态**。

- JSON 输入最多 **8 MiB**，解析后还要验证版本、dataset、合法非零 ID、clock、文本长度、重复 ID 冲突和 4096 条预算。
- merge 在有界副本上完整验证、处理后一次替换；冲突、未知版本或超预算均不部分修改当前状态。相同 ID 不同语义载荷、把同一 ID 用作新增与删除等冲突会拒绝。
- 在预算内且无身份冲突的有效数据采用集合并集、撤销优先、删除优先，支持幂等与乱序到达。各端最终收到相同数据后收敛；超预算必须由宿主显式处理，不能声称丢数据后仍收敛。
- snapshot 只接受经过用户授权和认证的个人同步数据，不是任意网络端生成 LearningSample 的入口；远端历史事件真实性依赖同步身份和传输保护。Core 不提供联网、端到端加密或持久化实现。
- 宿主必须原子保存个人快照和 ID 高水位，不能用旧备份在相同 replica 下分叉写入。重新建副本时分配新 replica，并先导入现有语义快照；不得将 u128 / u64 ID 经 JS Number 传递，跨桥使用不透明 JSON 字节、十进制字符串或 BigInt。

## 3. 测试与验证命令

本批测试无网络、设备、随机数、时钟或 sleep。

- 容错：几何近邻表、1/2 处替换、词表命中、原始路径与首选保留、边界保护、预算 / 无效输入、stale raw 输入拒绝、1000 轮召回与干净输入基线。
- 学习：confirmed ack、三类区分与暂停、单条反向事件、幂等合并、乱序撤销、永久键删除与全库删除、离线事件防复活、隐私 / 旧授权 / Unknown 门禁、导出不含运行态、JSON 大整数往返、版本 / dataset / 冲突 / 配额 / 计数器溢出。
- 固定 1000 条学习事件，每 5 条撤销 1 条，重复 / 双向同步后精确期望 **800 有效词频 + 200 撤销墓碑**，无重复加频，两副本语义快照一致。

在 `openless-all/app`：

```bash
cargo test -p openless-core --lib ime_touch_tolerance --locked
cargo test -p openless-core --lib ime_learning --locked
cargo test -p openless-core --locked
rustfmt --edition 2021 --check crates/openless-core/src/ime_touch_tolerance.rs crates/openless-core/src/ime_learning.rs crates/openless-core/src/ime_transaction.rs crates/openless-core/src/ime_transaction/tests.rs crates/openless-core/src/ime_mixed.rs crates/openless-core/src/ime_asr.rs
# worktree 根目录
git diff --check
```

## 4. 接线边界

本批仍不改变 Android InputConnection 或鸿蒙 inputSession 的现有输入链路，也不自动替换其旧个人词库。[第四批](ime-core-phase-four.md) 已提供单写者桥接 Actor 与 Fake-Host 套件，验证唯一提交路径、UI 原文首选、confirmed sample 消费、撤销 / 删除传播、ASR 取消与桥接 ID 精度；真实持久化和两端原生适配 / 真机接线仍待后续实现，不得并行保留第二条自动粘贴 / 输入兜底。iOS 不在范围内。
