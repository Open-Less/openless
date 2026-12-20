#!/usr/bin/env python3
"""Stream licensed/local text sources into bounded-memory OLZHNG1 resources."""
import argparse
import collections
import hashlib
import json
import math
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
    if spec.startswith('local:'):
        path = Path(spec[6:])
        paths = sorted(path.glob('*.jsonl')) if path.is_dir() else [path]
        for item in paths:
            with item.open(encoding='utf8') as records:
                for number, line in enumerate(records, 1):
                    if not line.strip():
                        continue
                    try:
                        row = json.loads(line)
                        if not isinstance(row, dict):
                            raise ValueError('JSONL record must be an object')
                        if row.get('split', 'train') != 'train':
                            continue
                        text = row.get('text', '')
                    except json.JSONDecodeError:
                        raise ValueError(f'{item}:{number}: invalid JSONL record')
                    if isinstance(text, str) and text:
                        yield text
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
    iterators = [iter(source_rows(s, temp_dir, shard_limit)) for s in sources]
    alive = list(range(len(iterators)))
    while alive:
        next_alive = []
        for i in alive:
            try:
                text = clean(next(iterators[i]))
            except StopIteration:
                continue
            digest = int.from_bytes(hashlib.sha256(text.encode('utf8')).digest()[:8], 'big')
            if text and (sample_mod <= 1 or digest % sample_mod == 0):
                yield text
            next_alive.append(i)
        alive = next_alive


def count_model(rows, order, unit, vocab_min):
    if unit == 'word':
        pair_counts = collections.Counter()
        for text in rows:
            for i in range(len(text) - 1):
                pair = text[i:i + 2]
                if all('\u3400' <= c <= '\u9fff' for c in pair):
                    pair_counts[pair] += 1
        pairs = {p for p, n in pair_counts.items() if n >= vocab_min}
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
    with open(path, 'wb') as output:
        output.write(b'OLLM1' + struct.pack('<BBI', len(counts), 1, len(scores)))
        for gram, score in scores:
            history = json.dumps(gram[:-1], ensure_ascii=False).encode()
            token = gram[-1].encode()
            if len(history) > 255 or len(token) > 255:
                continue
            output.write(bytes([len(history)]) + history + bytes([len(token)]) + token + struct.pack('<f', score))


def train(sources, out_dir, temp_dir, order, shard_limit, vocab_min):
    def rows():
        return mixed_texts(sources, temp_dir, shard_limit, 1)
    pairs = collections.Counter()
    for text in rows():
        for i in range(len(text) - 1):
            pair = text[i:i + 2]
            if len(pair) == 2 and all('\u3400' <= c <= '\u9fff' for c in pair):
                pairs[pair] += 1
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
    with vocab_path.open('w', encoding='utf8') as output:
        for word, count in word_counts.most_common():
            if count >= min_count:
                output.write(f'{word}\t{count}\n')
    return target, vocab_path


def write_manifest(sources, out_dir, evaluation):
    out_dir = Path(out_dir)
    artifacts = {}
    for artifact in sorted(out_dir.iterdir()):
        if artifact.is_file() and artifact.suffix == '.olzhng1':
            digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
            artifacts[artifact.name] = {
                'sha256': digest, 'runtime_content_hash': digest,
                'size_bytes': artifact.stat().st_size,
                'locale': 'zh', 'resource_key_kind': 'compact_lm',
            }
    manifest = {
        'format': 'OLZHNG1', 'version': 1, 'order': 3,
        'sources': sources, 'evaluation': evaluation,
        'artifacts': artifacts,
        'license_policy': 'per-record source/license fields required for release audit',
    }
    path = out_dir / 'model-manifest.json'
    path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', action='append', required=True)
    parser.add_argument('--out-dir', required=True)
    parser.add_argument('--scratch')
    parser.add_argument('--shard-limit', type=int, default=0)
    parser.add_argument('--vocab-min', type=int, default=3)
    parser.add_argument('--english', action='append', default=[])
    parser.add_argument('--eval-corpus')
    parser.add_argument('--old-model')
    args = parser.parse_args()
    out = Path(args.out_dir)
    out.mkdir(parents=True, exist_ok=True)
    scratch = Path(args.scratch) if args.scratch else out / '.tmp'
    scratch.mkdir(parents=True, exist_ok=True)
    train(args.source, out, scratch, 3, args.shard_limit, args.vocab_min)
    for source in args.english:
        with open(source, encoding='utf8') as lines:
            train_english(lines, out, scratch)
    report = None
    if args.eval_corpus:
        def eval_rows():
            yield from __import__('train_char_ngram').texts(args.eval_corpus)
        denominator = sum(len(row) for row in eval_rows())
        if denominator == 0:
            raise ValueError('evaluation corpus is empty; no quality claim can be produced')
        report = {'corpus': args.eval_corpus, 'fixed_denominator_characters': denominator}
        model = load_model(str(out / 'char-3gram.olzhng1'))
        report['new'] = evaluate(model, eval_rows())
        if args.old_model:
            old = load_model(args.old_model)
            report['old'] = evaluate(old, eval_rows())
            report['delta'] = {k: report['new'][k] - report['old'][k] for k in ('top1', 'top5', 'top10', 'mrr')}
        (out / 'evaluation.json').write_text(json.dumps(report, ensure_ascii=False, indent=2) + '\n', encoding='utf8')
        print(json.dumps(report, ensure_ascii=False, indent=2))
    manifest = write_manifest(args.source, out, report)
    print(f'model manifest: {manifest}')
    try:
        scratch.rmdir()
    except OSError:
        pass


if __name__ == '__main__':
    main()
