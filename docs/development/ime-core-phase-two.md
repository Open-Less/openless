# IME 第二批：混输消费边界与完整音频 ASR 回退

适用范围：**仅 Android / 鸿蒙的共享 Core；不用于 iOS 或桌面**。本批不修改现有宿主链路，不声称已接线，也不增加网络、系统写入、自动提交或异步运行时。

入口：
- `openless_core::ime_mixed`：有界、无损混输切分与候选构建。
- `openless_core::ime_asr`：完整 PCM 缓冲、独立 ASR attempt 与云→本地回退。
- [第一批事务契约](ime-transaction-contract.md)：编辑器身份、候选票据、唯一宿主写入与 ack 仍以此为准。

## 1. 混输边界

`MixedInput::new` 接受最多 **4096 Unicode scalar** 的本地 composition；超限明确拒绝，不截断。使用 `unicode-segmentation = 1.13.3` 的 extended grapheme clusters（UAX #29），消费范围仍使用事务契约的 scalar 坐标。新增直接依赖复用 Cargo.lock 已锁定的包，不更新其它依赖版本。

### 确定性规则

| 内容 | 切分 / 消费 / 修改规则 |
| --- | --- |
| 汉字 | 按字素切分，含扩展汉字区与变体选择符；普通中文仍可逐字前缀消费 |
| 英文 / Unicode 非汉字词 | 连续词和数字作为整体；内部的 `.`、`_`、`-`、`'` 在后接词或数字时保留在同一 token；大小写和组合字符原样保护 |
| 数字 / 版本 | `123.45`、`v2.0.4`、`V2_0` 等整体保护，不允许消费到版本内部；这是词法保护，不验证版本是否合法 |
| URL | 大小写不敏感的 `http://` / `https://` 起始，后接 ASCII 可打印 URL token；空白、汉字、Emoji、括号、引号、逗号、分号、感叹号终止；末尾 `.`、`:`、`?`、`#` 归为后续标点，不纳入 URL |
| 空格 / 换行 | 连续空白独立成段，包含 CRLF 字素；不自动插入、删除、折叠或归一化；消费前一词不暗中消费后一空格 |
| 标点 | 独立成段，归原文所有；仅上表明确的词内连接符 / URL 内符号属于对应 token，不猜测排版 |
| Emoji / 其它符号 | 每个 extended grapheme 原子消费，包括肤色、ZWJ 家庭 / 职业、旗帜、keycap、独立组合符号；不以 UTF-16 长度计算 |

示例：

```text
用 Docker 部署         → 用 | ␠ | Docker | ␠ | 部 | 署
更新 v2.0.4 版本        → 更 | 新 | ␠ | v2.0.4 | ␠ | 版 | 本
看 https://a.io/x. 好   → 看 | ␠ | https://a.io/x | . | ␠ | 好
```

**有意限制**：本批不是自然语言排版、拼音解析、URL 校验器或完整 IRI 解析器。不支持将带汉字 / 非 ASCII 字符 / 嵌套括号的 URL 自动识别为一个 URL；此类 URL 应先以 percent-encoding / ASCII 域名表示，或走显式原文入口。未识别内容仍逐字节保留、按字素保护，但不能声称整个 Unicode URL 都是同一消费单元。URL 与句末标点有歧义时按上表固定规则处理，不根据模型猜测。

### 与事务候选衔接

1. 从当前 `snapshot.raw().text()` 构造 `MixedInput`，不要复用旧 composition 的切分。
2. 在计算前统一 `ime.reserve_candidates(source)`，保留原票据。
3. 选择 `is_consume_boundary(end)` 为真的非零前缀；`candidate(id, end, edits)` 构造 `Candidate(..., 0..end)`。只有显式列出的汉字段可替换；英文、数字、URL、空白、标点、Emoji 不可由此接口修改；重复编辑、空替换、超限输出均拒绝。
4. `ime.publish(original_ticket, vec![candidate])`，通过现有快照 / press / pending / host_write / ack 路径提交。原文 ID 0 仍由事务自动提供，不使用混输候选冒充原文。
5. Applied 后只从本地 composition 消费 `0..end`，不把它解释为文档删除范围。例如 `用 Docker` 消费 8 个 scalar，保留 ` 部署`；宿主文档仍替换完整已验证选区。

该 builder 是可选的保守混输路径，不改变既有纯中文转换器、拼音处理或纯英文 raw 路径。直接构造 `Candidate` 的生产者仍需自行履行本契约；`ImeTransaction` 不会替所有生产者自动分词。若需要改变空格 / 英文等受保护内容，应通过另一种明确的用户编辑能力，而不是混输候选偷偷修改。

