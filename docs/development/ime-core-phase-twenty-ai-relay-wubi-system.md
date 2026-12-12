# IME 第二十批：AI / LAN 采音 / 五笔 / 本机资料能力

基线 `d7254c03`，分支 `feat/ime-tx-foundation`，沿用 PR #1544，不创建新 PR。
只向 `fork` 推送，不向 `origin` 推送。移动端范围仅 Android、鸿蒙及共享 Core；E 批按授权扩展
Windows/macOS/Linux 的独立原生连接端点，不涉及 iOS。

> **第二十批仍未收官。** A 批（`62308bb2`）交付常用语子项；B 批在此基础上新增
> 原生 AI 面板和统一历史主动推荐，详见本文末尾。B 批的 LAN 远程采音 **未交付**：
> 手动 IP + 配对码首次信任的服务端认证缺口不能用跳过 TLS 校验来冒充解决。
> C 批已实现五笔 86/98；D 批接入 Android 系统短信 User Consent 与双端联系人本地来源组，
> 鸿蒙短信按普通签名权限边界安全降级。E 批补齐 LAN 原生认证、双端前台采音发送与撤销，
> 验证和使用边界见文末；此前 B/C/D 的“未交付”是历史记录，不代替当前 E 批状态。
> **未进行 Android/鸿蒙实体设备的权限、扫码、真实麦克风及跨机器上屏验收，不标记整批真机收官。**

## 交付范围与欠项

| 能力 | 本次状态 |
| --- | --- |
| Ask / 轻润色 / 扩写 / 要点整理统一 AI 面板 | **B 批实现**；独立生成授权、结果预览与显式事务写入，见下文 |
| LAN 手机麦克风：扫码/PIN、设备管理、授权撤销、音频发送 | **E 批实现**；独立原生双向认证、扫码 CA 指纹 Pinning、双端前台 PCM 发送/重连/解绑；浏览器证书与 `/ws` 不变，验证边界见文末 |
| 五笔 86/98 schema、合法资源、切换、编码提示、四码事务 ack | **C 批实现**；双端实验入口、真实 Rime + Core C ABI 与真实 JNI 验证，未作实体设备验收 |
| 持久剪贴板与 actor 会话剪贴板统一主动推荐 | **B 批实现**；显式默认关闭；统一策略、不复制成第二份持久库，不自动读取系统剪贴板 |
| 常用语分类、搜索、置顶、正文前缀召回 | **已实现**；验证范围见下表，不代替真机验收 |
| 系统短信验证码通道 | **D 批 Android User Consent 实现**；鸿蒙实际能力/权限检查后安全降级，不声称普通应用能读取短信 |
| 系统联系人独立本地词库来源组 | **D 批双端实现**；原生逐次确认 + 系统授权、姓名最小查询、独立本机来源组及整组删除；不上传云 ASR 热词 |

## 常用语契约

仍使用本机 `ime_actor_pro` / `actorPro` 配置的 `snippets` 数组，不建立第二份短语库。
旧配置 `{trigger,template}` 无需迁移；新字段 `category` 缺省空串、`pinned` 缺省 false。
新的 `snippet_prefix` 缺省 **false**，不改变已有精确缩写展开。

```json
{
  "snippet_prefix": true,
  "snippets": [
    {"trigger":"hello","template":"你好，稍后回复。","category":"问候","pinned":true},
    {"trigger":"meeting","template":"会议日期 {date}，时间 {time}","category":"工作","pinned":false}
  ]
}
```

- 最多 64 条，缩写唯一，`[a-z0-9_]{1,24}`。正文 1–512 Unicode scalar，分类最多
  32 scalar。分类不允许控制字符；正文只允许换行/制表符，不允许其他控制字符。
  占位符仅 `{date}` / `{time}`。Core 为最终验证者，两端管理器使用同样的长度/字段规则。
- Core 召回最多 8 条：精确缩写优先，其后置顶优先，同档保持保存顺序。开启前缀召回后，
  匹配原始草稿或现有 decoder 的首选正文前缀；不扫描正文中间子串，不伪造拼音转换。
- 只有精确缩写展开可以成为首选；正文前缀补充放在普通候选之后，不抢 decoder 首位。
  没有真实 decoder 结果时仍保留 raw-first。占位符在召回后展开，最终重复文本去重。
- `category` / `pinned` 为常用语自身的管理元数据，不复用会话候选置顶、不依赖学习开关，
  不创建云词条或 ASR 热词。管理搜索支持缩写、分类、正文；管理置顶排序不修改保存顺序。
- 选中召回短语仍经过原 `press → commit → take/claim → native write → ack` 链路；预览、
  搜索、编辑、置顶不写宿主。切框、旧 revision、Unknown 等安全处理沿用事务协调器。
- 密码/未知字段的 Core `DataUse::LocalCandidates` 门禁仍禁止召回。鸿蒙密码/未验证字段
  不渲染常用语管理内容，异步导入在回调后重新检查 generation、字段和 handoff 状态。

## 双端入口

### Android

`ImeProSettings` 调用原生 `ImePhraseSettings`，提供搜索、分类编辑、正文编辑、置顶、删除
和新建。编辑已有条目保留元数据；重复缩写不能覆盖另一条，空草稿保存不能隐式清空整库。
设置仍在重新聚焦后进入实验 owner；不修改旧 Rime 主路径。文本控件启用
`IME_FLAG_NO_PERSONALIZED_LEARNING`；这不是对第三方键盘的绝对隐私保证。

### 鸿蒙

`InputMethodPanel` 原生 ArkUI 设置页提供同等常用语管理。保留 PasteButton 显式导入旧的
`缩写=正文` 格式，新增 JSON 数组整份导入以保留分类/置顶；无效数据保留原配置。
保存仍要求可 handoff，不丢弃既有事务草稿。没有新增 Web UI、没有修改
`PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，没有在 AttributeModifier
里调用 `instance.animation()`。

## A 批验证记录（62308bb2）

日志目录：`/data-win/openless-cache/agent/scratch/ime20-validation/`。

新增测试：Core 旧配置兼容、元数据边界、召回默认关闭、稳定置顶、精确缩写优先、
不抢首位、8 条上限、占位符去重、密码/未知字段拒绝；真实 JNI / C ABI 双端协调器回放
“拼音 decoder 正文前缀 → 候选预览（0 写入）→ 显式选择 → 事务上屏 → 撤销恢复草稿”；
Android Robolectric 原生常用语表单新增、搜索、编辑保留元数据、取消置顶、删除和冲突拒绝；
鸿蒙 TS 模型测试旧格式、类型检查、scalar 长度、分类/正文搜索、置顶及不修改存储顺序。

### 复现命令

```sh
cd openless-all/app
cargo test -p openless-core --locked -j 2
cargo test -p openless-harmony-host --locked -j 2
cargo build -p openless-harmony-host --locked -j 2
cd ../android/rust
cargo test --locked -j 2
cargo build --locked -j 2
# 仓库根；配置真实 Kotlin/JUnit/JSON、TSC 及本分支动态库：
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# JDK 21 / Android SDK 37.0，不在 Robolectric 中加载 host JNI：
cd openless-all/android
unset IME_LIVE_JNI_LIBRARY IME_HARMONY_LIVE_LIBRARY
./gradlew :app:testDebugUnitTest --offline
# 当前生产源码同步至 SDK staging，compatibleSdkVersion=6.1.0(23)：
hvigorw --mode module -p product=default -p module=entry@default \
  -p buildMode=debug default@CompileArkTS --no-daemon
