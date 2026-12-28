# Epsilon+ 接入指南

Core 只依赖 `openless-sync-client`。纯协议从 `openless_sync_client::protocol` 访问。客户端不打开数据库，也不选择系统钥匙串。由 Core 在组装入口为每个保险库和设备注入一个 `Directory` 与一个 `LocalLedger`，同一绑定只运行一个写入者。

## 建库与加入

1. 用 `DeviceIdentity::generate()?` 得到设备和独立种子。把种子放进系统凭据库。重开时用 `DeviceIdentity::from_seed(&seed)?`。需要额外本地口令时用 `protocol::vault::{lock, unlock}`，绑定保险库名。
2. 首台设备用 `RecoveryRoot::generate()?`，离线备份 `root.phrase()`，要求用户回读校验。通过 `root.address()?` 取得 `Address`。常驻设备只保留公开地址和自己的种子。恢复根不可写入日志、数据库、云端或设备凭据库。
3. 官方账户用 `OfficialAuthBrokerClient::new()?`，导入 `AuthBroker` 后调用 `capabilities`、`github(Zeroizing<String>, Option<&str>)`。通过返回的 `auth::AuthSession::directory(&addr.vault)?` 构造目录。会话管理使用 `sessions`、`revoke`、`logout`。自建 WebDAV 根据目标站点的认证方式调用 `HttpWebDavDirectory::basic(base, &addr.vault, user, password)?` 或 `HttpWebDavDirectory::custom_bearer(base, &addr.vault, token)?`。只能使用该站点签发的凭据。首次启用或目标变化时先运行 `directory.probe_capabilities().await?`。持续弱标签会停写，重新探测成功后才恢复。
4. 调用 `SyncEngine::attach(local, directory, addr, who, scopes)?`。全选用 `SyncScope::ALL.into()`。首次建库显式调用 `create(&root).await?`。随后释放恢复根。常规同步调用 `sync().await?`，断网或 404 保留本地数据，不自动建库。
5. 加入时从可信设备传递地址和 `pin()?`。新机调用 `pairing_request(&pin)?`。核对新机 `identity()` 的完整指纹后，旧机执行 `approve(request, fingerprint).await?`，新机执行 `enroll(&receipt).await?`。请求和回执通过可信通道传输，直接使用 `serde_json::to_vec/from_slice` 保留签名原文。管理操作遇到竞争，先同步再由用户重新确认。已提交但丢回执可用 `receipt(subject)?` 补发。
6. 离线恢复时用新设备种子和 `RecoveryRoot::from_phrase(&phrase)?`，调用 `recover(&root, optional_receipt).await?`。恢复期间若遇竞争或中断，可再次调用该方法核对旧提案。没有另存的可信回执时，首次恢复不能判断服务器是否返回有效旧版本。
7. `member_ids()?` 返回可撤销的设备指纹，`revoke(id).await?` 排除设备并换钥，`rotate().await?` 主动换钥。另行撤销官方会话或轮换自建服务密码。已交付的历史内容无法收回。授权链上限为 128 次变动，含离线根最多 32 个收件人。普通编辑不占用授权次数。

## 会话保存与回环测试

`auth::AuthSession::protected_export()?` 返回包含明文令牌的 `Zeroizing<String>`，只可直接写入系统保护的凭据库。恢复时调用 `AuthSession::from_broker_response(export.as_bytes())?`，会重新校验目标、租户和有效期。禁止记录导出内容。

仅测试构建或显式启用 `test-loopback` 时，可用 `OfficialAuthBrokerClient::with_loopback_origin("http://127.0.0.1:8790")?`，也接受 IPv6 回环地址 `[::1]`。传入根地址，客户端会拼接 `/auth/sync`。回执的 `davRootUrl` 必须使用同一来源及端口。测试仅使用合成凭据，生产构建不启用此功能。

## Core 账本事务

[端口定义](src/ports.rs) 与 [内存参考实现](tests/support/mod.rs) 给出了全部方法。内存实现仅用于测试。生产账本使用受保护的本地存储，凭据内容留在系统凭据库，保护临时表、待发队列、冲突副本和备份。不得把真实密钥或内容记录到错误消息里。

