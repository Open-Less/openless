# OpenLess 工程规范

本文件是仓库唯一常驻规则。开始任何工作前，先读本文件、`SPEC.md` 以及本次分配的唯一本地票据 `issues/<NN>-*.md`。

## 软件架构（三层 + 依赖倒置）

业务逻辑统一放在 Rust 唯一核心，全平台（桌面与未来 iOS / Harmony / Android）共用同一核心，绝不维护多套核心。严格遵循**依赖倒置原则（DIP）**：高层模块不依赖低层模块，两者共同依赖抽象；抽象不依赖细节，细节依赖抽象。

```
adapters/* & apps/*  ──(实现抽象 / 调用门面)──▶  application  ──(编排用例)──▶  domain/*
   (细节：UI/OS/DB/网络)                           (组装与门面)                (纯业务与抽象端口)
```

1. **领域层（`crates/domain/*`）**：定义核心业务概念、状态机、纯规则与对外抽象端口（Port / Seam）。零 UI 框架、零数据库、零网络、零操作系统依赖。
2. **应用层（`crates/application`）**：按业务用例组装领域模块与抽象端口，向所有端暴露唯一的最高业务门面（Facade：极简命令、快照与事件流）。只依赖领域层与抽象端口，不依赖具体适配实现。
3. **适配层（`crates/adapters/*`）**：实现领域层定义的抽象端口。**各平台专属代码、打包配置与平台资源必须严格放在各自平台对应的目录中**，绝不跨平台混放或污染共享核心。桌面 UI 保持现有视觉与交互 1:1 一致，内部彻底组件化、API 化、零业务逻辑；第三方 UI/IME 库仅允许封装在 `desktop-ui-kit` 内部。
4. **组合根（`apps/desktop` 等各端入口）**：极薄可执行装配入口，仅负责将对应平台的适配器注入应用层并启动宿主。

## 目标目录结构

目录设计目标：**好维护、找得到、读得少、不牵连**。按业务职责垂直切片，各平台专属实现各自归位，用独立 crate 由编译器物理阻断循环依赖（SCC = 0），可按需新增 crate 不设白名单。

```text
Cargo.toml                    # 唯一依赖真相源：[workspace.dependencies] 与 [patch.crates-io]
AGENTS.md                     # 本文件（唯一规则入口）
SPEC.md                       # 总纲需求规范
issues/                       # 本地独立票据清单（每票一文件）
crates/
  domain/                     # 纯领域模型、业务规则与抽象端口（按业务域拆独立 crate）
    <feature>/
  application/                # 用例组装与唯一对外最高门面（Facade）
  adapters/                   # 所有具体实现（细节依赖抽象）
    storage/                  # 新本地存储与老用户正式版数据无损自动迁移
    credentials/              # 系统钥匙串安全适配
    providers/                # 云端供应商传输与本地 ASR 适配
    sync/                     # 审计复用的 E2EE 云同步引擎与解耦适配
    marketplace/              # 风格包市场线上协议适配
    desktop-ui-kit/           # 桌面统一组件库（第三方 UI/IME 仅此封装）
    desktop-views/            # 1:1 桌面页面与悬浮胶囊（纯 API 化、零业务）
    os-macos/                 # macOS 专属系统适配、Bundle/权限/自启规范实现
    os-windows/               # Windows 专属系统适配、DPI/注册表/打包规范实现
    os-linux/                 # Linux 专属系统适配、XDG/输入法规范实现
apps/
  desktop/                    # 极薄桌面组合根入口与按平台分区的打包清单（macos/windows/linux）
platforms/                    # 二期移动端薄壳归位目录（ios/android/harmony，共用唯一 Rust 核心）
shared/                       # 跨平台静态运行资产（图标、语言包、Prompt 等，源码稳固后按需迁入）
```

## 各平台官方规范与标准基准（强制遵守）

每个平台必须严格遵循**官方开发文档、人机界面指南（HIG）与系统目录/生命周期标准**，并通过对应平台标准测试验证，绝不用野路子写法敷衍：

