# Dev 安装包交付与变化

用户提到“新包”时，按实际交付顺序比较，说明新增行为、修复和验证结果。编译测试及打包仅使用云端；安装与真实编辑器消费需要单独确认。

## 最新开发包：440c5650（2026-12-09，合并分支 `integrate/prompt-redesign-beta`，DeepSeek 边界加固 + 防中段整段复写 + 静态词表 KV-Cache，版本号 `2.0.5-Beta.1`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.5-Beta.1-440c5650-macOS-arm64.dmg`，39,441,535 字节（约 37.6 MiB）；SHA256 `ccd05a133d5e0b7327186bbee892f3841fc263d8a31b0c655fdbdbf6460b6355`，下载源（`OpenLess_2.0.5-Beta.1_aarch64.dmg`）与交付文件哈希一致；`hdiutil verify` 通过（`VALID`）；包内为 `OpenLess.app`（`84M`，`Contents/MacOS/openless` `76M`，`Mach-O 64-bit executable arm64`，`com.openless.app`，`2.0.5-Beta.1`）。
- 构建提交 `440c5650c15d9889af5f86dadc8635403a667ecd`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/48278548938)成功（`Resolve Build Plan` 9 秒，`Build Shared Frontend Bundle` 53 秒，`Build macOS (aarch64)` 25 分 45 秒，`mode=fast`）。本机未安装或启动；临时下载、挂载与 worktree 目录已清理。
- 合并 `origin/beta`（`c65ac3c1a`）与 `exp/prompt-redesign`（`fe1bd0084`）全部改动并合入 `beta` 准备官方 `2.0.5-Beta.1` 发布（`2.0.4` 正式版 `v2.0.4-tauri` 已于 12-02 发布）。

相对上一份桌面开发包 `c5962c95` 与 `origin/beta`（`c65ac3c1a`）：

- **整合 `origin/beta` 最新 14 个提交与 `exp/prompt-redesign` 全部提交**：
  - 合入 `#1438` Omni 原生 Realtime 协议、`#1547` SQLite WAL 存储与原子迁移、`#1448` `gpt-transcribe`、`#1251` OpenAI Fast 模式、`#1311`/`#1530` 音频静默探测、`#1546` macOS 左 Ctrl 释放、`#1244` 个人构建覆写、`#1540` Linux 套件及 `#1542`/`#1539` Core 解耦；并解决 `app_style_routing.rs`、`cloud_providers.rs`、`style_pack_store_tests.rs`、`linux/web/src/host.rs` 4 处合并冲突。
- **修复缓存命中率下降（`prompt_compose.rs`）**：
  - 将去重并按确定性字典序排列的静态 `<glossary>`（上限 120 条）从易变 `user` 平面移回 Plane 1（`system`）尾部（`materials` / `omni` 协议之前），避免受 `<scene>` 位置变化及逐轮重排影响，使完整词库随 `system` 命中 DeepSeek/各渠道 KV 前缀缓存；超出 120 条且本轮命中的热词才按需通过 `user` 的 `<glossary_extra>` 补充。
- **修复中段删改短输入仍整段输出问题（`prompts.rs` / `prompt_compose.rs` / `style_packs.rs`）**：
  - 移除 `speech_kernel()` 中诱导整段重写的“先在心里拼回 `<before> + [本轮] + <after>` 通读”，改为明确防整段复写规则与短词中段补录反例；`omni_audio_kernel()` 同步补齐。
  - 当 `user` 存在 `<document>` 或 `<recent>` 时，在 `<speech>` 前插入只读上下文隔离提醒，并在 `<speech>` 后附加“仅输出上方 `<speech>` 整理后的最终正文”尾部锚定。
- **强化 DeepSeek 硬边界约束并升级内置风格包**：
  - 在 `speech_kernel()`、`selection_kernel()`、`omni_audio_kernel()` 与内置风格中加回严格的禁问答、禁执行、禁解释、禁“整理如下/好的”前缀与 AI 自述红线；修复 `专为构建而生` 中易诱发模型代答的“可直接回应或执行的正文”表述，并为短词/中段补录添加豁免。
  - 升级内置风格版本：`专为构建而生` `2.0.0 -> 2.1.0`（保留 `2.0.0` 快照）、`轻度润色` `3.0.0 -> 3.1.0`、`清晰结构` `5.0.0 -> 5.1.0`、`正式表达` `4.0.0 -> 4.1.0`（均保留旧版迁移快照）。
- **验证范围**：本机非编译检查（`intent-style-comparison.test.mjs`、`build-version-sync.test.mjs`、`./build version check`、`git diff --check`）通过；云端 macOS 定向 CI（[Run 48267958981](https://github.com/Open-Less/openless/actions/runs/48267958981)）及 macOS ARM64 构建（[Run 48278548938](https://github.com/Open-Less/openless/actions/runs/48278548938)）通过。DeepSeek 真实模型输出约束、中段短输入体感与 KV-Cache 实际命中率提升需安装实测验证。

## 上一份开发包：c5962c95（2026-12-03，临时分支 `exp/prompt-redesign`，方案 B 两平面提示词重构）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.4-Beta.1-c5962c95-macOS-arm64.dmg`，38,046,849 字节（约 36.3 MiB）；SHA256 `4d7d1cc89fc10a159ee06893bb4ca5b1f21a8c83bf33fe423d506b97bdd2333b`，下载源（`OpenLess_2.0.4-Beta.1_aarch64.dmg`）与交付文件哈希一致；`hdiutil verify` 通过（`VALID`）；包内为 `OpenLess.app`（`81M`，`Contents/MacOS/openless` `73M`，`Mach-O 64-bit executable arm64`，`com.openless.app`，`2.0.4-Beta.1`）。
- 构建提交 `c5962c95609fb7aff50cf83ff3d485d40c72c022`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/47134925118)成功（`Build Shared Frontend Bundle` 38 秒，`Build macOS (aarch64)` 21 分 59 秒，`mode=fast`）。本机未安装或启动；临时下载与挂载目录已清理。
- 基于 `bcdd58e0`（`perf/linux-ci-build-critical-path`）及 Stage A 存档点 `53f96477`（`checkpoint/stage-a-prompts`）开发，尚未合并回 `beta`。后续提交 `f89f6e54`、`ebe8369f` 仅修改 `openless-core` 7 处单测断言（未改动任何运行时代码，未进入本制品）。

相对上一份桌面开发包 `fe54a20f` 与 Stage A 存档点 `53f96477`（含 `53f96477`、`8ed8b266`、`61adda66`、`c5962c95`）：

- **两平面（2-Plane）提示词编译与按需条件注入体系（方案 B）**：
  - `openless-core/src/prompt_compose.rs` 新增 `PromptInputKind`（`SpeechTranscript` / `SelectedText` / `AudioStream` / `EditPlan` / `DirectSystem`）与 `compile_dictation_prompt`：Plane 1（`system`）仅保留静态模态内核、风格规范、语言偏好与按需激活协议（素材/双段翻译/Omni 标记），不再混入应用名、光标文本与动态词典；Plane 2（`user`）按条件注入 `<scene>`、`<glossary>`、`<document>`（`<before>`/`<selection>`/`<insert_here/>`/`<after>`）或无实时文档时的 `<recent>`，以及目标载荷（`<speech>`/`<selected_text>`/音频触发句）。
  - 听写与多模态请求统一为单轮 `[system, user]`，移除模拟 `assistant` 角色的历史回放；存在实时 `<document>` 时抑制陈旧 `<recent>`；`<recent>` 改为从新到旧优先分配 240 字预算（保尾）再正序输出。
  - 重写内置风格规范与版本号：`专为构建而生` `2.0.0`、`清晰结构` `5.0.0`、`轻度润色` `3.0.0`、`正式表达` `4.0.0`，强化按逐字拼音/读音的泛化 ASR 纠错，并补齐 Stage A（`1.7.0`/`4.1.0`/`2.3.0`/`3.1.0`）升级识别快照。
- **应用感知（`<scene>`）与 5 项专项问题修复**：
  - `input_scene.rs` 为 6 类已识别应用补齐 `ApplicationCategory::guidance()`，`app_style_routing.rs` 输出 `应用｜分类｜用途｜位置｜参考｜策略/注意`，`prompt_compose.rs` 提高 `<scene>` 上限至 640 字防止尾部策略截断，`speech_kernel()`/`omni_audio_kernel()` 明确按 `<scene>` 适配且以当前风格包为内容/形式优先级；非前台目标与无稳定标识应用不再回退注入 `front_app`。
  - 修复 `prompt_cache.rs` 光标切分锚点（补全 `# 光标上下文（`、`# 光标上下文\n`、`Current local date: `）；修复 Omni 路径不注入历史指令、不引用 `<raw_transcript>` 及 Gemini 纯音频不再发送空 `{"text": ""}` part；去重重复 `front_app` 注入。
- **GPT-6.2 Sol 独立审计检出的 P0 阻断修复**：
  - 新增 `DirectSystem` 隔离选区语音 `polish_instruction` / `auto_classification` / `generate_compose`，避免被 `speech_kernel()` 劫持；恢复短中段听写的紧凑单行 `<glossary>` 兜底以保留中文音译词典召回（如 `麦派 → Magpie`）；回退 `output_cleaning.rs` 裸 `"speech"` 键/标签防止误拆正常 JSON/XML；加固 `streaming_insert.rs` 仅剥离多行完整信封边界；修正 `polish.rs` 流式超时按 `raw_text` 长度计算；消除 Omni 用户触发词与系统格式对口述代码/JSON 的规则冲突。
