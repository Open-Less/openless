# PR #1544：后端 P2 本地落地记录

> 本文保留该轮历史口径。后续 B01/B02/B03/B05/B16/B28 收尾已增加 pinned C++ span 查询、真实身份、真实引擎回放与词表评分 T9；最新实现、验证入口及最终包校验要求见 [后端闭环说明](development/ime-backend-closure.md)。下述“消费未知、全部过滤”不再描述当前 live 路径。

## 范围与安全边界

本轮对应独立复审的 P2-1、P2-3 和 Rime 主资源治理；不开放自动纠错、不改变 editor writer 权限。不运行 AOCI，不修改既有 `CARGO_TARGET_DIR`，不推送。

### P2-1：一次批量 decode，停止逐候选 replay

- `mobile-ime/rime_engine.cpp` 新增 `decode_batch`：只接受非 learning session 和有界 ASCII 拼音/五笔输入；清空一次，输入一次，最多枚举 16 条候选。循环内不构造逐键 JSON，也不选择候选。遇到意外 commit 则清空并报错。
- 每条结构化候选携带 text/comment/index/revision 和显式消费字段。现用公共 `RimeApi` 的 iterator 只有文字/注释，**没有消费起止位置**，故起止均为 `null`、`fullConsumption=false`。
- Android/Harmony decoder 只发一次 `decode_batch`，不再为每条候选 replay/select。消费未知、部分消费、版本不符均不发布给事务候选链。
- **明确限制：在目前的公共 C API 下，Rime 候选会被这一安全过滤器排除，保留其他本地候选/原始输入降级。不能宣称 Rime 候选召回不变。** 后续若增加有可信消费范围的适配器，须先验证范围单位、完整消费和身份一致性，不能通过文字长度或 rank 推断 coverage。
- 原有真实 Rime Python 脚本保留逐候选 replay，作为独立的昂贵测试 oracle；这不在双端生产热路径中。脚本已接上 Registry binding，并补批量字段检查。

### P2-3：Unique Top-4 与离线覆盖

- 修复“先取四条 derivation，再去重”的缺陷。现在按 `(spelling, boundaries, complete)` 保留最便宜路径，维护四个不同 reading；重复路径不会占掉后续不同结果的名额。等价成本采用确定性身份次序。
- 新增独立小图 oracle：先穷举完整单编辑 I/D/S/T 字符串图，再独立分节；不调用生产 trie、beam 或最终去重实现。覆盖完整词/未完成前缀、转置不跨音节边界、四种编辑成本以及 Top-4 的边界并列。
- 新增 4/8/16/32/64 **字节**桶 benchmark、每桶 corpus SHA-256、fallback 计数、warm elapsed P99 和全五桶回归门；空桶、不同语料、fallback 增长和延迟回退不能静默通过。
- `ime_offline_bench --correction-lengths` 调用实际 Workspace 搜索（合成音节/输入），不再仅返回硬编码候选。它不是设备 CPU、真实 Rime 或质量收益基线。

### Rime `.gram` / 编译词典主资源 Registry

- Rime 的公共 C API 不能消费 Rust 提供的 mmap，因此不复制大资源、不创建一份没有生产消费者的重复 mmap。Registry 增加 opaque native owner，直接治理真实 Rime engine 的资源代际生命周期。
- 初始化和 schema 部署生成进程唯一 deployment epoch；资源文件清单计入 `.gram`、`.table.bin`、`.prism.bin`、`.reverse.bin`。epoch 是部署身份，不假装是内容哈希或稳定 schema ID。
- 原生初始化/部署在 Rime mutex 下串行；Registry 对同一代 owner 使用已有单飞加载。每个原生 session 持有一个 Rust Arc token，销毁 session 后才 release；新代仅移除旧代的 idle cache 强引用，不强制卸载仍有 session 的资源。
- Android JNI 动态绑定实际 `libopenless_lib.so` 的 acquire/release；Harmony N-API 直接绑定同一 Rust host 的导出。绑定失败会显式报错，不静默宣称已启用治理。
- 既有双端 `memory_signal` 进入共享 Registry。最后一个引用释放触发原生 retirement callback；callback 不阻塞等待 Rime mutex，以免和 Registry 加载形成锁反转。无 session 且 Rime 域空闲时 finalize；如正在请求，则在请求边界处理。下一次请求可透明重新初始化。
- `native_retirement_bytes` 只表示请求退休的原生资源文件长度，**不是确认释放的内存或 RSS/PSS**。活跃 session 的引用记入 deferred；没有删除用户词库，也没有在 Arc 存活时强制 unmap。

## 本次实际验证结果

- `cargo test -p openless-core --lib ime`：**458 passed / 0 failed / 3 ignored**（原有显式联网/上游测试未启用）。
- Android 与 Harmony Rust host 的 `cargo check --lib` 均通过；Android 存在既有 dead-code/unused 警告。
- engine/JNI 的 C++17 语法检查通过（仅关闭 Rime 上游 `RIME_STRUCT` 零初始化宏的 missing-field-initializers 警告）；Harmony N-API bridge 使用实际 Harmony SDK 语法检查通过。
- 两个真实 Rime Python 验证脚本通过 `py_compile`；完整资源脚本未执行。
- 合成 Workspace 长度桶实跑，debug profile，每桶 100 warmup + 1000 measured：

| bytes | observations | fallbacks | warm elapsed P99 (µs) |
|---:|---:|---:|---:|
| 4 | 1000 | 0 | 94.546 |
| 8 | 1000 | 0 | 196.990 |
| 16 | 1000 | 0 | 1511.530 |
| 32 | 1000 | 1000 | 2150.662 |
| 64 | 1000 | 1000 | 2130.483 |

长桶在 debug 模式触发 2ms 搜索预算，已如实记为 fallback；**这不是长输入性能达标结论**，更不能用 fallback 的耗时当作有效搜索成功耗时。后续设备/优化构建回放必须同时比较 fallback 与延迟，不能只看 P99。

## 验证口径

- 必跑：在 `openless-all/app` 执行 `cargo test -p openless-core --lib ime`。
- 双端 Rust host：`cargo check --manifest-path openless-all/{android,harmony}/rust/Cargo.toml --lib`。
- 原生语法：公共 Rime 1.17 头文件下的 engine、JNI；Harmony SDK 下的 N-API bridge。
- 尚不能从这些测试声称 ARM64 逐键 P95/P99、CPU P99 <2ms、真实 PSS 回收或候选质量收益达标；这些需要真实资源、端侧构建与设备回放。完整 Python 真实 Rime/模型脚本本轮不作为已执行验收项。
