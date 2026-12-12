# OpenLess 鸿蒙 API 23 原生开发与 DevEco CLI 门禁规范

## 必须遵守的开发红线

- **UI 100% 原生 ArkTS / ArkUI**：禁止 WebView、ArkWeb、React 或桌面 Web 页面承载主 App / IME UI；HTML 仅作设计参考。视图派发意图并渲染 Core 确认的快照，不伪造持久化、登录、解锁或同步成功状态。
- **最低运行版本 API 23**：高版本 SDK 能编译不等于低版本设备可调用。当前以 API 26 SDK 编译、最低兼容 `6.1.0(23)`；不得为消除报错提高最低版本。可选高版本能力必须先检查设备 API / SysCap，再访问接口；API 23 路径须有原生降级。
- **严格类型**：禁止 `any` / `unknown`，禁止 `as any` / `as unknown` 绕过检查；显式声明 interface、回调参数、数组元素和返回值。优先 SDK 现成类型，不把 TS 编译器的转译成功当作 ArkTS 类型检查通过。
- **布局父子关系**：`Blank()` 只能放在 `Row` / `Column` / `Flex` 线性容器中，不能直接放在 `Stack` 中（包括条件分支 / ForEach 间接包裹）。叠层占位用有明确尺寸的原生容器。
- **剪贴板 / 密码安全**：保留系统 `PasteButton` 安全组件；只在其成功授权回调与现有访问门控通过后读取剪贴板。不得伪装点击、用普通按钮绕过授权或自动读取。保留 `SecurityMode` 订阅、初始查询、未知状态 fail-closed 及密码框语音 / 学习 / 剪贴板限制。
- **手机与 2-in-1 同时验收**：使用实时底部导航栏 inset，不写死手势条高度；根页为 Dock 留净空，二级页、键盘与弹层正确隐藏 / 禁用 Dock。按窗口断点而非设备名切换布局；保留平板 / PC 原生 rail、旋转与缩放、键鼠焦点、快捷键和状态保持。主 App 不提供听写悬浮子窗口，不得恢复其页面注册、设置开关或快捷键；原生输入法布局不因此改动。
- 未经必要性论证与专项回归，不修改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`。
- 破坏性操作必须原生二次确认；取消、返回、外部点击不落盘。确认固定目标 ID，防过期选中项与重复提交；编辑校验须实时禁用提交并显示原因，提交入口仍需再次校验。

## 沉浸式与动效约定

- 主窗口使用 `setWindowLayoutFullScreen(true)` 与透明系统栏（API 9），`Index` 根背景通过 `expandSafeArea`（API 10）延伸到系统栏下方。`Index` 内容仅避让一次：顶部为系统 top inset，底部为 `max(systemBottomVp, navBarBottomVp)`，不能相加。
- Dock / L2 搜索 / 词典选择栏不再另加底部系统 inset；键盘 RESIZE 生效时根内容不叠加底部手势区域，避免输入法上方多出空带。
- 快捷图标从最终 HTML 的 `ic()` / `KUBAI_LINE.outline` 原样提取，运行 `node openless-all/harmony/scripts/extract-home-icons.mjs --check` 验证浅深资源，不手绘近似图标。
- 列表删除必须先等待 Core 确认，再用 `UIContext.animateTo` 和 `TransitionEffect` 更新保留稳定 ID 的行。失败项保留，不以动画预先伪造成功；减少动效使用零时长。
- 自定义确认框通过同一原生控制器管理开关与动画，Dock 仅在用户主动切换 Tab 时动画选中指示，不将整页路由替换包进全局动画；首帧、程序路由恢复与二级页返回直接定位。卡片/按钮按压使用组件自己的 `PressFeedback` 状态、`onTouch` + `UIContext.animateTo`；Up / Move / Cancel 复位，减少动效为零时长，不增加抢权的手势识别器。保留的 `AttributeModifier` 只设置安全属性，不调用动画接口。
- **真机运行时红线**：不得在 `AttributeModifier.applyNormalAttribute` / `applyPressedAttribute` 中调用 `instance.animation()`。SDK 类型虽允许，MatePad Pro 7.0.0.111 的 ArkComponent 实现会直接抛 `Method not implemented`，启动首次绘制即崩溃。modifier 仅调用已验证的 scale/opacity 等属性；动画留在声明式组件链或 UIContext。不得用 try/catch 掩盖。
- **安装不等于启动验收**：每次测试 HAP 安装后执行 `hdc shell aa start -a EntryAbility -b openless.hm.com`，检查启动结果、PID 与进程级 hilog。若设备锁屏返回 `10106102`，必须先请用户解锁，不能记录为存活验证通过。faultlogger 目录无权限时，用 `hidumper -s 1201 -a "-p Faultlogger -l"` 列举，再用 `-f <文件名>` 读取实际堆栈。

## GitHub 登录的持久化边界

- Core `MarketplaceService` 将 pending flow（含私密 device code、公开展示元数据、绝对到期时间与慢轮询间隔）存入 `CredentialStore`，不得写偏好、普通 JSON 文件、同步快照或日志。鸿蒙经 `HarmonyApi.native` 等待系统 Asset 写入并确认队列后，才允许拉起浏览器。
- `LoginSession` 是进程级唯一轮询所有者，账户页与风格市场只订阅公开快照；离页、切换设置分类不等于用户取消。冷启动须在 `restoreCredentials()` 完成后恢复；前台与账户页进入也需幂等恢复，不重置过期时间或重复创建轮询。
- 授权成功、过期、拒绝与手动取消清除 pending；保存 Token 必须先于删除 pending 的 Asset 操作。网络暂时失败保留会话并重试，持久化失败不得假报成功。`github_device_flow_resume` 只返回公开 flow，不返回 device code。
- 自动回归包括 `harmony-login-session.test.mjs` 的真实 ArkTS 控制器/桥接执行，以及 Core `oauth_resume_contract.rs` 用新 Backend + 新 vault 实例从磁盘恢复、换 Token 与过期/取消清理的测试。

## 先查本地声明与文档，再写代码

以下环境为本机已验证配置；换机器时调整路径，不提交个人签名材料：

```sh
export DEVECO_CLI_CLT_PATH=/home/aeoform/.local/share/harmony/current
export DEVECOCLI=/home/aeoform/.nvm/versions/node/v26.13.1/bin/devecocli
export SDK_ETS="$DEVECO_CLI_CLT_PATH/sdk/default/openharmony/ets"

