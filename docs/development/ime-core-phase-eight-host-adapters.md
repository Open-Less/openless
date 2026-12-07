# IME 第八批：Android Kotlin / 鸿蒙 N-API & ArkTS 灰度适配器

**仅 Android 与鸿蒙，不涉及 iOS / 桌面。默认关闭，不改变旧 IME 主路径。**

前置：[第七批 Registry / Rust 导出](ime-core-phase-seven-native-bridge.md)、[第四批 Actor 契约](ime-core-phase-four.md)。本批不是生产输入法启用，也没有将 InputConnection / inputSession 接到新执行器。

## 1. Android Kotlin

新增：
- `android/kotlin/ImeActorBridge.kt`：可注入 transport 的独立生命周期队列。
- `android/kotlin/ImeActorNativeBridge.kt`：显式灰度 factory，`create(enabled: Boolean = false)`。
- `OpenLessNative.kt`：声明与第七批 Rust 完全匹配的 `nativeImeActorCreate` / `nativeImeActorDispatchJson` / `nativeImeActorDestroy`。
- Android scaffolding 显式文件列表补入两个新文件；独立 Android app 的 source staging 仍自动包含它们。既有 ProGuard 已保留 OpenLessNative 的 native 方法，不增加新的混淆例外。

调用示意（尚无旧路径调用）：

```kotlin
val bridge = ImeActorNativeBridge.create(enabled = explicitlyApprovedGreyRollout)
bridge.create("{\"dataset\":\"123\",\"replica\":\"456\"}")
    .thenCompose { bridge.dispatchJson(envelopeJson) }
// 屏幕/会话所有者结束时必须调用；不在 UI 线程 get()/join()
bridge.destroy()
```

`ImeActorBridge` 的 JNI / JSON reply parsing 在专用单线程执行器上进行，返回 `CompletableFuture`，不在调用/UI 线程运行 JNI。默认关闭时不分配 worker、不构建 transport，也不触发 OpenLessNative 类初始化 / System.loadLibrary。

应用最低 API 26 已支持 CompletableFuture。调用者不得在 UI 线程对 future 使用 get / join。Future 的完成回调默认可能在 worker 上执行；更新 UI 须显式切换主线程。

## 2. 鸿蒙 C++ N-API

新增 `entry/src/main/cpp/ime_actor_napi.cpp`，由 CMake 编入原 `openless_harmony` DSO（C++17）；bridge.cpp 只增加单独注册调用，旧 init / invoke / rime / feedPcm 注册不变。

导出与类型声明：

```typescript
imeActorCreate(configJson: string): Promise<string>
imeActorDispatchJson(handle: string, frame: string): Promise<string>
imeActorDestroy(handle: string): Promise<string>
```

- 通过 `napi_create_async_work` 将 Rust C ABI 调用放到外部 native worker，不在 JS 线程等待 Rust / registry reducer。
- `Execute` 只路由第七批 `openless_ime_actor_*`；不调用 legacy invoke、rime、InputSession 或系统输入接口。
- `Complete` 解析 native completion 状态、resolve / reject Promise；Rust CString 使用 RAII 在成功、取消、完成错误等路径**恰好释放一次**。不把 Rust 分配器返回的字符串交给 JS free。
- 不接受隐式类型转换：参数数量/字符串类型错误、嵌入 NUL、超限字节数立即拒绝。创建配置 ≤256 UTF-8 bytes，handle ≤20 bytes，frame ≤16 MiB。先查询字符串长度，后分配有界缓冲。
- 普通 async work 全局最多 **64 项**；另为 destroy 保留 **16 项**（与原生 registry 容量一致），普通队列满不能挤掉清理工作。
- async work 创建/入队失败会拒绝 Promise、释放任务与预算；Completion 失败也释放返回 CString。
- N-API 注册的底层函数是可信应用内部接口，不自带 UI 灰度授权；灰度开关在上层 factory。不能把这些函数开放给不可信网页脚本。

`types/libopenless_harmony/index.d.ts` 只追加三个 Promise 方法，旧方法类型不变。

## 3. 鸿蒙 ArkTS facade

新增 `entry/src/main/ets/imeactor/`：
- `ImeActorController.ts`：无平台依赖、可注入 transport 的有限 Promise FIFO，便于在普通 Node/TypeScript 环境跑契约。
- `ImeActorBridge.ets`：ArkTS nativeHost factory，`ImeActorBridge.create(enabled: boolean = false)`。构建 transport 延迟到真正 create；关闭时不调用任何新增 native 方法。

`ImeActorBridge.ets` 与 controller 未被 `OpenLessInputMethod` / `PanelLayout` 或手势代码导入。本批**没有修改** `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`。

与 Kotlin 同形：create → dispatchJson → destroy；transport 把 Rust 创建回复中的规范十进制 handle 提取成字符串。dispatch 返回的 outer JSON 保持不透明，调用者检查 outer ok 与 inner events，不将 u64 / u128 身份转成 JS Number。

N-API 的 Promise worker 可并发处理不同实例，但每个 controller 的 Promise FIFO 确保同一实例不会并行调用 Registry；跨实例互不阻塞。worker 的模型 / 网络工作仍在外部执行域；本批仅添加桥接适配，不在 controller 内跑 ASR / 模型加载。

## 4. 两端共同生命周期与并发契约

状态：NEW → OPENING → OPEN → CLOSING → CLOSED；失败进入 FAILED，仅允许终端清理。