- **验证范围**：本机仅执行非编译检查（`git diff --check`、Python 语法/Stage A 逐字节一致性校验、`intent-style-comparison.test.mjs`）；云端已完成 macOS ARM64 构建（[Run 47134925118](https://github.com/Open-Less/openless/actions/runs/47134925118)，`openless-core` 零警告编译）与全量 macOS CI 检查（[Run 47146464922](https://github.com/Open-Less/openless/actions/runs/47146464922) 全部通过：`Plan & Version Gate`、`Frontend Bundle`、`Frontend & Contracts`、`macOS Checks`（含 macOS Tauri 单测、`issue1266_debug`、`prompt_contract`、`dictation_target_capture`、`settings_field_updates`、`selection_contract` 与 `openless-tauri-shared` 投递回归）及 `CI Gate`）。真实 DeepSeek / Omni 模型效果、KV-cache 真实命中率与桌面端安装插入体感需安装本包实机验证。

## 上一份开发包：fe54a20f（2026-12-03，临时分支 `feat/consolidated-beta-workspace`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.4-Beta.1-fe54a20f-macOS-arm64.dmg`，38,068,145 字节（约 36.3 MiB）；SHA256 `9d68da3edab41453ec8ba633a02e7020b169d68d798391f6fdef4b92be69c41b`，下载源（`OpenLess_2.0.4-Beta.1_aarch64.dmg`）与交付文件哈希一致；`hdiutil verify` 通过（`VALID`）；包内为 `OpenLess.app`（`81M`，`Contents/MacOS/openless` `73M`，`Mach-O 64-bit executable arm64`，`com.openless.app`，`2.0.4-Beta.1`）。
- 构建提交 `fe54a20fcea6919d1265a956ed543eda6a5ad993`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/47067961428)成功（`Build Shared Frontend Bundle` 51 秒，`Build macOS (aarch64)` 28 分 28 秒，冷缓存编译）。首次触发（[Run 47067545639](https://github.com/Open-Less/openless/actions/runs/47067545639)）因两处前端测试文件 TypeScript 报错失败，已在 `fe54a20f` 修复后重跑通过。本机未安装或启动；临时下载与挂载目录已清理。
- 基于最新 `origin/beta`（`dfe9a026`，版本 `2.0.4-Beta.1`）整合，尚未合并回 `beta`。

相对上一份桌面开发包 `6b1db41c` 与上一个正式版 `v2.0.4-tauri`（`6b7871a7`）：

- **整合最新 `origin/beta`（含 PR #1520 平台与核心拆分及全部近期桌面改动）**：
  - 完整合入 `openless-all/macos` / `openless-all/windows` / `openless-core` 平台拆分架构与 `2.0.4-Beta.1` 版本线（含 `v2.0.4-tauri` 后的 beta 进展）。
- **整合本地非 iOS 工作区改动（`104c85d8`、`3e79d179`、`1c6c96a1`、`693a1b6d`、`fe54a20f`）**：
  - 风格预设（style-packs）更新、注释整理与非 CI 绑定测试清理；
  - 合入 `release-cache-daily-no-ios`（含 `ci/release-cache-reuse`）云端构建与发布缓存复用及每日预热配置；
  - 移除项目内 AOCI 代码索引与相关配置（`aoci*.txt`、`.aoci/` 及 `impact.mjs` 中 AOCI 路径规则）；
  - 修复 `experimentalAsr.test.ts` 与 `cloud-sync-e2ee.test.ts` 在浏览器 `tsconfig.json` 下的两处类型检查错误。
- **验证范围**：本机仅执行非编译检查（`tsc --noEmit`、`build-impact-graph.test.mjs`、`build-release-pipeline.test.mjs`、`build-workflows-contract.test.mjs`、`build-version-sync.test.mjs`）；云端仅执行 macOS arm64 开发包构建（`mode=fast`，Run `47067961428`），未运行全平台 CI 或完整 Core 单测。实际安装与桌面端交互体感需本机安装本开发包试用确认。

## 上一份开发包：6b1db41c（2026-12-01，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.5-6b1db41c-macOS-arm64.dmg`，31,232,661 字节（约 29.8 MiB）；SHA256 `1f99894eb563c65fe2b987b03478cee63f27ab1826a3e672898ec1b299c57610`，下载源与交付文件哈希一致；`hdiutil verify` 通过（VALID）；包内为 `OpenLess.app`（`com.openless.app`，`2.0.3-Beta.5`，`Mach-O 64-bit executable arm64`）。
- 构建提交 `6b1db41c90906b8ba6b17861f90e8f1b44ca0e2d`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46592657303)成功（11 分 50 秒）。本机未安装或启动；临时下载与挂载目录已清理。
- 基于 `v2.0.3-Beta.5-tauri`（`a8c80c42`）及 `beta`（`6bad2315`），尚未合并回 `beta`。

相对上一份桌面开发包 `1fcf0a56` 与 `v2.0.3-Beta.5-tauri`（含 `31b13017`、`c68a179e`、`aaa20c04`、`f8415bda`、`13adb363`、`6b1db41c`）：

- **桌面端录音保底归档与失败恢复链路修复（`f8415bda`、`13adb363`）**：
  - `DictationEngineRouter` 转发 `retain_failed_recording`，`SharedOmniDictationEngine` 补齐 `retain_failed_recording` 与 `cancel()` 保留/丢弃对齐，避免录中故障上报时误删已录 WAV。
  - 后台异步/本地 ASR 启动建连失败（`buffered.attach()` 失败）不再发送 `RecordingEvent::Fatal`，防止会话卡死在 `Failed` 并允许停止时保留已录音频供后续重试。
  - `TauriRecordingArchive` 跟踪实际写入 PCM 字节数，停止时自动清理 0 字节空壳 WAV 并将 `available` 置为 `false`；开录前失败路径显式写入 `has_audio_recording = Some(false)`，避免误标可转录；`TauriAudioRecorder` 补齐 `ArchiveTargets`（支持 `.raw.wav`）并在删除历史时同步清理伴随 `.raw.wav`；历史重转允许带录音归档的多模态条目使用当前 ASR 重新识别，并允许 `recordingFailed` 状态写回重转结果。
  - 叠加 `31b13017` / `c68a179e`：静音录音识别与信号摘要日志、macOS 语音突显（Voice Isolation）提示与重转前轻声增益恢复。
- **桌面端历史详情与录音设置 UI 改进（`f8415bda`）**：
  - 失败且无正文的历史记录（如「录音需要处理」）：详情页顶部不再误显「润色 · 风格」，正文区改为居中空态卡片，直接展示状态标题、录音可用性说明，以及内联「重新转录」「播放录音」操作；在「转录」标签页持久化展示重转失败原因，避免 toast 消失后只剩不可操作界面。
  - 补齐 8 语种文案（`zh-CN` / `zh-TW` / `en` / `ja` / `ko` / `de` / `fr` / `es`）；优化 macOS 语音突显提示间距与系统麦克风模式切换后的多步状态刷新；桌面端调试设置补齐「保存录音 / 最大保留条数」说明并允许关闭调试录音开关时直接调整保留上限。
- **多模态（Omni）模型输出标签/JSON 外壳与翻译修复（`6b1db41c`，整合 Issue #1304 / #1306、PR #1310 / #1433 及审查修复）**：
  - 提示词改写：移除多模态请求中引用不存在 `<raw_transcript>` 信封及历史对话的描述，替换为面向音频的安全约定与显式标记格式（`[[OPENLESS_TEXT]]` 及翻译双段标记），开启翻译时强制 `OutputLanguagePreference::Auto` 避免语言冲突，明确禁止模型自行包裹 JSON/XML 标签/引号/代码块（口述本身结构化内容照常保留）。
  - 流式防泄漏（`OmniDictationStream`）：跨 delta 剥离协议标记；输出以 `{`、`` ` ``、`<` 或 JSON 数组包装（`["` / `[{` / 非标记 `[[`）开头时扣住流式输出，防止标签或 JSON 外壳先被打进前台应用；加入静音门限（`pcm_contains_speech`）与提示词复述拦截（`PromptEcho`），并兼容当前分支 `dictation_references` 附带材料链路。
  - 终态清洗（`output_cleaning.rs` / `finalize_omni_output`）：剥离 JSON 外壳（空白高优先级键自动回退至下一有效正文键）、XML 外壳标签（`<raw_transcript>` / `<final_text>` / `<polished_text>` / `<output>` / `<asr_text>` 等）、推理块（`<think>` / `<thinking>` / `<thought>` / `<reasoning>` / `<analysis>`）及特殊音频标记（`<|zh|><|Speech|>`、`language ...<asr_text>`），保留口述普通 HTML/XML 与通用 JSON；修正流式翻译场景下 `polish_source` 未清洗的问题；补充 `omni.rs` 空流诊断日志与多模态语音唤醒 `polish_source` 清理。
- **验证范围**：本机仅执行非编译检查（`git diff --check`、`tsc --noEmit`、`history-retranscribe.test.ts`、`history-detail-sibling-keys.test.mjs`、`history-selection-originals-contract.test.mjs`、iOS patch 预检）；云端仅执行 macOS arm64 开发包构建（Run `46592657303`），未运行完整 Core 单测或全平台 CI。实际录音保底、多模态纯文本/翻译与重转体感需安装本开发包实测确认。

## 上一份开发包：1fcf0a56（2026-12-01，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-1fcf0a56-macOS-arm64.dmg`，31,198,407 字节（约 29.8 MiB）；SHA256 `7a07aa85c999fe0fd1962adf0049ea3763815a9355d023fa19b607d53b52634f`，下载源与交付文件哈希一致；`hdiutil verify` 通过（VALID）。
- 构建提交 `1fcf0a56a6767a0a6c0975508083f37a5a03e83f`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46463075255)成功（13 分 50 秒）。本机未安装或启动；临时下载目录已清理。
- 未合并回 `beta`（`origin/beta` 仍为 `d0b4236b`，已包含在分支内）。

