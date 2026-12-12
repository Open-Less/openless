# 鸿蒙大模型配置页重写

## 设计与真实能力边界

直接对照 `docs/design/mobile-ui-wireframe.html` 的 `renderNav2DeveloperSettingsBody`、`devAddProvider`、`.nav2-dev-*` 和半屏提供商选择交互实现；未运行 AOCI。

- 处理管线卡片 → 语音识别 / 文字处理列表；移除卡片内重复标题与顶端添加工具栏，添加操作放在列表末行。多模态模式渲染实际 Omni 渠道，不能将 LLM 渠道冒充 Omni。
- 原生 ASR 是不可编辑 / 不可删除的本机选项；选择云端 ASR 同时关闭 `harmonySystemSpeechEnabled`，返回本机识别则保存该偏好。没有伪造本地下载引擎。
- LM Studio 独立“本地语言模型”区，与云端 LLM 列表分离；跨平台同步而来的不支持本地引擎不渲染成可用渠道，也不删除其元数据；提示手机 localhost 并非电脑。真实字段为 `ark.endpoint` / `ark.model_id` / 可选 `ark.api_key`，沿用渠道 ID 与系统 Asset 密钥库。
- 表单遵循提供商 → API Key / 原生 ASR 凭据 → 模型名称 → Base URL 的顺序，12vp 间距、全宽标签与输入框、46vp 输入高度、14vp 圆角、0.75vp 描边；使用共享主题颜色。名称、启停、模型发现、连接测试等真实管理能力置于连接表单之后。
- 原生 × / ✓ 对称表头；原生半屏提供商选择；列表内编辑 / 删除入口；删除使用独立破坏性确认与取消分组。取消不创建渠道、不写凭据；固定删除目标、防重复提交、失败保留、过期异步结果隔离。Core / vault 确认删除后才使用 `UIContext.animateTo` 更新稳定 ID 列表，并遵守减少动效。
- 实时禁用无效提交，保存与连接测试入口再次校验。云端 / 自定义端点的密钥策略遵循 provider descriptor；LM Studio 必须填写模型但密钥可选；模型发现允许已保存 LM Studio 的模型为空。火山 / 讯飞 / 腾讯原生 ASR 使用真实多凭据要求，不能错误地强制其填写可选模型 / 端点。
- 密钥仅查询存在性，不回显保存值；空白保留原密钥；修改连接字段后清除旧测试态。未添加未接通的流式输出开关。
- 简中、英文、日语覆盖表单、分组、说明、错误、操作、状态及服务商名称；用户自定义渠道名不作为产品文案翻译。

## 回归

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**220 passed / 0 failed**。
- `cargo test -p openless-harmony-host -p openless-core`（`openless-all/app`）：**2505 passed / 0 failed / 14 ignored**，54 个测试套件。新增 host 测试验证 LM Studio 无密钥配置、渠道元数据冷启动、Asset 重新注入、原生 ASR 路由偏好持久化及删除。
- 真实 ArkTS 控制器执行测试新增有效 / 无效 URL、云端密钥、自定义端点、LM Studio、ASR 凭据分支、模型发现、原生 ASR 切换、删除失败与取消、三语完整性；保留原有取消 / 防重复 / 过期回调 / 导航阻塞回归。
- `devecocli check lint entry/src/main/ets`：**0 errors / 132 warnings**。未禁规则；warning 为工程已有类型的性能 / 配色等建议。
- `node openless-all/harmony/scripts/audit-harmony-ipc.mjs --check` 与 `git diff --check` 通过。
- 新 Rust 测试文件单独 `rustfmt --check` 通过。工作区全量 `cargo fmt --all -- --check` 会报告其他既有 crate 的格式差异，未越界格式化。

## 红线与设备范围

- 保持调用环境的 `CARGO_TARGET_DIR`，未覆盖或清理 Cargo 缓存。
- 未修改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，未新增资源 ID，保留构建脚本签名前资源 ID 校验门禁。
- 100% 原生 ArkUI，无 WebView / ArkWeb；未使用 `AttributeModifier` 动画。新用到的 URL、密码框图标、UIContext 动画与 bindSheet 均不高于 API 23；最低兼容版本不变。
- 指定设备 `192.168.1.3:38563` 实际报告 API **26**，因此真机结果不能冒充 API 23 设备运行结果。Linux DevEco compat 扫描的平台限制仍在。

## 构建与真机交付记录

- `bash openless-all/harmony/scripts/build-harmony-app.sh`：真实 ArkTS / Rust / Rime 构建成功；保留完整 Cargo 缓存路径。
- 最终 staging 的整个 `entry/src/main/ets` 与提交源码逐文件一致（`diff -qr` 无差异）。
- 签名前门禁：`Harmony semantic color IDs verified: 53 references match restool`。
- `verify-harmony-hap.sh`：signature verified；本机测试签名 HAP（不是商店发布包）。
- 产物：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。
- SHA-256：`6d490a647c1fde1496b2022afda0d4166e1b44186f03d8e15e5fc0c628795f4e`。
- 使用 `/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/toolchains/hdc -t 192.168.1.3:38563 install -r <上述 HAP>`：**install bundle successfully**，未卸载 / 清除应用数据。
- 安装后 `aa start -a EntryAbility -b openless.hm.com`：**start ability successfully**；后续查询 PID **3957** 持续存在。进程级 hilog 显示 `secure credentials restored` / `core ready`，未检出运行时异常或 `Method not implemented`。
- 设备当时正被使用，未抢占其前台继续进行逐弹窗视觉操作，也未声称完成新页面的人工视觉验收。真机证据为覆盖安装、启动成功、进程存活与初始化日志；配置表单行为由真实控制器执行测试与 Rust 回归覆盖。

完整执行日志保存在 `/data-win/openless-cache/agent/scratch/models-rewrite/`，不随代码提交个人签名材料或设备界面内容。
