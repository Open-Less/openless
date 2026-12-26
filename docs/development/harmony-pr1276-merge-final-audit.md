# PR #1276 — beta 合并与最终独立复审闭环

## 本地合并

- 工作区 `/opt/openless-spare`，分支 `harmony-ime-alignment`，起点 `3e0036cca1d507f5b4797b6e2d9041e1e9186b71`，初始工作树干净。
- 执行 `git fetch origin beta`，上游为 `e94f9d16070f6d72bed25d0f7888c00c600b2edf`，有 9 个尚未包含的上游提交，随后执行 `git merge origin/beta`。
- 3 个 Rust 内容冲突均按语义解决：
  - `cloud_providers.rs`：采用上游统一 `effective_polish_prompts` / `complete_compiled` 路径，保留 document permission dispatch、取消及流式输出保护；Omni 保留统一 prompt 编译，不重复拼接素材指令。
  - `dictation_engine.rs`：采用上游 `has_materials` 编译标志及对应断言，不再另行追加旧 style prompt。
  - `remote_input_service.rs`：同时保留本分支 `native_pairing_attempts` 和上游 `total_pin_fails` 字段、初始化及各自安全路径。
- 合并由 harness 自动本地 checkpoint 记录为 `4e21812e3cf70bb9dba7098b0dbbe41818778a1c`（双亲为起点和上述 beta）。checkpoint 同时捕获构建期间临时 app 版本值；后续提交恢复构建脚本 EXIT trap 还原的原始 `AppScope/app.json5`，不把临时版本值作为源码变更交付。
- 三个禁改文件与起点逐字节相同；鸿蒙端既有优化及签名前资源 ID 门禁保留。

## 独立复审修复

独立只读 reviewer 审阅上一批完整 diff 与生产代码，发现并阻断两项 P1，均已修复并补充生产方法交错回归：

1. **冷启动覆盖懒加载历史**：attach 同步创建一次 ClipboardHistory，移除异步设置链尾部空历史重建。测试暂停真实 attach 的 preferences 链，在期间加载旧记录，再恢复启动并保存新记录，验证新旧记录均保留。
2. **隐藏后迟到读取复活安全建议**：读取前捕获前端 candidate lease；成功、失败以及延迟历史添加回调均复核 lease。原有 cancelFrontend 递增 lease，使键盘隐藏后旧读取不能提取正文、创建建议/timer、写入历史或改写状态。测试覆盖 pending 读取成功与拒绝两条路径。

独立 reviewer 再次只读检查修复、生产交错回归及三个 Rust 冲突 seam，确认两项 P1 均闭环，指定范围内无剩余或新增 P0/P1；结论 **OK with notes**（保留设备验证限制）。

修复未增加平台 API；100% 原生 ArkUI，最低 API 配置仍为 `6.1.0(23)`，AttributeModifier 无可执行 `instance.animation()` 调用。

## 最终本地验证

全部结果针对修复后的源码重跑：

| 门禁 | 结果 |
|---|---|
| `node --test openless-all/app/scripts/harmony*.test.*` | 311 passed / 0 failed / 0 skipped |
| 实际 ArkTS CJS 回归 | InputClient port、system data、privacy bypass、voice privacy、remote microphone，5 个套件通过 |
| `devecocli check lint openless-all/harmony/entry/src/main/ets --format json` | 37 files，0 errors / 134 warnings；未屏蔽规则 |
| 原生 `build-harmony-app.sh` | Rust/Rime → N-API → ArkTS `assembleHap --no-daemon` 成功；34 tasks executed，0 up-to-date；debug 签名成功 |
| 签名前资源 ID 门禁及最终独立重验 | 75 references match restool |
| HAP 验证 | signature verified；versionName 2.0.5 / versionCode 244 |
| native artifact 来源 | staged Rust 与继承 target 输出相同；HAP ELF allocated sections 及 N-API 与本次构建匹配 |
| staging 源码一致性 | 全部 106 个 `.ets` / `.ts` 与源码逐字节一致 |
| Rust core `--lib` | 2183 passed / 0 failed / 11 ignored（已有 live/paid opt-in 项） |
| Rust 合并相关集成测试 | auxiliary_voice_lifecycle 16、dictation_target_capture 13、prompt_contract 7、selection_contract 28，共 64 passed |
| IPC audit `--check` | 通过；既有 112/210 wired，98 unimplemented，不夸大覆盖 |
| `git diff --check` | 通过 |
| 三个禁改文件 | 与起点逐字节相同 |

日志：`/tmp/pr1276-final-node.log`、`/tmp/pr1276-final-lint.log`、`/tmp/pr1276-final-build.log`、`/tmp/pr1276-final-cjs.log`、`/tmp/pr1276-final-core-tests.log`、`/tmp/pr1276-final-core-integration.log`、`/tmp/pr1276-final-native-artifacts.json`、`/tmp/pr1276-final-hap.log`。

HAP：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。

## 边界

未执行 AOCI、git push，未覆写继承的 `CARGO_TARGET_DIR`。Linux lint/本机 SDK 编译不等于 API23 真机认证；PasteButton 授权与隐藏/重显时序、触觉硬件、读屏/大字体、真实帧呈现与功耗仍需设备验收。不声称这些实机项已通过。交付仅本地提交，由协调者统一推 PR #1276。