# 仓库根：
rustfmt --edition 2021 --config skip_children=true --check \
  openless-all/app/crates/openless-core/src/ime_pro.rs
git diff --check
```

### 已完成的检查

| 检查 | 结果与日志 |
| --- | --- |
| Core 全量 | **2328 通过、0 失败、12 忽略，31 套**；`core-final.log`，包括新增 2 项常用语契约测试 |
| Android Rust | **142 通过、0 失败**（139 单元 + 3 集成），cdylib 构建通过；`android-rust.log` / `android-build.log` |
| 鸿蒙 Rust | **9 通过、0 失败**，cdylib 构建通过；`harmony-rust.log` / `harmony-build.log` |
| Android Gradle / Robolectric | **516 项，471 通过、45 JNI 专用 skip、0 失败**；`gradle-final.log`；45 项由下面的真实 JNI 独立执行补齐 |
| 真实 JNI + Kotlin 协调器 | **45/45 连续两次通过**；`live-final.log` / `live-confirm.log`，包含新增正文前缀/置顶/显式提交/撤销回放 |
| 真实 C ABI + TS 协调器 | **全量通过**；`live-final.log`，包含新增常用语场景、已有事务故障矩阵及 7 项语音场景；另执行新增常用语模型检查 |
| 生产鸿蒙 InputClient 端口 | **3/3 通过**；`live-final.log`，包含 suffix 清空、选区恢复、缺回执 Unknown |
| actor/backend/N-API 既有合同 | **通过**；`adapters.log`，包含 Kotlin 13 项、20 项共享故障矩阵及 C++ N-API 合同 |
| 鸿蒙 API 23 SDK 编译 | **通过**；`arkts-final.log`；compatible SDK `6.1.0(23)`、compile SDK `26.0.1`。保留既有 deprecated/syscap 等告警，不宣称零告警 |
| 原生编译源码一致性 | `source-integrity.log`：3 个 Android Kotlin、4 个鸿蒙 `.ets/.ts` 文件与实际 staging 逐字节一致 |
| rustfmt / diff | 新改 Rust 仅 `ime_pro.rs`，`rustfmt.log` 及 `git diff --check` 通过 |

首轮 `gradle.log` 保留 1 项失败：旧短语设置测试仍假定只有一个 EditText 和批量文本编辑器。
改为真实分类表单后，同一测试保留了方案/模糊音持久化、隐私标记、重复缩写拒绝和不污染旧
Rime 偏好的断言；空表单现在不能隐式清空整库，须显式删除。修正测试后重跑完整 Gradle，
不是删除测试或把失败改为 skip。另新增两项独立模型与原生管理 UI 测试。

首轮 `live.log` 中原有 `unicodeGraphemeCommitAndUndoPreserveScalarBoundaries` 出现一次
render timeout（45 项中 1 项失败），未更改该测试或生产协调器来绕过它；相同源码、固定动态库
重跑整套后 `live-final.log` 为 45/45 通过；再次完整复核 `live-confirm.log` 同为 45/45，
两轮 C ABI/语音矩阵也全部执行通过。
保留首次失败，不能据单次重跑把偶发超时称为已定位修复。`native-libraries.sha256` 记录
本次两份固定动态库的 SHA-256；不使用共享 target 后续构建覆盖的别名作为测试对象。

SDK 编译与 host fixture 不代替双端实体设备交互验收。
特别是鸿蒙在 IME 面板内编辑 TextInput/TextArea 的焦点往返、软键盘交互与长列表滚动，
当前只有 SDK 编译检查，**没有实体设备体验通过结论**。

## B 批：原生 AI 面板与统一本机历史推荐

基线 `62308bb2`，仍沿用 PR #1544，默认 actor 开关及旧 IME 主路径不变。
新增配置 `ai_panel=false`、`clipboard_auto=false`。不触碰三份禁改文件、不改 iOS。

### 1. AI 的两种独立授权

Android 原生键盘 studio 内的“AI 面板 / 返回键盘”切换原生 body 面板，不把完整预览永久
挤在字母键上方；鸿蒙为原生 ArkUI AI 页。两端均有 Ask / 轻润色 / 扩写 / 要点整理。
先开启实验配置，每次点击操作仍需确认“发送至已配置 provider”；结果为可滚动的完整预览，
不是截断到前 100 字。生成成功不提交编辑器、不自动替换、不沿用语音润色的自动写入路径。

1. `plan_ai` 从 Core 当前草稿或原生已验证选区取得最多 **1024 scalar** 的源文。选区和草稿
   同时存在时拒绝，不猜测来源。无选区时必须已有草稿；可先“采用首选词”把拼音转成正文。
2. 生成 ticket 固定 editor/scope、document revision、原选区、原草稿及有界全文证据。
   原生 provider 入口只接受 `claim_ai` 帧，不接受 UI 自传源文/提示词；claim 一次性。
3. 复用既有 LLM provider 解析和 TextPolisher，四种固定操作提示词；不附加全文、应用信息、
   光标上下文、联系人、词库、ASR 热词或聊天历史。最多 2 个在途工作，凭据解析 2 秒、生成
   20 秒硬超时，失败/取消只保留原文。这里没有新增 provider、ASR 或编辑器调用。
4. `publish_ai` 仅发布最多 **2048 scalar** 的预览。生成权限不能调用宿主写入；必须另一次
   `apply_ai(ticket, insert|replace)`。票据含生成时间共 60 秒有效，两端也会到时清除预览。
5. 有选区：**插入**通过一个 Suggestion 事务将该选区写为“原选区 + 结果”，逻辑上保留原文，
   在选区末尾追加结果；**替换选区**只写结果。都核对原选区精确内容，光标落在结果末尾。
   没有选区时：仅支持 **插入**，确认/消费原草稿，通过普通候选 Commit 写入结果；没有宿主
   替换目标，所以“替换选区”不可用，不把两个按钮伪装为相同操作。草稿 Commit 保留既有
   立即撤销/恢复草稿；选区 Suggestion 不提供新增的专用撤销凭据，不宣称普通退格会还原选区。
6. 沿用 sole arbiter 的 `prepare → take/claim → native execute → ack`，一次性消费写入授权。
   stale/ABA、切框、取消、新输入、密码、Unknown 和失去所有权均不补偿、不重试、不走 legacy。
   失败或晚到的 provider 结果不恢复旧票据。本文不把取消等同于已经撤回发往 provider 的请求；
   已发出的工作最多运行到超时，结果不得再写入。

Android 继续使用现有 `ImeLearningPolicy` 的密码/无个性化学习字段准入门禁。
鸿蒙除密码/未知字段外，新增 `getSecurityMode()` 检查：BASIC（系统禁止网络）或查询失败
一律保守拒绝实验 owner，FULL 才准入；订阅 `securityModeChange` 立即撤销旧 owner/清除
展示，解绑监听随扩展销毁。BASIC 是系统基础访问模式，不宣称它能识别所有第三方应用的
无痕语义；未向系统提供任何隐私信号的字段无法由 IME 凭空推断为私密。
鸿蒙 Web IPC 的同步/异步入口均拒绝 `ime_ai`，不暴露生成路由给 Web 面板。

### 2. 统一主动推荐策略，而非再复制一份历史

- 同时显式开启 `clipboard` 与 `clipboard_auto` 才主动推荐；默认均不变。
  自动推荐优先占用空草稿时的建议槽，开启时取代原先的 next-word 空闲预测；普通输入候选
  不受影响。关闭新开关立即恢复原策略（按双端既有配置 handoff/重新聚焦规则生效）。
- Android 从 `OpenLessClipboardHistory`、鸿蒙从 `ClipboardHistory` 读取最多 20 条带年龄/
  置顶信息的本机历史，在 Core 与最多 20 条 actor 会话历史合并；不将旧历史重新写入 actor、
  不刷新旧条目的过期时间，不改变原持久历史文件或常用语库。
- 持久来源先排除无效/未来时间。非置顶 1 小时过期，置顶优先，同档按新鲜度，精确文本去重。
  所有来源统一经过 actor Clipboard 的保守准入（因此纯数字、验证码/凭据样式等不会自动
  推荐），最多 2048 scalar/条，最多 4 个 chips。现有显式粘贴的验证码建议仍是另一入口，
  不把本批描述成接入系统短信 API。
- 一次性 offer 继续有 120 秒单调时钟 TTL，显式点击才写入。每个 actor 用有界、内存内
  SHA-256 集合记录已展示内容，最多 64 个；同内容在本会话不再反复推荐，预算用尽停止
  自动推荐，不清空集合以循环轰炸；手动历史入口不受此预算影响。
- 读取本机历史前先核验原生字段；Core 再检查正常字段、精确 scope/selection 与显式开关。
  密码/无个性化学习字段、鸿蒙 BASIC/未知安全模式不加载新推荐来源、不显示新建议。
  自动推荐绝不调用 Android primaryClip 或鸿蒙系统 pasteboard；原有用户点击的读取入口
  保持显式行为，不新增权限、后台监听、云同步或上传。

### 3. LAN 尚未交付：手动首次信任的认证缺口

**本批未加入 LAN 连接 UI、虚假配对状态或未接通的采音按钮。网页版自签证书和服务端协议
保持原样。** 当前 `remote_input_service.rs` 的认证是在 TLS 建连后提交六位配对码；它没有
提供以配对码认证服务端的 PAKE/挑战证明。

- 扫码若从可信电脑屏幕取得完整证书指纹，可在发送任何 PIN/音频前严格 Pinning，并免装
  系统证书；证书变化必须拒绝，不能自动降级。这条路径可行，但本批没有声称已实现它。
- 首次手动只填 IP + 配对码，且既不装证书也不确认指纹，客户端无法鉴别自签证书来自电脑
  还是中间人。“先信任该证书，再发送 PIN；认证成功后保存指纹”会先泄露 PIN，不能算安全
  配对。允许所有证书/关闭 hostname 校验并不能解决该身份缺口。
- 若要在**不降低首次服务端认证保证**的前提下保持手动两字段直连，需要允许扩展
  **电脑端认证握手**（例如有防离线猜测设计的 PAKE，再绑定 TLS 身份），或改变交互为
  **首次带外核对完整指纹**。后者不再是只填 IP + 配对码；前者可以保留网页版的自签证书，
  但需要改动电脑接入端，不宜未经确认突破“严格仅 Android + 鸿蒙”的范围。这里并非说用户
  禁止一切协议扩展，而是本批尚未实现/验证所需的兼容认证扩展。

此项阻塞不能以 TOFU 冒充证书 Pinning，也不能把已存在的桌面服务端测试当作手机采音闭环。

### B 批验证

日志目录 `/data-win/openless-cache/agent/scratch/ime20b-validation/`。复现命令沿用上文，
`rustfmt --check` 范围为本批新增/修改 Rust 文件（包括 Core、Android Rust、鸿蒙 Rust）。

新增 Core 测试覆盖四操作固定 provider、无隐藏上下文/偏好修改、只生成不写入、preview
之前禁止 apply、重复 claim/apply、选区 Unicode 插入/替换、草稿替换拒绝、默认关闭、
取消/失败/ABA/私密/编辑后晚到结果拒绝，以及历史合并、默认关闭、TTL、置顶、去重、凭据
排除和不重复推荐。双端真实 JNI / C ABI 运行生产协调器，分别回放四操作与选区写入、草稿
Undo、持久历史自动建议和显式单次点击；provider 和编辑器为可控 fixture，不冒充联网真机。
Android 另以真实 Editable/InputConnection 回放选区 Suggestion grant，并检查原生 UI 的
生成确认、预览完整滚动、插入/替换分别启用、默认开关和跨 owner 重新绑定。

### B 批最终结果

| 检查 | 结果 / 日志 |
| --- | --- |
| Core 全量 | **2334 通过、0 失败、12 忽略，31 套**；`core-final.log`；新增 6 项测试方法，其中包含多操作/故障场景 |
| Android Rust / cdylib | **142 通过、0 失败**，动态库构建通过；`android-rust.log` / `android-build.log` |
| 鸿蒙 Rust / cdylib | **9 通过、0 失败**，动态库构建通过；`harmony-rust.log` / `harmony-build.log` |
| 真实 JNI + Kotlin 协调器 | **48/48 连续两轮通过**；`live.log` / `live-confirm.log`，新增 3 项测试方法回放四操作、选区与自动历史 |
| 真实 C ABI + TS 协调器 | **完整矩阵连续两轮通过**；相同两份日志，新增四操作、选区插入/替换、草稿 Undo、取消/晚到结果、Unknown 不重试及自动历史场景；既有语音矩阵一并执行 |
| 生产鸿蒙 InputClient 端口 | **3/3 通过**；`live.log` / `live-confirm.log` |
| Android Gradle / Robolectric | **522 项：474 通过、48 JNI 专用 skip、0 失败**；`gradle-shipping.log`。48 项由上述真实 JNI 两轮补齐；新增 UI 和实际 InputConnection 检查均执行，不跳过 |
| 鸿蒙 API 23 SDK 编译 | **通过**；`arkts-final.log`，compatible SDK `6.1.0(23)`、compile SDK `26.0.1`；保留既有 deprecated/syscap 告警 |
| actor/backend/N-API 既有合同 | **通过**；`adapters.log`，含 Kotlin 13 项、20 项共享故障矩阵及 C++ N-API 合同 |
| 新增接线/隐私合同 | **3/3 通过**，和既有语音接线合同合计 6 项；`wiring.log` / `live.log` |
| 最终源码一致性 | **通过**；`source-integrity.log`，4 个 Android Kotlin、5 个鸿蒙 `.ets/.ts` 文件与实际编译 staging 逐字节一致；`native-libraries.sha256` 固定真实 ABI 使用的两份库 |
| rustfmt / diff | **通过**；13 个新增/修改 Rust 文件使用 `rustfmt --edition 2021 --config skip_children=true --check`；`rustfmt-final.log` 及 `git diff --check` |

保留首轮失败记录：`core.log` 的 1 项失败源于新测试错误地把既有 Suggestion 事务当成提供
专用 Undo。修正测试为核验选区原文保留/替换、Applied ack 及写入授权不可重放，明确了本文
上述选区契约；没有给生产链路加入绕过事务的补偿写入。草稿 Commit 的 Undo 仍由真实 JNI /
C ABI 检查。完整 Core 随后全部重跑通过。`lib.rs` 新增模块声明后同时按默认 rustfmt 整理了
该文件原有模块/导入排序，以满足全部改动文件的格式检查；没有借此修改其他模块实现。

断连期间 harness 生成的 `9af7e2f3 [pi] Work in progress` 检查点保留，后续提交记录最终
布局、历史年龄策略、契约修正及验证结果，不覆盖或丢弃已有进度。

**没有 Android/鸿蒙实体设备、真实联网云 provider 或 LAN 真机验收通过结论；LAN 本批
未交付，第二十批-B 的三项请求未全部完成。** 需要用户确认是否允许仅为原生连接扩展电脑端
兼容认证握手，或是否接受手动首次核对指纹；不能把现有桌面服务端或 host fixture 结果替代
移动端扫码、证书 Pinning、采音、断线/解绑撤权的端到端验收。

## C 批进度：五笔 86/98（尚非收官）

基线 `fb761432`，沿用 `feat/ime-tx-foundation` / PR #1544，仅向 `fork` 推送。
**本次只交付五笔部分，不把系统短信、联系人或 LAN 记为完成。** 用户已经明确允许为
原生连接扩展电脑端兼容认证握手，因此 B 批末尾的“等待确认范围”已不再是当前阻塞理由；
这些能力仍需要实际实现和验证，不能以已获授权替代交付。

### 五笔实现与边界

- 资源位于 `openless-all/app/mobile-ime/wubi/`。86 版来自 `rime/rime-wubi`
  `152a0d3f3efe40cae216d1e3b338242446848d07`（LGPL-3.0）；98 版来自
  `lotem/rime-wubi98` `0bc5b2b296f536d38ffe38381d37e5011da55e59`，词典头明确
  GPLv3，保留来源声明。两份词典原样收录，随移动资源打包 AUTHORS、许可证和来源 README。
- 新增私有 `openless_wubi86` / `openless_wubi98` schema，复用 Rime `select_schema` 与
  `table_translator`。仅在实验 decoder 创建五笔会话时懒部署，不添加至旧路径默认方案列表。
  Android 与鸿蒙原生设置均可选择，全拼默认值及 actor 灰度默认关闭保持不变。
- Core 接受 `scheme=wubi86|wubi98`。1–4 个小写字母作为不透明表码，不转换为拼音，
  不做模糊音、首字母展开或 T9 展开；同时保存的 T9 偏好不会把五笔键盘切成数字九键。
  其他输入保留 raw-first，不伪造汉字候选，不自动吞掉第五码。
- Rime 候选附带平行的 `comments` 展示字段；两端按当前原码/候选正文匹配编码提示。
  提示只进入 UI label，不拼入 Core 候选正文、grant 或宿主文本。完整匹配没有补码提示时
  显示当前原码。两端按现有协调器选择原始候选 ID，而不是用展示字符串上屏。
- 禁止用户词典、造词、历史编码和句子拼装；四码只预览，不自动上屏。只有显式候选选择
  或原有空格确认才走 `prepare → take/claim → native execute → ack`。重复 claim、旧 revision、
  Unknown 不重试和 Commit Undo 沿用原事务路径。Rime 预览自身与宿主写入是两层独立协议。
- `build-mobile-rime.py` 将资源及许可证加入 Android/鸿蒙 manifest，旧的 Android Rime
  stage cache 缺少五笔资源时不再复用。已选用旧公共 Ice snapshot 时，两端仅补入本包
  私有五笔资源，不改公共拼音词典；补入失败不阻断原有拼音初始化，五笔 decoder 安全返回空结果。

### 仍未交付的系统 API / LAN

- 没有新增 `SmsRetriever` / User Consent 注册或短信权限，也没有将剪贴板正则识别冒充系统
  短信通道。Android 系统 consent 生命周期与 owner 绑定、鸿蒙对应能力/权限及安全降级仍待实现。
- 没有新增 `ContactsContract` / `@ohos.contact` 读取、授权 UI 或独立联系人来源组。没有
  读取联系人，更没有把联系人上传到云 ASR 热词。显式授权、最小姓名 projection、独立持久化、
  整组删除及撤权后的异步结果隔离仍待实现。
- 没有改动网页版自签证书，也没有添加“全信任证书后发送 PIN”的降级。原生扫码指纹 Pinning、
  手动配对码双向认证握手、TLS 身份绑定、在线猜测限流、双端原生采音发送及解绑撤销均未交付。
  不能把服务端既有 LAN 单测或原有手机录音路径称为远程麦克风闭环。

### C 批验证

日志目录 `/data-win/openless-cache/agent/scratch/ime20c-validation/`。
没有覆写外层的 `CARGO_TARGET_DIR`；仍使用 SSD 临时 target 与既有 sccache。
没有修改 iOS、`PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，没有新增
`AttributeModifier` 动画调用。所有结论仅覆盖本次五笔实现，不为尚未实现的系统 API / LAN 背书。

