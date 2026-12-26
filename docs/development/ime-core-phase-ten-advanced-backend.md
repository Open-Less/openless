# IME 第十批：有界空间触控、智能退格、上下文与滑行后端

**仅 Android / 鸿蒙；纯后端，无 UI、无新前端入口，不改旧 IME 主路径，不涉及 iOS。**

本批交付可运行的 Core 算法、Registry JSON 命令、唯一执行器 Undo 事务及双端后端契约。默认 native Registry 仍是 PreviewExecutor；真实 InputConnection/inputSession 的采样、最终 guard 与读回实现仍须平台接线。不能将本文当成已部署的产品质量/延迟承诺。

关联：[事务契约](ime-transaction-contract.md)、[Registry](ime-core-phase-seven-native-bridge.md)、[双端执行器](ime-core-phase-nine-backend-parity.md)。

## 1. 2D 贝叶斯触控与动态热区

实现：`ime_spatial.rs`，通过 `ime_touch_tolerance` 重导出 `decode_touch` / `decode_glide` / `next_letter_priors` / `TouchCalibration`。

标准 QWERTY 中心坐标归一化到 [0,1]：顶排 q..p 为 x=0.05+0.1i,y=0.17；中排 a..l 为 x=0.10+0.1i,y=0.50；底排 z..m 为 x=0.20+0.1i,y=0.83。自定义/横屏/分裂布局不能静默使用这份固定布局。

对每个合法字母计算：

```text
log score(key) = -0.5 * ((x-center.x-dx)^2/sx^2 + (y-center.y-dy)^2/sy^2)
                - log(sx) - log(sy) + log(prior(key))
posterior      = exp(log score - max score) / sum(exp(log score - max score))
```

- 这是 **2D Gaussian 空间似然 × 合法下一字母 / LM prior** 的联合打分，log-space / log-sum-exp 防止下溢。
- prior 来自可信后端语言/拼音模型，必须有限且在 [1e-6,1]，最多26个不同小写ASCII字母；不合法的下一字母从 prior 列表中省略，不猜测为合法。
- `next_letter_priors` 也可从有限拼音字典按 prefix 累加词权重并归一化，得到合法下一字母分布；它不是训练过的句法模型。
- 高 prior 改变贝叶斯决策区域，等效动态热区权重，不修改键盘 UI 或实际触摸布局。
- 返回1..16个候选，posterior 先对全部合法键归一化，再截断；因此截断列表 posterior 总和可能小于1。
- 拒绝 NaN/Infinity、范围外坐标、重复键、非法prior及超预算输入；分数始终有限。排序按分数、字母稳定打破平局。

### 个人偏移在线校准

- 仅 Normal + allow_personalization，使用后端明确确认 intended_key 的观测；不能把算法自己的猜测再次当作正确标签自训练。
- 最多256次观测，按Welford在线维护均值/方差；每次偏移clamp到±0.08，防止单个离群点把热区推过多键。
- base sigma=(0.055,0.09)，方差在线调整后限制 sx=[0.035,0.12]、sy=[0.05,0.16]。
- 只保留 count / aggregate，不保存触点历史，不导出/上传/同步，不记录日志。
- 关闭个性化时解码仍可用，但直接使用零偏移固定sigma，**不读取个人统计**；Password / Unknown 连候选解码都拒绝。
- stats需Learning许可；`clear_touch_calibration` 为显式删除操作，一键清零，私密字段也可清除但不返回旧值。

## 2. Glide / Swipe 轨迹解码

同模块 `decode_glide`：

1. 轨迹限制2..256个归一化点，重复点可存在；总长度接近0时拒绝，不伪造单键滑行。
2. 按弧长重采样到32点，不按输入采样密度加权；提取最多16个显著拐点（含首尾）。
3. 用字典词生成几何模板，连续重复键合并（hello 的 ll 不产生零长度段），同样重采样32点。
4. 分数 = Gaussian平均几何代价 + 拐点到模板距离惩罚 + 轨迹/模板长度差惩罚 + log(word prior)。
5. 输出1..16个有界词候选，稳定排序；不自动提交、不修改原文、不产生学习样本。

