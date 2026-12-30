# IME 第十一批：Android / 鸿蒙前后端联合接入

**仅 Android 与鸿蒙，默认关闭，不涉及 iOS；沿用 PR #1544，不新增第二条并行写入路径。**

前置：[事务](ime-transaction-contract.md)、[Registry](ime-core-phase-seven-native-bridge.md)、[端侧适配器](ime-core-phase-eight-host-adapters.md)、[后端执行器](ime-core-phase-nine-backend-parity.md)、[高级后端](ime-core-phase-ten-advanced-backend.md)。

## 1. 本批从“契约”推进到什么

- 新增 `ime_live_host.rs`：真实编辑器专用 Native Live Registry / executor mailbox。与旧 Preview Registry 分离；旧 `ImeActorBridge` 接口保持不变。
- Android：`OpenLessImeService` 接入 `ImeLiveSession`、真实 `AndroidImeLivePort`（捕获 InputConnection）、独立 `ImeLiveRimeDecoder`；复用第九批 ImeBackendExecutor 负责 batch / replay / Unknown。
- 鸿蒙：`InputSession.ets` 接入 `ImeLiveController.ts`、真实 `HarmonyImeLivePort.ets`（捕获 InputClient/inputSession）、独立私有 Rime decoder；复用第九批 async executor。
- 前端：复用原候选条、按键、预编辑条与设置，接上重排/预测、Undo Commit、触控采样、有限词表滑行和隐私清除。

这是**源代码中的真实系统客户端调用链**，不再只是 Fake-Host；但本轮未在手机上启用或验收，不能宣称生产可用。开关默认false，必须使用同时含新Rust/JNI/N-API导出的整包，不能只替换UI资源。

## 2. 唯一授权执行闭环

```text
用户输入/候选点击
 → UI coordinator有限FIFO（Core/JSON在线程/原生worker执行）
 → Native Live Registry.dispatch
 → HostBridge pending_commit → inspect → host_write
 → LiveExecutor只排入一个不可重建的NativeWrite
 → native take（一次）
 → 当前编辑器线程重新捕获完整有界状态
 → native claim(token, actual state)（一次）
 → 第九批后端executor执行一次guarded commit/replace
 → 独立读回文字+caret、batch/deadline结果
 → exact ack_host_write
 → Applied后arm Undo / 预测；Unknown进入单向隔离
```

普通 `WriteDispatched` 事件仍只有token，不含可执行正文。私有 `take` grant 只在 coordinator 与 editor port 之间流动，**不进入候选UI、Web IPC、剪贴板或日志**。不根据前端列表重新构造 HostWrite。

### 私有 Native Live 调用

Android JNI `nativeImeActorLiveCall(operation, handle, payload)`；鸿蒙 N-API `imeActorLiveCall(...) → Promise<string>`，底层 Rust `openless_ime_actor_live_call`。这些是可信输入法owner的私有链路，不向ArkWeb/HarmonyApi动态命令暴露。

| operation | 用途 |
| --- | --- |
| capabilities | 版本探测；旧库无此方法时在接管之前保持旧路径 |
| create / destroy | 独立live实例，容量16、handle不复用，销毁清理scope/文档/回执 |
| state | 可信native采集的Normal完整有界文档、selection、revision、identity；私密/超限拒绝存储 |
| dispatch | 原版Core Envelope命令；全部旧版本门禁仍在 |
| revoke | 立即撤销最终scope latch，不等候网络/model/decoder任务 |
| take | 一次性取出Core授权动作，第二次为null |
| claim | 精确token、scope、完整grant（正文/区间/kind不可篡改）、当前已同步state、文档字节及预期文字匹配后一次认领 |
| dispatch_revoked | owner已观察到焦点/光标失效时，在同一个actor锁内先撤权再处理迟到ack，不伪造transport序号 |

所有u64/u128仍是规范十进制字符串。配置中live lane允许 `replica:"auto"`，在native worker分配UUID，避免临时会话重复使用个人事件ID。live/preview handle属于不同接口命名空间，不能混用。

### 迟到ack的关键处理

输入客户端变化即刻 `revoke` + 本地focus epoch。已进入OS的编辑无法撤回，但失效owner的ack使用 `dispatch_revoked`：Core先失效旧scope/学习/锁，再关闭旧尝试，**不消费新buffer、不生成旧框学习、不arm旧Undo**。这也覆盖某个后续有限命令重新bind了同一个scope的竞态。

## 3. 可验证编辑器准入与隐私