| 检查 | 结果 / 日志 |
| --- | --- |
| Core 全量 | **2335 通过、0 失败、12 忽略，31 套**；`core-final.log`，新增五笔不透明查询/T9 隔离/零预览写入/显式事务 grant 测试 |
| Android Rust / cdylib | **142 通过、0 失败**；`android-rust-final.log` / `android-build-final.log` |
| 鸿蒙 Rust / cdylib | **9 通过、0 失败**；`harmony-final.log` / `harmony-build-final.log` |
| 真实 Rime + Core C ABI | **通过**；`wubi-core-final.log`，两套 schema 各回放一级简码、四码、词组、补码提示和 86/98 差异字；旧 revision 拒绝、Rime pending/ack、真实 Core take/claim 一次性及 Applied ack |
| 真实 JNI + Kotlin 协调器 | **49/49 连续两轮通过**；`live-final.log` / `live-verified.log`，新增两种五笔方案的零预览写入、显式提交/ack、Undo、Unknown 不重试；decoder/编辑器为明确 fixture，非真机 |
| 真实 C ABI + TS 协调器 | **完整矩阵连续两轮通过**；`live-final.log` / `live-verified.log`，新增两种五笔方案的不透明查询、零预览写入、显式提交/ack 与 Undo；既有 AI/语音/事务故障矩阵仍执行 |
| Android Gradle / Robolectric | **524 项：475 通过、49 JNI 专用 skip、0 失败**；`gradle-complete.log` / `gradle-verified.log`，新增 86/98 原生 Spinner 切换/持久化及旧路径灰度隔离检查；49 项由真实 JNI 单独补齐，不把 skip 计为通过 |
| 鸿蒙 API 23 SDK | **通过**；`arkts-final.log`，compatible SDK `6.1.0(23)`、compile SDK `26.0.1`；保留既有 deprecated/syscap 告警 |
| 移动 Rime 原生编译 | **通过**；`android-rime.log`（NDK x86_64 JNI shared library）、`harmony-rime.log`（OHOS arm64 engine static library，不冒充设备运行） |
| 正式资源生成 | **通过**；`android-data.log` / `harmony-data.log`，两端 manifest 包含原样词典、私有 schema、许可证；逐字节比对通过 |
| actor/backend/N-API 既有合同 | **通过**；`adapters.log`，含 Kotlin 13 项、20 项共享故障矩阵及 C++ N-API 合同 |
| rustfmt / diff | **通过**；3 个修改 Rust 文件的 `rustfmt --edition 2021 --config skip_children=true --check`，及 `git diff --check` |

