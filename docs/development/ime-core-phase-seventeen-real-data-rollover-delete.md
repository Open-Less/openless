# IME 第十七批：真实 native 数据、Rollover 触点、连续选删与回拉恢复

仅 Android / 鸿蒙，沿用 `feat/ime-tx-foundation` / PR #1544；基线 `7617ee15`。
不新建 PR，只推送 `fork`。参考本轮竞品对照报告：演示数据、提前确认漏接和删除手势
是三个已从源码确认的 P0；本批不扩展到分段选词或 iOS。

## 灰度和范围

- 保持现有 actor / glide / learning / calibration 默认关闭，不替用户开启学习。
- Android 原生 View、鸿蒙原生 ArkUI，兼容 API 23。没有修改 `PanelLayout.ets`、
  `KeyHoldGesture.ets`、`SymbolGesture.ets`，没有在 AttributeModifier 中调用动画。
- 旧 IME 路径保留：Android 未接 actor 时 `onLetterTouch` 返回 false、删除手势回调
  返回 false，继续旧 action / 一次删词；鸿蒙非 actor 时保留点击退格/长按重复。
- 新手势不接管未确认草稿、密码/未知/未验证编辑器或 OS composing；无法证明的宿主
  不发写入，不退回非事务删除。普通点退格与既有 commit-undo 语义保留。

## P0-1：真实数据，不再跨桥传整张表

资源与生成器：

```
openless-core/src/ime_host_bridge/data/{zh.tsv,en.tsv,README.md}
scripts/build-ime-native-lexicon.py
```

- 中文 24,000 条真实 Rime Ice 多字词及上游调频值；英文 16,000 条
  OpenSubtitles2018 / FrequencyWords 实际词频。不是把原来的六词扩展成手写小表。
- 原始来源 commit、SHA256、作者、转换方式及 GPL-3.0 / CC BY-SA 4.0 文本随资源固定；
  生成器拒绝哈希不符的输入。双端 assets/rawfile 同时携带第三方声明和许可证。
  未采用带商业许可疑问的 Google 10k 子集。
- `OnceLock` 解析 native 资源；`native_glide_decode` 仅接收 scope、归一化轨迹、语言和
  limit。全库端点召回最多 1024 个不同拼写模板，再交既有空间 scorer；概率来自词频，
  不是均匀 1/6。全库可召回，不是仅取最高频 1024 词后永久丢掉剩余词。
- 英文模式直接使用真实英文拼写建议；中文模式的拼音只是中间结果，依次进入现有私有
  exact Rime 解码。仅显示含中文的解码结果；失败/空结果/原始拼音回声均不作为最终候选。
  用户显式点选后仍走 Core lock/commit/claim/ack，滑行不自动写入宿主。
- 两端预测接入已有 native `predict` / `predict.db`；每次只返回最多 16 条预测结果，
  随上下文送入 Core 排序，而不是每次构造/跨桥发送词库。无 DB/无命中时，Core 使用
  中文词频词组续写、英文空格边界的 unigram 回退。英文回退不是 bigram 模型，
  不伪造「hello → world」之类生产词对；固定词对仅保留在明确标注的测试 fixture。
- 补齐鸿蒙 native 构建：`build-mobile-rime.py harmony` 生成真实 `predict.db` 及其
  许可证、固定依赖路径清单 `openless-predict.cmake`；原生 CMake 编译 `predict_db.cc`。
  独立 `OPENLESS_PREDICT_DB` 只开启 DB 操作，不改变鸿蒙旧 schema 部署列表；Android
  既有 `OPENLESS_PREDICT` schema 行为不变。旧缓存缺 DB/清单时构建脚本自动补建。

质量边界：40k 词不是完整商业语言模型；中文词组后缀和英文 unigram 也不是完整上下文
bigram。新增 10 个理想轨迹 Top-6 及真实 Rime 解码验收，不能将它们冒充真实手指噪声、
全词表准确率、句子完成选词次数或手机时延矩阵。既有每候选 replay/完整消费限制未在
本批伪装为已解决。

