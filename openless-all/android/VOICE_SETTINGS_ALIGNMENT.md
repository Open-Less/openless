# Android 语音设置 P13 校对记录

## 校对依据与范围

- 权威原型：`docs/design/mobile-ui-wireframe.html`，`renderNav2VoiceSettingsBody`（P13）、`group-list` / `plain-sep`、`lt-check-badge`、`nav2-model-btn`。
- 对照 `/opt/openless-spare/openless-all/harmony/entry/src/main/ets/pages/SettingsPage.ets`、`ModelsPage.ets`：当前源码仍以模型与服务配置、独立系统语音试用为主，并非完整 P13 语音页，不能覆盖原型。
- 不改已验收 Overview / History / Translation 的布局。共享组件的新样式均显式 opt-in，其他调用保留默认行为。

## 逐项发现与修复

| 项目 | 原问题 | 本次处理 |
| --- | --- | --- |
| L1 第一项输入设置 | 名称为“语音与大模型”，副标题只是管线与渠道术语 | 改为“语音设置”，副标题“识别引擎、模型与采集权限”；分组为“输入与语音”，保持首个输入类设置及原返回链 |
| L2 顶栏 | 页面同时存在 34sp 大标题与折叠顶栏；顶部时导航标题透明 | P13 使用固定 17sp 居中标题、玻璃返回键，不再重复大标题；滚动前后均可见；标题提供无障碍 heading |
| 页面信息架构 | 直接展示 ASR/LLM/Omni 渠道管理，无 P13 四组 | 首屏依次“语音识别引擎 → 模型与资源 → 采集与权限 → 音频处理”；真实 Android 管线及提供商管理保留在其后 |
| 分组与行 | L2 套用 L1 彩色前导图标与 56dp 分割线缩进 | L2 使用 plain opt-in：24dp 卡片圆角、裁切共享卡片、行水平 16dp/垂直 12dp、分割线左 16dp/右 0、0.5dp（至少 1px）；组间距 24dp，组标题 13sp |
| 文字层级 | 通用行的字号/右侧值不适合 L2 | plain 行标题 16sp medium、副标题 13sp、右侧状态 14sp，选择勾 18sp；大字体/窄屏自动纵向排布，不限制系统字体缩放 |
| 引擎选择 | 无引擎卡片及明确选中态 | 本地语音 / 自定义语音 API 两项原位选择；当前选择依真实模型及渠道读取确认；RadioButton 无障碍语义，不伪造 Apple 语音 |
| 模型状态 | 只有独立管理入口，没有当前资源状态 | 读取真实目录与 activeModel，展示待下载、已下载未启用、已就绪、文件缺失、下载中、下载失败、读取失败等状态 |
| 检查模型 | 缺少行内检查动作 | 加入浅蓝 34dp 视觉胶囊、13.5sp 文案、48dp 触摸区域；取消系统默认阴影；检查中禁用，读取结果用轻提示反馈；只刷新宿主状态，不假称进行了文件哈希完整性校验 |
| 模型弹层 | 缺少语音页内的模型选择 | 仅列出已安装模型，右侧独立勾选，选择后实际调用 activate_native_model，再读回确认；无模型时给出管理/下载入口；不自动下载、不删除模型 |
| 提供商弹层 | 缺少语音页内的首选提供商选择 | 展示真实名称、类型、停用状态；启用项使用 reorder_channels，将一个已知 ID 置首，保留其余渠道；同一首选不重复写，停用项不偷偷启用；提供添加/取消入口 |
| 弹层长文案 | 默认选择弹层按条数×52dp 估算高度，真机长模型名被裁切，勾号挤在文字前 | 新增 SETTINGS_PICKER opt-in：真实测量可换行选项，上限屏幕 1/3；16sp 标签与独立右侧 18dp 勾；17sp 标题、圆角无阴影动作，取消不写入 |
| 采集方式 | 缺少原型入口与说明 | 蓝色“按需开启”下拉入口、选中菜单；明确 Android 仅点击录音后采集，不展示可用的保活/常驻监听假选项 |
| 麦克风权限 | 语音页没有权限状态及返回刷新 | 缺权限时显示授权提示卡；真实 OS 状态使用绿/红文字；只在用户点击时打开本应用系统设置，返回时刷新原行；进入页面不弹权限、不采集声音 |
| 音频处理 | 缺少原型“语音增强”入口 | 补齐入口、音频处理说明及当前宿主限制提示；不绘制会假装保存成功的 DSP 开关 |
| 生命周期及反馈 | 选择弹层需纳入导航/页面寿命管理 | 页面 hasModal 纳入主导航门控；离页关闭弹层和请求 scope，迟到回调不写 UI、不跳页；保存不确定只读回，不自动重放写请求；管线未知/多模态时阻止冒充传统引擎切换 |