真实五笔复现：先用本分支 `rime_engine.cpp` 构建 host shared library，使用包含本包五笔资源的
Rime 数据目录，并将 `IME_HARMONY_LIVE_LIBRARY` 指向本分支构建的固定 Core C ABI 动态库；
设置 `IME_PRO_RIME_LIBRARY`、`IME_PRO_RIME_DATA`、`IME_PRO_RIME_USER`（必须是新的可丢弃目录），
运行 `python3 scripts/test-ime-wubi-real-rime.py`。通用 Rust、JNI、C ABI、Gradle 与 SDK
复现命令沿用前文。本次固定动态库散列在 `native-libraries.sha256`，资源散列在
`wubi-resources.sha256`，5 个 Android 生产源码与 4 个修改 ArkTS 源码逐字节比对分别见
`android-source-integrity.log` / `harmony-source-integrity.log`。

保留首次测试失败，不改生产代码绕过：`wubi.log` 的测试错误地假设 `gggg` 是“一”（实际为“王”）；
`wubi-final.log` 错误地把初始化既有拼音 profile 创建的 `pinyin_simp.userdb` 当成五笔学习数据库；
修正为核验不创建 `wubi*.userdb`。`wubi-core.log` 首次把全部 64 项 Rime 候选直接传给 Core，
超过既有 16 项每 query 上限；改为与生产 decoder 相同的前 16 项。`wubi-core-final.log` 全部通过。
`gradle.log` 首次 JAVA_HOME 指到缓存解包外层目录，改用已安装 JDK 21 后完整重跑。
`live-confirm.log` 的新五笔 Undo 测试误把队列中旧的同原码预览当成恢复完成，曾在编辑器仍为“你”
时断言为空；改为清理旧测试帧，并同时等待原码恢复、第二次编辑器写入与实际文本清空，不改生产
协调器或延长 timeout。同轮另有四个既有 render/studio timeout，保留日志；`live-final.log` /
`live-verified.log` 相同固定动态库完整重跑连续两轮均为 49/49 且 C ABI 全矩阵通过，不据此宣称
已定位修复全部偶发 timeout。正式生成资源也再次通过 `wubi-generated.log` 的真实 Rime + Core 回放。

