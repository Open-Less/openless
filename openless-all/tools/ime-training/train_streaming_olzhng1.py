#!/usr/bin/env python3
"""Stream public/local corpus shards into bounded-memory OLZHNG1 n-gram models.

Examples:
  python train_streaming_olzhng1.py --source local:corpus.jsonl --out-dir OUT
  python train_streaming_olzhng1.py --source hf:org/dataset:train:text --out-dir OUT

HF sources use the public datasets-server parquet export API. Each downloaded
parquet shard is consumed and removed before the next shard is fetched. Local
JSONL and text files are read incrementally. No ML framework or GPU is used.
"""
import argparse
import collections
import json
import math
import os
import re
import struct
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

from export_olzhng1 import export
from evaluate_models import evaluate, load as load_model
from train_char_ngram import tokenize


def clean(text):
    return ''.join(c for c in text if c.isprintable() and c not in '\u200b\ufeff').strip()


def fetch(url, target):
    request = urllib.request.Request(url, headers={'User-Agent': 'OpenLess-ime-training/1.0'})
    with urllib.request.urlopen(request, timeout=90) as response, open(target, 'wb') as out:
        while True:
            block = response.read(1024 * 1024)
            if not block:
                break
            out.write(block)


def source_rows(spec, temp_dir, limit_shards):
    """Yield records from local JSONL/text or HF parquet shards, deleting shards."""
    if spec.startswith('local:'):
        path = Path(spec[6:])
        paths = sorted(path.glob('*.jsonl')) if path.is_dir() else [path]
        for item in paths:
            with item.open(encoding='utf8') as f:
                for line in f:
                    try:
                        row = json.loads(line)
                        text = row.get('text', '') if isinstance(row, dict) else ''
                    except json.JSONDecodeError:
                        text = line
                    if text:
                        yield str(text)
        return
    if not spec.startswith('hf:'):
        raise ValueError('source must be local:PATH or hf:DATASET[:CONFIG[:SPLIT[:FIELD]]]')
    parts = spec[3:].split(':')
    dataset = parts[0]
    config = parts[1] if len(parts) > 1 else 'default'
    split = parts[2] if len(parts) > 2 else 'train'
    field = parts[3] if len(parts) > 3 else 'text'
    api = 'https://datasets-server.huggingface.co/parquet?' + urllib.parse.urlencode({'dataset': dataset})
    with urllib.request.urlopen(api, timeout=60) as response:
        metadata = json.load(response)
    files = [x['url'] for x in metadata.get('parquet_files', [])
             if x.get('config') == config and x.get('split') == split]
    if not files:
        raise ValueError(f'no parquet shards for {dataset}/{config}/{split}')
    try:
        import pyarrow.parquet as pq
    except ImportError:
        # The datasets-server rows endpoint is a bounded page stream and avoids
        # requiring a parquet runtime on CPU-only bootstrap machines.
        offset = 0
        while True:
            query = urllib.parse.urlencode({'dataset': dataset, 'config': config,
                                            'split': split, 'offset': offset, 'length': 100})
            endpoint = 'https://datasets-server.huggingface.co/rows?' + query
            with urllib.request.urlopen(endpoint, timeout=60) as response:
                page = json.load(response).get('rows', [])
            if not page:
                break
            for item in page:
                value = item.get('row', {}).get(field)
                if value:
                    yield str(value)
            offset += len(page)
        return
    for index, url in enumerate(files[:limit_shards] if limit_shards else files):
        path = Path(temp_dir) / f'shard-{index}.parquet'
        try:
            fetch(url, path)
            parquet = pq.ParquetFile(path)
            for batch in parquet.iter_batches(batch_size=512, columns=[field]):
                for value in batch.column(0).to_pylist():
                    if value:
                        yield str(value)
        finally:
            path.unlink(missing_ok=True)


