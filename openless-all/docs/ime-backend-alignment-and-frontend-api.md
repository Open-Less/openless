# 输入法后端能力对齐清单与前端 API

> 当前状态说明
>
> Core 已实现 `Command::QueryNativeCandidates`，其 JSON 命令为 `query_native_candidates`。Android JNI 与 Harmony Rust actor JSON/live transport 从静态路由看可承载该命令。当前 tracked Android `OpenLessNative`/controller 和 Harmony N-API bridge/ETS `InputSession` 尚无完成生产查询调用与资源验证的静态证据。移动端既有解码仍依赖 Rime。事务 transport、模拟 host 测试、实际平台调用和真机验收分别记录，不能相互替代。下表中的生产接入只表达已获证据的范围。API 章节里的 JSON 是规划示例，实际协议仍以 Rust `Envelope` 和 actor/live-call 命令为准。

本文描述当前 OpenLess 输入法后端已经具备的能力、对齐证据、前端可调用边界和仍需外部验收的项目。能力名称采用产品功能语言，代码接口采用稳定协议名称。

| 能力 | 实现 | 生产接入 | 真实测量 | 当前结论 |
|---|---:|---:|---:|---|
| 全拼候选 | 是 | 否 | 否 | Core NativeImeEngine 已有候选图，移动端仍以 Rime 解码为主 |
| 九键/T9 | 是 | 部分 | 否 | Core 与客户端均有 T9 能力，但 NativeImeEngine 查询未接入移动候选主路径 |
| 双拼/形码 | 是 | 部分 | 否 | Core 有 scheme 和测试，前端路径仍有独立解码逻辑 |
| 简拼/混拼 | 是 | 否 | 否 | 有 Core 回放，缺真实端侧指标 |
| 拼音/触点纠错 | 是 | 否 | 否 | 有界 shadow 能力，未作为生产自动替换 |
| 候选事务稳定性 | 是 | 待验证 | 否 | Core 与 actor transport 有实现及模拟 host 测试，tracked 平台调用链和设备验收待补 |
| 候选重排 | 是 | 部分 | 否 | 有规则和可插模型，生产模型未证明 |
| OLZHNG1 语言模型 | 是 | 否 | 否 | 有解析器与哈希校验，尚无生产安装及代际刷新调用 |
| 个人词频/热词 | 是 | 部分 | 否 | Core 有能力，平台资源链路未闭环 |
| 敏感字段保护 | 是 | 部分 | 否 | Core 有测试，需平台端验证 |
| 语音草稿与润色 | 是 | 否 | 否 | Core 状态机存在，平台仍有旧直写路径 |
| OCR/手写 | 是 | 否 | 否 | 有适配器，缺移动端生产资源和测量 |
| 资源生命周期 | 是 | 部分 | 否 | Core 有校验/代际，缺移动端 staging |
| Android/Harmony NativeImeEngine | 是 | 未证明 | 否 | Core 查询已实现，transport 静态可达，平台生产调用和资源验证未闭环 |