1. 每个 wrapper 只能 create 一次；dispatch 在 create 前 / destroy 请求后拒绝。OPENING 中可入队 dispatch，它会等待 create 返回 handle。
2. 每实例普通任务预算 **32**（包含正在运行项）。Kotlin 单线程 FIFO 的终端队列保留一项；ArkTS terminal Promise 同样不占普通预算。create/dispatched frame 不会产生无界内部任务队列。
3. destroy 与入队接受在调用端同步划界；接受过的 work FIFO 完成后才 native destroy。后来的 dispatch / create 立即拒绝，不偷偷重建或复用实例。
4. 并发 destroy 返回同一 future / Promise，只调用 native destroy 一次。即使 destroy 发生于 OPENING，稍后创建成功的 handle 也会被终端任务销毁。
5. destroy 失败时保留 handle 和 transport、禁止继续 dispatch，允许调用者再次显式 destroy。native `destroyed` 视为已清理，避免响应丢失 / 已清理情形下永远无法完成本地清理。
6. Kotlin 调用者取消 create future **不取消已进入 native 的创建**；owner 仍需 destroy。内部 worker 继续接住晚到 handle，并可由已排队终端任务清理，测试覆盖该情况。ArkTS 不提供 Promise 自动取消语义，同样必须显式清理。
7. 禁止日志记录配置、handle、frame、回复或异常附带正文。wrapper 生成的本地错误都是静态码；不将正文作为 error.message。
8. 配置 / frame 大小在 facade 再次限制；Core 协议、字段策略、scope、票据、Unknown barrier 仍是最终门禁，wrapper 不自行重新授权任何旧操作。
9. transport request 序号仍由可信的 actor-facing 调用方统一分配。wrapper 不解析/重写命令内容，不给晚到结果补票，也不重新编号重试；并发调用者必须按接受顺序分配 Envelope.request。
10. owner 负责在会话/页面退出时调用 destroy。wrapper 不自动挂到旧 IME 服务生命周期，不声称 GC 能可靠释放原生 handle。

默认 native Registry 仍注入第七批的 `PreviewExecutor`：没有真实编辑器绑定，不能系统写入、上传音频或加载模型。把 factory 的 enabled 改为 true 仅开启隔离协议实验，**不等于启用生产 IME 写入**。

## 5. 测试与可复现命令

### 端侧 host contracts

`scripts/test-ime-actor-adapters.sh` 使用本机缓存依赖，不联网安装：

```bash
KOTLIN_LIB_DIR=/path/to/kotlin-or-gradle/lib \
JUNIT_JAR=/path/to/junit-4.13.2.jar \
HAMCREST_JAR=/path/to/hamcrest-core.jar \
TSC=/path/to/tsc \
bash scripts/test-ime-actor-adapters.sh
```

该脚本执行：
- Node binding contracts 3 项：Kotlin JNI 声明与 Rust 符号对应、N-API / ArkTS typings / C ABI / CMake 注册一致、旧主路径没有引入新 factory。
- Kotlin JUnit 7 项：关闭不创建 transport、生命周期 / opaque JSON 往返、OPENING 中 dispatch / destroy 顺序、预算与跨实例独立进度、取消创建 Future 后晚到 handle 清理、destroy 失败可重试、create 失败不派发。
- TypeScript strict 类型检查：controller 和原 `.ets` facade（临时复制为 `.ts`）针对实际 N-API typings 编译；这**不是 ArkTS SDK 编译**。
- ArkTS controller 的 Node 运行契约：关闭、FIFO、精确字符串 ID/JSON、预算、跨实例、destroy barrier、create/destroy 错误恢复、UTF-8 / NUL 限制。
- C++ N-API shim host executable：用实际 `ime_actor_napi.cpp` 对 mock native_api 运行，覆盖异步不提前调用 Rust、路由、返回字符串释放、参数/NUL/字节边界、async create/queue/completion 错误清理、普通预算满时保留销毁容量。以 `-Wall -Wextra -Werror` 编译。

测试只使用显式 latch / Promise gate，不使用网络、设备、随机数或 sleep。测试中的 timeout 仅用于让失效 latch 有界失败，不作为正确性排序手段。

### Rust 与差异回归

```bash
cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
# worktree 根目录
git diff --check
```

本轮可复现结果：Core **2236 通过 / 0 失败 / 12 忽略**；鸿蒙 Rust **8 通过**；Android Rust **140 通过**。Core/鸿蒙无编译警告，Android 在 Linux host 上仍有原有音频/捕获 unused/dead-code 警告；Kotlin 编译器本身在当前 JDK 上会打印 Unsafe 弃用警告，与本批源文件诊断无关。

## 6. 诚实边界与下一步

- Kotlin 测试是 portable JVM JUnit，注入 Fake transport；binding contracts 校验生产 JNI 声明，但没有在真实 Android JVM / 设备执行 JNI，也不是完整 APK Gradle 构建。
- N-API C++ 测试用 mock SDK ABI；ArkTS facade 用 TS strict 验证，没有 Harmony SDK HAP 编译或真机 N-API 测试。
- 两端不会自动接收键盘事件，没有 UI 控件、没有触摸手势改造，不改变旧 IME 输入行为。
- [第九批](ime-core-phase-nine-backend-parity.md) 已补齐双端后端执行器与输入客户端抽象的对称契约，保持默认关闭、不新增 UI。真实 native-thread HostExecutor 接线、文档版本和取消/排空门闩仍需平台实现与真机验收；在此之前不暴露前端入口。启用真实写入前必须撤掉旧自动写入兜底，不能双写。iOS 不接入。
