# 设置页六项真机反馈：修正与验收边界

## 对照依据

唯一设计依据：`docs/design/mobile-ui-wireframe.html`。

- L1 页面及搜索工具栏：`renderNav2SettingsRootBody`，11157–11186 行。
- L1 账户入口两个状态：`renderNav2SearchableBody`，10860–10920 行。
- 账户页各组顺序和文案：`renderAccountScreen`，5842–5940 行。
- 入口卡几何：`.empty-state.size-card` / `.empty-card-tile`，1799–1825 行；`.list-row.account-hero-row`，853–855 行。
- 图标：`gitOrbitAvatarSVG`（10086 行）、`emptyPictureSVG("icon-lock")`（5520 行）、`KUBAI_DUOTONE`。`extract-account-icons.mjs --check` 可核对生成的浅/深色原生 SVG，不包含 Web 页面或运行时脚本。

## 逐项修正

| 反馈 | 本次修正 | 文件 |
|---|---|---|
| 1. 设置 L1 多余刷新 | 移除 SettingsPage 的通用“重新读取”按钮，所有设置页不再自动生成第二层标题/刷新栏。账户刷新只在账户顶栏出现 | SettingsPage、AppShell、Kit |
| 2. 搜索应在右上角 | 初始显示单个 44vp 搜索按钮；点按后在同一顶栏展开搜索输入与关闭按钮；关闭清空查询。不再在列表上方常驻搜索框。输入 placeholder 为“搜索设置项…” | SettingsPage.rootToolbar |
| 3. 账户页纵向顺序 | 居中账户卡 → GitHub 组 → 登录后 E2EE 组 → 独立退出组。移走夹在中间的网络/上次同步/手动快照项目。真实授权码区放在 GitHub 登录行之后，复制、剩余时间、授权网页、取消顺序对照原型 | AccountPresentation、SettingsPage.accountGroup |
| 4. 刷新偏低和返回样式 | AppShell 单一 44vp Stack 顶栏：左圆形 PageBackBar、居中标题、右账户刷新，Row 垂直居中；SettingsPage 关闭 PageScaffold 标题栏。全应用由 AppShell 绘制的二级返回均复用同一 PageBackBar 圆形模式 | AppShell、Kit |
| 5. L1 账户卡形态 | 未登录为 40vp 锁图标底座、22vp 锁图标、说明及“前往登录”，不是带箭头的大头像行；登录后为 58vp Git 轨道头像、20vp/650 用户名、13.5vp 副标题及箭头，无多余“已登录”尾值。分别使用原型边距、22/24vp 圆角 | AccountPresentation、account_*.svg、颜色资源 |
| 6. 本轮相关文案 | 对齐“欢迎使用 OpenLess”“登录 GitHub 开启跨设备云同步”“GitHub 已验证 · 重启保持登录”“使用 GitHub 登录”“端到端加密云同步 (E2EE)”“加密云同步”“自动加密同步”“设置同步密码并开启”“同步服务器”“退出账户”“复制授权码”“打开 GitHub 授权网页”“取消登录”等；无搜索结果改原型提示，搜索时隐藏版本页脚 | SettingsPage、AccountPresentation |

账户页面几何：84vp 头像，22vp/600 居中标题，头像下 12vp 间距，说明上 4vp 间距，卡片 24vp 上下/16vp 左右内边距；分组圆角 24vp，组头缩进 16vp，组内标签间距 8vp；账户页组间距 20vp。返回栏没有在账户组件中重复绘制。

## 不得伪造的动态状态与尚未完成范围

本轮修复的是上述可见布局和涉及的静态文案，**不是把此前所有设置页面和 E2EE 接入一并宣布完成**：

- Harmony bridge 仍只有手动快照，没有 E2EE 密码/锁定/服务器/合并接口。因此只展示原型的 `off` 状态顺序；“自动加密同步”“设置同步密码并开启”“同步服务器”禁用，并保留“当前鸿蒙版本暂未接入端到端加密云同步。”能力说明。
- L1 登录副标题使用真实状态“GitHub 已登录 · 未开启”，不会照抄原型演示状态“正在加密云同步”。真实用户名、授权码和到期时间来自授权接口，不硬编码 `appergb`、`WDJB-MJHT` 或 `842`。
- 手动快照功能保留在“高级设置 → 兼容云端快照”，不再混入账户原型序列；上传/恢复/删除仍使用旧接口和 revision 安全保护。
- 既有 L1 的平板/PC 扩展项、关于/高级入口和其他设置子页的全部内容差距，仍以 `SETTINGS_DEPTH_ALIGNMENT.md` 的未完成项为准。本次不能宣称“全体设置 L1 和所有相关子页的全部文案已完全一致”。
- 最终包的几何截图、真实点击及账户登录后的所有状态验收仍待解锁设备。源码断言不是像素对比。

## 自动回归和构建

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**154 passed / 0 failed**。
- 新增 `harmony-settings-six-feedback.test.mjs`：逐项检查入口、工具栏、账户顺序、刷新去重、图标与授权文案。原有页脚测试改为 HTML 的“非空搜索隐藏版本页脚”，没有删除门禁。
- `bash openless-all/harmony/scripts/build-harmony-app.sh`：Rust release、N-API、ArkTS、签名成功。
- staging 工程官方 `devecocli build --product default --modules entry@default --build-mode debug`：成功。
- 官方 `devecocli check lint entry/src/main/ets --format json`：**0 errors / 125 warnings**，未关闭规则。
- `extract-account-icons --check`、`audit-settings-prototype --check`、IPC audit `--check`、`git diff --check`：通过。
- 项目最低版本保持 `6.1.0(23)`。新增使用原生 ArkUI 既有基础布局/组件；没有 Web、没有在 `AttributeModifier.applyNormalAttribute` 中调用 `instance.animation()`，没有改三个禁区文件。
- 官方 `check compat versions` 在本机 Linux 返回“不支持该平台”，因此官方兼容性扫描**未通过验收**，不能用 API 26 真机替代 API 23 验收。

## 最终 HAP 与真机安装

- 包：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。
- 版本：2.0.4 / 152；官方 build 后再次签名并验签成功。
- SHA-256：`6d04cb4edd1e95db48859bd6d4990605608c65782826d41a8340c15db9af0a43`。
- 最新 Rust 产物取自实际 `CARGO_TARGET_DIR=/data-win/openless-cache/other-target`。`verify-harmony-native-artifacts.py` 核对 HAP 全部 ELF allocated sections 与本次 Rust 产物相同，N-API 与本次 build 产物逐字节相同。
- staging 中 **85 个 ArkTS/账户 SVG 文件**与工作区逐字节一致。
- 指定 `hdc -t 192.168.1.3:38563 install -r` 返回 **install bundle successfully**，未卸载或清理数据。
- 最终启动仍返回 **10106102：设备锁屏**。已请求用户解锁，没有绕过锁屏或记录 UI 验收通过。
- 日志/证据：`/data-win/openless-cache/agent/scratch/settings-six/`。

## 本地提交异常说明

验证期间，同一工作目录中的另一会话生成自动提交 `526bd73d`，收进了本轮尚未提交的部分修改及构建临时版本号。没有改写该提交；后续本地收尾提交恢复源码原始版本占位符，保留构建脚本在 staging 写入实际版本的既有流程，并补齐样式、回归与本记录。未推送 origin。
