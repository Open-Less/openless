# OpenLess 当前进度

**Phase 0 正在实施。** 先读 [目标](GOAL.md) 与 [未完成任务](TASK_POOL.md)。按 [依赖和状态边界](ADR/0001-boundaries.md) 核对迁移。已完成的批次从任务池移除，以本地提交保留历史。

## 当前工作

- 已从远端核对 Beta `2179aa270`，隔离分支 `refactor/openless-clean-architecture` 无分叉。云同步 `90edeacc2` 与市场 `26f48661d` 按提交挂载，各用本地 `refactor/openless-v2`。主仓构建无需读取私有市场源码。
- [Duo v2 规范](../design/ios-iphone-duo-design.md) 和展示稿已落位，旧提案及预览资源归档，展示稿与原件逐字节相同。
- 语言、品牌、词典预设、远程输入和契约已迁入 `shared/`。产品版本由根 `version.json` 提供。SQLite 与提供商夹具已脱离 Web 壳。先解除 Android 版本和打包、HarmonyOS 的 ArkWeb 资源生成与 Rust 工作区依赖，保护两端原生桥接、Rime 与笔画词典。完成安装工具和 CI 迁移后再删除废弃 Web 壳。随后统一 Rust 工作区。
- 交付前必须区分本地执行、交叉编译、真机验收和未验证。没有对外推送或生产环境操作。

## 已有证据与宿主缺口

- macOS ARM，Command Line Tools，Node 26。原 stable 安装缺标准库，已安装项目要求的 Rust 1.99.0，可用 `RUSTUP_TOOLCHAIN=1.99.0` 和 Homebrew rustup 执行。
- 基线 `./build version check` 通过，版本 2.0.5-Beta.2。Core 库 1,998 项通过、10 项忽略，Swift 共享包 40 项测试通过，音频转换 32 组通过，未开麦。iOS CoreHost 在 macOS 运行 24 项通过、1 项忽略。
- 迁移后 Core 契约 14 项通过，另测提供商夹具和 SQLite 恢复后重启。iOS 资源 5 项通过，隔离目录生成的图标与透明品牌图均与仓内文件逐字节一致。版本、影响图、缓存、远程输入队列和排版测试通过。
- Linux 包使用 Linux 专用依赖，直接按 macOS 目标检查会缺少 DBus 等实现，须在 Linux 环境验证。仍需完整 Xcode、iOS 模拟器与设备、Windows 和 Linux 宿主运行验证。不得用脚本检查或编译结果替代。
