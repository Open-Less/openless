# OpenLess · Phase 4 本地交接

更新于 2026-12-26。Phase 3 的实现、复审、集中验证及本地提交已收口。Phase 4 已获授权并在原工作树推进。新会话可复制[接手提示词](PROMPT.txt)。

## 现场

主仓为 [Open-Less/openless](https://github.com/Open-Less/openless)，沿用 `refactor/openless-clean-architecture` 和 [暂缓草稿 #1712](https://github.com/Open-Less/openless/pull/1712)，目标 `beta`。本机已有工作树 `~/.t3/worktrees/openless/refactor-openless-clean-bb024d460fee4ead`。`2179aa270` 是原始 Beta，`b64c7fb4a` 是本轮接手时的远端提交。两者均只用于追溯。

主仓记录了两个尚未推送的服务版本。`services/cloud-sync` 为 `a673e35`，`services/marketplace` 为 `4826187`，两者分支均为 `refactor/openless-v2`。不得把本地分支切回远端基线。新机器仅克隆远端无法还原这批改动。获得明确推送授权后，应先保证两个服务提交在对应远端可获取，再更新包含这两个指针的主仓分支。

## 恢复顺序

1. 执行 `git worktree list`，在已有隔离工作树核对 `git status --short --branch --ignore-submodules=none`、`git log -5 --oneline` 和 `git submodule status`。保留未提交改动，并检查两个服务的实际 HEAD 和工作树状态。
2. 依次读[目标](GOAL.md)、[进度和证据](PROGRESS.md)、[任务池](TASK_POOL.md)。[架构地图](../architecture.md)、[同步决策](ADR/0011-sync-v2.md)及[连续输入决策](ADR/0012-input-lifecycle.md)用于定位实际调用方。旧审计仅供追溯。
3. 对照 [PR 检查](https://github.com/Open-Less/openless/pull/1712/checks)的受测提交和本地 HEAD，分别记录结果。重建缓存需要时间。按本次授权和改动范围选择复验，不重复全仓审计。
4. Phase 4 的工程收敛、Grok Build 云端编译、原始安装包交付和独立验包已获授权。保持本地提交和暂缓草稿，不推送、合并、打开自动合并或发布。开发期间不操作生产环境，尤其不得清理 V1 云端数据。

## 复验入口

- 核心库用 `cargo test --locked -p openless-domain -p openless-application -p openless-core -p openless-adapters-storage --lib --no-fail-fast -- --test-threads=4`。Core 集成用 `cargo test --locked -p openless-core --test '*' --no-fail-fast -- --test-threads=1`。
- 在 Mac 上用 `cargo test --locked -p openless-desktop -p openless-ui -p openless-macos -p openless-windows -p openless-ios-host -p openless-desktop-host -p openless-capsule -p openless-ask-host -p openless-host-profiles -p openless-android-host -p openless-harmony-host --lib --bins --tests --no-fail-fast -- --test-threads=1`。跨平台逻辑的宿主测试不代表目标系统实际运行。
- 协议和客户端用 `cargo test --locked -p openless-sync-protocol -p openless-sync-client`。真实本地服务联调见[客户端接入](../../services/cloud-sync/docs/client-integration.md)和[固定向量](../../crates/sync-protocol/interop/README.md)。
- Windows 原生失败用 `cargo test --locked -p openless-desktop --bin openless -- --test-threads=1` 复跑。iOS 共享逻辑用 `swift test --package-path apps/ios/Packages/OpenLessShared`，测试包构建与真机运行分别记录。
- Linux 使用带有隔离 Secret Service 的环境。按 [CI](../../.github/workflows/ci.yml) 安装依赖后执行 `cargo test --locked -p openless-linux-host --lib private_wallet_roundtrip -- --ignored --nocapture`。`restore_omni_channels_without_an_active_item_roundtrips_after_reload` 是常规用例，去掉 `--ignored` 才能运行。构建 `openless-linux-desktop` 后将生成的 `openless` 可执行文件路径传给[桌面听写脚本](../../platforms/linux/scripts/test-desktop-dictation.sh)。
- 工程门禁用 `./build check contracts` 和 `./build check arch`。四端环境和验收见[构建指南](../development/building.zh.md)及[任务池](TASK_POOL.md)。
