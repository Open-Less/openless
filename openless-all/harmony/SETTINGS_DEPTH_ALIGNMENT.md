# 设置深层交互：原型证据、修正和未完成项

> 本记录替代将“L1/L2 原生重写完成”当作“所有深层交互对齐”的验收方式。
> **本次是部分修复，不能据此签署全部 1:1 验收。** 不把接口缺失、静态断言或安装成功当作视觉/业务验收成功。

## 唯一设计依据及复查方法

- `docs/design/mobile-ui-wireframe.html`；不以 Android / iOS 当前实现替代 HTML。
- `node openless-all/harmony/scripts/audit-settings-prototype.mjs` 生成 `settings-prototype-inventory.json`。
- `--check` 核对 HTML SHA-256、13 个设置相关页面主体、6 类设置相关 Sheet、2 类锚定菜单的渲染位置和事件属性全部出现位置（包括事件绑定）。原型变动必须重新盘点。
- 清单是源码证据，不是自动视觉验收。动态状态、循环产生的条目和事件行为需配合以下状态表复查。

## L1 → L2 的真实原型图

| HTML ID | 原型入口 | 鸿蒙现状 / 差距 |
|---|---|---|
| account | 账户卡片（未登录/已登录） | settings-account；实际仍为手动快照，不等于 E2EE |
| speechMethod | 语音设置 | settings-models；鸿蒙系统语音独立试用，不能伪装 Apple 引擎 |
| keyboardPrefs | 键盘设置 | settings-keyboard；现状是配置说明，不是预览/布局/反馈原型，**未完成** |
| typingPrefs | 打字设置 | settings-typing；缺默认布局、词库同步与管理个人词典链路，**未完成** |
| installation | 添加 OpenLess 键盘 | 缺独立安装指导页，不能以“平板与 PC”代替，**未完成** |
| appearance | 界面语言与外观 | settings-general；主题已改分段控件，强调色/底布/语言仍**未完成** |
| help | 帮助中心 | settings-help；当前为平台指南和文档链接，非原型三张帮助卡，**未完成** |
| releaseNotes | 版本说明 | settings-about；现状为检查更新页，非原型版本说明，**未完成** |
| privacy | 隐私与数据 | settings-privacy；原型是三条隐私声明，现状混入历史管理，**未完成** |
| license | 开源许可 | settings-license；实际组件署名与原型不同，不能盲抄未使用库的许可，需产品/依赖核实 |
| developer | 开发者模式 | 原型直接进入管线/提供商配置；鸿蒙“高级设置”仍为诊断页，**未完成** |

原型没有独立“关于”弹窗、“高级”弹窗、“外观”弹窗或“键盘”弹窗。它们是页面或页面内控件；不能为满足一个想象中的导航层级新增弹窗。

## L2 → L3 / 控件 / 浮层逐项盘点

### 语音设置

1. `data-nav2-sengine`：SenseVoice / Apple / 自定义 API 三个原地引擎选择及选中标记。鸿蒙能力差异仍存在，未声称相同。
2. 本地模型检查：校验中/失败/重试，不应跳转到虚构模型下载页。
3. 自定义引擎“配置 API”：`data-nav2-push="developer"` → 开发者模式页；现状到 credentials，返回链已修复。
4. 语音采集方式：`data-nav2-toggle-capture-menu` → 锚定浮层，按需/保活/常驻选项。**本次修正为三项锚定浮层**，保留原型说明层级；鸿蒙未接入的保活/常驻明确禁用，不能伪造生效。业务能力仍未完成。
5. 麦克风权限：拒绝状态授权提示/授权动作，已授权状态提示；鸿蒙打开系统权限是平台动作，不能伪造权限开关。
6. 语音增强：`audioEnhancement` 真正 L3 → 增强开关/背景降噪/音量均衡/去混响/恢复默认。鸿蒙暂未接入独立处理项，**未完成**。
7. 鸿蒙额外的输入设备、电平测试不属于 HTML 原型；设备 Sheet 本次统一 × / 标题头，无重复原生关闭按钮。离页停麦克风的旧保护保留。

### 开发者模式 / 模型与提供商

