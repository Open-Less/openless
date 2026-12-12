# 鸿蒙八项反馈：修复与验收记录

分支：`harmony-ime-alignment`。保持外层 `CARGO_TARGET_DIR` 和 `RUSTC_WRAPPER=sccache`，没有推送远端。

## 实现

1. **联系人**：manifest 删除 `ohos.permission.READ_CONTACTS`，两个导入入口均改走 `contact.selectContacts()`。只提取选中记录的姓名；取消不覆盖旧组；保留原子写入、256 个姓名上限、整组删除与 lease 失效保护。普通本地调试签名覆盖安装成功。
2. **E2EE**：Rust dispatcher 保留 Core 的无敏感值 reason；ArkTS 显示密码强度、确认不一致、密码错误、网络、授权、服务器协议、恢复审阅和系统密钥库等不同错误，不再全部吞成“同步操作失败”。显示后台 `lastError`。每个串行原生调用先重试待持久化 Asset 记录，再执行操作；成功写入后检查 ack，失败不清队列，避免待保存密钥尚未落盘时再次执行远端变更。补充错误脱敏、Asset 失败重试、冷启动密钥恢复测试。
   - **验收边界**：安装前，真机已有 GitHub 登录，默认服务器的 prepare 能进入“输入同步密码”。本次没有输入/修改用户同步密码，没有更改云端快照。用户原报错究竟对应哪个 Core reason 尚未实证确认；本项不能宣称用户账号的解锁→恢复→开启自动同步已经端到端验收完成。
3. **本机语音**：默认开启设备本地的 `harmonySystemSpeechEnabled`，不依赖 Rust 的本地模型能力标记。主窗口和 IME `VoiceClient` 都接入鸿蒙 `CoreSpeechKit.speechRecognizer`（`online:1`、中文、16 kHz 单声道、系统采集），本机模式不启动云 ASR。该选择经 Core 持久化，并通过安全语音配置交换同步到输入法沙箱。保留私密字段、安全模式、代际检查、录音互斥、超时和取消释放；系统能力/资源不足会明确报错，不静默上传音频。L1 摘要显示真实本机选项。
4. **自定义 API**：直接导航 `settings-advanced` 开发者模式。
5. **模型与资源**：语音设置移除该占位分组；系统语音页移除不存在的应用本地模型/本地回退配置。
6. **采集方式**：保留按需、键盘保活、常驻监听三个选项；原生浮层改用独立选项行、选中背景、对勾、双行说明。当前平台未实现的后两项仍明确不可用，不伪造持久化或后台监听能力。
7. **麦克风**：移除语音设置中的输入设备选择、电平测试 UI；采集忽略历史应用设备名，使用系统默认音频路由，旧的断开设备不再拦截录音。
8. **语音增强 L3**：沿用独立 `settings-audio` L3 路由和返回关系，按原型主开关、背景降噪、音量均衡、去混响、恢复默认重写，并提供增益和 VAD 配置。真实写入 Core `audioEnhancementEnabled`/`audioDsp`，带 revision；失败不假更新，重启恢复。恢复默认原子提交总开关及 DSP 默认值。系统语音的 DSP 由系统服务管理，页面明确说明 Core DSP 的适用范围。

## 测试与构建

- `node --test --test-timeout=60000 openless-all/app/scripts/harmony-*.test.mjs`：184 passed，0 failed。
- `cargo test --locked --manifest-path openless-all/app/Cargo.toml -p openless-core -p openless-harmony-host`：全部通过。Core 单元 2109 passed / 11 ignored；含集成套件的零过滤汇总 2477 passed / 14 ignored。原有 ignored 项未改动。
- 最新 Harmony host 单独重跑：28 passed，包括真实 dispatcher 的 DSP 与本机语音偏好冷启动恢复、Asset 密钥恢复及 reason 脱敏。
- 生产 ArkTS adapter 行为测试：InputClient、联系人 Picker、隐私绕过负例、云/本机语音安全模式与取消、远程麦克风均通过；语音 preedit 10 个故障测试通过；Actor controller、20 场景 backend parity、phrase catalog、N-API C++ 合约通过。额外构建 Linux host cdylib，真实 Rust C ABI + TS live controller/speech draft 全部场景通过（非模拟 Core）。
- Rime 源完整性测试 4 项、缓存测试 2 项通过。修复旧 CMake 缓存引用共享源树的问题：迁移到已验证的平台独立工作树时清理不匹配的构建图；HAP 构建检测旧 prefix 并重建。重新编译 Rime 后原有 `pthread_setcancelstate` 构建错误消失。
- `build-harmony-app.sh`：Rust release、C++ N-API、ArkTS、HAP 和本地签名全部成功。ArkTS 初次构建发现的 Promise 泛型上下文错误已经修正。
- `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：0 errors / 132 warnings（未屏蔽规则）。
- `verify-harmony-native-artifacts.py`：Rust 加载段与本次外层 target 产物相同，N-API 与本次 native build 输出相同。
- `verify-harmony-hap.sh`：版本、原生库/Rime、无 ArkWeb 资源及签名验证通过。
- 兼容 API 23（manifest minAPIVersion=60100023）；新增系统语音、Picker 等使用 API 23 及以下已有接口。
- 未修改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，未在 AttributeModifier 中调用 `instance.animation()`。

## 产物与安装

- HAP：`/data-win/openless-cache/agent/scratch/harmony-eight/openless-harmony-eight-signed.hap`
- 版本：2.0.4 / versionCode 244。
- HAP SHA-256：`6590e45580bf6194ea4edf878ee657cf33ebbf4d2ec8cd7c7692696d2a301407`
- Rust SHA-256：`aa5e27a763690f89e082fa90841464b93076dc0c9b69e2aa5da7413c5287516f`
- N-API SHA-256：`ad2fb9c9f0ae15322ba45710f4e252d2f338f5d90070d261684d2c049b540493`
- 指定 hdc，目标 `192.168.1.3:38563` 执行 `install -r`：**install bundle successfully**。没有卸载、清数据或退出账户。
- 安装后的启动复核受真机锁屏阻挡（`aa start` 返回 10106102），因此不将安装前的页面观察冒称为新 HAP 的装机后 UI/语音/E2EE 实测。
- 全部构建、测试、lint、签名、安装与 provenance 日志在上述 scratch 目录。

## 尚需本人完成的真机验收

解锁设备后，使用原同步密码验证开启自动同步、恢复审阅和重启自动同步；若仍失败，只需提供页面的括号 reason 代码，不要发送密码或令牌。同时实测本机语音的实际识别结果及系统联系人 Picker。此记录不把结构测试、测试替身或安装成功等同于用户真实云同步成功。
