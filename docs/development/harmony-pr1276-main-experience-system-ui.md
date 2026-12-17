# PR #1276：主应用体验与官方组件复核

## 修复范围

- `AppShell`：移除单页 `Tabs/TabContent/tabBar(builder)` 宿主，使用原生 `Stack` 将内容与稳定 Dock 作为同级节点。Dock 不随路由分支销毁、不重设 key、不延迟隐藏；菜单继续由 `Button.bindMenu` 管理。避免切换页面后 TabBar builder 的延迟提交重新建立菜单锚点。保留二级页、键盘、模态与词典多选时的隐藏/禁用规则、宽窗口 rail 及页面自身 Dock 净空。
- 删除帮助中心的导航注册、搜索分组、渲染代码、图标分派及翻译条目。诊断直接保留在“帮助与关于”分组，关于页也可进入，不丢失诊断能力。旧 `settings-help` 不再是合法路由。
- 隐私页明确本地/云端识别、主动提交音频与文本、系统麦克风/剪贴板授权、账户和可选加密同步、本机清理与云端副本区别、日志脱敏及恢复密钥责任。法律说明用无截断的原生文档文本，不塞进限制两行的列表副标题。
- 开源许可保留 Rime、Open Runde、Rare UI 的真实致谢，补充 Serde/serde_json、Tokio、Reqwest、Rustls、ring、rusqlite、SQLite 及原文链接；区分 SPDX 的 OR/AND。根据鸿蒙 host 与共享 core Cargo.toml、离线 cargo metadata 核对依赖及许可，不挪用 iOS 示例依赖。明确主要组件列表不是完整传递依赖 SBOM，也不把链接列表宣称为完整许可证分发包。
- `Index`：背景色与渐变直接绘制于扩展系统安全区的根节点，不再依赖可能按旧边界测量的子背景画布；前景仅避让一次，底部仍为两个重叠 inset 的 max。`EntryAbility` 保持 fullscreen + 透明系统栏，关闭系统栏颜色动画，避免异步布局时白条或旧色过渡。

## 本地 SDK 审核

审核根：`/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/ets/`。本机 SDK 高于最低版本，逐项看成员 `@since`，没有以“能编译”替代 API 23 核对。

已枚举 `api/@ohos.arkui.advanced.*.d.ets` 的全部 **44** 个声明模块，并检查 `kits/@kit.ArkUI.d.ts` 的导出。候选覆盖 Chip/ChipGroup、ComposeListItem、SubHeader、Dialog、SegmentButton、Popup、Filter、标题栏、ToolBar、刷新与 V2 对应模块。只采用既有 V1/API 23 以内成员，不因 SDK 中出现 V2 名称就直接引入。

| 替换/复用 | 声明及版本 | 落点 |
|---|---|---|
| `SubHeader` | `advanced.SubHeader.d.ets`，基础标题/操作项自 API 10 | `SettingsSection` 分组标题；共享 `SectionTitle` 标题和动作 |
| `ComposeListItem` | `advanced.ComposeListItem.d.ets`，contentItem 自 API 10 | 共享 `RowItem` 文本内容、设置选择行与导航行；点击仍由单一原生 Button 承担，不给高级组件挂通用点击事件 |
| `Select` | `component/select.d.ts`，基础选择成员在 API 23 前 | `SettingsChoiceRow` 的手工单选 sheet 整体删除，交由系统管理选择弹出、滚动、键盘与焦点 |
| `ChipGroup` | `advanced.ChipGroup.d.ets`，基础 items/selectedIndexes/multiple/onChange 自 API 12 | 词典来源筛选 `CapsuleTrack`，移除手绘选中滑块/按钮层；非法或未变索引不写入 |
| `AlertDialog` | `advanced.Dialog.d.ets`，基础 API 10；role API 12；defaultFocus API 18 | 历史/词典共享确认框；设置与渠道删除确认内容。取消默认焦点、破坏性角色由系统渲染；设置仍由原 bindSheet owner 决定成功后关闭，忙时回调 fail-closed |
| `LoadingProgress` | `component/loading_progress.d.ts`，基础 API 8 | 共享 Skeleton 的装饰性灰条改为原生加载状态 |
| `bindMenu`、`SymbolGlyph` | `component/common.d.ts` / `symbolglyph.d.ts` | Dock、词典等已有菜单及符号保持系统组件，不另写弹出层 |
| fullscreen/system bars/expandSafeArea | `api/@ohos.window.d.ts`：fullscreen/透明栏 API 9，系统栏动画开关 API 12；common 安全区 API 10 | 根画布与单一 inset 所有权 |

## 保留项及原因

“全部用系统组件”不等于所有业务文档/表单都替换成不合适的高级控件：

- 密码、恢复预览/冲突处理、渠道编辑、词典编辑等复杂业务表单继续用官方 `bindSheet` + 原生输入/按钮承载，保留忙状态、修订号、权限与 Core 确认边界；不是自绘遮罩或 Web 弹窗。
- 设置确认保留原生 sheet 宿主，但内部手绘标题/分隔线/双组按钮已替换为官方 AlertDialog 内容；不创建嵌套弹窗控制器，也不把未完成的异步操作自动关闭。
- 信息性短标签仍为原生 Text；不是可选择/可关闭控件，不强制改成可交互 Chip。`Badge` 适合附着目标上的计数，而非把所有许可/状态文字伪装为通知徽标。
- `Refresh` 未用于普通“刷新”动作按钮；没有为静态设置页凭空增加下拉刷新的网络语义。现有按钮和加载状态继续真实执行相应请求。
- Dock 的选中指示仍为保留节点的原生属性动画，不把业务 Dock 重构成又一个会重建菜单锚点的 TabBar builder。
- 三个禁改文件未修改；没有引入 `AttributeModifier.instance.animation()`。

## 验证

- 全量 `node --test openless-all/app/scripts/harmony*.test.*`：**338 passed / 0 failed / 0 skipped**。包括新增菜单宿主结构、ChipGroup 越界/重复/持久化所有权、确认框忙态/取消、法律文本无截断测试；原历史/词典/账户安全回归继续通过。
- `devecocli check lint ... --format json`：**0 errors / 128 warnings**；没有禁用规则。warnings 仍需与 API 编译/真机验收区分。
- `build-harmony-app.sh`：最终原生 `assembleHap` **BUILD SUCCESSFUL**，34 tasks executed / 0 up-to-date；ArkTS 编译成功。构建后逐文件比对全部 `.ets`，staging 与当前源码零差异。
- 签名前资源 ID 门禁：**75 references match restool**；完成后独立重跑也通过。没有改动或绕过门禁脚本。
- 本地 debug 签名及 `verify-harmony-hap.sh`：**signature verified**；产物 `entry-default-signed.hap`，versionName `2.0.5` / versionCode `244`。
- 产物路径：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。
- `audit-harmony-ipc.mjs --check`：通过（112/210 wired，98 unimplemented 是现有报告，不宣称全部 IPC 已实现）。
- `git diff --check`：通过。

## 验收边界

本轮没有 API 23 真机交互验收结果；自动化的稳定宿主契约与 ArkTS 编译不能代替设备上快速切 Tab/+、浅深色切换、旋转/分屏、系统手势导航栏、键鼠焦点的视觉验证。Linux 的 DevEco compat 不受支持，不宣称已跑兼容性扫描。未跑 AOCI，未覆写 CARGO_TARGET_DIR，未执行 git push；仅本地提交。