| 能力 | 当前后端状态 | 对齐范围 | 验收方式 |
|---|---|---|---|
| 全拼候选 | 已实现 | 词典图、频率排序、长句 beam、候选分页 | 全拼 Top-1/5/20 评测 |
| 九键/T9 | 已实现 | 九键映射、长输入完整路径、补全和数字保护 | 九键回放、边界和乱序测试 |
| 双拼/形码 | 已实现接口 | scheme 解析、形码不透明编码、独立候选路径 | 官方 scheme golden 测试 |
| 简拼/混拼 | 已实现 | 字典支持的首字母、英文实体和中文混合 | 混合输入回放 |
| 拼音纠错 | 已实现受限候选图 | 有界编辑预算、音节边界、纠错排序 | 纠错错误率和误改率 |
| 触点纠错 | 已实现后端模型 | 触点证据、几何预算、隐私和学习门禁 | 触点回放和私有字段测试 |
| 候选稳定性 | 已实现协议基础 | ticket、stamp、generation、候选 ID、旧结果拒绝 | 异步乱序 10,000 次 |
| 候选重排 | 已实现接口 | 32 维特征、安全过滤、Top-20 保护 | 模型 shadow 与正式指标 |
| 语言模型 | 已实现可选装载 | OLZHNG1 严格解析、快照、代际和回滚 | 损坏模型、回滚、长句指标 |
| 个人词频 | 已实现 | 有界事件账本、衰减、撤销、隐私门禁 | 重启、删除、撤销和冷用户测试 |
| 热词/用户词库 | 已实现接口 | hot pack、增量挂载、原子替换 | 热更新和坏包测试 |
| 领域词库 | 已实现接口 | domain pack 和 generation 失效 | 场景切换、回滚和内存压力 |
| 英文/数字/符号 | 已实现 | literal、entity、数字和符号保护 | URL、邮箱、代码、数字回放 |
| 敏感字段保护 | 已实现 | password、URL、email、code 禁止不安全纠错和学习 | 字段矩阵测试 |
| 语音草稿 | 已实现外围后端 | ASR partial/final、版本、选区和取消门禁 | 真机和注入流测试 |
| 在线/离线语音 | 已实现状态机基础 | session、deadline、fallback、late result 拒绝 | 断网、乱序、恢复测试 |
| 语音润色 | 已实现安全边界 | 选区指纹、文本版本、超时和单次替换 | 用户继续输入时不得覆盖 |
| OCR 输入 | 已实现适配器 | 框排序、置信度、文本一致性、无模型降级 | 图片样本和坏模型测试 |
| 手写输入 | 已实现后端接口 | session、候选和多字符模式 | 触控回放与资源缺失测试 |
| 智能删除 | 已实现 | grapheme 安全、词边界、事务撤销 | emoji、组合字符和连续删除 |
| 资源生命周期 | 已实现 | 单 flight、代际、校验、压力回收 | 热更新、损坏和压力测试 |
| Android/Harmony 协议 | 已有桥接 | actor、JNI/N-API、revision 和安全提交 | 双端协议一致性测试 |

### 需要单独标记的能力

以下项目已经有代码或协议，仍不能直接写成“质量对齐大厂”。它们需要生产资源、训练数据或真机数据才能完成产品级对齐。

- 词典覆盖率和词频质量
- 训练排序模型和个性化模型
- ARM64 端到端延迟、帧耗时、RSS/PSS
- 触摸屏真实误差分布
- 云候选服务质量和在线/离线文本质量
- 竞品同口径的 Recall、MRR、错误替换率

## 三、当前真实 Core 协议边界

当前 Core 候选请求不是本文后面的 `operation:"query"` JSON。实际接入必须以 Rust 的 `Envelope`、`Command::QueryNativeCandidates`、`CandidateRequest`、`Reply` 和 `ime_transaction` 序列化定义为准。候选范围在 Core 内以 Unicode scalar 位置参与事务校验。平台层若需要 UTF-16 位置，必须在边界层显式转换，并保留原始 Core range，禁止客户端自行猜测。

Core `ime_host_bridge.rs` 已实现 `QueryNativeCandidates { scope, revision }`。该命令检查当前事务 scope 和 candidate revision，再调用 `NativeImeEngine::query_ranked`，并通过事务发布候选。查询使用事务中已有的 composing 状态，同步执行无需新增候选专用 transport 格式。`openless_ime_validate_json` 只负责 JSON 校验，不能用它判断 actor 查询能力。

### 实现与验证证据分层