**没有 Android/鸿蒙实体设备五笔体验通过结论；更没有短信、联系人或 LAN 的实现/验收通过结论。
第二十批-C 尚未收官，不应据此合并为“全部能力完成”。**

## D 批进度：系统短信与联系人（LAN 尚未交付）

基线 `2f6ee77d`，同一分支 / PR #1544，仅向 `fork` 推送。本节取代上文历史批次关于系统
API“未实现”的当前状态；**不把本批写成三项全部完成或第二十批收官**。

### Android 系统短信 User Consent

- 新增 Google `play-services-auth-api-phone:18.2.0`，用户在实验键盘空草稿时点击“系统验证码”
  才打开未导出的原生 `ImeSmsConsentActivity`，调用 `SmsRetriever.getClient(...).startSmsUserConsent(null)`。
  不申请 `READ_SMS` / `RECEIVE_SMS`，不读收件箱、不监听通知、不读取系统剪贴板。
- 动态 receiver 使用 `SmsRetriever.SEND_PERMISSION` 限定 GMS 发送者，并使用平台要求的
  exported 接收标记；收到受保护广播后只接受系统 consent Intent，逐条系统授权成功后才读取正文。
  首次有效 consent 取出后立即解绑 receiver；离开等待页会取消本次等待，销毁时清理 receiver/timer。
  最多等待 5 分钟，迟到、重复、未发起 consent 或销毁后的 Activity result 不发布验证码。
- 正文不落盘、不写历史、不传 provider。仅提取包含验证码关键词、唯一的 **4–8 位数字码**；
  多码、无关键词、长号码、其他格式或超过 4096 字符一律丢弃。Google Play 服务不可用、系统
  consent 失败或用户拒绝时明确降级为手动输入，不扩大短信权限。
- 提取码仅在进程内保存，120 秒消费有效期、到时清理任务、一次性取出后清除。用户返回键盘后
  **还须再次点击“系统验证码”**，才将这次已授权的码交给现有 `offer_suggestions`。不把旧 editor
  的异步回调自动投递给新 editor；跨聚焦使用必须是用户在当前正常字段再次显式选择。
- Core 仍核验普通字段、空草稿、当前 scope/revision；芯片另受既有 120 秒 offer TTL 约束，
  只有显式点击才通过一次性 Suggestion take/claim/ack 写入。首次点击开始监听、再次点击生成
  芯片、选择芯片才写入，三者不是同一授权。密码、未知、无法验证或当前旧路径的字段不启用
  该实验链路；**不声称所有数字型验证码编辑框都已支持**。
- `ImeSmsConsentActivity` / `ImeContactsActivity` 均未导出且为 singleTask；启动 Intent 中的
  任意短信正文不被采信。GMS 的短信格式、发件人和设备服务限制仍适用，未做实体设备短信验收。

### 鸿蒙短信：实际系统能力与权限边界

API 23 普通签名不具备通用短信读取通道。当前 SDK `PermissionDefinitions.json` 中
`ohos.permission.RECEIVE_SMS` / `READ_MESSAGES` 的 `availableType=SYSTEM`，不能为了功能
通过而声明系统专属权限或假设普通用户授权即可获得。`HarmonySystemCode.ets` 实际调用
`sms.hasSmsCapability()` 与 `checkAccessTokenSync(..., RECEIVE_SMS)`，无能力、无权限或查询失败
均给出可读的降级提示；本普通应用没有短信提取回调，即使特殊环境意外授予权限也不臆造协议。

键盘原生设置提供“系统短信验证码：能力 / 权限检查”。没有新增受限短信权限、全量短信库读取、
通知监听或剪贴板自动读取；原有 PasteButton 仍是另一条显式用户操作，不冒充系统短信通道。
因此本批鸿蒙结论是**规范权限门禁与安全降级**，不是“已成功读取真实系统短信”。

### 双端联系人：独立本机来源组

- 原生管理入口每次导入都先显示说明并要求确认，再请求系统 `READ_CONTACTS`。Android 通过
  `ContactsContract.Contacts.CONTENT_URI`，projection **仅 `DISPLAY_NAME_PRIMARY`**；鸿蒙通过
  `@ohos.contact.queryContacts(context, undefined, {attributes:[ATTR_NAME]})`，只消费 `name.fullName`。
  鸿蒙 API 必带的 id/key 元数据不访问、不保存。两端均不消费号码、邮箱、头像、备注或拼音字段。