新路径只接纳**已验证的普通短文本**。不满足条件时在任何Core grant前保留旧键盘，绝不先试写再兜底。

### Android

- 仅文本class；Password、Visible/Web password、TYPE_NULL、数字/未知类型以及OS `IME_FLAG_NO_PERSONALIZED_LEARNING` 不接管。
- `getExtractedText` 请求styles+monitor，要求完整提取：startOffset=0、非partial、全文≤4096 UTF-16、合法selection边界；有任何 composing span就不接管。
- 完整提取用于“精确文档/选区/读回证据”，不是候选上下文。Native normal gate在请求前检查；超过上限不复制/存储/上传全文。
- scalar↔UTF-16转换基于**同一次完整native快照**，支持emoji/组合字符，不把JS/String.length当scalar。
- 文字monitor与selection observer可失效Undo，即使caret未变或收到外部ABA编辑通知。未知partial更新保守失效；不能用旧快照冒充新文档版本。

### 鸿蒙

- 属性已验证、非密码、非兼容/未知客户端、已知selection元数据，且旧Rime队列空闲/encoding为空时才接管。捕获InputClient lease与generation，并再次核验bundle/window未变；缺少windowId不接管，包名/窗口本身不作为编辑器身份替代。
- API23可用的 `getEditorAttributeSync`、`getTextIndexAtCursorSync`、`getForwardSync` / `getBackwardSync` 获取有界完整证据；cursor>4096直接拒绝，前后总请求最多4097，只有全文≤4096 UTF-16才保留。
- 非折叠选区还要求已观察文本与native读回一致；无法证明的客户端继续旧路径。
- 最终claim返回后再次比对当前state/focus，不yield地调用捕获客户端的 `selectByRangeSync` / `insertTextSync`，再实际读回。
- text/selection metadata独立识别外部变化；含歧义的延迟中间selection会保守撤销恢复资格，而不是猜测当前选区。某些客户端可能只完成文字撤销而拒绝恢复本地草稿，需真机矩阵确认。

### 与原有限上下文契约的关系

本批的**显式开关**说明临时有界全文检验：这是为了客户端身份/选区/完整写入确认而新增的native proof预算，不是放宽候选/模型的上下文权限。普通候选 `before/after` 仍每侧≤128 scalar；Rime只收到用户本地raw，不收到验证全文；不上传、不写历史、不日志记录。旧路径和私密字段不为此新增全文查询。

Native文档/写前选区与Core journal只活在当前实例，销毁释放；普通String释放不保证安全擦除。正文无Debug/telemetry。用户关闭学习则不读取个人词频/拒绝/校准；实验数据当前是**本地会话级**，不承诺跨字段持久化/同步，也不修改旧Rime个人词库。

## 4. 前端输入、候选与安全降级

### 候选链

1. 本地raw变动先refresh Core scope，再预留原始candidate ticket。
2. 解码在独立Rime域运行，最多一个pending任务，旧任务合并丢弃；使用 `openless_pinyin_private`，不会学习或自动写编辑器。
3. 为避免错误消费后缀，每个最多6项候选在**私有Rime session**回放/试选，只有 `commit == label && input == empty` 的全覆盖候选才发布。未知部分消费候选不伪装成全句。
4. 原票据publish后运行M1确定性重排，再发布最终snapshot。中间重排状态不重绘为另一份可点击列表；点击携带渲染时immutable revision/ID。
5. stale点击只重绘/提示重新选择，不按新索引补提交。预测/滑行行也绑定渲染revision，光标移动/手动编辑后旧行不能在新anchor写入。

预测使用Core当前before窗口及有限演示词表（你好→世界、用 Docker→部署、hello空格→world等）。新增只读native context查询允许在Undo仍armed时读取相同版本的128-scalar上下文，**不refresh掉Undo journal**。这是一个可扩展接入口，不是大型语言模型产品准确率承诺。

### 基础交互

