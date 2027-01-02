# Harmony Next-Wave Batch 1 — 本地工程交付

## 范围与基线

- 工作树 `/opt/openless-spare`，分支 `harmony-ime-alignment`，续作起点 `a9d11e5b2`；首次检查工作树干净，没有把此前 289 项回归及已有实现算作本批新增。
- 已阅读建议文档的 F01–F28。本批交付的是下表的**鸿蒙本地工程切片**，不是宣称完成每个 F 工作包的后端、模型、语料、用户研究和设备验收。
- 100% 原生 ArkUI；最低 API 23 不变。不改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`，不改构建/签名脚本及资源 ID 门禁，不在 AttributeModifier 中调用 animation。
- 未执行 git push、AOCI，未在命令中设置或覆写 CARGO_TARGET_DIR；原生构建入口继续尊重调用方的 target 设置。

## 本批落地

| F | 工程切片 | 明确边界 |
|---|---|---|
| F01 | 键盘设置显示真实基础 Rime/事务实验/引擎准备中路径，以及当前字段对剪贴板和个人历史的限制原因 | 不是 B01 新能力协商；未提供的能力不模拟可用、不自动启用 |
| F02 | 复用容量一的帧 mailbox，增加固定容量匿名数字计数（请求/回调应用/合并/取消），设置页可查看 | 回调应用不等于实际像素呈现；不记录输入内容，不声称已测 P95/P99 |
| F03 | 基础候选与 actor 展示明确 source/contentKey/presentationId；提交仍用原 session/generation/lease/revision/native token 或 actor id。跨横条/展开共享身份；拒绝伪造消费范围与过期身份，队列执行时再次验证。相同文本不同来源/原生 index 不合并；同 revision 重排不移动已曝光槽位；撤回项留槽但撤权；actor 原生重复 ID 失去提交权限，glide/prediction 的 literal-adoption 伪 ID 则明确把文本纳入身份，避免合法的多个建议互相折叠 | 当前协议不提供可靠消费范围时显式 -1/-1；不从汉字长度猜 span，也不开放局部重转 |
| F03 | 横条最多 24 项，展开显式分页、每页最多 24 项，支持上一屏/下一屏/显式加载；DOWN 停止横向 fling；新 composition 复位，晚到追加保持当前页。身份合并使用 Set/Map，避免全量候选二重查找 | 这是有界分页而非声称 SDK 虚拟 Grid；未做真机活跃节点、宽度/读屏焦点测量 |
| F04 | 原生 time-mode 触觉配方：普通 7ms、功能 12ms、选择 18ms、锁定 24ms、错误意图 28ms；普通/功能/候选/长按入口接线，45ms 限频，默认关闭；无权限/硬件时视觉降级。关音后的迟到 SoundPool 回调再次检查设置与 generation | 错误意图保留配方，未给所有错误入口接线；不是自定义振幅/商业波形，也没有硬件起振/盲测证据 |
| F08/F12 | 必须经系统 PasteButton 成功回调才能进入安全识别。有限本地规则给验证码、完整 HTTP(S) URL、带明确关键词的快递单号和脱敏预览，最多 3 chip；URL 不去 query、不解码、不联网，单号保前导零、明确未核验；插入为 literal，不喂拼音 decoder | 没有地址字段拆分/物流查询；规则仅为保守启发式，未声称 2000 样本 precision 门槛达标 |
| F08/F12 | 建议仅内存 120s、一次性 ID、固定原 editor/security/queue grant；过期/隐藏/撤权即失效；旧确认框不能消费新建议。OTP 标签不暴露数字；孤立 4–8 位数字按可能短码保守处理、提示核对，均不进历史；历史导入过滤并重写清理 legacy OTP/短码。敏感 source tag 在提取正文前拒绝 | 不承诺清除外部备份/系统剪贴板；脱敏只是规则辅助，必须预览，不是完整匿名化保证 |
| F08/F09 | 冷启动不再读取 clipboard_history；正常字段实际打开/粘贴时才懒加载，等待前一持久化队列后再次校验 grant、字段与读取代次；敏感/未知字段不展示个人记录。原默认后台读取为 0 的资源开关保留 | 不把既有 30 条基础历史和 20 条 actor 会话历史混称一个容量，也不声称解决整个引擎冷启动/256 操作回放 |
| F08 | 删除/清空本地历史使用原生二次确认，固定目标 ID 集合与前端 owner；取消/过期 owner 不删除，不会清空确认后新增的记录 | 不清系统剪贴板；持久化失败仍按既有错误路径报告 |
| F10 | 草稿首尾/方向入口有语义标签；最多创建光标附近 32 个字符组按钮，长句不构造千字按钮树。常见组合音标、扩展汉字、emoji modifier/ZWJ/旗帜保留 actor code-point 边界；方向步进在 actor 串行队列内读取最新游标，避免快速连按丢步 | 非完整 UAX #29 分词器；不提供基于平均字宽的假 shaping 命中，不宣称放大镜/连续选择/宿主选区能力完成 |
| F15 | 符号页频率结果在本次打开期间冻结，下次离开/打开才采用；原有按住目标保护和确认后频率逻辑保留 | 不改禁改手势文件，不增加宿主语法补全/配对删除 |
| F17 | 常用语按最近明确选择提供本进程快捷复用、去重与固定容量；只在下一次打开后排序，不作为学习成功或上屏成功确认 | 不执行脚本，不自动读联系人/位置；未新增自定义变量模板引擎或个人词库同步 |
| F18/F19 | 本次高对比阅读配方覆盖主字符键/提示、候选和草稿定位；黑白文字/表面、强边框，候选保留非颜色序号/来源。新增分页/定位/常用语入口补语义标签与不依赖滑动的按钮 | 不是全应用每个面板 Token 全覆盖；未声称 API 23 真机读屏 20 任务或 2 倍字体全面验收 |
| F18/F20 | 本次减少动态效果将面板声明式动画降为 0、按压缩放停用，手写淡出不再自行调帧，并关闭本批触觉；隐藏仍沿用原有 cancel/trim/声音释放链路，新增建议 timer 同步清理 | 不宣称温升/电量调度、10 分钟零唤醒和能耗下降目标已实测 |

### Writer 与隐私不变量

- 基础路径保留原 restricted grant、composition 确认→host write→ack→literal clipboard 的授权链。
- actor 路径的安全建议只交给当前 actor 的 `insertLiteral`，不回退旧 host writer；有待确认草稿时明确提示并保留建议至到期，不盲目混写。
- 候选 UI identity 不是提交授权，actor 原生 id/revision、基础 native token 和原队列的再次验证仍是最终授权链。
- 保留范围删除、全文回删、缺少 rich-text/range 证明时的 fail-closed 和 Unknown 禁止盲重试；没有为体验重新打开危险路径。

## F01–F28 其余范围处置

- **F05**：沿用已审计 owner/Cancel/迟到 timer 保护；本批仅补候选 DOWN 停 fling，不重写三个禁改文件，也不声称新增完整共享仲裁 golden。
- **F06/F11**：可靠 raw/display shaping、消费 span、segment lock 和局部重转依赖 B02/B10/原生协议，不能用字符宽度或汉字长度伪造。已有显式原样上屏与草稿安全动作保留。
- **F07**：已有草稿确认、Unknown 和安全门控保留；新 DraftOnly 协议跨分支接线不在本批冒充完成。
- **F13/F14**：涉及禁改 PanelLayout 及窗口/折叠设备矩阵，保留已有实现、不扩大改动。
- **F16**：完整语义索引/变体/glyph 验证需要许可数据及平台测量；已有颜文字面板不冒充新 Emoji 搜索实现。
- **F21**：B24 统一识别接口/模型并未提供，不用前端绘制改造冒充识别质量对齐。
- **F22/F23**：继续保留既有模式隔离、字段/enter 安全策略；新的滑行能力及版本化场景策略依赖 B25/B08，不以包名猜测或 UI 假开关替代。
- **F24–F28**：原报告列为 P2，不作为本次 P0/P1 承诺；其中剪贴板预览/安全确认复用了 F25 的合理安全原则，但没有宣称实现宿主分段粘贴、主题包或跨端同步。

## 本地验证

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**309 passed / 0 failed / 0 skipped**（基线 289，新增 20 个运行时/策略用例；旧测试只更新有意改变的契约并保留原断言覆盖）。
- 补充执行实际 ArkTS 的 InputClient port、contacts/system data、privacy bypass、voice privacy、remote microphone 5 个 CJS 回归：通过。
- 严格 TypeScript 编译后的 actor controller、backend parity（20 shared faults）、phrase catalog CJS：通过；speech preedit 10 个故障用例：通过。真实 native C ABI 的 live-controller/speech-draft 集成套件需要单独的宿主库，不冒充本批已运行。
- `devecocli check lint .../entry/src/main/ets --format json`：**0 errors / 134 warnings**，未关闭规则。最终源码报告 `/tmp/next-wave-lint-final309.json`；全量 Node 日志 `/tmp/next-wave-node-final309.log`。
- 仓库原生 Rust/Rime→ArkTS `assembleHap`：已完成成功构建及本地 debug 签名；首次构建发现 Button 不支持 Text 的 maxLines 属性，已按 SDK API 10 的 `labelStyle` 修正，并重新通过原生编译。
- `verify-harmony-resource-ids.py`：**75 references match restool**，保留并实际执行签名前门禁。最终补充安全处理后再次全流程构建/校验，不验证旧 staging 副本。
- `verify-harmony-hap.sh`：本地 debug HAP 签名验证通过。
- `audit-harmony-ipc.mjs --check`、`git diff --check`：通过。IPC 仍为既有 112/210 wired，未伪造其余能力。
- API 声明核对：time-mode `vibrator.startVibration` API 9、`Button.labelStyle` API 10、`Scroller.fling` API 12，均低于 23；新增原生 Dialog/状态/颜色/边框使用既有基础接口；未提高 min API。
- 没有设备安装/读屏/触觉偏好/冷启动/像素呈现/功耗验收。Linux 官方 compat 扫描不支持，不把本地 lint、TypeScript 或 HAP 编译等同于 API 23 真机认证。

产物：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`。

最终构建日志 `/tmp/next-wave-build-release.log`：`BUILD SUCCESSFUL in 31 s 227 ms`；staging 全部 `.ets`/`.ts` 与源码逐文件比对一致。签名前及最终复核均通过 75 项资源 ID 引用校验；最终 HAP SHA-256：`93ef98faa959987b51269f8c48032bcb94ef7e834c7540aa6c885e8a324c7348`。

**交付只做本地提交，不执行 git push；由协调者统一推 PR #1276。**