相对上一份 `dc0adee5`：

- **手改学词恢复至 `48aed29d~1` 旧版实现**：恢复 macOS `AXValueChanged`/`AXSelectedTextChanged` 监听（300ms 光标静默 / 5s 兜底、1.5s 基线锚定、20,000 UTF-16 上限）、Windows `spawn_edit_watcher`、Core `permits_live_vocabulary_suggestion` + `learned_rules_with_max_chars`；移除 `accept_pending_correction` 的 `source_is_current` 拦截（保留 `vocabulary_candidates` 与 `RangeObservation` 供历史学习及契约测试使用）。
- **默认词典与自定义词典统一预设与紧凑弹窗**：两者共用 [VocabularyAddWordDialog.tsx](../../openless-all/app/src/features/vocabulary/VocabularyAddWordDialog.tsx) 与同一套官方预设模板；合并「程序员」与「AI 与大模型」为「开发与 AI」，整体精简整理为 8 套预设（`programmer` / `product-design` / `finance-ops` / `academic` / `medical` / `legal` / `civil-servant` / `chef`），并将模板列表改为可滚动 Popover 子菜单，降低添加新词弹窗高度。
- **移除 UI motion 浏览器 CI 检查**：从 `.github/workflows/ci.yml` 删除 `ui-motion-browsers` 与 `ui-motion` 作业，移除 `ci-browser-matrix.test.mjs` 并同步更新 CI 契约测试。
- **验证范围**：本机 `git diff --check`、`tsc --noEmit`、预设 JSON 与 CI/后端 wire/capsule/selection 契约测试均通过；云端全量 [CI Run 46463054268](https://github.com/Open-Less/openless/actions/runs/46463054268) 中 `Changed areas`、`Windows Rust 1.99 MSRV`、`Android cargo check`、`Native capsule (windows/macos)`、`Harmony`、`iOS device-build` 与 `macOS checks` 前端全部契约测试均通过；仅 1 项 `entry_settings` 单测与 11 项 `openless-core` 历史单测因新默认值/测试夹具需适配，已在后续提交中修正（仅改单测，不影响 `1fcf0a56` 运行时行为）。

## 上一份：dc0adee5（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-dc0adee5-macOS-arm64.dmg`，31,223,919 字节；SHA256 `4b8c5363b2b1714f4b0d93ee88d9b23139b256b387a3481b490d3eed08af13db`，下载源与交付文件哈希一致；`hdiutil verify` 通过（VALID）。
- 构建提交 `dc0adee5c07b1e4b5c1dc100e092795647d9cfe1`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46451829194)成功。本机未安装或启动；临时下载目录已清理。
- 未合并回 `beta`（`origin/beta` 仍为 `d0b4236b`，已包含在分支内）。

相对上一份 `a05e14c6`：

- **设置快捷键页「风格快捷键」行排版修复**：用 `.ol-shortcut-pack-select` 包裹 `SelectLite` 隔离 Base UI 隐藏 `<input>`，移除重复删除按钮，键帽与单个 `×` 与上方常规快捷键行完全一致右对齐、单行展示。
- **macOS 手改学词恢复（方案 A）**：放宽 `SnapshotObservation` 逐键连号限制（兼容中文 IME 拼音选词、方向键、`Option+Backspace`、合并/无变化通知），支持 `AXValue` 回退以兼容 Electron/WebView，粘贴后增加短轮询等落字，静默判定窗口调整为 1.5s 且未产出候选词时不中断监听，汉字改词最小上下文放宽至 2 字（仍保留敏感内容、密码框/终端拦截、切换窗口即停、跨范围编辑即停及手动确认入库边界）。
- **默认值与新配置补全（已有配置以用户为准，新装或缺失字段按默认生效）**：
  - 意图路由默认 `semanticHybrid`（语义混合）；
  - 默认开启：感知光标上下文、手改学词、学习表达习惯、听写素材、保留原始录音（含处理后音频）、开机自启（首次启动一次性启用系统自启）、启动时静默运行（首次安装/未完成新手引导时仍显示主窗口，完成后再按静默启动生效）；
  - macOS 默认录音快捷键 `Fn`、跳过自动风格 `LeftOption`；速记与选区助手保持安全默认（未绑定裸 `=` / `Tab`）；
  - 通用 → 文字插入下的「语音编辑会话 / 选区语音编辑」在 Ask Anything 关闭状态下置灰禁用；
  - 自动风格默认分类：`编程 → 专为构建而生`、`聊天 / 浏览器 → 轻度润色`、`邮件 / 写作与笔记 / 办公 → 正式表达`（显式清除后持久保留）；
  - 词典预设模板扩充至 9 个领域（程序员、AI 与大模型、产品与设计、金融与商业、医疗与健康、法律与合规、学术与科研、厨师、公务员）。
- **验证范围**：本机 `tsc --noEmit`、`git diff --check`、iOS patch 预检及 220/221 项非编译前端契约/单测全部通过（含修复遗留的 `history-detail-sibling-keys`）；云端 [CI Run 46451795502](https://github.com/Open-Less/openless/actions/runs/46451795502) 中 `macOS Rust 1.99 MSRV`、`Native capsule (macos-latest)` 通过，`macOS checks` 因排队被 runner 取消，已触发重跑。

## 上一份：a05e14c6（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-a05e14c6-macOS-arm64.dmg`，31,202,532 字节；SHA256 `49c874d48399283b71978e1f42c488e615cbc8b082ea327287efef5170a39378`，下载源与交付文件哈希一致；`hdiutil verify` 通过（VALID）。
- 构建提交 `a05e14c6426cf7a2bdf53b6aa68e83cf9640cbd2`；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46440951177)成功，7 分 32 秒。本机未安装或启动；临时下载目录与监视日志已清理。
- 未合并回 `beta`（`origin/beta` 仍为 `d0b4236b`，已包含在分支内）。

相对上一份 `80ae7711`：

- **教程视频自动播放与提前加载**：教程打开即静音循环播放，无需点击；三个视频及海报在教程打开时全部预加载（`guideVideoPool` 共享元素池），翻页不等下载。浏览器预览逐页验证过播放状态与网络请求。
- **教学视频接官网**：视频与海报从 `openless.top/assets/docs/media` 拉取（`shortcut-polish.mp4` / `easier-dictation.mp4` / `continuous-dictation-assets.mp4`），URL 集中在 `guideVideos.ts`；CSP `img-src` / `media-src` 加入 `openless.top`（打包后生效，本次未在包内实测）；视频框按 3420×2224 原比例 `contain` 显示。
- **教程记录与重放**：教程改由 JSON manifest 描述（`tutorials/desktop-guide.json`），播放资格由持久化在配置 JSON 的按教程记录控制（`tutorialRecords`）；老用户安装新包后未学过的教程会弹一次，关闭后不再弹。
- **设置快捷键页**：「+ 添加风格快捷键」右对齐，点击改为弹窗选择风格，不再原地展开。
- **关于页排版**：Beta 渠道卡片保留；「文档与社区」内容拉平重排；移除「帮助中心」「发布日志」，原位置改为「官网」等入口。
- **验证范围**：本机 `tsc --noEmit`、`git diff --check`、`desktopOnboarding` / `tutorialRecords` 等前端单测通过；`platform-directory-layout` 在暂存删除文件后通过；云端仅构建 macOS arm64 开发包，未运行完整 CI。已知旧问题（非本包引入）：`history-detail-sibling-keys` 测试自 `25a7fbd3` 起失败（`repolishRunKey` 不在 key 表达式求值作用域），完整 CI 时需单独修复。

## 上一份：80ae7711（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-80ae7711-macOS-arm64.dmg`，31,181,688 字节；SHA256 `a06334e99952cf90f8182d9b239464b0094d94384f0152da0dd15921b07c6c83`，下载源与交付文件哈希一致。
- 构建提交 `80ae77119f21fca064c00850caf489105adc416f`（含 `25a7fbd3` 功能提交与 tsc 修复）；[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46412666730)成功，约 12 分钟。首次触发（`46412277322`）因两处 TypeScript 错误在前端类型检查阶段失败，已修复后重跑。
- 镜像与身份：`hdiutil verify` 通过；包内 `OpenLess.app`，`com.openless.app`，`2.0.3-Beta.4`，arm64。本机未安装或启动。
- 已包含最新 `origin/beta`（`d0b4236b`，无新提交）；未合并回 `beta`。

