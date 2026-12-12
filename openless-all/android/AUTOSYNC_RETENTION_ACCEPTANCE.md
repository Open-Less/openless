# PR #1513：Android 自动同步、保留设置与权限入口

## 根因与修复

### 1. 进程内任务不等于 Android 后台调度

Android `host_graph` 已装配 E2EE 服务，`OpenLessBackend::start()` 已调用 `EncryptedSyncService::start()`；因此不能归因为“没有注册 Core 服务”。但它只启动 Tokio 进程内消费者，Android 杀进程/休眠后没有系统 wakeup。原来没有 WorkManager/JobScheduler 任务，更不是缺少麦克风前台服务权限。

新增原生 JobScheduler：固定 ID、15 分钟周期、仅联网运行、持久化/重启恢复，重复状态读取不重建任务，关闭同步取消任务。使用 `BIND_JOB_SERVICE` 和 `RECEIVE_BOOT_COMPLETED`，不启动麦克风、不滥用 foreground service、不申请用户权限。系统/OEM 电池策略可能延后任务，不保证精确 15 分钟执行。

JobService 先异步初始化 Core，再读真实状态；只在已启用、已登录、已解锁、ready/pending 且无恢复栅栏时调用同步。锁定、冲突、失败、结果未知等状态不靠后台任务绕过或立即重放。停止任务退休 scope，迟到回调不能完成旧 job；已派发的原生操作仍由 Core 的 CAS/取消/回执规则管理。

### 2. 密钥生命周期断层

原密码表单固定 `rememberKey=false`，即使显示“自动同步”，杀进程后也只能停在待解锁状态。新增明确、默认不替用户勾选的“在本机记住同步密钥”，接通 Core 的 Android Keystore 保护；不保存明文密码。未勾选时明确说明进程重启后需再次解锁。显式锁定仍由 Core 删除/拒绝自动解锁。

### 3. 容错启动后没有消费者的恢复路径

Core 启动有意吞掉安全存储/恢复错误，让设置页仍可打开；E2EE `start` 失败时复位 `auto_started`，但后续旧 API 的开启/解锁只发 wake，可能没有消费者接收。现在 prepare/create/unlock/enable(true) 会幂等重试 start，保留原错误与恢复栅栏，不静默假成功。新增测试验证四种显式操作均可补建消费者且不会重复启动。

### 4. 真机冲突状态导致入口错误

通过 `adb -s 192.168.1.24:5555` 读取现有 UI：用户已登录 aeoform，显示“需要处理冲突”，恢复预览有 **26 项冲突**。原 UI 把“enabled=false、key=unlocked、待恢复审核”归到“设置密码并开启”，且只有 ready 才显示恢复入口。修复为：是否解锁独立于是否启用；已解锁可直接恢复/合并与继续开启，已存在 vault 且锁定则进入解锁，不提示重建密码。

未替用户选取冲突版本、未点击应用恢复、未删除远端、未更改用户密码。这个真机数据状态需要用户决定合并策略，不能用“彻底修通”作为无授权覆盖数据的理由。

现有 logcat 中没有本应用相关 FATAL、WorkManager 或前台服务拒绝证据；不把其他应用的 Sync 日志当成本应用根因。公共 `/v1/capabilities` HTTP 200 仅证明能力端点可达，不证明用户账户的加密上传已成功。

## 状态检查与通用权限