字典最多1024个不同词，每词1..32小写ASCII、prior范围同上。单一重复键的零长度模板跳过；不支持用这套模板猜测中文笔画或任意Unicode词形。英文大小写/专名、数字、URL和Emoji的原文路径仍由原有Mixed/Raw入口处理，不能自动变成小写词。

这是确定性几何模板+外部先验解码器，不是宣称达到商用大词表滑行准确率；真实手指轨迹与语言先验质量需独立语料验证。

## 3. 句级上下文预测、混输空格与连打

实现：`ime_context_prediction.rs`。

### 下一词

- 只使用 Core 当前 `textBeforeCursor` 有限128-scalar窗口，不复用句首/录音开始上下文。
- 字典最多1024条 `(left,next,weight)`，左右非空且≤128scalar，匹配当前窗口后缀。
- 匹配起点必须是 MixedInput 段边界，不能从 Docker 的 cker 或 URL/版本号内部误触发预测。
- 分数含字典权重、匹配上下文长度，以及允许个性化时的 confirmed Association 词频（至多64次加权）。关闭个性化后计数为0，不查个人词频。
- 同文本去重、最多16项；无命中就返回空列表，不凭空编造句子。

### 空格策略

`preserve` 默认完全保留待插入文本；`suggest_boundary` 显式启用后仅建议**插入文本两侧**的边界空格：
- 汉字↔英文、汉字↔数字/版本、英文词↔英文词之间建议空格；
- 已有空白、标点、Emoji、URL、数字与数字之间不盲目加空格；
- `用` + `Docker` + `部署` → 建议 ` Docker `；
- `更新` + `v2.0.4` + `版本` → 建议 ` v2.0.4 `；
- 不修改任何URL/版本/组合字素内部，不自动回删宿主文本。

每侧上下文≤128，插入文本≤4094 scalar，为两侧空格预留空间。返回仅为候选建议，采用后仍要通过正常候选/输入/提交仲裁；不作为隐藏编辑操作。

### 长句拼音切分纠错

- 有界Viterbi DP，输入1..128小写ASCII，词典最多512条，拼音term≤16字母，输出term≤128scalar，最多32段、总输出≤4096scalar。
- 对整句最多0..2个不同位置的几何相邻键替换（复用第三批近邻表），保留原始raw。没有跨URL/大写/数字/Emoji/组合字符纠错。
- 每个尝试term都计入edge预算，无论是否命中；预算1..131072。耗尽返回 raw-only + truncated，不返回看似完整的半句。
- 分数由词权重×覆盖长度与替换惩罚组成，支持长句连打的确定性分词/纠错假设；不内置大型语法模型或联网请求。
- 本实现不搜索任意漏键/插键与全局最优自然语言句法；此前触点/候选生成器仍可提供其它假设。预算内无路径时正常返回None，不破坏原输入。

## 4. Smart Backspace / Undo Commit（同一仲裁器）

实现：`ime_transaction/undo.rs`；事务新增 `WriteKind::{Commit,Undo}`，不序列化 HostWrite 授权对象。

### 有限快照

正常 **Applied、仍为当前scope、Normal字段** 的提交保留一个最多4096scalar/32候选的短命快照：原本地composition、指针按下时的候选映射（不是后来异步重排后的列表）、实际写入文本、原文档选区与原token。每个新输入、refresh、光标移动、焦点/策略切换、取消或新的提交都会失效。Password/Unknown不缓存，也不允许Undo。

快照不持久化、不序列化/导出/同步、不日志记录。普通String释放不承诺安全擦除。原生executor必须自行保留确认前选区内容与完整写入回执；没有这份证据时Undo不可用。

### 三步协议

1. `arm_undo_commit(token, document_revision, selection, replaced_text)`
   - 必须原commit的精确token、Applied后的同scope、native已读回的折叠caret。
   - `HostExecutor.verify_undo_receipt` 必须同时证明：保留的**写前**选区内容与 replaced_text一致，当前文档插入区确实等于Core写入文本，当前editor/version/selection匹配。默认实现false，所以旧/Preview执行器安全拒绝。
   - replaced_text长度必须等于原选区长度，最多4096；不能由UI猜测。一次arm，不能在外部编辑后给旧journal补新版本。
