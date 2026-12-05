# IME 第十三批：中文专业功能与高频短语

仅 Android / 鸿蒙，延续 PR #1544 / `feat/ime-tx-foundation`。默认灰度仍关闭；不涉及 iOS，不新增 Web UI 或 Web IPC。前置：[第十一批 live owner](ime-core-phase-eleven-frontend-integration.md)、[第十二批日常交互](ime-core-phase-twelve-ux-enhancements.md)。

## 1. 双拼引擎与唯一候选闭环

新增 `ime_pro.rs`，支持 `full`、`flypy`（小鹤）、`natural`（自然码）、`microsoft`、`sogou`。映射是 Core 本地纯函数，不依赖前端把双拼当全拼猜测。

- 声母 `zh/ch/sh` 对应 `v/i/u`；韵母映射按方案区分，按合法普通话音节表排除不成立的声韵组合。支持 n/l 的 ü（键盘 v）、j/q/x/y 的 u/ü 常用写法。
- 小鹤/自然码零声母：单字母重按（aa/ee/oo），二字母按原拼写，ang/eng 用首字母加对应韵母键；同时接纳 Rime 方案的零声母兼容别名。
- 微软/搜狗零声母主编码使用 o 前缀，例如 a→oa、ai→ol、er→or、o→oo；微软兼容 Rime 的 aa/ee 等别名。微软/搜狗 `ing=;`、`ü/uai=y`，不要混同为自然码的 `ing/uai=y`。
- 例如“你好”：小鹤 `nihc`，其余三种 `nihk`，Core 均输出 `ni'hao`。自然码、小鹤“冰”的尾键分别 y/k，微软/搜狗为分号。
- 每个完整双键生成合法音节，最多保留 4 条歧义路径、最多 32 音节；奇数键/非法组合不伪造转换，只保留原文。仅转换小写 ASCII 编码，英文、大小写、混合文本不被强制汉化。
- 微软/搜狗的分号判定在双端 FIFO **处理时**进行，不在 UI 入队前读取过时草稿长度。仅中文、非 literal 草稿、合法编码且位于第二键时将 `;`/`；` 当编码键；其余仍走第十二批标点事务。

