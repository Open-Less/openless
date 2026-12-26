# PR #1544 后端收口与 deep-dive 核查

## 双端候选合同

Android 与鸿蒙的 Pro Actor 都使用同一套按 SHA-256 锁定的 Rime Ice 派生词表。全拼的原生精确候选优先，简拼及混合简拼既能扩展 Rime 查询，也可以直接召回词表中的词，不依赖扩展查询有回包。`红烧排骨` 在原有 24,000 词截断线之外，因此由同源的日常词补录规则保留。

未召回中文转换时，从 `8105.dict.yaml` 取最长匹配的拼音前缀，最多展示 8 个单字。若只消费部分拼音，保留原文首选；明确选择单字后只消费已匹配前缀，未匹配后缀仍归组合缓冲。拼音与混输的整段原样候选统一使用 ID 0，其他英文词及补全保留；不去掉手写等显式选择的同文候选。同文异消费范围的候选在分阶段回包中不互相覆盖。

## 默认端侧语音包

`zipformer-zh-14m-streaming` 与其他 Sherpa 模型同在 Core 的 `ModelCatalog::standard()`，由通用 Local ASR API 枚举和管理，安装到 `<models_root>/sherpa-onnx/zipformer-zh-14m-streaming/`。固定版本、文件大小和 SHA-256 直接由统一目录维护，不再有 IME 专用清单。上游模型卡标注 Apache-2.0，中文、共 30,975,688 字节，encoder/joiner INT8、decoder FP32（与现有 Android/桌面 Sherpa transducer 文件布局一致）。没有提交权重，也没有替换桌面语音唤醒的中英模型。Sherpa 的 `Online` 指流式模式，不表示联网。

宿主显式调用 ModelStore 下载，复用暂存、逐文件哈希校验和原子发布；准备 worker 调用 `VerifiedPackage::open(&store)`，由同一 ModelStore 解析安装目录并验证 ready 标记、文件类型、大小、摘要，再持有不可变安装代际。`OfflineImeBackend` / `OfflineImeStream` 接收 16 kHz 单声道 PCM16，返回草稿快照而非直接写入宿主。回包沿用语音 scope/generation；无法可靠对齐时使用 `UnalignedHypothesis`，不能用已喂入的音频长度冒充文字覆盖区间。未安装或运行时不可用须显式失败，不暗中切系统 ASR 或上传音频。

Android 的 `rust/src/asr.rs` 和 `rust/src/asr/models.rs` 已使用 Core ModelStore 与 Sherpa family 路由，没有需同步的 Android 私有模型枚举。桌面模型选择器补上同一模型 ID。本次不切换 IME 生产语音链路；鸿蒙 runtime 及断网真机准入仍属后续工作。

## 十份设计文档的后端复核

| deep-dive 文档 | 当前后端对应与边界 |
|---|---|
| `00-MASTER-OPENLESS-BLUEPRINT.md` | 核对触点纠错、Rank32、语音状态与资源层；延迟、PSS 和冷启仍是真机门槛。 |
| `01-qwen.md` | 保留 Rime 精确通路，补 Core 有界简拼/单字召回；不引入私有词表或 LM。 |
| `02-doubao-wxkb.md` | `ime_transaction` 的 revision、按下身份和 ACK 写入约束不变；补同文异消费范围保留和原文去重；语音仍走草稿事务。 |
| `03-xiaoyi-ifly.md` | `ime_spatial`、`ime_correction`、拒绝/学习侧车及隐私门禁已有接点；未开启额外用户校准或默认自动纠错。 |
| `04-baidu-sogou.md` | `ime_dictionary` / `ime_resources` 负责词典与资源代际；不重写 Rime userdb、不新增私有模型格式。 |
| `w2-01-correction-touch.md` | 触点不改 raw，查询旁路及精确层保持分开；单字前缀不会吞掉未匹配后缀。 |
| `w2-02-reranker-personalization.md` | `ime_reranker` 已有 Rank32、影子/回退和确认后学习；不为单字前缀伪造原生全覆盖证据，不修改模型上线开关。 |
| `w2-03-voice-memory-latency.md` | 核对 `ime_speech` 样本时间轴、分阶段超时及 `ime_resources` 所有权；补显式可校验的本地模型及后端契约。 |
| `w2-04-frontend-rendering.md` | 核对候选整批发布与稳定 ID 边界；VSync、绘制缓存和性能测量属平台。 |
| `w2-05-frontend-touch-ux.md` | 核对首批租约、补充结果和提交范围；热区、手势与窗口动画属平台。 |
