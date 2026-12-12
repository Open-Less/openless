# IME 第二十一批：形态、词级候选、字体、涂鸦与本地文字卡片

基线 `46cf3d17`，分支 `feat/ime-tx-foundation`，沿用 PR #1544；只推送 `fork`，不新建 PR、
不推送 `origin`。范围仅 Android、鸿蒙及共享 Core；不改 iOS 或桌面适配器。
断连恢复点为本地快照 `a907f244`，本文件描述快照与后续收尾的合并效果。

## 门禁与不变项

- 不改变 actor / speech draft / handwriting 等现有开关的默认值。新入口只在原生实验 owner
  内出现；旧 Rime/普通语音主路径没有改用新事务或新的图片交付路径。
- 未改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`，没有新增 Web UI，
  没有 `AttributeModifier` 调用 `instance.animation()`。
- 不覆写外层 `CARGO_TARGET_DIR`，沿用 SSD 临时 target 与 sccache。不提交词典文本或构建产物。
- 密码、未知/未验证字段、鸿蒙 BASIC/未知安全模式沿用既有保守准入。卡片只导出明确选区或
  本机键盘草稿，不附加字段全文、联系人、历史或剪贴板，也不调用任何 ASR/LLM/生图模型。

## 1. 键盘形态与字体

### Android

实验操作条点击形态名称循环 **普通 → 左单手 → 右单手 → 悬浮 → 拇指分体**。
单手使用真实内容宽度，左右对齐不是镜像字符；分体对每行重新测量/摆放，中央空隙不能
被最近邻热区吸收。悬浮使用透明外侧区域与原生 `onComputeInsets` touchable region，
可拖动操作条上的形态名称，在 IME 面板预算内调整水平和垂直位置；不是任意屏幕位置的
SYSTEM_ALERT_WINDOW 覆盖层，不申请悬浮窗权限。

现有空格长按语音可以保留悬浮形态，语音 sheet 随键盘内容缩窄；独立语音草稿确认控件
加入原生可触区域。普通退出实验 owner 会复位普通形态和系统字体；实验语音 handoff 可
保留展示形态，但不保留旧事务写入权限。

形态、尺寸、字体变化同步取消 pointer / 长按 / repeat / letter ink / 正在收集的轨迹。
按键按新尺寸重新 layout，滑行点从**实际新 key bounds** 映射到既有 canonical 坐标，
不复用变形前的屏幕坐标；屏幕旋转/区域变化也取消旧 pointer。

字体为系统默认、系统本地 sans-serif / serif / monospace。只修改显示 Typeface，不重写
key action 或上屏 Unicode。候选条及展开候选、键帽、预览与现有 TextView 重新设置字体、
requestLayout/invalidate；没有保留旧测量结果的自定义字体缓存。

### 鸿蒙

保留既有 standard / onehand / floating / split 实现，形态菜单的“左/右单手”通过原生
ActionSheet 明确选择左右，只在页面外层实验协调层用 `alignItems(Start/End)` 定位现有宽度。
文字卡片复用工具菜单槽位；不额外叠加占用高度的 header 行，避免突破既有固定键盘高度预算。
形态/keyboardWidth 观察器和左右切换调用同一 presentation invalidation，撤销旧触摸、
符号长按与 glide 点；不修改禁改布局文件。

字体页只在实验 owner 下增加字族选择，系统默认之外通过 API 23 可用的原生
`UIContext.getFont().getSystemFontList()` 提供最多三个实际存在的本地 sans/serif/mono 字族，
不把不存在的字族伪装为已安装字体。字族变化取消旧触摸，并让 ArkUI 原生字体测量失效。
旧路径字体属性仍使用系统默认（undefined）。没有字体下载或云字体。

## 2. 真实 ASR 词级 N-best

### 数据来源及边界

共享 Core 为词级候选定义有界协议：`{start,end,original,alternatives}`。偏移为原始 ASR
文本的 **Unicode scalar** 半开区间，不是 UTF-16、字节或音频时间戳。最多 32 个非重叠词槽，
每槽最多 8 个替代、每个词/替代最多 64 scalar；原文必须精确相等，边界不得切开 grapheme。
不接受猜测的全文 N-best 对齐、模糊 substring 查找、原文重复项、重复替代或控制字符。

讯飞原生 ASR 从**最终** `rt[].ws[].cw[]` 保留真实多候选，首项仍是旧 ASR 首选文本；
partial、单项 cw、不完整/不可精确拼接的分段不产生候选。词偏移由 provider 已给出的
逐词原文顺序精确累计，不使用声学时间估算文字位置。分段重写移除旧候选。
`TranscriptMetadata` 的可选元数据经现有听写引擎传给**已经绑定相同 backend session** 的
移动实验 speech owner；没有绑定 owner 的旧路径不存储该旁路数据、不改变原文本。
其他 provider 默认 None，不为它们伪造支持；讯飞服务只返回单项时 UI 也不出现假 N-best。

完整原文、用户纠错/平滑之后的文本必须相等才接受 offset。先等最终润色/本地 timeout
落定才开放词槽；润色改变原文结构则整组失效，因此不会在用户选完词后让仍在途的正常
润色偷偷覆盖选择。超时后的润色仍只能成为既有“未采用建议”。

### 选择与所有权

- 每次选择带 revision，原始词槽不可变，从原文和已选项重新组装全文；即使某一替代改变
  字数，也不会把后面重复词的 offset 错移到另一个词。支持切回原词及重复切换。
- Android 已取得 native composing lease 时，必须再次提供当前完整 document、selection、
  generation、speech session、确切 owned range 与 composing span 证据。Core 拒绝缺证据、
  stale revision、已 revoke、pending write 和失去所有权；证据不符终止 owner，不能 ABA 恢复。
  新预览继续走同一个 `speech_lease_plan → setComposingRegion/setComposingText → exact readback → ack`，
  不用 select/delete/commitText 扩大替换范围。
- 有 native lease 的候选选择期不 finish composing，用户点“完成词级选择”后才完成；最长
  30 秒自动结束选择，保留已选文本。无 provider 数据不增加等待期。
- 原生证据不足时只修改本次键盘 ASR 草稿，绝不替换宿主已提交文字。鸿蒙 API 23 没有可独立
  读回 preview-owned range 的 getter，不能用 setPreviewTextSync 成功来伪造所有权，因此
  鸿蒙使用该安全的**键盘草稿选择 → 显式确认写入**路径，不宣称提供了未经证明的宿主内替换。
- 原生焦点/选区/文本编辑、取消或 owner 销毁终止旧词槽；过期请求不重试、不搜索全文补偿。

## 3. 手写涂鸦 Emoji

复用默认关闭的本地 handwriting 入口、规范化/16 点弧长重采样及原事务候选选择链路。
有限模板新增心形 `❤️`、五角星 `⭐`、四笔笑脸 `🙂`；是有笔顺要求的离线几何补充，
不是任意绘画识别模型，也不上传笔迹。Emoji 更严格的误差阈值与 0.35 置信度上限低于所有
被接受的本地汉字模板，不抢占精确汉字首位。输出是原始 Unicode Emoji，不是贴图/图片。

## 4. 本地 Canvas 卡片与图片交付

### 选区/草稿 → 预览

Android 实验操作条“文字卡片”、鸿蒙“工具 → 文字卡片”只接受已验证正常字段的
**当前选区**或**键盘草稿**。
两者并存、无内容、旧 document revision 或超过 1024 scalar 时拒绝，不暗中采用字段全文。
预览、保存和分享不改宿主正文。每次插入还要重新验证原 owner、字段、选区及完整 revision
证据；预览本身不是写入授权。

固定本地模板、浅背景、白卡、强调线、原生文本测量/换行，不添加日期或随机装饰。
Android 用 Canvas + StaticLayout 输出 1080px PNG，拒绝过高内容而非截断；鸿蒙原生 Canvas
显式使用 API 12+ 的 PX 坐标单位、按 px2vp 显示，输出固定 1080px 宽的有界行数 PNG，
避免高密度屏把 1080vp 放大为数倍像素造成大位图。使用本机 ImagePacker 编码。样式不依赖 provider，字形/像素的确定性以同平台、
同系统字体为边界，不声称双端 PNG 必须逐字节一致。

### Android 图片插入 / 保存 / 分享

- `EditorInfoCompat.getContentMimeTypes` 协商 `image/png`（包含 image/* 或 */*），只有支持的
  宿主提供插入按钮。实际插入用 `InputConnection.commitContent(InputContentInfo, READ_URI_PERMISSION, null)`。
- FileProvider 继续 exported=false/grantUriPermissions=true，只增加 **cache/ime-cards/** 的
  窄路径，不暴露 files 根目录。系统分享使用 ACTION_SEND、image/png、EXTRA_STREAM、ClipData
  和 READ_URI_PERMISSION，不将私有文件绝对路径作为宿主内容。
- 显式插入在原生编辑器线程重新验证 snapshot 并移交 actor；若来源是键盘草稿，仅在这次
  明确确认后消费本地草稿。图片没有可靠的文本 readback，dispatch 前撤销旧 actor、进入
  quarantine；false/异常/Unknown 不自动补偿、不调用 commitText、不自动分享、不重试插入。
  预览仍可由用户手动保存/系统分享，重新聚焦才能建立新 owner。
- API 29+ 通过 MediaStore 的 IS_PENDING 保存到 Pictures/OpenLess；更早版本安全保存到应用
  私有本地目录，可手动系统分享。不新增宽泛存储权限。生成/文件写入失败保留宿主原文。
- 临时 PNG 保留供接收方使用，七天年龄清理不删除刚授权的 URI。

### 鸿蒙保存 / 系统分享

由 IME 原生扩展显式启动 **unexported ImeTextCardAbility**，只传有界 source，不增加 Web 路由。
页面使用单独 LocalStorage、100% ArkUI Canvas/原生按钮；ImagePacker 写入应用本地
`files/ime-cards/`，ShareKit + fileUri 启动系统分享并按系统授权传递图片。
不申请相册批量读取/写入权限；“本地保存”明确是应用目录，不冒充已保存系统相册。
不假设 InputClient 支持任意图片插入，使用用户要求的本地保存/系统分享降级。

## 5. 验证

日志根：`/data-win/openless-cache/agent/scratch/ime21-validation/`。
测试 fixture 不等于实体设备、真实付费 provider 或第三方宿主验收。

复现（不设置 CARGO_TARGET_DIR）：

```sh
cargo test --manifest-path openless-all/app/Cargo.toml -p openless-core --locked -j 2
cargo test --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host --locked -j 2
cargo build --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host --locked -j 2
cargo test --manifest-path openless-all/android/rust/Cargo.toml --locked -j 2
cargo build --manifest-path openless-all/android/rust/Cargo.toml --locked -j 2
# 设置真实 JNI/C ABI 动态库、Kotlin/JUnit/JSON、TSC 的路径后：
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
bash scripts/test-ime-speech-preedit.sh
# 完整 JDK21 + Android SDK37：
(cd openless-all/android && ./gradlew :app:testDebugUnitTest --offline)
# 同步当前生产源码到既有鸿蒙 SDK staging，compatibleSdkVersion=6.1.0(23)：
hvigorw --mode module -p product=default -p module=entry@default \
  -p buildMode=debug default@CompileArkTS --no-daemon