| 层级 | 当前证据 | 不能据此推断的结论 |
|---|---|---|
| runtime transport 静态可达 | `android/rust/src/ime_actor.rs` 的 JNI/JSON dispatch 与 live call，以及 `harmony/rust/src/ime_actor.rs` 的 Rust JSON/C ABI live call，可路由到共享 Core dispatcher | Android Kotlin 或 Harmony N-API/ETS 已生产调用 native query |
| 模拟 host 测试 | `ime_host_bridge/tests.rs` 的 `native_query_protocol_uses_ranked_engine_and_rejects_stale_revision` 使用 fixture packs，覆盖 Android/Harmony 枚举下的排序查询与旧 revision 拒绝 | 真实 JNI/N-API、平台编辑器或生产资源已通过测试 |
| 实际平台调用 | tracked `android/kotlin/OpenLessNative.kt`/controller 与 Harmony N-API bridge/`entry/src/main/ets/inputmethod/InputSession.ets` 的 native query 生产闭环尚未获静态证据，Harmony InputSession 仍调用 Rime | 已接入生产候选主路径或已验证资源安装 |
| 真机 | 本次文档校正没有运行平台测试或构建 | ARM64 真机正确性、延迟、内存或资源质量已验收 |

生成目录里的 Android controller 或已有构建产物不能替代 tracked 调用链证据。后续仍需核实平台桥接导出、controller 命令调用、触点和学习证据传递、T9 锁定语义、候选范围转换、生产资源与模型安装刷新，并补足双端契约及平台验收。

### 同步查询方案的事务约束

1. 经现有 verified admission 确认编辑器身份、文档状态和选区，取得当前 scope，再刷新 composing 状态。
2. 携带该 scope 和 candidate revision 发送 `query_native_candidates`。同步返回同样必须拒绝旧 scope/revision，显示和选词沿用后端快照及稳定候选 ID。
3. 选词后取得现有 write grant，在当前 verified 编辑器状态下完成 claim，然后执行一次宿主 write，最后通过 `AckHostWrite` 回报实际 outcome。查询成功或发布候选本身不授予写权限。
4. 编辑器、选区、composition 或资源变化时按既有协议失效旧结果与授权，同步方案保留 admission、claim、write、ack 全链路。

`HostBridge::load_lexicon_assets` 已有可选 OLX1 native pack 装载路径，但缺失可选 pack 时仍可能保留无对应资产的引擎。空 asset 启动成功、raw/literal 候选或 fixture 查询都不能证明非 raw 生产解码能力。必须补充生产包交付、校验、安装和激活证据，并经实际平台调用返回非 raw 候选后再更新生产状态。

## 四、前端接入原则

前端只负责采集编辑器快照、触摸证据、字段策略和显示结果。前端不能自行按到达顺序提交候选或语音结果。所有异步结果都必须携带后端返回的 ticket、revision 和 generation。

关键字段如下。

```text
session_id             输入法会话
editor_generation      编辑器/焦点代际
revision               当前 composing 文本版本
resource_generation    词典和资源代际
model_generation       排序模型代际
request_id             单次请求身份
candidate_id           候选稳定身份
source                 local / cloud / asr / polish / correction
field_kind             normal / password / url / email / code / unknown
policy                 当前隐私和数据使用策略
```

## 三、候选 API

### 3.1 请求

```json
{
  "version": 1,
  "operation": "query",
  "session": "ime-session-id",
  "editor_generation": 7,
  "revision": 42,
  "mode": "full_pinyin",
  "raw": "nihaoshijie",
  "previous": "今天",
  "locked_prefix": [],
  "field_kind": "normal",
  "policy": {
    "local_candidates": true,
    "context": true,
    "personalization": true,
    "cloud": false
  },
  "touches": [
    {
      "position": 0,
      "raw_key": 110,
      "x": 120.0,
      "y": 80.0,
      "layout_id": 3,
      "quality": 0.92,
      "timestamp_ms": 1000
    }
  ]
}
```

以下 JSON 为规划示例，不能直接替代当前 Rust wire schema。Core 候选 range 使用 Unicode scalar 位置。平台 UTF-16 偏移必须在边界层显式转换，并保留后端原始 range 与对应版本，不能将其当作 UTF-8 字节范围。

### 3.2 响应

