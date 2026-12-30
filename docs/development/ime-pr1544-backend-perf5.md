# PR #1544：五项后端性能优化（本地验证）

## 实现边界

1. **持久化脏版本**：`personal::Store` 的进程内版本覆盖事件加入/淘汰、ack-only 去重屏障、undo/restore、forget/revoke/clear 墓碑。相同 checkpoint 恢复和失败/重复操作不增加版本。Controller、异步 mailbox 和同步 journal 分层门控；无变化不克隆 Store、不提交 mailbox、不构造/序列化 Image。版本不写入持久格式；恢复/冷擦除建立新基线，异步写入失败仍保留最新完整 image，只有 flush 确认耐久性。
2. **不可变词表代际**：按全部输入资源的内容身份和解析类型 single-flight 共享 `Arc<Lexicon>`，不按路径/mtime 缓存。弱缓存不额外钉住冷词表；活跃 actor 保留资源 owner。资源加载阶段一次构建音节 trie、短语前缀、词尾集合和滑行端点桶。查询只访问匹配 trie/前缀及最多 676 个端点桶头、1024 个滑行结果；端点 k-way merge 保持原距离/频率/词序排序。T9 的 OnceLock 也由该代际共享。
3. **私有 Rime 连续追加**：双端仅单查询连续追加发送 `decode_append(previous + '\n' + input)`。多查询、收缩/中间编辑、异常/会话重建使用全量 replay。native 再检查会话私有性、实际原输入、尾部 caret、方案和缓存输入一致；任何非只读操作使缓存失效。新增键仍检查意外 commit，候选只在通过原 session/revision/span 校验后发布。
4. **Rank32 单次评分**：首次生成每行 `Score`，同一结果同时用于 permutation 和 explanation。新增树访问计数测试验证每行只执行一次 base forest；不改变 Top-20 尾部/commit ID 契约。
5. **真实 native 证据**：双端携带已验证行的原 rank 和消费范围，按结果位置一同传给 `PublishPro`。过滤前的 native rank 不压缩重编号；联系人等追加行用 null。Core 只接受未变换的零代价全拼 lane 的完整消费证据，并在 script 转换后通过保留的原文关联。coverage 可用，未观测的 exact/path 等仍 missing；普通 Local、修复、T9/Wubi/英文和外部候选不再凭合并位置获伪 Rime rank。旧调用不提供 evidence 仍兼容。

## 本次通过的验证

- `cd openless-all/app && cargo test -p openless-core --lib ime`：**529 passed，3 ignored，0 failed**。
- `cargo check -p openless-harmony-host`：通过。
- `cargo check --manifest-path ../android/rust/Cargo.toml`：通过（Android host 既有 35 warnings）。
- `cargo clippy -p openless-core -p openless-harmony-host --all-targets -- -D warnings`：通过，未使用 allow 参数。
- `scripts/test-ime-live-rime-consumption.sh`：生产 Kotlin decoder 7 组、生产 ETS decoder 7 项通过，包括真实 rank/null 证据和单 lane 追加/多 lane 回退。
- `scripts/tests/test-ime-native-consumption.py`：真实 librime **1.17.0**，4 项通过。test-only C API 包装计数确认 `ni -> nihao` 只新增 3 次 process_key，候选及 span 与全量 replay 相同；原输入不符、中间编辑、clear、换会话和换方案均处理完整新输入。C++ 编译使用 `-Wall -Wextra -Werror`。
- Harmony coordinator `tsc --strict` + 真实 Rust C ABI 集成测试通过。
- Android `ImeLiveSessionTest`：真实 Rust JNI，**51 passed**。
- `git diff --check`：通过。

## 未宣称全绿的额外检查

- 额外执行 Android host `cargo clippy --all-targets -- -D warnings` 未通过：lib 报 44 个错误，lib-test 报 16 个错误，均位于本次未修改的 Android Rust host 代码（audio/ASR/archive/credentials/host_graph/lib 等）。包括 Linux host cfg 下的 unused/dead_code 和既有 Clippy lint。本次没有通过放宽 lint 或修改无关音频代码掩盖该结果。
- 当时额外联合执行 `ImeSpeechDraftTest`：6 项中 4 项失败（lease acquire 断言及 speech render timeout）；独立执行 `ImeLiveSessionTest` 51 项全通过。该历史失败现已定位并修复，见下节。

未运行 AOCI，未改写继承的 `CARGO_TARGET_DIR`；仅本地提交，不执行 push。测试输出及 native 产物保存在会话临时目录/外部 scratch，不加入仓库。

## Speech 失败根因与修复

- 使用当前源码新构建的真实 JNI 库，原测试联合运行复现 **57 项中 4 项失败**。生产 admission 已默认 DraftOnly，但测试仍期待旧 writer 的 lease acquire、词级候选，以及超时/撤销后的 late suggestion；这些输出在 DraftOnly 中有意不可用，不能为了测试重新开放旧 editor 写入权限。
- 更新四项用例，验证所有旧 lease 操作拒绝、词级候选不可发布、超时/撤销后迟到结果不改变草稿且不产生 suggestion；保留 partial rewrite、Unicode、单次最终 polish、隐私门禁覆盖。另验证生产 JNI 拒绝 `draft_only:false`，不借用 Rust `cfg(test)` 后门。
- Fixture 改为等待生产 coordinator 的 `ready` 回调，消除 Core handle 已生成但 Kotlin handle 尚未赋值的竞态；provider claim/result 用 latch 明确排序，撤销用例不再假设排队中的 final 已开始执行。
- 新断言进一步暴露真实边界遗漏：DraftOnly 隐藏词级候选，但旧 `speech_nbest_choose/finish` 仍能修改隐藏的 legacy 状态。Core 现在在与 lease 相同的 admission 边界拒绝整组命令；新增 Rust 回归以真实 legacy revision 和公开 draft revision 分别尝试，确认拒绝不是碰巧命中 stale revision。未改变已有 partial 平滑或重新启用旧 writer。

验证：

- `cd openless-all/app && cargo test -p openless-core --lib`：**2294 passed，0 failed，11 ignored**（保留既有 ignored 项）。
- 当前源码重新构建 Android host JNI 后，联合运行 `ImeLiveSessionTest` + `ImeSpeechDraftTest`，连续三轮均 **57 passed，0 failed**（51 + 6）；没有 mock Core、跳过失败用例或放宽权限。
- Android host build 通过，仍有既有 35 warnings；两处 Rust 文件 `rustfmt --check` 与 `git diff --check` 通过。
- 日志：`/tmp/ime-speech-baseline-junit.log`、`/tmp/ime-speech-final-junit-{1,2,3}.log`、`/tmp/ime-speech-core-verified.log`。未跑 AOCI，未覆写 `CARGO_TARGET_DIR`，仅本地提交，绝不 push。