"$DEVECOCLI" --version
"$DEVECOCLI" docs search showAlertDialog --limit 5
# 从搜索结果复制 documentId，再读取全文（不要猜 ID）：
"$DEVECOCLI" docs read '<documentId>'
rg -n 'showAlertDialog|@since' "$SDK_ETS/api/@ohos.arkui.UIContext.d.ts"
rg -n 'primaryButton|secondaryButton|defaultFocus|fontColor' "$SDK_ETS/component/alert_dialog.d.ts"
```

重点检查 `@since`、`@throws`、参数类型、系统能力及布局限制。本次采用的 `UIContext.showAlertDialog` 自 API 10 可用，其按钮声明在 `alert_dialog.d.ts`；不是把 Web 弹窗搬进 ArkUI。

## 小步门禁：每个 UI / 类型改动后执行

从仓库根目录开始。CLI 1.3.1-stable 的裸 `devecocli check` **仅显示帮助并退出 1**，必须指定 `lint` 或 `compat`。

```sh
cd /opt/openless-spare/openless-all/harmony

# 快速检查改动文件；不自动 --fix，先审查报告。
"$DEVECOCLI" check lint entry/src/main/ets/pages/LibraryPages.ets --limit 30
# 工程原生视图全量扫描，使用仓库 code-linter.json5 的官方推荐规则集。
"$DEVECOCLI" check lint entry/src/main/ets \
  --format json --output-path /tmp/openless-harmony-lint.json