2. `smart_backspace`
   - 重新inspect实际客户端，要求同editor/字段、Verified、无系统composing，**精确相同document_revision与caret**。
   - 新建一个全新transaction/token，通过原 `host_write → sole executor → ack` 路径，对精确已写入区执行 `Undo` 替换。
   - Undo允许空replacement（撤销纯插入）；普通候选仍禁止空文本。consume_range为0..0，只是Undo标记，不消费本地buffer。
   - HostWrite携带预期被撤销文本，native必须最终核验当前区间内容、scope、version、selection后替换；不能从前端JSON重建此能力。
3. Undo `Applied` 后 `restore_undo_editing(document_revision,selection,before,after)`
   - 必须再次读回native实际状态、版本严格推进、caret等于恢复后位置，Core scope仍一致。
   - 恢复旧本地composition和候选内容，但使用**全新candidate revision与scope**，旧press handle不能复活。
   - 读回前不展示可提交快照，不沿用旧文档anchor；原文与候选后缀仍是本地buffer。

Undo也是一次系统编辑，不是事务回滚：NotApplied不重放、部分成功/超时/丢回执仍是OutcomeUnknown屏障；不能再自动“redo补回去”。Undo不会产生新的学习/拒绝记录；原学习事件的单条撤销仍使用第三批明确的undo_learning接口，不隐式删全词频。

Scope latch现在允许“无渲染快照但有唯一Undo在途授权”的情况；任何invalidate包括counter耗尽失败refresh都撤销该授权。已进入OS的调用不可撤回，仍需ack/Unknown恢复。旧Snapshot/版本/焦点不能触发第二次撤销。

## 5. Registry JSON 协议（保持wire v1扩展）

所有新增命令沿用现有 Envelope 与规范字符串ID，经 `ImeActorRegistry` 与两端现有3个native方法转发，**没有新UI/JNI/N-API写入函数**。

| command | 参数 | 事件 |
| --- | --- | --- |
| spatial_decode | scope, point{x,y}, priors[{key,probability}], limit | spatial_decoded |
| pinyin_next_letters | scope, prefix, dictionary[{word,probability}] | next_letters |
| calibrate_touch | scope, intended_key, point | touch_calibrated（count/dx/dy） |
| touch_calibration_stats | 无 | touch_calibrated，受Learning门禁 |
| clear_touch_calibration | 无 | touch_calibration_cleared，不返回旧数据 |
| glide_decode | scope, points, dictionary[{word,probability}], limit | glide_decoded |
| predict_next | scope, dictionary[{left,next,weight}], limit | predicted |
| suggest_spacing | scope, text, mode | spacing_suggested |
| segment_pinyin | scope, dictionary[{pinyin,text,weight}], max_edits, budget | pinyin_segmented |
| arm_undo_commit | token, document_revision, selection, replaced_text | undo_armed |
| smart_backspace | 无，原生可信退格命令 | 同一write_dispatched / acked |
| restore_undo_editing | document_revision, selection, before, after | undo_restored + state快照 |

计算命令必须当前完整scope + 可用snapshot，拒绝Pending/HostWrite/Retryable/OutcomeUnknown；隐私门禁在读取个人数据/上下文及执行候选词典算法之前（有界 JSON 结构解码仍发生在命令派发前）。采样/校准标签来源由可信native后端负责，不接触前端UI。

Spatial/Glide/Prediction/Segmentation结果是**建议**，不发布自动纠错首选、不自动触发host_write。后台候选可选择采用，之后仍走现有票据/快照/显式提交。Core执行有严格预算的有限数学/DP；大模型或网络先验仍在外部独立执行域，禁止加载/等待任务占用actor或UI线程。

## 6. Android / 鸿蒙后端契约对齐

第九批的私有 `BackendWrite` 扩展可选字段，旧commit DTO保持兼容：

```text
kind = commit（默认）: 非空text, consumeEnd≥1, 不允许Undo区间字段
kind = undo: consumeEnd=0, replaceStart/end, expectedInserted, text可空
```

