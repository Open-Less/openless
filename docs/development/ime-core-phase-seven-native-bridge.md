# IME 第七批：Actor Registry 与 Android / 鸿蒙 Rust 导出

仅适用 **Android / 鸿蒙**，不涉及 iOS / 桌面。分支 `feat/ime-tx-foundation`；不更改旧 IME 调用路径。

## 1. 本批交付与灰度边界

- Core：`ime_actor_registry.rs` 提供 `ImeActorRegistry<E: HostExecutor + Send>` 与共用 wire facade `NativeImeActors`。
- Android：`android/rust/src/ime_actor.rs` 提供 Rust 方法与 JNI 符号。
- 鸿蒙：`harmony/rust/src/ime_actor.rs` 提供 Rust 方法与 C ABI，沿用工程现有 Rust → N-API 原生适配的字符串入口形式。
- HostBridge 新增 `rejection_stats` 只读计数命令；沿用 `clear_rejections` 显式清除。

**原生默认执行器为 `PreviewExecutor`**：不绑定任何 OS 编辑器，`inspect` 返回 Executor 错误，不会调用 commitText / insertText，不上传音频、不加载模型；即使调用方发送 verified 或联网许可也不会执行系统操作。它不是已经接线的生产输入法。名称中的 Preview 表示安全灰度用途，不保证所有写入请求都返回 Preview 事件（没有实际身份时会拒绝）。

Core 泛型 Registry 可由之后的原生适配器注入真实 HostExecutor，但本批 native 静态 registry 不能从 JSON 切换成真实写入执行器。旧 Android nativeImeCommand、鸿蒙 openless_invoke 等路径保持原样；没有新增 Kotlin UI 调用、ArkTS 注册、双写或自动兜底。

## 2. 注册表并发与生命周期

每个进程级 native registry 容量 **16 个实例**。泛型 registry 可配置 1..64，超界返回 InvalidCapacity，达到上限返回 Limit。

- 进程内 handle 与 Core session 使用同一个严格递增 u64 分配器，不复用，耗尽明确拒绝。
- 每实例私有 HostBridge / executor / composition / press / candidate / ASR / learning / rejection；不能用另一个 handle 的 token 确认当前事务。
- map 只用于查找 Arc 与创建 / 删除注册项；dispatch 取得 Arc 后立即释放 map 锁，再获取该 actor 的 `try_lock`。
- 同 actor 并发派发返回 **Busy**，不阻塞等待，更不丢到无界内队列；调用者须在外部串行 actor 队列中保留原 transport request，Busy 后重试。Busy 命令没有消费 request 序号。
- 不同实例可独立派发。创建时在 map 锁下进行有限初始化与初始 bind_scope(None)；自定义 executor 初始化 / bind 回调必须非阻塞且不可重入 registry。
- destroy 先从 map 删除，阻止任何新查找，再等待正在执行的**有限 reducer**结束，take 出 actor 并 shutdown。之后即使某迟到 dispatch 已捕获旧 Arc，也只能看到 None，不能复活旧实例。
- shutdown 清除句柄、录音与 queued grant，通知外部 ASR 取消，bind_scope(None) 撤销 queued write。不会 join worker，也不等待网络 / 模型加载。已经进入 OS 的调用仍须由真实 native adapter 排空；销毁 registry 不是撤销 OS 写入的证明。
- registry Drop 同样执行 shutdown；毒化 actor 不再派发，但 destroy / Drop 仍取出状态并清理，返回 Poisoned。panic 不会自动重建会话或重用 ID。
- registry 不提供后台线程，锁只保护状态变更 / 有界编辑事务。网络、ASR、octagram、模型加载必须在独立执行域，完成后带票据回送。禁止执行器在 reducer 回调中做耗时同步操作。

Native facade 使用 OnceLock 保持进程级 registry，不能在存在迟到回调时重置其计数器。进程重启后旧 native 对象 / 回调必须由宿主释放，handle 不可跨进程持久化。实例的 dataset / replica 必须由宿主分配：多个同时可写的学习实例不要共用同一 replica 身份；本批不提供持久化或全局学习库合并。

## 3. 共用 wire facade

Rust 方法（Android / 鸿蒙同形）：

```rust
ime_actor_create(config: &str) -> String
ime_actor_dispatch_json(handle: &str, frame: &str) -> String
ime_actor_destroy(handle: &str) -> String
```

创建配置最大 256 bytes，dataset / replica 为非零规范十进制 u128 字符串：

```json
{"dataset":"123","replica":"456"}
```

返回：

```json
{"ok":true,"handle":"1"}
```

dispatch 的 frame 是 [第四批协议](ime-core-phase-four.md) / [第六批扩展](ime-core-phase-six-m1-bridge.md) 的完整 Envelope。返回是**外层传输结果 + 内层不透明 JSON 字符串**：

```json
{"ok":true,"response":"{\"version\":1,\"request\":\"1\",\"events\":[...]}"}
```

