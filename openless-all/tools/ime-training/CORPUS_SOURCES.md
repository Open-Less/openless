# IME 训练语料来源与审计缺口

## 现有外部证据

本次只读取已有本地记录，未联网抓取，也未取得新的官方许可原文。

- `/data-win/openless-cache/ime-model-training/r5-corpus/SOURCES.md` 记录实际下载来源、预处理及划分。
- 同目录 `processed/`、`stats.json` 为外部原始证据，不能将其训练文本提交到仓库。
- `/data-win/openless-cache/agent/scratch/ime-corpus/ime-tx-r5-expanded-model-20261221/model-manifest.json` 为现有外部模型记录，不能把模型提交进仓库。

以上路径是既有机器上的定位信息，不是可移植的版本标识。复现时用 README 的本地导入器绑定实际文件及来源 manifest 的完整 SHA-256 和记录数。

## Wikipedia

当前 source 记录声明 `CC BY-SA 4.0`，部分旧工具写作 `CC-BY-SA-4.0`。导入时保留实际 spelling，不能用它证明授权已经审定。真实 corpus artifact 的 `LICENSE_TEXT` 缺失。原始 dump 时间、不可变版本和对应许可版本尚未固定，不能把路径或模型生成日期当成 dump 日期。

既有 SOURCES 指向 `https://dumps.wikimedia.org/zhwiki/latest/zhwiki-latest-pages-articles.xml.bz2`。`latest` 可变，下载为 83,886,080 字节前缀，非完整 dump，不能用完整 dump 校验值认证该前缀。记录称解析完整页 16510，筛选封顶 300 篇，240/30/30 划分，每篇最多 6000 字，仍含模板标记。

既有记录引用 Wikimedia 官方说明 `https://diff.wikimedia.org/2023/06/29/stepping-into-the-future-wikimedia-projects-transition-to-creative-commons-4-0-license/`，并引用 Creative Commons 的迁移说明。这只能定位待核验证据。当前收到的独立审阅还指出 Wikipedia 数据卡引用过 CC BY-SA 3.0 + GFDL，和现有 4.0 声明存在版本冲突。未将此冲突擅自改写为本语料确定采用 3.0 或 4.0。

发布前须从已核验的 Wikimedia 官方条款及许可文本补全下列记录，保留本地副本、官方 URL、取得日期及 SHA-256。

- dump 的实际生成时间、不可变文件名、完整文件或前缀范围与完整 SHA-256，原始 HTTP 元数据如有也保留。
- 对应时间有效的 Terms of Use 版本及生效日期，适用的 CC BY-SA 具体版本，以及是否涉及 GFDL 或其他导入内容例外。
- 页面 URL、page/revision ID、标题与可追溯作者历史链。现有记录声称作者链在 dump 内，尚不能证明派生 JSONL 保留了完整链。
- 署名方式、版权及许可声明、修改说明、许可文本或链接。对适用的改编和再分发落实 ShareAlike 要求，单列模型权重的适用性审查。

这些项目目前是明确未完成的审计项，不得标记 `license_reviewed=true`，不得发布为确定许可的语料或模型。

## OpenAssistant OASST

现有 OASST1/OASST2 数据卡声明 Apache-2.0，SOURCES 另记 OASST1 仓库 LICENSE 原文为 Apache License Version 2.0。发布仍需固定数据集 revision、数据卡及许可文件的本地副本和哈希，按实际适用要求保留版权、许可、修改说明及 NOTICE。

数据卡许可声明不能消除 UGC 风险。用户内容可能包含个人信息、第三方粘贴片段或权利不明内容。现有正则和 labels.pii/toxicity 过滤不能保证清除全部隐私或第三方版权风险，仍需人工抽检、移除机制和第三方内容审查。

既有记录称 OASST2 包含 OASST1 的 3448 条 zh-lang 消息，跨源去重后 OASST1 新增对话为 0，最终标 source=oasst2。653 个对话共 2299 条消息，309 个唯一作者哈希。按 message_tree_id 隔离后 train/val/test 为 518/69/66，对话树交集为 0，**train/test 作者哈希交集为 77**。这是 OASST 对话作者的重合，不能解释为 Wikipedia 作者重合。作者连通分量隔离尝试退化为 652/0/1，因此实际采用对话隔离，不能声称完全作者隔离。该限制必须随评测报告保留。

## 其他扩充来源

`open-chinese/chinese-corpus`、`brightmart/nlp_chinese_corpus` 等仓库的顶层许可不自动覆盖所有子语料。只在逐文件核验实际来源、版本和许可后纳入。研究用途限定或权利不明数据不得因旁置 manifest 自报审核通过而进入发布集合。合成语料也需保留生成来源与权利依据。

所有来源在当前自动流程中保持 `release_ready=false`。完成数据来源、隐私、第三方内容、署名、ShareAlike 和评测审查后，发布审计才可单独作出决定。
