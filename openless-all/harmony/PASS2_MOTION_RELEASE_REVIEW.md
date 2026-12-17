# PR #1276 — Pass 2：动效、模态门控与 Release Profile

## 范围

- 历史批量删除收集 Core 已确认成功的 ID，在 finally 中统一执行一次淡出/折叠；部分失败保留失败及未处理项，成功项不会重复退场。100 条记录不再串行等待 100 轮动画。
- `Nav` 聚合模态所有者；词典、纠错、风格原生 sheet 在打开时持有所有权，`onDisappear` 后释放，退场期间禁止重开。确认框和模型编辑器分别持有独立所有权，不再相互覆盖 `overlayOpen`。设置页/设置选择器的旧布尔写入也隔离为各自所有权；AppShell 继续沿用原有隐藏 Dock / 禁用 rail 与返回按钮策略。
- 历史详情通过局部 `UIContext.animateTo` 驱动展示 ID，卡片和详情使用同 ID 的 `geometryTransition`；系统返回走相同控制器。宽屏不绑定共享几何，减少动效使用零时长并解除绑定。未将整页路由放入全局动画。
- 主题切换 generation + 整周期互斥锁覆盖保存、淡出、固定目标主题应用和淡入；过期回调不写 opacity，离页/分类切换恢复 opacity=1。
- 模型编辑器关闭立即增加 generation、失效异步结果，保留表单直到原生 sheet `onDisappear`，期间禁止新会话，旧回调不清理已打开的新会话。
- ConfirmDialog、历史预览卡片/播放按钮使用组件自有 PressFeedback / onTouch；详情对比增加局部展开/收起过渡。没有 AttributeModifier 动画调用。

没有修改插画、图标资源或产品文案；没有修改 PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets，没有运行 AOCI，没有覆写调用方 CARGO_TARGET_DIR。

## Release Profile（签名材料全部在仓库外）

已将获批 `/data-win/download/2026.12.8Release.p7b` 同步到本机既有签名布局的 `release-pending/release.p7b`，并让本机标准 `signing/release` 路径指向该目录。旧 Profile 仅备份在本地 scratch；没有提交证书、私钥、密码、Profile 或 HAP。

`check-harmony-signing.sh … release` 全部通过：keystore、证书、Profile 一致且有效；Profile 包名为 `openless.hm.com`，类型为 release，ACL 含 `ohos.permission.READ_PASTEBOARD`，`bundle-info.data-group-ids` 含 `group.1516753898738609157`。

源 `module.json5` 声明剪贴板权限及其 usedScene；数据组配置在 **inputMethod extension 的 dataGroupIds**（不是 module 根属性）。本地 SDK schema 和 IME 安全模式文档确认该位置。staging 权限开关改为幂等，避免重复追加 READ_PASTEBOARD；不改变安全剪贴板访问门控。

## 回归与构建

| 门禁 | 结果 |
|---|---|
| `node --test openless-all/app/scripts/harmony-*.test.mjs` | 246 passed / 0 failed；新增 14 项 Pass 2 回归 |
| `cargo test --locked --manifest-path openless-all/app/Cargo.toml -p openless-core -p openless-harmony-host` | 2574 passed / 0 failed / 14 ignored（原有忽略项，56 个结果块） |
| `devecocli check lint …/entry/src/main/ets` | 0 errors / 132 warnings；未关闭规则 |
| Rust/Rime/N-API/ArkTS 全链路及 App Pack 构建 | BUILD SUCCESSFUL |
| staging `devecocli build --product default --modules entry@default --build-mode debug` | BUILD SUCCESSFUL |
| 最终签名前资源 ID 门禁 | 53 references match restool |
| Release HAP 签名、`verify-harmony-hap.sh` | 通过，2.0.4 / 244 |
| 原生产物来源校验 | Rust allocated sections 与当前 Cargo 产物一致，N-API 与本次构建输出一致 |
| IPC、图标完整性、`git diff --check` | 通过 |

新增测试实际执行生产方法，覆盖 100 条/部分失败/首条失败批量删除、减少动效、独立模态所有权、三个库页退场门控、主题过期回调/整周期锁/离页复位、编辑器退场快照、共享几何控制器开/返、详情局部展开及 manifest。旧 action fixture 显式模拟原生退场完成，延迟退场由新测试独立覆盖。

API 23：新增 geometryTransition 为 API 7，UIContext.animateTo 为 API 10，未提高最低版本；没有新增高于 API 23 的接口。本机 Linux 的官方 compat 扫描不受支持，指定设备报告 API 26；不声称完成 API 23 专机验收。

## 真机安装阻塞（未完成）

最终 Release HAP 向 `192.168.1.3:38563` 执行 `hdc install -r`，设备拒绝：

```
9568322: signature verification failed due to not trusted app source
```

华为本地文档 `faqs-signature-service-25` 明确说明：Release 证书/Profile 用于商店发布，本地安装应使用 Debug 证书/Profile。没有卸载旧应用、清数据、绕过设备信任校验或把旧版本的启动算成本次包验收。安装后的 `aa start` 成功及 PID 25750 只证明原有版本可启动，**不是新包运行验收**。

因此本轮已完成代码、回归、构建与 Release 签名，但**覆盖安装及新包视觉验收仍受阻**。后续需为该设备提供同样获批剪贴板 ACL / 数据组的 Debug Profile，或经获准的商店分发渠道安装 Release 包。

产物与日志（本地，不提交）：`/data-win/openless-cache/agent/scratch/harmony-pass2/`。

- Release HAP：`openless-pass2-release-signed.hap`
- SHA-256：`8120bb376b08e534ec7bef0da620674851742bf31d5ab08c3b71269909e853a9`
