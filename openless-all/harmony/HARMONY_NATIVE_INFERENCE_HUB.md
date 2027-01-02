# Harmony 端本地推理枢纽（MindSpore Lite + NNRt）

统一入口：`entry/src/main/ets/common/NativeLocalInference.ets` 的
`HarmonyNativeInferenceHub.shared()`。IME 与主 App 的所有端侧小模型（语音、文字预测/润色、
手写识别、多模态）都经该枢纽路由，缺 `.ms` 权重时逐级回退既有路径，不抛异常、不崩溃。

## 分层

| 层 | 文件 | 职责 |
| --- | --- | --- |
| 协议 | `inference/InferenceProtocol.ets` | 线程间帧格式（`WorkerCall` / `WorkerReply` / `TensorSpec` / `TensorPayload`）、`LaneAdapter` 契约、dtype 常量。**不 import MindSporeLiteKit**，保证 Worker 侧只传元数据与字节。 |
| 推理线程 | `workers/HarmonyInferenceWorker.ets` | 唯一持有 `ms.Context` 与 `ms.Model` 的线程：NNRt 探测、逐图 NNRt→CPU 回退、会话 LRU 缓存（4 个）、`setData`/`predict`/`getData`。 |
| 枢纽 | `common/NativeLocalInference.ets` | Context 策略、会话缓存引用、请求-应答（id 配时）、超时熔断、主线程兜底执行、lane 检查与状态汇报。 |
| 适配器 | `inference/ReferenceAdapters.ets` | 唯一的模型相关代码：张量布局 + 文本解码。参考实现：`TextPredictionAdapter`、`HandwritingAdapter`。 |
| IME 路由 | `imeactor/HarmonyImeLocalInference.ets` | 手写候选、下一词预测、候选重排的 fallback-first 封装（空数组 = 无本地模型）。 |

## 调用链

```
IME 手写（无事务 actor）──► InputSession.inkCandidates ──► Hub.handwriting() ──► (空) ──► nativeHost.ink_candidates
                                                                   └──► Hub.rerank(上下文, 候选)  ← 仅重排顺序
IME 手写（事务 actor 活动）──► ImeLiveController.recognize(strokes)
        ──► Hub.handwriting() ──► (非空) ──► recognize_handwriting external:true ──► publish_handwriting(ticket)
                              └──► (空) ──► recognize_handwriting external:false（原生几何引擎）
IME 事务候选 ──► ImeLiveController.predictor ──► Hub.predictNext() ──► (空) ──► HarmonyImeLiveDecoder(Rime)
主 App 检查 ──► SettingsPage.checkModel ──► checkLocalVoice() ──► Hub.checkAll()
主 App 调用 ──► runLocalVoice / runLocalText / runLocalMultimodal ──► Hub.runPath()
```

两条手写路径最终都落到同一个 `state` 快照，所以 `lock_and_commit` 之后的授权链、
`inkRevision` / `inkChoices` 与 `replaceInk` 全部不变；没有 `handwriting.ms` 时读到空候选，
`ImeLiveController` 走的就是改动前那一次原生调用（严格多一层空函数的开销）。

## Context 策略与会话缓存

* 启动时读一次 `ms.getAllNNRTDeviceDescriptions()`；有 `NNRTDEVICE_ACCELERATOR` 就用
  `{ target: ['nnrt'], nnrt: { deviceID } }`（`PERFORMANCE_HIGH`）。
* 设备被列为加速器 ≠ 支持当前图（算子覆盖、dtype、动态 shape 都可能拒绝），因此**逐图**回退：
  NNRt 加载失败即在同一次调用内改用 `{ target: ['cpu'], cpu: { threadNum: 4,
  threadAffinityMode: BIG_CORES_FIRST } }`，后端标签会如实写进 `LocalResult.backend`。
* 会话按 `<lane>.ms` 路径缓存，LRU 上限 4 个，绝不每次调用都 `loadModelFromFile`。
  第一条预测之后 `cached=true` 会出现在检查结果里，便于确认没有重复加载。
* MindSpore 无显式 unload，淘汰只释放引用；`hub.release(lane)` / `releaseAll()` / `shutdown()`
  用于内存紧张与 ability 销毁。

## 为什么不把会话放进 TaskPool

`mindSporeLite.Model` 包的是原生图句柄，既不能结构化克隆也不能 transfer；TaskPool 不保证任务
落到同一线程，放进去的结果是同一张图在多条线程上各建一份，“缓存”反而放大内存。所以推理统一由
一个常驻 `ThreadWorker` 持有，TaskPool 只适合纯 JS 预处理，本实现用不到。

## 绝不阻塞 UI / 输入法线程