- `bind` 校验保险库和设备，`anchor` 保存 `Anchor { tag, head, grants, scopes }`，其中标签保留双引号。每次编辑原子更新工作值、单调递增的待发序号和 `generation`。`outbox_cut` 只统计所选范围。`scan` 按稳定顺序逐条交付，整理时包含全部工作值和显式删除。
- `save_intent` 比较代次和锚点，冻结 `Intent` 的原始密文、文件名、条件及对应工作值。恢复特例的本地锚点为空，`expected` 是远端父标签，`cut` 为零。重启用 `load_intent` 恢复原范围后重放。其他范围等结清后再用 `set_scopes` 切换。网络等待期间不持有数据库事务。
- 每写入或核对一个不可变对象，引擎调用 `record_upload(generation, head, path)`。宿主核对代次、提案密文和对象归属，原子更新 `Intent.uploaded`，不更改本地代次、冻结值和待发队列。旧日志缺少该字段时按空集合处理，手写结构体需加 `uploaded: Default::default()`。默认方法保留旧宿主兼容性，支持重启续传的账本需实现该方法。
- WebDAV 遇 429 时按 `Retry-After` 秒数或 HTTP 日期等待，带随机延时，单次请求最多重试两次。等待超过 30 秒时返回限流状态，该目录及其克隆共享冷却时间。保留同一目录实例，稍后再次运行 `sync`。
- `begin_pull_stage` 丢弃未完成暂存，`stage_block_records` 按 `(scope,id)` 顺序覆盖暂存行，后到的值优先。单块校验失败不改变工作值和锚点。下次开始时清理遗留暂存。
- `commit_staged_pull` 核对代次。仅 `Outcome::Published` 先按冻结值推进基线，并清理已发布范围内不超过 `cut` 的序号。`LostRace` 与 `Pull` 保留原基线。用 `merge_versions(base, local, remote)` 逐键合并一次，更新基线，把仍有差异的工作值重新入队。合并、锚点、清理暂存和已结算意图必须同事务完成。单独的 `clear_intent` 仅用于已核实未发布的提案，清理日志和冻结副本，保留工作值与待发队列。遇到 507 时引擎先回读核对，确认未发布后可执行 `collect_garbage` 或 `checkpoint`。无法验证时保留日志。两台设备同时建库时，落败设备使用同一离线钥匙执行 `recover`，认证胜出的历史后加入，再运行 `sync` 发布本地编辑。
- `LocalRecord { scope, id, versions }` 按范围和稳定业务键分组。`Versions = BTreeSet<Option<String>>`。缺席保持原样，集合内的 `None` 才代表删除。使用规范化字符串表示业务值。禁止普通编辑覆盖未决冲突。`conflicts()?` 列出冲突，`resolve(&reviewed, choice)?` 必须比较完整候选集合再入队。代次或候选已变时返回 `Fault::Busy`，存储故障返回 `Fault::Storage`。
- 词典、风格、可迁移偏好归 `Core`，历史归 `History`，密钥归 `Credentials`。凭据必须独立分块且禁止压缩。重新启用范围后先执行 `sync` 补齐基线。只有全范围完整时可以 `checkpoint`。用 `needs_checkpoint` 调度空闲整理。活跃设备写入或显式 `acknowledge` 推进确认水位。`collect_garbage` 只条件删除已退役且全员确认的块，保留证明页、授权、墓碑和未能证明可删的孤块。

## 迁移与验证边界

旧 `types`、`crypto` 和快照传输入口已移除。Core 的 `local_migration_bundle/container.rs` 仍依赖 `LogicalDocument`。将本地迁移需要的 `DocumentKind`、`LogicalDocument`、`DocumentSet`、`SourceDevice`、`Tombstone`、`Revision` 和对应校验留在 Core 本地格式模块。同步桥按业务记录映射到 `LocalRecord`，无需向新协议传入旧远端版本号。

普通小编辑可一次条件 PUT 完成。超过 4 KiB、写凭据、每 32 个前驱归档证明或遇到弱标签时会有额外请求。数据块目标 1 MiB，单块解压上限 8 MiB，入口上限 2 MiB。拉取逐块交付，发布提案仍持有该批加密文件。内存测试证明逻辑总量超过 34 MiB 可同步，不代表生产 SQLite 峰值内存或磁盘保密性已验收。

在仓库根目录运行以下命令。系统 Apache 测试仅在 macOS 启用，使用临时回环目录和单进程模式，回环模拟器另外验证两个 PUT 同时在途。

```sh
cargo test --offline -p openless-sync-protocol -p openless-sync-client --release
cargo clippy --offline -p openless-sync-protocol -p openless-sync-client --all-targets -- -D warnings
node crates/sync-protocol/interop/verify.mjs
git diff --check
```
