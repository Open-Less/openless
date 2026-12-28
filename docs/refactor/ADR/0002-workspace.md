# 0002 · 一个产品工作区与可验证的原生依赖

已采纳。主仓使用根 Cargo 工作区。默认成员仅覆盖可跨宿主运行的公共包。构建与检查命令按宿主选择产品，未来移动端需显式选择。云端服务各自保有独立的锁文件与发布身份。

- CPAL 0.18.2 由所有桌面宿主共用。保留 Linux PipeWire 被动流和 Windows COM 所有权补丁，在主锁内执行 CPAL 回归。GPUI 和 Linux 密钥库都选择 `async-std` 驱动的 Portal 客户端，应用本身的 Tokio 任务不受影响。
- 版本只从根 `version.json` 派生。安装身份、更新标签和签名公钥属于已发布的契约。桌面安装工具与程序分离，Rust 运行图不含 Tauri 或 WebView。保留仅由手机扫码启动的远程输入页面。
- [供应商清单](../../../vendor/sources.lock.json) 同时固定 GitHub 来源、发布版归档与本地树摘要。部分发行包的上游 VCS 元数据带有未提交标记，复现以经过校验的发行归档为准。使用 `python3 scripts/check-vendor.py --upstream` 逐文件对照，不将第三方二进制缓存加入 Git。
- Foundry 和 Android Sherpa 均依赖既定原生 ABI。保留当前运行时版本，两个 SDK 共用当前 ZIP 读取器。Foundry 构建脚本按目标系统和架构选取运行时，校验归档中的条目名。升级运行时前须重新验证 Windows WinML 和 Android 的模型加载与库版本。
- `./build check arch` 默认阻止漏洞、未授权来源、许可和层次约束违反。停止维护的公告保留警告，当前包括 Chrono。跟踪替换时需覆盖旧时间戳的解析格式与时区。原生宿主的路径拼接逐批消除，迁移期间禁止新增跨目录拼接。