- 默认关闭：原输入、原语音与基础键盘行为不变。
- 开启实验：使用**本地词级草稿**，不调用系统setComposingText；空格/候选/回车确认草稿，空草稿回车才执行编辑器动作。设置项明确说明这一语义。
- 英文模式保持原始大小写与字节，不送拼音解码；空格确认整词+空格的单次事务，不能误变成中文或漏空格。中文拼音模式确认已显示首选。
- 普通退格也新增 `delete_backward` Core事务：native证明精确选区或光标前完整extended grapheme，生成新的 `WriteKind::Delete`，同一执行器处理。空文本只允许Undo/Delete，不允许空转换候选。光标在字素内部时拒绝，不删除半个ZWJ/组合字符。
- Undo优先：紧接退格尝试最近提交恢复；已失效则以新读回状态处理该次普通退格。没有绕过Core调用旧DEL；连续退格仍保持同一会话。
- 回车动作、语言/模式切换、旧整词删除手势、语音只在draft为空、没有在途任务和Unknown barrier时**先销毁/移交owner**，再由既有功能接管。部分边界之后需重新聚焦/显式启用回到实验路径，不并行运行两个仲裁器。
- accepted本地按键按FIFO处理，不能以“只保留最新候选请求”为理由丢掉中间字母；候选计算的sequence与写入撤权focus epoch分开。
- 32项队列满会明确提示本次事件未接收，不无限积压。UI调用不get/join；模型与native JSON不在主线程等待。

### Unknown

写后超时、返回值/读回不一致、部分修改、batch收尾失败：Unknown→锁定当前会话，清空可提交候选，禁止旧路径重试/粘贴/语音接管。用户须检查实际文本并重新聚焦；关闭开关不自动解除当前Unknown。新lane暂不实现native排空/用户确认latch，`recovery_ready`始终false，不能靠一条JSON“已排空”解锁。

### 语音保留

现有语音识别/录音/结果确认服务保持原实现。本批没有把Core ASR网络/模型执行塞到UI：live lane拒绝直接begin_asr，语音手势先完成idle handoff并销毁typing actor，再交给原语音服务。鸿蒙在starting阶段保留hold-release/cancel标记，防止松手后才意外开始录音；有草稿/未知结果则拒绝启动麦克风。原ASR能力不被实验输入替代。

## 5. 触控、滑行与清除设置

Android键盘复用现有surface：只有live普通字段开启时采集，最多256点；按键内相对坐标映射固定QWERTY归一化区域。采样开关关闭/私密/blur时不采集并释放trace，不改旧符号上滑、长按或voice手势。滑行另有显式开关，足够长轨迹才消耗一次gesture，不再同时插入末尾字母；显式开启时字母滑动优先Glide，符号仍可长按，关闭时原上滑行为不变。

鸿蒙复用普通按键Tap/SymbolGesture：只追加标准布局的touch采样，不改SymbolGesture/KeyHoldGesture/PanelLayout。滑行使用独立原生ArkUI三行字母轨迹板，避免抢占已有上滑符号/长按手势；超256点丢弃整条，不解码截断前半段。

Core空间解码已收到真实坐标（当前使用均匀字母prior），结果**不静默改写实际按键字母**；用户显式确认原文时才可用意图标签校准。Glide为hello/help/world/docker/nihao/zhongguo有限演示词表，UI标明实验小词表；选择后替换本地草稿并通过Core确认上屏。Undo恢复glide/预测的literal草稿后，不重新当作拼音强推中文。

两端设置默认false：启用、会话个性化、原文确认校准、滑行。清除透传 `clear_touch_calibration` / `clear_rejections` / `delete_all_learning`，不触碰旧个人词库。第三批永久delete-all语义仍在：当前Core store清除后不重新学习，下一新会话使用新replica；不假装已实现跨会话词库持久化。

## 6. API23 / 原生 UI 与构建

鸿蒙候选条、预编辑、设置和轨迹板全部为ArkUI Row/Column/Button/Text/Scroll/Grid，**没有WebView UI接入**。不在AttributeModifier.applyNormalAttribute调用instance.animation；复用原有@Styles pressMotion，基础手势文件未改。

新InputClient方法均在API10即可用，符合API23边界；本轮在独立SDK staging以compatibleSdkVersion=23、现有SDK26编译器执行 `default@CompileArkTS` 成功。没有修改仓库产品SDK版本来掩盖源错误。staging补入构建脚本正常产生的web/index.html与本地类型依赖，不能把该编译等同于已打包HAP或真机运行。

Android `:app:compileDebugKotlin` 与完整 `:app:testDebugUnitTest` 使用真实Android SDK编译。新增5项Robolectric测试运行EditableInputConnection，覆盖Unicode选区上屏/Undo、整字素删除、私密/焦点零读取/零写入、system composing拒绝与同标签候选视图复用不重定向旧点击。

## 7. 联调测试（真实 Rust，不是伪造 JSON）

新增 `scripts/test-ime-live-integration.sh`：

