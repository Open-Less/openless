# 鸿蒙真机反馈：登录恢复、设置 L1 与强调动效

## 根因和修复

### P0：浏览器授权期间被杀进程

原来 Core `DeviceFlowRegistry` 的 device code / Instant 到期时间只在内存，账户页和风格市场各自拥有轮询循环，离页和设置分类切换还会取消会话。仅保存 UI 的 flowId 不能修复：冷启动后 Core 已不认识该 ID。

现在：

- Core 将 device code、公开展示元数据、绝对到期时间、轮询间隔存入 CredentialStore。鸿蒙通过系统 **AssetStoreKit** 落盘，不存偏好、普通文件或日志；恢复接口只返回公开元数据。
- `HarmonyApi.native` 等待凭据队列真正写入 Asset 后才返回 start。浏览器启动在此之后；保存失败不跳浏览器。Token 写入先于 pending 删除，避免在两次 Asset 操作之间被杀造成两者都没有。
- `LoginSession` 是进程级唯一轮询者，独立于页面挂载。Index 在凭据恢复之后、AppShell 在回前台时、设置账户页/市场在进入时幂等恢复。重启不会重新计算完整有效期，也不会绕过 GitHub 的最短轮询间隔。
- 页面退出/分类切换不再取消 OAuth。网络异常保留会话重试，slow_down 的间隔写回凭据；授权成功、拒绝、过期、显式取消清理临时会话。取消/恢复/慢请求有代际保护，避免晚结果覆盖新状态。

### 设置 L1

原型同时包含用于折叠联动的 inline title 与 large title。原生实现没有 HTML 的滚动折叠联动，导致两个“设置”永久同时出现。删除工具栏中重复的小标题，保留一个大标题、右侧搜索及搜索展开/关闭行为；L2 的标题/返回/账户刷新不变。

### 阴影和动效

- 新增浅/深色 `c_accent_shadow`、`c_dock_shadow` 语义资源；强调按钮、当前风格卡片与已登录账户头像采用蓝色柔和阴影，Dock 胶囊和 + 键使用稳定浮层阴影。
- 原生 `PressFeedback` 使用组件自身状态、onTouch 和 UIContext.animateTo；Down 缩小，Up / Move / Cancel 回弹。重复卡片按 key 隔离，减少动效时长为 0。不注册抢权手势，不用定时器实现按压。
- 覆盖共享按钮/列表行、首页 Hero/快捷卡、设置入口/账户行、已安装和市场风格卡、Dock 按钮。
- Dock 仅用户主动 openPrimary 时以显式 animateTo 移动唯一滑块；程序路由、二级页返回、初始测量/首帧直接定位。保留首帧不透明表面，不增加启动材质深浅切换。
- CardPressModifier 仍只使用安全 scale/opacity；没有添加任何 instance.animation() 调用。

## 验证记录

日志与可安装副本：`/data-win/openless-cache/agent/scratch/harmony-acceptance/`。

- 全部 `node --test openless-all/app/scripts/harmony-*.test.mjs`：**162 passed / 0 failed**。
- Core `marketplace_contract`：**18 passed**；`oauth_resume_contract`：**2 passed**。后者销毁 Backend 后创建全新 vault/Backend，仅由磁盘恢复并完成 Token 交换，同时验证过期/取消删除、公开返回不泄露 device code。
- 新的 ArkTS 控制器/桥接测试覆盖杀进程恢复、重复恢复不重复轮询、slow_down、网络重试、取消与晚 start 的竞态、Asset 完成前不启动浏览器、Token 先写再清 pending、持久化失败不伪报成功。动效测试保留真实会抛 Method not implemented 的 modifier stub，并覆盖按压/移动取消/回弹与减少动效。
- `devecocli check lint entry/src/main/ets`：**0 errors / 115 warnings**（官方推荐规则的性能/跨设备等建议，未禁用规则）。
- 仓库完整 Rust/N-API → ArkTS 构建/签名脚本通过；同步后的 staging 再执行官方 `devecocli build --product default --modules entry@default --build-mode debug`，**BUILD SUCCESSFUL**，之后重新签名。
- `verify-harmony-hap.sh`：签名通过，2.0.4 / versionCode 152。
- `verify-harmony-native-artifacts.py`：按本次实际 CARGO_TARGET_DIR `/data-win/openless-cache/other-target` 检查，staging Rust 与最新编译输出字节一致，HAP Rust 的所有加载段一致，N-API 与本次原生构建输出一致。不能误用旧的默认 rust-target 路径判断本包。
- HAP SHA-256：`ed89cc1b708c285c2d0b05b4d20a0e7a08dc6654087953861224c3341210c200`。
- IPC audit --check、git diff --check 通过；PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets **零修改**。

## 明确的验证限制

- 已用指定 hdc 对 `192.168.1.3:38563` **覆盖安装成功**，未卸载/清除用户数据。设备锁屏，aa start 返回 **10106102**，因此不能把安装成功或已有 PID 当成本包启动/视觉验收成功；待用户解锁后检查进程 hilog、设置标题、Dock 首帧/切换和授权恢复。真实 GitHub 账户授权仍需用户本人确认，不伪造实机登录成功。
- 当前连接的 MatePad 报 API **26**；工程最低版本保持 API 23，新增 animateTo 使用 API 10、Asset 使用现有平台凭据链路。Linux 的 `devecocli check compat` 明确不支持，因此不声称完成 API 23 专机验收/官方 compat 扫描。
- 额外尝试的 Core 全量套件在未修改的 `tests/contract_2.rs` 遇到两个现存快照失败：startup/event fixture 缺少已有的 `skipAutoStyle` / `stylePackId` / `stylePackName` 字段。失败与本次 OAuth 修改无关；没有修改这些基线 fixture 来掩盖结果，也不声称 Core 全量全绿。上述 OAuth 专项 20 项和鸿蒙全量 162 项均通过。
