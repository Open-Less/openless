# 鸿蒙设置页原生重写与验收记录

## 对照来源与范围

- 权威原型：`docs/design/mobile-ui-wireframe.html`，设置 L1 与 `renderNav2VoiceSettingsBody` 等子页。
- Android 对照：`/opt/openless-harmony/.agents/worktrees/android-native-main-ui/openless-all/android/app/src/main/java/com/openless/app/mainui/screens/` 下 `NativeSettingsHomeView`、`NativeSpeechSettingsView`、`NativeAccountSettingsView` 等原生实现。
- 本次仅修改主应用设置、共享导航/选择器及相关测试。未修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`。

## 页面结构

L1 保留四组：账户卡片、输入与语音、通用、帮助与关于。账户使用 24vp 卡片，其余分组为 16vp 平面卡片。图标从原型 `KUBAI_DUOTONE` 提取，使用原始 16×16 路径，并解析浅/深色 `--kd-b` 色值为原生 SVG 资源。图标为静态资源，不引入 Web 渲染。

| 页面 | 路由/宿主 | 内容 |
| --- | --- | --- |
| 账户与云同步 | settings-account | GitHub 设备授权、取消/退出、快照状态、上传/恢复/二次确认删除 |
| 语音设置 | settings-models（保留旧稳定路由） | 识别引擎、模型与资源、采集与权限、音频处理，严格保持四组顺序 |
| 模型与供应商 | credentials | 管线、识别/润色/全模态渠道、原生编辑 Sheet、连接测试、模型选择 |
| 系统语音试用 | localasr | 设备系统语音试用、当前主听写说明，仍不隐式切换主引擎 |
| 键盘设置 | settings-keyboard | 鸿蒙输入法接入与配置位置说明，不写入另一份无效的键盘偏好 |
| 打字设置 | settings-typing | 自动学习、纠错规则入口、复用完整翻译语言目录 |
| 界面语言与外观 | settings-general | 原生单选 Sheet；Core 确认后才应用主题 |
| 平板与 PC | settings-desktop | 原有主窗口听写与导航快捷键，不恢复全局悬浮听写 |
| 帮助/关于/隐私/许可/高级 | settings-help/about/privacy/license/advanced | 独立二级页；历史保留期限、录音、版本/更新、文档与诊断 |
| 语音增强 | settings-audio | 语音页内嵌套目的地；不显示未接入宿主的假开关 |

全部 L2 继续通过 `AppShell` 的单一 `PageBackBar` 返回，不自行绘制另一套返回栏。L1 搜索与滚动在 push/pop、窗口断点变化时保留；L2 移除无关的底部搜索工具栏。翻译选择复用现有完整目录，返回精确恢复到打字设置。选择器在窄窗使用底部 Sheet，在宽窗居中；模型编辑的遮罩/滑动/系统返回经过统一 busy-safe 取消入口。

## 持久化与安全边界

- 设置页保存使用实际读取的 settings revision；忙碌时阻止重复提交。失败/冲突不发布成功状态，通过重新读取恢复。
- 通用 Api 单字段写入与管线原子写入均携带 `expectedRevision`。更新渠道同时提交 `updateChannel` 和 `updateChannelExplicit`，防止预发布构建忽略用户选择。
- 云端状态未知时禁止上传/恢复/删除；删除确认固定打开时的 revision，不在确认后悄悄改删新快照。
- 麦克风拒绝后转到系统权限设置；电平测试离开语音页即停止，保留原来的异步启动 generation 防竞态保护。
- 不假装已接入 Apple 语音、Android Shizuku、后台常驻监听、独立 DSP 参数或端到端加密状态。当前账户接口是手动快照，界面明确说明，不伪造后台加密同步成功。
- 键盘布局/高度/声音/震动仍由现有输入法工具栏管理。本次未建立跨沙箱布局偏好协议，也未绕过三个受保护的输入法文件。

## 自动门禁结果

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**145 passed / 0 failed**。
- `devecocli check lint entry/src/main/ets --format json ...`：**0 errors / 114 warnings**。保留官方性能/跨设备建议，不关闭规则掩盖问题。
- `bash openless-all/harmony/scripts/build-harmony-app.sh`：Rust OHOS release、N-API/ArkTS 构建及本地测试签名成功。
- 在重新同步后的 staging 工程执行官方 `devecocli build --product default --modules entry@default --build-mode debug`：成功；随后重新签名（CLI 构建会移除先前的 signed HAP）。
- `verify-harmony-hap.sh`、原型图标 `--check`、IPC audit `--check`、`git diff --check`：通过。
- API 23：未提高 `6.1.0(23)` 最低版本。新增 Sheet dismissal/type/shape 等属性核对本地 SDK 声明，均在 API 23 之前提供；没有引入 AttributeModifier 的 `instance.animation()`。
- **compat 扫描未完成**：本机官方 CLI 返回 `Unsupported platform: linux. compat only supports macOS and Windows.`，不能记为通过；需在受支持平台补跑。

## 真机与产物证据

- 设备：`hdc -t 192.168.1.3:38563`；设备报告 API **26**，不是 API 23。
- 已执行 `install -r` 覆盖安装，返回 `install bundle successfully`，未卸载/清空用户数据。
- 中间版本 `aa start -a EntryAbility -b openless.hm.com` 成功，PID 46813；取得原生概览布局并检查进程日志，没有本次相关 JS 崩溃证据。
- **最终逐页 UI 验收仍阻塞**：设备先反复切到其他应用，之后锁屏；最终包启动返回 **10106102**。已通知用户解锁。不能把安装成功、先前版本的启动成功或静态测试当作最终包的 L1/L2 截图、点击与持久化验收。
- 待解锁后需补验：L1 分组与滚动；全部 L2 返回；语音权限/设备 Sheet；主题/历史期限保存与重启回读；渠道编辑取消/保存；宽窄窗与深色模式；同步登录/恢复/删除（需用户账户及明确测试数据）。

最终签名包：
`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`

会话证据（不提交生成物）：`/data-win/openless-cache/agent/scratch/settings-*.log/json/png`。Rust 原始产物与 staged host 按字节相同；Hvigor 会 strip 打包库，需比较完整 ELF allocated sections，而不能误把 strip 后整文件 SHA 不同视为旧库。打包 host 的所有 allocated sections 与最新 Rust 产物相同，HAP 内 N-API 与 staging 的 stripped-native-libs 产物一致。