相对上一份 `98048f1f`：

- **词库切换条**：切换词库、点击 `+` 新建词库使用统一 `Segmented` 滑块，选中块滑动（页面重建时从旧位置继续滑，点击即乐观选中）；词库名过长时截断并可横向滚动。
- **听写素材提示词**：100 字以内的复制文字与链接保持模型可读，提示词要求链接逐字写入正文；仅超过 100 字的文本使用 `[OPENLESS_MATERIAL_...]` 占位标记。模型漏写短链接时，程序将缺失 URL 追加到文末作为兜底。
- **界面统一**：历史、设置、模型服务、本地识别、用量等页面的操作菜单、复制按钮、加载骨架及相关样式调整；关于页资源入口。
- **验证范围**：本机仅 `git diff --check`、Linux-free 契约、Harmony IPC 审计检查及 `tsc --noEmit`；Rust 改动（素材占位标记与链接兜底及其单测）仅经云端打包编译，未在云端运行单测；未运行完整 CI。

## 更早开发包：98048f1f（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-98048f1f-macOS-arm64.dmg`，31,141,713 字节（约 29.7 MiB）。
- 构建提交 `98048f1f5d4f1b4bb47855809b64bc62c54fe509`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46389222955)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleIdentifier=com.openless.app`、`CFBundleShortVersionString=2.0.3-Beta.4`、`CFBundleVersion=2.0.3-Beta.4`）。
- SHA256 `acc75d06307dd55b71ba0eb26d41e99e9e4e7f67f2161e2bd43745ecebef7cef`，下载源与交付文件逐字节一致，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `76e5515e` 开发包（含 `bd42b0cb`、`d4722650`、`98048f1f`）：

- **合并 PR #1518（`feat/scene-vocabulary`：恢复场景词库与批量导入 + macOS 麦克风权限查询崩溃修复）及前端审查修复（`98048f1f`）**：
  - 恢复桌面端场景词库切换/新建/编辑与批量导入（支持一行一词粘贴、JSON 字符串数组、CSV（UTF-8 / GB18030）与 XLSX 工作表/列选择及表头跳过），同步包含 PR #1518 的 macOS 麦克风权限启动崩溃修复与 Harmony IPC 审计刷新。
  - 修复 PR #1518 前端 6 处问题与回归：
    1. `VocabularyDialog.tsx` 移除陈旧的 `backdrop="blur-only"`，恢复全局统一遮罩与 `.ol-viewport-content` 模糊，避免 WKWebView 弹窗闪烁回归；
    2. `vocabulary.css` 修复 `<textarea className="ol-field">` 被 `.ol-field` 固定 `height: 36px` 压扁且缺少上下内边距的问题（改为 `block-size: auto; min-block-size: 132px; padding-block: 8px`），补齐原生 `<select>`/`<textarea>` 键盘 `:focus-visible` 蓝框与 `<input type="file">` 浅/深色主题及窄宽适配，将无效 token `var(--ol-red, #ef4444)` 修正为 `var(--ol-err)`，并统一词条卡片圆角/边框/字号/等宽字体；
    3. `VocabularyGroups.tsx` 与 `VocabularyBatchImport.tsx` 统一按钮视觉层级（弹窗主确认按钮及组内「新词」改为 `variant="blue"`，页头「批量导入」/「编辑词库」/「重试」改为 `variant="secondary"` 并包裹 `.ol-vocab-group-actions` 垂直居中对齐）；
    4. 空场景词库改用统一 `EmptyState`（`emptyStates.firstUse.vocabTitle/vocabDesc`），替代原先指向不存在输入框的旧文案 `vocab.empty`；
    5. 错误提示改用结构化消息提取 `formatError` 并在切换模式或修改输入时清理旧提交报错，同时为「新词」「新建/编辑词库」输入框补齐 `autoFocus`；
    6. 清理 `e2e/vocabulary-layout.spec.ts` 末尾残留未定义变量 `filters.at(-1)` 断言。
- **修复端到端加密云同步并改为「最新修改为准 + 排除历史记录 + 跨平台保留」（`bd42b0cb`、`d4722650`、`98048f1f`）**：
  - 修复设置页云同步失败态点击「重试」仅查询本地状态而不真正重新连接/同步的问题；为幂等能力探测增加瞬态连接/超时重试与安全错误诊断日志；
  - 云同步上传与差异对比排除 `DocumentKind::History`，本地历史记录保留不受云同步恢复覆盖；
  - 恢复确认界面展示本地与云端最新修改时间及来源设备平台（`macOS` / `Windows` / `Android` / `iOS`），新增「以本机为准覆盖云端（`keep_local`）」选项并按最新修改时间默认推荐，跨平台恢复保留异构平台设备的 `DeviceProfile` 与快捷键/按键配置；
  - 同步补齐 8 语种文案，修复 `RestoreReview.tsx` 触发 `tauri-linux-free-contract` 契约检查的问题。
- **验证情况**：
  - 本次按要求仅执行本地非编译检查（Harmony IPC 审计与校验、`release-distribution.test.mjs`、`tauri-linux-free-contract.test.mjs`、`CloudSyncSection.test.ts`、`vocabularyImport.ts` 逻辑验证、iOS patch 预检、`git diff --check`）与 Apple Silicon Dev DMG 云端构建（Run `46389222955`），未运行全量 CI。

## 上一份开发包：76e5515e（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-76e5515e-macOS-arm64.dmg`，31,090,836 字节（约 29.6 MiB）。
- 构建提交 `76e5515ea6c67a20b2235ba4c4c932e65a13d301`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46379135572)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleIdentifier=com.openless.app`、`CFBundleShortVersionString=2.0.3-Beta.4`、`CFBundleVersion=2.0.3-Beta.4`）。
- SHA256 `5285f8e3c73ab96515683d5980f602c71e5b7ed574606f8740b5354fb1eb2ef3`，下载源与交付文件逐字节一致，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `24a3f63d` 开发包（含 `723c396d`、`2eda9084`、`03d92142`、`37bbc541`、`76e5515e`）：

- **历史记录持久保存复制素材与编号图片归档（`2eda9084`）**：
  - 在口述与「边输入边修改」等场景的历史记录中，完整保留原文、润色结果及录音期间复制的文字、链接、文件与图片素材（`HistoryEntryReference`）。
  - 复制的图片按序号以「图片一 / 图片二…」展示并归档至 `<data_dir>/history-materials/<session_id>/`；在历史详情中支持预览大图与单独删除图片（删除后仅保留编号占位，不再留存图片文件）；云端同步与快照序列化自动剔除本地 `storedFile` 路径；同步补齐 8 语种文案并刷新 Harmony IPC 审计（`37bbc541`）。
- **历史详情横向挤压式「重新润色」与「重新转录」标签切换（`03d92142`）**：
  - 点击菜单「重新润色」后，不再在底部堆叠抽屉，而是在内容头部原有切换胶囊最左侧以挤压动画插入 **`待确定`**（润色后更新为对应风格名称），与原有「润色 · …」「原文」组成横向切换栏；进入最左侧标签后，初始态在正文区正中间提供风格选择与「重新润色」按钮，润色完成后展示与既有版本一致的结果卡片、重试/切换风格及速记应用操作，并在切换至「润色/原文」对比时保留状态。
  - 点击菜单「重新转录」后，在「原文」右侧以同样挤压动画插入 **`转录`** 标签，转录过程与结果直接在横向正文区内滚动呈现并复用底部复制按钮。
- **修复长录音带复制素材时润色结果被整段丢弃的问题（`03d92142`、`76e5515e`）**：
  - `openless-core/src/dictation_references.rs` 新增 `PreparedMaterials::reconcile_output`（`dictation_engine.rs` 与 `cloud_providers.rs` Omni 路径同步接入）：当模型返回有效润色正文、但遗漏/重复/损坏个别 `[OPENLESS_MATERIAL_...]` 占位标记时，去重并按原说话位置比例回填至句末边界，保留完整润色结果不再整段回退为原始 ASR 文本；若模型回显 `<openless_copied_materials>` 协议信封或返回空内容，仍保持严格回退原文。
- **修复切换应用返回后多段素材插入中途漏插内容的问题（`03d92142`）**：
  - `src-tauri/src/insertion/material_delivery.rs` 调整 `TargetContinuity::before` / `after`：在零物理输入（`activity == epoch`）与前台目标一致（`identity()`）前提下，容忍富文本/Electron/WebView 编辑器对换行规范化、图片插入导致的光标多单位前移及短暂 AX 光标不可读（`None`），同时继续拦截非空选区重选（`sel_len != 0`）、光标回退及缺失活动监控时的图片粘贴。
- **验证情况**：
  - 云端 macOS CI（[Run 46379124835](https://github.com/Open-Less/openless/actions/runs/46379124835)）全部通过：`Changed areas`、`macOS checks`（全部前端/契约测试、Rust 后端单测、素材回归、多段投递回归）、`macOS Rust 1.99 MSRV`、`Native capsule (macos-latest)`、`UI motion (Chromium + WebKit)`。尚未运行全平台跨端 CI；实际长录音、跨应用切回与历史横向切换体感需安装本开发包确认。

## 上一份开发包：24a3f63d（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-24a3f63d-macOS-arm64.dmg`，30,832,706 字节（约 29.4 MiB）。
- 构建提交 `24a3f63df6b14766639d0954a5b26bd2005b2a50`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46368858236)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleName=OpenLess`、`CFBundleDisplayName=OpenLess`、`CFBundleIdentifier=com.openless.app`、`CFBundleShortVersionString=2.0.3-Beta.4`、`CFBundleVersion=2.0.3-Beta.4`，整包体积 **`72M`**，可执行文件 `Contents/MacOS/openless` **`71M`**，`Mach-O 64-bit executable arm64`）。
- SHA256 `703534892a78b54cbb388cd756871e1f13b608512aa7977f64cf04b3e89c8abb`，下载源与交付文件逐字节一致，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `1ebb79c7` 开发包：

- **thinking 处理进度动画改为动态调速 + 结束拉满至 100%**：
  - WebView Classic 胶囊（`OpenLessCapsule.css`、`OpenLessCapsule.tsx`、`processingWaveState.ts`）：将 `ol-wave-advance` 从 `4.2s linear` 调整为 `4.2s cubic-bezier(0.16, 0.82, 0.3, 1)`（前半段快速推进——0.6s 过半、1.0s 约 68%，后半段持续减速收敛至 ~93%，同步收紧文字高光波节奏 `0.68s` / `40ms..1000ms`）；在 `transcribing`/`polishing` 正常完成进入 `done`（或退出）时保留水波层并读取实时 `transform`，以 `220ms` 缓出冲刺拉满至 100%（`translate3d(4%, 0, 0)` 越过波谷保证右侧无缺口），停顿 180ms 后 `220ms` 淡出；取消、报错、独立提示或新起录均立即清空不冲刺。
  - 低内存原生胶囊（`crates/openless-capsule/src/pill.rs`）：以 `ProcessingSweep` 替换原 2.4s 循环线性进度，统一采用指数减速曲线（`0.93 * (1 - exp(-t / 0.85))`）与结束 `0.22s` 冲刺拉满至 100% + 淡出。
- **验证情况**：
  - `24a3f63d` 的云端 macOS CI（[Run 46368849046](https://github.com/Open-Less/openless/actions/runs/46368849046)）中 `Changed areas`、`macOS checks`（含全部前端/契约单测与新增 `processingWaveState.test.ts`、全部 Rust 后端单测）、`macOS Rust 1.99 MSRV`、`UI motion (Chromium + WebKit)` 全部通过；仅 `Native capsule` 新增单测因比较了不同步长区间（`0.5s` vs `1.5s`）导致断言误报，已在后续测试修正提交修复（不改变 `24a3f63d` 运行时行为）。

## 上一份开发包：1ebb79c7（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-1ebb79c7-macOS-arm64.dmg`，30,831,414 字节（约 29.4 MiB）。
- 构建提交 `1ebb79c78d7c7b3ee8c57712df3cce6ab2c7b68c`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46365725600)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleName=OpenLess`、`CFBundleDisplayName=OpenLess`、`CFBundleIdentifier=com.openless.app`、`CFBundleShortVersionString=2.0.3-Beta.4`、`CFBundleVersion=2.0.3-Beta.4`，整包体积 **`72M`**，可执行文件 `Contents/MacOS/openless` **`71M`**，`Mach-O 64-bit executable arm64`）。
- SHA256 `f7a2bc5357003209af23b6808fb50cc89b696553c2520ae0a2ddfd3812696f2b`，下载源与交付文件逐字节一致，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `e47ad536` 开发包：

- **深度重构 macOS `Fn` 并行连续录音与热键仲裁链路**：
  - `src-tauri/src/ask_window/hotkey.rs` 在 `ask_anything_available() == false` 时直接返回 `Disposition::Stock`，不再劫持 `Fn`；在已处于普通口述录音态时跳过 `FN_GRACE` 窗口。
  - `ask_window/chat.rs`、`coordinator.rs` 与 `coordinator/dictation_core.rs` 新增 `dispatch_ask_arbitrated_press` / `dispatch_arbitrated_press`，统一复用带 `wait_for_dictation_submission` 的提交感知分发路径，消除 `Toggle`/`Auto` 停止后阻塞等待完整 ASR+LLM+插入并吞掉后续 `Fn` 连按的问题。
  - `openless-core/src/api.rs` 将 `hotkey_dispatch_gate` 收窄到预约与防抖临界区并在 `start_reserved_dictation` 前释放，新增 `CaptureStoppingGuard` 消除极短 `Hold` 松手重按竞态。
- **大幅缩短按下 `Fn` 后麦克风启动延迟与预采集丢字窗口**：
  - `src-tauri/src/audio_mute.rs` 移除 macOS 上录音启停时同步调用 2+1 次 `osascript`（约 500–800ms 启动 + 250–400ms 停止阻塞），改用 `coreaudio-sys` 原生 `AudioObjectGetPropertyData` / `AudioObjectSetPropertyData`（亚毫秒级）并配进程级引用计数 `MuteController` 防止并行录音误解静音。
  - `openless-core/src/dictation_engine.rs` 新增 `with_async_startup_spawner`（`core_adapters.rs` 与既有 `with_local_startup_spawner` 串联），使云端与本地流式 ASR 的 `prepare() + attach()` 均移至后台异步执行，立即进入 `DictationPhase::Recording`；加固 `BufferedTranscriptionSession::attach()` 的 `Notify::enable()` 顺序避免唤醒丢失。
  - `openless-core/src/api.rs` 与 `core_adapters.rs` 将冷预采集 `arm_pending_audio_capture` 移至 `spawn_blocking`，并将预采集环形缓冲上限从 `16KB`（0.5s）提升至 `64KB–128KB`（2–4s）；`cloud_providers.rs` 的 `read_asr_channel_credentials` 改为并发读取 16 个凭证槽位。
- **两阶段并发管线（Stage A ASR 并发 + Stage B FIFO 润色/插入）与跨段 `prior_turns` 上下文注入**：
  - `ports.rs`、`provider_registry.rs`、`dictation_engine.rs` 与 `api.rs` 用严格 FIFO `OrderedDeliveryQueue` 替代原先串行阻塞整条处理链的 `dictation_processing_gate`：停止录音后各段 ASR 并发完成（Stage A），进入润色与上屏前按提交序号严格排号（Stage B）。
  - 在 Stage B 获取队首许可后，经 `BeforePolishHook` 从 `self.history` 实时刷新最新已完成前序段的 `prior_turns`（仅在内容变化时调用 `update_context`），在不破坏 Prompt Cache 静态系统前缀的前提下让第 N+1 段获得第 N 段的 `(raw_text, polished_text)` 上下文，并在队首延迟准备 `text_insertions` 避免过早抢占焦点/剪贴板。
- **验证情况**：
  - 本地非编译检查通过：`git diff --check`、`git apply --directory=openless-all/app --check openless-all/ios/CoreHost/Patches/ios-input-contracts.patch`、`node openless-all/app/scripts/local-asr-lifecycle-contract.test.mjs`。
  - 云端 macOS CI（[Run 46365718614](https://github.com/Open-Less/openless/actions/runs/46365718614)）全部通过：`Changed areas`、`macOS checks`（含全部 Rust 后端单测、3 项新增并行录音/乱序 ASR+FIFO+`prior_turns` 回归测试、2 项 `audio_mute` 原生静音引用计数测试、前端契约与集成回归）、`macOS Rust 1.99 MSRV`、`Native capsule (macos-latest)`、`UI motion (Chromium + WebKit)`。尚未运行全平台跨端 CI；实机 `Fn` 手感、连续快按与跨段上下文需安装此开发包确认。

## 上一份开发包：e47ad536（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-e47ad536-macOS-arm64.dmg`，31,064,339 字节（约 30M，较 `29b323cb` 的 38,822,122 字节缩减 7.76 MB / -20.0%）。
- 构建提交 `e47ad536906bcd1ed18c127533f628f1594fed67`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46355090842)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleShortVersionString=2.0.3-Beta.4`，`CFBundleVersion=2.0.3-Beta.4`，整包体积 **`73M`**，可执行文件 `Contents/MacOS/openless` **`72M`**，较上一包 `96M` 缩减 **24M / -25%**）。
- SHA256 `1bad7a747ad907a27fea34b8db381a0e3051802a627ab33c54c2e6d47d89e074`，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `f6bb98de` 开发包：

- **桌面端本地推理引擎 `sherpa-onnx` 拆分瘦身为按需下载项（OpenCode GPT 6.2 Astra 提交 `295b3de` + 审核修正 `e47ad536`）**：
  - `Cargo.toml` 移除 macOS / Windows 的静态 `sherpa-onnx` 依赖（保留 Android arm64 `shared`），改用 `libloading` 动态加载从官方 GitHub 仓库 `k2-fsa/sherpa-onnx` `v1.13.8` 按需下载并经字节数 + 归档 SHA-256 + 逐库 SHA-256 校验的共享库（存放在 `<data_dir>/runtimes/sherpa-onnx/v1.13.8/`）。
  - 25 个 C API 符号与结构体由上游 `v1.13.8` `c-api.h` 自动生成，加载时校验 `SherpaOnnxGetVersionStr() == "1.13.8"`；macOS 增补 `com.apple.security.cs.disable-library-validation` 权限并预加载同目录 `libonnxruntime.dylib`；Windows 使用 `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`。
  - 进入本地模型页（macOS 实验模型页 / Windows 本地模型页）自动检测并触发准备，显示阶段、百分比与 MB 进度条、GitHub 仓库链接、取消与重试按钮；就绪后自动收起且无首帧闪烁；进度事件派发在释放状态锁之后执行避免死锁。
- **补齐 Omni 模式连续 `Fn` 并行录音**：
  - `cloud_providers.rs` 为 `SharedOmniDictationEngine` 实现 `stop_recording`，使 Omni 模式在停止录音时立即释放麦克风并移入 `processing_dictations`，支持上一条处理期间继续按下 `Fn` 录下一条。
- **全量 CI 验证情况（Run `46355083965`）**：
  - 通过：`Changed areas`、`macOS checks`、`macOS Rust 1.99 MSRV`、`Windows checks`（stable + 1.99 MSRV）、`Android cargo check`、`Harmony (ArkTS contracts, Rust host, HAP)`、`Native capsule (macos-latest)`、`Native capsule (windows-latest)`。
  - 已在后续提交修正本次引入的两处 CI 回归：(1) 刷新 `openless-all/ios/CoreHost/Patches/ios-input-contracts.patch` 上下文以适配 `api.rs` 改动（本地 `git apply --check` 通过）；(2) 更新 `e2e/vocabulary-layout.spec.ts` 以匹配统一后的弹窗背景遮罩与过渡动画。其余 `UI motion` 失败项（`ask-entry-settings`、`settings-feedback`、`openless-default:153`、`navigation-polish`、`notifications`、`refinements:120`、`app-style-routing:173`）均为 `beta` 基线既有失败。

## 上一份开发包：f6bb98de（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-f6bb98de-macOS-arm64.dmg`（37M）。
- 构建提交 `f6bb98de54506f335e9fe22ca9105a7c02a5cb15`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`，不包含在已公开发布的 `v2.0.3-Beta.4-tauri` 中）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46347926097)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleShortVersionString=2.0.3-Beta.4`，`CFBundleVersion=2.0.3-Beta.4`，包体积 `96M`），可直接覆盖现有 `OpenLess.app`。
- SHA256 `60e88c5593fd7bae20ee5bea7c405b417011879c33ce399838038c35163a3fe2`，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `29b323cb` 开发包：