## 2. 完整音频与 ASR 生命周期

### 音频界限与所有权

- `AsrRecording::new(recording_id, ime, sample_rate, max_samples, current_access)`：mono signed i16 PCM，固定采样率 **8000..48000 Hz**；上限必须非零、至多该采样率的 **60 秒**，且不超过 **2,880,000 samples（约 5.76 MB PCM）**。宿主应配置更小的实际预算。
- 从录音开始的**第一帧**起逐块 `push`。不能先发送云端、只在失败时开始缓存，也不能只保留 VAD 后半句 / 环形缓冲尾段；Core 无法恢复宿主在 push 前丢掉的帧。
- 本批选择“完整录音封口后派发”，**不做实时流式上传**。`start` 封口后才返回一次性 `AsrAttempt`；后续 push 被拒绝。达到精确上限可派发；再来一帧则整条录音失败并释放，绝不将截断音频伪装成完整回退。
- 云 / 本地 attempt 共享同一个不可变 PCM allocation（`Arc<Zeroizing<Vec<i16>>>`），不拼接转写结果、不补发前半句、不复制第二份 Core 缓冲。
- Core 在完成、失败、取消、scope 失效或隐私拒绝时释放自己的音频所有权。**宿主持有的 attempt 也必须在完成 / 取消后释放**；最后一个所有者释放时 zeroize。Core 无法收回已交给宿主任务 / 服务器的数据，也不声称远端数据被清除。
- 宿主若要跨 JNI / N-API 传递字节，应自行限定副本数量、长度和生命周期并擦除临时副本；不要记录 PCM、转写正文或加入崩溃附件。

### 状态转换

```text
Recording ─ push 全部 PCM ─ start(current scope + access)
  ├─ 不允许 / scope 已失效 / 超限 / 空音频 → Cancelled / Failed（无派发）
  └─ Running(Cloud attempt 1 或 Local attempt 1)
       ├─ Final 非空完整转写 → Completed → 一次性 Transcript
       ├─ Cloud Failed / 空转写
       │    ├─ 同 scope + 本地当前允许 → Running(Local attempt 2，同一完整音频)
       │    └─ 否 → Failed / Cancelled（释放，不自动写入）
       └─ Local Failed → Failed（无第 3 次尝试）
任意活动状态 ─ cancel / check 发现失效 → Cancelled
```

- `AttemptToken` 包含录音 ID、完整 Scope、attempt、backend；回调只能完成当前精确 attempt。旧云回调不能确认正在运行的本地 attempt；重复成功、取消后迟到回调或其它录音 token 均拒绝。
- grant 入队不是实际上传许可：宿主必须在串行 actor 上、**真正向 provider 交出 PCM 前**再次调用 `validate_attempt(current_ime, current_access, token)`。如果排队期间切入敏感字段、撤销许可或取消录音，校验拒绝，不得上传；已开始的请求仍需宿主主动取消。该检查不承诺跨线程网络派发与系统焦点事件的原子性，宿主须保持事件串行并处理取消。
- 一个 IME actor 同时只拥有**一个活动录音**；重开录音必须先 cancel 旧实例并取消 / 释放宿主任务。`recording_id` 在延迟回调存活期内唯一，不重用；本批无全局录音注册表。
- 部分识别文本不发布：只有 Final 产生 Transcript；网络错误、超时、流中断或只有 partial 都由宿主报告 `Recognition::Failed`。超长 Final（>4096 scalar）终止而不是截断或上传重试。
- 当前许可撤销时采取 fail-closed：不接纳原结果，也不趁机自动换通道；取消后需要重新取得许可开始新录音。

### 隐私先于上传

`Access` 每次派发 / 完成必须来自**当前**用户和网络许可，不可一直传旧缓存值。Core 同时核验当前 `ime.policy()`：

| 字段 | 云授权 | 本地授权 |
| --- | --- | --- |
| Normal | 仅 `cloud_consent=true` | 仅 `local_enabled=true` |
| Password / Unknown（含宿主映射的敏感字段） | **始终禁止，不能由 consent 覆盖** | 仅 `local_enabled && sensitive_local_opt_in`；默认关闭 |

敏感属性不可靠时映射为 Unknown，而非 Normal。敏感字段默认连录音实例都拒绝创建；明确允许本地语音时第一条 attempt 就是 Local，**不存在“先云上传、失败再转本地”**。策略 / 焦点变化必须立即触发 `enter_editor` 和 ASR cancel；用户撤销录音许可同样立即取消。Core 是授权状态机，不自建上传器；宿主禁止绕过 grant 直接上传。

