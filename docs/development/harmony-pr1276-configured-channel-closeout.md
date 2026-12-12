# PR #1276：原生渠道配置与 beta 合并收尾

## 行为

- 渠道元数据不再等同于已配置：按渠道种类 + ID、接口、模型、凭据就绪状态筛选列表，未配置时保留空状态与添加入口；不删除或改写 Core/同步渠道元数据。
- 保留自定义 OpenAI 兼容端点、LM Studio 的可选 Key 规则；原生 ASR 按实际认证字段判断，Realtime headers 认证只读公共选项并检查秘密字段是否存在。
- 云端与 LM Studio 渠道提供原生「测试渠道」入口，经 `Api.validateChannel` → N-API `validate_provider_credentials` → Core 执行真实探测。持久化成功/失败及耗时，不切换活动渠道、不重写凭据；失败信息不回显远端响应体。提供简中、英文、日语文案，防止重复发起并在离页后停止更新 UI。
- 删除九宫格 T9 的五笔提示，不改变输入法行为。

## 合并

执行 `git fetch origin beta`，合并 `c65ac3c1af405d1b1d4486af8d8dac4dd9cbf380`。

三处冲突的处理：

- `cloud_providers.rs`：采用上游对 Live Realtime 引用材料的本地放置规则。
- `provider_service.rs`：保留鸿蒙 scoped 管理接口兼容性，采用上游全宿主 scoped Omni 管理与真实 Realtime 握手支持，不再保留旧的默认拒绝限制。
- 鸿蒙 `credentials.rs`：同时保留渠道 ID → provider type 解析、自定义端点可选 Key，以及上游 headers-only Realtime 就绪判断。

`PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets` 相对任务开始时的 HEAD blob 完全不变。未引入 AttributeModifier 或 `instance.animation()`，新增 UI 继续使用原生 API 23 可用组件。

## 验证与产物

- Node：`node --test scripts/harmony*.test.*`，227 项通过。
- 11 组 `harmony/scripts/test-*.cjs`，按各脚本所需参数执行，全部通过；包括真实 Rust C ABI 联调。
- N-API C++ 合约：`g++ -std=c++17 -Wall -Wextra -Werror` 编译并执行通过。
- Rust：`cargo test --manifest-path openless-all/app/Cargo.toml -p openless-core -p openless-harmony-host --locked -j 2`，2555 项通过、0 失败、14 项按仓库默认声明忽略（不重复计入子进程重跑的单测）；其中鸿蒙 host 35 项通过，包含新增 dispatcher → loopback HTTP/SSE 成功与 HTTP 401 失败测试，核验测试记录和活动渠道不变。Doc-tests 通过。
- `devecocli check lint . --limit 5`：0 errors，132 warnings。
- `build-harmony-app.sh` 成功；继承原有 `CARGO_TARGET_DIR`，没有覆盖其值。未运行 AOCI。
- 构建脚本在签名前执行资源 ID 门禁：53 个语义颜色引用与 restool 一致；安装前再次独立复核通过。
- 签名 HAP：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。
- SHA-256：`a4240028b6fded39633141094061862059fc429c76f2709b19b7039b709f02ec`。
- 按指定 hdc 路径对 `192.168.1.3:38563` 执行 `install -r`，返回 `install bundle successfully`；启动 `openless.hm.com/EntryAbility` 成功，进程存在。未卸载或清理真机数据。

本地完整日志位于 `/data-win/openless-cache/agent/scratch/harmony-1276/`，最终结果以 `*-shipping.log`、`node-native-final.log`、`build.log`、`install.log` 为准。仅向 `fork` 的 `feat/harmony-native-ui` 推送，绝不向 `origin` 推送。