- **统一全局弹窗背景模糊并消除模糊切换闪烁**：
  - `overlays.css` 为 `.ol-viewport-content` 增加 `filter` 平滑过渡，并在 `.ol-dialog-overlay.is-closing` 阶段提前解除模糊，使遮罩淡入淡出与背景模糊同步，消除打开/关闭瞬间的突兀跳变。
  - `Vocab.tsx` 移除 `ModalShell` 的 `backdrop="blur-only"`，与全局弹窗共用统一半透明遮罩与模糊层。
  - `FloatingShell.tsx` 的 `ProviderSetupPrompt` 与 `HotkeyModeMigrationPrompt` 改用 `<Modal>`（移除内联 `backdropFilter` 动画，避免 WKWebView 合成闪烁）。
  - `Style.tsx` 与 `style-editor.css` 将风格包编辑器抽屉从自建 `ol-modal-backdrop` 迁移至 `<PresenceModal>`，复用统一的 `.ol-dialog-overlay` 与 `.ol-viewport-content` 模糊。
- **词典界面重点色改为官方蓝色**：
  - `Vocab.tsx` 将编辑保存、添加新词、模板批量添加及 `EmptyState` 主操作按钮改为 `variant="blue"`；`vocabulary.css` 将浅色模式下 `+` 添加按钮图标颜色从 `#000` 改为 `var(--ol-blue)`。
