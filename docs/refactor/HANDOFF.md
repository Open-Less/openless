# OpenLess 2.0.5-Beta.5 交付与交接（唯一主 PR：#1738）

## 版本、分支与唯一 PR 状态

- **唯一主 PR**：[#1738](https://github.com/Open-Less/openless/pull/1738)（分支 `feat/webdav-e2ee-cloud-sync` → `beta`），已完整包含原草稿 [#1712](https://github.com/Open-Less/openless/pull/1712)（`refactor/openless-clean-architecture`）及 [#1733](https://github.com/Open-Less/openless/pull/1733) 的全部提交，以及最新的标准 WebDAV + 后量子混合 E2EE 云同步体系与全端 GitHub 登录加固。原草稿 #1712 已关闭并指向 #1738，后续开发、评审与验收一律以 #1738 为准。未经用户明确授权，不合入 `beta`、不开启自动合并、不打标签、不创建 Release。
- **版本号**：通过根目录 `version.json` 统一同步为 `2.0.5-Beta.5`（Linux 修订 247、iOS 构建 33）。交接与交付时须核对 `git rev-parse HEAD`、`git submodule status` 和云端工作流受测 SHA。
- **关联服务子模块与配套 PR**：
  - `services/cloud-sync` 锁定在 `8eca62de4c40c1929d1422d067e777e504b325fb`（分支 `refactor/openless-v2`，配套 PR：[openless-cloud-sync#22](https://github.com/Open-Less/openless-cloud-sync/pull/22) → `main`），已完整替换旧 V2 快照服务为标准 RFC 4918 WebDAV + 解耦 `/auth/sync/` GitHub OAuth Broker。
  - `services/marketplace` 锁定在 `acc5b424db7ac47ef48c599c707e46dd8b5fe035`（分支 `refactor/openless-v2`，配套 PR：[openless-marketplace#20](https://github.com/Open-Less/openless-marketplace/pull/20) → `main`），新增 `0008_retire_user_cloud_sync.sql` 退役旧 `user_cloud_sync` 表并移除旧 `/me/sync` 代理。
  - 市场是受限仓库，主仓常规检查不依赖内部市场源码；跨仓同步互操作只需 `git submodule update --init -- services/cloud-sync`。
- [进度](PROGRESS.md)中的历史安装包与验收结果仅适用于各节标注的提交。不要使用旧包或手工替换可执行文件生成新交付。

## 运行与恢复注意事项

- Beta.5 的首次启动检查要覆盖已有授权、引导期间授权、授权撤回及监听器安装暂时失败。区分录音准备标志和首帧音量。引导完成前不要用重启替代监听恢复验证。
- Mac 与 Windows 的新配置默认写入完成时的输入框。升级保留原来的显式设置，支持关闭跟随光标。遇到「插入未确认」先检查目标输入框，再从历史复制，防止重复粘贴。对不可读的编辑器保留未确认状态。
- 初次授权使用系统设置中的添加和勾选步骤。旧授权修复只操作当前应用的辅助功能记录。已有授权、其他应用以及正在运行的另一份 OpenLess 均应受到保护。
- 编辑器未确认落字时先检查输入框，然后从历史或收件箱复制，避免重复插入。归档失败时的临时恢复有容量和时间限制，退出前先取回。
- 统一云同步协议、设备配对、恢复密钥与自建 WebDAV 规范见 [ADR 0014](ADR/0014-webdav-pq-e2ee-sync.md) 与 [sync-client 说明](../../crates/sync-client/README.md)。本地离线恢复日志与迁移包 100% 保留；切换同步目标前先显式断开并完成本机清理；不要向真实账号写测试数据。

## 生产现状（`https://apic.openless.top`）

- **新官方 WebDAV + GitHub OAuth 服务已上线**：`hkg1icfka8ye`（`apic.openless.top`）运行 `openless-cloud-sync-webdav.service`（监听 `127.0.0.1:8790`）与 `openless-cloud-sync-webdav-prune.timer`，经 nginx 443 暴露 `/dav/`、`/auth/sync/`、`/sync-meta/`（三组路径已配 `access_log off`、`error_log /dev/null`、`gzip off`），使用独立 `STORAGE_KEY_HEX` 落盘加密 `/var/lib/openless-webdav/dav.sqlite`，日志仅输出 `<状态码> <类别> <耗时ms>`。
- **旧 V1/V2 与 staging 已彻底退役清空**：原 V1（`:9443`/`:8788`）、V2（`:9444`/`:8789`）和 staging 的 systemd 单元、配置、旧数据、旧备份目录、旧 nginx vhost、UFW `9443/9444` 规则及商城旧 `user_cloud_sync` 表和 `/me/sync` 路由已全部移除，不保留历史云数据。
- **风格市场不受影响**：`openless-marketplace-v2.service` 保持独立运行于 `https://apic.openless.top`（`/healthz`、`/packs` 正常，`/me/sync` 返回 `404`）。部署与运维见 [cloud-sync 部署文档](https://github.com/Open-Less/openless-cloud-sync/blob/refactor/openless-v2/docs/deployment.md) 与 [HTTP 契约](https://github.com/Open-Less/openless-cloud-sync/blob/refactor/openless-v2/docs/http-api.md)。

## 复核顺序

先核实工作树与三个仓库的实际状态，再依次查看 [目标](GOAL.md)、[进度](PROGRESS.md)、[任务池](TASK_POOL.md)。架构与核心决策见 [架构地图](../architecture.md)、[统一 WebDAV PQ-E2EE 决策](ADR/0014-webdav-pq-e2ee-sync.md) 和 [连续输入](ADR/0012-input-lifecycle.md)。切勿修改用户干净的 `beta` 检出目录或运行中的 `/Applications/OpenLess.app`。

在同一已推送的提交上分别触发四个构建。工作流在新机器上下载桌面原包，检查 Mac 重新启动与合成旧数据、Windows 安装和卸载、Linux 安装后的连续听写。Fedora 在独立容器内检查 RPM。交付时核对受测 SHA 与包散列，将 arm64 DMG 同时放在交付目录与下载根目录。未签名 IPA 只说明设备目标编译与结构验证。真机、权限、实名 GitHub 首次配对和硬件缺口保留在 [任务池](TASK_POOL.md)。

```bash
branch=feat/webdav-e2ee-cloud-sync
./build cloud macos-aarch64 --mode release --smoke --macos-runner xcode-27 --ref "$branch"
./build cloud windows --mode release --smoke --ref "$branch"
./build cloud linux --mode release --smoke --ref "$branch"
./build cloud ios --mode release --ref "$branch"
```

## 复验入口

- 核心库用 `cargo test --locked -p openless-domain -p openless-application -p openless-core -p openless-adapters-storage --lib --no-fail-fast -- --test-threads=4`。Core 集成用 `cargo test --locked -p openless-core --test '*' --no-fail-fast -- --test-threads=1`。
- 在 Mac 上用 `cargo test --locked -p openless-desktop -p openless-ui -p openless-macos -p openless-windows -p openless-ios-host -p openless-desktop-host -p openless-capsule -p openless-ask-host -p openless-host-profiles -p openless-android-host -p openless-harmony-host --lib --bins --tests --no-fail-fast -- --test-threads=1`。跨平台逻辑的宿主测试不代表目标系统实际运行。
- 协议和客户端用 `cargo test --locked -p openless-sync-protocol -p openless-sync-client` 以及 `cargo test --locked -p openless-sync-client --features test-loopback`，跨实现向量用 `node crates/sync-protocol/interop/verify.mjs`（说明见 [固定向量](../../crates/sync-protocol/interop/README.md) 与 [sync-client 说明](../../crates/sync-client/README.md)）。
- 启动与退出先执行 `cargo test --locked -p openless-core --lib -- startup_catalog_ app_catalog::`。在 Windows 上补 `cargo test --locked -p openless-desktop-host --test selection_value_outcome`，检查真实临时目录释放。服务注册仅在隔离 Windows 管理员终端对实际 NSIS 执行 [安装测试](../../platforms/windows/scripts/windows-ime-install-smoke.ps1)。
- iOS 共享逻辑用 `swift test --package-path apps/ios/Packages/OpenLessShared`，主应用与键盘类型检查用 `bash apps/ios/scripts/check-catalyst-types.sh --device`，宿主 Swift 用例用 `bash apps/ios/scripts/test-voice-runtime.sh --jobs 2`，双语资源用 `python3 apps/ios/scripts/test-interface-resources.py`。解开未签名 IPA 后用 `python3 apps/ios/scripts/validate-product.py --unsigned-device Payload/OpenLess.app` 验证结构。
- Linux 使用带有隔离 Secret Service 的环境。按 [CI](../../.github/workflows/ci.yml) 安装依赖后执行 `cargo test --locked -p openless-linux-host --lib private_wallet_roundtrip -- --ignored --nocapture`。构建 `openless-linux-desktop` 后将生成的 `openless` 可执行文件路径传给 [桌面听写脚本](../../platforms/linux/scripts/test-desktop-dictation.sh)。
- 工程门禁用 `./build check contracts` 和 `./build check arch`。四端环境和验收见 [构建指南](../development/building.zh.md) 及 [任务池](TASK_POOL.md)。
