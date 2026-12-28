# 0001 · 用业务所有权界定模块与工作区

已采纳。以下基线指向 Beta `2179aa270` 的源码位置，后续可用 `git show 2179aa270:<路径>` 核对。迁移用业务调用方和测试判定完成。

## 基线与目标

主仓有 8 个受跟踪的 Cargo 锁文件。桌面和 Linux 独立装配，分别使用不同 CPAL，iOS、Android 各自解析 Core。Beta 的 `openless-all/app` 同时持有原生契约、测试脚本和 Web 入口。跨目录 Rust 模块直接编译其他宿主的源码。删除整个目录会同时丢失原生依赖。

| 业务 | 当前所有者与调用链（相对 openless-all） | 目标与验证 |
| --- | --- | --- |
| 录音与提交 | desktop/src/shortcuts.rs → recorder.rs；app/crates/openless-core/src/api.rs 内的 MutableState、OrderedDeliveryQueue 与 voice_session.rs 内的 VoiceSessionGate | 应用层拥有会话与提交顺序，平台拥有流和权限。取消后旧回调不能覆盖新会话。 |
| iOS 主机与键盘 | ios/App/Application/VoiceSessionUseCase.swift → CoreHost → OpenLessShared 邮箱及 KeyboardVoiceCoordinator | 主机负责会话终态，扩展只认领一次待插入结果。失败保留原文，隔离旧代响应。 |
| 数据与凭据 | BackendRepositories 持有多个 SQLite 存储，credentials_legacy.rs 读取旧保险库；平台提供数据目录和凭据读写 | 存储与凭据适配器拥有持久化。用旧库副本测试升级、重启、未知字段与失败恢复。 |
| 识别与润色 | provider_rules.rs、provider_resolution.rs、各宿主凭据状态及本地引擎入口 | 同一个应用用例解析渠道、密钥状态和可用能力。运行、引导和概览读取相同结果。 |
| 同步与市场 | OpenLessBackend 同时持有旧同步和加密同步，VoiceSessionGate.acquire 会调用恢复守卫 | 同步只消费已落盘的本地变更，服务端只接收密文。市场身份与同步状态分离，断网可立即听写。 |
| 资源与依赖 | app/shared 与 desktop-host 各有 TLS 身份模块，Sherpa 被三个宿主按路径拼接。版本和图标由 Web 目录转供 | 主仓一套资源、一份版本、一个应用工作区。平台共享实现放独立 crate。自有服务用 Git 子模块各自验证和发布。 |

## 约束与取舍

- 应用入口组装用例及实现。平台和外部适配器通过应用端口接入，领域规则无宿主、网络、异步运行时或数据库依赖。协议只处理密钥和字节契约。共享 UI 通过状态与动作交互。
- 只为真实替换点建立端口。迁移一条完整调用链后删掉旧实现，测试保留用户能观察到的行为。平台特有输入语义由对应实现保留。
- 主仓默认构建四端，未来平台保留可选入口与身份。关联服务按 gitlink 锁定，普通客户端构建无需私有仓凭据。发布标签、应用身份、数据格式属于外部契约，清理打包技术时要独立判断。

## 关联仓库

客户端可直接构建。公开云服务可用 `git submodule update --init services/cloud-sync` 检出。私有市场默认跳过，已获仓库权限的开发者按需用 `git submodule update --init --checkout services/marketplace` 检出固定版本。服务开发前从该提交建立各自的本地分支。主仓只记录 gitlink，交付前须确保目标提交已可供相应协作者取得。
