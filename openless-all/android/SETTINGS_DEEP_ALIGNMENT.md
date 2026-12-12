# Android 设置深层交互核查（HTML 为唯一交互结构依据）

> 历史轮次记录。后续真机反馈已覆盖这里的采集方式、L1 键盘/打字重复入口、DSP 禁用、纯底色和语言循环等限制；当前实现与验证见 [SETTINGS_POLISH.md](SETTINGS_POLISH.md)。

权威原型：`docs/design/mobile-ui-wireframe.html`，重点是运行中的 Nav2 renderer **和事件绑定**，不是仅看静态画板。核查中同时读取 CSS、renderers、click handlers；HTML 中的模拟账号、条目数、同步成功与系统权限不能当作真实 Android 后端结果。

## 完整交互清单

| 原型入口／节点 | HTML 证据（函数／事件） | 容器、下一步与返回 | Android 实现／平台限制 |
| --- | --- | --- | --- |
| L1 设置 | `renderNav2SettingsRootBody` / `renderNav2SearchableBody` | 账号卡；输入与语音、通用、帮助与关于；页内搜索 | `NativeSettingsHomeView`：单独列出所有原型设置页，不再把键盘/打字、帮助/版本/许可合并进笼统入口 |
| L2 语音设置 | `renderNav2VoiceSettingsBody` | 引擎勾选、模型检查、采集方式、权限、语音增强 | `NativeSpeechSettingsView` 的 voice 模式；模型读取与选择沿用真实宿主接口；Android 不列 Apple 语音 |
| 自定义 API → 开发者模式 | `data-nav2-push="developer"` | push，返回语音设置，不是提供商选择底表 | 路由 `CHANNELS → DEVELOPER → CHANNELS` |
| 模型检查 | `data-nav2-check-model` | 页内状态与按钮更新，无额外确认表单 | 真实读取模型状态，不冒称完成文件完整性校验；Android 多模型下载管理保留为平台扩展 |
| 采集方式 | `data-nav2-toggle-capture-menu`，事件约 16658 行 | **锚定浮动菜单**：按需开启/说话时启动采集；键盘保活/键盘展开时待命；常驻监听/持续就绪零延迟；选中勾；点击外部/返回关闭 | `NativeSettingsMenu`，不再底部单选器；后两种 Android 未支持，禁用而非虚假切换 |
| 麦克风权限 | `data-nav2-grant-mic` | 显式授权入口；返回刷新 | 真实 Android 应用权限页，不模拟授予权限，不自动录音 |
| L3 语音增强 | `renderAudioEnhancementScreen` | **独立 push 页面**；语音增强、背景降噪、音量均衡、去混响、恢复默认；返回语音设置 | `AUDIO_ENHANCEMENT` 页替代“知道了”弹窗；宿主没有可写音频处理接口，控件禁用/说明，不伪造保存。HTML 的音量均衡/去混响是静态值，本来就没有 picker |
| L2 键盘设置 | `renderNav2KeyboardSettingsBody` | 页内键盘预览；按钮位置二段；高度90–120步5、重置；震动关/轻/中/强；声音开关及展开音量；**没有 L3 弹窗** | `KEYBOARD` 页；高度和震动接真实 IME preferences；声音/语音按钮位置宿主不支持，禁用。预览为原生近似，非 HTML 的真实键帽几何复刻 |
| L2 打字设置 | `renderNav2TypingSettingsBody` | 页内全拼/英文、自动学习；同步本机云端（页内进度）；个人词典跳转 | `TYPING` 页；默认布局接 `latin_input_mode`；自动学习策略和云写入未开放，不模拟成功；词典跳到真实词典 Dock 页 |
| L2 添加键盘 | `renderKeyboardInstallScreen` | 步骤卡、底部系统设置；原型 `sysKbSettings` 底表模拟系统；完成回原页 | Android 使用真实输入法系统页，无 iOS “允许完全访问”权限，不能伪造。Android 权限/悬浮球/Shizuku 作为明确的平台扩展保留 |
| L2 外观与语言 | `renderNav2AppearanceSettingsBody` | 三段主题、5强调色、两段底布；语言点击循环；**没有主题 Bottom Sheet、语言选择弹窗** | `NativeAppearanceSettingsView` 页内控件，主题 CAS；强调色/底布本机配置；中文/英文持久化并重建 Activity。Android 无日语翻译，不假装有日语 |
| L2 开发者模式 | `renderNav2DeveloperSettingsBody` | 传统/多模态二段、自动润色；传统识别组/多模态说明互斥，文字处理常驻 | `DEVELOPER`，从语音页移出开发者表单列表；真实管线 CAS，自动润色独立写入未开放 |
| 提供商列表选中 | `data-nav2-dev-pick-asr/llm` | 行点击选中，尾部勾选；不应点击整行进入表单 | 行与编辑图标分离；启用+首选通过真实渠道接口，失败后只读取核对不重发 |
| 提供商编辑/添加 | `data-nav2-dev-edit-*` / `data-nav2-open-dev-add` → `devAddProvider` | **高 Bottom Sheet**（min-height62%）；抓手、左×、中17标题、右✓；不是 push 整页 | `NativeChannelEditorView` 嵌入 `SETTINGS_FORM(tall=true)`，提交成功才关闭；关闭清理密钥草稿，不写入 saved state |
| 提供商选择（表单内 L4） | `data-nav2-dev-open-picker`，事件约 15890 行 | **半屏锚定菜单**，宽屏幕-28，高46–56%，提供商+默认模型+地址、当前勾；关闭只回表单 | `NativeSettingsMenu(halfScreen=true)`；新建切换带入真实默认模型/地址；现有渠道类型后端不能修改，禁用而非偷偷保存到旧类型 |
| 提供商字段 | `renderNav2BottomSheet` 的 `devAddProvider` | 提供商；API Key+显示/隐藏+本机保存说明；模型名称；Base URL；流式开关和延迟说明；校验错误行 | 依此层级排序，无新增显示名称卡、底部保存/测试按钮或“模型预设”弹窗；保留厂商所需额外凭据。流式配置未开放，禁用。安全协议验证不降级为原型的宽松 HTTP 校验 |
| 提供商删除 | `data-nav2-dev-del-asr/llm` | 原型直接删行，内置不可删；LLM最后一个不可删；**没有确认底表** | 直接调用真实删除，返回重新读取；保留内置及最后一个 LLM 保护 |
| 翻译模型 → 开发者模式 | `renderNav2SearchableBody("translation")` 的 `data-nav2-push="developer"` | 返回链必须回翻译而不是设置根 | 改为 `TRANSLATION → DEVELOPER → TRANSLATION` |
| L2 账号 | `renderAccountScreen` | 头像hero、GitHub登录/设备码/复制/授权网页/取消、E2EE状态；刷新 | 保留真实 GitHub device-flow 与轮询间隔、取消；不使用原型 appergb/WDJB 等样例作为真实状态 |
| 同步密码 setup | `accountSyncPass(mode=setup)` | Bottom Sheet：新同步密码至少6位、确认；×/✓ | 同形表单，密码不持久化；Android 宿主未暴露 create/consent 写入流程，✓禁用并说明 |
| 同步密码 unlock | `accountSyncPass(mode=unlock)` | Bottom Sheet：仅同步密码；×/✓ | 同形表单；宿主未暴露 unlock，✓禁用 |
| 同步密码 change | `accountSyncPass(mode=change)` | Bottom Sheet：当前、新、确认三字段；×/✓ | 同形表单；宿主未暴露 change，✓禁用 |
| 同步服务器 | `accountSyncServer` | Bottom Sheet：服务器地址；×/✓，返回账号 | 改为 `SETTINGS_FORM`；真实 HTTPS 检查。自建服务器 token 是 Android 现有协议必需，显式标注平台字段，不删除安全要求 |
| 恢复/冲突合并 | `accountSyncRestore` | Bottom Sheet：云词典数、风格数、冲突状态；底部合并按钮；仅× | 对齐容器与层级；宿主未暴露 preview/apply，不伪造条目数量/0冲突，合并禁用 |
| 自动同步/立即同步/锁定 | `toggleCloudSync/syncNow/lockCloudSync` | 原型页内状态动作；仅首次开启/解锁才开密码底表 | 使用实际状态呈现；宿主缺少写入/锁定接口，不模拟操作成功 |
| 删除远端备份 | `data-dialog="sync.deleteRemote"` | **独立两组 destructive Action Sheet**：标题、说明、红删除按钮；分离取消；保留本地数据 | `.asActionSheet()`；宿主未暴露删除接口，确认禁用 |
| 退出账户 | `data-dialog="account.signOut"` | 同样 destructive Action Sheet，明确停止同步说明；取消不写入 | `.asActionSheet()`，确认才调用真实 sign_out |
| L2 帮助 | `renderHelpScreen` | 三张内容卡：开启键盘、风格与翻译、历史与词典；没有外链事件 | `HELP` 应用内页，不再强行浏览器 |
| L2 版本说明 | `renderReleaseNotesScreen` | 应用版本分组、三个功能行；没有外链事件 | `RELEASE_NOTES` 应用内页，版本用真实 BuildConfig 而非原型0.1.0 |
| L2 隐私 | `renderPrivacyScreen` | 三条承诺；没有保留天数/录音调试表单或 L3 | `PRIVACY` 应用内页；不再把自创保留期限编辑器塞进原型隐私页 |
| L2 开源许可 | `renderLicenseScreen` | 鸣谢2项、组件11项；虽然画chevron但 **无事件绑定** | `LICENSE` 应用内列表，不凭箭头创造第三方详情/浏览器跳转 |
| 关于/高级 | L1 `aboutRows` | “帮助与关于”是分组不是一个总关于页；“开发者模式”不是诊断摘要页 | 根入口按原型拆开；旧 ABOUT / DIAGNOSTICS 仅兼容既有 Android 路由，非原型新增节点 |

