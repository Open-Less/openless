# IME 第二十批：AI / LAN 采音 / 五笔 / 本机资料能力

基线 `d7254c03`，分支 `feat/ime-tx-foundation`，沿用 PR #1544，不创建新 PR。
只向 `fork` 推送，不向 `origin` 推送。范围仅 Android、鸿蒙及移动端共享 Core。

> **本次交付是第二十批的部分增量，不是“收官大包完成”。**
> 本次只实现并验证下面的本机常用语子项。不得把已有翻译、语音、剪贴板或 Rime
> 基础设施描述成新的 AI 面板、远程采音、五笔或系统 API 已完成。

## 交付范围与欠项

| 能力 | 本次状态 |
| --- | --- |
| Ask / 轻润色 / 扩写 / 要点整理统一 AI 面板 | **未实现**；现有翻译/语音润色不等同于此面板 |
| LAN 手机麦克风：扫码/PIN、设备管理、授权撤销、音频发送 | **未实现**；未改动 `remote_input_service.rs`，没有宣称移动端已接通协议 |
| 五笔 86/98 schema、合法资源、切换、编码提示、四码事务 ack | **未实现**；未添加词典或方案入口 |
| 持久剪贴板与 actor 会话剪贴板统一主动推荐 | **未实现**；两份历史仍保持既有行为，未新增系统剪贴板自动读取 |
| 常用语分类、搜索、置顶、正文前缀召回 | **已实现**；验证范围见下表，不代替真机验收 |
| 系统短信验证码通道 | **未实现**；未新增短信权限、监听器或假验证码来源 |
| 系统联系人独立本地词库来源组 | **未实现**；未新增联系人权限，没有读取/上传联系人或云 ASR 热词 |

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

## 验证记录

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
