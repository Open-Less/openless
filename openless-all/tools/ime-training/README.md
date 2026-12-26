# OpenLess IME training pipeline

训练在 Rust runtime 外执行。仓库仅存工具、测试及来源说明。原始文本、预处理文本、模型、评测产物均放外部 scratch，不提交到仓库。当前模型为 bootstrap，所有自动生成的 manifest 都必须保持 `release_ready=false`。来源声明和哈希校验不能代替许可审查。

## 离线、可复现的扩充流程

只使用已取得的本地 source 和人工核对过的 split manifest。此流程不调用 `fetch_wikipedia.py`，不使用 trainer 的 `hf:` 下载接口。旧随机 Wikipedia API 抓取不能复现固定快照，也不能据字段推定所有正文采用同一许可版本。实际证据缺口见 [CORPUS_SOURCES.md](CORPUS_SOURCES.md)。

先人工比对来源记录、原文件、逐文件计数和 SHA-256，固定 manifest 文件的 SHA-256。将下面结构保存到外部目录。输入路径必须相对于 manifest 所在目录，拒绝绝对路径、任何 `..` 路径分量及 resolve 后通过符号链接逃出该目录的路径，允许每个 split 多个文件。`records` 为 JSONL 物理记录数，每行必须是一个有效对象，不允许空行。每行须含 `text`、`source`、`license`，已有 `split` 必须匹配 manifest，`val` 可映射为 `validation`。

```json
{
  "files": [
    {"path": "processed/train.jsonl", "split": "train", "sha256": "<64 hex>", "records": 518},
    {"path": "processed/val.jsonl", "split": "validation", "sha256": "<64 hex>", "records": 69},
    {"path": "processed/test.jsonl", "split": "test", "sha256": "<64 hex>", "records": 66}
  ],
  "provenance": {
    "source_record": "SOURCES.md with separately recorded SHA256",
    "license_claim": "preserve exact source claim per row",
    "LICENSE_TEXT": "missing",
    "dump_timestamp": "unresolved",
    "license_version_conflict": "unresolved"
  }
}
```

示例记录数仅演示格式，必须换成实际文件核验值。额外来源证据字段原样嵌入输出 `source_manifest_claims`，它们仍然是来源声明。manifest 的固定哈希应来自独立审计记录，单纯对未知 manifest 即时计算哈希不会使它可信。

从 `openless-all` 目录执行，先将 `SOURCE_MANIFEST_SHA256` 设置为独立核验的固定值。

```sh
python3 tools/ime-training/import_verified_corpus.py \
  --manifest /external/corpus/verified-splits.json \
  --manifest-sha256 "$SOURCE_MANIFEST_SHA256" \
  --out-dir /external/prepared/run-1
python3 tools/ime-training/train_streaming_olzhng1.py \
  --source local:/external/prepared/run-1/train.jsonl \
  --out-dir /external/models/run-1 \
  --eval-corpus /external/prepared/run-1/validation.jsonl \
  --vocab-min 3 --max-ngrams 500000
python3 -m unittest discover -s tools/ime-training -p 'test_*.py'
```

导入拒绝覆盖输出目录。输入 manifest 一次读取为 bytes，对同一 bytes 校验 SHA-256 并解析 JSON，再逐文件校验 SHA-256 和记录数，保留原行元数据及原 license claim。正文执行 NFC、空白折叠和 `prepare_corpus.clean`，新增正文 SHA-256。跨 split 的规范化重复正文使导入失败，不静默挪动或删除 held-out 行。同 split 重复保留，包括同 split 不同文件间的重复。输出每个 split 的 `records` 包含所有行，`duplicate_records` 为规范化正文首次出现后重复行数，`unique_documents` 为不同规范化正文数，满足 `records = duplicate_records + unique_documents`。输出 manifest 绑定输入路径、split、哈希、计数，以及输出文件哈希和计数。任一校验失败不发布输出目录。规范化并不构成隐私清洗、WikiExtractor 解析、近重复检测或作者隔离。

`prepare_corpus.py` 适合尚无冻结划分的新语料探索，会去重并按正文哈希生成缺省 split。已核验 train/val/test 必须使用上述导入器，禁止重新随机切分。对话树、页面修订链及近重复隔离需在源 manifest 审核阶段另行验证。

## 训练配置和评测边界

Trainer 仅训练 `split=train` 行。validation 仅用于迭代，test 冻结到最终报告，不能传给 `--source`。扩充 train 时固定原 validation/test 的输入及规范化输出 SHA-256。改变规范化、split、对话抽样或 held-out 文本会建立新的评测基线。

默认 `--max-ngrams 500000` 限制 n-gram 类型计数，中文 bigram 类型另有 1,000,000 上限。遇到容量错误先记录峰值 RSS、主机内存和失败配置，再显式调整，例如 `--max-ngrams 1000000`。现有外部 r5 模型 manifest 记录 `max_ngrams=1000000`，训练 source 标记 `manifest_missing=true`，不能倒推它已经经过新导入器验证，也不能把新旧分数差归因于单一参数。该参数不会提高 bigram 上限。保留命令、git commit、Python/依赖版本、日志、耗时、内存、vocab-min 及模型 SHA-256。不要通过重切 validation/test 绕过容量限制。

`model-manifest.json` 记录模型哈希、大小、参数、评测以及实际本地输入文件 SHA-256 和记录数，旁置 manifest 仅作为未认证证据附带。即使旁置文件自报 `license_reviewed=true`，模型仍输出 `license_review_claim=unreviewed`。本地目录输入的证据粒度较粗，审计流程应使用明确的单文件路径。

```sh
python3 tools/ime-training/evaluate_models.py --help
```

最终评测需另行固定评测脚本版本、模型和 test SHA-256、样本数、任务定义及配置。字符语言模型分数与真实输入法 Recall@10/20/50、MRR、NDCG@6、纠错率、短词可见性、英文实体召回、长前缀稳定性及 feature missingness 分别报告。不同 corpus/split、过滤规则、字符截断、采样、词表、评测器或任务上的分数不可直接横向比较。共享作者及近重复可能使 held-out 指标偏乐观。bootstrap 指标不构成移动设备性能或发布许可证明。
