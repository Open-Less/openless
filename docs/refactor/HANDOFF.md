2026-12-22 12:39:46 +0800 (Asia/Taipei)

# OpenLess · Phase 3 接手入口

本文记录写入时的状态。工作树、分支、提交、PR、CI、Issue 和工具环境都可能变化。动手前先核对现场，以最新用户指示和当前分支为准。

**新会话直接复制 [PROMPT.txt](PROMPT.txt)。** 交接文件随分支保存，不依赖临时目录。

## 当前停点

Phase 0–2 的实现已收口，Phase 3 尚未开始。工作分支为 `refactor/openless-clean-architecture`，对应 [草稿 PR #1712](https://github.com/Open-Less/openless/pull/1712)，目标分支为 `beta`。阶段交接提交 [`f15c999e3`](https://github.com/Open-Less/openless/commit/f15c999e369c306f0bee85fecc11d7af16e6e934) 仅供追溯。保留其后的提交和未提交修改，不重置分支。

## 接手顺序

1. 用 `git worktree list` 找到已有工作树。核对 `git status --short --branch --ignore-submodules=none`、`git log -5 --oneline` 和 `git submodule status`。服务子模块已挂载，市场需要私仓权限。
2. 依次阅读 [GOAL.md](GOAL.md)、[PROGRESS.md](PROGRESS.md) 和 [TASK_POOL.md](TASK_POOL.md)。进度文档记录验收证据、环境缺口和复验命令。只在需要时查[架构地图](../architecture.md)与 [ADR](ADR/)。
3. 查看 [PR 最新检查](https://github.com/Open-Less/openless/pull/1712/checks)。核实未通过的检查是否仍影响当前版本，再决定处理顺序。
4. 收到恢复开发指令后，先跑 `cargo test --locked -p openless-core --lib provider_resolution`。从 [渠道解析入口](../../crates/core/src/provider_resolution.rs) 的 `resolve_session_provider` 追到 [Core 调用方](../../crates/core/src/api.rs) 和[渠道目录](../../crates/core/src/provider_rules.rs)，按任务池第一项核验行为并迁移调用方。

## 交接时的 CI 待核项

以下日志属于 `f15c999e3`。如新提交已解决问题，以最新检查为准。先核对这些失败与当前工作的关系，无需重跑全部验证。

| 检查日志 | 接手时的核对点 |
| --- | --- |
| [Shared Core Lints & Boundaries](https://github.com/Open-Less/openless/actions/runs/50972807898/job/157362272923) | [运行时检查脚本](../../scripts/check-core-runtime-seam.ps1) 把 `api/tests/hotkeys.rs` 和 `api/tests/terminal.rs` 的任务派发标为生产调用。两个模块均在 [api.rs](../../crates/core/src/api.rs) 的 `#[cfg(test)] mod tests` 内声明，先检查脚本对嵌套模块的识别。 |
| [Shared Core Tests](https://github.com/Open-Less/openless/actions/runs/50972807898/job/157362272827) | [文件系统契约测试](../../crates/core/tests/filesystem_port_contract.rs) 有两项报告宿主文件系统端口未安装。先验证单独执行与并行执行的初始化顺序。 |
| [Linux Host Contracts](https://github.com/Open-Less/openless/actions/runs/50972807898/job/157362272851) | [私有钱包往返测试](../../platforms/linux/host/src/credentials/sync_credentials_roundtrip.rs) 返回 `JournalUnavailable`。使用隔离钱包复现，避免访问个人凭据。 |
| [Linux Checks](https://github.com/Open-Less/openless/actions/runs/50972807898/job/157362272963) | 启动与焦点用例通过后，[桌面听写](../../platforms/linux/scripts/test-desktop-dictation.sh) 在云端退出，日志提示原输入目标变化或被撤销。此前本地虚拟机通过，差异仍需定位。 |

## 本机与交付边界

- 临时验证机和主要构建缓存已清理。首次编译需要重建产物，本机工具不随 Git 分发。新环境按[构建指南](../development/building.zh.md)准备。
- 四端实机覆盖仍有缺口。尤其要在同一台 iPhone 上对照 Beta 核验键盘手感、连续听写、恢复、内存与 PiP。历史验证结果见[阶段记录](PROGRESS.md)。
- 沿用同一草稿。后续推送按用户授权执行，不自行合并、发布或清理生产数据。Phase 3 完成后整理交接并暂停，Phase 4 另行启动。

## Suggested skills

下次需要交接时，通过 Skill 工具调用 `handoff`。交接后同步更新本目录的入口和提示词，避免依赖临时副本。
