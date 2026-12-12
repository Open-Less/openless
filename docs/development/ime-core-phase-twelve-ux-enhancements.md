# IME 第十二批：日常高频交互体验

仅 Android / 鸿蒙，延续 PR #1544；不涉及 iOS。`ime_actor_enabled` / `actorEnabled` 仍默认关闭，未通过第十一批普通字段准入的客户端继续旧路径。

前置：[第十一批](ime-core-phase-eleven-frontend-integration.md)、[事务契约](ime-transaction-contract.md)。本批没有新增第二条编辑器写入路径。

## 1. 候选展开、分页与显式反馈

- 两端复用原生候选条/展开网格；私有 Rime 全覆盖校验候选预算由 6 提高到 16（并非无限翻页词库）。Core `candidate_page` 每页最多 6 个转换候选，带原始 immutable revision、ID、总页数和 preferred；原文始终保留，不因分页丢失 raw-preferred 语义。上一页/下一页是导航项，不是可上屏正文。
- 长按非原文候选打开原生菜单：屏蔽、临时降权、本会话置顶、取消置顶。`candidate_action` 重新核验 revision、候选 ID、普通字段与学习门禁、native 当前 editor/document/selection；已 delete-all 的 store 拒绝重新记录。
- 屏蔽/降权显式记录 `RejectionMemory`；另外用最多 512 个域分离 SHA-256(input,text) 指纹保存会话偏好。屏蔽过滤，降权移到尾部，置顶稳定前移。每次重新发布都再次应用偏好。原文不能屏蔽，个人化关闭时不读这些信号。
- 动作即时发布新 revision，清除旧 press/ticket/rerank reservation；旧点击不得按新索引重定向。清除拒绝记忆/删除学习也清除偏好；不修改旧 Rime 词库，不承诺跨会话持久化。

## 2. 中英文标点与成对符号

Core `ime_ux::punctuation` 生成有界计划，`punctuation` 命令将计划交给同一个 `ImeTransaction`。中英状态来自本次 live owner 的语言配置；切换语言沿用 idle handoff，不热改旧 owner。

- 中态逗号/句号/问号/感叹号/冒号/分号映射为中文，英态规范化为 ASCII；数字小数点和 URL/邮箱尾段保留 ASCII。
- 括号、方括号、花括号、直引号成对插入；中文引号/括号使用对应字形。英文字母后的撇号不自动配对。已在对应闭合符之前再次输入闭合键只移动光标，不重复插入。
- 有草稿时先按当前显示首选提交，再以新 native 快照执行标点；前一步失败/Unknown/撤权则停止，绝不绕到旧 commitText。
- 成对插入和光标内移属于**同一授权 write / token / backend 执行**，`selection_after` 是 Core grant 的一部分，claim 精确比对不可篡改。Android batch 内 commit+setSelection；鸿蒙捕获 InputClient 内同步 insert/select，完整读回文字与目标选区才 Applied。部分修改、拒绝移位、读回不一致均 Unknown，不补偿、不重试。

## 3. 安全的一次性建议芯片

- 用户在候选顶条主动点击“读取剪贴板建议”；鸿蒙为原生 Button，Android 复用 quick chip 入口，并在原生顶条滚动展示全部建议芯片（不会因为同时有候选而丢掉第一项）。**本批不订阅/轮询剪贴板、不申请或读取短信、不联网**。可把含短信验证码的剪贴板文本交给 Core。既有旧路径剪贴板功能不因此扩权。
- Core 先检查 Normal 隐私门禁和完整 native 当前状态，再解析最多 2048 scalar 的显式文本，最多提供 4 项；4–8 位纯数字或带验证码/OTP/code 等提示的数字、保守邮箱和无嵌入凭证的 http(s) URL。电话号码/无提示订单号不当验证码。
- 每份 offer 绑定 actor scope、document revision、唯一 ID，120 秒过期。refresh/撤权后的输入范围变化使其无效。点击只传 offer+index，不从 UI label 重建正文。
- consume 在尝试写入**之前** take 整份 offer：同一份建议至多一次尝试，Applied / NotApplied / Unknown 都不自动恢复或重放。新一次显式读取是新 offer，不是后台自动重复提示。
- 密码/私密/未知/未验证/ composing 编辑器无展示、无新增剪贴板读取、无解析/写入；无效 native state 同时清掉 live proof 与最终 scope latch。过期或外部编辑后迟到点击不能跨 anchor 写入。
- 无日志/历史/学习事件；临时 String 释放不等于安全擦除。新字段/销毁释放保留 offer，不宣称 OS 剪贴板本身被清除。

## 4. 空格滑动光标

