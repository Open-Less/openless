# 专为构建而生 1.4.0 评测

评测集位于 `openless-all/app/crates/openless-core/tests/fixtures/intent-reconstruction-evaluation.json`，共 16 条虚构中文口述或选区草稿。每条包含必须保留、必须删除和结构要求；这些是语义评审要点，不是逐字匹配答案。未使用用户录音，也没有预填或编造模型输出。

## 离线生成并排记录

在 `openless-all/app/` 执行：

```sh
node scripts/intent-style-comparison.mjs --template /tmp/intent-comparison.json /tmp/intent-comparison.md
```

生成的两列输出均明确标记待真实调用。记录文件拒绝覆盖已有文件。也可以把通过应用取得的结果填到 JSON 中各样例的 `old`、`new` 对象，再用下面的命令生成 Markdown：

```sh
node scripts/intent-style-comparison.mjs /tmp/intent-comparison.json /tmp/intent-comparison-reviewed.md
```

结果对象使用 `{"text":"最终正文","sourceText":"翻译前源文或 null","elapsedMs":123}`。失败时使用 `{"errorCode":"Provider"}`。离线渲染器不发请求、不读取凭据。

## 本任务的真实对照范围

唯一真实入口为默认 ignored 的 `intent_style_tests::intent_live_configured_channel_comparison`，
只允许下方已授权官方 DeepSeek 配置、1.3.0 与 1.4.0，不接受另一个模型或本机渠道导出。
生产组装、选区封套、翻译解析与兜底保持共用；测试独立作用域在共同实际发送边界计数，
拒绝第 37 次 send，首个错误停止，无生产重试。隔离客户端禁重定向、协议重试与连接池
复用；正常产品和旧 style/diagnostic/search 的路径不变。

本项目禁止本机 Cargo/编译。不要手工复制用户密钥或直接运行 ignored 测试；仅由协调者
在 B1–B3 重审及目标云端 mock 门禁通过后，使用下方锁定来源与收件人的唯一手动模式。
32 主请求加最多 4 翻译兜底是上限；安全证据另给实际 attemptedSends/fallbackSends。
只有正常结束并写出 final 计数才可确证；超时、信号中止或不完整报告均记 unknown，
不能用 32/36 常量当实际请求数，也不能无证据重跑。

## 在应用内手工对照

OAuth 渠道或不希望复制凭据时，在风格设置建立两个临时自定义风格，分别粘贴不可变 `releases/intent-reconstruction-1.0.0.json` 的 `prompt` / `selectionPrompt` 与新版 `intent-reconstruction-v1.json` 的对应字段。另行对比 1.3.0 时使用 `releases/intent-reconstruction-1.3.0.md`。不要直接导入带官方来源的旧包，以免启动迁移把基线升级。

保持同一个已经配置的渠道、模型、思考开关、语言及热词；关闭上下文历史，记录这些设置。依次将样例作为普通润色、按风格润色后翻译或选区润色输入；翻译目标用样例的 `targetLanguage`，有 `instruction` 的选区走独立编辑指令。每条在两版各处理一次，将真实结果填入离线记录，不将语音重新识别的随机差异混入文本重构比较。

逐条检查信息是否遗漏、撤销是否生效、是否重复归组、层级与编号是否合理、专名数字是否保留、是否新增要求或代答。给每条记录通过 / 不通过和具体偏差；失败后可以修改提示词，但不能覆盖已有对照证据。最终效果由用户判断。渠道是否返回缓存读取和推理用量，仍须通过应用的用量账本另行检查；该并排记录不代替缓存或计费测量。

## 版本与迁移设计

运行版此前已是 1.3.0，所以本次递增为 1.4.0，而非回退至 1.1.0。主 JSON 的两个作者槽和共享 Markdown 内容一致，运行时仅追加一次全局口述撤回规则。稳定正文不包含热词占位符，组装器在正文之后追加可变热词和上下文，不向存储回写动态数据。

1.0.0 JSON 与 1.3.0 共享正文保存在 `src/builtin_styles/releases/`，1.1.0 和 1.2.0 仍用原有确定性变换还原。存储加载与云端快照规范化均按“来源 ID + 作者 + 版本 + 所有可编辑行为字段的精确匹配”认定已发布版本，再原位升至 1.4.0。改名、启用状态、本地 ID、选择和应用 / 类别绑定保持不变；提示词、选区提示词、VoiceEdit、示例、模式、模型建议或来源等被改写的包不覆盖。原来的 1.1 投影 fixture 不改写历史，另加 1.4 投影 fixture 验证新版。

本次不改变模型、思考强度、渠道参数、翻译协议或自定义风格的独立提示槽。自动测试验证提示词和请求契约；语义质量、实际缓存命中、计费和延迟需要获准后的真实对照。