### 与宿主写入严格解耦

- 每次 push / start / complete 和最终 `Transcript::install` 都重新验证完整 Scope（session、editor_generation、context_revision），并要求可用 snapshot。手动输入 / 编辑、光标变化、切框、清空、刷新失败均让旧结果失效；本批选择**直接丢弃**，不自动使用旧锚点，也不自动复制。
- 事务处于 PendingCommit / Retryable / HostWrite / OutcomeUnknown 时 ASR 返回 HostBusy，不修改或重试宿主事务。ASR attempt 2 与 `WriteToken.attempt` 是完全独立的计数体系。
- 完成后 Transcript 只返回一次。`install(self, ime)` 再次校验后将转写安装为**新的本地 raw composition**并刷新 scope，不调用 host_write、不返回文档消费授权、不学习。手动编辑发生在 complete 与 install 之间同样会拒绝旧结果。
- 宿主必须序列化“验证 + install”，再正常渲染，只有用户显式选择提交才走新的 press → pending → host_write。`OutcomeUnknown` 的禁止重放与排空 / 读回恢复协议不受 ASR 成败影响。

## 3. 确定性回归与评测基线

新增测试不使用网络、录音设备、随机数、时钟、sleep 或模型；将 PCM chunks 和识别结果显式注入。

- 混输：例句精确切分、大小写与空格无损、版本 / URL 原子消费、组合字符 / VS / CRLF / 旗帜 / 肤色 / ZWJ / keycap 字素、边界拒绝、空输入 / 上限、仅允许中文显式编辑、事务选区与消费范围分离。
- ASR：云直接成功、本地直接成功、云失败后同 allocation 的**全部 PCM**回退、回退失败不再重试、错 token / 迟到云回调 / 重复回调、空音频 / 溢出 / 超长文本、许可撤销、scope / 编辑器变化、失败 refresh、手动编辑、宿主提交屏障、零上传敏感字段 / 排队时权限变化、Core 与宿主 grant 的释放生命周期。
- 混输固定 **1000 条**输入：每段结束都重构正确前缀，全文字节无损，0 个受保护 token 内部消费。
- ASR 固定 **1000 轮**完整音频云失败：每 5 轮手动编辑一次；期望 **800 次完整音频本地成功安装、200 次 stale 拦截、0 次自动宿主写入**。
- 第一批 1000 轮按下锁基线保持不变。

在 `openless-all/app` 执行：

```bash
cargo test -p openless-core --lib ime_mixed --locked
cargo test -p openless-core --lib ime_asr --locked
cargo test -p openless-core --locked
rustfmt --edition 2021 --check crates/openless-core/src/ime_mixed.rs crates/openless-core/src/ime_asr.rs
# worktree 根目录
git diff --check
```

这是确定性正确性基线，不是实际 ASR 准确率或手机端延迟 / 峰值内存测量。真正接线后还需验证采样率、全 PCM 顺序、系统字段事件、桥接字节副本、Android / 鸿蒙 UTF-16 边界与取消回调时序。

## 4. 第三批规划与进展

下列规划中的有限触点容错、可撤销学习已在 [第三批 Core 说明](ime-core-phase-three.md) 实现；Android / 鸿蒙真实宿主单路径接线仍是后续工作。

1. **有限触点容错**：仅对本地拼音 / 键位邻近误触生成有界备选（限定编辑距离、候选数和预算），保留原文与大小写保护；不跨 URL / 数字 / Emoji 边界猜测，不在提交时偷偷改首选。加入固定误触语料与正确输入不退化基线。
2. **可撤销学习**：给 confirmed ack 学习样本分配可追踪事件 ID；学习写入幂等，撤销是反向事件，关联具体样本而非删除整个词条；隐私变化即撤销未落库授权，受限字段不产生事件。OutcomeUnknown 仍不学习。
3. **Android / 鸿蒙单路径接线**：先建立串行 actor 与 opaque token/handle，所有用户输入 / 选区 / 焦点事件推进 scope；只有 Core 仲裁器授权一次系统写入，关闭旧自动粘贴 / 写入兜底。Android 核验无系统 composing region；鸿蒙核验 inputSession 的精确替换语义。先用 fake host 验证错序 / 断连 / 部分写入 / 排空，再小范围真机接线，不同时改多条宿主提交链。
