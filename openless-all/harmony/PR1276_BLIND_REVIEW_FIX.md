# PR #1276：二次盲审四项定点修复

## 修复范围

- **P1-1**：History / QA 每次听写分配独立 session token，桥接层在消费、停止和取消时校验 owner；消费者在启动异步等待之前挂接。离页递增页面 generation 并取消自己的会话，其他页面不能误消费或误取消。已经消费的成功结果先交给页面外 `DictationInbox`，按 history / qa 隔离并写入独立 Preferences；离页期间完成的文本保留到所属页面下一次接收，不更新旧页面 UI，也不覆盖离页时保存的编辑草稿。持久化失败的文本仍由进程级 pending 队列持有，后续接收重试。
- **P2-2**：设置页 8 个 sheet 分别持有独立租约；关闭操作只修改展示状态，租约只在各自 `onDisappear` 释放。保留 popup 的独立 owner，不再用布尔聚合租约提前解除 sheet 门控。
- **P2-3**：历史页 menu / style 分别接入租约和 overlay-back；退场完成才释放。菜单退场与删除确认框出现可以短暂重叠，任何单个 owner 释放都不会解锁其他模态。
- **P2-4**：保存成功立即通过捕获的 ability context 执行 `Appearance.apply`，不依赖动画回调或页面 generation。动画取消使用已确认的 Preferences snapshot 做 reconciliation；单独的 `themePersisting` 防止取消动画解锁尚未完成的持久化操作。

## 官方 SDK 声明核对

使用本机华为 CLT SDK `26.0.1.450/command-line-tools/sdk/default/openharmony/ets`：

- `component/common.d.ts:12067–12111`：`SheetOptions.onDisappear` 明确在退场动画完成后调用（API 10）；`onWillDisappear` 在退场动画开始前，资源释放应放在前者。
- `api/@ohos.data.preferences.d.ts:242–262`：`getPreferences(context, Options): Promise<Preferences>` 为 API 10；使用现有 Preferences get / put / delete / flush 路径，无新增高版本接口。
- 工程 `compatibleSdkVersion` 保持 `6.1.0(23)`。本机 SDK 构建不等于 API 23 真机验收；不声称 Linux 上不支持的官方 compat 扫描已通过。

## 回归及交付

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**271 passed / 0 failed**。新增 20 个精准行为用例，覆盖 8 个独立 sheet、历史菜单/样式/确认重叠、外来消费者/取消、启动未完成即离页、已消费结果的持久 owner、同页面代次的过期 session 错误、主题保存及两阶段动画取消、持久化失败重试。更新既有测试的运行时端口和旧动画预期，没有删减原有用例。
- `cargo test --locked --manifest-path openless-all/app/Cargo.toml -p openless-core -p openless-harmony-host -j 2`：所有 56 个结果块通过，合计 **2574 passed / 0 failed / 14 ignored**（包括测试主动启动的子进程结果块；忽略项未改动），Doc-tests 通过。
- 官方 `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：**0 errors / 135 warnings**，未禁用规则。
- 最终原生 Rust/Rime → N-API → ArkTS SDK 构建：**BUILD SUCCESSFUL**；签名前资源 ID 门禁：**53 references match restool**；签名及 `verify-harmony-hap.sh` 验签通过。`verify-harmony-native-artifacts.py` 核验 HAP Rust allocated sections 与调用方 Cargo 产物一致、N-API 与本次 staging 编译输出一致；6 个修改/新增的生产源码与最终 staging 逐字节一致。
- 最终签名 HAP：日志目录下 `entry-default-signed.hap`，SHA-256：`fe0bc796e0cd736056741ba8b660d84a7fc7059b58f29a83b03e69062e6f68bb`。
- 日志目录：`/data-win/openless-cache/agent/scratch/pr1276-pass2-fix/`。

没有修改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`、构建脚本或签名前资源 ID 门禁；没有运行 AOCI，没有覆写调用方 `CARGO_TARGET_DIR`。只向 `fork` 推送 `harmony-ime-alignment:feat/harmony-native-ui`。