- Android 复用既有空格横滑识别、触摸阈值和语音长按仲裁，live owner 只把原先直接发 DPAD 的出口改为 `move_cursor`；旧路径仍走原行为。
- 鸿蒙在同一个空格 Button 的原生 Exclusive GestureGroup 中添加 Horizontal Pan，14vp 起滑，12vp/step；API11+ `onGestureJudgeBegin` 在非 live、私密、Unknown、语音态拒绝新增 Pan，不重建长按语音按键，也不修改三份受限手势/布局文件。
- Core 每次最多 ±16 个 extended grapheme，非折叠选区先按方向收拢再计步；不能切开 emoji ZWJ/肤色/组合字符。草稿非空要求先确认，不隐式提交草稿或插入空格。
- 每次用当前 native 文档计算目标，发送 `WriteKind::Cursor` 与 `selection_after`；执行器只 setSelection / selectByRangeSync，**不调用 commitText/insertText**。同一 replay ledger、claim、ack 和 Unknown barrier 生效。没有主线程等待模型/JSON/队列 drain；队列维持 32 项上限。

## 5. 兼容性与边界

新增命令只对新的 live host 可用；preview/旧 executor 的 daily_document 默认拒绝。必须整体更新 Rust/JNI/N-API/应用，不能把新 UI 挂到旧 Rust 库。原 experimental enable/learning/calibration/glide 开关默认值不变。

鸿蒙全部为原生 ArkUI，未新增 Web UI/Web IPC 命令；没有在 AttributeModifier.applyNormalAttribute 调用 instance.animation。`PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets` 未改。

候选分页只是有界本地结果的分页，不代表完整 Rime 后续页查询；当前标点为确定性规则，不宣称语言模型级断句。没有真机性能/手势/客户端矩阵验收，无本轮已签名 APK/HAP 发布，不能把 SDK 编译或 Fake OS 读回当成真机验收。

## 6. 验证

新增 Core native mailbox 测试：分页与 pin/block、关闭个性化、私密 state 撤权、grapheme 光标/成对标点、selection_after 篡改、一次性 offer NotApplied 后不可重放、refresh 失效。真实 Rust JNI 与 C ABI 联调分别追加 4 个日常交互场景；Robolectric 使用实际 EditableInputConnection 校验光标零 commit、成对插入内移与验证码写入，并验证多芯片顶条及已 detach 的旧芯片不能重定向到新建议。

复现沿用第十一批环境：

```bash
cd openless-all/app
cargo test -p openless-core -p openless-harmony-host --locked
cargo build -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
cargo build --locked
# 根目录，设置真实 host cdylib 与 Kotlin/JUnit/JSON/TS 工具路径
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# Android SDK + JDK21
cd openless-all/android
./gradlew :app:testDebugUnitTest --offline
# 鸿蒙：独立 SDK staging，compatibleSdkVersion=23
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug default@CompileArkTS --no-daemon
# 根目录
rustfmt --check --edition 2021 openless-all/app/crates/openless-core/src/{ime_transaction,ime_learning,ime_ux,ime_host_bridge,ime_live_host,ime_reranker}.rs
git diff --check
```

### 最终实测结果

| 检查 | 结果 |
| --- | --- |
| `cargo test -p openless-core --locked`（最终源码独立重跑） | **2262 通过、0 失败、12 忽略** |
| Android Rust / 鸿蒙 Rust `--locked` | **141 / 9 通过** |
| 真实 host Rust JNI + Kotlin coordinator | **13 项实际通过** |
| 真实鸿蒙 Rust C ABI + TS coordinator | **13 个场景通过** |
| Android Gradle 完整单测 | **453 总项、440 通过、13 个专用 JNI 用例 skip**（这 13 个已在上行独立真实 JNI 实际运行） |
| Robolectric 实际 InputConnection / 候选与顶条 | **7 项通过，含在 Gradle 中** |
| Kotlin 既有适配器 / 灰度合同 | **13 / 5 项通过** |
| 20 场景双端后端、ArkTS controller、N-API C++ 合同 | 通过 |
| Android Kotlin / Java 编译 | 通过（完整 Temurin JDK21 + 实际 Android SDK） |
| 鸿蒙 SDK `default@CompileArkTS` | 通过（独立 staging，compatibleSdkVersion=23，SDK26 编译器；非已打包 HAP） |
| Harmony IPC audit `--check` | 通过（108/210，未新增 Web IPC） |
| `rustfmt --check`（IME 实现模块，含新增子模块/测试） / `git diff --check` | 通过 |

格式检查边界：对 `lib.rs` 递归做全库 rustfmt 检查仍有**本批之前已有**的模块排序、语音/风格等格式差异；没有为本批修改无关模块来掩盖基线债务。`lib.rs` 本批只增加一个模块注册行。上表格式通过不等于全库格式全绿。

首次并行共享同一 Cargo target 时遇到过测试 executable 不存在的环境错误；已用独立 target 对最终 Core 源码完整重跑，最终 2262/0/12。系统 `/usr/lib/jvm/java-21-openjdk-amd64` 是缺少 javac 能力的运行时，首次 Gradle Java 编译失败；改用完整 Temurin JDK21 后全套通过，未改项目 Java 兼容级别。Android Rust/Linux host 与 Android/鸿蒙 SDK 仍有既有 unused/弃用/syscap 等警告，本批新增 ActionSheet API 也有 SDK 弃用提示；不宣称零警告或真机验收。