## 通用容器规则

- 设置表单专用 `SETTINGS_FORM`：底部贴边、左右0外边距、顶角28、底角0；浅色`#f4f7fc`、深色`#1c2029`；内边18、顶16、底34；遮罩浅28%/深44%；抓手、17号标题、44圆形×/✓。表单可滚动、IME resize；关闭与系统返回丢弃草稿。
- 菜单与表单层独立；菜单取消不销毁下方表单。菜单位置按可见视口钳制，键盘可见时不越界。
- destructive 操作继续使用分离取消组的 Action Sheet，不套通用“确定/取消”居中 Dialog。
- 所有设置 L2/L3 使用常驻小标题与返回按钮，而非空白小标题+重复大标题。
- Android 真实安全边界优先于 HTML 模拟：密钥不回显、不进入 saved-state；HTTPS/本机端点策略；CAS revision；已发出的不确定写入不自动重放；系统授权不能由应用伪造。

## 尚未达到像素级/功能级1:1的边界（必须在验收时披露）

本轮主要修正路由与容器，**不宣称所有像素或所有原型模拟操作已完整实现**：键盘预览图标/几何、天空渐变（目前为对应底色）、账号页面部分布局/刷新按钮位置、原型超椭圆/玻璃材质仍需截图逐项验收；系统资源和真实厂商列表不同于 iOS 原型。音频处理、声音/按钮位置、自动学习、自动润色、流式配置以及加密同步写入/恢复/密钥操作没有 Android 宿主接口，本轮未扩大 Rust 权限面或伪造成功。

