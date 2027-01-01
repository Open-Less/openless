# 12: 桌面三平台原生系统适配层与干净本地打包脚本

**Wave:** Wave 2（可与 `02`～`09` 同时并行，零代码冲突；仅依赖 `01` 定义的抽象 OS Ports）
**Layer:** 适配层（`crates/adapters/os-macos`、`os-windows`、`os-linux` + 本地打包脚本）

**What to build:**
严格遵循依赖倒置（细节依赖抽象），为 macOS、Windows、Linux 实现职责极薄的系统能力适配层，只负责对接操作系统原生 API 实现 Ticket 01 定义的平台抽象端口，绝不在原生层夹带任何业务规则或状态机；同时建立极简、干净、零旧契约门禁污染的本地编译与 macOS DMG 打包脚本。

核心行为：
1. **三平台极薄 OS 适配实现**：
   - **音频采集与回放**：依据 Ticket 01 审计结论按需引入必要音频底层（如 CPAL 补丁），实现麦克风枚举、录音采集、实时电平监控与历史回放；
   - **全局快捷键与事件捕获**：三平台原生热键监听、左右修饰键状态与录制 ESC 拦截；
   - **前台上下文、焦点与文本注入**：前台应用识别与图标获取、光标/选区读取、精准文本写入（含终端兼容与回执检查）、剪贴板兜底；
   - **系统集成与各平台官方规范（严禁照抄旧源码野路子）**：
     - **标准目录规范**：macOS 严格区分 `~/Library/Caches/<BundleID>/`（缓存）、`~/Library/Application Support/<BundleID>/`（数据）、`~/Library/Logs/<BundleID>/`（日志）；Windows 使用 `%LOCALAPPDATA%` / `%APPDATA%`；Linux 遵守 XDG Base Directory（`XDG_CONFIG_HOME` / `XDG_DATA_HOME` / `XDG_CACHE_HOME`）。
     - **应用身份、图标与开机自启规范**：macOS 必须以正规 `.app` Bundle（完整 `Info.plist`、`.icns` 图标、`CFBundleIdentifier` 与签名身份）运行，开机自启必须采用 Apple 官方 **`SMAppService.mainApp`**（严禁使用 `auto-launch` 等三方库往 `~/Library/LaunchAgents/*.plist` 写入指向裸可执行文件的旧式项，彻底杜绝系统设置“登录项与扩展”出现无图标黑框 `exec`、`openless` 与 🔍 放大镜异常）；Windows 遵守标准启动项与图标元数据规范；Linux 遵守 XDG Autostart `.desktop` 与标准图标规范。
     - **权限与窗口集成**：平台权限探测与系统设置跳转、悬浮窗与托盘、打开链接/定位文件、Linux 输入法集成适配；各平台专属代码与打包资源严格归位在各自平台目录。
2. **极简干净的本地打包脚本**：
   - 建立清晰精简的本地编译与 macOS App Bundle / DMG 打包入口，彻底摆脱旧 `scripts/contracts/` 或旧白名单门禁。

**Blocked by:** 01: 三层架构蓝图、深模块抽象契约与极简空仓骨架

**Context Fence（上下文读取白名单与禁区）:**
- **允许读取**：本票文件、`AGENTS.md`、`SPEC.md`、Ticket 01 产出的 OS Port 契约、复用审计报告与本票 crate 占位；仅只读查阅外部参考源码中三平台系统 API 调用边界事实，以及离线备份中经 Ticket 01 批准的音频补丁与本地打包步骤。
- **严禁读取**：`issues/` 下其他本地票；GitHub 云端旧 README/历史 Issue/历史 PR；严禁引入任何旧契约脚本或旧 CI 检查逻辑。

**Status:** ready-for-agent

- [ ] macOS / Windows / Linux 适配 crate 严格实现 Ticket 01 的抽象端口，原生代码中零业务逻辑重复。
- [ ] 在适配契约层编写并跑通可自动化的定向 TDD 测试（隔离目录与偏好；前台焦点/粘贴测试串行执行，目标失效即停），留存先红后绿证据。
- [ ] 平台专属依赖全部汇总归口至根 `[workspace.dependencies]`，砍掉与原生方案重复的胶水库（如 `auto-launch`），无多余多版本冲突；各平台专属适配与打包资产严格归位在各自对应平台目录。
- [ ] 通过各平台官方标准契约测试：标准缓存/数据/日志目录路径正确，macOS `.app` Bundle 元数据/图标完整且自启采用 `SMAppService.mainApp`（彻底杜绝黑框 `exec` 与 🔍 放大镜问题），Windows/Linux 各自遵循官方标准。
- [ ] 本地构建与 macOS DMG 打包脚本语法 0 断链、零旧契约引用（本票暂不执行全量 DMG 打包验收）。
- [ ] 诚实区分验证结论：macOS 给出本机编译与局部适配验证日志；Windows 与 Linux 仅做本机可负担的纯逻辑/静态检查，实机运行项标明“待对应平台真机验证”。
