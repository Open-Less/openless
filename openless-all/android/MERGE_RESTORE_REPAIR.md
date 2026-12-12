# PR #1513 Android 冲突合并/恢复闭环修复

## 现场证据与限制

先执行 `adb -s 192.168.1.24:5555 logcat -d`，完整原始输出保存到本机 scratch：
`/data-win/openless-cache/agent/scratch/pr1513-merge-logcat.txt`。另外抓取 `logcat -b all -d` 至 `pr1513-merge-logcat-all-buffers.txt`；均不提交，可能含其他应用隐私信息。

该次日志没有 Core/JNI 的合并错误码。旧 Android Rust host 未安装 logcat logger，Kotlin 账户页又把错误统一替换为通用网络/密码提示，所以不能凭该日志声称已经确定用户这一次点击卡在哪一阶段。只读查看 generation 元数据时 `pendingRestore=null`、`incompleteMutations=[]`；没有删除、修补或绕过这些元数据。检查时设备处于密码锁屏，未尝试密码、未代点合并/恢复、未替用户选择冲突版本。

## 在 Android profile 上确定复现的 Core 根因

`preflight_native` 从当前偏好对象构造完整替换镜像，却仅清除 `translationShiftTapCount`。实际上 Core 的 `UserPreferences` 还有两个 `skip_serializing_if=Option::is_none` 字段：

- 可同步的 `capsuleDisplayModeV2`；
- 设备专属的 `qaShortcutBehavior`。

当完整镜像/回滚快照省略这些字段时，旧值会残留。尤其是“原来没有 V2 → 恢复写入 V2 → 后续凭据写入失败 → 回滚原快照”，回滚重导时仍含 V2，严格的文档相等校验失败，错误从应有的 `RestoreRolledBack` 恶化为 `RecoveryRequired`。

新增 Android profile 回归在旧代码上真实失败：
`android_restore_optional_capsule_field_rolls_back_and_can_retry`
实际 `RecoveryRequired`，预期 `RestoreRolledBack`。它不依赖真机密码、不修改用户数据库。

修复：

1. 将 V2 纳入可缺省 portable 字段，支持显式 tombstone 的合法清除。
2. 完整 native 镜像构造前清除全部三个可省略字段，再从经过验证的目标镜像重建；设备专属字段仍只从本设备 profile 写入。
3. 保留旧客户端“没有传新字段时保留接收端已有值”的 materialization 规则；只有完整目标/回滚镜像的缺省或明确删除才清除，不能把普通缺字段当成跨设备删除。
4. 完整文档、tombstone、重载和重导相等校验保持原样；回滚、journal 与恢复栅栏保持原样。没有放宽一致性，也没有直接删除数据绕过校验。

## 补齐诊断和 UI 结果

Android 新增窄范围 logger，仅接受 `openless_sync_restore` 专用 target，以 `OpenLessSyncRestore` tag 写 logcat。不会输出密码、令牌、冲突正文或配置值：

- JNI 解析/调用是否到达（只记录选择数量）；
- native preflight、replace、reload、recapture、reexport encode；
- 重导是否一致，失败时仅记录数量与 registry 已知偏好键名；
- apply_restore 最终结果、错误类别和经过白名单格式过滤的原因码。

账户页区分已回滚、需要安全恢复、预览过期/设备忙、未完整选择冲突及未知失败；简中/英文/日语均提供对应说明。失败后只读取状态，不重放合并写入，不自动选择冲突。

## 回归范围

- Android 原先缺失 V2：故障回滚恢复到字段缺省，随后显式重试成功。
- Android 回滚再次故障：保留 journal/栅栏，再安全恢复到缺省镜像。
- Linux 清除 V2 → diff/merge → Android 恢复 → 重开仓库 → 重导不再复活该字段。
- Android 设备专属 `qaShortcutBehavior` 缺省回滚及后续重试。
- UI 四类合并失败提示、敏感信息不展示、读状态但不重放写入。
- 现有旧客户端兼容、翻译次数可缺省字段、凭据/历史回滚及 E2EE 测试一起执行。

设备上的最终真实合并需用户解锁并审核冲突后主动提交；未以测试通过代替这项真机数据验收。

## 最终验证与装机

- Android `:app:test` 全量：813 项，0 失败/错误，58 项条件跳过（755 项实际通过）。
- Debug/Release Kotlin 编译通过。
- Android Rust JNI host：168 项全部通过。
- Core `cloud_sync_e2ee` 全套（服务、协议、文档、仓库、恢复）：257 项全部通过，包含上述 4 项新增 Android 回归。
- Rust arm64 release 与 debug APK 构建通过；没有覆写继承的 `CARGO_TARGET_DIR`。
- 校验最终 APK 内 `.so` 与本次构建/strip 后产物逐字节一致，含恢复阶段诊断，Rime 预编译资产、ZIP、签名及 16 KB zip alignment 通过。
- 使用与已装包一致的现存 debug 证书，`adb -s 192.168.1.24:5555 install -r` 返回 **Success**；无卸载、无清数据。启动 Activity 命令成功；设备仍需用户解锁验收合并。
- APK：`/data/OpenLess-PR1513-merge-restore-debug-arm64.apk`，92,993,884 字节。
- SHA-256：`bbaa3743e8b45e8b704d61815f60beb417c5316d127ad138b2fbb813cd609b13`。
- 本地 debug 验收包仍保持 `readyForDistribution=false`，未伪装成生产发布。
