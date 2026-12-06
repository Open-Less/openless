# IME 第十六批：0 Token 实时语音草稿、渐进显示与一次最终润色

仅 Android 原生宿主 / 鸿蒙，分支 `feat/ime-tx-foundation`，沿用 PR #1544。不开新 PR，仅推送 `fork`。本批在 `9c38cdf4` 的安全基础上接通真实 ASR 事件、原生录音生命周期、最终 provider 和预览 UI；默认仍关闭，不改 iOS、旧 IME 默认路径或旧语音默认行为。

## 灰度与适用范围

- Android：键盘设置中同时开启 `ime_actor_enabled` 和新增的 `ime_speech_draft`；后者默认 false，仅独立原生 capture producer 生效，旧 Tauri 语音不接管。云笔记、快捷笔记、自有草稿编辑仍走旧功能，不能混成新语音租约。实验录音进行中不再切换那些语义。
- 鸿蒙：原生键盘实验设置同时开启 `actorEnabled` / `speechDraftEnabled`，后者默认 false。开启值在录音开始时快照，不在录音结束时重读设置改变提交语义。
- 需要独立 ASR 的 Traditional 管线。Omni / 多模态 / Deepseek 组合管线不能承诺“partial 不调用生成模型”，因此 native `ime_speech_create` 在录音准入前明确拒绝，不偷偷切用户配置，也不静默回旧路径。Android 等待 native 准入成功才发送 capture start；鸿蒙在 session start 前等待准入。
- ASR 自身是否按量收费与“0 Token 本地顺滑”无关：本批承诺 partial 阶段不调用 LLM，不承诺云 ASR 免费。批处理/不产生 partial 的 ASR 只能在最终识别后显示草稿，不伪造录音中的实时文字。

## 真实端到端数据流

```text
录音准入：native ime_speech_create(generation)
  → Core 快照本地纠错规则/用户词典规范大小写（不发给 LLM）
  → 实际 capture start / start_external_dictation
  → native 录音 session UUID → speech_bind
  → 后端真实 TranscriptDelta(offset, text, is_final)
  → ime_speech_poll：Core session 过滤 + TranscriptAccumulator
  → SpeechSession.raw_text → 本地 smooth → draft revision
  → Presenter 完整 grapheme 渐进推进
  → Android / 鸿蒙键盘原生预览

松手：停止录音、排空音频
  → 旧 pipeline raw_requested=true（不在旧 pipeline 润色）
  → 实际 stop 返回 rawText → speech_final（立即 flush 未完动画）
  → 唯一最终 admission → ime_speech_polish
  → 固定轻润色提示、当前已配置 LLM、至多一次 polisher.polish（渠道可用时一次）
  → 及时结果：原租约仍有效才允许 Android composing 原地替换/落定
  → 超时：本地结果落定，迟到输出仅 suggestion
  → 鸿蒙/预览宿主：草稿显示，用户显式确认上屏
```

`ime_sixteen/runtime.rs` 是 native-only mailbox。opaque handle 与真正后端 session 绑定；其他录音事件绝不串入。40ms 前端轮询仅拉取事件/推进呈现，不发 ASR 请求或模型请求。Core 自有单调时钟至少间隔24ms推进至多2个 grapheme；snapshot 带独立 `frame` 序号，跨异步 poll/provider 的旧帧直接丢弃。最多16个 owner；新建时清理十分钟前遗留 owner；取消/切焦点/新录音销毁 handle，迟到 provider 不能复活它。

绑定后的 owner 拒绝调用者手动注入 partial，必须消费实际 backend event replay；未绑定 owner 保留 native 本地 ASR 适配器接口，联调测试也用同一 reducer。`speech_claim` / `speech_result` 是 native 外部 provider 适配器协议，与内置 auxiliary 共用一次领取与一次结果门禁，不是 Web/UI 的自由文字替换接口。鸿蒙 HarmonyApi 同步/异步 Web 入口明确禁止全部 `ime_speech_*` provider 命令。