映射核对参考：[Rime 小鹤](https://github.com/rime/rime-double-pinyin/blob/master/double_pinyin_flypy.schema.yaml)、[自然码](https://github.com/rime/rime-double-pinyin/blob/master/double_pinyin.schema.yaml)、[微软](https://github.com/rime/rime-double-pinyin/blob/master/double_pinyin_mspy.schema.yaml)、[搜狗零声母/键位](https://baike.baidu.com/item/搜狗双拼/7587355)。没有引入整份第三方 schema；表内是键位事实及合法音节数据。

### 新的原生可信协议

```text
普通字段捕获 / refresh_context
 → configure_pro（空草稿、完整 native 证据）
 → plan_pro(scope, original input, english)
 → Core 预留原始 CandidateRequest，返回一次 ticket + 至多8个完整查询
 → 双端独立私有 Rime 域依次解码（不并行覆盖 coalescing decoder）
 → 每个候选回放、实际试选，只有 label==commit 且 input为空才接受
 → publish_pro(ticket, results, 本地 Gregorian clock)
 → Core 校验原 scope/文档/原始 raw / reservation，M1 重排及受控扩展
 → 原有 snapshot revision / ID → lock_and_commit → take/claim/ack
```

Core 决定候选 ID、次序与 consume_end，前端不再用解码后的全拼长度生成消费区间。双拼 `nihc`→你好消耗 **4 个原始按键**，而不是 `ni'hao` 的 6 scalar；Undo 仍恢复 `nihc`，随后使用同一配置重新查询。正常显式选择沿用 LearningStore / RejectionMemory 的门禁与已确认提交学习闭环。

`plan_pro` 的 ticket 绑定最初的预留，不在回包时重建。refresh/撤权后的上下文变化清掉 pending；旧 ticket 不得消费新的 pending。只保留一个 pending，结果每查询最多16项、合并最多28个解码项，整体最多32个转换候选。超过128 scalar的本地草稿不做专业拼音查询，仍可按原文确认。没有手机编辑器上的第二条直接 commit/insert 写入路径。

## 2. 模糊音：独立分组、受限展开与惩罚

`fuzzy` 是跨端一致的 10 bit mask，从 bit0 到 bit9：

| bit | 对应组 |
| --- | --- |
| 0–4 | z/zh、c/ch、s/sh、l/n、f/h |
| 5–9 | an/ang、en/eng、in/ing、ian/iang、uan/uang |

- 全部默认关。按音节的**完整声母或完整韵母**双向替换，不把 an/ang 开关偷偷套到 ian/iang、uan/uang。
- 复用现有 `ime_context_prediction::segment`，以合法音节为有限词项、0 个邻键替换、131072 edge预算分段。带显式音节边界的双拼结果直接校验边界；真正的中文词句切分仍由原来的私有 Rime script translator完成。
- 每条新增查询只改一个音节的一组；含精确查询在内最多8条。不做整句各位置的笛卡尔积，也不对 URL、大写/混合标记进行模糊改写。
- Core 私有 ticket 保留 cost，前端只收到查询文字，不能在发布时把模糊候选伪装成零惩罚。
- `penalty` 范围100–5000、默认800，100单位对应一个 M1 score point。先沿用原 M1 的本地词频/拒绝信号，再扣惩罚；扣分后不高于原文的模糊项丢弃。精确结果在模糊项之前；高权重会更保守，但已授权的强个人词频仍可能补偿部分扣分。

### 必须隔离旧 Rime 模糊补丁

旧 `OpenLessRime.applyFuzzyPinyin` 会修改 learning 和 private 两份 schema；直接复用 private 会让新模糊开关无法关闭旧模糊音。本批新增 **`create_exact`** 原生操作：

- 仅 experimental live decoder 使用；旧 `create(private/learning)`、旧部署列表和旧设置不改。
- 第一次实际启用时才在 app 的 Rime user 目录生成/部署固定的严格 schema；独立 **`openless_pinyin_exact` prism**，只共享只读公开词表，不重写 legacy prism。
- 禁用用户词典学习、上下文建议、Rime 内置 correction 和 completion；Core 的受控展开是新增模糊查询的唯一来源。这个实验域因此不是“旧 schema 的补全质量完全不变”的承诺。
- 不在旧二进制上用 `create(...,"exact")` 静默退回 private；旧库不识别新操作时失败为原文候选，不冒充模糊开关已生效。必须一起重建移动端 Rime bridge、Rust、N-API/JNI 和应用。
- 本轮真实词库联调还修正 live decoder 的展开候选选择：使用既有 `select_absolute`，不能对已展开的16项用当前 Rime 小页的 index，否则超过小页范围会使整次解码失败。只改实验 decoder，不改旧候选选择。

## 3. 低干扰 Emoji 联想

- `emoji` 默认 false。基于当前优先词/触发词的有限确定性词表，例如你好/hello→👋、谢谢→🙏、生日→🎂、开心→😊、咖啡→☕。
- 作为普通转换候选末尾追加，绝不放到精确中文候选前；只有 Emoji、没有词候选时，原文仍 preferred。自定义短语有优先结果时不根据另一条无关候选联想 Emoji。
- 同一 Core snapshot、revision、ID、全文覆盖消费与事务上屏；不绕过选区保护，不靠 UI 索引猜测提交。
- 密码、未知/私密编辑器在 Core plan/extras 之前拒绝，两端普通字段准入保持原契约。不读取剪贴板/短信，不上传触发词；不是网络 Emoji 模型或商业全词库质量承诺。

## 4. 自定义短语与动态日期/时间

- `templates` 默认 false；开启后原始完整草稿 `rq`→`YYYY-MM-DD`，`sj`→`HH:mm`。双端以本地时区提供 Gregorian 时钟数值，Core 校验合法日期及1970–9999年/时分范围，统一格式化。
- 自定义 `trigger` 为1–24个小写 ASCII/数字/下划线，精确匹配整份草稿；最多64条、同名拒绝、每条模板最多512 scalar。自定义条目优先于内置 rq/sj。
- 模板只支持 `{date}`、`{time}` 和字面文本/换行；未知花括号、非法控制字符拒绝，不运行脚本、路径、网络请求或任意格式表达式。
- 日期/时间在候选发布时计算，展示的是那次查询的快照，不是后台持续变化的时钟。需要新时间时重新触发查询；不会在用户点击旧 revision 时偷偷改变显示过的正文。
- 自定义触发会优先显示；若与合法拼音/双拼编码重合，只有用户显式保存/启用后才覆盖，原文仍可选。若要保留 `sj` 等编码的中文首选，应关闭内置模板或调整自定义缩写。
- 最终仍是普通候选 Commit，经过唯一 take/claim/ack；支持非空选区、Unicode 与现有 Undo，不直接粘贴到系统编辑器。学习是否发生仍受既有显式学习开关和 Applied 门禁约束。

## 5. 原生设置与隐私边界

### Android

`OpenLessKeyboardSettingsActivity` 的实验区增加原生 Spinner、10组 Switch、惩罚 SeekBar、Emoji/日期 Switch、短语多行编辑与保存/清空。专用 `ime_actor_pro` JSON 偏好，不读写旧 `RimeFuzzyPinyin` 设置；回到普通输入框、创建新 live owner 后生效，不在有在途写入/Unknown 时抢换 owner。

### 鸿蒙

`InputMethodPanel.ets` 的原生实验设置增加方案循环、10组独立按钮、惩罚档位100/800/2000/5000、Emoji/模板开关。更改要求现有 owner idle、无 Unknown，然后关闭旧 owner 并以新配置准入；有草稿则明确拒绝改动，不丢草稿。

自定义短语通过系统原生 **PasteButton** 显式授权导入，每行 `缩写=展开文本`，支持 `\\n`、Windows CRLF，整份校验后替换；另提供清空按钮。没有在输入法自身嵌入网页或不可可靠自输入的 TextArea。用户可在普通编辑器编辑后导入；导入只写实验配置，不自动插入宿主字段，不进入旧剪贴板历史。私密/未验证字段禁止新导入读取。

配置中自定义短语属于**用户显式保存的本机配置**，不是自动学习，当前以应用偏好明文保存，不上传/不加入同步。学习清除不等于删除自定义短语，使用专门清空/保存空列表。actor 内 pending 草稿/配置随实例释放；不承诺 String 安全擦除或手机完整数据加密。默认灰度和新增功能开关均保持关闭，不扩大普通字段读回预算。

鸿蒙所有新增 UI 为原生 ArkUI API23兼容调用；未在 AttributeModifier.applyNormalAttribute 调用 instance.animation。`PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets` 未改。未涉及 iOS。

## 6. 验证与可复现方式

- Core：方案 golden/零声母与 ü 别名 roundtrip、10组独立模糊与预算、隐私、配置/模板边界；live mailbox 测试覆盖原码消费、学习、Undo原码恢复、惩罚/精确优先、模板/Emoji、stale ticket 不吞新计划、私密 proof 撤权。
- 真实 JNI + Kotlin：原13测试方法之外新增4个方法（包含9个专业场景），不把 Gradle 中因缺少host库的 skip 当作真实联调。
- 真实鸿蒙 C ABI + TS：13原有 + 9专业场景，使用真实 Rust registry/事务/claim，只注入 OS 编辑器及确定性解码。
- **额外真实 Rime + Core C ABI**：编译实际 `mobile-ime/rime_engine.cpp`、链接真实 librime1.17及真实公开词表；故意安装 legacy 模糊补丁，验证严格域不受污染、不修改 legacy prism，4方案实际解码、惩罚、Emoji、动态短语 grant。不是靠伪造JSON宣称拼音可用。test-only finalize helper不进入手机生产库。
- Android 原生设置增补 Robolectric 保存、分组、默认值、重复触发拒绝与清空测试；此前的真实 InputConnection/顶条测试继续保留。

```bash
cd openless-all/app
cargo test -p openless-core --locked
cargo test -p openless-harmony-host --locked
cargo build -p openless-harmony-host --locked
cd ../android/rust
cargo test --locked
cargo build --locked
# 根目录，环境沿用第十一/十二批真实 host 库、Kotlin/JUnit/JSON/TS 路径
bash scripts/test-ime-live-integration.sh
bash scripts/test-ime-actor-adapters.sh
# 实际 librime 开发头/库及公开词表；user必须是一次性测试目录，不能用个人profile
c++ -std=c++17 -O1 -fPIC -shared -Wall -Wextra -Werror -Wno-missing-field-initializers \
  -I/path/to/librime/src openless-all/app/mobile-ime/rime_engine.cpp \
  scripts/tests/ime-pro-rime-driver.cpp /path/to/librime.so.1 -o /path/to/test-engine.so
IME_PRO_RIME_LIBRARY=/path/to/test-engine.so \
IME_PRO_RIME_DATA=/path/to/public/rime-data \
IME_PRO_RIME_USER=/path/to/disposable-profile \
IME_HARMONY_LIVE_LIBRARY=/path/to/libopenless_harmony_host.so \
python3 scripts/test-ime-pro-real-rime.py
# Android：实际SDK + 完整JDK21
cd openless-all/android
./gradlew :app:testDebugUnitTest --offline
# 鸿蒙独立SDK staging，compatibleSdkVersion=23
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=debug default@CompileArkTS --no-daemon
# 根目录
rustfmt --check --edition 2021 openless-all/app/crates/openless-core/src/{ime_pro,ime_host_bridge,ime_live_host}.rs
git diff --check
```

### 最终验证结果

| 检查 | 结果 |
| --- | --- |
| `cargo test -p openless-core --locked` | **2269通过、0失败、12忽略**（最终源码完整重跑） |
| Android / 鸿蒙 Rust `--locked` | **141 / 9通过**；双端host库重新构建通过 |
| 实际 Rust JNI + Kotlin coordinator | **17 个测试方法通过**（新增4方法中包含9个专业场景） |
| 实际鸿蒙 Rust C ABI + TS coordinator | **22场景通过（原13 + 专业9）** |
| 实际 Rime1.17 + 实际 Core C ABI | **通过**：四方案你好/中国/谢谢、strict不受旧模糊补丁污染、legacy prism不变、模糊惩罚、Emoji、动态短语grant |
| Android完整 Gradle单测 / Kotlin与Java编译 | **458总项，441通过、17个专用JNI skip**；这17个已在上述真实JNI单独实际运行 |
| Robolectric实际InputConnection/候选/设置 | **8项通过，含于Gradle总项** |
| 鸿蒙 ArkTS SDK `default@CompileArkTS` | **通过**，staging compatibleSdkVersion=23，SDK26编译器 |
| Kotlin适配器 / 绑定灰度合同 | **13 / 5项通过** |
| 双端20故障后端、ArkTS controller、N-API C++ | **通过** |
| 真实Rime C++编译 | **通过**，`-Wall -Wextra -Werror -Wno-missing-field-initializers`（仅豁免Rime头文件既有零初始化宏告警） |
| Harmony IPC audit `--check` | **通过**（108/210；无新增Web IPC） |
| IME Rust `rustfmt --check` / `git diff --check` | **通过** |

复查全408音节映射时，测试发现小鹤漏了 `uo→o` 与 `ie→p`，均已补齐；不是只用“你好”单词冒充完整映射。最终 golden 测试逐方案遍历全部音节编码/解码roundtrip，真实Rime联调也增加“中国”和“谢谢”。既有全库 `lib.rs` 模块顺序和无关语音/风格模块的格式债务仍保留，本表格式通过仅指本批IME模块，不宣称全仓库格式全绿。Android Rust host、Android SDK及鸿蒙SDK仍有既有unused/弃用/syscap告警。

不把源码接线/host联调/SDK编译等同于手机真机、时延矩阵、商业级词库覆盖或已签名 APK/HAP 交付。
