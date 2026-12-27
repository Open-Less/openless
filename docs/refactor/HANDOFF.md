# OpenLess 2.0.5-Beta.5 交付与恢复

## 版本和状态

- 在已有工作树的 `refactor/openless-clean-architecture` 分支继续更新 [#1712](https://github.com/Open-Less/openless/pull/1712)，保持待审，目标为 `beta`。此前 [#1733](https://github.com/Open-Less/openless/pull/1733) 的增量及其验证记录已纳入本次集成。保留原分支供追溯。后续提交直接进入 #1712，推送前核对远端新增提交。客户端不合入 `beta`、不开启自动合并、不打标签、不创建 Release。
- 通过根目录 `version.json` 同步了软件版本、Linux 修订 247 和 iOS 构建 33。核对分支、`git rev-parse HEAD`、`git submodule status` 和工作流的受测提交。具体部署结果以服务版本、安装包散列与对应的云端构建记录为准。
- [加密同步 #21](https://github.com/Open-Less/openless-cloud-sync/pull/21) 和[风格市场 #19](https://github.com/Open-Less/openless-marketplace/pull/19) 已分别合入各仓 `main`。合并提交 `5d0736e7b` 和 `b33251db8` 的文件树分别与锁定的 `ea9744989` 和 `f32ba8961` 一致。市场是受限仓库，主仓常规检查不依赖内部市场源码。互操作测试只需 `git submodule update --init -- services/cloud-sync`。
- [进度](PROGRESS.md)中的旧安装包、旧源码与验收结果仅适用于各节记录的提交。不要使用旧包或手工替换可执行文件生成新交付。

## 运行与恢复注意事项

- Beta.5 的首次启动检查要覆盖已有授权、引导期间授权、授权撤回及监听器安装暂时失败。区分录音准备标志和首帧音量。引导完成前不要用重启替代监听恢复验证。
- Mac 与 Windows 的新配置默认写入完成时的输入框。升级保留原来的显式设置，支持关闭跟随光标。遇到「插入未确认」先检查目标输入框，再从历史复制，防止重复粘贴。对不可读的编辑器保留未确认状态。

- 初次授权使用系统设置中的添加和勾选步骤。旧授权修复只操作当前应用的辅助功能记录。已有授权、其他应用以及正在运行的另一份 OpenLess 均应受到保护。
- 编辑器未确认落字时先检查输入框，然后从历史或收件箱复制，避免重复插入。归档失败时的临时恢复有容量和时间限制，退出前先取回。
- 外部存储的配置、口令与并发处理见[对象同步决策](ADR/0013-portable-sync.md)。切换目标前恢复待确认的提交，保留本机备份。不向真实账户写测试数据。

## 生产边界

原 V1 保持 `https://apic.openless.top:9443`。V2 内置地址为 `https://apic.openless.top:9444`，仅允许 V2。先比对能力、协议、认证模式、GitHub 应用 ID 和已部署版本，再用受控客户端核对回执恢复与换钥。两端不共享数据库、缓存、操作或备份任务。禁止删除、双写或迁移原 V1 云端数据。自托管地址由用户明确配置。

市场入口仍为 `https://apic.openless.top`。保留现有风格包、账号、上传文件、旧同步路由和目录。升级前停写并建立一致副本，校验所有业务表、外键和文件内容后再放流。放流后不可用旧快照覆盖新写入。部署与回滚说明见[同步运维](https://github.com/Open-Less/openless-cloud-sync/blob/main/docs/deployment.md)和[市场升级](https://github.com/Open-Less/openless-marketplace/blob/main/docs/upgrade.md)。

## 复核顺序

先核实既有工作树和三个仓库的实际状态，再依次查看 [目标](GOAL.md)、[进度](PROGRESS.md)、[任务池](TASK_POOL.md)。按产品边界参考[架构地图](../architecture.md)、[同步决策](ADR/0011-sync-v2.md)和[连续输入](ADR/0012-input-lifecycle.md)。保持未提交工作，避免在原 Beta 工作树做修改。

在同一已推送的提交上分别触发四个构建。工作流在新机器上下载桌面原包，检查 Mac 重新启动与合成旧数据、Windows 安装和卸载、Linux 安装后的连续听写。Fedora 在独立容器内检查 RPM。交付时核对受测 SHA 与包散列，将 arm64 DMG 同时放在交付目录与下载根目录。未签名 IPA 只说明设备目标编译与结构验证。真机、权限和硬件缺口保留在[任务池](TASK_POOL.md)。

```bash
branch=refactor/openless-clean-architecture
./build cloud macos-aarch64 --mode release --smoke --macos-runner xcode-27 --ref "$branch"
./build cloud windows --mode release --smoke --ref "$branch"
./build cloud linux --mode release --smoke --ref "$branch"
./build cloud ios --mode release --ref "$branch"
```

## 复验入口

- 核心库用 `cargo test --locked -p openless-domain -p openless-application -p openless-core -p openless-adapters-storage --lib --no-fail-fast -- --test-threads=4`。Core 集成用 `cargo test --locked -p openless-core --test '*' --no-fail-fast -- --test-threads=1`。
- 在 Mac 上用 `cargo test --locked -p openless-desktop -p openless-ui -p openless-macos -p openless-windows -p openless-ios-host -p openless-desktop-host -p openless-capsule -p openless-ask-host -p openless-host-profiles -p openless-android-host -p openless-harmony-host --lib --bins --tests --no-fail-fast -- --test-threads=1`。跨平台逻辑的宿主测试不代表目标系统实际运行。
- 协议和客户端用 `cargo test --locked -p openless-sync-protocol -p openless-sync-client`。真实本地服务联调见[客户端接入](https://github.com/Open-Less/openless-cloud-sync/blob/main/docs/client-integration.md)和[固定向量](../../crates/sync-protocol/interop/README.md)。
- 启动与退出先执行 `cargo test --locked -p openless-core --lib -- startup_catalog_ app_catalog::`。在 Windows 上补 `cargo test --locked -p openless-desktop-host --test selection_value_outcome`，检查真实临时目录释放。服务注册仅在隔离 Windows 管理员终端对实际 NSIS 执行[安装测试](../../platforms/windows/scripts/windows-ime-install-smoke.ps1)。
- iOS 共享逻辑用 `swift test --package-path apps/ios/Packages/OpenLessShared`。解开未签名 IPA 后用 `python3 apps/ios/scripts/validate-product.py --unsigned-device Payload/OpenLess.app` 验证结构。签名权限、安装和键盘手感需要额外设备证据。
- Linux 使用带有隔离 Secret Service 的环境。按 [CI](../../.github/workflows/ci.yml) 安装依赖后执行 `cargo test --locked -p openless-linux-host --lib private_wallet_roundtrip -- --ignored --nocapture`。`restore_omni_channels_without_an_active_item_roundtrips_after_reload` 是常规用例，去掉 `--ignored` 才能运行。构建 `openless-linux-desktop` 后将生成的 `openless` 可执行文件路径传给[桌面听写脚本](../../platforms/linux/scripts/test-desktop-dictation.sh)。
- 工程门禁用 `./build check contracts` 和 `./build check arch`。四端环境和验收见[构建指南](../development/building.zh.md)及[任务池](TASK_POOL.md)。