1. 处理管线：传统/多模态分段选择；自动润色；传统识别区域和多模态说明随管线切换。
2. 提供商列表：点行选择，勾选当前项；配置铅笔独立，不得把整行点按等同编辑。**本次修正**。
3. 添加识别/文字提供商：`devAddProvider` 高 Sheet，原型直接显示表单，不是先打开服务商列表页。**本次修正为默认服务商表单**。
4. Sheet 头：左 ×、居中标题、右 ✓；新增/配置标题区分。**本次修正**，取消不创建渠道，保存保留既有事务/错误处理。
5. “提供商 / 选择”：`data-nav2-dev-open-picker` → 含默认模型和地址的锚定菜单，选择后更新表单默认值。**本次修正为 bindPopup**。已保存渠道不支持直接改 providerType，明确禁用，不伪造迁移。
6. API Key：密码输入/显示隐藏；不读取已保存密钥回显，留空保留。保留鸿蒙安全策略，不抄“钥匙串”的平台名。
7. 模型名称、Base URL；不同提供商的真实凭据字段保留。默认值来自真实描述符，不硬编码原型中的模拟服务。
8. 流式输出开关：HTML 有此项，鸿蒙未提供对应统一设置，**未完成**。
9. 连接测试/拉取模型/启停渠道是现有平台扩展，保留真实功能；不是 HTML 独立 L3 页面。
10. 删除提供商：`confirmDelete`，独立确认/取消，不能内联红标签+横排按钮。**本次修正为 Action Sheet**。
11. 返回顺序：选择浮层 → 删除确认（如打开） → 编辑 Sheet → 调用页面。**本次修正**，busy 时不穿透返回。
12. 原型完整配置 Sheet 有底页缩退/圆角/亮度联动，鸿蒙尚未逐帧验证同等动效；**不能宣称视觉 1:1**。

### 账户 / 云同步

1. 未登录：GitHub 登录、设备代码复制、授权网页、取消/过期/失败。已有真实设备授权，不复制原型固定代码或固定倒计时。
2. 已登录：同步 off / locked / enabled 三种条件 UI。当前鸿蒙没有这些 E2EE 状态，**未完成**。
3. `accountSyncPass` setup：设置密码、确认密码；change：当前密码、新密码、确认；unlock：单密码。三种状态均使用 × / 标题 / ✓ 表单 Sheet，鸿蒙接口未接入，**未完成**。
4. 自动同步开关、立即同步、锁定密钥、修改密码、解锁：**未完成**。
5. `accountSyncServer`：服务器地址表单 Sheet，× / ✓ 保存，错误原地显示。鸿蒙接口未接入，**未完成**。
6. `accountSyncRestore`：云端词典数/风格数/冲突数 + 合并按钮。**本次补上恢复前 Sheet**，但当前快照接口没有冲突预览，文案明确仅恢复快照；不捏造原型的“0 冲突”。因此仍**非业务对齐**。
7. 删除云端备份：`confirmDelete`。**本次修正容器**，保留打开时 revision 防止删除错误快照；旧手动快照不冒充 E2EE 备份。
8. 退出账户：`confirmDelete`。**本次新增确认**，不可直接执行退出；取消不变更登录态。
9. 底层 Core 已有 `cloud_sync_e2ee/api.rs`，但 Harmony 的 Rust dispatcher / ArkTS API 尚未接入；不能以“Core 已实现”代替平台接入和账户实测。

### 键盘 / 安装 / 打字

1. 键盘设置：预览、语音按钮顶栏/右下角分段、高度 90–120（步进 5）/重置、震动四档、声音开关、音量四档及开关折叠。原型没有键盘设置 L3 弹窗；鸿蒙主应用尚未跨沙箱接入这些配置，**未完成**。
2. 安装页：原型引导系统键盘设置；`sysKbSettings` Sheet 展示键盘/完全访问/切换状态，完成返回安装页。鸿蒙应使用真实系统输入法能力，不伪造 iOS 完全访问，**未完成**。
3. 打字：中文全拼/英文分段；自动学习；同步（忙碌/失败重试）；管理个人词典跳转到词典根页再返回原调用页。现状缺这些完整链路，**未完成**。
4. 现有翻译/纠错入口不是上述链路的替代；其“返回打字设置”已加入实际返回栈回归测试。

### 外观 / 帮助 / 隐私 / 许可 / 版本

