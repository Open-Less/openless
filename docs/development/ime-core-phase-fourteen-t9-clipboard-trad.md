# IME 第十四批：T9、会话剪贴板历史与简繁即时输出

仅 Android / 鸿蒙，延续 `feat/ime-tx-foundation` / PR #1544；不新开 PR。前置：[第十三批](ime-core-phase-thirteen-pro-features.md)。实验总开关保持默认关闭，`configure_pro` 新增 `t9`、`clipboard`、`traditional` 均默认 false。没有 iOS、Web UI 或新增 Web IPC 改动；旧 IME 主路径不接管这些设置。

## 1. T9 合法音节解码

`ime_fourteen::t9` 复用 Core 的合法普通话音节表，将音节投影到 2–9 数字键。后缀动态规划进行前缀剪枝，不枚举 3^N / 4^N 字母组合：

- 最多32个数字、每位置最多8条后缀路径、每位置至多遍历408个有限音节；优先完整音节路径，没有完整路径时才展开末尾未完成音节。超32键的专业查询回退原文，不增加查询预算。
- `64426` 的有界路径包括 `ni'hao`，数字原文始终保留可选。普通拼音和英文不因启用T9被当作数字编码。
- `pro_planned` 新增 `syllables: string[]`，返回可完成剩余数字的首音节；双端显示原生左侧音节筛选栏和九宫格数字键。`select_t9(scope,input,prefix)` 校验当前草稿与作用域，点击 `ni` 锁定首音节，`全部` 清除锁定。
- 锁定绑定原数字前缀和文档 revision，可继续追加数字；缩短到锁定前、切换文档后不继承旧锁定。音节筛选本身不改原始数字草稿。
- 仍走 `plan_pro → 私有严格 Rime → publish_pro → M1重排 → snapshot/revision/ID → lock_and_commit → take/claim/ack`。原有模糊音逻辑作用于展开后的合法拼音，总查询预算仍8条；精确歧义路径占满预算时不再追加模糊查询，显式锁定前缀且开启模糊音时保留最多4条精确路径，为模糊查询预留预算；锁定的首音节本身不再被模糊改写，仅展开后续音节。
- 各查询的解码结果轮转合并，最多28个解码词、整体最多32个扩展候选，防止首个歧义路径独占预算。T9候选消费的是原始数字长度；Undo恢复数字，而不是解码后的音节文字。
- 切换音节立即失效旧候选 revision 和 pending ticket，随后重新查询，不允许旧候选跨筛选提交。

这不是商业词频模型：8条路径是确定性有限召回，长串可能因剪枝漏掉用户所需路径；首音节筛选可缩小歧义。实际中文词句仍由现有私有严格 Rime 域解码。

## 2. Core 剪贴板历史

新增协议：`clipboard_add(text,sensitive)`、`clipboard_list`、`clipboard_pin(id,pinned)`、`clipboard_delete(id)`、`clipboard_clear`、`clipboard_paste(id)`；列表事件为 `clipboard_history(rows)`。所有操作均要求实验剪贴板开关开启、普通字段、当前原生可信证据以及无在途写入/Unknown 屏障。

- 默认且硬上限20条，每条最多4096 Unicode scalar；精确文本去重，重复导入刷新时间并前移，不丢置顶状态。置顶优先显示，满额只淘汰最旧非置顶项；全置顶时拒绝新增，绝不偷偷删除置顶项。
- 非置顶条目1小时过期，使用 Core 单调时钟；每次列表/增删/置顶/粘贴前清理。置顶免过期；取消置顶后仍受原有时间限制。清空包含置顶条目，ID不复用。
- **仅当前实验 owner 会话内存保存**，不落盘、不云同步、不从旧手机剪贴板历史导入；重新聚焦/owner销毁可能释放历史，置顶不意味着跨会话持久保存。此边界有意避免将敏感字段附近数据引入持久存储。
- 不添加系统剪贴板后台监听。Android通过显式“导入 / 剪贴板历史”操作读取，拒绝系统 `android.content.extra.IS_SENSITIVE` 标记；鸿蒙通过系统原生 PasteButton 明确授权导入，读取来源tag中的 sensitive/private/secret/password/credential 标记作为敏感元数据。
- Core wire 的 `sensitive` 必填；true直接拒绝。普通字段中也保守拒绝全数字、OTP/密码/凭据标记、累计含13位以上数字的内容及非法控制字符（保守规则可能误拒普通文本）。密码/未知/私密或撤权字段不列出、不导入、不粘贴；Core门禁发现隐私/可信证据失效时清空内存历史。UI不记录内容日志。
- **不能从任意无标记文本语义上证明它不敏感**。显式来源标记和保守规则不是通用DLP；用户不应导入无标记秘密。对无法识别的秘密不宣称完美分类，也不承诺 Rust String 安全擦除。
- Android原生实验历史列表、鸿蒙原生历史面板提供点击上屏、置顶、删除与全清。前端只持有Core返回的ID/显示快照，不以本地文字重新构造粘贴请求。
- `clipboard_paste` 复用 `daily_document → prepare_daily(Suggestion) → 唯一take/claim/ack`，校验当前宿主全文和选区，不增设直接 `commitText` / `insertText` 通道。空草稿才可粘贴；Unknown不重试、不允许后续写入越过屏障。

## 3. 简繁即时输出