rustfmt --edition 2021 --config skip_children=true --check \
  openless-all/app/crates/openless-core/src/{ime_fifteen,ime_sixteen,ports,cloud_providers,dictation_engine}.rs \
  openless-all/app/crates/openless-core/src/ime_sixteen/{nbest,runtime}.rs \
  openless-all/app/crates/openless-core/src/asr/xfyun.rs
git diff --check
```

### 最终结果

| 检查 | 结果 / 日志 |
| --- | --- |
| Core 全量 | **2351 通过、0 失败、13 忽略，31 套**；`core-shipping.log` |
| Android Rust / cdylib | **142 通过、0 失败**（139 单元 + 3 集成），构建通过；`android-rust-shipping.log` / `android-build-shipping.log` |
| 鸿蒙 Rust / cdylib | **9 通过、0 失败**，构建通过；`harmony-rust-shipping.log` / `harmony-build-shipping.log` |
| 真实 JNI + Kotlin 协调器 | **53/53 两轮通过**；`live-shipping.log` / `live-shipping-confirm.log`，包含新增词级选择与涂鸦 Emoji 事务/Undo |
| 真实 C ABI + TS 协调器 | **完整矩阵两轮通过**；同上，包含新增原文词槽/变长替代/stale/revoke 和 Emoji 事务/笔迹恢复，既有 AI/词库/LAN 回放仍通过 |
| Android Gradle / Robolectric | **538 项：485 通过、53 JNI 专用 skip、0 失败**；最终展示层复核见 `gradle-shipping.log`；53 项由上面真实 JNI 两轮执行，不计 skip 为通过 |
| 鸿蒙 API 23 SDK 编译 | **通过**；最终固定像素 Canvas 复核见 `arkts-shipping-final.log`；compatible SDK `6.1.0(23)`，compile SDK `26.0.1`，保留已有 deprecated/syscap 告警 |
| adapter/backend/N-API 既有合同 | **通过**；`adapters-shipping.log`，Kotlin 13 项、20 项共享故障矩阵及 N-API C++ 合同 |
| 鸿蒙 preview 故障注入 | **10 项通过**；`speech-preedit-shipping.log`，无所有权证据拒绝、精确范围、ABA/丢焦/过期等 |
| 源码一致性 / 格式 | `source-integrity.log` 核对 17 个实际编译 staging 文件；`native-libraries-final.sha256` 固定最终两份 ABI 库；`rustfmt-final.log` 与全基线 `git diff --check 46cf3d17` 通过 |

13 个 Core ignore 中一个是外部 JNI/C ABI 驱动显式启动的本机 TLS fixture，已在真实回放
执行；其余既有 ignore 不算通过。SDK、host cdylib 和 Robolectric 不代替设备验收。

额外尝试 `:app:assembleDebug --offline` 被现有 `verifyNativePayload` 门禁正确拒绝：
未提供新鲜的 `-PopenlessNativeStage`，仓库禁止无 backend 的 stub APK（`gradle-assemble.log`）。
没有绕过门禁、伪造 metadata 或拿旧 ABI 打包来冒充本轮 APK；本批 Gradle 结论明确为
当前生产 Kotlin/manifest/resources 编译与 Robolectric 通过，不包含可分发 APK/签名验收。

### 首轮问题保留

`live.log` 首轮 wiring 静态断言仍匹配旧的单参数 finalText 签名；更新为精确检查
“原 raw text + 可选 provider wordAlternatives”，不改成匹配任意文本，随后完整真实 JNI/
C ABI 两轮及最终重新构建动态库后的两轮均通过。新增侧路测试核验相同 backend session
和完整 final source，避免凭同名词把其他 session/provider 的候选接到当前录音。

- `arkts-first.log`：修正未显式声明的 LocalStorage 初始化对象及 ActionSheet 缺少 message；
  随后使用原生声明类型、完整 ActionSheet 参数与 shared LocalStorage。
  `arkts-px-initial.log` 保留固定像素收尾时遗漏 LengthMetricsUnit 运行时 import 的错误，
  补上 `@kit.ArkUI` 显式导入后 `arkts-shipping-final.log` 再次完整编译通过。
- `gradle-first.log`：修正 TextCard 的 text 参数遮蔽 Button.text；
  `gradle-second.log`：系统 JDK21 安装没有 javac，改用已缓存完整 JDK21，没有改 cargo target。
- `gradle-third.log`：FileProvider 用例没有资源/manifest，无法解析 provider metadata；启用
  unitTests.includeAndroidResources，保留真实 FileProvider/真实 XML 路径与 PNG URI 打开断言，
  不用假 provider 绕过。Native Skia 用例验证同文 PNG 相同、不同文字 PNG 不同，避免只测
  Robolectric legacy Canvas 的空白位图。

### 尚需设备验收的边界

Android 原生 IME touchable region/拖动、不同宿主 MIME 接受与 URI grant 消费、
鸿蒙 IME 启动卡片 ability/ShareKit 接收方、实体设备字体可用性，以及讯飞线上是否实际返回
多项 cw，尚无本批真机通过结论。SDK/宿主 fixture 通过不代替这些验收，不宣称任意宿主
都能插图，也不以安全降级掩盖鸿蒙 preview 所有权 API 的限制。