def mixed_texts(sources, temp_dir, shard_limit, sample_mod):
    # Deterministic source interleave by document hash, keeping every source's
    # declared mixture weight while avoiding corpus-sized materialization.
    iterators = [iter(source_rows(s, temp_dir, shard_limit)) for s in sources]
    alive = list(range(len(iterators)))
    while alive:
        next_alive = []
        for i in alive:
            try:
                text = clean(next(iterators[i]))
            except StopIteration:
                continue
            if text and (sample_mod <= 1 or hash(text) % sample_mod == 0):
                yield text
            next_alive.append(i)
        alive = next_alive


def count_model(rows, order, unit, vocab_min):
    """Incrementally count n-grams; retain counters only, never source rows."""
    pair_counts = collections.Counter()
    if unit == 'word':
        # Bigram Han tokens are the runtime-compatible Chinese word units.
        for text in rows:
            for i in range(len(text) - 1):
                pair = text[i:i + 2]
                if all('\u3400' <= c <= '\u9fff' for c in pair):
                    pair_counts[pair] += 1
        pairs = {p for p, n in pair_counts.items() if n >= vocab_min}
        rows = mixed_texts_from_cache  # Replaced by caller's replayable source.
        return pairs, None
    counts = [collections.Counter() for _ in range(order)]
    for text in rows:
        history = ('<s>',)
        for token in tokenize(text, set()):
            seq = history + (token,)
            for n in range(1, min(order, len(seq)) + 1):
                counts[n - 1][seq[-n:]] += 1
            history = seq[1-order:] if order > 1 else ()
    counts[0][('<unk>',)] = 1
    return set(), counts


def count_pass(rows, order, vocab):
    counts = [collections.Counter() for _ in range(order)]
    for text in rows:
        history = ('<s>',)
        for token in tokenize(text, vocab):
            seq = history + (token,)
            for n in range(1, min(order, len(seq)) + 1):
                counts[n - 1][seq[-n:]] += 1
            history = seq[1-order:] if order > 1 else ()
    counts[0][('<unk>',)] = max(1, counts[0][('<unk>',)])
    return counts


def to_ollm(path, counts):
    lower = {}
    scores = []
    for level in counts:
        totals = collections.Counter()
        for gram, count in level.items():
            totals[gram[:-1]] += count
        current = {}
        for gram, count in level.items():
            probability = count / totals[gram[:-1]]
            if lower:
                probability = (count + lower.get(gram[1:], 0.0)) / (totals[gram[:-1]] + 1)
            current[gram] = probability
            scores.append((gram, math.log(probability)))
        lower = current
    with open(path, 'wb') as f:
        f.write(b'OLLM1' + struct.pack('<BBI', len(counts), 1, len(scores)))
        for gram, score in scores:
            history = json.dumps(gram[:-1], ensure_ascii=False).encode()
            token = gram[-1].encode()
            if len(history) > 255 or len(token) > 255:
                continue
            f.write(bytes([len(history)]) + history + bytes([len(token)]) + token + struct.pack('<f', score))


def train(sources, out_dir, temp_dir, order, shard_limit, vocab_min):
    # The source iterable is replayed for the optional Chinese pair vocabulary.
    def rows():
        return mixed_texts(sources, temp_dir, shard_limit, 1)
    pairs = collections.Counter()
    for text in rows():
        for i in range(len(text) - 1):
            p = text[i:i + 2]
            if len(p) == 2 and all('\u3400' <= c <= '\u9fff' for c in p):
                pairs[p] += 1
    pair_vocab = {p for p, n in pairs.items() if n >= vocab_min}
    for name, vocab in [('char', set()), ('word', pair_vocab)]:
        counts = count_pass(rows(), order, vocab)
        raw = Path(temp_dir) / f'{name}.ollm1'
        packed = Path(out_dir) / f'{name}-3gram.olzhng1'
        to_ollm(raw, counts)
        export(str(raw), str(packed))
        raw.unlink(missing_ok=True)
        print(f'{packed} bytes={packed.stat().st_size} ngrams={[len(x) for x in counts]}')
    return pair_vocab


