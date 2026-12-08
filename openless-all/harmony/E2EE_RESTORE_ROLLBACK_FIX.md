# 鸿蒙 `sync_restore_rolled_back`：无损恢复投影与全域往返核查

## 本次真机根因

先按要求抓取 hilog。原正式构建没有 Core 内部恢复日志，已有日志不能证明具体失败原因；覆盖安装 schema-only 诊断包后，用户再次触发恢复，hilog 得到多条：

```
OpenLessSync: stage=verify domain=Channels field=record path=order.value
```

HarmonyCredentials 的同步导出使用 `CredentialMetadata.list_channels`。这是 UI 列表投影：启用项前置，按 order/id 排序后从零重新编号。云端 Channels 的 order 可能因合并、设备本地 ASR 分流而有间隔/重复，禁用项也可以位于中间。恢复准确保存这些原始值后，再导出却改变 order，严格相等校验失败。此次回滚成功，所以表现为 `sync_restore_rolled_back`，而不是再次卡在 recovery required。

修复为单独的无损 `sync_channels` 投影，Harmony 同步导出不再经过 UI 排序/编号。普通 UI 行为不变。保留 active、enabled、order 和 provider 凭据，不对远端顺序进行“清洗”。

负向对照：生产 Harmony 宿主的真实仓库、凭据、加密 migration container、恢复 journal 测试中，恢复 order=2/17 且禁用/启用混排的 ASR/LLM 通道；只换回原 UI 接口即稳定返回 `migration_bundle_restore_rolled_back`。修复后通过。Migration container 测试复用云同步的同一原生恢复适配器，不冒充用户线上账号验收。

## 全域核查与一并修复

覆盖全部 11 个 DocumentKind，而非只对 Channels 打补丁。恢复前的规范化要求保留原有每一个值；缺失的 serde 默认字段在写 journal 前补全。会改变现有值或丢失字段的转换在 journal/写入之前拒绝。写后仍严格比较文档和 tombstones，不跳过字段。

| 域 | 写入 / 重新导出检查与处理 |
| --- | --- |
| Preferences | 对全部已导出 portable 字段往返测试，修改布尔值验证真实目标；嵌套 `styleSystemPrompts` 等稀疏旧快照的默认值提前无损物化。使用当前 codec 的本机迁移默认标记，避免缺失 `streamingInsertDefaultMigrated` 将 portable false 错误迁回 true；V2 capsule 的 legacy shadow 仍由逻辑协议验证器管理。显式钳制/值改变在写前拒绝。 |
| UiPreferences | locale/fontScale 与未知嵌套 UI 对象、snippet 形状的扩展按值保存，不丢内容。 |
| Channels | 原始 order/active/enabled 无损读回；补齐缺省 configuration。 |
| ProviderCredentials | 与公开 configuration 的单边缺省投影无损补齐；两边同一账号存在不同值时写前拒绝，不静默覆盖。 |
| Dictionary | 真实 SQLite payload、Unicode/空格/备注/启用状态/命中数/排序，补齐旧缺省字段。 |
| VocabularyPresets | custom/override/builtin 路径、短语内容与重复项、order 缺省，使用同一验证/规范化目标。 |
| Corrections | 真实 SQLite payload、source/enabled、旧缺省字段与排序。 |
| StylePacks | pack/example 可选值、kind 的已发布内置映射、icon 独立资产路径与公共内容分离；完整 pack serde 投影在写前验证无损。 |
| History | 全字段 payload 的既有真实回归（205 条，超过 UI 列表上限）、顺序、references、设备本地媒体可用性隔离、缺省字段。 |
| Activity | source device/day provenance、count/chars/duration 不丢失。 |
| DeviceProfile | 只规范化本机 profile 的嵌套值和本地 ASR 配置，windowPositions/凭据全量往返；外机 profile 仍原样保护保存。 |

还发现并修复了 configuration/accounts 的双向投影风险：仅有公开 configuration 时原生写入会将其复制到 accounts，或仅有 accounts 的公开设置时重新导出会补 configuration。现在写 journal 前对两个投影无损补齐，包括本机 DeviceProfile 的设备 ASR 通道；已有不同值不猜测优先级，直接拒绝。新增冲突写前拒绝、generation 不变和无 journal 残留断言。

IME 实验短语/snippets 是 ArkTS `actorPro` 设置中的 JSON 字符串，由系统 Preferences 保存，并非当前 E2EE DocumentKind 的独立表；不能声称本次新增了它的云同步支持。对已纳入 E2EE 的未知嵌套扩展测试了 snippet 形状对象的逐值往返，也执行全部既有 IME phrase catalog 回归。不把本地短语悄悄加入云上传范围。

普通恢复与 authenticated journal 重放共用同一接收端规范化入口，旧 journal 缺省值也能在现有协议内安全处理。未删除用户数据、密钥或 journal，未放宽 restore 相等校验、独占租约、CAS 或 recovery 屏障。

## 持续可用且无敏感值的诊断

保留 `OpenLessSync` hilog 接口，仅接收专用 target。记录 stage/domain、内置字段名与有界结构路径，最多 16 条 mismatch；不记录任何账号、服务器、记录 ID、值、hash、文本、令牌、密码或用户定义 JSON key。包含 secret-canary 路径脱敏单测。核心写入失败只打印 BackendErrorCode，不打印任意错误字符串。相比之前临时文件探针，这次是可以直接用于真实设备复测的受限诊断。

界面新增明确的回滚原因说明：校验失败已安全还原本机，需重新审阅，不将回滚误报为同步成功。失败不启用同步、不关闭 review 的 Node 回归包含 `sync_restore_rolled_back`。

## 验证结果

| 验证 | 结果 |
| --- | --- |
| Harmony Node 全量 | 209 passed，0 failed |
| Harmony Rust 全量 | 32 passed，0 failed |
| Core 全量（主目标/集成/文档，排除子进程重复计数） | 2458 passed，14 既有 ignored，0 failed |
| 额外 Harmony 全部 test-*.cjs / 真实 Rust C ABI / C++ N-API | 通过 |
| `devecocli check lint entry/src/main/ets` | 0 errors，130 warnings |
| ArkTS / 原生 HAP 构建 | BUILD SUCCESSFUL |
| 签名前资源 ID 门禁 | 53 references match restool |
| HAP 验签 | signature verified |

新增核心回归包括全 11 域稀疏旧快照 fixed-point、原值无损断言、portable preference registry 覆盖、嵌套默认物化、值改变与双投影冲突写前拒绝；Harmony 增加 gapped/duplicate order、disabled/active、重开 metadata 以及真实生产宿主 restore 测试。

## 真机交付与边界

最终包 versionName 2.0.4 / versionCode 244。

SHA-256：`2b00df8b912ccbc7ed54ea66da7268c50c894f3e27c3f2e2129718eab420a681`。

`hdc -t 192.168.1.3:38563 install -r` 返回 `install bundle successfully`，`aa start` 返回 `start ability successfully`，进程存活。最后读取真机 generation=63、pendingRestore=null、incompleteMutations=[]，未留下恢复屏障。最终包后抓取未见 OpenLessSync 失败日志，但不把“未出现日志”当成用户云端操作成功的证据。未代输用户密码或自动点击有损冲突；线上最终密码/冲突操作由用户复测。

沿用外层 `CARGO_TARGET_DIR`，无覆盖。未修改 PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets，无新 ArkUI API 或 AttributeModifier 动画调用，保留 API 23 红线和签名前门禁。

执行记录：`/data-win/openless-cache/agent/scratch/harmony-restore-rollback/`（设备日志不提交）。
