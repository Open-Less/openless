# 鸿蒙 PR #1276 · Pass 1 后端接线与状态机

本批仅处理分片 3 的 P1-1/P1-2/P1-3/P2-4/P2-6，不调整无关 UI、布局或动效。

## 修复边界

- **有效听写路由**：App、IME、模型页和设置摘要共用 `usesSystemDictation`。只有传统管线且系统识别未关闭时才启动系统识别；旧同步快照中的 Omni + system=true 也不会误走系统识别。切多模态的 revision-bound patch 同时关闭系统识别；Host 约束旧调用方，Omni 选用与关闭系统识别在同一串行变更内完成，偏好提交失败时恢复原 Omni 元数据。
- **识别完成交付**：`SystemSpeech.takeCompletion()` 为破坏性读取；HarmonyApi 提供可预先认领、仅认领一次的完成 Promise。自然结束与手动结束走同一结果，速记/问答各由认领者追加，停止按钮不重复追加。取消拒绝等待者；旧会话的迟到停止不能拒绝或清空新会话。
- **Core 外部转写完成入口**：系统主听写和 IME 将识别文本送进 Core，执行纠错、已配置风格润色、短文本策略、翻译和共享历史落库，不开启音频/ASR provider。鸿蒙已配置的翻译目标传给 Core 的翻译判定，显式参数仍可覆盖。后处理失败保留已识别原文并在历史标记 `polishFailed`；空结果不落库。独立系统语音试用不调用这个入口，仍不写历史。
- **学习建议**：Host 直接读取 Core `pending_corrections()`，移除虚构的 startup snapshot 字段。成功空数组才表示无建议；读取失败保留上一份列表并展示错误，不伪装成空队列。
- **自建 E2EE**：在市场 GitHub 状态查询前独立读取 E2EE 本地状态；市场未登录或读取失败都不隐藏自建服务器/Token 入口。同步账户单独展示；GitHub 退出后重新读取 E2EE 状态，不把仍有效的自建账户清空。

## 验证

- Node：`node --test openless-all/app/scripts/harmony-*.test.mjs`。
- 鸿蒙 IME Node fixtures：全部 11 个 `harmony/scripts/test-*.cjs`，使用真实 TypeScript 模块/SDK mocks；live controller、draft 使用本次 host cdylib 的 C ABI。运行这些脚本时必须传入编译模块/TypeScript 路径以及 `IME_HARMONY_LIVE_LIBRARY`，不能无参数运行后把 fixture 初始化失败算成产品回归。
- Rust/Core：`cargo test --manifest-path openless-all/app/Cargo.toml -p openless-core -p openless-harmony-host --locked -j 2`。
- 新增行为覆盖：自然/手动完成、停止竞态、单次消费、取消与旧会话迟到、新结果追加；Core 纠错/润色/显式翻译/历史及失败原文保留；多模态原子偏好和重启持久化、失败 Omni 选用；Core 实时建议队列和读取错误；无 GitHub 登录及市场查询失败下的自建 E2EE。
- 官方全量 lint、Rust/Rime → N-API → ArkTS/HAP 构建，以及签名前资源 ID 门禁。

最终结果：Node **232 项通过 / 0 失败**；全部 **11 个鸿蒙 CJS fixture 通过**；Rust/Core **2560 项通过 / 0 失败 / 14 项仓库既有忽略**（不重复计子进程重跑），其中 Harmony host **39 项通过**；Doc-tests 通过。官方全量 lint **0 errors / 132 warnings**，未关闭规则。

最终原生构建成功（34 个 Hvigor task，真实 ArkTS 编译）；签名前资源门禁 **53 references match restool**，签名和 HAP 验证通过。`verify-harmony-native-artifacts.py` 校验 HAP 的 Rust allocated sections 和 N-API 均来自本次构建、与继承的 target 产物一致；源码与 staging 的全部 `.ets`/`.ts` 按 SHA-256 一致。IPC audit 与原型图标检查通过。

最终构建目录：`/data-win/openless-cache/agent/scratch/harmony-pass1-backend/project`。构建/签名与测试产物不加入提交。

## 红线

继承原有 `CARGO_TARGET_DIR`，不覆盖、不清理 Cargo 缓存；未运行 AOCI。`PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 及签名前资源 ID 门禁不改。没有新增平台 API，最低兼容版本仍为 API 23；本机 Linux 不支持官方 compat 扫描，不把 SDK 构建当成 API 23 实机认证。本批不执行真机识别或自建服务器网络联调，不声称这些实机项已通过。

只推送：`git push fork harmony-ime-alignment:feat/harmony-native-ui`。
