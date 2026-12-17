# 设置卡片与深层容器对齐：本轮交付记录

**这是部分实现交付，不是“全部 L2/L3/L4 已 1:1 完成”的验收声明。**
唯一视觉依据：`docs/design/mobile-ui-wireframe.html`。此前未完成项见 `SETTINGS_DEPTH_ALIGNMENT.md`；本文仅覆盖下面明确列出的增量。

## 原型证据与本轮实现

| 项目 | HTML 证据 | 实现与边界 |
| --- | --- | --- |
| 设置卡片容器 | `--r-card:24px`、`.inset-group`、`.group-header`、`.group-list`、`.nav2-sky-canvas` | `SettingsSection` 统一 24vp 圆角、8vp 分组间距、16vp 标题缩进；去掉根列表强制 16vp。天蓝底布白色 90% 表面、0.75vp 边框且无阴影；纯净底布 #F8F9FB、1vp 边框、10vp/2vp 轻阴影。深色 #1C1C1E、0.5vp 边框、透明阴影。未逐帧验收背景模糊等效性。 |
| 外观选项 | `renderNav2AppearanceSettingsBody` | 修正文案为“天蓝渐变 / 纯净灰白”；保留 Appearance Preferences 持久化及显式 animateTo；仅支持中文时不再弹出只有一项的语言选择器。没有新增原型不存在的预览。 |
| 高级设置/开发者模式 | `renderNav2DeveloperSettingsBody` | 原 `settings-advanced` 改为开发者模式，直接承载真实 CredentialsPage；仍由 AppShell / PageBackBar 管理，SettingsPage 保持根列表状态。原诊断页移到帮助中心的独立入口，不丢失日志与平台功能。 |
| 处理管线 | 同上 | 原地分段改用 AppearanceSegment：传统模式 / 多模态模型；保留真实 Core 写入、自动润色、提供商新增/配置/测试、删除确认；增加原型中的多模态说明。没有伪造未实现的流式输出开关。 |
| 开关 | `.nav2-switch` | 去掉共享 SettingSwitch 中的鸿蒙默认 Toggle，以 ArkUI Button/Stack/Circle 实现 51×31 轨道、27 圆钮、20vp 位移和 220ms 显式 animateTo。44vp 触摸区、Switch 无障碍语义；提交前不乐观切换，账户密码流程仍先请求确认。深色自定义强调色联动尚未逐项验收。 |
| 选项 Sheet | 表单 Sheet 的对称关闭头；共享 SettingsSheetHeader | 去掉系统关闭钮、拖动条、默认高亮；添加统一头部、背景与遮罩。Back 优先关闭 Sheet；取消不写入、重复选择不写入、越界/过时点击无效，离页释放 overlay。 |
| 配置 Sheet | `devAddProvider`、账户表单 | CredentialsPage 和 SettingsPage 配置 Sheet 去掉系统拖动条；保留共享头部和现有删除/退出/清理 Action Sheet。未新增 HTML 不存在的确认设计。 |
| 帮助中心 | `renderHelpScreen` | 补齐“开启键盘 / 风格与翻译 / 历史与词典”三张独立卡片，29vp 图标底块、10vp 图标间距、6vp 标题正文间距；键盘启用文案使用真实鸿蒙能力，原有指南/外链保留为扩展。 |
| 版本说明 | `renderReleaseNotesScreen` | 页名改为版本说明，新增实际版本分组与三条功能说明；保留额外更新功能。未冒称鸿蒙已有原型中的离线识别引擎。 |
| 隐私与数据 | `renderPrivacyScreen` | 补齐仅主动录音时采集、不主动读取剪贴板、不上传日常打字内容三条声明；既有保留/清理选项另分“本机数据”，清理继续使用独立 Action Sheet。 |
| 开源许可 | `renderLicenseScreen` | 分为特别鸣谢 / 第三方组件 / 源代码；现有真实署名保留许可类型与原文外链，不把 iOS 示例依赖伪装成鸿蒙依赖。原型没有许可详情事件，未臆造 L3 许可弹窗。当前列表不是完整依赖 SBOM。 |

## 尚未完成，不能勾选为通过

1. HTML 和现有设置路由中均未找到名为“卡片模式”的独立设置页，也没有可逐项照抄的该页预览卡片。**未完成用户所述独立“卡片模式页重写”**，不能以通用卡片容器修正替代。
2. 键盘预览、语音按钮位置、高度/震动/声音与跨沙箱持久化，以及打字页默认布局等完整原型，本轮没有实现。
3. 尚未把所有 L3/L4 状态、提供商菜单/编辑/删除、隐私导出/清理逐项跑完真机视觉与业务验收；没有为 HTML 未定义的导出确认或许可详情捏造设计。
4. 真机 UI 抓取曾得到开发者页布局，但随后截图已显示音乐应用，后续 layout 返回空树。已暂停点击，避免干扰用户；不能把该截图当作本应用视觉证据。最终包安装后未再抢占前台进行点击。
5. API 23 项目兼容目标未上调，新控件只使用现有 ArkUI 基础接口。官方 `devecocli check compat versions` 在 Linux 返回 Unsupported platform，因此**官方兼容性扫描仍未完成**；SDK 编译不等于 API 23 真机认证。
6. `devecocli` 本地版本没有 test 子命令；仓库 Harmony 回归通过 Node 执行，官方构建与 lint 通过 devecocli 执行，不混淆这两类证据。

## 回归与门禁

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**176 passed / 0 failed**。
- 新增 `harmony-settings-html-surfaces.test.mjs`：选项 Sheet 取消/重复/越界/离页行为；自绘开关确认状态；明暗卡片资源与几何；开发者入口；帮助/隐私/版本/许可结构。
- 更新设置路由回归：诊断独立路由、帮助搜索入口保留、各功能组归属唯一。
- `devecocli build --product default --modules entry@default --build-mode debug`：成功。
- `devecocli check lint`：**0 errors / 114 warnings**，未关闭规则。
- 原型清单 `--check`、IPC audit `--check`、`git diff --check`：通过。IPC audit 仍明确报告 96 项未实现，未将它们伪装为已接入。
- 未修改 PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets；未在 AttributeModifier.applyNormalAttribute 中添加动画；没有引入 WebView 或 HTML 渲染。

## 构建、签名与设备

- 从 Rust release → N-API/CMake → ArkTS → HAP 重新构建；保持外层提供的 `CARGO_TARGET_DIR`，继续使用 sccache。最初前台构建超时，后续后台重试并重启卡住的 sccache 服务后完成；没有使用旧 Rust 库替代本次构建。
- 官方 devecocli 最终构建后重新签名。`verify-harmony-native-artifacts.py` 核验 Rust 全部 ELF allocated sections 与本次 Cargo 产物一致、N-API 与本次产物按字节一致；HAP 验签成功。
- 最终签名 HAP：`/data-win/openless-cache/agent/scratch/settings-card-depth/openless-settings-alignment-signed.hap`。
- 版本：2.0.4 / 152。
- SHA-256：`ee2bc0d8ff71911f6337d0cc7b165d328738d7e38fcc39553bbd9f19750c5e78`。
- 指定 hdc `-t 192.168.1.3:38563 install -r`：**install bundle successfully**；未卸载、未清除应用数据。
- 最终日志、lint JSON、测试、验签与 native provenance：`/data-win/openless-cache/agent/scratch/settings-card-depth/`。
- 仅本地提交至 `harmony-ime-alignment`；不推送 origin。