> 后续修复：采集方式选项已移除；DSP 已接入 Core 持久化与真实 PCM 处理，不再禁用。本文以下限制与测试数字是历史轮次记录，当前状态见 [SETTINGS_POLISH.md](SETTINGS_POLISH.md)。

## 真实 Android 能力边界

- P13 的 Apple 系统语音不属于 Android；本机识别由真实 Sherpa 模型提供，设备已有 Zipformer 时不得硬编码成 SenseVoice。
- Android 当前仅开放按需录音，没有可配置的键盘保活/常驻监听。
- 当前宿主的设置白名单不提供 DSP 配置。本次不新增或伪造 RNNoise、AGC、去混响、10 段 EQ 的可写开关；原有真实开关继续使用 NativeSwitch，不回退系统 Switch 样式。
- 不因检查模型而启动下载、语音服务或录音。不改变麦克风、权限、用户模型、供应商密钥或设备现有管线来拍摄验收截图。

## 验证与产物

- Robolectric/JVM：`:app:testDebugUnitTest`，**627 tests / 0 failures / 0 errors / 0 skipped**。
- 新增 15 个专项测试：四组顺序/卡片与分割线、入口及固定标题、模型状态、模型选择与回执丢失、空模型、提供商首选/停用/取消、权限返回刷新、采集/DSP 能力限制、模型读取失败与重试、多模态门控、旧宿主、离页迟到回调、中文/深色/大字体、原生字体引擎下的长模型名测量。
- 原有管线 CAS、未知模式保护、渠道编辑/凭据隔离、本地模型下载管理及 Overview / History / Translation 测试仍全绿。
- `:app:assembleDebug` 成功。复用此前验收的 ARM64 native staging（Rust/本地运行库未改）；完整 native payload 校验不放宽，readyForDistribution 仍为 false。
- 最终 APK：`/data-win/openless-cache/agent/scratch/OpenLess-android-voice-settings-arm64-debug.apk`，86,877,576 bytes。
- SHA-256：`a560bdcf4d72087e1e35091f4baf9de99c2f36a8705b03040c0c1c7192a6bdd8`。
- 检查通过：APK ZIP 完整性、仅含 arm64-v8a、Debug 签名、16KiB zipalign。
- 使用缓存验收用 Debug 密钥；签名证书 SHA-256 `25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与真机原安装一致。未卸载、未清数据。
- 真机已成功覆盖安装前一 626 测试版本，并检查 L1、L2 与模型弹层截图。截图复核发现的胶囊按钮/长模型名问题已纳入上述最终包及回归测试。
- **最终 627 测试版本覆盖安装受阻**：最后执行 `adb -s 192.168.1.24:5555 install -r ...` 时设备 offline，随后 `adb connect 192.168.1.24:5555` 返回 No route to host。不能将此前安装成功当作最终包安装成功；需设备恢复同网/无线调试后再覆盖安装。
- 外部验收记录：`/data-win/openless-cache/agent/scratch/android-voice-settings-evidence/`；构建日志 `android-voice-final-build.log`，测试 XML/HTML 在 `android-voice-settings-build/app/`。

该产物仅供本地 Debug 真机 UI 验收，不作为生产发布或后台能力完整性声明。
