# OpenLess · Phase 4 本地交接

更新于 2026-12-26。Phase 3 在 `3b7bacf69` 收口。Phase 4 以 `9eb10686c3` 为四端云构建输入。复验前先读[分平台结果](PROGRESS.md#grok-build-云端验证)和[剩余条件](TASK_POOL.md)。新会话可复制[接手提示词](PROMPT.txt)。

## 现场

主仓为 [Open-Less/openless](https://github.com/Open-Less/openless)，沿用 `refactor/openless-clean-architecture` 和 [暂缓草稿 #1712](https://github.com/Open-Less/openless/pull/1712)，目标 `beta`。本机已有工作树 `~/.t3/worktrees/openless/refactor-openless-clean-bb024d460fee4ead`。`2179aa270` 是原始 Beta，`b64c7fb4a` 是本轮接手时的远端提交。两者均只用于追溯。

主仓记录了两个尚未推送的服务版本。`services/cloud-sync` 为 `a673e35`，`services/marketplace` 为 `4826187`，两者分支均为 `refactor/openless-v2`。不得把本地分支切回远端基线。新机器仅克隆远端无法还原这批改动。获得明确推送授权后，应先保证两个服务提交在对应远端可获取，再更新包含这两个指针的主仓分支。

## 构建输入和交付文件

- 主仓构建提交为 `9eb10686c3f602387864b14294dc56e715b51a9a`。送至 Grok Build 的归档 SHA-256 为 `2419f7e0259d46595f8b1886e84417ea60e0d4dc93facef445beeb0858c08288`。归档中的 `SOURCE.json` 记录三仓提交、树和 `openless/` 下 2,763 个文件的摘要。最新测试及交接文字以工作树的实际 HEAD 为准。
- 在交付目录核对 `SHA256SUMS`。按 `Verification/` 中的记录区分构建机、验包机和本地检查。旧批次的测试记录单列在 `Previous/`。首次验包时检查的是原始安装包，禁止用本地重编的文件替代。
- 保留本机 Git 历史时继续使用现有工作树。如需在其他环境还原未推送的提交，`Source/` 中的三个增量 Git bundle 分别以主仓 `b64c7fb4a`、同步服务 `90edeac`、市场 `071630f` 为前置提交。分别在对应仓库执行 `git bundle verify`，核对当前分支和未提交改动后再使用。单独查看构建源码可直接解开完整归档。

## 恢复顺序

1. 执行 `git worktree list`，在已有隔离工作树核对 `git status --short --branch --ignore-submodules=none`、`git log -5 --oneline` 和 `git submodule status`。保留未提交改动，并检查两个服务的实际 HEAD 和工作树状态。
2. 依次读[目标](GOAL.md)、[进度和证据](PROGRESS.md)、[任务池](TASK_POOL.md)。[架构地图](../architecture.md)、[同步决策](ADR/0011-sync-v2.md)及[连续输入决策](ADR/0012-input-lifecycle.md)用于定位实际调用方。旧审计仅供追溯。
3. 对照 [PR 检查](https://github.com/Open-Less/openless/pull/1712/checks)的受测提交和本地 HEAD，分别记录结果。重建缓存需要时间。按本次授权和改动范围选择复验，不重复全仓审计。
4. Phase 4 的工程收敛、Grok Build 云端编译、原始安装包交付和独立验包已获授权。保持本地提交和暂缓草稿，不推送、合并、打开自动合并或发布。开发期间不操作生产环境，尤其不得清理 V1 云端数据。

## 复验入口

- 核心库用 `cargo test --locked -p openless-domain -p openless-application -p openless-core -p openless-adapters-storage --lib --no-fail-fast -- --test-threads=4`。Core 集成用 `cargo test --locked -p openless-core --test '*' --no-fail-fast -- --test-threads=1`。
- 在 Mac 上用 `cargo test --locked -p openless-desktop -p openless-ui -p openless-macos -p openless-windows -p openless-ios-host -p openless-desktop-host -p openless-capsule -p openless-ask-host -p openless-host-profiles -p openless-android-host -p openless-harmony-host --lib --bins --tests --no-fail-fast -- --test-threads=1`。跨平台逻辑的宿主测试不代表目标系统实际运行。
- 协议和客户端用 `cargo test --locked -p openless-sync-protocol -p openless-sync-client`。真实本地服务联调见[客户端接入](https://github.com/Open-Less/openless-cloud-sync/blob/main/docs/client-integration.md)和[固定向量](../../crates/sync-protocol/interop/README.md)。
- 启动与退出先执行 `cargo test --locked -p openless-core --lib -- startup_catalog_ app_catalog::`。在 Windows 上补 `cargo test --locked -p openless-desktop-host --test selection_value_outcome`，检查真实临时目录释放。服务注册仅在隔离 Windows 管理员终端对实际 NSIS 执行[安装测试](../../platforms/windows/scripts/windows-ime-install-smoke.ps1)。
- iOS 共享逻辑用 `swift test --package-path apps/ios/Packages/OpenLessShared`。解开未签名 IPA 后用 `python3 apps/ios/scripts/validate-product.py --unsigned-device Payload/OpenLess.app` 验证结构。签名权限、安装和键盘手感需要额外设备证据。
- Linux 使用带有隔离 Secret Service 的环境。按 [CI](../../.github/workflows/ci.yml) 安装依赖后执行 `cargo test --locked -p openless-linux-host --lib private_wallet_roundtrip -- --ignored --nocapture`。`restore_omni_channels_without_an_active_item_roundtrips_after_reload` 是常规用例，去掉 `--ignored` 才能运行。构建 `openless-linux-desktop` 后将生成的 `openless` 可执行文件路径传给[桌面听写脚本](../../platforms/linux/scripts/test-desktop-dictation.sh)。
- 工程门禁用 `./build check contracts` 和 `./build check arch`。四端环境和验收见[构建指南](../development/building.zh.md)及[任务池](TASK_POOL.md)。

## Phase 4 交付状态

当前本地 HEAD 为 7f3d6cce1bbe8c3f4adde55c20ad7e6af82cc9bc。未推送、未合并、未发布。最终源码归档为 Source/OpenLess-7f3d6cce1b.tar.gz，其 SOURCE-7f3d6cce1b.json 和两个服务 bundle 位于同一交付目录。Linux DEB、Windows NSIS、macOS DMG 均有独立 VM 证据。iOS 播放器修复已有本机严格测试和跨模型复审。新的未签名 IPA 已回传并核验，构建中的 3 个 Core 环境测试失败和签名/设备缺口已记录在 Verification/Final。Windows WINFULL10 的预灌满管道补测已通过，证据在 Verification/Final/Windows-WINFULL10.txt。

## 新会话最终交接要求

用户已把目标推进到最终交付阶段。接手者必须先核对当前实际 HEAD，不得假定本文件中旧的 `7f3d6cce1` 仍是最新提交。当前工作树路径是 `/Users/lvbaiqing/.t3/worktrees/openless/refactor-openless-clean-bb024d460fee4ead`，目标分支是 `refactor/openless-clean-architecture`，原始 Beta 是 `2179aa270`。

按 `GOAL.md` 的“最终验收目标”执行。优先顺序如下：

1. 核对工作树、子模块、PR #1712 和现有交付目录。
2. 复现并修复三个 iOS/Core 失败用例，运行契约门禁、架构门禁和必要平台测试。
3. 通过 Grok Build 云端重建并验收四端产物，把最终 macOS DMG 复制到 `/Users/lvbaiqing/Downloads/OpenLess-Phase4-final.dmg` 或同等明确文件名，并保留哈希。
4. 推送最终分支并更新 Draft PR #1712。保持 PR 不合并、不自动合并、不发布。
5. 审计并迁移生产 V2 到独立新端口。先备份配置和记录现状，保持 V1 端口继续运行，验证 V2 客户端和健康检查，再逐步切换路由。禁止清理 V1 数据。任何 SSH 密码或令牌只能通过安全凭据工具读取，不能写入命令、日志、文件或回复。
6. 完成独立安全审计和最终交付报告。

已知缺口包括未签名 IPA、真实 iOS 设备、真实 OAuth、真实麦克风、物理键盘、Wayland/GNOME/KDE Portal，以及生产 V2 迁移尚未形成证据。不得把这些缺口写成已完成。