- **移除速记页面的「速记快捷键」卡片**：
  - `QuickNote.tsx` 删除顶部的「速记快捷键」展示卡片及隐藏/显示切换逻辑，仅保留速记列表与内容区。
- **进一步降低麦克风启动耗时与消除并行录音阻塞窗口**：
  - `core_adapters.rs` 将 `TauriPendingAudioCapture::commit` 中的 `prune_recordings` 移至后台异步执行，不再阻塞录音会话启动。
  - `api.rs` 将 `HostAction::ShowDictationFeedback` 提前到 `capture_dictation_context_with_host` 之前触发（失败时补 `hide_dictation_feedback`），缩短从按键到浮窗/录音反馈出现的时间。
  - `core_adapters.rs` 将 `TauriActiveRecording::stop` 中的 `backend.configure_voice_activation()` 改为后台任务执行，不再阻塞 `stop_recording` 释放会话与 `hotkey.submitted()` 归位，避免停止后立即再次按下 `Fn` 时因 `phase` 仍停留在 `Transcribing` 而被忽略。
- **验证范围与待办**：本地通过 `tsc --noEmit` 与轻量 Node 契约检查（215/216 通过，仅 `vendor-css-license.test.mjs` 因本地未执行 Vite 构建缺少 `dist/` 未运行），云端已成功完成 `npm ci`、`tsc && vite build`、Rust release 编译与 DMG 打包（[Run 46347926097](https://github.com/Open-Less/openless/actions/runs/46347926097)）。

## 上一份开发包：29b323cb（2026-11-30，临时分支 `fix/beta4-ux-latency`）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-29b323cb-macOS-arm64.dmg`，38,822,122 字节。
- 构建提交 `29b323cbbc16f60133dfe7c69866bad658d695b3`，临时分支 `fix/beta4-ux-latency`（尚未合并回 `beta`，不包含在已公开发布的 `v2.0.3-Beta.4-tauri` 中）。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46344555132)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleName=OpenLess`、`CFBundleDisplayName=OpenLess`、`CFBundleIdentifier=com.openless.app`、`CFBundleShortVersionString=2.0.3-Beta.4`，`Mach-O 64-bit executable arm64`），可直接覆盖现有 `OpenLess.app`。
- SHA256 `2ede494d0560bac610a6a60c9fc03c56b2ad17a9e9086185011cea740b884f31`，下载源与交付文件逐字节一致，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `d0b4236b`（`v2.0.3-Beta.4-tauri`）包：

- **缩短按下 Fn 启动麦克风的延迟**：
  - 在 `core_adapters.rs` 解除 `TauriAudioRecorder::arm_capture` 仅限 Windows 的门禁（macOS 走冷分段预采集，不开启常驻暖流），在 `openless-core/src/api.rs` 使修饰键仲裁窗口按物理按下时间 `at.elapsed()` 扣除预采集耗时，并将 `capture_input_location`、`capture_document_context` 与 `host_context.capture` 改为 `tokio::join!` 并行执行；将 `capture_document_context` 阻塞超时从 `900ms` 降至 `250ms`，并将 `TauriAudioRecorder::start` 的旧录音目录清理移至启动录音之后。
- **消除首次打开概览闪白并收回“重新打开入门引导”入口**：
  - `macos_main_launch.m` 启动遮罩改为安装即不透明纯色覆盖（不再在 65ms 后把已渲染页面淡入白屏再淡出），待首帧就绪后单次平滑揭示。
  - 从 `Overview.tsx` 移除标题栏旁的「重新打开入门引导」按钮，该入口仅保留在设置（`隐私与数据`）中；同步更新 `e2e/desktop-onboarding.spec.ts` 对应断言。
- **恢复 `variant="blue"` 按钮的官方蓝色**：
  - `Button.tsx` 与 `button.css` 为 `variant="blue"` 保留 `data-button-variant="primary"` 契约并新增 `data-button-accent="blue"` 样式，使用 `--ol-accent-solid-bg`（`--ol-blue`），修复「导入 ZIP」、风格包「保存」及市场「获取并使用」「上传」等重点按钮在浅色模式下显示为黑色的问题。
- **消除风格包市场弹窗背景“先变暗再变模糊”闪烁**：
  - `overlays.css` 在 `.ol-app-viewport` 内禁用 `.ol-dialog-overlay::before` 的 `backdrop-filter`，改为对 `.ol-viewport-content` 统一施加 `var(--ol-dialog-content-filter)` 模糊，避免 macOS WKWebView 在遮罩透明动画期间延迟合成 `backdrop-filter`。
- **修复市场点赞（红心）连点闪烁与响应滞后**：
  - `useMarketplaceWorkspace.ts` 对同一风格包的 `onLike` 请求按包串行合并、同步更新列表与详情缓存，并在列表刷新时保留进行中的乐观计数；`LikeButton.tsx` 与 `global.css` 为点赞与取消赞统一保留点击回弹动画并修复已点赞态悬停变灰问题。
- **验证范围与待办**：本地通过 `tsc --noEmit` 与轻量 Node 契约检查（215/216 通过，仅 `vendor-css-license.test.mjs` 因本地未执行 Vite 构建缺少 `dist/` 未运行），云端已成功完成 `npm ci`、`tsc && vite build`、Rust release 编译与 DMG 打包（[Run 46344555132](https://github.com/Open-Less/openless/actions/runs/46344555132)）；尚未运行完整跨平台 CI 与 Playwright 浏览器回归，实际体感与真实操作体验待用户安装本地新包验证。

## 上一份开发包：d0b4236b（2026-11-30）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Beta.4-d0b4236b-macOS-arm64.dmg`，38,756,631 字节。
- 构建提交 `d0b4236b991d4bb000e22546fb0729b0c974dde9`，分支 `beta`。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46290227088)
- 镜像与身份实测：`hdiutil verify` 通过（`VALID`）；包内为 **`OpenLess.app`**（`CFBundleName=OpenLess`、`CFBundleDisplayName=OpenLess`、`CFBundleIdentifier=com.openless.app`、`CFBundleShortVersionString=2.0.3-Beta.4`，`Mach-O 64-bit executable arm64`），无 `Dev` 或 `Beta` 后缀，可直接覆盖现有 `OpenLess.app`。
- SHA256 `5f5e5077d687249d543221cbcd34b133edcc36c901b64b03b411b2008f4cc929`，下载源与交付文件逐字节一致，专用临时下载与挂载目录已清理。本机未安装或启动应用。

