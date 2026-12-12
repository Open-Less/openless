# PR #1513 第三轮：Android 恢复装配与 11 域往返

## 真机日志与确定的宿主阻塞

先保存 `adb -s 192.168.1.24:5555 logcat -d` 全文：
`/data-win/openless-cache/agent/scratch/pr1513-merge-round3-logcat.txt`。该文件含其他应用信息，不提交仓库。

两次用户点击得到相同序列：

```
16:51:50.647 stage=ui_merge_click busy=false closed=false choices=25
16:51:50.685 stage=jni_apply_restore choices=25
16:51:51.193 stage=apply_restore outcome=failed code=InvalidState reason=sync_documents_unsupported
16:52:15.879 stage=ui_merge_click busy=false closed=false choices=25
16:52:15.908 stage=jni_apply_restore choices=25
16:52:16.424 stage=apply_restore outcome=failed code=InvalidState reason=sync_documents_unsupported
```

没有 `native_preflight`、`native_replace` 或 `reexport_verify`，说明本次不是 UI 点击丢失，也不能声称日志已经报告 `Channels.order`。

沿相同调用链查明真实 Android graph **缺少 `backend.bind_restore_runtime_effects(...)`**。Core `restore_scope_with_android_revision` 在 journal 和写入之前调用 `runtime_effects()`，未绑定立即返回 `DocumentError::Unsupported`，服务映射为日志中的 `InvalidState / sync_documents_unsupported`。

新增 Android profile 回归显式移除 hook，重现该错误，确认 generation、文档及恢复栅栏未改变；重新绑定后，同一目标立即可以恢复。生产 host_graph 测试新增重复绑定断言，防止真实宿主装配再次漏接。此前 Core fixture 始终手动绑定 TestEffects，因而仓库回归没有覆盖这个装配缺口；上一轮可缺省字段修复不能替代宿主 hook。

## 真实运行态收敛，不用空 hook 绕过

新增 `AndroidRestoreEffects`，在 graph 完成装配后、backend.start 和启动 journal recovery 之前绑定：

- 应用网络代理策略，重置 Core 恢复后的热键解释器/编辑观察瞬态；
- 通知 Kotlin 从真实 SQLite 偏好重新协调悬浮球，沿用现有权限与前后台策略，不采集音频、不申请权限；
- 持有 backend 弱引用，不形成生命周期环；
- 如恢复试图隐式改变已绑定模型根目录，则明确失败并让 Core 回滚，不私自搬移/删除下载模型，不假装已迁移成功。

新增 `restore_admission / domain=HostRuntime / field=restoreEffects / path=missing_hook` 安全诊断；应用运行态时有明确完成记录。

## Channels：与鸿蒙问题分别验证

Android `credentials/sync.rs::export` 已直接读取加密 vault 原始记录，未调用 UI `CredentialMetadata::list_channels`。新增 JNI 回归验证：重复 order=81、稀疏 order=900、禁用项、活动项的 restore→export 值完全保留；读取 UI 通道列表也不改变同步投影。不能把鸿蒙的重排序根因套用到 Android。

同时补齐 native pre-journal 规范化：

- Channels 缺省 `configuration` 和 VocabularyPresets 缺省 `order` 必须先补齐，再 journal，而非写入后才出现。
- 通道公共配置与凭据 shadow 使用和 native preflight 相同的优先规则，避免写入后才发生不一致。
- Android 对 temperature/extra_headers 使用 JSON number/object 存储；在 journal 前对这些受控字段做数值/JSON 格式规范化。API key 等其他字符串不改写。
- 设备 profile 内通道/凭据投影同样处理；保留显式原始 order，排序容器不重编号。

## 全部 11 域的往返策略与覆盖

