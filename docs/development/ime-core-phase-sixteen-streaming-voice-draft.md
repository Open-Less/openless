# IME 第十六批：流式语音草稿安全基础（尚未完成端到端接线）

分支 `feat/ime-tx-foundation`，沿用 PR #1544。仅 Android / 鸿蒙原生适配器与共享 Core 基础；不修改 iOS。**本提交不是第十六批完整交付或可用功能宣告。** 所有新增入口默认关闭，旧 IME / 旧语音录音、润色、提交主路径未切换。

## 已实现的三个独立层

`openless-all/app/crates/openless-core/src/ime_sixteen.rs`：

- **生成 `SpeechSession`**：保留 `raw_text`、单调 ASR revision；局部识别允许整句改写，同文去重。有限的本地中英相邻边界加空格、中文后的标点规范、录音开始时快照的有序字面用户词典/纠错规则；规则不递归。无模型、网络或 Token 消耗。不是完整语义标点恢复器。
- **最终请求门禁**：只有第一次 `release` 返回最终润色源文；后续松手/重入不返回请求。没有每个 partial 的 LLM 请求。调用者使用单调时钟，超时上限 10 秒；超时落定原本地结果。首次合法及时回包可替换，超时/撤销后的首次回包只能建议，重复回包忽略；空/失败结果保留本地文本。模块本身不调用 LLM、不调度定时器，不应宣称已经实测真实 LLM 仅调用一次。
- **呈现 `Presenter`**：目标 revision 和动画 revision 分开检查；ASR 改写只保留完整公共 grapheme 前缀。采用现有锁定的 `unicode-segmentation`，避免 UTF-8 字节、emoji ZWJ、肤色、国旗、组合重音被拆开。每次推进有界；settled 立即 flush，旧动画永远不能把最终结果回退。
- **写入 `PreeditLease`**：绑定 `editor_generation`、`speech_session`、完整文档、`owned_range`、精确预期选区和原生归属证据；偏移统一 UTF-16。仅接受无选区的初始租约；不能证明原选区/宿主能力时预览，不扩大边界。计划只允许一个在途操作，ack 必须匹配 Core 原始计划及精确预期读回，不能修改计划正文后确认。编辑/焦点/代际改变、宿主结束 composing、未知结果均永久撤销当前租约，ABA 恢复也不复活。

## Android 原生受控适配器

`openless-all/android/kotlin/AndroidSpeechPreedit.kt` 是独立、默认关闭的录音 owner 适配器，不替换现有普通事务 executor：

- 同主线程同步使用 `setComposingRegion` / `setComposingText` / `finishComposingText`；更新/最终落定前后精确核验完整文本、UTF-16 选区、composing span。
- 不可获得完整带样式读回、没有 composing span、返回 false、异常、选区不一致或宿主擅自结束 composing，均终止本 owner；返回 false **只表示键盘预览，不允许再插入一份正文**。
- 不调用 delete/commitText 或放宽范围。不在撤销时 finish，以免切焦点后误提交。
- 提供 `observeSelection` / `observeExternalEdit` / `revoke` 供原生 owner 同步接入；当前尚未接到 `OpenLessImeService` 的实际录音生命周期，不宣称服务已经转发这些事件或已经显示键盘预览。

## 鸿蒙本机 SDK 核查

实际读取位置（`current` 指向本机 CLI 26.0.1.450）：

```
/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/ets/api/@ohos.inputMethodEngine.d.ts
```

`js/api` 中也有同名声明。核查的是本机 SDK 声明及各接口 `@since`，不是把当前编译器版本误写成 API23 安装包版本：

| API | 签名 | since | 声明的 BusinessError |
| --- | --- | --- | --- |
| setPreviewText | `(text: string, range: Range): Promise<void>` | 12 | 401、12800003、12800011 |
| setPreviewTextSync | `(text: string, range: Range): void` | 12 | 401、12800003、12800011 |
| finishTextPreview | `(): Promise<void>` | 12 | 12800003、12800011 |
| finishTextPreviewSync | `(): void` | 12 | 12800003、12800011 |
| EditorAttribute.isTextPreviewSupported | `boolean` | 12 | 属性声明 |

- 401：参数缺失、类型或参数校验失败。
- 12800003：编辑框失焦、无绑定客户端、IPC 失败等。
- 12800011：宿主不支持 text preview。
- Range `{-1,-1}` 默认替换整个当前预览区；相等端点表示插入，非相等端点表示替换；有预览时不能越过预览区，否则参数错误。实现**不使用** `{-1,-1}` 泛化替换。
- **finish 是落定，不是取消**：SDK 明示调用会将预览文本上屏。失焦/手动编辑撤销租约不能顺手调用 finish。
- SDK 未发现可直接查询“当前 preview 起止范围和仍归本次语音所有”的 getter。`isTextPreviewSupported=true` 仅证明功能支持，不证明当前所有权；读回正文/光标一致也不足以证明宿主没有静默 finish。不得把“上次 setPreview 成功”伪造为下一次的 `nativeOwned=true`。