## Core 三层

### 生成层

`SpeechSession` 保留 raw_text 和单调 ASR revision。同文去重、局部改写可整句替换；本地规范中文后的标点、中英相邻边界空格，使用有限有序字面规则，替换不递归，不用 regex/网络/模型。native 准入快照最多96条启用的字面纠错和32条 ASCII 用户词典大小写规范；`{num}` 通配规则仍由已有最终 ASR 规则路径处理，不冒充本地字面规则支持通配。

用户编辑撤销写权限后仍能继续生成键盘预览，但最终润色不能变成自动写入。文本输入/输出最多4096 UTF-8字节、规则有界，控制字符拒绝。空/失败或超预算最终 ASR 保留最后有效 partial，不把截断片段伪装成完整 ASR；原始 stop 结果/历史仍遵循已有后端设置。不是完整语义标点恢复器或商业纠错模型。

### 呈现层

`Presenter` 使用锁定的 `unicode-segmentation`。ASR 改写只保留完整公共 grapheme 前缀；不能截断 UTF-8、emoji ZWJ、肤色、国旗或组合重音。松手获得最终 ASR 后完整 flush，即使旧动画未完；最终润色/超时 settled 也立即 flush。客户端不按 UTF-16 逐字切片；两端收到旧 frame/revision 不回退。

### 写入层

`PreeditLease` 由同一个 Core speech handle 持有，绑定 generation/session、精确 owned_range、完整文档/选区和原生归属读回。Android adapter 通过同步、有界的 `speech_lease_acquire → speech_lease_plan → 原生调用 → speech_lease_ack` 实际领取和确认该租约，不只是本地重复校验。Core 仅授权最新已呈现的草稿（settled 与 finish 也必须一致），保留原始 pending write 核验 ack；`speech_revoke` 同步撤销该租约并清 pending。adapter 仍在 editor 主线程独立检查真实原生读回，不使用模糊找文、宽松调边界、删字重写或失败后补插。

Android 在第一个 partial 到来前 `acquire()` 绑定实际 InputConnection、editor generation、唯一录音请求，捕获初始文档/无选区和监听 token。native handle 准入成功后，在录音 start 前绑定 Core 租约；二次读回必须与首次快照完全一致，绝不重新猜初始边界。Core 的4096字节文档预算比 Android 的4096 UTF-16读回预算更严格，超预算只预览。`setComposingRegion` / `setComposingText` / `finishComposingText` 后都必须精确读回。无法获得带 composing span 的全文、参数/调用失败、宿主静默 finish、外部编辑或失焦都撤销，永不因 ABA 恢复。

- `onUpdateSelection` / `onUpdateExtractedText` 实际转发给租约；native 同步 reducer 立即撤销 Core 自动替换权限，不把撤销排到 provider 后面。
- `onStartInput` / `onFinishInput` / 隐藏原生 owner / 新录音 / 取消均释放 owner，不在新 editor 上 finish 老 composing。
- 正常 partial 的渐进文本可受控预编辑；及时最终结果在同一范围只替换一次，然后 finish。超时同样 finish 已有本地结果；迟到回包只显示建议。
- 未发生任何 OS 写入且宿主无法准入时，键盘预览可在显式点击后上屏。**已尝试原生写入但结果/归属不明时，不再给补插按钮**：显示“仅预览：请检查编辑器，不重复写入”。这避免 composing 文本已被宿主保留后再次插入一份。
- Core 返回 `stale_frame` 时只丢弃过期呈现帧，不撤销仍有效的租约，保证快速最终润色先到时仍能使用原范围；真正的读回、选区、焦点或归属变化才终止写入。Robolectric 与真实 JNI 均覆盖过期帧后新的合法 plan 仍可执行。
- 自身异步元数据无法证明属于当前写入时也保守撤销，宁可预览，不扩大边界。显式预览确认与迟到建议是两回事，建议没有自动采用或自动替换路径。