| 域 | 修复/保留规则与测试 |
|---|---|
| Preferences | 原可缺省字段清除、未知可保留扩展、显式值及 tombstone 校验不变 |
| UiPreferences | locale/fontScale 及保留扩展沿原存储往返，未知数据不丢弃 |
| Channels | 缺省 configuration 在 journal 前填充；原始 order、enabled、active 不重排改值 |
| ProviderCredentials | 与通道公开字段 shadow 一致；Android 结构化账号受控格式规范化，私密字符串不变 |
| Dictionary | serde 默认字段先物化；validator 已接受的 null enabled/hits/createdAt 按其默认语义规范化 |
| VocabularyPresets | order 默认先物化，保留自定义/override/builtin 状态及稳定 ID |
| Corrections | 默认 enabled/source/createdAt 先物化；已允许的 null 默认在写入前处理 |
| StylePacks | 嵌套 pack 默认物化、受控 null enabled，保留图标/提示词；unknown 字段或值损失仍拒绝 |
| History | 缺省音频标记先投影为 false（可用性属于接收端本地状态）；空 references 与可缺省 null 引用按 native 序列化语义规范化，记录正文不变 |
| Activity | 来源设备记录、日期、计数、字符数、时长完整往返，不用滚动统计 UI 截断 |
| DeviceProfile | 平台身份、设备专属偏好、通道/凭据和窗口位置一起验证，外来设备配置仍保留而不应用到本机 |

既有 11 域完整快照测试扩展为 Linux 完整、Android 完整、Android 稀疏三条路径，每条均比较恢复后完整文档相等并再次恢复验证幂等。增加 null 默认/空历史引用、稀疏通道/结构化账号的专项回归。核查期间新增稀疏历史测试确实暴露恢复后音频标记不同的问题，修复后通过；不是只添加一组本来就通过的测试。

所有文档、tombstone、重载及重导完整相等校验仍保持原样。规范化仅限 validator 已接受并且 native 有明确默认/投影语义的表示，不接受未知字段损失，不通过删除用户数据消除差异。

## 诊断与 UI

补齐 merge_diff、merge_resolve、receiver_normalize、native_canonicalize、prepare_target、materialize_receiver 及 admission 阶段。重导不一致按域输出受控字段路径（如 `order.value`），不输出账号 ID、文档正文、密码、令牌或任意扩展键。新增诊断隐私回归，`sync_documents_unsupported` 现有简中/英文/日语独立说明，不再只显示“合并未完成”。

## 数据边界

只读复制真机 SQLite + WAL 至 scratch，并通过 `PRAGMA quick_check`，仅检查表结构/字段名，不把历史正文或凭据提交仓库。没有清除真机数据库/journal、没有自动选择 25 个冲突版本、没有主动执行真实合并。安装与运行结果不替代用户最终审核提交的验收。

## 最终验证与覆盖安装

- Android `:app:test`：814 项，0 失败/错误，58 项既有条件跳过（756 项实际通过）。
- `:app:compileDebugKotlin`、`:app:compileReleaseKotlin`：通过。
- Rust Android JNI 宿主单测：169 项通过，包含真实 graph 绑定及原始通道 order 回归。
- Core `cloud_sync_e2ee`（服务、协议、文档、仓库、恢复）：261 项全部通过。
- Android arm64 release 交叉编译和 debug APK 构建通过。
- 签名、16 KB zip alignment、arm64-only、Rime 预编译资产、APK 中最终 `.so` 与本次 staged 产物逐字节相等均验证通过。
- 使用与已装包一致的现存 debug 证书，`adb -s 192.168.1.24:5555 install -r` 返回 **Success**，启动 Activity 命令成功；无卸载、无清数据、无代点合并。
- APK：`/data/OpenLess-PR1513-round3-restore-runtime-arm64-debug.apk`（93,002,076 字节）。
- SHA-256：`c9de40fd5fd32c4b479cb2aeb70dd7ed2d9b439d8968f09c80e22937abc02c4b`。
- 未覆写继承的 `CARGO_TARGET_DIR`；仍为本地 debug 验收包，保持 `readyForDistribution=false`。
