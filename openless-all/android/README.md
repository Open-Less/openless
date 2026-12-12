# OpenLess Android 平台与共享移动端 Rime 工程规格

> **当前状态（需回炉重造，暂停分发）**：所有历史 Android Release APK、签名与更新清单已清理并暂停分发；独立原生 JNI 宿主 `openless-all/android/rust/` 的 `readyForDistribution` 保持 `false`，不得替换为正式分发库。

## 1. 目录映射

| 路径 | 职责 |
| :--- | :--- |
| `openless-all/android/rust/` | 独立原生 Rust JNI 宿主（零 Tauri/Wry/Tao/`AppHandle` 依赖，直连 `openless-core`） |
| `openless-all/android/kotlin/`、`aidl/`、`manifests/` | 原生键盘、悬浮球、无障碍、Shizuku、凭据保险库与本地单测 |
| `openless-all/android/frontend/`、`app/src-tauri/src/android/` | 旧版 Tauri Android 壳与原生适配层（待回炉替换） |
| `openless-all/app/mobile-ime/` | Android 与 HarmonyOS 共享的 `librime 1.17.0` C ABI 输入法核心 |

---

## 2. 独立原生 Rust JNI 宿主契约（`android/rust`）

- **依赖与路径红线（已由 `platform-doc-rules-contract.test.mjs` 静态门禁强制校验）**：
  - 严禁链接 `tauri`、`wry`、`tao`、`AppHandle` 或 `Coordinator`。
  - 数据根目录固定使用 `Context.filesDir/OpenLess`（缓存为其 `cache/` 子目录），生产代码严禁硬编码 `/data/user/0/` 或 `/data/local/tmp`。
- **引导与 JSON 协议**：
  - `OpenLessNative.nativeInitialize(Context)` 与 `nativeInvoke(command, argsJson)` 均拒绝 Android 主线程；初始化串行且失败不入单例以允许重试；`nativeInvoke` 返回 `{"ok":true,"value":...}` 或 `{"ok":false,"error":"..."}`（错误信息严禁含密文）。
  - `nativeBackendSnapshot` 仅表示 Core 生命周期，不代表端口就绪；调用方必须读 `get_native_capabilities` 后再开放能力。
- **二进制发布门禁**：单一宏内嵌 NUL 结尾静态 ASCII 记录：
  `OPENLESS_ANDROID_HOST_META_V1:{"schemaVersion":1,"phase":"repository-bootstrap","readyForDistribution":false}\0`
  经 C 导出符号 `openless_android_host_metadata()` 防止 LTO/strip 移除；`get_host_port_status` 与 `get_native_capabilities` 直接派生自同一记录。打包校验必须拒绝缺失、格式错误或 `readyForDistribution != true` 的产物。
- **命令与偏好写入边界**：
  - `SUPPORTED` 覆盖快照、历史、活动统计、词库 CRUD、风格包、渠道 CRUD 与凭据状态，**绝不暴露 `read_credential`**。
  - `update_setting_fields` 仅放行 `/themeMode`、`/historyRetentionDays`、`/recordAudioForDebug`（与 `writableSettingFields` 完全一致，受 `preferences_command_gate` + Core 严格 CAS 修订号保护）；其余路径拒绝。
- **事件回调**：运行时线程回调 `com.openless.app.mainui.core.NativeCoreEvents.onCoreEvent(kind, payloadJson)`（`backend:event` / `backend:resync`）；Kotlin 侧须投递主线程并独立观察，不抢占旧 `OverlayBridge` 槽位。
- **凭据保险库与事务栅栏**：
  - 复用 `credentials.enc.json`（格式 `openless-android-credentials`、v2、account `credentials.v1`，AAD 为 `openless-android-credentials\0` + `2\0` + `com.openless.app\0` + `credentials.v1`），保留未知字段。
  - 加解密委托 Kotlin `OpenLessCredentialVault.open/seal` 与 `markMigrationComplete`（JNI 状态字节 `0` 为成功，其余 fail-closed，无明文降级）。
  - 写入必须先取 Core `SyncWriteGate` 许可再锁储层：校验封包 → `0600` 临时文件 `fsync` 与回读 → `.json.pending` → 迁移标记 → 原子 `rename` 与父目录 `fsync`；异常保留恢复证据并保持栅栏锁定。
  - **尚未移植（保持拒绝）**：显式提供商激活、网络连通/拉模型、SIWC、旧版迁移、E2EE 安全恢复与本地迁移导出、悬浮球录音与控制、语音编辑路由、更新器与文件服务。

---

## 3. 录音准入、原生录音与严格落字安全契约

- **进程内一次性录音准入（`capture_lease`）**：
  - 绝不使用 `SharedPreferences` 布尔标记；`RECORD_AUDIO` 权限位、当前 IME、可见悬浮窗、`specialUse` 服务或入队 `Intent` 均**不是**后台麦克风授权凭证。
  - 真实用户事件（`Main`/`Ime`/`Overlay`）调用 `begin()` 分配单调递增 `request_id`/`action_id`（TTL `<= 30s`）；前台服务麦克风 `startForeground` 真实成功后调用 `promoted()`；Core 预约回调 `start_dictation_with_reservation_observer` 在任何异步等待或启动录音前一次性 `bind(admission_id, actual_session)`；实际 `AudioRecord.startRecording` 边界再次调用纯校验 `authorize()`（绝不申请权限或启服务）。
  - 撤销按会话路由，不跨生产者全局取消；麦克风 FGS/租约必须保持到真实 `AudioRecord.release` SDK 确认完成。
