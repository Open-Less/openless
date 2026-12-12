# 鸿蒙账户与外观：九项真机反馈落地

对照：`docs/design/mobile-ui-wireframe.html` 的 `renderAccountScreen`、`renderNav2AppearanceSettingsBody` 与设置 L1 账户卡片。服务器行按本次验收要求前置到开启同步之前。

## 逐项实现

1. **L1 账户卡片**：登录后使用真实 GitHub 登录名加载头像，网络失败使用原生头像资源；未登录显示用户头像。未登录和已登录两种卡片的整个区域均可触摸/键盘进入账户页。
2. **账户页顶部**：保留原型的垂直 Hero：84vp 头像 → 标题 → 说明，非横向说明行。
3. **GitHub 设备授权**：启动仅取得并展示授权码，不自动复制、不自动打开浏览器。复制、打开授权网页、右侧取消为三个独立动作；Core pending 会话、Asset 持久化、进程重启恢复和单实例轮询继续保留。
4. **同步服务器**：显示 Core 的实际 `serviceOrigin`；底部 Sheet 可修改并保存。自建服务同时接受访问令牌，调用真实 configure-server / token-sign-in；令牌不写普通偏好文件，关闭 Sheet 时清空内存草稿。
5. **同步密码/E2EE**：不再禁用。设置/修改密码、校验后开启、关闭、立即同步均经 ArkTS → N-API → Harmony Rust → Core E2EE 服务。创建提交确认密码、同意版本和已观察远端版本；已有云端数据解锁后必须确认恢复预览与冲突取舍。密码 Sheet 在网络准备前先打开，失败保留可重试表单。同步开关由 Core 确认状态驱动，输入密码前不会假亮。
6. **主题动效**：独立原生分段滑块，显式 `UIContext.animateTo`；保存 `/themeMode` 后通过应用 Context 设置跟随系统/浅色/深色，页面淡出/淡入过渡。
7. **强调色**：原型五色及名称；原生选中态与动画、平台 Preferences 持久化，语义调色板按选色返回相应资源。
8. **浅色底布**：天空渐变/纯净黑白，平台 Preferences 持久化并用于 AppShell；深色资源不引入浅蓝底布。
9. **语言方框**：外观模式、主题颜色、浅色底布之后，最底部独立“语言”分组，内含“界面语言”行；没有将语言塞入主题模式卡片。当前实际界面语言仍为简体中文，不虚构其他语言支持。

## 真实后端与安全细节

- Harmony host 显式启用 Core `EncryptedSyncConfig`，新增真实 E2EE dispatcher，未模拟同步成功状态。
- Harmony 凭据适配器实现 E2EE wrapping/remembered key 存取、供应商凭据快照导出/恢复、restore permit 校验和本机编辑 generation 通知；账户 OAuth、自建令牌和本机包裹密钥不进入供应商云快照。
- 正常读取使用 `cloud_sync_e2ee_status`，不误用专供旧版 consent 迁移的 `refresh_backup_metadata`。
- 重启后的 GitHub 登录名来自 Core 已持久化的 `marketplaceDevLogin`，而不是临时 UI 静态变量。
- 后端创建与后端启动分离；先恢复 Asset 凭据，再启动 Core 的 E2EE 恢复/自动同步。启动生成的密钥必须刷入 Asset。
- Asset 写入确认只移除已实际保存的同一份记录，防止自动同步期间的新密钥写入被旧确认清空。
- 表单密码不写日志或普通偏好；完成/关闭/离页清理内存草稿。

## 验证结果

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**170 passed / 0 failed**。新增真实控制器测试覆盖先弹 Sheet、密码错误不启用、确认后创建、已有云端数据审阅、服务器保存失败可重试、强调色/底布冷启动恢复、账户名恢复及原型结构。
- `cargo test --locked --manifest-path openless-all/app/Cargo.toml -p openless-core -p openless-harmony-host`：**2100 passed / 0 failed / 14 ignored**（仓库原有忽略项）。包括 Harmony 实际 host E2EE 服务、Asset 冷启动恢复、凭据快照恢复/隔离、恢复屏障和写入确认竞态测试。
- 补齐旧 `backend-2.0.json` 规范 fixture 已落后的 DTO 字段，未跳过契约测试。
- 官方 `devecocli build --product default --modules entry@default --build-mode debug`：成功。
- 官方 `devecocli check lint entry/src/main/ets --format json`：**0 errors / 113 warnings**，未关闭规则。
- `verify-harmony-native-artifacts.py`：HAP 的 Rust ELF 加载段与本次编译输出一致；N-API 与本次 native build 输出一致。
- `verify-harmony-hap.sh`：原生库/Rime/版本/签名验证成功，无 ArkWeb 资源。
- 项目最低兼容 API 23；新增 Image.alt、onSizeChange、setColorMode 等分别为 API 7/12/11 起可用。独立 `devecocli check compat` 在本机 Linux 返回仅支持 macOS/Windows，不能冒称扫描成功；连接真机实际为 API 26。
- 未修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`；没有在 AttributeModifier 中调用 instance.animation。

## 安装与产物

最终文件：`/data-win/openless-cache/agent/scratch/openless-harmony-nine-fixes-signed.hap`

- 版本：2.0.4 / versionCode 152。
- HAP SHA-256：`e3785a8087933b4c4afb2b11f5b9fd98a3c790e398cce3bc155ddb501a003f8e`。
- Rust 输出 SHA-256：`a219b61a5dee19b388f3eb5530af712ea28fc69b3e8444d5c97a4c8be2b0ff62`。
- N-API SHA-256：`30c80d7d0ea98ea4b9e2a5af4a7884fe9b2deca98cb6e660436ff3d539d0e108`。
- 使用指定 hdc、目标 `192.168.1.3:38563` 执行 `install -r`，返回 **install bundle successfully**；未卸载应用、未清除账户数据。
- 真机原生布局树确认：实际 GitHub 账户名、完整服务器地址、可用同步密码入口、前置服务器行，以及外观全部分组。冷启动日志确认 Core ready。
- 未擅自修改用户的服务器、同步密码或云端数据，也未代用户完成 GitHub 授权。因此远端账号授权/实际密码输入及最终跨设备同步仍须用户本人确认，不将结构/控制器测试冒称为已经完成该操作。

`CARGO_TARGET_DIR` 沿用外层配置；中间构建仍在原构建缓存，仅将最终签名 HAP 放入指定 scratch 目录。