外层 ok=true 表示找到了 actor 并运行 reducer；内层仍可能有 rejected 事件。实例不存在 / 已销毁、锁冲突、超容量、无效配置等为：

```json
{"ok":false,"error":"destroyed"}
```

可见错误码：destroyed、busy、limit、exhausted、poisoned、invalid_config。重复 destroy 返回 destroyed，不冒充再次成功。handle 必须规范十进制，不能传 Number、负数、前导零或溢出。

frame 的 16 MiB 上限仍在 Controller 中生效。JNI / C 输入转换会先复制外部字符串；调用方必须在创建 Java / native buffer 前也执行长度预算，不能以 Core 上限替代 FFI 缓冲管理。

所有正文 wire 无日志授权；禁止记录 config / frame / response（可含密码 raw），错误只回传静态码。学习快照 JSON 内精确整型仍须按前批约定视为不透明字节，禁止经 JS Number 中转。

## 4. 原生导出

### Android Rust / JNI

新增 JNI 符号：
- `Java_com_openless_app_OpenLessNative_nativeImeActorCreate`
- `Java_com_openless_app_OpenLessNative_nativeImeActorDispatchJson`
- `Java_com_openless_app_OpenLessNative_nativeImeActorDestroy`

输入均为 Java String，返回 Java String，handle 也是字符串而非 jlong。JNI 转换失败返回静态 invalid_string；无法分配输出 Java String 时返回 null，由调用端处理 pending JVM exception。没有 Kotlin 声明或 UI 接线，需后续灰度绑定。

### 鸿蒙 Rust / N-API adapter-facing C ABI

新增 C 符号：
- `openless_ime_actor_create(const char *config)`
- `openless_ime_actor_dispatch_json(const char *handle, const char *frame)`
- `openless_ime_actor_destroy(const char *handle)`

字符串须为有效 NUL 结尾 UTF-8，调用期间有效；返回 Rust CString，交给已有 `openless_free` **释放一次**。null / 非 UTF-8 返回 invalid_string。任意悬空指针无法由 Rust 检测，不属于可接受输入。

本批提供的是供现有 N-API native adapter 调用的 Rust C 导出层，**未新增 ArkTS / N-API JS 函数注册**，不声称真机 inputSession 已接线。

## 5. 拒绝记忆统计与隐私

`rejection_stats` 返回 `rejection_stats { pairs: u32 }`，不返回 pair 指纹 / input / correction。

- 只有当前 Normal + allow_learning 才能读取；Password / Unknown / 禁止学习在读计数前返回 PrivacyDenied。
- `clear_rejections` 是用户显式删除操作，受限字段中也可执行，不读取 / 返回任何个人 pair；销毁实例会释放其全部本地拒绝记忆。
- 原有 capture / forget / rerank policy guard 保持不变。统计入口不能用于绕过私密字段门禁。

## 6. 确定性与原生测试

Core 注册表测试覆盖：
- 有界创建、容量满、销毁后的旧 Arc 为 None、重复销毁 / 迟到命令拒绝、ID 不重用；
- 8 个并发实例的不同 session 隔离，同 actor 被占用时 Busy，另一 actor 仍可运行；
- 毒化锁的 fail-closed 与销毁 / Drop cleanup 信号；
- facade JSON 创建 / 派发 / 销毁、非法配置、Password 的 stats / capture 门禁与显式清除。

Android Rust 测试覆盖共用导出方法、4 实例并发、未知字段隐私、销毁后拒绝；JNI 函数纳入宿主 crate 编译，但**没有 JVM 仪器化执行**。

鸿蒙 Rust 测试覆盖真实 C ABI 分配 / 返回 / 释放、null 输入、Password 门禁、销毁后拒绝与 4 实例并发。测试运行在 Linux 开发机，**不是鸿蒙真机或 N-API runtime 测试**。

验证命令（可设独立 CARGO_TARGET_DIR 避免其他 worktree 缓存锁）：

```bash
cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
# Android 是独立 workspace
cd ../android/rust
cargo test --locked
# worktree 根目录
rustfmt --edition 2021 --check openless-all/app/crates/openless-core/src/ime_actor_registry.rs openless-all/app/crates/openless-core/src/ime_host_bridge.rs openless-all/android/rust/src/ime_actor.rs openless-all/harmony/rust/src/ime_actor.rs
git diff --check
```

Android 独立 Cargo.lock 补入 Core 第二批已经锁定的 `unicode-segmentation 1.13.3`，只增加这一依赖边，不升级其他包。

第八批已增加 [Kotlin / N-API / ArkTS 灰度适配器](ime-core-phase-eight-host-adapters.md)，将上述 Rust 导出接到默认关闭的端侧异步 FIFO；本篇关于未接线状态的描述对应第七批交付点。真实 HostExecutor 最终 guard / revision / recovery latch、外部 worker 当前许可门禁仍待实现，再以平台 fake-client 与真机灰度验证。不能在灰度入口与旧输入路径同时启用真实提交。