- **macOS（Apple HIG & macOS 官方规范）**：
  - **窗口与视觉**：左上角红绿灯按钮尺寸、边距、标题栏高度、安全区与原生磨砂行为严格符合 Apple HIG；
  - **系统目录**：缓存放 `~/Library/Caches/<BundleID>/`，应用数据放 `~/Library/Application Support/<BundleID>/`，日志放 `~/Library/Logs/<BundleID>/`，偏好遵循 macOS 标准；
  - **应用身份与后台/自启**：必须以规范 `.app` Bundle（完整 `Info.plist`、`.icns` 图标、`CFBundleIdentifier` 与签名身份）运行；开机自启必须采用官方 `SMAppService.mainApp`，**严禁**使用第三方库写入指向裸可执行文件的 `~/Library/LaunchAgents/*.plist`（否则系统设置“登录项与扩展”会出现无图标黑框 `exec`、`openless` 及 🔍 放大镜异常）。
- **Windows（Microsoft 官方规范）**：
  - 严格遵循标准用户目录（`%LOCALAPPDATA%` / `%APPDATA%`）、DPI 感知与多屏缩放、正规应用图标元数据及官方启动注册方式。
- **Linux（freedesktop / XDG 规范）**：
  - 严格遵循 XDG Base Directory（`XDG_CONFIG_HOME` / `XDG_DATA_HOME` / `XDG_CACHE_HOME`）、XDG Autostart `.desktop` 规范与标准桌面入口图标规范。
- **二期移动端（iOS / Harmony / Android）**：同样各自遵守 Apple iOS HIG、HarmonyOS 与 Android 官方目录、权限、扩展与签名标准。

## 模块设计原则（Deep Modules）

- **深模块（简单的接口、深度的功能）**：每个模块对外只暴露极简、稳定的接口（方法少、参数简、隐藏复杂度），将状态不变式与复杂细节收拢在内部。通过“删除测试”淘汰纯透传的浅模块。
- **接缝与注入（Seams & Adapters）**：依赖一律通过接缝注入，不在模块内部硬创建具体依赖；尽量返回纯结果而非暗改外部状态。只在存在真实变化点（至少两个适配实现，或外部 IO 隔离）时建立接缝。
- **依赖极简透明**：由内向外延迟引入外部依赖；全部版本与内部 crate 路径集中声明在根 `Cargo.toml` 的 `[workspace.dependencies]`，成员 crate 一律写 `{ workspace = true }`。复用成熟安全与基础库，不自研加密/TLS、SQLite 或中文 IME 引擎。

## 目标驱动 TDD 与正式版兼容性

- **接口即测试面**：测试优先打在最高接缝（应用层门面或模块抽象接缝），注入内存 Fake 端口验证外部可观察行为，并覆盖各平台官方标准契约测试。
- **先红后绿**：先按票据验收标准写黑盒测试并确认失败（红灯），再写实现代码直到全部通过（绿灯），最后整理结构保持绿灯。
- **纯行为断言**：每条测试对应一条真实需求；不写源码字符串比对、文件路径断言或恒真废话测试。测试使用隔离临时目录与合成数据，不触碰本机真实配置。
- **正式版本兼容性**：必须保证对既有正式版本用户的数据、配置、钥匙串密钥与线上风格包市场协议平滑兼容（既提前设计自动迁移，也在收官阶段做专项兼容核验）。

## 上下文围栏与参考源码铁律

- **旧源码只是需求参考书，绝不照抄**：遇到问题时，旧源码只用来确认“这里需要实现什么产品功能”；具体实现方式必须按**本规范、各平台官方标准与标准测试**重新设计编写，绝不照抄旧源码的坏实现或野路子。
- **只读白名单**：每轮会话只读 `AGENTS.md`、`SPEC.md`、本次指定的唯一票据文件 `issues/<NN>-*.md`、前置已交付公开接口，以及本票白名单注明的外部只读参考范围（参考纯源码分支通过 `git ls-tree` / `git show refactor/l0-clean-slate:<path>` 只读查阅，**严禁 `git checkout` 切离 `main`**）；不翻阅其他票据、云端旧 README、历史 Issue 或无关旧代码。
- **本机资源与节奏**：分块并行开发期间只做静态检查、原型实验与定向测试（Cargo 限并发如 `--jobs 4`），合并同类断言，不逐票全量打包；全部源码与 TDD 通过后再统一建设云端新 CI 并一次性跑通全绿，最终在同一份构建产物上集中验收。
- **越界先请示**：遇到未授权的交互变更、协议变更或重大架构取舍，立即停下用“一次一问 + 2~4 互斥选项 + 推荐项及一句理由”请示，不擅自 push 或修改远端。