- 最多处理前 2048 项、保留 256 个去重姓名；每名最多 64 Unicode scalar，排除控制字符和
  非法 surrogate。鸿蒙 queryContacts 本身返回系统数组，不把消费端截断说成系统分页查询。
- 独立来源标识 `contacts_local_v1`，文件 `ime-contact-names-v1.json`。Android 位于
  `noBackupFilesDir`，鸿蒙位于应用沙箱 filesDir；不是 snippets、学习库、公共 Rime userdb 或
  ASR 热词。原生临时文件/atomic rename 保存，整组替换；“删除整组”同时删除临时残留。
- Android 导入 token + 同步写入门禁、鸿蒙页面 epoch + alive 门禁会拒绝取消、删除、销毁后
  晚到的导入结果；两端在系统查询返回后、保存前/后重新核验权限。拒绝授权不覆盖旧来源组，
  撤权后旧组不参与候选；用户可以无须重新授权就删除本机组。
- 实验 decoder 在真实 Rime 结果后补充姓名前缀候选；原始码或 decoder 的前 8 项正文作为
  前缀，最多补 8 名、合计不超过 16 项，不扫描中间子串、空草稿不主动显示联系人、不做云转换。
  当前用于实验中文 decoder；不声称已扩展旧路径或全部英文键盘召回。
- 每个实验 owner 捕获联系人来源/权限 lease，原生编辑端口在 capture、claim 和实际写入前
  都复核。观察到来源代次变化或撤权后 lease **永久失效**，重新授权/ABA 不能复活旧 owner；
  render 同样清除旧展示并要求重新聚焦。导入或整组删除不会补偿、重试旧写入。
- 为防止联系人复制到不能随来源组删除的学习库，**组非空时整个实验 owner 的学习权限关闭**，
  不改用户保存的学习开关；删除后重新聚焦恢复原偏好。原生管理页明确说明这一取舍。候选仍走
  原事务提交、Applied ack 与 Commit Undo，不旁路编辑器授权。
- 没有联系人 observer、后台自动更新、Web 管理入口、配置云同步或云 ASR 热词上传。删除不会
  撤回用户已经显式写进其他应用的文本，也不删除用户自行复制到其他来源的内容。

### LAN 欠项与验收边界

**本批没有实现 LAN 原生握手、扫码 Pinning、双端远程采音发送或解绑撤销。** 没有改动网页自签
证书、桌面协议或 iOS，没有新增允许所有证书后发送 PIN 的假配对入口。用户已允许兼容扩展
电脑认证端，不再将“需要范围确认”当作阻塞理由；PAKE/双向证明、TLS 身份绑定、限流、native
采音发送及撤销生命周期仍是实质欠项。系统 API 的完成/降级不代替 LAN 交付。

### D 批验证记录

日志目录 `/data-win/openless-cache/agent/scratch/ime20d-validation/`。完整复现命令沿用 A/C 批；
Android 首次需解析上述 GMS Maven 依赖，之后全量 `:app:testDebugUnitTest --offline` 可复现。
新增 `scripts/ime-system-data-wiring-contract.test.mjs` 与
`openless-all/harmony/scripts/test-ime-system-data.cjs` 已接入 `scripts/test-ime-live-integration.sh`。
后者执行生产联系人存储/查询/lease 适配器，SDK 端口是显式 fixture，不伪称真机。

保留首轮失败：`gradle-tests.log` 的测试错误地引用了未依赖的 `ApplicationProvider`，改用
Robolectric `RuntimeEnvironment`；`gradle-final.log` 测试直接访问 protected Activity result，
改为测试反射回放，不放宽生产 API。`arkts.log` 首次未声明新 ability 的必需启动窗字段；
`arkts-shipping.log` 的 catch 原样 throw 不符合 ArkTS limited-throw，改为固定无姓名的 Error。
`live.log` 51 项中既有 Unicode Undo 测试一次 render timeout，未更改或 skip 该测试、未延长
其 timeout；后续复核结果另列，不据重跑通过宣称已定位修复此偶发问题。

共享 sccache 的请求曾无进展（`core-cache-stall.log`），另一个工作目录也在使用该实例。
没有重启/停止共享 daemon；仅为本次构建使用 `SCCACHE_SERVER_PORT=4227` 的独立实例，继续
复用原 `SCCACHE_DIR`。**从未覆写 `CARGO_TARGET_DIR`，未禁用 sccache。**

最终检查结果如下（不作为实体设备、真实短信或 LAN 验收结论）：

| 检查 | 结果 / 日志 |
| --- | --- |
| Core 全量 | **2335 通过、0 失败、12 忽略，31 套**；`core-final.log`，本批没有修改 Core/Rust 生产接口 |
| Android Rust / cdylib | **142 通过、0 失败**，构建通过；`android-rust-final.log` / `android-build-final.log` |
| 鸿蒙 Rust / cdylib | **9 通过、0 失败**，构建通过；`harmony-final.log` / `harmony-build-final.log` |
| 真实 JNI + Kotlin | **51/51 连续两轮通过**；`live-final.log` / `live-verified.log`，新增联系人候选显式提交/ack/Undo（学习关闭）及验证码一次性芯片/旧草稿拒绝；OS/provider 是明确 fixture |
| 真实 C ABI + TS | **完整矩阵连续两轮通过**；同上两份日志，新增联系人候选事务回放，既有 AI/语音/五笔/故障矩阵仍执行 |
| 生产鸿蒙联系人适配器 | **通过**；同上两份日志及 `system-data-final.log`，姓名属性 projection、授权前拒绝、查询后撤权、原子来源组、短写保留旧组/清理临时文件、保存中撤权、整组删除、lease ABA 永久拒绝、Unicode/召回预算、号码不落盘、短信安全降级 |
| Android Gradle / Robolectric | **530 项：479 通过、51 JNI 专用 skip、0 失败**；`gradle-verified.log`，新增四项系统资料测试：真实 ContentResolver 姓名 projection/独立组/撤权、召回与 Unicode 边界、Activity 结果生命周期与伪造启动正文拒绝、码 TTL/重复/歧义；51 项由真实 JNI 两轮补齐 |
| 鸿蒙 API 23 SDK | **通过**；`arkts-verified.log`，compatible `6.1.0(23)`、compile `26.0.1`；保留既有 deprecated/syscap 告警 |
| 接线/隐私合同 | **9/9 通过**；`live-final.log` / `live-verified.log`，含新增三项系统资料合同及原六项语音/AI 合同 |
| actor/backend/N-API | **通过**；`adapters.log`，含 Kotlin 13 项、20 项共享故障矩阵、C++ N-API 合同 |
| 源码与动态库一致性 | **通过**；`source-integrity.log` 校验 19 个生产/资源/manifest 文件与真实 Gradle/SDK staging 逐字节一致，`native-libraries.sha256` 固定真实 ABI 两份动态库 |
| rustfmt / diff | **通过**；`rustfmt-final.log` 检查前批三份 Rust 契约文件（本批 Rust 无 diff），`git diff --check` |

**D 批仍没有 LAN 原生远程麦克风交付，三项请求未全部完成。没有 Android/鸿蒙实体设备的
系统短信、联系人权限焦点往返或 LAN 端到端验收通过结论。**

## 第二十批-E：原生 LAN 远程麦克风

