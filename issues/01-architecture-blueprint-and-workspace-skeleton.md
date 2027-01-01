# 01: 三层架构蓝图、深模块抽象契约与极简空仓骨架

**Wave:** Wave 1（审批总闸 — 完成后必须停下等人工确认，再解锁 Wave 2 全部 9 张并行票）
**Layer:** 全局架构契约与根工作区（`Cargo.toml` + 抽象接口 crate + 空 crate 占位）

**What to build:**
在全新 0 行旧代码的空分支上完成三层依赖倒置（Domain / Application / Adapters）顶层规划、所有跨模块极简抽象接口（Port / Seam）与唯一应用门面（`CoreFacade`）契约定义，以及预置全部独立 crate 空占位的极简工作区骨架。本票交付完架构蓝图、底座复用审计与空骨架后**立即停下等待人工审阅拍板**，不编写具体业务实现。

核心交付内容：
1. **三层目录与 Crate 依赖拓扑蓝图（好维护、找得到、读得少、不牵连）**：
   - 严格划分 `crates/domain/*`（纯业务规则与抽象端口，零 IO/UI/OS 依赖）、`crates/application`（用例组装与唯一最高门面）、`crates/adapters/*`（全部具体实现，细节依赖抽象）与 `apps/desktop`（极薄组合根）；
   - 确保编译期强制零循环依赖（SCC = 0），并保证桌面端与二期移动端（iOS/Harmony/Android）共用同一核心门面。
2. **深模块极简接口契约（解锁 Wave 2 九路并行）**：
   - 遵循“简单的接口、深度的功能（Deep Modules）”与“依赖抽象而非具体（DIP）”，定义全部核心领域值类型、跨模块最小抽象端口（存储、凭据、供应商传输、音频、文本投递、宿主文档、系统权限、窗口控制、时钟、同步/市场端口）以及 `CoreFacade` 命令/快照/事件流契约；
   - 接口做到方法少、参数简、不变式清晰、跨模块传递干净，让 Wave 2 的 9 张并行票只需依赖本票抽象即可独立用内存 Fake 跑通 TDD，彼此零代码冲突。
3. **底座审慎复用审计报告**：
   - 逐项审计外部只读参考源码中的 E2EE 云同步底层（`sync-protocol` / `sync-client`）以及离线备份中的必要底层 `vendor/` 补丁（如 GPUI 悬浮窗补丁、CPAL 音频补丁），明确“经审计可迁入清单 / 必须彻底重写清单（如旧核心里混乱的客户端同步胶水）/ 绝不引入清单”；静态视觉资产（图标等）注明延后在装配期按需迁入即可。
4. **预置空占位的极简根 `Cargo.toml`**：
   - 所有依赖版本与内部 crate 路径集中在根 `[workspace.dependencies]`（现阶段仅含契约所需的极简基础依赖），预建 `02`～`13` 各自独立 crate 的空目录与占位 `Cargo.toml`（成员只写 `{ workspace = true }`），彻底消除 Wave 2 九路并行时的工作区文件冲突。

**Blocked by:** None (can start immediately)

**Context Fence（上下文读取白名单与禁区）:**
- **允许读取**：本票文件、`AGENTS.md`、`SPEC.md`；仅通过 `git ls-tree -r --name-only refactor/l0-clean-slate` 与 `git show refactor/l0-clean-slate:<path>` 只读查阅本地参考分支的顶层模块结构、`sync-protocol`/`sync-client` 接口（**严禁 `git checkout` 切离 `main`**），以及只读查看离线备份 `/Users/lvbaiqing/Project/openless-part1-archive/00-full-backup-20270102-052445/pre-cleanup-full-source-snapshot.zip` 中的 `vendor/` 补丁说明（用于底座复用审计）。
- **严禁读取**：`issues/` 下其他编号的本地票（`02`～`14`）；GitHub 云端旧 README、历史 Issue、历史 PR 或旧 CI 文件；严禁把旧代码结构复制进新分支。

**Status:** ready-for-agent

- [ ] 产出三层（Domain / Application / Adapters）Crate 拓扑蓝图与依赖方向表，架构层面保证零循环依赖且全平台共享唯一核心门面。
- [ ] 完成全部核心领域值类型、抽象端口（Port Traits）与 `CoreFacade` 极简接口契约，满足“简单的接口、深度的功能”且不泄漏任何 UI/DB/HTTP/OS 具体类型。
- [ ] 产出底座审慎复用审计清单，清晰界定可迁入底座（E2EE 底层与必要 vendor 补丁）与必须按 TDD 从零重写的模块（含旧客户端同步胶水）。
- [ ] 落地极简根 `Cargo.toml`（单点 `[workspace.dependencies]`）及 Wave 2～4 全部独立 crate 空占位，`cargo metadata --no-deps` 与轻量 `cargo check --jobs 4` 通过。
- [ ] 交付蓝图与审计报告后立即停下，等待人工拍板后再启动 Wave 2 大规模并行。