- 旧“历史记录”“调试录音”均跳转 `Page.PRIVACY`，实际为静态声明页；现改为读取真实 revision-bound snapshot 后打开真实编辑器。
- 历史次数对接 `/historyMaxEntries`，范围 5–200，null 表示 Core 默认 200；不再把天数当历史条数。
- Android `HistoryStore` 绑定 count-only 策略，append/upsert 均不再按录音天数删除文本记录；不影响其他平台原有年龄策略。
- 调试录音对接 `/historyRetentionDays`（0–365 天，0 不限年龄）及 `/recordAudioForDebug`，两种编辑互不改动对方字段。
- 补上 Android WAV 档案真实年龄/数量清理：下一次采集前按持久化计划清理 `recordings/`；成对处理 raw/processed；只处理 UUID 所属普通文件，跳过 symlink/陌生名称，拒绝 symlink 目录。永久 quick-note 档案不受调试保留期限影响。
- 所有保存保留 CAS revision 与未知结果保护；失败不会自动重复提交。
- 简中/英文/日语标题、数量/天数单位、范围验证及密钥说明同步更新。
- “检查系统权限”新增到 **设置 → 通用**，复用现有输入法/麦克风/通知/无障碍/电池后台/Shizuku 真实权限页；从状态检查和开发者平台扩展移除旧权限入口。状态检查读取本身不授权、不录音。

## IME 清单

完整分类与限制见 [`IME_IMPLEMENTED_INVENTORY.md`](IME_IMPLEMENTED_INVENTORY.md)。特别区分默认基础路径、需普通字段核验的事务实验路径、可选模型资产、需主动配置的云能力。

## 验证命令

不改动继承的 `CARGO_TARGET_DIR`。

- Android Gradle `:app:test`（项目配置的全量 JVM/Robolectric 单测；实际任务图只有 debug 单测）、`:app:compileDebugKotlin`、`:app:compileReleaseKotlin`、额外执行 `:app:lintDebug`。
- Android Rust host `cargo test --locked --offline --manifest-path openless-all/android/rust/Cargo.toml --lib`。
- Core `history::tests`、`cloud_sync_e2ee::tests`、`encrypted_sync_explicit_actions_start_a_missing_consumer_once`。
- Rust Android arm64 release 交叉编译；原生 debug APK 组装、签名与 ZIP/ABI/Rime 资产检查。
- ADB `install -r` 保留应用数据覆盖安装；不因签名冲突卸载应用。

构建过程中首轮遇到旧导航断言和 1 GB Gradle heap 的 GC thrashing，调整测试断言后以命令行 `-Dorg.gradle.jvmargs=-Xmx3072m`、单 worker 重跑；未改项目构建配置或 Cargo target 位置。

## 实际结果

- 全量 Android 单测：812 项，0 失败/错误，58 项既有条件跳过（754 项实际通过）。
- Android Rust：168 项全部通过。
- Core E2EE：60 项通过；历史仓：10 项通过；显式动作补建消费者回归：1 项通过。
- Rust arm64 release、debug APK 编译与 debug/release Kotlin 编译完成。
- 额外 lint **未通过**：报告 13 errors / 348 warnings / 2 hints；现有 RemoteMicrophone 权限静态分析、旧 Back 导航、TV banner/touchscreen 声明、低版本 API、文字卡片常量及缺失翻译问题，不在此次新增 JobService/保留编辑器中。未用 baseline 或 suppress 把它们隐藏；不能宣称 lint 全绿。
- 首次覆盖安装签名不匹配。比对真机签名后，用现存 `/data-win/openless-cache/android-user/debug.keystore` 重签（同一标准 debug 证书），再次 `adb -s 192.168.1.24:5555 install -r` 返回 **Success**，无卸载/清数据。
- 真机启动成功，原 GitHub 登录保留，已看到“继续开启自动同步”“恢复与冲突合并”及记忆密钥说明。现有 26 项冲突仍留给用户决定；未执行远端覆盖/合并。
- 最终安装 APK：`/data/OpenLess-PR1513-autosync-retention-debug-arm64-installed-signature.apk`。
- SHA-256：`4354e296d16c47cdcca7ce66be4e2c611c61d00993de7536f044bbc4769de86c`。
- APK 校验：签名、16 KB zip alignment、arm64-only、真实 Rime 预编译资产、APK 中 Rust `.so` 与最终交叉编译产物一致；保留原有 `readyForDistribution=false`，是本地 debug 验收包而非生产发布。