- JVM侧用同名测试JNI声明加载**实际Android Rust host cdylib**，真实Native Registry/HostBridge/邮箱/claim/ack；只注入OS文档与decoder。
- Node侧编译实际 `ImeLiveController.ts`，通过Python ctypes调用**实际鸿蒙Rust C ABI**（准确openless_free）；不是Fake Core。
- 对称9场景：快速连打不丢字、候选重排/预测/提交/Undo、完整emoji与非空Unicode选区恢复、普通grapheme退格不断开会话、英文空格与显式预测、旧预测失效、焦点撤权0修改、Unknown0兜底0重复。
- Core新增邮箱一次take/claim、grant篡改拒绝、私密state拒绝、撤权后迟到Applied不学习/不消费，以及原生grapheme删除grant测试。
- 原13项Kotlin / 20故障双端契约、N-API mock、5项绑定/灰度合同继续执行。N-API cleanup容量从原preview-only的16扩为preview+live两lane共32，不能被普通64项work挤掉；只对幂等destroy有限重试，不重试系统写入。

```bash
# 先在独立target编译host库（不是手机ABI），测试脚本从环境读取实际产物路径
cd openless-all/app
cargo test -p openless-core -p openless-harmony-host --locked
cargo build -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
cargo build --locked
# 根目录，依第八批配置编译器/JUnit/TS路径，额外设置：
JSON_JAR=/path/to/org.json.jar \
IME_LIVE_JNI_LIBRARY=/path/to/libopenless_lib.so \
IME_HARMONY_LIVE_LIBRARY=/path/to/libopenless_harmony_host.so \
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# 有Android SDK、JDK21、Gradle依赖缓存时：
cd openless-all/android
ANDROID_HOME=/path/to/sdk JAVA_HOME=/path/to/jdk21 ./gradlew :app:testDebugUnitTest --offline
# 根目录
git diff --check
```

标准Gradle没有host JNI环境变量时会skip专用JNI联调类；专用脚本使用真实org.json与JNI库实际运行这些测试，不能把skip数冒充联调通过。Robolectric无需真机，不代表Binder跨进程时序证明。

### 本轮结果

| 验证 | 结果 |
| --- | --- |
| openless-core --locked | **2255通过、0失败、12忽略** |
| Android Rust / 鸿蒙 Rust --locked | **141 / 9通过** |
| Android完整Gradle单测 | **447总项，438通过、9专用JNI用例因无host库环境变量skip** |
| 独立真实Rust JNI联调 | **上述9个用例实际全部通过**（不是把skip算通过） |
| Robolectric实际EditableInputConnection/候选视图 | **5项通过，包含在Gradle中** |
| Kotlin既有后端与灰度契约 | **13项通过** |
| 真实Rust C ABI + TS模型 | **9个对称场景通过** |
| 绑定/准入契约 | **5项通过** |
| 20场景双端、ArkTS controller、N-API C++ -Werror | 通过 |
| Android Kotlin完整编译 / SDK ArkTS CompileArkTS | 通过（SDK staging compatible=23） |
| Harmony IPC audit --check | 通过（既有108/210覆盖，无新增Web命令） |
| rustfmt --check / git diff --check | 通过 |

Core/鸿蒙Rust无编译警告；Android Rust仍有既有Linux host音频/捕获unused警告，Android/SDK存在既有弃用与设备syscap提示，Kotlin编译器在当前JDK有Unsafe工具链提示。本批不宣称全仓库或SDK零警告。

## 8. 交付边界

- 有真实系统API源接线、Android完整编译/Robolectric、鸿蒙SDK ArkTS编译与真实Rust双端联调；**无手机真机验收、无本轮已签名APK/HAP发布**。
- 必须用最新源重新构建两端Rust库、N-API与应用，不支持把新C++挂到旧Rust.so；ABI符号与编译脚本已同步，能力探测只用于缺失方法的安全准入，不授权系统写入。
- 仅普通、完整可核验短文本；长文档、私密/未知、自定义不支持读回的编辑器保持旧路径。Undo只恢复文字，不承诺富文本样式撤销。
- 原生跨进程API本身无法被Core变成数据库原子事务；外部编辑/中间回调不明确时宁可撤销恢复资格或Unknown隔离，不声称所有编辑器都可靠支持智能退格。
- 默认开关保持关闭；下一步应逐设备/应用灰度验证四项零违规、monitor/selection回调、语音hold/cancel、键盘手势与真实模型质量/延迟，再决定是否扩大范围。严格不涉及iOS。