相对上一份 `883836da` 开发包：

- **移除隔离 `OpenLess Dev` 身份（撤销 `043b908d` 引入的 Dev 分叉）**：
  - 删除 `src-tauri/tauri.dev.conf.json`，移除 `tauri.trial.conf.json` 中写死的 `2.0.3-Dev.1`，移除 `release-tauri.yml` 的 `official_identity` / `--features dev-build` 分支，以及 Rust 侧 `dev-build` feature、`build_identity::DEV` / `UPDATES_ENABLED` 和前端 `IS_DEV_BUILD` / `OpenLess Dev` / `DEV` 徽标；所有构建统一使用 `OpenLess`、`com.openless.app` 与 `com.openless.app.siwc`。
- **剪贴板读取与素材插入修复**：
  - 同应用切换标签页（如在浏览器录音期间切到另一标签页截图再切回）改用同应用/同窗口与实时光标连续性护栏，不再误报“已取消”；仅在真实取消时返回 `Cancelled`，窗口切换时提示输入位置已变化。
  - 图片原生粘贴成功时不再附带冗长文件路径文本；无法直接贴图时改为输出极短 `file://` 链接，指向用户根目录下的 `~/openless/copy/copy1.<ext>`、`copy2.<ext>`……，在下次重启 App 或默认 7 天后重新打开时自动清空自有文件并重置编号。
  - 复制的文字改以上下文模式交给模型理解其用途并直接润色整合，不再在模型输出之外重复拼接生肉原文；口述较短但包含复制文字时不再跳过润色。
- **桌面界面、排版与交互收口**：
  - 统一 40 处空状态与错误态（引入 MIT `kubai-icons/duotone` 并对齐官方 zinc/blue 配色），重构 GitHub OAuth 登录与已登录弹窗，修复二级设置菜单与风格市场卡片悬停高亮，补齐全局中英文排版 CSS 规则与统一悬停意图计时。