* 所有 `predict` 在 Worker 线程执行；主线程只做 file stat 与特征编码（微秒级）。
* `attach()` 与 `localLane()` 都是惰性的：没有 `<lane>.ms` 时连线程都不创建。
* IME 侧再加一道耐心预算：`HarmonyImeLocalInference` 的预测 / 重排 / 手写最多等 1200 ms，
  超时即用既有解码器；Worker 继续算完供下一次按键命中缓存，输入队列不被首个建图拖住。
* 请求带超时（load 20 s / run 15 s）。超时后 `terminate()` 线程并标记 `worker_failed`，
  因为原生调用不可取消，继续排队会把后续请求一起拖死。
* 输入张量随 `postMessage` 转移（transfer list）后发送端即失效，所以 Worker 掉线改走主线程
  内联执行时必须**重新编码**，不能复用已转移的帧（否则 size 校验必然失败、回退形同虚设）。
* Worker 起不来（或加载 NAPI 模块失败）时，回退到主线程内联执行（同样 NNRt→CPU、同样 LRU），
  并在执行前 `await` 让出一帧；这是旧路径的能力，不是新增阻塞点。
* 任何异常都被收敛成 `LocalState`（`missing_model` / `invalid_model` / `load_failed` /
  `adapter_required` / `inference_failed` / `timeout` / `worker_failed` / `unsupported_backend`），
  调用方据此走原有分支。

## `.ms` 与 sidecar 契约（参考适配器）

权重放到 App 沙箱：`<filesDir>/openless/models/`。生产权重不进仓库。

| lane | 文件 | 输入张量 | 输出张量 | sidecar |
| --- | --- | --- | --- | --- |
| voice | `voice.ms` | 由调用方注册适配器决定 | 同左 | — |
| text | `text.ms` | float32/int32 `[1, L]` token id，右补 0（上下文截尾 64） | float32 `[...]` 下一词 logits | `text.vocab`（每行一个 token，行号 = id） |
| handwriting | `handwriting.ms` | float32 `[1, N, 3]` 归一化笔迹点 `(x, y, pen-down)` | float32 `[1, C]` 类别分数 | `handwriting.labels`（每行一个候选字，行号 = class） |
| multimodal | `multimodal.ms` | 由调用方注册适配器决定 | 同左 | — |

* sidecar 缺失、张量形状不匹配、dtype 不是 float32/int32 → 适配器抛错 → 枢纽返回
  `adapter_required`/`inference_failed` → 调用方回退（Rime / 原生 actor / 系统离线语音）。
* 需要自定义声学前端或多模态投影时，实现 `LaneAdapter`（或在 `ModelAdapter<T>` 上包一层
  `LaneBinding<T>`），然后 `hub.registerAdapter('voice', adapter)`；枢纽其余部分不用改。

## 安全与既有门禁

* 手写 / 预测 / 重排**只产生候选文本**，不写编辑器。落笔仍走 `InputSession` 原有的
  `canWriteInk()`、编辑区证明、generation 校验与 `writeText()` 授权链。
* `rerank()` 只重排给定数组，不增删候选，避免破坏 legacy Rime 的 index-token 授权。
* 不读剪贴板、不联网、不落盘 transcript；与 `HARMONY_ARKTS_RULES.md` 的密码/剪贴板门禁无冲突。

## 编译与验证

```sh
cd /opt/openless-spare/openless-all/harmony
hvigorw --mode module -p module=entry@default default@CompileArkTS --no-daemon   # 0 ArkTS 错误
```

## 接口收敛（本轮复核）

* 唯一的 lane 入口：`hub.run(lane, input)` / `runPath()`，主 App 侧为 `runLocalVoice` /
  `runLocalText` / `runLocalMultimodal`；自定义模型走 `LaneAdapter`（或 `ModelAdapter<T>` + `LaneBinding<T>`）
  + `hub.registerAdapter()`。
* 删除了无实现/无调用的重复接口：`SinglePassAdapter`（无子类）、`OnnxAdapter`（`.onnx` 一律
  `unsupported_backend`，从未实现）、以及 `VoiceLocalModel` / `TextLocalModel` /
  `MultimodalLocalModel`（已被 `runLocal*` 取代且无调用方）。
* `attach()` 换沙箱目录时重建参考适配器，sidecar 的绝对路径不会停在旧 `filesDir`；
  由调用方 `registerAdapter()` 注册的 lane 不被覆盖。
* `HarmonyImeLocalInference.status()` 只做文件系统检查，打开设置页不再顺手建图。
* IME 手写已在**事务 actor 活动**的主路径接通：本地候选经 `recognize_handwriting external:true`
  + `publish_handwriting(ticket)` 进入同一个事务快照，与原生候选共用后续授权链。

已验证：编译门禁通过（并已用注入的假类型错误确认该门禁真的会拦）。**未装机**，真机行为
（NNRt 设备枚举、Worker 内加载 NAPI 模块、真实权重精度）留待安装后按
`HARMONY_ARKTS_RULES.md` 的 `hdc shell aa start` 流程验收。