# 兼容性扫描先获取真实版本字符串，不能猜参数。
"$DEVECOCLI" check compat versions --format json
# 仅在支持的平台执行；复制 versions 输出中的实际版本：
"$DEVECOCLI" check compat --source-version '<source>' --target-version '<target>'
```

**Linux 限制**：本机 CLI 明确返回 `compat only supports macOS and Windows`。因此本机 lint 成功不等于完成 API 23 compat 扫描；必须结合 `.d.ts` / 版本保护、真实 ArkTS 构建和 API 23 实机测试，必要时到 macOS / Windows 的 DevEco Studio 环境（设置 `DEVECO_CLI_STUDIO_PATH`）补跑 compat。不得把“不支持”记录为通过。

### 构建与签名测试包

先用仓库脚本准备 Rust / Rime / 原生工程 staging 并构建签名测试 HAP，避免在源码树塞入生成文件：

```sh
cd /opt/openless-spare
bash openless-all/harmony/scripts/build-harmony-app.sh

# 后续小步原生编译可用官方 CLI 检查已准备的 staging 工程。
# 源码改动后先重新运行上面的脚本同步 staging，不能验证旧副本。
export OPENLESS_RIME_PREFIX="${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/mobile-rime/harmony/install"
export HVIGOR_USER_HOME="${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/hvigor"
cd "${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/openless-project"
# 若曾以不同环境启动 daemon，先停止它，避免沿用缺失 Rime 变量的旧环境。
DEVECO_SDK_HOME="$DEVECO_CLI_CLT_PATH/sdk" \
  "$DEVECO_CLI_CLT_PATH/tool/node/bin/node" \
  "$DEVECO_CLI_CLT_PATH/hvigor/bin/hvigorw.js" --stop-daemon
"$DEVECOCLI" build --product default --modules entry@default --build-mode debug
```

CLI 原生编译不能替代 Rust / Rime 准备或测试签名流程；最终交付包以仓库脚本输出为准。本地 debug 签名不代表 AppGallery 发布签名。

**资源 ID / 颜色门禁**：新增颜色资源会使 restool 的数字 ID 重新分配；Hvigor 可能复用旧的 `$r` 内联 ID / protoBin。曾实机出现旧 `Palette.bg()` ID 指向翠绿强调色、`Palette.card()` 指向紫蓝强调色。仅复制源码或改颜色不能解决。原生入口每次 staging 清除 `entry/build`、`build`、`.hvigor`（不清 Cargo/Rime/oh_modules），并在签名前执行 `verify-harmony-resource-ids.py` 核对编译后的 Theme 与当前资源表。不得删除或跳过该门禁。颜色资源使用 **`#AARRGGBB`** 而非 CSS `#RRGGBBAA`；新增透明色须在 `harmony-color-integrity.test.mjs` 显式声明 RGB 和 alpha 语义。

### 提交前最终门禁

```sh
cd /opt/openless-spare
node --test openless-all/app/scripts/harmony-*.test.mjs
node openless-all/harmony/scripts/audit-harmony-ipc.mjs --check
git diff --check
bash openless-all/harmony/scripts/verify-harmony-hap.sh \
  "${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap"
```

- lint / build **error 必须清零**；warning 逐项判断，不盲目禁规则或为降计数重写安全 / 多端架构。官方推荐 lint 主要覆盖性能与跨设备建议，ArkTS 严格类型仍由真实编译门禁保证。
- 本次全量 lint 初跑为 0 errors / 104 warnings；修复词典范围内三处循环状态读取后为 **0 errors / 101 warnings**。其余包含组件拆分、颜色、导航与性能建议，不扩大为全站重构。官方 CLI build 也已在 staging 实际通过；初次缺少 Rime 环境、旧 daemon 沿用环境导致的失败已通过上述模板排除。
- 测试应覆盖删除取消 / 确认 / 错误 / 过期目标 / 防重复，编辑空值 / 大小写重复 / 超长 / 自身身份排除，以及 IME 安全与多端布局。不得仅更新正则断言来掩盖行为回归。
- 报告必须区分静态检查、编译、签名验证与实机验收；提交前检查工作区，不默认推送。