## 验证

- `testDebugUnitTest` 全量执行：**82 suites / 638 tests / 0 failures / 0 errors / 0 skipped**。既有的错误弹窗/外链预期已按 HTML 改写，保留 CAS、密钥隔离、取消无写入、不确定写入不重放等断言；新增深层交互与三种同步密码表单覆盖。
- `assembleDebug` 成功，使用 `openlessAbis=arm64-v8a`、既有原生 stage 和显式 `I_ACCEPT_INCOMPLETE_NATIVE_DEBUG`；未修改 Rust，也未绕过原生载荷检查。**这是 local-debug-acceptance 包，readyForDistribution 仍为 false，不是生产发布包。**
- 最终 APK：`/data-win/openless-cache/agent/scratch/OpenLess-android-settings-deep-arm64-debug.apk`；仅含 ARM64 原生库，无 HTML/JS Web 载荷。
- SHA-256：`ad0c457d03b8e0d820185d2d6bc9549342ea076d6c91c9503a9ddc28af4ced1c`。
- 首次覆盖安装提示签名不匹配；核对共享缓存调试证书与已安装 APK 证书相同后，使用 `/data-win/openless-cache/android-user/debug.keystore` 重新调试签名，证书 SHA-256 为 `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`。未使用生产签名，未卸载或清空用户数据。
- `adb -s 192.168.1.24:5555 install -r <上述APK>` 最终返回 **Success**。已安装版本 `2.0.4-Beta.1-local-debug-acceptance` / code152。
- 真机 LYA-AL00 已联网，但处于安全锁屏；启动请求已发出，**未完成解锁后的逐屏视觉验收**，不以锁屏截图冒充应用验收证据。
- 完整构建日志：scratch 下 `android-settings-deep-final-build.log`；最终源码增量复核及全量测试日志：`android-settings-deep-incremental-verification.log`。
- 按用户授权豁免全库 AOCI 读取；本任务直接核查 HTML、Android 源码、测试，不声称建立了完整全库认知。收尾 AOCI 增量维护被既有的大范围 missing/orphan/stale 索引漂移阻塞，未返回可写候选；没有擅自删除无关索引或改变治理范围。