鸿蒙只走原生 ArkUI 键盘实时预览 → review → 用户点“确认写入”；新灰度关闭时保持原有 stop 后自动提交行为。`observeSelection` / `observeText` 撤销最终结果自动替换权限，detach/取消销毁 owner。确认前 revoke，成功后关闭保留的 provider owner；之后迟到回包不能重新显示待提交正文。

## 一次 LLM 与超时

`SpeechSession.release` 在最终 ASR flush 时创建唯一 admission。native auxiliary 领取一次，duplicate release/claim/stop/result 均不能重复发请求；旧录音流水线固定 raw stop，故不会“旧 pipeline 一次 + 新 auxiliary 一次”。Core 的真实 PipelineDictationEngine 测试验证：partial、PCM 输入和 raw stop 阶段 polisher 次数为0，随后 auxiliary 唯一一次。

- UI 截止为 Core 单调时钟2500ms，不信任客户端传入时间。轮询持续推进超时，即使 provider 在独立 worker/N-API 任务中等待。
- 超时立即 settled 本地结果；首次迟到或已撤销回包仅 suggestion，重复结果忽略，不能覆盖用户编辑。
- Android provider worker 为2线程、最多16个待执行任务；Core 拒绝截止后才启动的新请求，队列满也由既有 deadline 落定本地草稿。settled 后停止周期轮询，迟到 provider 响应直接绘制建议，不让空闲键盘持续40ms轮询。
- provider 共用最多2个准入；凭据解析2秒、生成8秒、cancel清理1秒有界。固定 Light 提示将源文当不可信数据，不接入编辑器上下文、先前对话、用户词典内容或翻译策略，不启动新听写、不改变用户风格偏好。每次 admission 仅调用一次 `.polish`，没有失败重试或长文分块循环。
- 缺配置、失败、空输出保留本地草稿；已发出的网络内容无法撤回，销毁 owner 只是阻止迟到结果生效，不宣称远端数据擦除。

## 鸿蒙本机 API 23 SDK 核查

实际读取 `current`（本机 CLI 26.0.1.450）中的两份声明：

```
/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/{ets,js}/api/@ohos.inputMethodEngine.d.ts
```

| API | 签名 | since | BusinessError |
| --- | --- | --- | --- |
| setPreviewText | `(text: string, range: Range): Promise<void>` | 12 | 401、12800003、12800011 |
| setPreviewTextSync | `(text: string, range: Range): void` | 12 | 401、12800003、12800011 |
| finishTextPreview | `(): Promise<void>` | 12 | 12800003、12800011 |
| finishTextPreviewSync | `(): void` | 12 | 12800003、12800011 |
| EditorAttribute.isTextPreviewSupported | `boolean` | 12 | 属性 |

401为参数错误，12800003包括失焦/无绑定/IPC失败，12800011为宿主不支持预览。`{-1,-1}` 默认替换整个当前预览区，不用于模糊写入。**finish 会将预览文本落定，不是取消。** API23通用宿主未发现可查询“预览区仍归本语音”的 getter；支持属性和上次调用成功不构成当前归属证据。

因此本次按确认的架构，鸿蒙保持键盘预览与确认上屏，不启用 `HarmonySpeechPreedit` 的原生预览写入。其低层适配器/故障测试保留供未来有真实所有权证明的宿主使用，不伪造通用支持。全部 UI 为原生 ArkUI；不触碰 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，不在 AttributeModifier 中使用动画 API。

## 验证范围