## P0-2：一个按键完成入口，两个指针都采样

`ImeTypingPanel.KeyGrid.completeKey` 统一普通抬手、rollover 提前确认、无障碍点击：

1. 先保留前一个 pressed spec、大小写/副字符状态与**前一指针**坐标；
2. 通过 `completeActivePointer(..., rollover=true)` 完成前键，再切换 active pointer；
3. 字母进入 `onLetterTouch(key,x,y,path)`，服务统一执行 `actor.input + actor.touch`；
4. rollover 是确认前键，不把未完成的多指路径误当 glide；旧指针迟到抬手不再发字；
5. 功能键、取消、长按和重复退格仍按原状态机消重。无障碍点击使用该键中心归一化坐标。

Robolectric 原生 MotionEvent 回放：双指交替、前指迟抬、第二指落在退格功能键；
额外验证无障碍中心采样和连续删除的左移/右拉/下滑/松手事件，不只做正则源码检查。

## P0-3：连续事务删除、右拉恢复、松手后的锚点恢复

Core `delete_gesture.rs` 持有唯一、有界、内存内 journal：

- 初始文档最多 4096 scalars / 128 个删除单位；绑定 editor、document revision、
  光标、完整预期正文和词/字模式。UI 只能传距离对应的 `steps`，不能提交恢复文本/范围。
- 字模式使用锁定 `unicode-segmentation`；词模式使用 ASCII 词边界和真实中文词库最长
  后缀，未命中退一个完整 grapheme，空白并入前词。词库后缀索引一次构建，每单位最多
  查 12 个后缀，不逐单位遍历整库；不再把「最多四个汉字」当作词边界。
- 初始光标必须处于完整 grapheme 边界；字典/ASCII 词起点也校正到完整 grapheme。
  emoji ZWJ、肤色、组合重音、Unicode prepend 不得拆分；有选区时新手势保守拒绝。
- 左滑扩大：`prepare_delete → host_write → native take/claim → execute → ack`。
  右拉缩小：从 Core journal 取刚删除的精确片段，通过既有 `prepare_daily(Suggestion)`
  事务回插。复用现有每日编辑执行器，不增加直接 InputConnection/ArkUI 回插旁路。
- 每个变化都等待本次回执和原生全文/光标/version 读回，经 `arm_delete_gesture` 认证后
  才允许下一个 delta。只认 `Applied`；NotApplied、Unknown、超时或不匹配读回不尝试
  补偿。Unknown 保持既有 quarantine，不假设「刚才肯定没删」。
- Android 左移超过阈值进入手势，约每 20dp 改变一级，右拉减级，向下超过 48dp
  恢复到零。鸿蒙使用原生 `onTouch(TouchEvent)` 同样映射，不新增 Web 手势层。
- 松手后仍保留精确锚点，候选区域提供「恢复选删」；下滑即时恢复全部。手势已消费后
  不额外触发点击退格/旧删词；长按已开始重复时不再转换为选删。
- 新输入/提交、选区/周边文本变化、移动光标、切编辑器、隐藏/关闭以及其他非手势命令
  都令凭据失效。即使文本/光标 ABA 回到相同位置，revision 不同也不能恢复。
  Native revoke 的 sticky latch 会在下一 reducer 调用前撤销 Core 权限/缓存；不会被
  一次 state 读回悄悄重新授权。隐藏时仍立即清 claim scope，阻止已排队写入。

回放包括连续删两词、回拉恢复一词、松手后全恢复、emoji 全字素、选区/字素内光标拒绝、
新输入/外部 ABA/隐藏失效、NotApplied/Unknown 不恢复。JNI/C ABI 使用真实 Rust 动态库
和生产 coordinator；宿主编辑器/识别内容用确定性 fixture，与手机真机验收区分。

## 复现与日志