```json
{
  "version": 1,
  "ok": true,
  "request_id": "req-42",
  "session": "ime-session-id",
  "editor_generation": 7,
  "revision": 42,
  "resource_generation": 19,
  "model_generation": 4,
  "raw": "nihaoshijie",
  "choices": [
    {
      "id": "c-1",
      "text": "你好世界",
      "source": "local",
      "range": { "start": 0, "end": 11 },
      "score": 12034,
      "completion": false,
      "protected": true
    }
  ]
}
```

### 3.3 发布和选词

```json
{
  "version": 1,
  "operation": "commit_candidate",
  "session": "ime-session-id",
  "request_id": "req-42",
  "candidate_id": "c-1",
  "revision": 42,
  "editor_generation": 7,
  "document_fingerprint": "opaque-host-fingerprint"
}
```

上面的 `commit_candidate` 是规划示例。当前生产接入方案必须遵循现有 grant、claim、宿主 write、`AckHostWrite` 顺序，`applied` 是写入后确认的实际结果。返回过期、撤销、权限拒绝、目标无效或结果未知时，前端不得自行重放写入。

## 四、语音和润色 API

### 4.1 语音 partial/final

每个音频结果必须携带：

```json
{
  "session_id": "voice-3",
  "audio_revision": 18,
  "text_revision": 9,
  "selection_fingerprint": "opaque",
  "source": "online",
  "covered_audio_ms": 2400,
  "text": "今天下午"
}
```

前端只显示后端允许的草稿。最终替换必须再次校验编辑器版本、选区指纹和音频 session。断网恢复结果、离线补尾和润色结果都不能绕过同一个提交门禁。

### 4.2 语音取消和恢复

```json
{
  "version": 1,
  "operation": "cancel_voice",
  "session_id": "voice-3",
  "audio_revision": 18,
  "editor_generation": 7,
  "reason": "user_edit"
}
```

取消成功后，所有旧 partial、final、polish 和 fallback 结果都必须被拒绝。前端不需要自行清理旧候选，只需要丢弃被后端标记为 revoked 的结果。

## 五、资源和模型 API

资源安装必须在 I/O worker 或冷路径执行，不能在按键热路径打开文件。

```text
install_resource(manifest, immutable_asset)
install_model(manifest, immutable_model)
activate_generation(generation)
rollback_generation(generation)
report_resource_status()
```

manifest 至少包含：`schema_id`、`locale`、`layout`、`content_hash`、`resource_generation`、`model_generation`、`size_bytes`、`license`、`metrics_ref` 和 `rollback_parent`。

安装失败必须保持旧代资源和模型不变。切换成功后必须让旧 ticket 失效。删除和压力回收不能破坏仍被活动会话持有的快照。

## 六、前端验收清单

- 快速连续输入时旧候选不能上屏。
- 候选点击后延迟云结果不能改变已提交文本。
- 编辑器切换、光标移动、选区变化立即撤销旧写权限。
- 密码、URL、邮箱和代码字段不触发个人读取、学习或不安全纠错。
- 语音用户继续输入后，旧语音结果不能覆盖新文本。
- 语音取消后不允许重试旧 session。
- 资源和模型热更新不读取半包，坏包不替换活动版本。
- 前端日志不记录原文、选中文本、个人词条和音频内容。
- Android 与 Harmony 对同一协议序列返回相同的接受、拒绝和撤销结果。

## 七、对齐完成定义

只有以下条件全部满足，才能在设置页面展示“输入法后端能力已对齐”。

1. 后端 Core 测试、Android Rust/JNI 测试和 Harmony 协议测试通过。
2. 生产资源 manifest、训练来源、许可证、独立评测指标均可追溯。
3. 排序模型不是 synthetic fixture，且模型缺失时有明确规则基线。
4. ARM64 真机完成冷启动、热启动、长句、九键、候选滚动、语音和内存压力测试。
5. 异步乱序、资源切换、焦点切换和语音恢复测试没有错误写入。
6. 对每项竞品能力给出 `implemented`、`integrated`、`measured` 三个状态，只有三个状态都为 true 才能标记为已对齐。