- Core：真实 backend event replay/session隔离/offset改写、真实 PCM → PipelineDictationEngine → partial → raw stop → 唯一 auxiliary → 结果落定；仅识别/模型内容使用确定性 fixture。另测超时、迟到、撤销、重复领取、旧帧、UTF-8/emoji、精确租约与规则。
- JNI：真正 Rust host cdylib + 生产 Kotlin `ImeSpeechDraft`，注入识别/provider 内容，验证渐进预览/改写、只领取一次、超时 flush、迟到建议、编辑撤销、销毁。
- 鸿蒙 C ABI：真正 Rust cdylib + 生产 TS coordinator，同样故障场景；实际 `openless_invoke` 路由的未配置失败保留，以及隔离临时配置 + 本机 loopback HTTP SSE 的真实 shared-cloud polisher 调用计数。不是商业网络质量或真机 ASR 验收。
- Android：完整 Gradle、Robolectric 原生 Editable InputConnection（composing、finish、失焦、静默结束、同光标文本变化、首条partial前撤销、无重复写入）。
- 鸿蒙：实际 SDK `default@CompileArkTS`，独立 staging compatibleSdkVersion=`6.1.0(23)` / compileSdkVersion=`26.0.1`。不是将 TypeScript 检查冒充 ArkTS 编译。

复现沿用第十五批文档，真实 JNI/C ABI 统一执行 `bash scripts/test-ime-live-integration.sh`，新增鸿蒙低层故障为 `bash scripts/test-ime-speech-preedit.sh`。本次日志：`/data-win/openless-cache/agent/scratch/ime16-e2e-validation/`。不把 host fixture、loopback provider、SDK编译当作手机真机、商业识别/润色质量、签名APK/HAP交付或手机时延矩阵。

### 最终源码验证

| 检查 | 结果 |
| --- | --- |
| `cargo test -p openless-core --locked` | **2303 通过、0 失败、12 忽略**；包含真实音频流水线与 backend event 的新增闭环测试 |
| Android Rust test / build `--locked` | **142 通过**；包含真实 native speech dispatch 的未配置失败保留/重复准入拒绝 |
| 鸿蒙 Rust test / build `--locked` | **9 通过**；实际 host cdylib 构建通过 |
| 真实 JNI + 生产 Kotlin coordinator | **29 项通过**，含本批4项语音/租约闭环；provider 内容确定性注入 |
| 真实鸿蒙 C ABI + 生产 TS coordinator | **32 既有场景 + 7 个新增语音场景通过**；包含实际 native invoke 失败保留，以及真实 shared-cloud HTTP SSE 快/慢请求各一次、无重试/无双重润色 |
| Android 完整 Gradle / Robolectric | **484 总项：455 通过、29 专用 JNI skip**；这29项已在上述真实 JNI 单独执行通过 |
| Android 原生预编辑故障测试 | **12/12 通过**，包含于 Gradle：首条partial前租约/监听、Core plan/ack、旧帧丢弃、emoji、结束、失焦、静默finish、无重复写入 |
| 鸿蒙低层预编辑故障 / 双端旧 actor/backend/N-API 合同 | **通过**；预编辑10项、Kotlin13项、20个共享backend故障、TS controller和原生C++合同 |
| 原生语音接线与 Web 隔离合同 | **3/3 通过** |
| 鸿蒙实际 API23兼容 SDK `default@CompileArkTS` | **通过**；独立 staging 的最终 `.ets` / `.ts` 与仓库源码一致 |
| 所有本批新/改 Rust 文件 `rustfmt --check` | **通过**；本次不修改有旧格式债务的 `lib.rs` 模块清单 |
| `git diff --check` | **通过** |

最终日志使用 `core-verified` / `harmony-verified` / `android-verified` / `live-verified` / `gradle-complete` / `arkts-complete` 文件。保留首次失败与重跑记录：ArkTS 最初将 LocalStorage 的 `boolean | undefined` 直接赋 boolean，改为显式 `=== true` 后通过；loopback 初次配置把 create_channel 的字符串返回值误当对象，修正测试配置后真实 HTTP 快/慢请求均通过。不隐瞒重跑，不宣称零告警；保留既有 unused、弃用与 syscap 告警。
