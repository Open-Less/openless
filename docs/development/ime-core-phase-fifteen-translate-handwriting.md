# IME 第十五批：翻译输入与原生手写键盘

仅 Android / 鸿蒙，延续 `feat/ime-tx-foundation` / PR #1544；不新开PR。前置：[第十四批](ime-core-phase-fourteen-t9-clipboard-trad.md)。实验总开关仍默认关闭，`configure_pro` 新增 `translation`、`translation_cloud`、`handwriting` 三个独立开关，全部默认 false。旧IME主路径、旧Rime配置和旧剪贴板历史不接管新能力；无iOS改动。

## 1. 翻译输入：源文草稿、预览与显式事务提交

### Core协议与生命周期

```text
普通字段原生证据 + refresh_context(源文)
 → plan_translation(scope, source, target)
 → translation_queued(ticket, delay_ms=350)
 → 宿主合并等待，最多一个定时器 / owner
 → 原生 provider admission：claim_translation(ticket)
 → translation_work(ticket, request)
 → 本地短语翻译 或 用户明确开启的已配置LLM
 → publish_translation(ticket, text | null)
 → translation_preview（不写编辑器）
 → 用户点击译文上屏：commit_translation(ticket)
 → 现有唯一 take / claim / ack，支持原选区与Undo
```

- 防抖由Core单调时钟校验，350ms之前领取直接Busy，不相信前端自报时间。ticket绑定整个scope、原始完整源文、语言对和cloud选择；只保留一个pending，每个ticket只能领取一次，30秒失效。新输入、上下文更新、取消、切换语言、换焦点均撤销旧请求。
- 默认 `zh→en`；四种有限语言枚举 `zh/en/ja/ko`，支持不同语言之间切换，同源目标拒绝。源文最多1024 Unicode scalar，译文最多2048，拒绝非法控制字符；不是无限制后台翻译。
- 发布需当前原生文档/选区证据、scope和原文仍一致，且已经领取；旧ticket不能吞掉新的pending。密码/未知/私密/撤权字段不准入，不读取或发送编辑器上下文。已有写入、Retryable或Unknown时拒绝新请求和译文提交。
- 翻译只是预览，不自动替换本机草稿或编辑器。失败/null、取消、过期都保留原文；源文键入空格和标点也只编辑本地草稿，不沿用普通模式的标点自动确认，以免句子尚未输入完就写入宿主。
- `commit_translation` 使用Core保留的预览，而非UI传回的任意正文；完整消费源文，经原有事务写入，不新增直接commit/insert路径，不记录跨语言学习。紧接退格Undo恢复原文草稿及被替换选区，不把译文拿来作为原始输入。

### 两种诚实区分的翻译引擎

1. **默认离线短语兜底**：12组有限常用表达的中/英/日/韩对应，如你好、谢谢、再见、早上好、晚安、请稍等等。支持有限的末尾标点兼容；未知句子返回不可用，不用原文回显冒充翻译成功。不是通用机器翻译模型，不承诺句法或标点保真。
2. **已配置LLM**：须另行显式开启 `translation_cloud`，标签明确告知“发送源文”。Android通过nativeInvoke、鸿蒙通过原生N-API invokeAsync调用专用 `ime_translate(handle, frame)`；该路由只接纳 `claim_translation` 帧，从实际native actor取得源文和语言，不能把调用者自由传入的文字、语言或cloud许可当授权。

`ime_translate` 仅供原生IME owner调用，鸿蒙Web bridge的同步/异步入口均显式拒绝该命令，不增加Web IPC。鸿蒙若本进程尚未启动backend，仅在Core领取成功且cloud已开启后，在原生异步工作域按IME私有目录初始化；不要求用户先使用一次语音。Android沿用应用已初始化的backend，未就绪时失败保留原文，不为翻译强制抢焦点启动Activity。

LLM复用既有共享polisher/凭据/当前backend已加载的LLM channel，新增 `AuxiliaryApi::ime_translate` **只读**用例，不启动听写，不写历史、不切换风格或偏好，不把词典、宿主上下文或此前对话放进请求。翻译提示固定语言枚举，源文仅作为数据。进程级最多2个调用；凭据解析2秒、生成12秒、取消清理1秒有界超时。未配置/失败时提示不可用，原文保留。