基线 `bcd4d47a`，继续同一分支及 PR #1544，仅推送 `fork`。本批只做 Android/鸿蒙手机到
电脑的远程采音；不增加 iOS 客户端，不改变旧 IME 主路径、默认关闭的实验开关或桌面
`remoteInputEnabled` 默认值。不改 `PanelLayout.ets`、`KeyHoldGesture.ets`、
`SymbolGesture.ets`，不引入 AttributeModifier 动画调用。

### 入口、使用和生命周期

- 电脑开启原有 LAN 远程输入后，每个地址新增独立的“Android / 鸿蒙 · 原生远程麦克风配对”
  二维码。原浏览器链接、安装证书按钮和网页 `/ws` 保留原样；二维码由本机生成，不请求外部
  二维码服务。Windows/macOS、Linux 及兼容 Tauri 宿主接入同一原生 axum 适配器。
- Android standalone 原生宿主：键盘设置的实验区 → 手机说话、电脑上屏。旧 Tauri scaffolding
  未分发此页面时只提示使用原生宿主，不静态引用新 Activity/扫码依赖，不破坏旧 IME 构建。
  使用 Google 系统原生 Code Scanner
  （不具备该服务时明确提示并保留手动认证），不加载采音网页。鸿蒙：实验键盘的原生系统
  资料页 → 手机说话、电脑上屏，使用 ScanKit 和 AudioKit；页面、授权和采音全为原生 API。
  麦克风 `usedScene` 明确包含该页面所属的 `ImeSystemDataAbility`，仅 `inuse`，不扩展后台录音。
- 手动只填 IP 和六位配对码，缺省端口 **8443**；自定义电脑端口时填 `IP:端口`。
  扫码携带 `endpoint`（`ip:port`）、`pair_code`、`cert_sha256`。二维码和配对码属于秘密，
  不应分享或写日志。扫码指纹验证失败不自动降级，只有用户明确切换“手动模式”才移除指纹。
- 状态为 `WAIT_PEER → BOUND → CONNECTED`；`BOUND` 必须已完成双向认证，输入地址不算绑定。
  网络失败进入 `DISCONNECTED`，前台五秒心跳/重连；重连**不重启录音**，需重新点击开始。
  `UNBOUND` 清除连接和内存配对码并拒绝旧生产者 epoch，不允许凭旧会话直接恢复。
- 这是**显式前台采音**：先经系统麦克风授权，再请求电脑开始会话；仅发送 16kHz、单声道、
  S16LE PCM。不调用手机 ASR、AI、润色、草稿写入或本机编辑器。电脑沿原有 external-audio
  seam 完成一次识别、润色和插入；应先在电脑聚焦目标编辑器再开始说话。
- 仅显式“说完了”可以 finalize。解绑、离开页面、异常 PCM/队列溢出或连接关闭取消未完成
  会话，不把断线当作再次润色/提交。双端先撤销 OS 录音生产权，再释放麦克风；原生撤销信号
  独立于普通命令队列，可中断正在等待的网络/停止响应。服务端停止 future 与接收并行，解绑
  不被云 ASR/润色的慢 finalization 阻塞。断网时手机立即停止；桌面收到解绑/关闭即取消，
  收不到关闭的网络分区由 15 秒接收超时取消，不允许重连后续传旧录音。
- 不持久化手机配对码，不签发可复用 bearer/recovery token。授权属于已确认的 TLS 连接；
  解绑撤销 Core connection、取消 session、清空手机内存凭据，旧 epoch/UUID 不能继续发帧。
  离开页面后需重新配对；重新手工输入电脑当前配对码属于新的显式配对。电脑重新生成配对码
  仍通过原有停服/取消全部会话机制撤销已有连接。

### 原生协议与首次信任

新增独立 `wss://IP:port/native/v1`，浏览器 `/ws` 与既有自签 CA/叶证书生成、存储、轮换、
证书下载内容完全不改。原生只使用受限 binary 消息，拒绝 raw PIN hello 和版本降级：

1. 手机为 SPAKE2 A、电脑为 B（RustCrypto `spake2` / Ed25519Group），身份字符串包含 v1
   和双方角色。每次连接使用新随机数，只允许一次握手。电脑在曲线运算前通过 Core 独立预算
   预留尝试：每 IP 每分钟 5 次、全局每分钟 20 次，至多保存 20 条；成功的旧版 PIN 登录也
   不能重置该 PAKE 预算。错误码不携带秘密。
2. 双方交换 33-byte SPAKE2 消息，电脑先发方向化 HMAC-SHA256 密钥确认，手机核验后再发
   手机方向确认。HMAC 密钥是 PAKE 派生密钥，**不是六位码**；被动录制握手不能离线猜码。
   密钥确认绑定同一 TLS 连接的 32-byte exporter，label 为
   `EXPORTER-OpenLess-native-microphone-v1`；终止两条不同 TLS 再转发 PAKE 的局域网
   中间人不能通过确认，方向分离拒绝 reflection。未完成确认不创建 Core connection、不采音。
3. 扫码 `cert_sha256` 是电脑既有安装级 CA 的 DER SHA-256，和已有状态指纹一致，不是证书
   profile 名称或短期叶证书。原 TLS 不发送 CA 链，因此客户端先限长获取公开 `/cert.cer`，
   **直接比较二维码中的完整指纹**，再把匹配的 CA 仅作为该连接的内存 trust anchor，验证
   实际 TLS 叶证书的链、IP 和有效期；不安装系统证书。CA 引导禁用代理/重定向且最多 64KiB，
   未通过 hash 的引导响应不产生信任；扫码还必须通过同样的 PAKE 双向认证。
4. 手动没有预置 CA，TLS 仅是引导通道（仍核验 TLS 握手签名）；**PAKE + exporter 双向
   确认前绝不称其为已认证、绝不发送麦克风**。因此不需要用户装证书，也不使用 TOFU 或
   “先发明文配对码、收到 ok 就信任”的替代实现。
5. 认证后 `start` 返回电脑分配的 session UUID。音频复用 Core `OL20` codec：magic、
   16-byte UUID、big-endian u64 sequence、PCM；sequence 从 0 严格递增，最大 PCM 帧
   64KiB。Core 校验 UUID、顺序、PCM 对齐及所属 connection；失败关闭连接并取消录音。
   重连新建认证和 UUID，不重放旧音频。控制消息限 1KiB，双方 WS message/frame 均限
   65564 bytes，不先接收任意大帧再检查内容；二维码指纹字段存在但为数组/null/非字符串时
   直接拒绝，不能把坏字段静默转换成手动认证。

### E 批验证与可复现入口

日志目录 `/data-win/openless-cache/agent/scratch/ime20e-validation/`。沿用外层设置的
`CARGO_TARGET_DIR` 与 sccache，**没有覆写 target 目录、没有禁用缓存**。原生回放是 host
动态库 + 真实 loopback TLS + 生产 Core/共享桌面 WS 适配器；OS 麦克风、桌面 ASR/编辑器是
明确 fixture，不冒充实体手机、跨机 LAN 或真实桌面自动输入验收。