- **原生录音器（`audio` / `NativeRecorder`）**：
  - `make_recorder(data_root, authorize, fault, released, unopened)` 强制五回调；`StartReceipt` 原子互斥区分「未构造原生对象（`unopened`）」与「已构造/部分获取后的类型化释放结果（`released(Ok|Err)`）」，禁止伪造波形或静音 PCM。
  - 释放失败或未知状态触发进程级 `Quarantined` 阻断新录音且不降级 FGS；仅宿主确认结算后调用 `acknowledge_host_settled()`（活跃表与已完成墓碑缓存各上限 256 项）。
- **捕获期严格无障碍落字（`insertion` / `NativeCapturedInsertion`）**：
  - `capture_target` 在异步等待前冻结不透明 UUID 令牌（表上限 64、5 分钟主 Looper TTL、Rust RAII `Drop` 异步中止）；`NativeCapturedInsertionReceiver` 必须与无障碍服务同属 `:accessibility` 进程且 `exported=false`。
  - 仅允许非密码、可编辑、非本应用控件；写回前复验完整指纹/节点，禁止切焦点、改剪贴板或 Shizuku；单次消费不重试，不确定结果返回 `Unknown`。输入框原文不离开无障碍进程，不进提示词或日志。
- **本地 Sherpa-ONNX 端口（`asr`）**：
  - `cfg(all(target_os = "android", target_arch = "aarch64"))` 链接固定版本 `sherpa-onnx 1.13.8`；模型目录复用 Core `ModelStore`（`<data_dir>/models`）。
  - 验证音频夹具 `openless-all/android/rust/src/asr/local-asr-test.wav` 须与 `app/shared/local-asr/local-asr-test.wav` 及桌面端副本逐字节一致，固定 SHA-256：`9d10e65c03be8cb3c4236f3f33fd6a76d9d341093aaec9e4423c132b44e09a38`（静态门禁校验）。

---

## 4. 共享移动端 Rime 输入法核心（`openless-all/app/mobile-ime`）

Android（JNI `libopenless_rime.so`）与 HarmonyOS（工作线程 `rimeAsync` / `libopenless_harmony.so`）共享同一套 C ABI `rime_engine.cpp`（链接 `librime 1.17.0` + 固定 `da1fbe60` 雾凇拼音 `rime-ice` 词表，不含 Lua 工具与语法模型）。

- **构建脚本**：
  ```bash
  python3 openless-all/app/scripts/build-mobile-rime.py harmony
  python3 openless-all/app/scripts/build-mobile-rime.py android --ndk "$ANDROID_NDK_HOME" --abi arm64-v8a
  ```
  缓存默认位于 `/data-win/openless-cache/mobile-rime`（可通过 `OPENLESS_CACHE_ROOT` 覆盖）。
- **会话、隐私与学习**：
  - 普通输入框使用 `openless_pinyin_learning`（写入 `rime-user/pinyin_simp.userdb`，销毁会话时提交事务）；密码框与 `IME_FLAG_NO_PERSONALIZED_LEARNING` 强制走隔离的 `openless_pinyin_private`（不读不写用户词典；HarmonyOS 密码框不创建中文会话）。
  - Android 单进程串行队列处理按键、提交确认与词典任务；候选拉取使用绝对索引 + `revision`（Android 前 64 项，HarmonyOS 按需分页 `candidates(offset@revision)` 每次最多 32 项），只读刷新不递增 `revision`，旧版本选词拒绝；未获宿主确认前保留待提交文本。
  - 用户词典导入导出（`.userdb.txt`）与模糊音重部署均先销毁全部会话释放 DB 锁；Android 导入拒绝 `# no comment`、重复表头、异常计数且不应用删除标记。
- **云候选（`openless-core::ime_cloud`）**：默认关闭；走 GoogleCN 拼音协议，仅发 2–64 字节小写拼音及分隔符（禁发密码/私密/禁学习框，不记日志）；180 ms 防抖、1.2 s 超时、64 KiB 响应上限，焦点/版本变化即丢弃过期结果；离线 Rime 永不等待网络，且选中云候选不自动写入本地 Rime 词典。
- **公共词典更新（`openless-core::ime_dictionary`）**：默认开启，按固定 commit 校验并下载 `iDvel/rime-ice` 5 张兼容字词表至独立目录 `public-updates-v1`（成功每周检查、失败次日重试，不覆盖 `rime-user`，不执行上游脚本，下次初始化切换，失败回滚）。

---

## 5. 旧版 Tauri Android 构建参考（仅归档，已暂停分发）

```bash
cd openless-all/app
npm ci
npm run tauri -- android init --ci
npm run copy:android-scaffolding
node ../android/scripts/merge-android-v1-manifest.mjs
node ../android/scripts/merge-android-overlay-manifest.mjs
node ../android/scripts/merge-android-shizuku-manifest.mjs
node ../android/scripts/patch-android-shizuku-deps.mjs
node ../android/scripts/merge-android-updater-manifest.mjs
npm run tauri:android:build:debug
```

独立原生 Rust 宿主交叉编译目标示例：`cargo build --locked --offline --manifest-path openless-all/android/rust/Cargo.toml --target aarch64-linux-android`（需在云端或配置独立 `CARGO_TARGET_DIR` 与 NDK 26 clang 链接器执行）。
