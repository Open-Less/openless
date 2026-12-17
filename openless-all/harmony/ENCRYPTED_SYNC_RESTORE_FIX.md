# 鸿蒙加密同步冲突恢复修复

## 根因与链路核查

`SettingsPage.saveSyncPassword` 的冲突选择原来已经正确发送
`mode: "merge"`、`side: "cloud" | "local"`、`previewId` 和完整冲突 ID。
Rust `RestoreMode` / `ConflictSide` 的 Serde 名称与它们一致；不是把
`cloud` 改为 `remote` 就能修复的问题。

真正的阻塞在宿主装配：`build_unstarted_host` 没有调用
`OpenLessBackend.bind_restore_runtime_effects`。Core 原生恢复路径在
`restore_scope_with_android_revision` 中先检查这个必要的收敛钩子；缺失时返回
`DocumentError::Unsupported`（云同步公开原因 `sync_documents_unsupported`），
拒绝进入恢复事务。Keep Cloud 所走的 merge 和 replace 都受影响。
原 Node 测试直接模拟 apply 成功，未执行真实原生恢复，因此没有发现缺口。

恢复授权采用 Core 保存的单次 `previewId`，并检查云端 observed revision、
本地 generation、账户/服务器/vault/key scope；不是设置接口的
`expectedRevision`。设置接口继续使用 revision CAS，恢复后必须重新读取它。

## 修复

- 在凭据 hydration / `__credentials_ready` / `backend.start()` 之前绑定
  `HarmonyRestoreEffects`，冷启动恢复也能使用同一钩子。
- 钩子使用 Weak Backend 引用，收敛系统代理偏好和 Core 临时解释器状态；
  不在恢复独占租约中再次调用普通设置写入，不制造引用环。
- 不绕过 SQLite recovery/consolidation 屏障，不自动批准有损恢复，不清除
  E2EE restore journal 来掩盖错误。恢复事务、验证、rollback 和 scope 检查仍由 Core 执行。
- `HarmonyApi.native` 仍在调用前后等待 Asset 凭据队列落盘并确认。若 Core 已
  成功恢复而后置 Asset 写入失败，只在内存保留该请求的公开状态回执；相同请求
  重试先补写/确认 Asset，不再次消费 preview。新预览和账户/密钥转换会作废旧回执。
- 页面在 apply 成功后立即消费本地 preview 引用。后续开启同步失败时只重试
  `set_enabled`，不会重新 apply 或用已清空的密码 unlock。
- 开启成功后重新读取页面设置快照及 revision；恢复/开启时刷新 IME 配置镜像。
  IME 镜像发布失败不会把已提交的恢复误报为失败，后续开启步骤可再次发布。
- 新的开启流程重置冲突选择；过期预览提供明确的重新审阅提示。

## 自动回归

1. Core 新增真实 HTTP + E2EE 协议测试（数据端口 fixture）：云端优先 merge、
   本地优先 merge、replace、KeepLocal；断言云端数据选择、过期 token 拒绝、
   恢复后 enabled、继续同步成功及后续本地写入上传。
2. Harmony Rust 使用生产宿主和真实 SQLite/凭据/恢复 journal：加密导出、冲突
   审阅、远端选择、generation CAS 拒绝、真实替换、提供商凭据写回队列、恢复
   屏障释放、后续设置写入和 hydration 后冷启动回读。
   这是原生恢复适配器测试，不冒充线上账号云同步。
3. 负向对照：仅移除宿主恢复钩子，同一真实恢复测试失败
   `migration_bundle_unsupported_version`；恢复绑定后通过。
4. Node 执行真实 ArkTS SettingsPage → EncryptedSync → HarmonyApi，注入 N-API / Asset
   平台端口：两种冲突选择、恢复失败不启用、Asset 失败与幂等重试、开启失败不
   重复恢复、设置及 revision 刷新、后续同步。Node 不模拟真实网络加密算法。

验证结果：

| 门禁 | 结果 |
| --- | --- |
| `node --test openless-all/app/scripts/harmony-*.test.mjs` | 200 passed，0 failed |
| Harmony Rust 全量 | 29 passed，0 failed |
| Core Rust 全量（含集成/文档测试） | 2450 passed，14 既有 ignored，0 failed；主测试目标去重统计 |
| 额外 Harmony IME TS / Rust C ABI / C++ N-API 回归 | 通过 |
| `devecocli check lint entry/src/main/ets` | 0 errors，130 warnings |
| 原生 ArkTS / HAP 构建 | BUILD SUCCESSFUL |
| 签名前资源 ID 门禁 | 53 references match restool |
| HAP 验签 | signature verified |

构建继续使用外层 `CARGO_TARGET_DIR` 与 `sccache`。无新增 ArkUI API 或动画 modifier；
`PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets` 无修改。
Linux 不支持 DevEco compat 扫描；不把 lint 或编译表述为额外完成了该扫描。

## 真机交付

- 设备：`192.168.1.3:38563`。
- 最新本地测试签名包：`entry-default-signed.hap`，versionName `2.0.4`，versionCode `244`。
- SHA-256：`7ee40d12fa644d348257908f64cf217c92ad2758bb961fab9bb0e3dabfb99dc3`。
- `hdc install -r`：`install bundle successfully`，未卸载/清除用户数据。
- `aa start -a EntryAbility -b openless.hm.com`：`start ability successfully`。
- PID `62616` 启动后仍存活；进程 hilog 确认 secure credentials restored、core ready，
  未见 JS 崩溃或 `Method not implemented`。系统另有 AceTheme / 可选 AceTransform
  扩展库提示，不能把这类系统日志说成不存在。
- 未代输用户同步密码或操作其线上云端数据；线上账号的最终冲突操作需用户回测。

完整执行日志保存在本机
`/data-win/openless-cache/agent/scratch/harmony-remote-wins/`，不提交设备日志、签名材料或凭据。