```bash
cd openless-all/app
cargo test -p openless-core --locked -j 2
cargo test -p openless-harmony-host --locked -j 2
cargo build -p openless-harmony-host --locked -j 2
cargo check -p openless-linux-host --no-default-features --locked -j 2
cd ../android/rust
cargo test --locked -j 2
cargo build --locked -j 2
# 设置和此前真实 JNI/C ABI 回放相同的 KOTLIN_LIB_DIR/JSON_JAR/JUNIT_JAR/HAMCREST_JAR/TSC，
# 并将 IME_LIVE_JNI_LIBRARY、IME_HARMONY_LIVE_LIBRARY 指向本轮 host cdylib：
cd ../../..
bash scripts/test-ime-live-integration.sh
# 也可单独执行新增真实远程采音回放：
bash scripts/test-remote-microphone-native.sh
# Android：JDK21、ANDROID_HOME 指向现有 SDK，首轮解析新增系统扫码依赖后可 offline：
cd openless-all/android
./gradlew :app:testDebugUnitTest --offline
# 鸿蒙：生产 .ets/pages/profile 同步 SDK staging 后执行：
cd /data-win/openless-cache/agent/scratch/ime11-harmony-sdk
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug default@CompileArkTS --no-daemon
```

新增 `native_microphone_contract` 覆盖 PAKE 错码、TLS exporter 中间人、方向反射、畸形握手、
独立限流、真实 TLS 手动认证/二维码 Pinning、错误指纹拒绝、UUID/sequence PCM、实际断链后
保留配对并重新认证、重连不自动录音且换 UUID/归零 sequence、显式停止、
活跃解绑、旧 epoch 拒绝，以及**电脑 finalization 永久阻塞时仍可解绑取消**。真实 JNI 和 C ABI
分别发送手动/扫码两种会话，服务端断言共 8 帧、2 次正常 stop、2 次活跃取消和 0 遗留连接。
新增 Android 原生页面测试核验默认不配对/不录音、手动参数、后台解绑清码和录音权限门禁；
鸿蒙运行生产 ArkTS 控制器（显式 SDK port fixture），核验 PCM/epoch、权限拒绝、异常释放、
断线重连不重启录音、解绑后旧回调拒绝和心跳清理。

最终检查结果（不把 skip、源码检查或 host 回放记作实体设备验收）：

| 检查 | 结果 / 日志 |
| --- | --- |
| Core 全量 | **2340 通过、0 失败、13 忽略，31 套**；`core-release-final.log`。新增 1 个 ignored 是供外部 JNI/C ABI 驱动启动的 TLS fixture，已在下列真实回放中单独执行；其余 12 个既有 ignore 不计为通过 |
| 原生协议最终复核 | **5 通过、0 失败、1 外部 fixture ignore**；Core 全量中的 `native_microphone_contract`，含双向 PAKE/exporter、独立限流、真实 TLS 手动/扫码、实际断链重连及慢 finalization 解绑 |
| Android Rust / cdylib | **142 通过、0 失败**，host cdylib 构建通过；`android-rust-verified.log` / `android-build-verified.log` |
| 鸿蒙 Rust / cdylib | **9 通过、0 失败**，host cdylib 构建通过；`harmony-rust-verified.log` / `harmony-build-verified.log` |
| 真实 JNI + C ABI 远程采音 | **双端手动/扫码 4 条通路通过**；`live-final.log` / `live-confirm.log`；每轮断言 8 帧、2 次 stop、2 次活跃取消、0 遗留连接，不是仅检查导出符号 |
| 既有真实 IME JNI / C ABI | **JNI 51/51、C ABI + TS 完整矩阵，两轮通过**；同上两份日志，含原有语音、AI、五笔、联系人、撤销与故障回放 |
| Android Gradle / Robolectric | **533 项：482 通过、51 JNI 专用 skip、0 失败**；`gradle-confirm.log`。新增 3 项原生页面/权限/生命周期测试；51 项由真实 JNI 两轮执行，不把 skip 算通过 |
| 鸿蒙原生采音控制器 | **通过**；`harmony-native-confirm.log` 及两轮 live 日志；运行生产 ArkTS 控制器，覆盖授权、PCM、解绑旧帧、重连不恢复录音、心跳清理、队列溢出/畸形 PCM 取消而非 finalize，SDK 端口为明确 fixture |
| 鸿蒙 API 23 SDK | **通过**；`arkts-release.log`；compatible `6.1.0(23)`、compile `26.0.1`，保留既有 deprecated/syscap 等告警，不宣称零告警 |
| Linux 原生宿主 | **`cargo check --no-default-features` 通过**；`linux-check-final.log`，实编译 axum 0.8 原生路由。Windows/macOS 使用同一适配器，axum 0.7 版本由真实 TLS fixture 实编译运行；没有将此称为两系统的整包构建/运行验收 |
| 前端二维码与类型 | **通过**；`desktop-release.log`；二维码字段（含 HTTPS 默认 443 端口保留）/错误材料拒绝、既有远程状态测试、`tsc --noEmit` 和 Vite 打包；沿用项目 tsx 测试方式 |
| actor/backend/N-API | **通过**；`adapters-final.log`，原有 JNI/C ABI actor 适配器矩阵继续运行 |
| 源码与动态库一致性 | **通过**；`source-integrity.log` 对照 3 个 Android Kotlin staging、5 个鸿蒙 SDK 生产文件（含原生采音 ability 的麦克风权限场景）及两份本轮 ABI 动态库，`native-libraries.sha256` 固定回放库 |
| rustfmt / diff | **通过**；`rustfmt-final.log` 检查全部本批 Rust 修改/新增文件；`git diff --check`，网页证书实现和三个禁改组件均无 diff |

保留初轮失败记录：`native-core-initial.log` 的新 TLS fixture 误用 rcgen 旧签名，改为新 `Issuer`
API（没有改网页证书）；`arkts-initial.log` 的构造参数属性不符合 ArkTS，改为显式字段；
`gradle-final.log` 的测试误拼 `lastRequestedPermissions`，改为实际 Robolectric API
`lastRequestedPermission`。`desktop-ui-verified.log` 使用了项目并未采用的 Vitest runner，
改回本项目的 tsx + 显式断言，不新增 Vitest 或 Node 类型依赖。`live.log` 在执行期间调整脚本引发读取偏移
而以 127 退出；冻结脚本后 `live-final.log` / `live-confirm.log` 两轮完整执行，没有跳过原有矩阵。

额外执行完整 `npm run build` 的 prebuild 时，既有
`harmony-editor-compat.test.mjs:300` 的自动剪贴板 fixture 访问空条目失败
（`frontend-build.log`）。从 `bcd4d47a` 导出原始脚本及 `InputSession.ets` /
`ClipboardHistory.ets`、使用同一依赖环境单独执行，**复现完全相同的基线失败**
（`prebuild-baseline.log`）。本批不修改无关剪贴板策略或降低该测试断言；上述前端类型、二维码
和 Vite gate 单独通过，不将完整 prebuild 声称为全绿。

**本批交付原生软件路径及上述 host/SDK 验证，不声称完成实体 Android/鸿蒙设备的扫码、麦克风、
权限焦点往返、手机锁屏/路由切换或跨机器 LAN 自动上屏验收；Windows/macOS 整包原生构建与
实际桌面输入也不由 Linux host fixture 替代。**