`HarmonySpeechPreedit.ets` 使用上述原生同步 API，要求独立的原生证据回调；读回、代际、归属不符，或任何错误均撤销。默认关闭；`HarmonyImeLivePort.createSpeechPreedit` 只是原生构造入口，没有开启现有录音路径。**当前通用 API23 port 没有提供足够的预览归属证明，不能启用原生预上屏。** 后续只能在有真实归属证据的宿主启用；其他宿主必须在键盘内实时预览，不得通过反复删字重写硬凑。

没有 Web UI、AttributeModifier 动画或新网络端点；不改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`。

## 未完成项 / 不可据此宣称的能力

1. 真实 ASR partial → `SpeechSession` → `Presenter` → 双端原生 owner 的端到端数据流尚未接线。
2. `release` 的唯一 admission 尚未绑定现有 LLM provider、真实单调超时调度、迟到建议 UI。现有旧语音路径没有改成新流程。
3. 双端键盘实时预览 UI、录音松手 flush、实际焦点/文本监听与 owner 生命周期仍需接线；当前 adapter 拒绝写入不会自行渲染 UI。
4. 新 Core 租约和双端 adapter 还没有由同一个 native handle/请求协议贯通；不能把单元测试或既有 JNI/C ABI 回归当作本批新功能端到端测试。
5. 鸿蒙 API23 通用宿主缺少 preview 所有权读回证据，必须维持 keyboard-only；不得关闭严格校验来达到“原生预上屏”。

## 故障测试与验证

Core 测试涵盖：默认关闭、partial 改写/去重/过期、一次松手与重复回包、超时/迟到建议、光标 ABA 撤销、结束时动画 flush、emoji/UTF-8/grapheme 边界、精确租约 ack/篡改、代际改变、宿主静默结束 composing、选区/UTF-16 边界、规则预算和非递归。

Android `AndroidSpeechPreeditTest` 使用 Robolectric 真正 Editable InputConnection；鸿蒙 `scripts/test-ime-speech-preedit.sh` / `test-ime-speech-preedit.cjs` 是明确注入原生归属证据的故障测试，**不声称 API23 存在这样的 getter**，也不冒充真机。

验证日志目录：`/data-win/openless-cache/agent/scratch/ime16-validation/`。既有 JNI/C ABI 联调仅用于旧功能回归，不代表新语音链路已贯通。

### 本提交最终验证

| 检查 | 结果 |
| --- | --- |
| `cargo test -p openless-core --locked` | **2298 通过，0 失败，12 忽略**；新增本批 17 项，含集成测试总和 |
| Android Rust `cargo test --locked` / build | **141 通过**，host cdylib 构建通过 |
| 鸿蒙 Rust test / build | **9 通过**，host cdylib 构建通过 |
| 真实 Rust JNI + Kotlin 既有链路回归 | **25 项通过** |
| 真实 Rust C ABI + TS 既有链路回归 | **32 场景通过**；不是本批新语音接线测试 |
| Android 完整 Gradle/Robolectric | **475 总项，450 通过，25 JNI 专用 skip**；skip 的25项已单独跑真实 JNI |
| 本批 Android composing 故障测试 | **7/7 通过**，包含于上述 Gradle 结果 |
| 鸿蒙预编辑故障注入 | **10/10 通过**；受控证据 fixture，不是手机验收 |
| 既有双端 actor/backend/N-API 合同 | **通过**（含 Kotlin 13 项、20 故障 backend、TS controller、原生 C++ 测试） |
| 鸿蒙实际 SDK `default@CompileArkTS` | **通过**；独立 staging compatibleSdkVersion=`6.1.0(23)`，compileSdkVersion=`26.0.1`；修改后的 `.ets` 与编译 staging SHA256 一致 |
| 新增模块 `rustfmt --check` | **通过** |
| 现有 `lib.rs` 全文件 rustfmt 检查 | **未通过既有格式债务**；同命令对 `09a9fc77` 的原始文件也失败。只新增一行模块声明，不顺手重排整个 Core |
| `git diff --check` | **通过** |

第一次 Android Gradle 使用的系统 Java21 实际缺少 javac，工具链失败；换用已有完整 Temurin21 后重跑通过。第一次 ArkTS 编译拒绝 constructor 参数属性，改为显式字段后重跑通过。SDK/Android 仍有既有弃用、syscap、unused 等告警，不宣称零告警。Rust 初次高并发链接导致内存/I/O 争用，终止本次构建后用 `CARGO_BUILD_JOBS=1` 完整重跑；最终源码另一次 Core 全量复验通过。

复现命令沿用第十五批文档。新增故障检查为 `bash scripts/test-ime-speech-preedit.sh`（需要标准 TypeScript `tsc`）；SDK 版本的 tsc 对未验证 N-API 声明会以 warning 退出2，普通宿主合同使用 TypeScript 5.9.3，真实 ArkTS 合规单独以本机 SDK 编译验证。日志中保留首次失败与最终通过记录，不把重跑失败隐藏成一遍通过。