1. 主题三段：跟随系统/浅色/深色；**本次修正为原地分段**，后端成功才应用主题。
2. 五个强调色圆形色样与选中勾；浅色背景天蓝渐变/纯净灰白分段；界面语言点按轮换。鸿蒙缺前两项与多语言，**未完成**，不再把额外主题 Sheet 当作符合原型。
3. 帮助原型是三张说明卡，无额外弹窗；现有外链/账户/模型向导是扩展。跨 L2 返回调用者已修复。
4. 版本说明原型为三条版本功能说明，无更新渠道选择 Sheet。现有检查更新是额外功能，不等于原型。
5. 隐私原型三条声明：仅主动录音、不主动读剪贴板、不上传日常打字；没有历史保留期限弹窗。现状仍待结构调整。
6. 许可原型列特别鸣谢和 11 个组件；行上有箭头但没有注册许可详情 handler，不能凭箭头臆造 L3 许可弹窗。

## 本次通用容器修正

`SettingsOverlays.ets`：

- 配置 Sheet：44vp 对称 × / ✓ 头，不是 `PageBackBar`；不会重复绘制页面返回栏。
- 删除/退出：10vp 左右边距、20vp 底边距、14vp 圆角；组间距 8vp；13/12.5vp 居中标题/说明；56vp 最小行高；18vp 危险动作；独立取消组。
- 删除 Sheet 宿主透明，无拖动条或额外关闭按钮；遮罩使用共享 Palette token。
- 设置 overlay 加入统一导航阻塞；系统 Back 先处理 overlay，busy 时不切换底页。
- `Nav` 保存实际设置任务调用栈，支持 L2 → L2 → 工具和跳到词典/历史根页再返回。主标签切换清理任务栈，不留返回环。

## 门禁和交付证据

- 新增 `harmony-settings-depth.test.mjs`：七种深层返回链、overlay 优先、标签切换、原型容器差异；原有测试仅扩展“typed radius”检查允许透明 Action Sheet 的 `LengthMetrics.vp(0)`，未禁用门禁。
- 全部 `harmony-*.test.mjs`：149 passed / 0 failed。
- 官方 lint：0 errors / 117 warnings。没有关闭规则掩盖问题。
- API 23：项目最低版本不变；新用接口由本地 SDK 编译。Linux 官方 `check compat versions` 返回 Unsupported platform，**未完成官方兼容性扫描**；设备 API 26 不能替代 API 23 真机验收。
- 严禁修改的三个文件不在 diff 中；不引入 Web、不引入 `applyNormalAttribute` 内动画。
- **剩余工作仍需继续实现，不能用本文档代替重写。** 特别是 E2EE、键盘跨沙箱设置、外观持久化、安装指导页和原型的根级入口结构。

## 最终构建、签名与设备补记

- `bash openless-all/harmony/scripts/build-harmony-app.sh`：Rust release、N-API/ArkTS 编译成功。
- staging 工程内 `devecocli build --product default --modules entry@default --build-mode debug`：成功。首次未设置 Rime 环境失败，补齐 `OPENLESS_RIME_PREFIX=/data-win/openless-cache/mobile-rime/harmony/install`、`HVIGOR_USER_HOME`、`DEVECO_SDK_HOME` 后成功；不是忽略构建失败。
- 官方 build 后再次签名，`verify-harmony-hap.sh` 验签成功。
- 新增 `verify-harmony-native-artifacts.py`：检查 HAP 的 Rust 全部 ELF allocated sections 与本次 cargo 产物相同，N-API 与本次 build 的库按字节相同。遵循实际环境 `CARGO_TARGET_DIR=/data-win/openless-cache/other-target`，不错误地比对另一个旧缓存目录。
- 最终 HAP：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。
- 版本：2.0.4 / 152；SHA-256：`d52c753e6ff23a813c50daca719a6c906c1653d7ae92f3fdf296ea2dc98a5879`。
- 指定 `hdc -t 192.168.1.3:38563 install -r`：`install bundle successfully`，没有卸载或清除数据。
- 最终包 `aa start`：失败 **10106102**，设备锁屏；官方 UI layout 也只取得 `ScreenLockRootComponent`。**最终包逐页 UI 点击、截图、持久化回读仍未验收**，已请求用户解锁，不尝试绕过锁屏。
- `audit-settings-prototype --check`、IPC audit `--check`、原型图标 `--check`、`git diff --check` 均通过。
- 原始日志/报告：`/data-win/openless-cache/agent/scratch/settings-deep/`；不提交签名材料、设备界面或生成 HAP。

