# PR #1276：剩余差距报告的鸿蒙本地工程切片

## 基线与约束

- 输入报告：`openless-ime-remaining-gaps.md`（brain `b13723c4-64eb-44cc-9785-a5073cc40099`）。本轮起点 `dd1fc813f`，分支 `harmony-ime-alignment`，工作树最初干净。
- 网络恢复检查时，harness 已将本轮实现保存为本地提交 `ef39c74e0`（`[pi] Work in progress`）；本记录另做收尾提交，不改写已有提交。
- 仅原生 ArkUI/ArkTS，API 23 最低版本和原生构建链不变。没有修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`，没有新增 AttributeModifier animation 调用，没有恢复“常用语”或展开区“常用符号”。
- 未执行 push、AOCI，未设置或覆写 `CARGO_TARGET_DIR`。资源 ID 签名前门禁原样保留并实际执行。

## 本轮新增

| 差距 | 已交付的本地前端层 | 不宣称完成的部分 |
|---|---|---|
| **G13** | 已授权且启用音效的字段，在设置快照完成后静默预热 SoundPool；冷键仅触发加载，不等待、也不在加载完成后补响，100 次冷键共用一次加载。暖键直接派发。继续保留 editor generation、权限守卫、撤权/隐藏释放与迟到加载代际保护。加载超时不发布 ready，失败可重新加载。 | 不等于硬件低延迟测量；不绕过系统音量，不宣称实现系统勿扰状态读取或 LRA/ERM 能力识别。 |
| **G13 / G20** | 本次“轻柔/标准/清晰”舒适度配方，同时调整音量及触觉时长；候选/功能/普通键仍区分意图，保留触觉 45ms 限频、默认关闭、减少动态效果时关闭触觉。切配方不擅自打开音效/触觉，音效失败不影响 writer。 | 是用户舒适度档位，不是执行器校准、自定义波形或真机盲测。配方保持本进程，不新增个人数据持久化。 |
| **G08 / G09** | 混合草稿的空格、Tab、换行提供只读展示提示；保留大小写、URL、原文本及 actor 码点索引，展示符号不传给 writer。Emoji subdivision flag 的 tag 字符/终止符与旗帜保持同组，ZWNJ 附随前组，继承已有 ZWJ、肤色、国旗、VS、组合符边界处理。 | 不新增语义 Emoji 模型，不将有限字符组规则宣称完整 UAX #29，也不宣称已经生成中英整句联合候选。保护范围为本地草稿，不冒充所有宿主的 grapheme 删除。 |
| **G10 / G15 / G20** | 长句草稿增加前/后 16 字符组移动、明确码点位置提示及读屏标签；继续只绘制游标附近最多 32 个字符组。移动复用 actor 串行队列，仍以最新游标执行，文档版本变化沿用清理/刷新防线。 | 不是宿主光标放大镜、连续选区或 segment 局部重转；不伪造 raw/display/host 消费 span，不放开 Unknown 危险替换。 |
| **G23 / G25 / G28** | 容量固定为 6 桶的匿名帧回调等待账本（≤4/8/16/32/100/>100ms）；记录第一次排队至实际回调的 CPU 等待，合并只计一次、取消不计、时钟回退丢弃、计数饱和、防御性快照。现有诊断入口显示基础/actor 分桶与音效请求/派发/冷态跳过/失败计数。 | 全部仅内存数字，没有文本、候选、音频、事件 ID 或持久时间戳，不上传。帧回调不等于像素呈现，音效派发不等于硬件发声；不是首帧/engine-ready/PSS/120Hz 的真机验收。音效计数随当前音池 owner 生命周期。 |

## 其余条目的适用性处置

本轮不以“新增前端入口”冒充算法、资源、协议或设备验收；也不重复实现已有安全底座。

- **G01/G02/G03**：训练、授权数据、真实 native 质量与触点联合收益依赖后端/资源/设备，未新增模型或伪造评测。
- **G04/G05/G06/G07**：离线 ASR、双识别器、词级滑行及连写/叠写依赖模型/协议，沿用现有能力和安全降级，不加假可用开关。
- **G08/G09/G10/G13/G15**：新增范围见上表，模型联合候选、完整 Unicode、局部重转和宿主放大镜仍明确未闭环。
- **G11/G12/G14**：词包/方音/多方案质量和 IME dataset E2EE 同步不由前端单独兑现；未改变学习/删除或同步语义。
- **G16/G18**：复用既有受字段权限约束的本地剪贴板分类、显式系统粘贴授权、短预览、120s TTL、一次性 grant 和撤权清理，不扩大系统数据读取。
- **G17**：保留既有候选身份、稳定槽、24 项分页、DOWN 冻结/停止 fling、队列执行时再验证；未因展示提示改动提交 token 或消费范围。
- **G19**：窗口几何需要设备矩阵且涉及禁改边界，本轮不动窗口/布局 owner。
- **G20**：新增定位/配方语义标签，沿用高对比/减弱动态效果；未宣称读屏全任务和大字体真机验收。
- **G21**：Android .so 合流不适用此鸿蒙前端工作树；本轮实际构建了鸿蒙 native→ArkTS→签名 HAP，但没有运行态手机 capabilities，不当作跨端同包验收。
- **G22**：保留默认保守及真实路径说明，不自动开启学习、联网、触觉或实验 writer。
- **G23/G24/G25/G26**：仅补充上述本地匿名观测，原生构建和故障回归不替代手机冷启动、PSS、功耗、宿主/120Hz 矩阵。
- **G27/G28**：保留资源/签名/删除门禁和匿名诊断；没有虚构线上灰度、跨设备墓碑和恢复测试。
- **G29/G30**：硬件键盘和智能辅助的真实效果依赖宿主/协议/模型；不新增争抢焦点的快捷动作或扩大云上下文授权。

## 最终验证

针对最终实现源码（不是旧 staging）：

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**349 passed，0 failed，0 skipped**。新增 5 个具名策略回归，并扩展实际 KeySound 运行时回归，覆盖冷键洪峰、静默预热、暖键同步派发、撤权/代际、exactly-once 释放、混输码点、tag 旗帜、空白展示和匿名桶边界。
- 额外实际 ArkTS CJS 回归：`test-ime-native-port`、`test-ime-system-data`、`test-ime-privacy-bypasses`、`test-voice-privacy`、`test-remote-microphone` **全部通过**。
- `devecocli check lint .../entry/src/main/ets --format json`：**0 errors / 128 warnings**，不关闭规则。日志 `/tmp/gaps-lint-final.log`，报告 `/tmp/gaps-lint-final.json`。
- `bash openless-all/harmony/scripts/build-harmony-app.sh`：Rust/Rime→原生 ArkTS `assembleHap` **BUILD SUCCESSFUL in 29 s 146 ms**，本地 debug 签名成功。日志 `/tmp/gaps-build-final.log`。
- 原构建链签名前资源门禁及最终独立复核：**76 references match restool**。
- `verify-harmony-hap.sh`：**signature verified**。
- 源码与实际构建 staging 的 **106 个 `.ets`/`.ts` 文件逐字节一致**。
- `audit-harmony-ipc.mjs --check`：通过（仍为既有 112/210 wired，没有伪称全部能力）。
- `git diff dd1fc813f HEAD --check` 及工作树 `git diff --check`：通过；基线至实现提交的文件清单确认三个禁改文件均未改动。

产物：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`

SHA-256：`d6164d659f0a97c1d6881a2ec8d0cc455d7dbb04eb665a4cc125eefb611b3df4`

**交付等级是本地工程实现/回归/原生编译包，不是 30 项差距全部闭环或真机体验认证。仅本地提交，由协调者统一推 PR #1276。**