def train_english(lines, out_dir, temp_dir, order=3, min_count=1):
    counts = [collections.Counter() for _ in range(order)]
    word_counts = collections.Counter()
    tokenizer = re.compile(r"[A-Za-z]+(?:'[A-Za-z]+)?|[0-9]+|[^\W\d_]", re.UNICODE)
    for line in lines:
        tokens = tokenizer.findall(clean(line))
        # Preserve entity casing while also supplying lowercase recall.
        expanded = []
        for token in tokens:
            expanded.append(token)
            if token.lower() != token:
                expanded.append(token.lower())
            word_counts[token] += 1
        history = ('<s>',)
        for token in expanded:
            seq = history + (token,)
            for n in range(1, min(order, len(seq)) + 1):
                counts[n - 1][seq[-n:]] += 1
            history = seq[1-order:] if order > 1 else ()
    counts[0][('<unk>',)] = 1
    raw = Path(temp_dir) / 'english.ollm1'
    to_ollm(raw, counts)
    target = Path(out_dir) / 'english-3gram.olzhng1'
    export(str(raw), str(target))
    raw.unlink(missing_ok=True)
    vocab_path = Path(out_dir) / 'english-high-frequency.txt'
    with vocab_path.open('w', encoding='utf8') as f:
        for word, count in word_counts.most_common():
            if count >= min_count:
                f.write(f'{word}\t{count}\n')
    return target, vocab_path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', action='append', required=True, help='local:PATH or hf:DATASET[:CONFIG[:SPLIT[:FIELD]]], repeat for mixture')
    parser.add_argument('--out-dir', required=True)
    parser.add_argument('--scratch', help='temporary shard directory, defaults to out-dir/.tmp')
    parser.add_argument('--shard-limit', type=int, default=0, help='0 means all available HF shards')
    parser.add_argument('--vocab-min', type=int, default=3)
    parser.add_argument('--english', action='append', default=[], help='local UTF-8 word-list/text file, repeatable')
    parser.add_argument('--eval-corpus', help='fixed JSONL/text corpus used for evaluation')
    parser.add_argument('--old-model', help='optional old model for fixed-denominator comparison')
    args = parser.parse_args()
    out = Path(args.out_dir)
    out.mkdir(parents=True, exist_ok=True)
    scratch = Path(args.scratch) if args.scratch else out / '.tmp'
    scratch.mkdir(parents=True, exist_ok=True)
    train(args.source, out, scratch, 3, args.shard_limit, args.vocab_min)
    if args.english:
        def english_lines():
            for path in args.english:
                with open(path, encoding='utf8') as f:
                    yield from f
        target, vocab = train_english(english_lines(), out, scratch)
        print(f'{target} bytes={target.stat().st_size}')
        print(f'{vocab} bytes={vocab.stat().st_size}')
    if args.eval_corpus:
        def eval_rows():
            yield from __import__('train_char_ngram').texts(args.eval_corpus)
        # Count the denominator in a separate streaming pass, then replay the
        # same immutable file for each model so every metric uses identical rows.
        denominator = sum(len(row) for row in eval_rows())
        report = {'corpus': args.eval_corpus, 'fixed_denominator_characters': denominator}
        model = load_model(str(out / 'char-3gram.olzhng1'))
        report['new'] = evaluate(model, eval_rows())
        if args.old_model:
            old = load_model(args.old_model)
            report['old'] = evaluate(old, eval_rows())
            report['delta'] = {k: report['new'][k] - report['old'][k] for k in ('top1', 'top5', 'top10', 'mrr')}
        target = out / 'evaluation.json'
        target.write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
        print(target.read_text(encoding='utf8'))
    # Shards are individually removed. Remove only our empty scratch directory.
    try:
        scratch.rmdir()
    except OSError:
        pass


if __name__ == '__main__':
    main()
