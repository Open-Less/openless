# PR #1544 后端复审闭环 Round 1

范围：独立复审的 P1-1 / P1-2 / P1-3。未开启新语音 writer、自动触点纠错或宣称资源 Registry 已接入真实词典。

## P1-1

- SpeechCoordinator 保存每源 hypothesis，仅覆盖范围包含当前主草稿且满足 final 保护时才替换。较短或不可比较结果保留为备选。`with_sources(online, offline)` 显式声明启用源，单源 final 不再等待另一源。
- 可选资源加载取消后，在原 I/O 完成、持有 registry 锁时退休该 flight；原等待者仍获通知，新 epoch 可重试。真正 loader/内容错误继续保留原有共享失败语义，不与取消混淆。
- 个人事件账本改为最近 4096 事件的滑动 undo 窗口：只在通过输入/每日限额校验后淘汰最旧事件；事件 ID 不复用。索引和桥接 undo 身份映射均有界。每日同 key 限额仍保留；学习错误发出无内容累计计数，不阻塞编辑器提交。

## P1-2：真实 publish_pro

- 在原生成、过滤、脚本转换、候选身份分配和显式个人 block/pin 处理后执行 Rank32；只移动前 20 个候选对象。尾部、原 candidate ID、消费范围和 raw preferred 状态不变，没有后续旧排序覆盖 treatment。
- 默认 `rank32_shadow=true`、`rank32_enabled=false`。默认仅评估和发出遥测，不改变实际候选。
- 协议命令：
  - `configure_rank32 { enabled, model? }`：安装模型/开关。
  - `configure_rank32_shadow { enabled }`：shadow 开关。只有 enabled=true 且 shadow=false 才可能应用。
  - `configure_rank32_identity { schema_id, mode }`：非 Pro 调用方可提供稳定语义身份。
- 模型缺失/失败、snippet 或显式个人管理偏好存在时，确定性保留原发布顺序，不绕过用户 block/pin。已有模型安装校验和 rollback 不变。
- `rank32_telemetry` 只包含 feature version、model generation、耗时微秒、fallback 和 shadow，不含输入、词条、上下文或其哈希。
- Pro 配置使用 normalization-v1 的稳定方案 ID（full=1，flypy=2，natural=3，microsoft=4，sogou=5，abc=6，pyjj=7，ziguang=8，wubi86=9，wubi98=10）；mode 区分普通/T9/English。无法形成合法 reading 的归因不学习，不猜测归一化。
- 成功提交学习 key 在 dispatch 时从实际 HostWrite 的消费前缀和词条捕获，不能被等待 ack 时的资源代际、配置或候选列表变化重新解释。

## P1-3：私有 sidecar journal

模块：`openless-all/app/crates/openless-core/src/ime_reranker/personal/persistence.rs`。

- `personal_dir` 为可选 actor 创建配置。配置阶段不 stat/open/create；只在普通字段且允许 learning 后懒加载。
- Android 使用 `noBackupFilesDir/ime-personal-v1`；Harmony 使用应用私有 `filesDir/ime-personal-v1`。不接云同步或备份导出。
- Registry 保留目录占用至 actor 销毁完成；journal 持有文件排他 lease，防止不同 registry/路径别名并发发布。重建 actor 时从同一目录恢复，状态不依赖已销毁 actor 的 RAM。
- WAL 为有界、带长度与校验的完整状态帧，不是逐事件明文日志流；最多三个追加帧，第四次变更通过临时文件 + fsync + rename + 目录 fsync 发布原子快照，再清 WAL。
- 单调 journal revision 避免“快照已替换但 WAL 尚未截断”的崩溃窗口回滚 undo/状态；恢复选择最新有效状态。坏尾在下次追加前截断；失败追加重试先回到上次持久长度。
- 清除/忘词/namespace 撤销先持久化 epoch 墓碑与事件 ID 高水位。旧 epoch 快照不会复活；崩溃导致不确定的删除恢复采用丢弃旧状态的安全降级。
- 持久化 ack scope；事务单次 ack 保证与恢复后的去重屏障共同防止重复计数。Registry 会话 ID 从随机进程基数递增，避免重启复用旧 ack scope。
- 密码、Unknown、未授权学习字段在 gate 前不访问 sidecar 文件/特征。进入敏感字段的 focus transition 先建立新策略，不能以先前普通字段策略触发懒读。
- 文件系统错误只暴露无内容累计失败事件。加载失败时不采集新的提交学习；不把学习/持久化错误变成编辑器写失败。

## 验证

在 `openless-all/app` 下运行：

- `cargo test -p openless-core --lib ime`：443 passed，0 failed，3 ignored。
- `cargo test -p openless-core --lib`：2189 passed，0 failed，11 ignored。
- `git diff --check`：通过。

回归覆盖：双 final 乱序与覆盖缩小、单源收尾、取消 flight 新代恢复、4096 满库持续学习与 undo ID、生产 Pro shadow/apply/无模型回退与提交身份、Top-20 尾部、部分消费及稳定 key、hide/show 等价 actor 重建、换 editor、重复 ack、坏尾后再次追加、旧快照/墓碑、压缩中断、排他 owner、敏感 focus 零文件访问。

边界：本轮没有训练/交付正式模型，没有运行双端打包、ARM64 性能或设备验收。持久化当前为 actor 工作线程上的有界同步 fsync；排序遥测不包含 journal I/O，不能据此宣称整链 P95 < 0.5ms。离线期间的年龄保守冻结，不信任未经验证的墙钟跳变。未跑 AOCI，未设置或覆写 CARGO_TARGET_DIR，禁止推送。