前端每owner最多一个在途provider，后续源文合并；取消不会在旧回包完成后偷偷恢复翻译。已经准入并发送的网络内容无法“收回”，但迟到回包绝不自动上屏；所有结果仍须重新通过Core scope检查和显式提交。没有本轮真实付费LLM网络/商业质量验收；真实联调使用实际Core本地引擎，以及受控延迟provider验证撤权，另有共享LLM用例的确定性polisher测试和真实鸿蒙provider路由在隔离空配置下的初始化/失败保留原文检查。

### 双端原生输入栏

Android在实验输入面板新增语言切换、源文/译文预览、“采用首选词”、取消和译文上屏。鸿蒙新增原生翻译输入栏并保留下方原生按键。源文使用IME自有的本地草稿，不在输入法里嵌入Web或让自有TextArea抢夺宿主焦点：英文可直接键入；中文拼音先点击“采用首选词”将当前候选转成本地源文，**不写宿主**，再翻译。普通候选的显式点击仍沿用原有确认语义。

语言选择和取消状态仅当前owner有效；三个功能默认开关仍以第十三/十四批实验偏好保存，新owner生效。关闭owner取消定时器并撤销原生访问；不宣称String安全擦除或网络端已发送内容的远程删除。

## 2. 手写：多笔画、归一化与可插拔协议

### Core数据和几何兜底

`ime_fifteen` 提供 `Point`、`Stroke`、`Ink`、`RecognitionRequest`、`InkCandidate` 与 `HandwritingEngine` trait。输入为原生画板单位坐标：

- 最多32笔，每笔1–256点，总计最多4096点；坐标必须有限且在[0,1]。拒绝NaN/Infinity、越界及超预算数据。
- 整字包围盒统一平移、保持宽高比缩放并居中；每笔按弧长重采样16点，保留原笔顺。单独点笔画可保留，不伪造为“一”；后续多笔画可继续识别。
- 内置轻量几何引擎与有限常用笔顺模板比较，综合笔数、方向、空间布局和轨迹距离输出至多8项置信候选。当前14个有限字形：一、丨、二、三、十、人、八、大、木、口、日、工、土、川；不是完整汉字OCR或商业手写模型。无匹配不伪造问号或强制提交。
- 模型输出按置信排序、去重、限制8项，每项最多8 scalar、置信值必须有限且在[0,1]。简繁显示沿用Core转换，保留模型原词用于已有学习门禁。

### 原生模型接入标准

`recognize_handwriting(scope, ink, external)`：默认 `external=false` 使用内置引擎；`external=true` 返回 `handwriting_planned(ticket, request)`：

```json
{"protocol":1,"ink":{"strokes":[[{"x":0.0,"y":0.5},{"x":1.0,"y":0.5}]]},"limit":8}
```

上例为缩略说明，实际每笔严格16点。本地模型适配器实现trait，或消费此标准请求后调用 `publish_handwriting(ticket,candidates)`。ticket绑定作用域和最新轨迹，5秒过期；新轨迹、清空、文档更新或换焦点失效。旧结果不消费新ticket；新轨迹先失效旧候选，不能在识别新轨迹时误选旧结果。

本批不捆绑大模型、不暗中下载、不将轨迹联网。外部模型的安装、线程执行预算与取消由适配器负责，Core的结果预算和5秒门禁始终生效；当前双端实验面板使用内置有限几何引擎。

### 候选、提交与Undo

结果进入现有Core snapshot/revision/ID候选机制。Core将首选识别字作为有意义的编辑草稿，不以私有哨兵或“✎3”等标记冒充可提交原文；其他候选按同一完整消费范围发布。只能通过现有 `lock_and_commit → take/claim/ack` 上屏，非空宿主选区也走同一核验链路。

双端保留当前多笔画及最近一次已提交笔画；提交后清空画板，紧接退格Undo恢复编辑器原文/选区和识别草稿，同时在仍存活的owner里恢复最近笔画。返回普通键盘后继续键入或外部焦点变化会清理活动轨迹，避免把旧画板和新草稿混合。已有其他拼音/源文草稿时不允许手写直接覆盖。

## 3. Android / 鸿蒙原生画板

