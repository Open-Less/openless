# Dock 二级页返回阴影闪烁修复

## 排查与修复

- `Index → AppShell → ProductDock → SlidingSelection` 与 `Nav.go / openPrimary / back` 全链路没有 Dock 延迟显示 / 延迟阴影定时器。`ProductDock` 的两个外部阴影由原生 `dockShadow()` 同步提供；选中块没有阴影。
- 原先 `AppShell.barHeight(dockHidden() ? 0 : 56)` 在市场、翻译、历史、设置二级页、键盘及弹层显示时折叠原生 TabBar，返回时重新撑开。即使 ArkTS Dock 实例未销毁，阴影宿主仍经历零高度到正常高度的重新布局。这是本次移除的返回首帧阴影风险链，不是靠延时遮盖。
- TabBar 现在始终保持 `Layout.dockBarHeight(...)`；原有 `barOverlap(true)` 保证隐藏时不挤占二级页内容。Dock 继续用 `Visibility.Hidden`（不是 `None`）与 `enabled(false)` 隐藏 / 禁用。移除 Dock 外部断点 `if`，宽窄窗口切换也不销毁其阴影节点；原生宽屏 rail 保留。
- `SlidingSelection.onAreaChange` 原先不区分位置变化或重复尺寸，会再次写入 `trackWidth / thumbX`，甚至在 route / selected 两个 prop 的通知间隙覆盖主动切 Tab 的目标。改用 API 12 起的原生 `onSizeChange`，相同宽度与无效尺寸直接返回；真实缩放仍同步定位。
- `Nav.dockSwitchRoute` 与现有 `UIContext.animateTo` 不变：仅主动主 Tab 切换动画，首帧、恢复、二级页返回和减少动效直接定位。没有全 Dock / 全页面路由动画，没有 AttributeModifier 动画。
- 构建顺带发现同文件中设置开关的 `Circle.fill(Color.White)` 被当前 SDK 的重载声明标记为 API 26。改为 API 10 起的 `foregroundColor(Color.White)`，保留白色圆形外观；实际重新编译后该兼容性警告消失，并补回归断言。
- 市场的 300ms 搜索 debounce 与 Dock 无关：市场 / 我的风格共用页面时由 `onStyleSection` 清理，离开页面由 `aboutToDisappear` 清理，异步请求由 generation 隔离。本次增加实际控制器执行测试确认这两条清理路径，没有删除正常搜索防抖或进程级登录轮询。

## 回归覆盖

新增 `openless-all/app/scripts/harmony-dock-return.test.mjs`：

1. 固定 TabBar 几何尺寸、保留阴影节点、隐藏 / 禁用契约及无 Dock 定时器。
2. 执行生产 `SlidingSelection`：重复尺寸 / 非法尺寸零状态写入，不覆盖主动 Tab 动画目标；真实缩放、零尺寸恢复正确。
3. 执行生产市场控制器：复用页面和销毁页面均清理搜索定时器，并作废过期请求。
4. 执行生产 `Nav` 和指示器：四个根 Tab × 市场 / 翻译 / 历史来回；含市场内容 → 详情 → 列表分级返回；返回不新增动画，仅三个真实主 Tab 切换触发动画。

另更新两处旧的“隐藏即折叠高度”结构断言；不以放宽行为断言掩盖回归。三个受保护 IME 文件、构建脚本、签名前资源 ID 门禁及最低兼容 `6.1.0(23)` 均不变。调用方 `CARGO_TARGET_DIR` 原值保留。

## 验证记录

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**204/204 通过**，无跳过。
- `devecocli check lint openless-all/harmony/entry/src/main/ets`：**0 errors / 130 warnings**，未禁用规则。
- 额外执行生产 IME port、contacts Picker、隐私负路径、VoiceClient 隐私、远程麦克风控制器五组主机行为测试：全部通过。
- Harmony IPC 契约、HTML 原始图标校验、`git diff --check`：通过。
- 仓库原生 Rust/Rime → ArkTS 构建成功；最终 `Kit.ets` 再同步 staging 后执行官方 `devecocli build --product default --modules entry@default --build-mode debug`：成功。最终签名前重新执行资源 ID 门禁：**53 references match restool**，然后签名、验签均通过。没有跳过门禁。
- `verify-harmony-native-artifacts.py`：HAP Rust allocated sections 与原有 `CARGO_TARGET_DIR` 本次产物一致，N-API 与 staging 编译输出一致。
- 最终 HAP：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`，versionName `2.0.4` / versionCode `244`。
- 最终 HAP SHA-256：`c3a18970f983c2602b94b5dda829bb52b130886690830035f4ad44d51b9952f9`。
- 已用指定 hdc 对 `192.168.1.3:38563` 执行 `install -r`：`install bundle successfully`。最初启动遇到锁屏 `10106102`；随后最终包重新覆盖安装并 `aa start` 成功，PID `27427`，进程 hilog 有 `core ready`，检查日志无 `Method not implemented` / TypeError / ReferenceError / FATAL。
- 真机确认根页 Dock 存在，并尝试主动切换风格 Tab / 打开菜单；随后前台已变成浏览器，停止交互，没有继续按坐标盲点。**市场 / 翻译完整来回及阴影首帧连续视觉验收未完成**，不把静态截图或安装成功说成视觉全通过。
- 设备报告 API 26；Linux 官方 compat 扫描不受支持。本次新增 / 替换接口已按 SDK 声明核对不高于 API 23，最低兼容配置不变，但不将编译 / API 26 测试表述为 API 23 实机认证。

构建、测试、lint、签名及进程证据保存在 `/data-win/openless-cache/agent/scratch/dock-return-fix/`（本地缓存，不提交签名材料或设备截图）。