`traditional` 为实验默认输出设置；`set_script(traditional)` 是当前会话即时切换。Android输入面板与鸿蒙实验设置都提供“简 / 繁”，允许保留草稿即时切换；持久默认配置仍沿用第十三批本机偏好方式。

- Core复用已有 `ferrous_opencc` 的本地 S2t/T2s 常用字词映射，缓存两个不可变转换器，没有新增依赖、网络请求或手机端词库改写。支持头发/干净/皇后等词级歧义，保留英文、emoji与未知字符；不承诺所有地区用语或不可逆多对一字形的完美往返。
- 转换发生在原有解码、重排、模糊惩罚之后；按显示结果去重。原始数字/拼音原文候选不被转换，剪贴板字面正文不被擅改。
- Core保留 `显示词 → 解码原词` 私有映射，Applied后的学习样本仍先验证原有scope/ack/隐私门禁，再使用解码原词建学习键。不会把繁体显示词写进原本的简体学习索引；Rime原始输入和词库不变。
- `set_script` 立即转换当前候选快照、推进revision并失效旧ticket/press；双端随后按原草稿重新查询。旧revision点击不能提交另一种字形或旧筛选结果。有在途事务或Unknown时拒绝切换。
- 范围是专业查询候选/自定义短语输出，不重写宿主已输入正文、原文候选、历史正文或现有下一词/滑行实验小词表。

## 4. 原生与默认门禁

Android新增配置Switch、原生九宫格和左侧可滚动音节栏、原生会话历史列表及即时简繁按钮；live owner释放/交出所有权时清理实验视图，不把T9或历史层留在旧键盘上。

鸿蒙只用ArkUI原生 Button/Row/Column/Scroll/PasteButton；使用API23兼容接口，不在 `AttributeModifier.applyNormalAttribute` 中调用 `instance.animation()`。`PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 均未修改。

## 5. 验证

新增Core测试覆盖数字预算、合法首音节与锁定、脚本转换、容量/去重/置顶/淘汰/过期/删除/清空/敏感拒绝；真实live reducer测试覆盖T9消费原码、繁体上屏但原词学习、简繁pending失效、剪贴板事务写入与私密字段拒绝。双端真实JNI/C ABI各新增3组协调器场景；Android新增Robolectric原生控件默认值、T9键与音节点击/脱离视图后旧点击拒绝。实际Rime联调新增数字展开、首音节筛选及简繁切换。

复现沿用前批工具环境；Cargo host target与SDK staging位于仓库外：

```bash
cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
cargo build -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
cargo build --locked
# 仓库根，设置真实host库、Kotlin/JUnit/JSON/TS工具路径
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# 实际Rime驱动按第十三批方式编译，使用一次性user目录
IME_PRO_RIME_LIBRARY=/path/to/test-engine.so \
IME_PRO_RIME_DATA=/path/to/public/rime-data \
IME_PRO_RIME_USER=/path/to/disposable-profile \
IME_HARMONY_LIVE_LIBRARY=/path/to/libopenless_harmony_host.so \
python3 scripts/test-ime-pro-real-rime.py
# Android，完整JDK21 + SDK
cd openless-all/android
./gradlew :app:testDebugUnitTest --offline
# 鸿蒙独立staging（compatibleSdkVersion=23）
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug default@CompileArkTS --no-daemon
# 仓库根
rustfmt --check --edition 2021 openless-all/app/crates/openless-core/src/{ime_fourteen,ime_pro,ime_learning,ime_host_bridge,ime_live_host/pro_tests}.rs
git diff --check
```

### 最终源码验证结果

| 检查 | 结果 |
| --- | --- |
| `cargo test -p openless-core --locked` | **2275通过、0失败、12忽略**，包含T9锁定/取消清理、模糊预算与原词学习测试 |
| Android / 鸿蒙 Rust `--locked` | **141 / 9通过**；双端host库最终源码重新构建通过 |
| 真实 Rust JNI + Kotlin coordinator | **20个测试方法通过**，新增T9/即时简繁/剪贴板3组 |
| 真实鸿蒙 Rust C ABI + TS coordinator | **25场景通过（13原有 + 9专业 + 3本批）** |
| 实际Rime + 实际Core C ABI | **通过**：保留四双拼方案/严格域隔离等场景，新增 `64426`、`ni`音节筛选与 `汉语↔漢語` |
| Android完整Gradle / Kotlin与Java编译 | **462总项，442通过、20专用JNI skip**；20项已在上述真实JNI单独运行通过 |
| Robolectric实际InputConnection/候选/设置/T9 | **9项通过**，包含于Gradle总项 |
| 鸿蒙 ArkTS SDK `default@CompileArkTS` | **通过**，独立staging `compatibleSdkVersion=23`，SDK26编译器 |
| Kotlin适配器 / 灰度绑定合同 | **13 / 5项通过** |
| 双端20故障后端、ArkTS controller、N-API C++ | **通过** |
| Harmony IPC audit `--check` | **通过**（108/210，无新增Web IPC） |
| 本批IME Rust模块 `rustfmt --check` / `git diff --check` | **通过**；不将既有全仓库格式债务宣称为已修复 |

最终日志保存在仓库外 `/data-win/openless-cache/agent/scratch/ime14-validation/`。Android Rust host及SDK仍有既有unused/弃用/syscap告警；不宣称零告警。SDK编译、确定性编辑器联调不等同于手机真机验收或已签名APK/HAP交付。