- Android新增 `ImeHandwritingView`，使用原生 `Canvas/Path/Paint` 与触摸事件；鸿蒙使用原生ArkUI `CanvasRenderingContext2D` 和 `onTouch`。支持连续多笔画、清空、退笔/退格、候选选择；不是Web画布。
- 画板自身限制点数/笔数，触摸取消丢弃未完成笔画，Core再次校验输入。画板只读取自己的触点，不读取编辑器或剪贴板。
- 鸿蒙所有新增调用兼容API23；实测以compatibleSdkVersion=23的独立SDK staging编译。不在 `AttributeModifier.applyNormalAttribute` 中调用 `instance.animation()`；`PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 未修改。
- 新视图随live owner释放清理（包括未抬笔轨迹）；结果Unknown时禁用Android画板，鸿蒙失去owner时退出实验面板并清空Canvas。旧IME主路径不显示这些控件。旧输入法、语音、剪贴板和Rime配置不被隐式迁移。

## 4. 验证与复现

新增Core测试覆盖：语言/离线失败、几何/退化点/NaN/预算、真实防抖/版本/一次领取、失败和取消保留源文、私密字段和迟到拒绝、真实事务提交与Undo、外部手写协议/置信范围/过期ticket，以及只读LLM提示与偏好不变。双端真实JNI/C ABI加入翻译预览/提交/Undo、空格标点不自动写入、失败、取消、延迟provider换焦点，以及多笔画/清空/提交/Undo；Robolectric覆盖原生Canvas触摸、退笔、清空、禁用和默认开关。

```bash
cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
cargo build -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
cargo build --locked
# 根目录，沿用前批真实host库、Kotlin/JUnit/JSON/TS环境
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# Android，完整JDK21与实际Android SDK
cd openless-all/android
./gradlew :app:testDebugUnitTest --offline
# 鸿蒙独立SDK staging，compatibleSdkVersion=23
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug default@CompileArkTS --no-daemon
# 根目录，本批Core与mobile路由模块，保留无关子模块格式债务
rustfmt --check --edition 2021 --config skip_children=true \
  openless-all/app/crates/openless-core/src/{ime_fifteen,ime_host_bridge,ime_live_host,ime_pro,auxiliary}.rs \
  openless-all/app/crates/openless-core/src/{ime_host_bridge/fifteen,ime_live_host/pro_tests}.rs \
  openless-all/{android,harmony}/rust/src/lib.rs
git diff --check
```

### 最终源码验证结果

| 检查 | 结果 |
| --- | --- |
| Core `cargo test -p openless-core --locked` | **2281通过、0失败、12忽略** |
| Android / 鸿蒙 Rust `--locked` | **141 / 9通过**，双端host库重新构建通过 |
| 真实Rust JNI + Kotlin coordinator | **25个测试方法通过**，含本批5组 |
| 真实鸿蒙Rust C ABI + TS coordinator | **32场景通过（此前25 + 本批7）**，含实际provider路由初始化及空配置失败检查 |
| Android完整Gradle / Kotlin与Java编译 | **468总项，443通过、25专用JNI skip**；25项已在上述真实JNI单独执行通过 |
| Robolectric原生InputConnection/候选/设置/Canvas | **10项通过**，包含于Gradle总项 |
| 鸿蒙 ArkTS SDK `default@CompileArkTS` | **通过**，独立staging compatibleSdkVersion=23、SDK26编译器 |
| Kotlin适配器 / 灰度与原生隔离合同 | **13 / 6通过**，新增Web入口禁止调用IME provider、原生Canvas接线检查 |
| 双端20故障后端、ArkTS controller、N-API C++ | **通过** |
| 实际Rime + 实际Core旧功能回归 | **通过**，保留四双拼方案、严格域隔离、T9、简繁等场景 |
| Harmony IPC audit `--check` | **通过**（108/210，无新增Web IPC） |
| 本批Rust模块 `rustfmt --check` / `git diff --check` | **通过**，不将无关全仓库格式债务宣称为已修复 |

最终日志保存于仓库外 `/data-win/openless-cache/agent/scratch/ime15-validation/`。Android Rust与SDK仍有既有unused、弃用和syscap告警；不宣称零告警。不将SDK编译、确定性编辑器/模型测试当作手机真机、商业翻译/识别质量、时延矩阵或签名APK/HAP交付。
