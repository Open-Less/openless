# IME 训练语料来源

## 当前来源

`fetch_wikipedia.py` 从中文 Wikipedia MediaWiki API 获取随机条目正文，按 JSONL 写入以下字段：

```json
{"text":"...","source":"zh-wikipedia","license":"CC-BY-SA-4.0","split":"train"}
```

中文 Wikipedia 内容采用 CC BY-SA 4.0。模型发布时必须保留来源和许可证说明，并遵守署名、相同方式共享以及许可证文本要求。该语料适合训练和回归验证的 bootstrap 版本，不能单独代表手机输入法真实用户语言分布。

## 推荐扩展来源

| 来源 | 许可证口径 | 用途 | 使用要求 |
|---|---|---|---|
| 中文 Wikipedia | CC BY-SA 4.0 | 通用长句和知识文本 | 发布模型保留署名和许可证 |
| open-chinese/chinese-corpus | 以仓库当前 LICENSE 为准 | 通用中文训练和验证 | 下载时固化 commit、LICENSE 和来源字段 |
| brightmart/nlp_chinese_corpus | 以仓库当前 LICENSE 为准 | 新闻和通用中文补充 | 商业发布前逐文件核对许可证 |
| 自有合成语料 | 项目自有 | 边界、隐私和安全回归 | 标记为 synthetic，不能替代自然语料 |

仓库数据集的许可证可能随版本或子目录变化。训练脚本必须保留每条记录的 `source`、`license` 和 `split`，不能只在 README 中写一个总许可证。

## 训练命令

```sh
python3 tools/ime-training/fetch_wikipedia.py \
  /path/to/corpus/wiki.jsonl --pages 500

python3 tools/ime-training/train_streaming_olzhng1.py \
  --source local:/path/to/corpus/wiki.jsonl \
  --out-dir /path/to/models/wiki \
  --eval-corpus /path/to/corpus/eval.jsonl \
  --vocab-min 2
```

模型发布前必须将以下信息写入 release manifest：

- 数据集 URL、commit 或抓取日期
- 每个来源的许可证文本和版权声明位置
- 训练、验证、测试划分规则
- 文档去重规则
- 记录数、字符数和词表大小
- `char-3gram.olzhng1`、`word-3gram.olzhng1` 的 SHA-256
- Recall@1/5/10、MRR、长句稳定性和 feature missingness

当前工作树只保留训练工具和来源说明。下载语料和生成模型放在外部 scratch 或发布资产目录，不直接提交到源码仓库。