Undo要求expected选区为当前折叠caret，replaceEnd=caret，expectedInserted长度恰好等于撤销区间长度。两端都只对合法Undo允许空replacement，不能把普通空候选变成删除。

- Android `ImeInputConnectionPort.undoCommit` / API `replaceGuarded`；鸿蒙 `InputSessionPort.undoCommit` / API `replaceGuarded`。
- 旧API未实现精确区域能力时默认NotApplied；真实native实现要核验expectedInserted与document revision，选择区域与替换视为同一次尝试，部分失败Unknown，不使用反向删除补偿。
- `BackendOptions.advanced` 默认false；spatial/glide/prediction/undo_commit只有Normal+advanced；calibration/calibration_stats额外需Learning许可。
- 参数、特征开关、scope仍由可信native owner传递，不开放UI JSON执行器；第七批默认PreviewExecutor不激活写入。

## 7. 确定性测试与诚实基线

新增测试覆盖：
- 2D似然与先验共同改变首选、个人偏移/方差/上限/清除、1000个中心点精确命中、NaN/越界/私密字段拒绝；
- Glide弧长重采样、重复键模板、拐点上限、hello/help竞争、退化轨迹/上限与合法下一字母；
- 当前上下文后缀且不匹配token内部、confirmed Association加权和关闭个性化零读取、显式混输空格字节保真、长句DP纠错/预算raw逃生与1000轮重复基线；
- Undo纯插入空replacement、选区替换恢复、全新token、候选列表恢复、版本/焦点/光标变化、伪造native回执、Unknown不恢复不学习；
- Registry facade JSON往返与两端Rust入口转发；双平台Fake-Host使用同一唯一执行器完成Undo；Kotlin/TS对称测试精确区域撤销/空删除与高级门禁，旧20故障场景不退化。

本轮验证结果：Core **2251通过、0失败、12忽略**；鸿蒙Rust **9通过**；Android Rust **141通过**；Kotlin JUnit **13项通过**；绑定契约 **4项通过**；TS strict、ArkTS控制器、原20场景与新增Undo/高级隐私对称契约、mock N-API C++均通过。Core/鸿蒙零编译警告；Android Linux host仍有既有音频/捕获模块警告，Kotlin编译器有JDK Unsafe弃用提示。新增源文件无编译警告。

这些是合成几何/词典/故障正确性测试，不是商用触控/滑行/语法识别率，也没有真实Android/Harmony设备运行。浮点使用有界有限值与稳定排序，分数不作为身份，不承诺不同CPU的最低位浮点完全相同。

验证：

```bash
cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
# 根目录；按第八批设置Kotlin/JUnit/TSC缓存路径
bash scripts/test-ime-actor-adapters.sh
rustfmt --edition 2021 --check openless-all/app/crates/openless-core/src/ime_spatial.rs openless-all/app/crates/openless-core/src/ime_context_prediction.rs openless-all/app/crates/openless-core/src/ime_transaction.rs openless-all/app/crates/openless-core/src/ime_transaction/undo.rs openless-all/app/crates/openless-core/src/ime_host_bridge.rs openless-all/app/crates/openless-core/src/ime_host_bridge/tests.rs openless-all/app/crates/openless-core/src/ime_actor_registry.rs openless-all/android/rust/src/ime_actor.rs openless-all/harmony/rust/src/ime_actor.rs
git diff --check
```

## 8. 后端收官与上线边界

四项后端核心与协议/双端契约在本批实现，**不等同于生产系统已启用**。下一阶段必须为真实设备提供：坐标标准化/布局确认、可信意图标签、native完整写入回执和写前选区保留、精确版本与区域替换、scope最终guard、有限读回、外部worker许可门禁，以及端上真实质量/延迟/内存评测。

第十一批已增加 [前后端联合接入](ime-core-phase-eleven-frontend-integration.md)：真实客户端短字段验证与默认关闭的UI/私有邮箱/ack闭环；本篇未接线状态对应第十批交付点。真机验收仍必需。

本批不修改 PanelLayout / KeyHoldGesture / SymbolGesture，不改旧IME，不新增前端开关，不推origin。任何能力缺少native证据时保持拒绝或raw-only，不为了“功能齐全”绕过安全门禁。iOS不接入。
