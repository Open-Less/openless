# 07: E2EE 云同步干净重接与风格包市场适配

**Wave:** Wave 2（可与 `02`～`06`、`08`～`09`、`12` 同时并行，零代码冲突）
**Layer:** 适配层（`crates/adapters/sync` + `crates/adapters/marketplace`）

**What to build:**
按“审慎复用已重写好的底层引擎、彻底重写混乱的客户端同步胶水”原则，将后量子混合端到端加密云同步（Epsilon+）与风格包市场以干净、依赖抽象的适配器形态接入新架构，同时暴露平台中立的同步命令边界供二期移动端（iOS/Harmony/Android）直接共用。

核心行为：
1. **迁入审计通过的 E2EE 底层并重写解耦同步适配**：
   - 依据 Ticket 01 审计结论迁入干净的 `sync-protocol`（Epsilon+ 纯协议）与 `sync-client`（`SyncEngine` 端口引擎），绝不自研或重写密码学原语；
   - **彻底抛弃旧 `core` 中纠缠在一起的同步胶水**，在 `adapters/sync` 中仅通过 Ticket 01 定义的抽象端口（文档快照、本地账本、凭据、WebDAV 目录）实现同步编排；
   - 覆盖同步范围控制（核心数据 / 历史与活动 / 可选凭据，凭据默认不上传）、加密告知确认（未同意暂停）、官方服务与自建 HTTPS WebDAV、设备配对/恢复词/撤销及断开清理，并保持桌面与移动端统一同步命令契约。
2. **风格包市场兼容适配**：
   - 在 `adapters/marketplace` 实现 GitHub OAuth 设备流登录、市场列表查询、详情查看、点赞、下载安装与上传管理；
   - 严格保持与现有线上风格包市场服务端协议兼容（不改动服务端仓库）。

**Blocked by:** 01: 三层架构蓝图、深模块抽象契约与极简空仓骨架

**Context Fence（上下文读取白名单与禁区）:**
- **允许读取**：本票文件、`AGENTS.md`、`SPEC.md`、Ticket 01 产出的抽象契约、复用审计报告与本票 crate 占位；仅只读查阅外部参考源码中的 `sync-protocol`、`sync-client`、`mobile-sync` 命令契约、`shared/sync-disclosure.json` 以及市场客户端/GitHub 身份模块。
- **严禁读取**：`issues/` 下其他本地票；GitHub 云端旧 README/历史 Issue/历史 PR；外部参考源码中无关的 UI 或其他业务模块。

**Status:** ready-for-agent

- [ ] 迁入的 `sync-protocol` 与 `sync-client` 保持单向无环依赖、零密码学自研重写，并完全脱离旧 `core` 胶水类型。
- [ ] 通过本模块极简公开接口 + 内存 Fake WebDAV/账本/凭据端口编写黑盒 TDD 测试，提供先红后绿证据：覆盖建库、双端合并、范围过滤、告知未同意暂停、设备撤销与断开清理。
- [ ] 提供平台中立的统一同步命令边界，确保二期 iOS/Harmony/Android 可直接复用同一同步核心。
- [ ] 风格包市场在 Fake HTTP 传输下通过 TDD 验证：GitHub 设备流登录、列表/详情/点赞/下载/上传，兼容现有线上协议格式。
- [ ] 新增依赖汇总汇报供根 `[workspace.dependencies]` 统一归口，不引入重复的 HTTP/TLS 版本栈。
