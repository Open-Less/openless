# PR #1544 后端复审 Round 2：本地增量与验收边界

基于独立复审报告（基线 da9e65db7），承接 Round 1 提交 b757283b4。

## 已完成的本地后端增量

### P0 / P1-4：录音 mailbox 接入 SpeechCoordinator，生产强制 DraftOnly

- `native_live_call` 公布 `speech_capabilities`；既有 `speech_*` mailbox 的每个 owner 实际持有新 coordinator，不另建并行 writer。
- 生产拒绝 `draft_only:false`；旧 `speech_lease_*` 全部拒绝。旧 preedit 合同只在 Rust 单元测试内保留，不能经生产 JSON 配置启用。
- Android 不再 acquire/bind 旧 preedit；当前唯一可用降级为键盘预览/复制，不开放自动写入或新确认 effect。
- 实际 backend bind、接受的 external PCM、stop、ASR final、单次 polish claim/result、cancel 均进入新 reducer。PCM 使用接受的原始 16-bit mono sample 数；不从文本长度伪造时间轴。
- 无时间戳的旧 provider 走显式 unaligned draft，`coverage_known:false`，不能假装覆盖音频；有音频时保留显式 gaps。
- 独立单调时钟 worker 按最近 deadline 唤醒（空闲最长 100ms），无需网络事件或 UI poll 即可推进四阶段超时；动作只在锁内归约，宿主观察 timed_out 后在编辑器锁外清理录音/等待，并保留可复制草稿。
- 晚包、重复 claim、取消后 provider 回包不能再改 coordinator 草稿。当前不暴露确认/重试/effect API，因此不可能与旧 writer 同时持有写权，也不开放 Unknown 自动重试。

### P1-5：真实 actor 词典资产与移动生命周期

- `lexicon::load` 的实际 `zh.tsv` / `en.tsv` / 可选 OpenCC emoji 表进入 shared Registry，按完整内容 SHA-256 与资产名区分代际；相同 key 共享 owner。
- 宿主 filesystem 不暴露原生 fd，故这些资产使用 Registry 管理的 immutable owned bytes，而非绕过宿主 sandbox 强开 std::File 或另造一份假 mmap。
- Registry 同时支持原有原生 mmap 与 portable owned bytes；回收后者计入 cache_freed_bytes，不冒充 unmapped_bytes 或实测 PSS。
- 活跃 actor 持 Arc；hide/trim/background 只撤 cache 引用，不卸载有旧 owner 的资源。portable actor 资产在 hide 时也可撤 cache 引用。
- Android 接入 show/hide/destroy/onTrimMemory（含 RUNNING_CRITICAL）；Harmony 接入 show/hide/inputStop/destroy/onMemoryLevel。

### P1-6：后端 TapFinal ledger 与成对评测

- 新增 `correction_tap_final`，验证 scope/layout、单调序号、单指、末尾 raw offset 与实际字母；合法事件自动启动现有只读 shadow 搜索。
- 有界 collector 只允许单字节 tail append 续接证据；旋转/代际变化、重复 terminal、多指、CANCEL、退格/中间编辑、错 offset/字母和非有限坐标均拒绝或清空，不修改 raw/候选/编辑器/Rime。
- 成对评测按同一输入调用独立 baseline/treatment，显式记录 automatic_rewrite 事件，分别统计原有错误、修复、引入错误、新增自动错改、已有错误改成另一错误；单列 clean 与 clean proper-name 分层。
- 新增自动错改率以 clean cases 为分母；不把 clean_error 冒充新增错改率，也不将性能循环重复次数当成独立质量样本。无设备/独立样本时不宣称统计置信上界过闸。

## 尚未闭环，禁止据此扩大灰度

1. **Rime 原生 `.gram` 与编译词典 owner 尚未迁移。** 当前迁移的是实际 actor 辅助词典资产，不是 librime/octagram 自有映射。另 pin 一份同名文件不能治理其原生工作集，会重复占用内存，故没有用该做法伪装接入。需要原生插件提供 owner/借用边界后迁移。解析后的 actor 索引也仍随 actor 生命周期管理，不是所有缓存都已迁入 Registry。
2. **双端普通键盘 tap 的新布局发布/ack 和 TapFinal producer 尚未接通。** 后端自动 shadow 入口及失效合同有双宿主回归，但现有普通 tap 仍发送旧 spatial_decode；不能把协议新增等同于移动端采集上线。没有凭空生成通用布局代替真实布局，也没有开放 resolver/自动修复候选。
3. **新 HostEditor writer 未放行。** DraftOnly 是当前硬闸门；未来放行必须用新 lease/effect 一次性合同和双端真实 readback 验证，不能重新打开旧 preedit 来绕过。
4. worker 证明了 Core 无事件超时退出；双端 cleanup 的端到端 200ms SLA、ARM64 时延、设备 PSS/deferred bytes 仍须真实构建/设备验收。本轮未运行 Android/Harmony 构建，不把 Rust 测试当成设备证明。

因此本提交是 **Round 2 安全后端增量，不是 P0/P1-4、P1-5、P1-6 全链路验收完成声明**。

## 验证

在 `openless-all/app` 运行：

```sh
cargo test -p openless-core --lib ime
```

结果：**453 passed / 0 failed / 3 ignored**；增加 10 项回归（含四阶段独立 timer、DraftOnly/错误 stamp/取消晚包、真实 PCM gap、portable owner 释放、TapFinal 失效与双宿主 shadow、baseline/treatment 归因）。

另执行 `git diff --check`。未运行 AOCI；未设置或覆盖 CARGO_TARGET_DIR；不执行 git push，只做本地提交。
