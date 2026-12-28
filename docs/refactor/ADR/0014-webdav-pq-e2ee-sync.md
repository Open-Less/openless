# ADR 0014 · 标准 WebDAV + 抗量子混合端到端加密统一云同步（Epsilon+）

## 状态

已采纳（取代 [ADR 0011](0011-sync-v2.md) 与 [ADR 0013](0013-portable-sync.md)）。

## 决策

1. **统一标准 WebDAV 传输**：官方云同步（`https://apic.openless.top/dav/<opaque-tenant>/`）与用户自带标准 WebDAV（Nextcloud / Apache / Caddy / 坚果云等）运行完全相同的 [sync-client](../../../crates/sync-client/) 增量同步引擎，仅依赖标准 RFC 4918 WebDAV 方法（`MKCOL / PROPFIND / GET / HEAD / PUT + If-None-Match:* / If-Match / DELETE`），零私有同步协议。
2. **零知识抗量子混合端到端加密（Epsilon+）**：由纯内层 [sync-protocol](../../../crates/sync-protocol/) 实现，采用成熟公开算法库（X-Wing ML-KEM-768+X25519、ML-DSA-65 + Ed25519 双强制签名、XChaCha20-Poly1305、HKDF-SHA256、Argon2id 本地设备种子可选口令保护），每台设备独立随机身份与密钥对、独立离线高熵恢复密钥、诱饵接收槽、单设备撤销与纪元密钥轮换、严格七字段规范 AAD 绑定路径/库/代次/父摘要；仅允许一个可变签名加密索引（4 KiB 内联快路径，常规单条编辑 1 次条件 PUT、零孤儿）加扁平随机不可变密文块、32 前驱窗口 + 不可变祖先证明页、流式逐块 SQLite 暂存与分范围选择同步（`Core` 默认开启，`History`/`Credentials` 显式授权且凭据块严禁压缩）。
3. **GitHub 身份解耦**：保留现有 GitHub Device Flow 登录，剥离出 `MarketplaceConfig` 成为独立身份边界；官方 `/auth/sync/` 代理核验 GitHub 数字账号后立即丢弃上游令牌，仅签发绑定匿名租户目录的 15 分钟 DAV Bearer 会话；退出或断开同步不影响市场登录与本地数据，自带 WebDAV 绝不接触 GitHub 令牌。
4. **全量退役旧包袱（Zero Legacy Debt）**：彻底移除 V1/V2 快照协议、S3/Azure/GitHub 私有仓库适配器、旧 35 个双套同步命令及市场旧 `/me/sync` 表与路由；`openless.sqlite3` 本地数据、离线迁移包、本地恢复日志、录音与模型凭据 100% 保留。
5. **全端一致接入**：由 [Core](../../../crates/core/src/sync/) 暴露唯一统一命令与事件面，覆盖 macOS、Windows、Linux（GPUI）、iOS、Android 与 HarmonyOS 全部客户端；服务端由独立仓库 [services/cloud-sync](../../../services/cloud-sync/) 承载。