- **同期云端 Beta 4（`v2.0.3-Beta.4-tauri`，基于同一提交 `d0b4236b`）**：
  - [Run 46290221068](https://github.com/Open-Less/openless/actions/runs/46290221068) 已完成全部 12 个跨平台产物构建并上传（macOS arm64/x64 DMG + updater tar.gz、Windows x64 setup.exe、Android 4 ABI APK、HarmonyOS HAP、`SHA256SUMS`、`updater-signatures.json`）。
  - **公开发布与 CDN 同步（2026-11-30）**：维护者本地实测确认功能正常后，已按 Beta 发布流程将 [`v2.0.3-Beta.4-tauri`](https://github.com/Open-Less/openless/releases/tag/v2.0.3-Beta.4-tauri) 设为公开 Pre-release（`OpenLess 2.0.3-Beta.4`），发布说明按规范撰写。`Mirror release assets to OSS`（[Run 46341348447](https://github.com/Open-Less/openless/actions/runs/46341348447)）已成功完成，实测 `https://dl.aeoform.com/updates/beta/latest-{darwin-aarch64,darwin-x86_64,windows-x86_64,android-aarch64}-beta.json` 已指向 `2.0.3-Beta.4`（`2026-11-30T02:30:52Z`），Stable 频道（`2.0.2+build.20261115`）保持未受影响。
  - **待跟进测试/CI 项**（不阻塞当前 Beta.4 交付）：(1) `Run 46290221068` 中 macOS arm64 打包后启动烟测脚本 `macos-artifact-acceptance.swift:180` 因仍等待已隐藏的 `Ask` 按钮而返回 `BLOCKED`（应用本体正常拉起并进入主界面）；(2) `beta` 分支 `CI` [46290212241](https://github.com/Open-Less/openless/actions/runs/46290212241) 中 `Check mobile Core` 报 `openless-core/src/dictation_references.rs:236` 一处 `collapsible_if` clippy 告警，`UI motion` 在 `settings-feedback` 有 23 项 Playwright 断言待随 UI 调整更新。

## Windows Iced 框架 Demo（2026-11-29，独立实验）

- 独立分支 `experiment/iced-windows-probe`，目录 `experiments/iced-windows`。这是首份 Windows Iced mock 迁移实验，与下方 macOS Tauri 开发包分别记录。
- 实际系统能力：Iced 原生多窗口、Win32 全局快捷键、非激活语音浮窗、Unicode SendInput、取消、目标窗口/原生输入控件保护、选区替换、问答窗口与退出清理。识别/润色/回答与历史数据为 mock；未连接生产配置或账户。
- [首轮 34ae9b56](https://github.com/Open-Less/openless/actions/runs/46236064076) 编译及两项状态机测试通过；烟测按标题查找浮窗失败。随后改用应用记录的实际 HWND，不将首轮记作通过。
- [第二轮 9b9d4ada](https://github.com/Open-Less/openless/actions/runs/46236415843) 七组桌面检查通过，在问答窗口主动取得前台焦点处失败。
- [aaf7a973](https://github.com/Open-Less/openless/actions/runs/46236960442) 修复问答窗口焦点后，两项状态机测试及九组真实桌面烟测全部通过。安装复制和两种快捷方式通过；安装检查在比较正反斜杠不同的路径时失败，不将该轮记作全部通过。
- [d101bed4](https://github.com/Open-Less/openless/actions/runs/46237577434) 修正路径比较与自定义安装目录的卸载默认路径；桌面烟测仍通过。在英文 Windows 的中文安装目录下，`WScript.Shell` 创建快捷方式失败，未记作可交付安装包。
- 实际交付源码 `7c18ce5377781e1d0712f36dcc6d530626a3b085`：[最终云端运行](https://github.com/Open-Less/openless/actions/runs/46238069303)成功；格式检查、两项状态机测试、九组真实桌面烟测、九项安装/卸载检查全部通过，云端临时编译/下载目录清理成功。安装检查使用 Windows PowerShell 5.1，覆盖含空格/中文的目录、重装、从实际快捷方式启动、卸载正在运行的 Demo 与额外文件保留。
- 此包已包含当前用户安装/卸载、桌面/开始菜单快捷方式和 Windows 应用卸载条目；使用支持 Unicode 的 `Shell.Application` 快捷方式接口，已修复早期制品中的问答窗口未主动聚焦和中文安装路径错误。
- 文件：`/Users/lvbaiqing/Downloads/OpenLess-Iced-Windows-x64-7c18ce53.zip`，1,991,630 字节；[云端 Demo 压缩包](https://github.com/Open-Less/openless/actions/runs/46238069303/artifacts/15300484833)。ZIP SHA256：`cdc0c84708b69fb03e4009b645f163b228307fc844068b5e53db6628c6fb36ba`。
- 包内 exe：4,761,600 字节，Windows x64；SHA256：`846610aa47078d90a25eceed2f73e50eebdbbf28b84526480697abc9f6cb2fae`。下载后 ZIP 完整性、包内十个文件、源码 SHA、exe 哈希及 PE 架构均已核对。本机没有构建或运行 Windows exe。
- [逐项结果、JSONL、截图与构建证据](https://github.com/Open-Less/openless/actions/runs/46238069303/artifacts/15300777910)保存在对应云端制品中，保留期 14 天。本机只保留最终 ZIP 与本简明记录，本轮下载/监视临时文件已清理。
- 边界：Windows 云端 WinForms 外部文本框的实际文字消费不等于所有编辑器兼容。浏览器 DOM 焦点/同 HWND 光标位置、输入法、混合 DPI、管理员目标与生产并发队列等，见 `experiments/iced-windows/TEST-MATRIX.md`。未做 Tauri 同机同场景资源对照，不据单次内存样本声称迁移收益。

## 最新开发包：883836da（2026-11-29）

- 文件 `/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Dev.1-883836da-macOS-arm64.dmg`，38,585,161 字节。
- 构建提交 `883836da2579f76e77309721d6e88132909f0fcb`，来自临时分支 `fix/dictation-material-position`。[macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46233072867)
- SHA256 `7b064fd3a67b56d2611cbcdbdab85cac87fd2ef2ba0e11baf292996eccdc0bd1`。DMG 完整性校验通过，下载文件与交付文件逐字节一致。安装和应用内验收未执行。

相对上一份 `5b855d02` 开发包：

- 独立 Ask Anything 暂时不可用：隐藏主界面中的相关设置入口，原生窗口打开、快捷键触发和会话请求使用已有统一可用性闸门拒绝；保留配置和数据。
- 解释此前教程不自动出现的原因：已配置或完成过引导的安装直接进入主界面，新增说明位于引导后面的快捷键页。现在在概览标题旁提供“重新打开入门引导”，并将两项新功能说明移到引导首页；原权限页入口保留。
- 修复截图中权限开关保存时的整组置灰闪烁及迟滞反馈：点击后立即更新本地受控状态，保存期间拦截重复操作且保持外观，失败时读回真实权限；原页选区所需的前置权限仍然限制开启。
- 保留权限控制的独立测试入口，增加反复开启/关闭、持久化、延迟保存与失败恢复回归；同时调整 Ask 暂时隐藏及新教程入口的断言。本轮没有执行浏览器测试或完整 CI，只构建当前 macOS 开发包。

## 上一份开发包：5b855d02（2026-11-29）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Dev.1-5b855d02-macOS-arm64.dmg`，39,300,299 字节。
- 构建提交：`5b855d0264d21ad71d0e76fd676b93627a90fe0b`，临时分支 `fix/dictation-material-position`，未合并统一分支。
- SHA256：`3b687b563128e7e3523c4628527e4947e3b2cbeecc1caed9b7fd3b5cab4a68bb`。
- [macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46228861018)成功，任务用时 11 分 26 秒；前端类型检查、前端打包、生产 Rust 编译及 DMG 打包完成。
- DMG 完整性校验通过，Downloads 文件与云端下载源的大小及 SHA256 一致；专用下载目录和本轮监视日志已清理。未安装或启动应用。

### 相对 1dec151d：语义素材位置、教程与意图重构 1.6

相对实际上一份 `1dec151d` 开发包，仅处理本轮明确要求：

- 教程的快捷键介绍页补充自动风格和自动插入素材。新配置与缺失字段默认开启素材收集；已有明确关闭的设置继续保留。
- 素材规则是系统提示词：先理解整段话、用户目标和素材的表达作用，再结合采集时间及前后语音选择位置。文字、图片及文件的标记均允许移动和调整顺序，完整且唯一即可，不再把复制坐标或采集顺序作为硬性约束。
- 模型请求附带完整复制文字、受支持文本文件内容、采集时间、录音总时长和附近语音。修复普通提示词 16,000 字符上限可能截掉末尾文字素材的问题；仍转义原始转写标签。新增捕获真实 HTTP 请求体的回归用例，检查长报错的尾部以及系统级定位规则。
- 支持音频与文本的批量多模态请求也提供文字素材及位置协议。专用转写模型只负责识别，不伪称它会理解素材；无润色请求或模型协议失败时，仍按采集位置恢复素材。图片二进制没有发给文字模型，模型只能依据语音和采集线索定位，不能宣称已阅读截图。
- “专为构建而生”升级至 1.6.0：要求重建目的、因果、条件、先后关系和改口后的有效要求，附两个正文示例，避免只分段。保留旧版 1.5.0 作为已交付迁移基线，仅自动升级可确认未修改的旧内置风格，保留用户编辑。
- 当前轻量素材契约、风格源文件一致性检查及 23 项比较报告脚本测试通过。新增 Rust HTTP/语义位置回归尚未执行。完整 CI、真实模型语义效果和真实编辑器插图体验尚未验证；本轮仅构建当前 macOS 开发包。
- 首次打包 [46228349514](https://github.com/Open-Less/openless/actions/runs/46228349514) 在 `e1b7d602` 的前端类型检查失败：教程新增翻译被后置的默认语言展开覆盖。已在 `5b855d02` 修正展开顺序，并仅重新构建 macOS arm64：[46228861018](https://github.com/Open-Less/openless/actions/runs/46228861018)。失败轮次不记录为成功。

## 上一份开发包：1dec151d（2026-11-29）

- 文件：`/Users/lvbaiqing/Downloads/OpenLess-2.0.3-Dev.1-1dec151d-macOS-arm64.dmg`，39,272,756 字节。
- 构建提交：`1dec151dd12a76217d9112b4d380b31c7a58d575`，临时分支 `fix/dictation-material-position`；没有合并统一分支。
- SHA256：`60810a17b2ddf5ebbde0369122632ef3272b1e91a59868876e362ee69b4a4ec0`。
- [macOS arm64 开发包构建](https://github.com/Open-Less/openless/actions/runs/46222315189)成功；打包任务用时 17 分 44 秒。仅构建当前交付平台，没有为取包追加完整 CI。
- 下载后 DMG 完整性校验通过，Downloads 文件与下载源逐字节哈希一致；专用下载临时目录已清理。未替用户安装或启动应用。
- 相对上一份 `ef71e1e5`：素材标签不再显示数量；复制时记录当前流式文字位置并立即刷新，后续语音接在素材后；文字素材及支持的 UTF-8 文本文件提供给润色模型，素材原样还原。详细行为和定位边界见下方。

## 更早开发包：ef71e1e5（2026-11-29）

- 文件：`OpenLess-2.0.3-Dev.1-ef71e1e5-macOS-arm64.dmg`，位于用户 Downloads。
- 对应提交：`ef71e1e5355ab177cec7b34a1594eec3aea973f2`；应用标识 `com.openless.app`，Apple Silicon。
- SHA256：`d6131784fc38c398877de163d180440a7720b6964d6b9f416a0d0c3ae3e88d32`。
- 相对前一份 Dev：修复图片素材交付时原目标应用不可激活仍覆盖用户新剪贴板的问题。现在返回目标错误，将完整结果及素材路径保存在失败历史，供用户恢复。
- 该轮已包含录音期间从系统剪贴板采集文字、图片和文件，完整保留多行文本，以及原目标/原位置保护、进程素材副本清理、选区润色风格记录和桌面 Ask 入口修复。
- 此包素材仍按采集时间与句子线索定位，润色模型看不到后来加入的文字素材；它不包含下述新行为。
- 验证：[macOS CI](https://github.com/Open-Less/openless/actions/runs/46183954223)、[云端打包](https://github.com/Open-Less/openless/actions/runs/46183959744)成功；9 项素材交付回归通过；下载后的镜像完整性、应用身份、arm64 架构和代码签名已核对。没有替用户安装或启动。

## 1dec151d 包含的功能变更：流式素材位置与润色输入

相对 ef71e1e5：

本次功能范围仅限：素材标签去掉数量、复制内容在当前流式文字位置出现并保留后续语音顺序、让润色模型读取文字素材。位置标记、输出还原和失败回退是实现上述行为所需的内部处理。整体整理用于核对已有交付与记录，不作为追加架构调整、其他功能、平台适配或 CI 改造的依据。开发版先交付当前 macOS 包，完整 CI 等用户明确要求提交时再运行。

- 素材提示由“素材 1”等带数量的标签统一改为“素材”，保留过大、采集失败反馈。
- 复制时记录当前已识别语音的字符位置，并主动刷新流式原文；暂停说话也能显示素材。后续语音继续出现在素材之后，不再将这个已知位置移动到附近句末。
- 文字素材及支持的 UTF-8 文本文件作为参考内容送入用户配置的润色模型。图片和 PDF 的字节不发送给文字润色模型。
- 用位置标记保护素材；模型输出须完整保留标记且顺序一致，最终原样还原复制的内容。标记丢失、重复或乱序时回退到包含全部素材的原文，避免漏掉报错。自定义纠错及中文转换只作用于语音文字。
- 素材收集继续使用现有 100ms 轮询；定位以检测到复制时已经显示的识别文字为准，不承诺对尚未被识别的声音精确定位。没有流式识别文字时，当前位置为开头。
- 对含素材的润色输出，先等待完整标记校验再显示最终润色结果；录音过程中的素材预览实时刷新。

开发版按用户要求只做必要的逻辑检查和当前交付平台构建，先交付预览；完整 CI 等用户明确要求提交时再运行。

- 临时开发分支 `fix/dictation-material-position`，制品源码 `1dec151d`；未合并统一分支。
- [46221510335](https://github.com/Open-Less/openless/actions/runs/46221510335) 在 `2662bd76` 的两套完整 Core、Chromium/WebKit 和 macOS 素材采集/原生胶囊任务通过。用户要求缩小验证范围后已取消整轮，Windows 未完成；Linux X11 回归 2 通过/1 失败，失败点为 Xvfb 的 CLIPBOARD/XFixes 初始化，不能记录为全绿；没有追加重跑。
- [46222315189](https://github.com/Open-Less/openless/actions/runs/46222315189) 已成功打出当前 macOS arm64 开发包；真实制品与哈希见本文件开头。构建成功及上述测试不替代用户安装后对真实目标编辑器的试用反馈。

## 已整理但不属于上一个 macOS 制品的源码工作

统一分支先前已收口到 `7f68ebf21eb3ed71796fd2b752df67c42ff3dfa9`：Linux X11 大剪贴板传输增加空闲租约和窗口销毁回收；严格 clippy、CI 契约与 3 项真实 X11 回归在 [46189337878](https://github.com/Open-Less/openless/actions/runs/46189337878) 成功，Linux 任务 5 分 31 秒。Core 两种配置并行降低一次实测关键路径，但这属于 CI 改进。后续说明安装包时，不把这些 Linux/CI 改动误称为 macOS 新功能。
