# E2EE `recovery_required`：capsuleDisplayModeV2 回滚修复

## 真机证据与根因

真机诊断确认多出的字段是 `Preferences / capsuleDisplayModeV2`。临时探针实际写入应用缓存的 `sync-recovery.log`，不是 hilog；读取 hilog 后，另通过 HDC debug 文件接口获取了该无敏感值探针。

`capsuleDisplayModeV2` 为可缺省字段。旧镜像没有 V2；首次应用带 V2 的目标后，若事务失败，恢复必须将它回滚到“不存在”。原生 `preflight_native` 从当前偏好重建目标，只清理了 `translationShiftTapCount` 这个已知可缺省字段，却保留了当前已部分写入的 V2。旧的 before 镜像未提供 V2，无法覆盖它，因此回滚后的导出多出 V2，`replace_and_verify` 严格校验失败。journal 保持 Prepared / journalReady，后续启动重放同一 before 镜像仍然失败，Core 正确锁住了同步和普通写入。

鸿蒙同步密码输入、`cloud_sync_e2ee_unlock`、preview / apply_restore、local / cloud 冲突选择已有接线。这次不是云端密码输入缺失，也不是需要新增另一套“恢复口令”。云端密码不能解开本机系统密钥保护的 journal。

## 修复与安全边界

- 将 `capsuleDisplayModeV2` 纳入 Core 可缺省偏好分类。原生重建先移除当前的该字段，再由经过验证的目标镜像决定它是否存在。
- 普通恢复遇到旧客户端未提供 V2，仍由既有 `materialize_receiver_fields` 保留接收端值；明确删除或 authenticated journal before 中的缺省才会清除。扩展屏幕模式的旧键兼容投影、验证与冲突规则保持不变。
- 不放宽 `replace_and_verify` 的文档/墓碑完全相等校验，不删 journal，不重置 generation、密钥或用户数据，不绕过独占租约和恢复屏障。现有 journal 无需改格式。
- 鸿蒙页面区分本机恢复重试和云端密码解锁。prepare 失败不再错误展示“设置新密码”；恢复成功后继续原有解锁、冲突审阅及开启链路。立即同步遇到 locked / conflict / recovery 状态会进入对应 prepare 流程。
- 删除临时文件 logger、所有探针和额外 log 依赖；启动时仅清理诊断包留下的指定缓存文件 `sync-recovery.log`。

## 回归

- 新增失败对照：首次导入 V2 后注入凭据写入失败；修复前本应成功回滚的用例返回 `RecoveryRequired`。
- 修复后覆盖 Linux / Harmony profile 的即时回滚、双重写入失败、真实 journalReady 标记、重新打开仓库后的 journal 重放；导出等于 before、generation 不变、屏障释放、后续偏好写入成功。
- 新增 V2 缺省保留和明确 tombstone 清除用例。
- Node 执行真实 ArkTS controller / EncryptedSync / HarmonyApi，新增 locked、conflict、recovery 路由和恢复失败重试；原有云端优先/本机优先、Asset 落盘重试、单次 preview 与后续同步测试继续通过。

| 门禁 | 结果 |
| --- | --- |
| `node --test openless-all/app/scripts/harmony-*.test.mjs` | 208 passed，0 failed |
| Harmony Rust 全量 | 30 passed，0 failed |
| Core Rust 全量（含集成/文档测试，去除子进程重复统计） | 2452 passed，14 既有 ignored，0 failed |
| Harmony scripts 全部 test-*.cjs + 真实 Rust C ABI + 生产 C++ N-API 合同测试 | 通过 |
| `devecocli check lint entry/src/main/ets` | 0 errors，130 warnings |
| ArkTS / 原生签名 HAP 构建 | BUILD SUCCESSFUL |
| 签名前资源 ID 门禁 | 53 references match restool |
| HAP 验签 | signature verified |

所有构建沿用调用方 `CARGO_TARGET_DIR`。未修改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，未新增 ArkUI API、AttributeModifier 或动画调用。

## 真机交付

- 设备 `192.168.1.3:38563`，`hdc install -r` 返回 `install bundle successfully`，`aa start` 返回 `start ability successfully`。
- 版本 `2.0.4` / `244`，签名 HAP SHA-256：`e198c6b23a4dab43b5822fd4a080188520d224e6ed0fc6d63dedac0a91f2ec16`。
- 安装前真机 generation 为 60，pendingRestore 非空且 journalReady=true。
- 安装启动后同一真机 generation 仍为 60，incompleteMutations=[]，pendingRestore=null，completedRestores={}。这证明原有恢复事务由正常事务流程完成回滚，而非清空数据；临时探针缓存文件已不存在，应用进程存活。
- 未代输用户同步密码、未自动选择用户线上冲突或改写云端内容。两种冲突到继续同步的闭环由真实 HTTP/E2EE Core 回归及 ArkTS 回归验证；线上账号最终密码解锁/冲突操作仍由用户执行。

本机执行记录：`/data-win/openless-cache/agent/scratch/harmony-capsule-recovery/`。不提交设备日志、账号标识、密钥或签名材料。