日志：`/data-win/openless-cache/agent/scratch/ime17-validation/`。

```sh
cd openless-all/app
cargo test -p openless-core --locked -j 2
cargo test -p openless-harmony-host --locked
cargo build -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
cargo build --locked
# 返回仓库根目录，设置真实库与 Kotlin/JUnit/JSON/TypeScript 工具路径后：
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# 设置真实 Rime engine / 公共 Rime 数据 / 一次性 profile / Harmony host 动态库：
python3 scripts/test-ime-pro-real-rime.py
# Android（本机 JDK21 / Android SDK）：
cd openless-all/android && ./gradlew :app:testDebugUnitTest --offline
# 独立 staging，compatibleSdkVersion=6.1.0(23)，compileSdkVersion=26.0.1：
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug default@CompileArkTS --no-daemon
```

## 最终验证

| 检查 | 结果 |
| --- | --- |
| `cargo test -p openless-core --locked -j 2` | **2310 通过，0 失败，12 忽略**，含新词库/Top-6、字素边界、连续删除与恢复/失效故障测试 |
| Android Rust `cargo test --locked -j 2` / host build | **142 通过，0 失败**；真实 JNI 动态库构建通过 |
| 鸿蒙 Rust `cargo test -p openless-harmony-host --locked -j 2` / host build | **9 通过，0 失败**；真实 C ABI 动态库构建通过 |
| 真实 JNI + 生产 Kotlin coordinator | **33/33 通过**，含中文滑行再解码、连续字母空间触点/确认校准、删除回拉与外部编辑/新输入失效 |
| 真实 C ABI + 生产 TS coordinator | **34 个 live 场景 + 7 个语音场景通过**，含本批拼音滑行和连续删除/回拉/释放恢复/失效 |
| 真实 native Rime + Core C ABI | **10/10 理想轨迹 Top-6、5/5 中文解码、真实 predict.db → Core 排序通过**；既有双拼/T9/繁简/严格模糊隔离也通过 |
| Android Gradle / Robolectric 全套 | **493 项：460 通过、33 JNI 专用 skip、0 失败**；33 项已在上面真实 JNI 单独执行通过；新增5个原生 View 回放全部通过 |
| 鸿蒙实际 SDK API23兼容 `default@CompileArkTS` | **通过**；独立 staging 的4个修改后生产 `.ets/.ts` 与仓库源码一致 |
| 鸿蒙预测资源生成 + OHOS AArch64 C++ predictor 编译 | **通过**，实际执行更新后的 `build-mobile-rime.py harmony`，真实 SDK 编译 `predict_db.cc` 和生产 engine |
| 鸿蒙 Rust OHOS release + 完整原生 N-API 链接 | **通过**，当前分支真实 `aarch64-unknown-linux-ohos --release` 库替换旧 staging 库后，`openless_harmony` 全量链接成功 |
| 双端旧 actor/backend/N-API 合同 | **通过**，Kotlin13项、20个共享backend故障、TS controller、原生C++和6个源码接线合同 |
| 新/改 Rust `rustfmt --check` | **通过**，仅本批5个文件，不动其他格式债务 |
| 资源固定哈希再生成 / Python 编译 / shell 语法 | **通过** |
| `git diff --check` / `git diff --cached --check` | **通过**，许可证上游末尾多余空行仅做空白规范化 |

保留首次失败/重跑记录：最初 `String + &String` 类型错误已修正；一次最终 Core 并发
链接因本机内存预留等待而主动中止，仅停止本轮自己的 cargo 子树，随后降低为 `-j 2`
完整通过；rustfmt 发现后缀索引内一处单行 if，已规范化；首次额外 OHOS 全量 C++ 链接
使用了 staging 中过旧的 Rust `.so`，报缺少 live ABI 符号，不是预测代码编译失败，后续
用当前源码交叉构建的 Rust 库重新验证。保留既有 deprecated/unused/syscap 警告，
不宣称零告警或真机完整覆盖。
